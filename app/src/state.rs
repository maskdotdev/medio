//! What the window shows and the actions that change it.

use crate::engine::{Engine, Failure, Fix, Live as Capture, Msg};
use crate::format;
use crate::library::{self, Recording};
use crate::prefs::{Kind, Prefs};
use medio_screen::{Area, Display, WindowedApp};
use medio_tap::{AppSource, InputDevice, PEAKS_PER_SECOND, Permission};
use rune::{Image, ImageCache, Live, LiveText, Pixels, Player, Thumbnails, Tray, TrayEvent, Tx, Waker};
use std::sync::atomic::Ordering;
use rune::TextEdit;
use rune_kit::PaneState;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};


/// System Settings at Privacy & Security › Files & Folders, where macOS lets Medio open files in
/// Desktop, Documents, Downloads, iCloud Drive and removable or network disks.
pub const FILES_SETTINGS_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders";

/// How to let Medio record the Mac's sound, its screen, and the microphone: one sentence each, the
/// same in Record's banner, the reason Record can't start, and the toast. Each starts with the way, as the Files &
/// Folders ones do, and where it wraps, a line never ends on "&" or starts with "›".
pub const HEAR_WAY: &str = "In Privacy\u{a0}&\u{a0}Security\u{a0}› Screen\u{a0}&\u{a0}System Audio Recording, turn on Medio, then record again.";
pub const SEE_WAY: &str = "In Privacy\u{a0}&\u{a0}Security\u{a0}› Screen\u{a0}&\u{a0}System Audio Recording, turn on Medio. macOS may ask to reopen Medio.";
pub const MIC_WAY: &str = "In Privacy\u{a0}&\u{a0}Security\u{a0}› Microphone, turn on Medio, then record again.";

/// Bars in the live scope, newest on the right. 3 pt apart they cover 1038 pt, the widest
/// (screen) column less its inset.
pub const SCOPE_BARS: usize = 346;
pub const SCOPE_PITCH: f32 = 3.0;
pub const SCOPE_BAR_W: f32 = 2.0;
pub const SCOPE_H: f32 = 116.0;
/// The tallest the scope's bars reach while recording in a tall window: past this they would
/// only exaggerate. The field still fills its room, the bars centred in it.
pub const SCOPE_MAX: f32 = 640.0;
pub const METER_W: f32 = 150.0;
/// The meters' track on a narrow page, which leaves the held peaks their room beside it in the
/// width the full track alone took.
pub const METER_NARROW_W: f32 = 116.0;

pub fn meter_track(roomy: bool) -> f32 {
    if roomy { METER_W } else { METER_NARROW_W }
}
pub const METER_H: f32 = 6.0;
/// How long a take just saved stays lit in the Library.
pub const FRESH_SECONDS: f64 = 1.6;
/// How long the card's held room for Move Again takes to fold, and what's beside it to close
/// over it (`State::release_moved`).
pub const CLOSES: f32 = 0.2;

/// Which takes the Library lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Audio,
    Screen,
}

impl Filter {
    pub fn keeps(self, r: &Recording) -> bool {
        match self {
            Filter::All => true,
            Filter::Audio => !r.is_video(),
            Filter::Screen => r.is_video(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Record,
    Library,
    Detail(String),
}

/// Where a rename's text field shows: the sidebar's recent row or the take's own title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameAt {
    Sidebar,
    Title,
    /// The Record page's card for the take just saved.
    LastTake,
    /// The take's row in the Library.
    Row,
}

/// What a running take hears, for the note above the scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Nothing has arrived from macOS yet.
    Waiting,
    /// Buffers arrive, but they're silent.
    Silent,
    Heard,
    /// Sound was heard, then nothing for the last few seconds.
    Lost,
    /// The encoder is dropping frames: the movie will skip.
    Dropping,
    /// The encoder is turning sound away: the soundtrack will have gaps.
    Skipping,
    /// Several seconds into a movie with sound, the file has none: the encoder has turned all of
    /// it away (true), or none has arrived (false).
    Soundless(bool),
    /// Nothing new has been written for a few seconds, though the take runs: macOS stopped
    /// sending, or the writer stopped taking it.
    Stalled,
    /// Several seconds in, nothing at all has been written.
    Unstarted,
    /// The disk fills in about this many minutes at the rate the take is growing.
    LowSpace(u32),
}

/// Under this many minutes of room left, the take says so.
const LOW_SPACE_MINUTES: f64 = 5.0;
/// Room a take stops with, so its file can still be finished: this much, plus this many
/// seconds of what it writes.
const RESERVE_BYTES: u64 = 512 * 1024 * 1024;
const RESERVE_SECONDS: f64 = 15.0;

/// How long sound must be gone before the scope says so.
const QUIET_SECONDS: f64 = 3.0;
/// A take that has written nothing this long after it began says so.
const FIRST_SECONDS: f64 = 6.0;
/// −54 dBFS, the meters' floor: below it, nothing is playing.
const QUIET_LEVEL: f32 = 0.002;
/// Seconds between Screen › Area's pictures of the display.
const AREA_SHOT_EVERY: f64 = 1.0;

/// Why the Record button can't start a take right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocker {
    pub kind: Block,
    pub title: Cow<'static, str>,
    /// The whole reason, for a notice or tooltip away from the Record page.
    pub detail: Cow<'static, str>,
    /// The next step, under the Record button.
    pub hint: Cow<'static, str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// macOS says no: the banner above explains, so the page stays calm.
    Permission,
    NoDisplay,
    /// Apps mode with none picked: a next step, not a problem.
    NoApp,
    /// Screen apps picked, but none has a window on the chosen display.
    Away,
    /// Audio › Microphone with no microphone connected, or not the one chosen.
    NoMic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    EntireMac,
    Apps,
    /// Audio only: what a microphone hears. Screen has no such source; its switch keeps the
    /// choice for when Audio comes back (`State::set_kind`).
    Mic,
}

/// A capture that is running, or a scripted one for demos and snapshots.
pub struct Session {
    pub capture: Option<Capture>,
    /// The take's file, held in its stage from as soon as the recorder made it (`library::Output`).
    pub output: Option<library::Output>,
    /// The take's entry as it'll be saved. Its path is the name its file is moved out of the stage
    /// to as it's finished: until then it grows in the stage, under the name it was opened with.
    pub draft: Recording,
    /// Poll clock when the first frame saw it.
    started_t: Option<f64>,
    pub peaks: Vec<f32>,
    pub seconds: f64,
    pub heard: bool,
    pub flowing: bool,
    pub signal: Signal,
    /// Frames written and dropped, and sound buffers dropped, at the start of the current
    /// few-second window, and when.
    drop_mark: (f64, u64, u64, u64),
    /// More than two sound buffers were turned away in the last window.
    skipping: bool,
    /// Sound buffers taken and turned away so far.
    pub sounds: (u64, u64),
    /// More than 5% of the last window's frames were dropped.
    dropping: bool,
    /// The written length when it last grew, and the poll clock then.
    progress: (f64, f64),
    /// Smoothed wall-clock lead over the samples written, so the scope
    /// scrolls on the display clock without running ahead of the audio.
    lag: f64,
    last_whole_second: u64,
    /// The file's size on disk, read once a second of the clock, stalled or not, off the UI
    /// thread (`Engine::sample_room`).
    pub bytes: u64,
    /// Whether this take's own read has said its size (`bytes`): None until one answers, and
    /// again once a read has gone unanswered for [`ROOM_LATE`]; false for one that answered
    /// without it. Only while it's true is a size said. A read another take asked for, answered
    /// since this one began, says that take's size, never this one's.
    pub sized: Option<bool>,
    /// Room left on its volume, read with the size. None while a read has gone unanswered for
    /// [`ROOM_LATE`]: nothing is decided on room that may be gone ([`Session::room_late`]).
    /// Until this take's own read answers, the room as the Record page read it last: said, but
    /// never acted on ([`Session::checked`]).
    pub free: Option<u64>,
    /// The poll clock at the last read of the two.
    read_t: f64,
    /// When this take's read on its way was asked for: only its answer is this take's own.
    asking: Option<f64>,
    /// When the last read this take asked for, and had answered, was asked for: the take stops
    /// itself for a disk near full only on one asked for in the last [`ROOM_LATE`] seconds, so
    /// room read before it started (since freed in Finder, say) never stops it.
    checked: Option<f64>,
    /// A read of the room left has gone unanswered for [`ROOM_LATE`], or answered without it, as
    /// where the disk won't say: the live line says so.
    pub room_late: bool,
}

/// Seconds a read of the room left on a volume may go unanswered before what was read last is
/// no longer said, or acted on: its disk is slow to answer, or gone quiet.
const ROOM_LATE: f64 = 3.0;

/// How long the Library's launch read goes unanswered before its page says it's loading.
const LOADING_SHOWN: f64 = 0.6;

/// How long focus handed to a toast's button still fading in waits for it, in seconds: well past
/// the slowest fade (the UI's `SWAP_IN`), so one that never showed asks nothing later.
const OWED_FOR: f64 = 1.0;

/// Locate's word once the file chosen is the take's.
const RECORDING_LINKED: &str = "Recording linked";

pub enum Rec {
    Idle,
    Starting(Recording),
    Recording(Session),
    Stopping(String),
}

/// The app chips' grid as last built: its chips' keys in order, its columns, and how many whole
/// rows its cut shows.
#[derive(Default)]
pub struct Grid {
    pub keys: Vec<String>,
    pub columns: usize,
    pub whole: usize,
}

/// A toast as last built, for one that changes its form in place to swap whole: its title, its
/// form's shape and the clock it took that shape at, its height in it, the height it had before,
/// which the frame springs from, whether it was Record's, in its page, which one elsewhere isn't
/// in the place of, and the clock it came in at, where nothing was in its place before it.
/// Its buttons' row too: its key, the one it had before it took that shape, and the clock a new
/// row of them is seen at, as it fades in, and the clock a new toast waiting for its room is
/// (`shows`); until then, it's kept from VoiceOver (`hidden`), and a poll then builds it again.
pub struct ToastShape {
    pub title: String,
    pub shape: u8,
    pub since: f64,
    pub tall: f32,
    pub from: f32,
    pub record: bool,
    pub born: f64,
    pub keys: String,
    pub before: String,
    pub ready: f64,
    pub shows: f64,
    pub hidden: bool,
}

/// Values the scope, meters and timer draw from, set every frame without
/// rebuilding the view.
pub struct Scope {
    pub bars: Vec<Live<[f32; 4]>>,
    pub strip: Live<[f32; 2]>,
    pub meters: [Live<[f32; 4]>; 2],
    /// The peak-hold ticks: the loudest level of the last moment, falling slowly after.
    pub holds: [Live<[f32; 4]>; 2],
    /// Each channel's level in whole dBFS (−54 to 0), for VoiceOver's meter values.
    pub db: [Live<f32>; 2],
    /// Each channel's held peak in words: "−12", "0" at clipping, "–" with nothing heard.
    pub peaks: [LiveText; 2],
    pub timer: LiveText,
    /// The size and the room left beside the timer: one line, or a line each when narrow.
    pub info: [LiveText; 2],
    /// How tall the bars' field is: the Record page grows it into the room it has.
    pub height: std::cell::Cell<f32>,
    /// How wide the scope was last laid out, 0 before the first layout; a live picture takes at most 60% of it.
    pub width: std::cell::Cell<f32>,
    /// A narrow page: the info beside the timer takes two lines, not one with a "·".
    pub narrow: std::cell::Cell<bool>,
    /// A page wide enough for the meters' full track beside the timer; narrower, the track
    /// shortens so the held peaks keep their place.
    pub roomy: std::cell::Cell<bool>,
    /// The dock's readout puts its timer on a line of its own, over the meters and the info.
    pub stacked: std::cell::Cell<bool>,
    /// A toast's opened words stand over the scope's head (`busy_strip`): ● REC and its note go
    /// up into the source card meanwhile, so what's recording is never out of sight.
    pub covered: std::cell::Cell<bool>,
    /// The source card's width; 0 before the first layout.
    pub card: std::cell::Cell<f32>,
    /// The width the source card's header leaves beside the Entire/Apps switch, for the display
    /// picker: too little for the name whole and the picker takes a row of its own.
    pub beside_mode: std::cell::Cell<f32>,
    /// The display's name as the picker shows it, whole, in points.
    pub display_name: std::cell::Cell<f32>,
    /// A short page: the quality form drops its secondary notes so every field shows.
    pub short: std::cell::Cell<bool>,
    /// The room the source card gives its picture at rest, width and height; 0 before the first
    /// layout. It sizes Entire Screen's display map and decides whether the card's large form fits.
    pub room: std::cell::Cell<[f32; 2]>,
    /// The room the app chips have, width and height, measured as `room` is.
    pub chips: std::cell::Cell<[f32; 2]>,
    /// The height Apps mode has at rest for its chips and the room under them: its column, which
    /// the card sizes, less the notes that go with the chips. 0 before the first layout.
    pub apps: std::cell::Cell<f32>,
    /// How much of `apps` the chips took in this view, so the room under them gets the rest.
    pub cut: std::cell::Cell<f32>,
    /// How far the chips are scrolled, in points, and the first row wholly in sight then; and
    /// how many chips the grid's cut left out of sight below in the last view.
    pub scroll_y: std::cell::Cell<f32>,
    pub scrolled: std::cell::Cell<usize>,
    pub hidden: std::cell::Cell<usize>,
    /// The grid as last built, so a pick or an arrow can scroll a chip whole by rows.
    pub grid: std::cell::RefCell<Grid>,
    /// Apps picked in the grid where they could be seen: picking one never moves the cut. Only a
    /// pick made out of sight (restored, or hidden by a resize) is named under the grid, so the
    /// set is forgotten when the room changes.
    pub seen: std::cell::RefCell<std::collections::HashSet<String>>,
    pub seen_room: std::cell::Cell<f32>,
    /// What the line under a cut grid would say, where there's no room for it: the display
    /// picker's row says it instead. Empty otherwise.
    pub unsaid: std::cell::RefCell<String>,
    /// Whether Audio › Apps shows its picks under the chips, so the band needn't name them again.
    pub summary: std::cell::Cell<bool>,
    /// Whether the Record page was last built in its compact form, and each form's chrome (the
    /// page's height less the chips' room, roomy then compact) as last measured; 0 until seen.
    /// `bare_chrome` is the same, last measured with no notice and no toast's room: a toast that
    /// turned the page compact doesn't keep it so once it's gone (`record::apps_compact`).
    pub compact: std::cell::Cell<bool>,
    pub chrome: std::cell::Cell<[f32; 2]>,
    pub bare_chrome: std::cell::Cell<[f32; 2]>,
    /// The room Apps mode's chips would have at rest with no take's card under the source card,
    /// less their notes: kept while it can't be measured (a take running), so the card a Stop
    /// brings knows from its first view whether it fits. `None` before the first measure.
    pub bare: std::cell::Cell<Option<f32>>,
    /// The slim Last Take card's height with the padding it brings, as last measured.
    pub take_cost: std::cell::Cell<f32>,
    /// The slim Last Take card stands aside: with it, the source card's notes (a left-out
    /// warning and its buttons) wouldn't fit beside one row of chips.
    pub yields: std::cell::Cell<bool>,
    /// A notice reaches down over the idle readout (a short page, the scope a band), which
    /// steps aside under it.
    pub under_toast: std::cell::Cell<bool>,
    /// A take's page shows its toast without its words, which go to its tooltip and Details: in
    /// full it would leave the picture or the waveform less than its least. The page sets it.
    pub bare_toast: std::cell::Cell<bool>,
    /// The title of the toast shown short of full, with Details to show its words: Esc closes
    /// them only there. The view sets it.
    pub toggle_toast: std::cell::RefCell<Option<String>>,
    /// Which notice the toast in sight is, for Esc, which closes it as its close box does. None
    /// with no toast, or where the Library shows its alert in the page. The view sets it.
    pub toast: std::cell::Cell<Option<Shown>>,
    /// The toast in sight as last built, for one that changes its form in place to swap whole.
    /// The view sets it.
    pub toast_shape: std::cell::RefCell<Option<ToastShape>>,
    /// The least height that leaves a notice at rest room in full, 8 pt clear of the card over
    /// it and of the button: the middle's with no take over the band, the band's slot under a
    /// take. 0 with no notice there. The source card gives it up, and its chips show a row fewer.
    pub toast_slot: std::cell::Cell<[f32; 2]>,
    /// What the middle took past its least for a notice at rest, from Apps mode's room under the
    /// chips when that room would show nothing: the source card ends under its last line instead.
    /// Added back to `bare`, which is the room with no notice.
    pub given: std::cell::Cell<f32>,
    /// Each bar's level on the display scale, so a new height redraws them without new audio.
    shown: std::cell::RefCell<Vec<f32>>,
    meter: [f32; 2],
    hold: [f32; 2],
    hold_t: [f64; 2],
    last_t: f64,
    last_timer: String,
    last_info: [String; 2],
    last_peaks: [String; 2],
}

/// A held peak with nothing heard yet.
const NO_PEAK: &str = "–";

/// A held peak on the meters' 0..1 scale, in whole dBFS as the meter's label says it.
fn peak_words(hold: f32) -> String {
    if hold <= 0.02 {
        return NO_PEAK.to_owned();
    }
    let db = (hold * 54.0 - 54.0).round().min(0.0);
    if db >= 0.0 { "0".to_owned() } else { format!("−{}", -db as i32) }
}

fn idle_bar(i: usize, height: f32) -> [f32; 4] {
    [i as f32 * SCOPE_PITCH, (height - 2.0) / 2.0, SCOPE_BAR_W, 2.0]
}

impl Scope {
    /// Whether a slim Last Take card would leave the source card's notes too little room beside
    /// the chips' `least`: one row, and the line under it where there are more (see `yields`).
    pub fn take_squeezed(&self, least: f32) -> bool {
        self.bare.get().is_some_and(|bare| bare - self.take_cost.get() < least)
    }

    fn new() -> Self {
        Scope {
            bars: (0..SCOPE_BARS).map(|i| Live::new(idle_bar(i, SCOPE_H))).collect(),
            strip: Live::new([0.0, 0.0]),
            meters: [Live::new([0.0, 0.0, 0.0, METER_H]), Live::new([0.0, 0.0, 0.0, METER_H])],
            holds: [Live::new([0.0, 0.0, 0.0, METER_H]), Live::new([0.0, 0.0, 0.0, METER_H])],
            db: [Live::new(-54.0), Live::new(-54.0)],
            peaks: [LiveText::new(NO_PEAK), LiveText::new(NO_PEAK)],
            timer: LiveText::new(format::timer(0.0)),
            info: [LiveText::new(""), LiveText::new("")],
            height: std::cell::Cell::new(SCOPE_H),
            width: std::cell::Cell::new(0.0),
            narrow: std::cell::Cell::new(false),
            roomy: std::cell::Cell::new(true),
            stacked: std::cell::Cell::new(false),
            covered: std::cell::Cell::new(false),
            card: std::cell::Cell::new(0.0),
            beside_mode: std::cell::Cell::new(f32::MAX),
            display_name: std::cell::Cell::new(0.0),
            short: std::cell::Cell::new(false),
            room: std::cell::Cell::new([0.0, 0.0]),
            chips: std::cell::Cell::new([0.0, 0.0]),
            apps: std::cell::Cell::new(0.0),
            cut: std::cell::Cell::new(0.0),
            scroll_y: std::cell::Cell::new(0.0),
            scrolled: std::cell::Cell::new(0),
            hidden: std::cell::Cell::new(0),
            grid: std::cell::RefCell::new(Grid::default()),
            seen: std::cell::RefCell::new(std::collections::HashSet::new()),
            seen_room: std::cell::Cell::new(0.0),
            unsaid: std::cell::RefCell::new(String::new()),
            summary: std::cell::Cell::new(false),
            compact: std::cell::Cell::new(false),
            chrome: std::cell::Cell::new([0.0, 0.0]),
            bare_chrome: std::cell::Cell::new([0.0, 0.0]),
            bare: std::cell::Cell::new(None),
            take_cost: std::cell::Cell::new(68.0),
            yields: std::cell::Cell::new(false),
            under_toast: std::cell::Cell::new(false),
            bare_toast: std::cell::Cell::new(false),
            toggle_toast: std::cell::RefCell::new(None),
            toast: std::cell::Cell::new(None),
            toast_shape: std::cell::RefCell::new(None),
            toast_slot: std::cell::Cell::new([0.0; 2]),
            given: std::cell::Cell::new(0.0),
            shown: std::cell::RefCell::new(vec![0.0; SCOPE_BARS]),
            meter: [0.0; 2],
            hold: [0.0; 2],
            hold_t: [0.0; 2],
            last_t: 0.0,
            last_timer: format::timer(0.0),
            last_info: [String::new(), String::new()],
            last_peaks: [NO_PEAK.to_owned(), NO_PEAK.to_owned()],
        }
    }

    /// Sets the field's height, redrawing the bars at it.
    pub fn set_height(&self, height: f32) {
        if self.height.replace(height) != height {
            self.relayout();
        }
    }

    fn relayout(&self) {
        let field = self.height.get();
        let reach = field.min(SCOPE_MAX) - 8.0;
        for (i, (bar, level)) in self.bars.iter().zip(self.shown.borrow().iter()).enumerate() {
            let h = (level * reach).max(2.0);
            bar.set([i as f32 * SCOPE_PITCH, (field - h) / 2.0, SCOPE_BAR_W, h]);
        }
    }

    fn reset(&mut self) {
        self.shown.borrow_mut().fill(0.0);
        for (i, bar) in self.bars.iter().enumerate() {
            bar.set(idle_bar(i, self.height.get()));
        }
        self.strip.set([0.0, 0.0]);
        self.meter = [0.0; 2];
        self.hold = [0.0; 2];
        for m in self.meters.iter().chain(&self.holds) {
            m.set([0.0, 0.0, 0.0, METER_H]);
        }
        for d in &self.db {
            d.set(-54.0);
        }
        for (live, last) in self.peaks.iter().zip(&mut self.last_peaks) {
            live.set(NO_PEAK);
            *last = NO_PEAK.to_owned();
        }
        self.last_timer = format::timer(0.0);
        self.timer.set(self.last_timer.as_str());
        for (live, last) in self.info.iter().zip(&mut self.last_info) {
            live.set("");
            last.clear();
        }
    }

    /// The live readout's lines as VoiceOver hears them, as of the last draw.
    pub fn info_said(&self) -> String {
        let lines: Vec<&str> = self.last_info.iter().map(String::as_str).filter(|l| !l.is_empty()).collect();
        format::said(&lines.join(", "))
    }

    /// Draws the newest peaks ending at `shown` seconds of audio.
    fn draw(&mut self, peaks: &[f32], shown: f64, levels: [f32; 2], t: f64, info: [String; 2]) {
        let position = (shown * PEAKS_PER_SECOND).min(peaks.len() as f64);
        let whole = position.floor() as usize;
        let frac = position - whole as f64;
        let start = whole.saturating_sub(SCOPE_BARS);
        let visible = &peaks[start..whole];
        let pad = SCOPE_BARS - visible.len();
        {
            let mut shown = self.shown.borrow_mut();
            for (i, level) in shown.iter_mut().enumerate() {
                *level = if i < pad { 0.0 } else { medio_tap::display_level(visible[i - pad]) };
            }
        }
        self.relayout();
        self.strip.set([-(frac as f32) * SCOPE_PITCH, 0.0]);

        // Meters fall at about 20 dB a second and jump up at once.
        let dt = (t - self.last_t).clamp(0.0, 0.1) as f32;
        self.last_t = t;
        for (ch, live) in self.meters.iter().enumerate() {
            let target = medio_tap::display_level(levels[ch]);
            let fallen = (self.meter[ch] - dt * 0.37).max(0.0);
            self.meter[ch] = target.max(fallen);
            let track = meter_track(self.roomy.get());
            live.set([0.0, 0.0, self.meter[ch] * track, METER_H]);
            let db = (self.meter[ch] * 54.0 - 54.0).round();
            if self.db[ch].get() != db {
                self.db[ch].set(db);
            }
            // Holds for 1.5 s, then falls at about 30 dB a second.
            if self.meter[ch] >= self.hold[ch] {
                self.hold[ch] = self.meter[ch];
                self.hold_t[ch] = t;
            } else if t - self.hold_t[ch] > 1.5 {
                self.hold[ch] = (self.hold[ch] - dt * 0.55).max(self.meter[ch]);
            }
            let x = (self.hold[ch] * meter_track(self.roomy.get()) - 2.0).max(0.0);
            self.holds[ch].set([x, 0.0, if self.hold[ch] > 0.02 { 2.0 } else { 0.0 }, METER_H]);
            let peak = peak_words(self.hold[ch]);
            if peak != self.last_peaks[ch] {
                self.peaks[ch].set(peak.as_str());
                self.last_peaks[ch] = peak;
            }
        }

        let timer = format::timer(shown);
        if timer != self.last_timer {
            self.timer.set(timer.as_str());
            self.last_timer = timer;
        }
        for ((live, last), info) in self.info.iter().zip(&mut self.last_info).zip(info) {
            if info != *last {
                live.set(info.as_str());
                *last = info;
            }
        }
    }
}

pub struct Playback {
    pub id: String,
    pub player: Player,
}

/// How the index's alert begins; the Last Take card, which says it in its own words, leaves it out.
pub const SAFE_ON_DISK: &str = "The recordings are safe on disk. ";

/// The title of every alert a failed start raises, its folder's included.
pub const START_FAILED: &str = "Couldn’t start recording";

/// The title of a failed settings write: its toast, and the alert on Quit that says what's lost.
pub const PREFS_FAILED: &str = "Couldn’t save Medio’s settings";

pub struct Notice {
    pub title: String,
    pub detail: String,
    /// The detail as VoiceOver says it, when that differs: a length as words, not "42:18".
    pub spoken: Option<String>,
    pub action: Option<NoticeAction>,
    pub error: bool,
    pub until: f64,
    /// What macOS said, for the tooltip and Copy Details: the detail is Medio's words for it.
    pub system: Option<String>,
    /// Why a take just saved isn't in sight in the Library's list, when the notice was raised
    /// there: the end of the detail's last clause, and of the spoken one, which leaving the
    /// Library takes off, as no list is in sight to explain then.
    pub context: Option<String>,
    /// Its detail only names what it's about, a take's title: short of full, the name follows
    /// its title in the line, rather than stand behind a Details that would show only that.
    pub named: bool,
    /// It answers what was done on the page it was raised on (that page), and its button acts
    /// on the take asked about: it goes when the page does, as Locate's question does.
    pub paged: Option<Screen>,
    /// Where the file it speaks of is, in full, where its words name only the folder: in its
    /// tooltip, as VoiceOver says it.
    pub place: Option<String>,
    /// Its words on its take's own page, and on any other, where they differ: which it says
    /// follows the page in sight, there and back again.
    pub paged_words: Option<PagedWords>,
    /// Lines its tooltip ends with: the files a folder look asks to be checked, by name.
    pub list: Option<String>,
    /// The control focus goes back to when the toast is closed from the keyboard: what asked
    /// for it. None where focus goes back to the window as it does.
    pub from: Option<String>,
    /// It says a folder's look is on its way, one that takes a while (`State::looking`): its
    /// glyph turns, and a newer toast puts it by until the look answers.
    pub looking: Option<PathBuf>,
    /// Until when it shows even on a page that says the same (`page_says`): a failed Move
    /// Again's, which answers a press of that page's own button, so the press is seen and heard
    /// to fail. After, it stands for the other pages, as the one before the press did.
    pub answers: Option<f64>,
    /// It's a launch's word on takes it found but can't open yet, with the way to let Medio in
    /// (System Settings, or Finder for Get Info), which may take longer than its while: it stays
    /// until it's dismissed or they can all be opened, and goes 4 s after that. So is any word
    /// on one take macOS keeps Medio out of, a Move Again's that found it so among them.
    pub remedy: bool,
    /// The take it speaks of, where it's about that take alone (Check Again's word off its page,
    /// that its disk still isn't responding): it goes once that take is no longer as it says.
    pub about: Option<String>,
}

/// The title of a launch's word on takes it couldn't open, once they all can be.
pub const ACCESS_RESTORED: &str = "Access restored";

/// A launch's word on takes it found but can't open yet (`Notice::remedy`), kept so it's said
/// again by take ID as each is let in: what it says short of which can't be opened (`said`), how
/// many of them may not play, and how many it couldn't open when it was first said. Its title,
/// words and how VoiceOver says them, as last said.
struct Found {
    ids: Vec<String>,
    said: String,
    broken: usize,
    shut: usize,
    words: (String, String, Option<String>),
}

/// What a launch's word on one take it found says after what happened (`said`), of a file it
/// can't open now: why, and the way to let Medio in, as its page has them.
fn found_one(said: &str, gone: library::Gone) -> String {
    let way = match gone {
        library::Gone::Blocked => " Give Medio access in System Settings to play it.",
        library::Gone::Unread => " Show it in Finder to open its Get Info.",
        _ => "",
    };
    // Where what happened ends with the take there now, why it can't be opened turns on that,
    // rather than say "now" twice: "It’s there now, but Medio can’t read its file."
    if let Some(head) = said.strip_suffix(" It’s there now.") {
        let why = gone.since().trim_end_matches(" now.");
        let why = match why.split_once(' ') {
            Some((first @ ("Its" | "Another"), rest)) => format!("{} {rest}", first.to_lowercase()),
            _ => why.to_owned(),
        };
        return format!("{head} It’s there now, but {why}.{way}");
    }
    format!("{said} {}{way}", gone.since())
}

/// What a launch's word on `n` takes says after what happened (`said`), of `shut` it can't open
/// yet, `blocked` of them as macOS keeps Medio out: the way to let it in, where macOS keeps it out
/// of them all, as the toast's Open System Settings does; else their pages say why. Said as one
/// alone is ("macOS doesn’t let Medio open its file now"), where it's macOS that keeps Medio out.
/// One left of several is named (`lone`), so the way in isn't looked for on one that opens; once
/// others have been let in (`still`), it's the one Medio still needs.
fn found_several(said: &str, n: usize, shut: usize, blocked: usize, lone: Option<&str>, still: bool) -> String {
    if let (1, Some(title)) = (shut, lone.filter(|_| n > 1)) {
        let title = format::one_line(title);
        return match (blocked, still) {
            (1, true) => format!("{said} Medio still can’t open “{title}”. Give Medio access in System Settings to play it."),
            (1, false) => format!("{said} macOS doesn’t let Medio open “{title}” now. Give Medio access in System Settings to play it."),
            _ => format!("{said} Medio can’t open “{title}” yet: its page says why."),
        };
    }
    let them = match shut {
        c if c == n => "them".to_owned(),
        1 => "one of them".to_owned(),
        c => format!("{} of them", format::spelled(c)),
    };
    let theirs = match shut {
        c if c == n => "their files".to_owned(),
        1 => "one of their files".to_owned(),
        c => format!("{} of their files", format::spelled(c)),
    };
    match shut {
        0 => said.to_owned(),
        c if blocked == c => format!("{said} macOS doesn’t let Medio open {theirs} now. Give Medio access in System Settings to play {}.", if c == 1 { "it" } else { "them" }),
        1 => format!("{said} Medio can’t open {them} yet: its page says why."),
        _ => format!("{said} Medio can’t open {them} yet: their pages say why."),
    }
}

/// The files of a launch's word on several takes it found (`Found`), listed, as they stand: those
/// it can't open yet, which Show in Finder shows, as their Get Info is a way in and the rest open;
/// the lines its tooltips end with, naming them; and the end VoiceOver hears, naming them too.
/// Each with its folder where they're in more than one, and one alone with its own.
fn found_files(rows: &[&Recording]) -> (Vec<PathBuf>, String, String) {
    let shut: Vec<&Recording> = rows.iter().copied().filter(|r| r.gone.is_some()).collect();
    let all = shut.len() == rows.len();
    let one = shut.len() > 1 && shut.windows(2).all(|w| w[0].path.parent() == w[1].path.parent());
    let names: Vec<String> = shut.iter().map(|r| {
        let name = format!("“{}”", format::one_line(&r.path.file_name().unwrap_or_default().to_string_lossy()));
        if one { name } else { format!("{name} in {}", library::folder_words(&r.path)) }
    }).collect();
    let joined = match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => last.clone(),
        None => String::new(),
    };
    let (list, tail) = match (all, names.len()) {
        (_, 0) => (String::new(), String::new()),
        (true, 1) => (format!("The file:\n{joined}"), format!(" Its file is {joined}.")),
        (true, _) => (format!("The files:\n{}", names.join("\n")), format!(" The files are {joined}.")),
        (false, 1) => (format!("The file Medio can’t open yet:\n{joined}"), format!(" Its file is {joined}.")),
        (false, _) => (format!("The files Medio can’t open yet:\n{}", names.join("\n")), format!(" The files Medio can’t open yet are {joined}.")),
    };
    (shut.iter().map(|r| r.path.clone()).collect(), list, tail)
}

/// The title of a launch's word on `n` takes: kept, where none of them may play, as one alone is,
/// not recovered; found, where none of them can be opened yet, as one alone is.
fn found_title(n: usize, broken: usize, shut: usize) -> String {
    match (broken == n, shut == n) {
        (true, _) => format!("Kept {n} incomplete recordings"),
        (_, true) => format!("Found {n} recordings"),
        _ => format!("Recovered {n} recordings"),
    }
}

/// A notice's words about one take (`id`), as its detail and how VoiceOver says it (None for as
/// shown): on that take's page, where its panel says the rest, or names it "it" (`here`), and on
/// any other page (`away`).
pub struct PagedWords {
    pub id: String,
    pub here: (String, Option<String>),
    pub away: (String, Option<String>),
}

impl Notice {
    /// Its words for the page in sight, where they follow it (`paged_words`).
    fn follow(&mut self, screen: &Screen) {
        let Some(w) = &self.paged_words else { return };
        let (detail, spoken) = if matches!(screen, Screen::Detail(d) if *d == w.id) { &w.here } else { &w.away };
        (self.detail, self.spoken) = (detail.clone(), spoken.clone());
    }

    /// What Copy Details and Help › Copy Last Error Details put on the clipboard: the error, as
    /// it's said off its take's page, where it names the take, as a report read later must; then
    /// where the file it speaks of is, in full, where it says, and what macOS said, in the order
    /// the toast's tooltip has them. None for a notice macOS said nothing behind.
    pub fn details(&self) -> Option<String> {
        let detail = self.paged_words.as_ref().map_or(&self.detail, |w| &w.away.0);
        let place = self.place.as_ref().map(|p| format!("{p}\n")).unwrap_or_default();
        self.system.as_ref().map(|system| format!("{}\n{detail}\n\n{place}macOS reported: {system}", self.title))
    }
}

/// Whether two notices' buttons act on the same thing: a take's Move Again, a folder's way in,
/// the takes recovered at launch. Only one of each is kept: the later answers for the earlier.
fn same_subject(a: Option<&NoticeAction>, b: Option<&NoticeAction>) -> bool {
    match (a, b) {
        (Some(NoticeAction::Rescan(x, _)), Some(NoticeAction::Rescan(y, _))) => x == y,
        (Some(NoticeAction::MoveOut(x)), Some(NoticeAction::MoveOut(y))) => x == y,
        (Some(NoticeAction::Review(x)), Some(NoticeAction::Review(y))) => x == y,
        (Some(NoticeAction::Recovered(x)), Some(NoticeAction::Recovered(y))) => x == y,
        _ => false,
    }
}

/// Which notice the toast is showing: closing it closes that one only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// One that goes by itself.
    Passing,
    /// The standing alert.
    Alert,
    /// The index's alert, which only a write that lands closes: closing its toast leaves its strip.
    Index,
}

/// The toast while Undo puts a take's file back: it turns until the file's back.
pub const PUTTING_BACK: &str = "Putting back…";

/// The toast when Move Again couldn't move a take out of its stage.
pub const UNMOVED: &str = "Couldn’t move the recording";

/// The toast when Rename or Move to Trash waits for a Move Again on its way: it turns, as the
/// move hasn't answered yet.
pub const STILL_MOVING: &str = "Still moving the recording";
pub const STILL_TRIMMING: &str = "Still saving the trimmed take";
/// The toast while Rename's work on a take's file takes its disk a while (`State::renaming_file`).
pub const RENAMING: &str = "Renaming…";
/// The toast when Move to Trash, Move Again or Rename waits for a rename on its way.
pub const STILL_RENAMING: &str = "Still renaming the recording";
/// What a look at a file chosen for a take says once it has taken [`CHECKING_SAID`] seconds: in
/// the take's panel on its page, in a toast elsewhere, as it turns.
pub const CHECKING_FILE: &str = "Checking the selected file…";
const CHECKING_SAID: f64 = 0.3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeAction {
    /// Open the take, or show it in Finder.
    Take(String),
    /// Put the trashed take back, or the one removed from the Library (true): nothing went to
    /// the Trash then.
    Undo(bool),
    /// Stay open: a quit was waiting for a take to save.
    CancelQuit,
    /// Write the Library's index again; the takes it's missing can be shown in Finder.
    Retry,
    /// That kind's recordings folder couldn't be made or written: choose another in Settings.
    Folder(Kind),
    /// A look in the folder didn't read every file, or couldn't finish: look again, after the way
    /// to what kept Medio out, where there's one to open.
    Rescan(PathBuf, LookWay),
    /// A quit stopped as the settings couldn't be written: the folder they'd have remembered,
    /// shown in Finder, if a take would be lost to the Library; and Quit Anyway.
    Unsaved(Option<PathBuf>),
    /// Locate couldn't read the file chosen to tell: Choose Another.
    Relocate(String),
    /// The file chosen for a take proves nothing, and its answer came after the user had moved
    /// on: Review File…, for the question that asks whether to use it (`reviews`).
    Review(String),
    /// A file Medio moved by mistake, as another was put in a take's place, and couldn't put
    /// back: Show in Finder.
    Reveal(PathBuf),
    /// A take still in its stage, a hidden folder, as Stop couldn't move it out: Move Again,
    /// and Show in Finder.
    MoveOut(String),
    /// Takes a Medio that quit or crashed while recording left, moved out at launch: Show in
    /// Finder shows each file, in its own folder, and leaves the word on them up.
    Recovered(Vec<PathBuf>),
}

/// What a folder look's toast offers before Try Again: the way to what kept Medio out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookWay {
    /// Nothing to open: Try Again alone.
    Again,
    /// macOS's privacy settings kept Medio out of any of it: Open System Settings.
    Privacy,
    /// Only the files' own permissions did: Show in Finder, every one of them selected, for their
    /// Get Info.
    Reveal(Vec<PathBuf>),
    /// Both: the privacy settings kept Medio out of some, and these files' own permissions out of
    /// the rest. Open System Settings, then Show in Finder for these: each way the words name.
    Both(Vec<PathBuf>),
}

impl LookWay {
    /// Whether it sends Medio's user out of Medio, to System Settings or to Finder: the toast
    /// stays for their way back to Try Again.
    pub fn out(&self) -> bool { *self != LookWay::Again }
}

/// Locate found a file the take's size with nothing else that proves it: the alert that asks
/// whether to use it anyway, while it's still the file chosen.
pub struct UseAsk {
    pub id: String,
    pub path: PathBuf,
    pub stamp: library::Stamp,
    pub title: String,
    pub detail: String,
}

/// A file chosen for a take, checked off the UI thread ([`Engine::locate`]): the take, the file,
/// the look's number, the clock it began at, whether the way there was by the keyboard, whether
/// it's been said ([`CHECKING_FILE`]), and where focus was as it began. Only its look's answer is
/// taken; another file chosen for the same take puts it by, and one for another take doesn't.
/// In the demo, when its answer comes (`due`).
pub struct Locating {
    pub id: String,
    pub path: PathBuf,
    look: u64,
    since: f64,
    keys: bool,
    pub said: bool,
    focus: Option<String>,
    stamp: Option<library::Stamp>,
    due: Option<f64>,
    /// The page it was chosen on, and whether a take was recording then: one whose answer
    /// comes after either has changed doesn't ask over what the user moved on to.
    page: Screen,
    busy: bool,
}

/// A take just moved to the Trash, kept so Undo can bring it back.
pub struct Trashed {
    pub take: Recording,
    pub index: usize,
    /// Where the file landed in the Trash.
    pub landed: Option<PathBuf>,
}

pub struct State {
    pub screen: Screen,
    pub sidebar: PaneState,
    pub mode: Mode,
    /// Screen › Area: an Entire Screen take of only part of the display, `prefs.areas`' part.
    pub area: bool,
    /// An area being dragged on the Record page: its display's, where it was, and where it is now.
    pub area_edit: Option<(u32, Area, Area)>,
    pub apps: Vec<AppSource>,
    pub picked: Vec<String>,
    /// What to record and how; saved when it changes.
    pub prefs: Prefs,
    saved_prefs: Prefs,
    /// The Record page's quality popover.
    pub quality_open: bool,
    /// The display picker.
    pub display_open: bool,
    pub permission: Permission,
    /// Whether macOS lets Medio hear the microphone.
    pub mic_permission: Permission,
    /// The Mac's input devices, as the last look found them.
    pub inputs: Vec<InputDevice>,
    /// Audio's source was Microphone as the type switched to Screen.
    audio_mic: bool,
    /// Record asked macOS for the microphone, and the answer hasn't come.
    mic_asking: bool,
    /// Whether macOS lets Medio record the screen; `None` until checked.
    pub screen_allowed: Option<bool>,
    /// The system prompt has been shown once this launch.
    pub screen_asked: bool,
    pub displays: Vec<Display>,
    /// Apps with windows on screen, for app-only screen recordings.
    pub windows: Vec<WindowedApp>,
    pub screen_picked: Vec<String>,
    /// Still frames for screen recordings, by recording id.
    pub thumbs: HashMap<String, Thumbnails>,
    /// What a running screen capture records, a small copy twice a second; and its size once one came.
    pub preview: Pixels,
    pub preview_size: Option<(u32, u32)>,
    /// Screen › Area's picture of the display, taken about once a second while the area editor
    /// shows; and whose display it is, and its size, once one came. Until then, and for another
    /// display, the editor draws a sketch of its windows.
    pub area_shot: Pixels,
    pub area_shot_of: Option<(u32, u32, u32)>,
    pub rec: Rec,
    pub scope: Scope,
    /// What the microphone hears at rest, under Microphone's name (`State::listen_to`).
    pub listen: crate::listen::Listen,
    pub library: Vec<Recording>,
    pub playback: Option<Playback>,
    /// Pointer position over the detail waveform while scrubbing, 0..1.
    pub scrub: Option<f32>,
    /// A take being trimmed on its page: its ends, its cuts and the steps back (⌘T).
    pub trim: Option<crate::trim::Trim>,
    /// A passing confirmation or warning; it goes by itself.
    pub notice: Option<Notice>,
    /// A failure that stays until it's seen. Kept apart from `notice`, so a routine "Copied"
    /// can show over it for a moment without erasing it.
    pub alert: Option<Notice>,
    /// A quit is waiting for the take starting or saving now; it goes ahead once the file is whole.
    pub quitting: bool,
    /// Asked to quit mid-take: "Stop recording and quit?" is up.
    pub quit_ask: bool,
    /// Where focus was when the quit alert opened, to go back to when it's cancelled.
    pub quit_from: Option<String>,
    /// Locate's "Use this file?" alert is up, on the page it was asked on.
    pub use_ask: Option<UseAsk>,
    /// Files chosen for takes whose question came after the user had moved on, waiting for its
    /// toast's Review File…: one a take.
    pub reviews: Vec<UseAsk>,
    /// Where Locate was chosen from a take's menu, for that take: its row in the sidebar, the
    /// Library, or Record's card. Focus goes back there, through Choose Another… too.
    locate_at: Option<(String, String)>,
    /// Files chosen for takes, being checked: one a take at most, in the order they were chosen.
    pub locating: Vec<Locating>,
    /// The take whose Check Again found its disk still not responding, pressed on its page: its
    /// panel says so in place of its words, until the take is no longer so.
    pub still_quiet: Option<String>,
    /// A take's page has handed its title to the toolbar: see the view's handoff.
    pub title_handed: std::cell::Cell<bool>,
    /// A movie's page folds its facts behind File Info, as its height asks.
    pub facts_folded: std::cell::Cell<bool>,
    /// Focus for the next frame: see `focus_soon`.
    focus_next: Option<(String, bool)>,
    /// Focus handed to a toast's button as its new row waits to fade in, with the clock it was
    /// asked at: see `focus_toast`.
    toast_owed: Option<(String, bool, f64)>,
    /// The takes Move Again is moving out of their stage, off the main thread: one move at a time
    /// each, with the clock when it started. Their Move Again says "Moving…" and does nothing
    /// until the move answers.
    pub moving: Vec<(String, f64)>,
    /// Takes whose file Rename is renaming, off the main thread (`Engine::rename`), each with the
    /// clock when it started and whether its toast has said so: what acts on its file waits for
    /// it, and a quit does too.
    pub renaming_file: Vec<(String, f64, bool)>,
    /// Takes taken out of the Library before its index was read: the index, read, doesn't list
    /// them again.
    early_out: Vec<String>,
    /// Takes whose file didn't play when Medio checked it, this launch or one before (each take's
    /// `may_not_play`, kept in the index): their row and page say it may not play, not that it
    /// plays from where it is.
    pub doubtful: Vec<String>,
    /// Why each take kept in its stage this session couldn't be moved out, Stop's or Move
    /// Again's, latest: one sentence, for the Last Take card's line under its warning.
    pub unmoved: Vec<(String, String)>,
    /// The launch's word on takes it found but can't open yet, as it was worked out (`Found`).
    found: Option<Found>,
    /// Undo was asked with focus in the Library's list, or on the toast's Undo: the take's row
    /// takes it once it's back, as Finder selects what ⌘Z puts back. With its ring, and whether
    /// it was on Undo, which goes with its toast, and what had focus: focus moved since stays.
    undo_focus: Option<(bool, bool, Option<String>)>,
    /// A quit waiting only on the index shows its notice from then: a write that lands at once
    /// doesn't flash one.
    quit_note_at: Option<f64>,
    /// A quit already stopped once for an index that couldn't be written: the next one goes, since
    /// the files themselves are safe.
    pub(crate) quit_anyway: bool,
    /// The index couldn't be written: its own alert, with Retry, until a write lands. Kept apart
    /// from `alert`, so dismissing or replacing that one never takes the Retry with it.
    pub index_alert: Option<Notice>,
    /// The index alert's toast was closed; its strip in the Library stays.
    pub index_toast_hidden: bool,
    /// Retry was pressed and the write it started hasn't answered: Retry reads "Retrying…" until
    /// it does. When (on the poll clock) the demo's write fails again, and whether the answer is
    /// said aloud: not when the toast's own Retry asked, as its words, a live region, say it.
    pub retrying: Option<(f64, bool)>,
    /// What the index's last failure said, for the demo's Retry to fail with again.
    index_failure: Option<Failure>,
    /// Where the index on disk lists each take, by its id: as read at launch, then as each write
    /// that lands has it, an older one landing while a newer is queued too. A take it lacks is
    /// one a quit now leaves out; one it has elsewhere (found again, or renamed), one the next
    /// launch looks for where it was. None until the index has been read.
    pub on_disk: Option<library::Listing>,
    /// Takes whose file couldn't carry its own entry (`library::tag`): only the index lists them.
    pub untagged: Vec<String>,
    /// Takes recorded and saved since Medio opened: the index's alert says "Saved, but…" only
    /// where it couldn't list one of these, not a take a folder's look or a launch found.
    pub made: Vec<String>,
    /// The folders the preferences on disk name, which the next launch looks in for takes.
    remembered: Vec<PathBuf>,
    /// The last write of the preferences failed: why.
    prefs_failure: Option<Failure>,
    /// A quit already stopped once for preferences that couldn't be written: the next one goes.
    leave_unsaved: bool,
    /// Settings' Try Again wrote the preferences: Settings says how that went, so the main
    /// window doesn't say it too.
    prefs_retried: bool,
    /// The quit alert was asked by Quit Anyway: Stop and Quit goes on past the settings too.
    quit_waives: bool,
    /// The picks, display, kind and mode a start failure's alert speaks of: changing any makes
    /// its words out of date, so it goes.
    start_scope: Option<(Vec<String>, Option<u32>, Kind, Mode)>,
    /// The bare toast shows its words: its Details was pressed. Its title, so another notice
    /// comes in bare.
    pub notice_open: Option<String>,
    /// A Locate refusal waiting for its answer that a notice raised since took the toast from,
    /// with whether its words were open: the next poll puts it back in front.
    held: Option<(Notice, Option<String>)>,
    /// A notice raised while a Locate refusal waited for its answer: shown once that's
    /// answered, closed or its page is left. Or what a put-back said as it landed behind a newer
    /// Undo's toast (see `behind_undo`): shown once that toast closes.
    behind: Option<Notice>,
    /// Whether a newer Undo's toast is only set aside while a put-back says it landed
    /// (`behind_undo`): it's back in front once that's said, so focus isn't sent to what it hides.
    undo_in_front: bool,
    /// Each folder look's way in, Open System Settings and Try Again, that a newer toast took
    /// the place of, one per folder: the latest comes back once nothing else is showing, then
    /// the one before, and each goes only by its own Try Again or close box, or the next look in
    /// its folder. The way back from System Settings isn't lost to whatever was said meanwhile.
    retry: Vec<Notice>,
    /// An Undo's toast that can't act yet (an earlier take is still being put back), that a newer
    /// toast took the place of: it comes back once nothing else is showing, ahead of a folder's
    /// way in. Ready by then, it has its 10 seconds from then, and VoiceOver is told so once.
    parked: Option<Notice>,
    /// A recovery's alert for files the Library doesn't list (their Show in Finder), that a newer
    /// alert took the place of before it was dismissed: back once that one goes. Nothing else
    /// leads to those files, so the Library's strip under the newer one keeps it meanwhile.
    pub alert_behind: Option<Notice>,
    /// The takes the unlisted recovery standing says, the alert or the one behind a newer alert:
    /// a folder read later with more of its own joins them (`unfinished`).
    recoveries: Vec<library::Recovered>,
    /// The folders' looks on their way (File › Add Recordings from Folder…, or Try Again), each
    /// on its own thread, and when to say each: only one that takes a while, a slow share say, is
    /// said, so a quick one doesn't flash a toast. Infinite once said; its toast stays until what
    /// it found replaces it. One folder has one look at a time.
    looking: Vec<(PathBuf, f64)>,
    /// A demo scene's later step, and when: a toast raised once the page has been laid out, as
    /// one a take's Stop raises is.
    pub demo_later: Option<(f64, fn(&mut State))>,
    /// A demo's Move Again, answered when the clock reaches its time: a moment, as a move on a
    /// slow disk takes, so its Moving… is seen.
    demo_move: Option<(f64, String)>,
    /// How a demo's Move Again fails, in a scene that shows it: as on a disk still full (None),
    /// or as though its file went from the stage meanwhile (the way it went).
    pub demo_stuck: Option<Option<library::Gone>>,
    /// In the demo, a file found gone as Move Again looks is as though another file had been put
    /// in its place, which went out to its name and couldn't be put back (`library::Displaced`).
    pub demo_displaced: bool,
    /// When the window last went from Record to another page (`clock`): a toast up then fades
    /// into its place on the new page, as Record's faded where it was, rather than rise to it.
    pub left_record: f64,
    /// When the window last went to Record from another page (`clock`): the toast over the page
    /// left goes at once then, so that it's never over Record's button as it comes in. Its empty
    /// region stays 0.5 s; then the next poll lets it go, with this back at never.
    pub entered_record: f64,
    /// Where focus goes once a take is in the Trash, and whether it goes from anywhere (its page
    /// closed) or only from the take's row or card. Applied at the next poll. Then where it goes
    /// from the take's row under the sidebar's Recent, which keeps it in the sidebar.
    trash_focus: Option<(String, String, bool, String)>,
    /// What the menu-bar item's menu showed last: its alert, its fix for a blocked Start, its
    /// folder item's words, and whether its icon flags a failure. Empty words at first, so the
    /// first poll builds the menu with the folder as Settings have it.
    tray_shown: (Option<String>, Option<String>, &'static str, bool),
    /// Room left on the volumes holding the folders takes go to, as read last, off the UI thread
    /// (`Engine::sample_room`), and the folders being read now, with when each was asked.
    room: std::collections::HashMap<PathBuf, Option<u64>>,
    room_asked: Vec<(PathBuf, f64)>,
    /// When the Record page last asked for the room left.
    room_t: f64,
    /// The display the area editor last asked for a picture of, and when.
    area_asked: Option<(u32, f64)>,
    /// What the app chips last showed (the take above them, and audio or screen), so a change
    /// that shrinks their room brings a picked chip back into view.
    chips_shown: Option<(Option<String>, Kind)>,
    /// A picked chip to scroll into view once the page that holds it has been laid out.
    reveal_chip: Option<(String, f64)>,
    /// The take the Record page shows after a save, until the next take or a source change.
    pub last_take: Option<String>,
    /// The last take moved to the Trash, for Undo (⌘Z).
    pub undo: Option<Trashed>,
    /// The take Undo is putting back, until its file is: apart from `undo`, so a take trashed
    /// meanwhile, whose Undo that is now, doesn't lose it.
    pub restoring: Option<Trashed>,
    /// A take just saved while the Library shows, lit until the poll clock passes the time.
    pub fresh: Option<(String, f64)>,
    /// The last take's card's Copy shows a check, "Copied" in its help, until the poll clock
    /// passes this: a notice there would cover the card it acknowledges.
    pub copied_until: Option<f64>,
    /// The last take's card holds Move Again's room, as "Moved", for the take just moved out
    /// while the card showed, until the poll clock passes this and the pointer is off the card's
    /// row: what's beside it doesn't slide under a pointer that pressed it, as Safari keeps its
    /// tabs' widths until the pointer leaves the tab bar.
    pub moved_held: Option<(String, f64)>,
    /// The take whose Move Again last answered with Moving… drawn, and when: a button of its still
    /// there, as a move that couldn't be leaves it, says Move Again again once Moving… has gone
    /// (`ui::move_again`).
    pub move_answered_at: Option<(String, f64)>,
    /// This frame's poll brought a toast, took one away or changed what one says, and so animates
    /// its commit, as a click would: the pages land the rest of what changes in it at once
    /// (`ui::lands`), so no line, row or panel draws its old and new words over each other.
    pub toast_came: bool,
    /// What the toast on Record's page at rest said as the last poll ended: its title, and which
    /// notice it was. None elsewhere, while a take runs, or with no toast there.
    pub toast_seen: Option<(String, Shown)>,
    /// When a toast last left Record's page at rest (`clock`), however it went: the page keeps the
    /// room it made for it while it fades, then it springs back, and the band and readout with it.
    pub room_back: f64,
    /// The take Move Again last moved out while its card showed: in a card too narrow for Move
    /// Again beside the take's title, its row of buttons went under the title, and stays there.
    pub moved_card: Option<String>,
    /// A Library alert strip's Copy Details says "Copied" until the poll clock passes this: the
    /// strip's key ("alert" or "index"), and when.
    pub details_copied: Option<(String, f64)>,
    /// The newest failure macOS said something about, for Help › Copy Last Error Details: a
    /// toast's details go with it, and this keeps them in reach from the keyboard and VoiceOver.
    /// A later failure that's Medio's own words only leaves it as it is.
    pub last_error: Option<String>,
    /// A movie's File Info, folded under its player where the page has no room for it, is open.
    pub facts_open: bool,
    /// A screen take of picked apps: the display it records, and the picked apps it leaves out
    /// for having no window there, as they stood at Start. The live source card says both.
    pub take_scope: Option<(String, Vec<String>)>,
    /// The picked apps as they stood at Start, which the take is named for once the capture says
    /// which it found: a newer look at the windows mustn't name it.
    take_picked: Vec<WindowedApp>,
    /// The last look at each picked app, kept while a newer one misses it: an app picked a while
    /// ago that the capture finds still has a name and an icon.
    pub picked_seen: Vec<WindowedApp>,
    /// The Library list's top is scrolled above its page, so a take saved now, which lands at
    /// the top, would be out of sight. The view sets it.
    pub list_scrolled: std::cell::Cell<bool>,
    /// How wide the Library rows' title and facts column is (the rows share it), as last laid out.
    pub facts_w: std::cell::Cell<f32>,
    /// The height a notice along the Library's foot takes, with its margin and a gap over it:
    /// the list ends above it, so no row sits behind the notice. On a take's page, what a
    /// standing alert's toast adds to the page's foot. 0 with none. The view sets it.
    pub toast_room: std::cell::Cell<f32>,
    /// That take's row once its glow fades: drawn selected while it keeps focus, as Finder keeps
    /// a new file selected, so it's plain which row Return and Space act on.
    pub selected: Option<String>,
    /// Stop was pressed from the Library's toolbar with focus on it: that button goes with the
    /// take, so focus waits in the list, and the saved row takes it once it shows.
    pub follow: bool,
    /// The take being renamed, and where its field is: one field at a time holds focus.
    pub renaming: Option<(String, RenameAt)>,
    pub rename_edit: TextEdit,
    /// The Library's search field and its All / Audio / Screen scope.
    pub search: TextEdit,
    pub filter: Filter,
    pub icons: HashMap<PathBuf, Image>,
    pub image_cache: Option<ImageCache>,
    /// Medio's own icon, for the quit alert as NSAlert carries it.
    pub own_icon: Option<Image>,
    pub engine: Engine,
    pub waker: Option<Waker>,
    pub tray: Option<Tray>,
    /// A scripted capture (scenes, `--demo`), so nothing real is recorded.
    pub demo: bool,
    /// The recording shortcut is registered: false when another app held it at launch.
    pub hotkey_bound: bool,
    /// The date "Today", "Yesterday" and Recent count from: kept from launch, and moved on at local
    /// midnight, so a Medio left in the menu bar overnight doesn't call yesterday "Today".
    pub now: i64,
    pub clock: f64,
    /// When the launch asked for the Library (its index read, its folders looked through), until
    /// that answers: its page says it's loading, not that there's nothing in it.
    pub reading: Option<f64>,
    /// Folders the launch hadn't read by the time it showed the Library (a share slow to answer,
    /// or not answering): the Library says so over its rows until each is read.
    pub deferred: Vec<PathBuf>,
    /// Takes found in a folder the launch read whose row's folder it hasn't ([`library::Loaded::copies`]):
    /// a copy each away take's page offers while its disk isn't responding ([`Self::copy_of`]).
    pub copies: Vec<Recording>,
    pub last_play_time: f64,
    /// App icons still rasterizing; the view rebuilds when this drops.
    pub icons_pending: usize,
    /// A scripted playhead for scenes: (recording id, seconds).
    pub demo_position: Option<(String, f64)>,
}

pub fn init() -> State {
    // A scene is sample data, with --demo or without: nothing it does reaches this Mac's Library
    // index or settings, however the flags were read.
    let scene = std::env::args().any(|a| a == "--scene" || a.starts_with("--scene="));
    let demo = rune::is_headless() || scene || rune::extra_args().iter().any(|a| a == "--demo");
    // Scenes are deterministic: they start from the defaults, not this Mac's choices.
    let prefs = if demo { Prefs::default() } else { crate::prefs::load() };
    let remembered = if demo { Vec::new() } else { prefs.folders() };
    let mut s = State {
        screen: Screen::Record,
        sidebar: PaneState::new(224.0).range(200.0, 300.0),
        mode: Mode::EntireMac,
        area: false,
        area_edit: None,
        apps: Vec::new(),
        picked: Vec::new(),
        prefs: prefs.clone(),
        saved_prefs: prefs,
        quality_open: false,
        display_open: false,
        permission: Permission::Unknown,
        mic_permission: Permission::Unknown,
        inputs: Vec::new(),
        audio_mic: false,
        mic_asking: false,
        screen_allowed: None,
        screen_asked: false,
        displays: Vec::new(),
        windows: Vec::new(),
        screen_picked: Vec::new(),
        thumbs: HashMap::new(),
        preview: Pixels::new(),
        preview_size: None,
        area_shot: Pixels::new(),
        area_shot_of: None,
        rec: Rec::Idle,
        scope: Scope::new(),
        listen: crate::listen::Listen::new(),
        library: Vec::new(),
        playback: None,
        scrub: None,
        trim: None,
        notice: None,
        alert: None,
        quitting: false,
        quit_ask: false,
        use_ask: None,
        reviews: Vec::new(),
        locate_at: None,
        locating: Vec::new(),
        still_quiet: None,
        focus_next: None,
        toast_owed: None,
        moving: Vec::new(),
        renaming_file: Vec::new(),
        early_out: Vec::new(),
        doubtful: Vec::new(),
        unmoved: Vec::new(),
        found: None,
        undo_focus: None,
        title_handed: std::cell::Cell::new(false),
        facts_folded: std::cell::Cell::new(false),
        quit_from: None,
        quit_note_at: None,
        quit_anyway: false,
        index_alert: None,
        index_toast_hidden: false,
        retrying: None,
        index_failure: None,
        on_disk: None,
        untagged: Vec::new(),
        made: Vec::new(),
        remembered,
        prefs_failure: None,
        leave_unsaved: false,
        prefs_retried: false,
        quit_waives: false,
        start_scope: None,
        notice_open: None,
        held: None,
        behind: None,
        undo_in_front: false,
        retry: Vec::new(),
        parked: None,
        alert_behind: None,
        recoveries: Vec::new(),
        looking: Vec::new(),
        demo_later: None,
        demo_move: None,
        demo_stuck: None,
        demo_displaced: false,
        left_record: f64::NEG_INFINITY,
        entered_record: f64::NEG_INFINITY,
        trash_focus: None,
        tray_shown: (None, None, "", false),
        room: std::collections::HashMap::new(),
        room_asked: Vec::new(),
        room_t: f64::NEG_INFINITY,
        area_asked: None,
        chips_shown: None,
        reveal_chip: None,
        last_take: None,
        undo: None,
        restoring: None,
        fresh: None,
        copied_until: None,
        moved_held: None,
        move_answered_at: None,
        toast_came: false,
        toast_seen: None,
        room_back: f64::NEG_INFINITY,
        moved_card: None,
        details_copied: None,
        last_error: None,
        facts_open: false,
        take_scope: None,
        take_picked: Vec::new(),
        picked_seen: Vec::new(),
        list_scrolled: std::cell::Cell::new(false),
        facts_w: std::cell::Cell::new(0.0),
        toast_room: std::cell::Cell::new(0.0),
        selected: None,
        follow: false,
        renaming: None,
        rename_edit: TextEdit::new(""),
        search: TextEdit::new(""),
        filter: Filter::All,
        icons: HashMap::new(),
        image_cache: None,
        own_icon: None,
        engine: Engine::new(demo),
        waker: None,
        tray: None,
        demo,
        hotkey_bound: true,
        now: format::now_unix(),
        clock: 0.0,
        reading: None,
        deferred: Vec::new(),
        copies: Vec::new(),
        last_play_time: 0.0,
        icons_pending: 0,
        demo_position: None,
    };
    if demo {
        crate::demo::fill(&mut s);
    }
    s
}

pub fn setup(s: &mut State, waker: Waker) {
    let cache = ImageCache::new(waker.clone());
    s.own_icon = Some(cache.load_scaled(&include_bytes!("../../assets/Medio-1024.png")[..], 48.0, 2.0));
    s.image_cache = Some(cache);
    s.engine.set_waker(waker.clone());
    s.waker = Some(waker);
    let paths: Vec<PathBuf> = s
        .apps
        .iter()
        .filter_map(|a| a.app_path.clone())
        .chain(s.windows.iter().filter_map(|w| w.app_path.clone()))
        .chain(s.library.iter().flat_map(|r| r.apps.clone()))
        .collect();
    for p in paths {
        s.ensure_icon(&p);
    }
    if s.demo {
        // Scenes are deterministic: draw every icon in the first frame.
        for image in s.icons.values().chain(&s.own_icon) {
            let _ = image.wait();
        }
        return;
    }
    s.engine.watch_apps();
    s.engine.load_library(s.prefs.folders());
    s.reading = Some(s.clock);
    if let Some(chord) = s.prefs.shortcut()
        && let Err(e) = crate::bind_shortcut(Some(&chord))
    {
        // Another app holds it: say so once, and let Settings record another.
        s.hotkey_bound = false;
        let keys = chord.keycaps().concat();
        crate::update_settings(|st, _| st.recorder.mark_unregistered());
        s.alert(&format!("{keys} is taken"), &format!("{e}. Choose another shortcut in Medio › Settings (⌘,)."), None);
    }
    s.tray = crate::tray::create(s.engine.post(), s.hotkey().as_deref());
}

impl State {
    pub fn recording(&self) -> Option<&Recording> {
        match &self.screen {
            Screen::Detail(id) => self.library.iter().find(|r| &r.id == id),
            _ => None,
        }
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.rec, Rec::Recording(_))
    }

    pub fn busy(&self) -> bool {
        !matches!(self.rec, Rec::Idle)
    }

    pub fn icon(&self, path: &Path) -> Option<&Image> {
        self.icons.get(path)
    }

    pub fn ensure_icon(&mut self, path: &Path) {
        if self.icons.contains_key(path) {
            return;
        }
        if let Some(cache) = &self.image_cache {
            self.icons.insert(path.to_path_buf(), cache.app_icon(path, 64.0));
        }
    }

    pub fn open(&mut self, screen: Screen) {
        // Locate's question is about the page it was asked on: it goes with it.
        if screen != self.screen {
            // A trim is the page's: it goes with it, unless it's being saved.
            if self.trim.as_ref().is_some_and(|t| t.saving.is_none() && screen != Screen::Detail(t.id.clone())) {
                self.trim = None;
            }
            self.use_ask = None;
            // Where Locate was is on the page left: a refusal's Choose Another… goes with it. So is
            // what a toast that follows gives focus back to: closed here, the page's own first.
            self.locate_at = None;
            for n in self.notice.iter_mut().chain(&mut self.behind).chain(&mut self.retry).chain(&mut self.parked) {
                n.from = None;
            }
            if self.notice.as_ref().is_some_and(|n| n.paged.is_some()) {
                self.notice = None;
                self.notice_open = None;
            }
        }
        // The one showing and those waiting to (behind a refusal or an Undo, or a folder's way
        // in): each shows on the page it's opened on, so each is said for that page.
        for n in self.notice.iter_mut().chain(&mut self.behind).chain(&mut self.retry).chain(&mut self.parked) {
            // On its take's page, it says what that page doesn't, or calls the take "it"; off it,
            // it says the rest, or names the take.
            n.follow(&screen);
            // Out of the Library, a saved take's notice no longer explains a list that isn't there.
            if screen != Screen::Library && let Some(why) = n.context.take() {
                let cut = format!(" · {why}");
                n.detail = n.detail.trim_end_matches(cut.as_str()).to_owned();
                n.spoken = n.spoken.take().map(|spoken| spoken.trim_end_matches(format::said(&cut).as_str()).to_owned());
            }
        }
        if let Screen::Detail(id) = &screen {
            if self.playback.as_ref().is_some_and(|p| &p.id != id) {
                self.stop_playback();
            }
            // Its page says why it stopped: the alert about it has been seen.
            if self.alert.as_ref().is_some_and(|n| n.action.as_ref() == Some(&NoticeAction::Take(id.clone()))) {
                self.dismiss_alert();
            }
            // A movie shows its first frame before it plays.
            if !self.demo && self.library.iter().any(|r| &r.id == id && r.is_video()) {
                let id = id.clone();
                self.ensure_player(&id);
            }
        }
        self.close_popups();
        // Words opened on one page stay there: on the next the toast takes its own form, and a
        // passing one goes a little later, as when they're closed.
        if screen != self.screen && let Some(title) = self.notice_open.clone() {
            self.toggle_notice_details(&title);
        }
        if self.screen == Screen::Record && screen != Screen::Record {
            self.left_record = self.clock;
        }
        if screen == Screen::Record && self.screen != Screen::Record {
            self.entered_record = self.clock;
        }
        self.screen = screen;
    }

    /// Open a take's page and put focus on its Play button, whose name says the title: the
    /// page reads from there, not from wherever focus last was. The ring shows when keys opened it.
    pub fn open_take(&mut self, id: &str, tx: &mut Tx) {
        self.open(Screen::Detail(id.to_owned()));
        let away = self.library.iter().any(|r| r.id == id && r.gone.is_some());
        tx.focus(if away { self.away_lead(id) } else { "detail-play" }, tx.by_keys() || tx.focus_visible());
    }

    /// Whether the take's file is still where it was saved, looked at now, before anything acts
    /// on it. One that isn't is marked so, and `doing` (a toast's title) says what couldn't be.
    pub fn verify(&mut self, id: &str, doing: Option<&str>) -> bool {
        let Some(r) = self.library.iter().find(|r| r.id == id) else { return false };
        let gone = match (self.demo, r.gone) {
            (true, gone) => gone,
            (false, _) => self.engine.check(r).err(),
        };
        let words = gone.map(|g| g.words(&r.path));
        self.mark_gone(id, gone);
        if let (Some(words), Some(doing)) = (words, doing) {
            self.notify(doing, &words, None, true);
        }
        gone.is_none()
    }

    /// Show in Finder, for the take's own file only: looked at now, as [`verify`](Self::verify)
    /// does. One Medio isn't allowed to read is still in its place, and Finder shows it, for its
    /// Get Info.
    pub fn reveal_take(&mut self, id: &str, tx: &mut Tx) {
        // Mid-rename or mid-move, its file is on its way to its new place: looked at now, it would
        // seem gone. It's shown once it's there.
        if self.still_renaming(id) || self.still_moving(id) {
            return;
        }
        let Some(r) = self.library.iter().find(|r| r.id == id) else { return };
        let gone = if self.demo { r.gone } else { self.engine.check(r).err() };
        let (path, words) = (r.path.clone(), gone.filter(|g| !g.there()).map(|g| g.words(&r.path)));
        self.mark_gone(id, gone);
        match words {
            Some(words) => self.notify("Couldn’t show it in Finder", &words, None, true),
            None => {
                let _ = tx.reveal_path(&path);
            }
        }
    }

    /// Copy: the take's own file on the pasteboard, for Finder, Mail or Messages.
    pub fn copy_take(&mut self, id: &str, tx: &mut Tx) {
        if self.copy_file(id, tx) {
            self.copied(id, "Copied", "Paste the file into Finder, Mail or Messages.", tx);
        }
    }

    /// Copy Path (⌥⌘C): where the take's file is, as text, as Finder's Copy as Pathname has it,
    /// for a terminal, a script or another app's Open. Looked at now, as Show in Finder does: one
    /// Medio can't read is still there, and its path is copied; one that isn't where it was
    /// saved says why, and nothing is.
    pub fn copy_path(&mut self, id: &str, tx: &mut Tx) {
        // Mid-rename or mid-move, the path is on its way to another.
        if self.still_renaming(id) || self.still_moving(id) {
            return;
        }
        let Some(r) = self.library.iter().find(|r| r.id == id) else { return };
        let gone = if self.demo { r.gone } else { self.engine.check(r).err() };
        let (path, words) = (r.path.clone(), gone.filter(|g| !g.there()).map(|g| g.words(&r.path)));
        self.mark_gone(id, gone);
        match words {
            Some(words) => self.notify("Couldn’t copy its path", &words, None, true),
            None => {
                tx.copy(path.to_string_lossy().into_owned());
                self.copied(id, "Path Copied", &format::tilde(&path), tx);
            }
        }
    }

    /// A Copy's toast, which gives focus back where it was pressed as it closes: its button, its
    /// row, or from a page with nothing focused, its Play.
    fn copied(&mut self, id: &str, title: &str, detail: &str, tx: &mut Tx) {
        let from = self.focus_key(tx).filter(|f| f != "close" && !f.starts_with("notice-")).or_else(|| match &self.screen {
            Screen::Detail(_) => Some("detail-play".to_owned()),
            Screen::Library => Some(format!("take-{id}")),
            _ => None,
        });
        self.notify(title, detail, None, false);
        if let Some(n) = &mut self.notice {
            n.from = from;
        }
    }

    /// The take's own file on the pasteboard, said by the caller; one not there says why. Whether
    /// it was copied.
    pub fn copy_file(&mut self, id: &str, tx: &mut Tx) -> bool {
        // Copy is off while its file is away: ⌘C does no more than its button.
        if self.library.iter().any(|r| r.id == id && r.gone.is_some()) {
            return false;
        }
        if self.still_renaming(id) || self.still_moving(id) {
            return false;
        }
        if !self.verify(id, Some("Couldn’t copy it")) {
            return false;
        }
        let Some(r) = self.library.iter().find(|r| r.id == id) else { return false };
        tx.copy_rich(rune::ClipboardContent::new(r.title.clone()).with_files([r.path.clone()]));
        true
    }

    /// The take's file, for a drag: only while it's where it was saved and still the take, looked
    /// at as the drag starts. Not while it's on its way to a new name or folder, nor while its
    /// disk doesn't answer, where Finder would wait on it too: then the take is marked away, and
    /// it's said why nothing went ([`Msg::Undragged`]).
    pub fn take_file(&self, id: &str) -> Option<PathBuf> {
        if self.is_renaming(id) || self.is_moving(id) {
            return None;
        }
        self.library.iter().find(|r| r.id == id && r.gone.is_none() && (self.demo || self.engine.drag_check(r).is_ok())).map(|r| r.path.clone())
    }

    /// From a take's page back to the Library, focus on that take's row: the list picks up where
    /// it was left, not at the top of the window.
    pub fn back_to_library(&mut self, tx: &mut Tx) {
        let from = match &self.screen {
            Screen::Detail(id) => id.clone(),
            _ => return,
        };
        self.open(Screen::Library);
        // The row it came from, scrolled into sight; when the search or filter hides that row,
        // the control that does, so focus never lands somewhere the user can't see.
        let ring = tx.by_keys() || tx.focus_visible();
        if self.visible().any(|r| r.id == from) {
            tx.focus(format!("take-{from}"), ring);
            tx.scroll_into_view(format!("take-{from}"));
        } else if !self.search.text.trim().is_empty() {
            tx.focus("library-search", ring);
        } else {
            tx.focus("library-filter", ring);
        }
    }

    /// A rename ended by a key: focus goes back to what started it (the pencil on a take's
    /// page, the row in the Library), not wherever the field's removal leaves it.
    pub fn end_rename(&mut self, tx: &mut Tx, commit: bool) {
        let Some((id, at)) = self.renaming.clone() else { return };
        if commit { self.commit_rename() } else { self.cancel_rename() }
        let to = match at {
            RenameAt::Title => "detail-rename".to_owned(),
            RenameAt::Row => format!("take-{id}"),
            RenameAt::Sidebar => format!("recent-{id}"),
            RenameAt::LastTake => "last-rename".to_owned(),
        };
        tx.focus(to, tx.by_keys() || tx.focus_visible());
    }

    pub fn close_popups(&mut self) {
        self.quality_open = false;
        self.display_open = false;
    }

    pub fn set_kind(&mut self, kind: Kind) {
        if self.busy() || self.prefs.kind == kind {
            return;
        }
        self.prefs.kind = kind;
        // Screen has no Microphone: it records the whole screen, and Audio gets it back.
        match kind {
            Kind::Screen if self.mode == Mode::Mic => {
                (self.mode, self.area, self.audio_mic) = (Mode::EntireMac, false, true);
            }
            Kind::Audio if std::mem::take(&mut self.audio_mic) && self.mode == Mode::EntireMac && !self.area => self.mode = Mode::Mic,
            _ => self.audio_mic = false,
        }
        self.last_take = None;
        self.area_edit = None;
        self.close_popups();
        self.follow_picks();
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.busy() || self.mode == mode || (mode == Mode::Mic && self.prefs.kind == Kind::Screen) {
            return;
        }
        self.mode = mode;
        self.last_take = None;
        self.area_edit = None;
        self.follow_picks();
    }

    /// Screen's Entire Screen (`false`) or Area (`true`), from either of them or Apps.
    pub fn set_area(&mut self, on: bool) {
        if self.busy() || (self.mode == Mode::EntireMac && self.area == on) {
            return;
        }
        self.mode = Mode::EntireMac;
        self.area = on;
        self.last_take = None;
        self.area_edit = None;
    }

    /// Screen › Apps goes where the picks are: with none of them on the display chosen, the
    /// display holding the most of their windows. A display picked by name that's gone stays
    /// picked, as everywhere, and nothing changes during a take.
    fn follow_picks(&mut self) {
        if self.busy() || self.prefs.kind != Kind::Screen || self.mode != Mode::Apps || self.display_missing() || !self.picked_apps().is_empty() {
            return;
        }
        let mut most: Vec<(u32, usize)> = Vec::new();
        for id in self.picked_away().iter().flat_map(|w| w.windows.iter().copied()) {
            match most.iter_mut().find(|m| m.0 == id) {
                Some(m) => m.1 += 1,
                None => most.push((id, 1)),
            }
        }
        // Ties go to the main display, then the first in the arrangement.
        let rank = |id: u32| self.displays.iter().position(|d| d.id == id).map(|i| (!self.displays[i].main, i));
        let best = most.iter().filter(|m| rank(m.0).is_some()).max_by(|a, b| a.1.cmp(&b.1).then_with(|| rank(b.0).cmp(&rank(a.0))));
        if let Some(&(id, _)) = best {
            self.prefs.display = Some(id);
            self.display_open = false;
        }
    }

    /// Why a take can't start now, if it can't. Permission macOS hasn't asked about yet
    /// doesn't block: pressing Record asks.
    pub fn blocker(&self) -> Option<Blocker> {
        let mic = self.mode == Mode::Mic;
        match self.prefs.kind {
            Kind::Audio if mic && self.mic_permission == Permission::Denied => {
                return Some(Blocker {
                    kind: Block::Permission,
                    title: "Not allowed yet".into(),
                    detail: MIC_WAY.into(),
                    hint: "Allow Medio in System Settings first".into(),
                });
            }
            Kind::Audio if mic && self.inputs.is_empty() && !self.demo => {
                return Some(Blocker {
                    kind: Block::NoMic,
                    title: "No microphone".into(),
                    detail: "Connect a microphone, a headset or an audio interface to record it.".into(),
                    hint: "Connect a microphone to record".into(),
                });
            }
            // A microphone picked by name that's gone: never a quiet switch to another one.
            Kind::Audio if mic && self.mic_missing() => {
                return Some(Blocker {
                    kind: Block::NoMic,
                    title: "No microphone".into(),
                    detail: "The microphone you chose isn’t connected. Reconnect it, or choose another microphone.".into(),
                    hint: "Choose a microphone above".into(),
                });
            }
            // The banner carries the step; the button's caption doesn't ask for a press it can't take.
            Kind::Audio if !mic && self.permission == Permission::Denied => {
                return Some(Blocker {
                    kind: Block::Permission,
                    title: "Not allowed yet".into(),
                    detail: HEAR_WAY.into(),
                    hint: "Allow Medio in System Settings first".into(),
                });
            }
            Kind::Screen if !self.demo && self.screen_asked && self.screen_allowed == Some(false) => {
                return Some(Blocker {
                    kind: Block::Permission,
                    title: "Not allowed yet".into(),
                    detail: SEE_WAY.into(),
                    hint: "Allow Medio in System Settings first".into(),
                });
            }
            // A display picked by name that's gone: never a quiet switch to another screen.
            Kind::Screen if self.display_missing() => {
                return Some(Blocker {
                    kind: Block::NoDisplay,
                    // The display menu and the source card say what happened; these say what's next.
                    title: "No display".into(),
                    detail: "The display you chose isn’t connected. Reconnect it, or choose another display.".into(),
                    hint: "Choose a display above".into(),
                });
            }
            Kind::Screen if self.screen_allowed == Some(true) && self.displays.is_empty() => {
                return Some(Blocker {
                    kind: Block::NoDisplay,
                    title: "No display found".into(),
                    detail: "Connect a display to record its screen.".into(),
                    hint: "Connect a display to record its screen".into(),
                });
            }
            _ => {}
        }
        if self.mode == Mode::Apps && self.picked_apps().is_empty() {
            // Picked, but every window of theirs is on another display: one problem, said once,
            // with the way out the source card offers.
            let away = self.picked_away();
            if !away.is_empty() {
                let names: Vec<&str> = away.iter().map(|w| w.name.as_str()).collect();
                let who = format::names(&names, 2);
                let here = self.display().map_or("this display".to_owned(), |d| d.name.split(" · ").next().unwrap_or(&d.name).to_owned());
                let (verb, has, whose) = match away.as_slice() {
                    [one] => ("isn’t", "has", format!("{}’s window", one.name)),
                    _ => ("aren’t", "have", "one of their windows".to_owned()),
                };
                return Some(Blocker {
                    kind: Block::Away,
                    title: format!("{who} {verb} on {here}").into(),
                    detail: format!("{who} {has} no window on {here}. Switch displays, or move {whose} there.").into(),
                    hint: format!("Switch displays, or move {whose} here").into(),
                });
            }
            // Picked, but with no window open in the last look: not a reason not to start, since
            // Start looks again and finds one opened since. The source card says so.
            if !self.picked_closed().is_empty() {
                return None;
            }
            return Some(Blocker {
                kind: Block::NoApp,
                title: "Choose an app".into(),
                detail: "Pick one or more apps on the Record page to record them.".into(),
                hint: "Pick one or more apps above".into(),
            });
        }
        None
    }

    /// The microphone picked from the menu is no longer connected.
    pub fn mic_missing(&self) -> bool {
        self.prefs.mic.as_ref().is_some_and(|uid| !self.inputs.is_empty() && !self.inputs.iter().any(|i| &i.uid == uid))
    }

    /// The microphone Audio › Microphone records: the one picked, else the Mac's input.
    pub fn mic(&self) -> Option<&InputDevice> {
        match &self.prefs.mic {
            Some(uid) => self.inputs.iter().find(|i| &i.uid == uid),
            None => self.inputs.iter().find(|i| i.default).or_else(|| self.inputs.first()),
        }
    }

    /// The microphone Microphone's waveform hears at rest: only on the Record page with nothing
    /// recording, once macOS has said Medio may hear it, since opening it unasked would ask. Never
    /// a Bluetooth one, which would put what it plays into call quality while the page shows, nor
    /// one that couldn't be heard, until the inputs change.
    pub fn listen_to(&self) -> Option<&InputDevice> {
        let at_rest = self.screen == Screen::Record && matches!(self.rec, Rec::Idle) && !self.quitting && !self.mic_asking;
        if !at_rest || self.prefs.kind != Kind::Audio || self.mode != Mode::Mic {
            return None;
        }
        if self.mic_permission != Permission::Granted || self.mic_missing() {
            return None;
        }
        self.mic().filter(|m| !m.bluetooth && self.listen.failed.as_ref() != Some(&m.uid))
    }

    /// The display picked from the menu is no longer connected.
    pub fn display_missing(&self) -> bool {
        self.prefs.display.is_some_and(|id| !self.displays.is_empty() && !self.displays.iter().any(|d| d.id == id))
    }

    /// The display a screen recording shows: the one picked, else the main one.
    pub fn display(&self) -> Option<&Display> {
        self.prefs
            .display
            .and_then(|id| self.displays.iter().find(|d| d.id == id))
            .or_else(|| self.displays.iter().find(|d| d.main))
            .or_else(|| self.displays.first())
    }

    /// The part of display `id` Screen › Area records: as it's being dragged, as last set, or
    /// the middle of the display.
    pub fn area_of(&self, id: u32) -> Area {
        match self.area_edit {
            Some((on, _, now)) if on == id => now,
            _ => self.prefs.areas.get(&id).copied().unwrap_or(Area::MIDDLE),
        }
    }

    /// The part of the display the next screen take records, in Area; None for all of it.
    pub fn screen_area(&self) -> Option<Area> {
        if self.prefs.kind != Kind::Screen || self.mode != Mode::EntireMac || !self.area {
            return None;
        }
        self.display().map(|d| self.area_of(d.id))
    }

    /// What the next screen take shows, sized as a display: the display, the area of it, or the
    /// part around the picked apps' windows.
    pub fn region(&self) -> Option<Display> {
        let d = self.display()?;
        if let Some(rect) = self.windows_rect() {
            return Some(d.part(rect));
        }
        Some(self.screen_area().map_or_else(|| d.clone(), |a| d.area(a)))
    }

    /// In Screen › Apps, the smallest part of the display holding every picked app's windows on
    /// it, in its points from its top-left corner: what a take of them is cut to, as Start finds
    /// them. None with nothing picked there.
    pub fn windows_rect(&self) -> Option<[f64; 4]> {
        if self.prefs.kind != Kind::Screen || self.mode != Mode::Apps {
            return None;
        }
        let d = self.display()?;
        let frames = self.windows.iter().filter(|w| self.screen_picked.contains(&w.key)).flat_map(|w| {
            w.windows.iter().zip(&w.frames).filter(|(on, _)| **on == d.id).map(|(_, f)| [f.x as f64, f.y as f64, f.w as f64, f.h as f64])
        });
        d.around(frames)
    }

    /// An app's icon path, from its window listing or, failing that, its audio listing.
    pub fn window_icon(&self, app: &WindowedApp) -> Option<PathBuf> {
        app.app_path.clone().or_else(|| {
            self.apps.iter().find(|a| a.bundle_id.is_some() && a.bundle_id == app.bundle_id).and_then(|a| a.app_path.clone())
        })
    }

    /// Room left where the next take will be saved, as read last off the UI thread: none where
    /// it hasn't been read yet, or a read has gone unanswered for [`ROOM_LATE`].
    pub fn free_space(&self) -> Option<u64> {
        if self.demo {
            return Some(DEMO_FREE);
        }
        let dir = self.prefs.folder(self.prefs.kind);
        if self.room_asked.iter().any(|(d, at)| *d == dir && self.clock - at > ROOM_LATE) {
            return None;
        }
        self.room.get(&dir).copied().flatten()
    }

    /// Asks for the room left on the volume holding `dir` (and `file`'s size), unless that's
    /// being read already: one read at a time for each folder.
    fn ask_room(&mut self, dir: PathBuf, file: Option<std::fs::File>) {
        if !self.room_asked.iter().any(|(d, _)| *d == dir) {
            self.room_asked.push((dir.clone(), self.clock));
            self.engine.sample_room(dir, file);
        }
    }

    /// A picture of display `id` for Screen › Area came (`Msg::Shot`): it draws from the next
    /// frame. Whether the page changes: only where it drew the sketch before, or the picture's
    /// size changed. One that couldn't be taken leaves the last, which the next may replace.
    fn shot(&mut self, id: u32, frame: Option<medio_screen::Frame>) -> bool {
        let Some(f) = frame.filter(|_| self.screen_allowed == Some(true)) else { return false };
        let of = Some((id, f.width, f.height));
        self.area_shot.set(f.width, f.height, f.rgba);
        std::mem::replace(&mut self.area_shot_of, of) != of
    }

    /// What a read of the room left found: kept for its folder, and the room on the take's volume
    /// where the take is in it, said as unavailable where the read couldn't say. The take's size
    /// only from a read it asked for itself: one asked for by the take before, answering after
    /// it's begun, has that take's. Whether what shows changes.
    fn roomed(&mut self, dir: PathBuf, free: Option<u64>, bytes: Option<u64>) -> bool {
        let asked = self.room_asked.iter().find(|(d, _)| *d == dir).map(|(_, at)| *at);
        self.room_asked.retain(|(d, _)| *d != dir);
        // Whether the Record page says it differently: the room in whole (or tenths of) GB, and
        // the minutes left under an hour. Other apps write all the time, so the bytes change on
        // nearly every read while what it says doesn't; the view reads the bytes as they are.
        let rate = self.bytes_per_second();
        let said = |f: Option<u64>| f.map(|f| (format::rough_bytes(f), (rate > 0.0).then(|| (f as f64 / rate / 60.0).floor()).filter(|m| *m < 60.0)));
        let mut changed = self.room.insert(dir.clone(), free).is_none_or(|was| said(was) != said(free));
        if let Rec::Recording(session) = &mut self.rec && session.draft.path.parent() == Some(dir.as_path()) {
            let own = asked.is_some() && asked == session.asking;
            changed |= session.room_late != free.is_none() || session.free != free;
            (session.free, session.room_late) = (free, free.is_none());
            if own {
                (session.checked, session.asking) = (asked, None);
                let sized = match bytes {
                    Some(bytes) => {
                        changed |= session.bytes != bytes;
                        session.bytes = bytes;
                        Some(true)
                    }
                    None => Some(false),
                };
                changed |= session.sized != sized;
                session.sized = sized;
            }
        }
        changed
    }

    /// Bytes a second the next recording will take, roughly.
    pub fn bytes_per_second(&self) -> f64 {
        match self.prefs.kind {
            Kind::Audio => self.prefs.audio.bytes_per_second(48_000.0),
            Kind::Screen => self.region().map_or(0.0, |d| self.prefs.video.bytes_per_second(&d)),
        }
    }

    pub fn ensure_thumb(&mut self, id: &str) {
        if self.demo || self.thumbs.contains_key(id) {
            return;
        }
        let Some(r) = self.library.iter().find(|r| r.id == id && r.is_video() && r.gone.is_none()) else { return };
        let mut request = Thumbnails::request(r.path.clone()).at((r.seconds * 0.25).min(2.0)).max_size(240);
        if let Some(w) = self.waker.clone() {
            request = request.waker(w);
        }
        self.thumbs.insert(id.to_owned(), request.start());
    }

    pub fn toggle_app(&mut self, key: &str) {
        if self.busy() {
            return;
        }
        let picked = match self.prefs.kind {
            Kind::Audio => &mut self.picked,
            Kind::Screen => &mut self.screen_picked,
        };
        if let Some(i) = picked.iter().position(|k| k == key) {
            picked.remove(i);
            self.scope.seen.borrow_mut().remove(key);
        } else {
            picked.push(key.to_owned());
            self.scope.seen.borrow_mut().insert(key.to_owned());
            self.follow_picks();
        }
    }

    /// The apps picked for the current kind, as (key, name, icon) in list order.
    pub fn picked_apps(&self) -> Vec<(String, String, Option<PathBuf>)> {
        match self.prefs.kind {
            Kind::Audio => self
                .apps
                .iter()
                .filter(|a| self.picked.contains(&a.key))
                .map(|a| (a.key.clone(), a.name.clone(), a.app_path.clone()))
                .collect(),
            Kind::Screen => self
                .windows_here()
                .filter(|w| self.screen_picked.contains(&w.key))
                .map(|w| (w.key.clone(), w.name.clone(), self.window_icon(w)))
                .collect(),
        }
    }

    /// The first picked app chip in the order the grid shows them, alphabetical.
    fn first_picked(&self) -> Option<String> {
        let mut picked: Vec<(String, &str)> = match self.prefs.kind {
            Kind::Audio => self.apps.iter().filter(|a| self.picked.contains(&a.key)).map(|a| (a.name.to_lowercase(), a.key.as_str())).collect(),
            Kind::Screen => {
                self.windows_here().filter(|w| self.screen_picked.contains(&w.key)).map(|w| (w.name.to_lowercase(), w.key.as_str())).collect()
            }
        };
        picked.sort();
        picked.first().map(|p| p.1.to_owned())
    }

    /// Screen apps picked but with no window on the display being recorded: a take leaves them out.
    pub fn picked_away(&self) -> Vec<&WindowedApp> {
        if self.prefs.kind != Kind::Screen || self.mode != Mode::Apps {
            return Vec::new();
        }
        let here = self.display().map(|d| d.id);
        self.windows.iter().filter(|w| self.screen_picked.contains(&w.key) && here.is_none_or(|d| w.on(d) == 0)).collect()
    }

    /// Screen apps picked whose every window has closed since: still picked, named as last seen,
    /// so one opened again before the next look is in the take. Start's own look decides.
    pub fn picked_closed(&self) -> Vec<&WindowedApp> {
        if self.prefs.kind != Kind::Screen || self.mode != Mode::Apps {
            return Vec::new();
        }
        self.picked_seen.iter().filter(|w| self.screen_picked.contains(&w.key) && !self.windows.iter().any(|n| n.key == w.key)).collect()
    }

    /// Every app with a window open, as Screen › Apps lists them: those on the display chosen
    /// first, then those only on others, each by name. Picking one of the others goes to its
    /// display when nothing picked is on this one.
    pub fn windows_listed(&self) -> Vec<&WindowedApp> {
        let here = self.display().map(|d| d.id);
        let mut all: Vec<&WindowedApp> = self.windows.iter().collect();
        all.sort_by_key(|w| (here.is_none_or(|d| w.on(d) == 0), w.name.to_lowercase()));
        all
    }

    /// Apps with a window on the display a screen recording shows: only those can be in it.
    pub fn windows_here(&self) -> impl Iterator<Item = &WindowedApp> {
        let here = self.display().map(|d| d.id);
        self.windows.iter().filter(move |w| here.is_some_and(|d| w.on(d) > 0))
    }

    /// The next recording's source name and app icons, or why it can't start.
    fn source(&self) -> Result<(String, Vec<PathBuf>), String> {
        match self.mode {
            Mode::EntireMac => Ok((
                match self.prefs.kind {
                    Kind::Audio => "Entire Mac".into(),
                    Kind::Screen if self.displays.len() > 1 => {
                        let name = |d: &Display| d.name.split(" · ").next().unwrap_or(&d.name).to_owned();
                        let area = if self.area { " Area" } else { "" };
                        self.display().map_or("Screen Recording".into(), |d| format!("{}{area}", name(d)))
                    }
                    Kind::Screen if self.area => "Screen Area".into(),
                    Kind::Screen => "Screen Recording".into(),
                },
                Vec::new(),
            )),
            Mode::Mic => match self.mic() {
                Some(input) => Ok((input.name.clone(), Vec::new())),
                None => Err("Connect a microphone to record it.".into()),
            },
            Mode::Apps => {
                let mut picked = self.picked_apps();
                // Every pick elsewhere in the last look, or closed since: the take is named for
                // them all until the capture's own look says which it found.
                if picked.is_empty() {
                    picked = self.picked_away().into_iter().chain(self.picked_closed()).map(|w| (w.key.clone(), w.name.clone(), self.window_icon(w))).collect();
                }
                let names: Vec<&str> = picked.iter().map(|p| p.1.as_str()).collect();
                let label = apps_label(&names).ok_or("Pick at least one app to record.")?;
                Ok((label, picked.into_iter().filter_map(|p| p.2).collect()))
            }
        }
    }

    pub fn toggle_record(&mut self, tx: &mut Tx) {
        match self.rec {
            // A quit is on its way, and a take begun now would be thrown away as it started: the
            // shortcut or a menu brings the window forward with the way to call the quit off.
            Rec::Idle if self.quitting => {
                crate::show_window();
                if self.quit_note_at.take().is_some() {
                    self.notice = Some(Self::quit_notice("Finishing the Library update…", "Medio quits as soon as it’s written."));
                }
            }
            Rec::Idle => self.start_recording(tx),
            Rec::Recording(_) => {
                // The live pill's buttons go with the take, however it's stopped (its Stop, the
                // shortcut, the menu): focus waits in the list rather than falling to Search.
                if matches!(tx.focused(), Some("live-stop" | "live-open")) {
                    match self.screen {
                        Screen::Library => {
                            self.follow = true;
                            tx.focus(if self.library.is_empty() { "library-show-recording" } else { "takes" }, tx.focus_visible());
                        }
                        // On a recording's page, to its first control, which stays: Play, or
                        // what brings its file back.
                        Screen::Detail(_) => tx.focus(self.page_focus(), tx.focus_visible()),
                        _ => {}
                    }
                }
                self.stop_recording();
                // A scripted take is saved at once.
                if let (Rec::Idle, Some(id)) = (&self.rec, self.last_take.clone()) {
                    self.land(&id, tx);
                }
            }
            Rec::Starting(_) | Rec::Stopping(_) => {}
        }
    }

    /// Focus left with the Library's Stop button: the new row has it, when it's in sight there and
    /// focus is still where Stop left it. Moved on since (Search, another row), it stays put.
    fn land(&mut self, id: &str, tx: &mut Tx) {
        let waiting = matches!(tx.focused(), Some("takes" | "library-show-recording" | "live-stop" | "live-open"));
        if std::mem::take(&mut self.follow) && waiting && self.screen == Screen::Library && self.fresh.as_ref().is_some_and(|(f, _)| f == id) {
            tx.focus_when_shown(format!("take-{id}"), true);
        }
    }

    fn start_recording(&mut self, tx: &mut Tx) {
        self.close_popups();
        // Picked apps the last look found elsewhere aren't a reason not to start: the capture
        // looks again as it begins, and says so if none of them is there after all. (The Record
        // page's button is off for it; this is the shortcut and the menus, which may have
        // moved a window since that look.)
        if let Some(b) = self.blocker().filter(|b| b.kind != Block::Away) {
            // The shortcut from another app, or a menu: Medio comes forward on Record with focus
            // on what fixes it, and says why there.
            self.fix_blocker(tx);
            let title = match (b.kind, self.prefs.kind) {
                (Block::Permission, Kind::Audio) if self.mode == Mode::Mic => "Medio can’t hear your microphone",
                (Block::Permission, Kind::Audio) => "Medio can’t hear your Mac",
                (Block::Permission, Kind::Screen) => "Medio can’t see your screen",
                _ => &b.title,
            };
            return self.notify(title, &b.detail, None, true);
        }
        let (source, apps) = match self.source() {
            Ok(t) => t,
            Err(e) => return self.notify("Nothing to record", &e, None, true),
        };
        match self.prefs.kind {
            // Asked first, so the take starts with the answer rather than silence while the
            // prompt is up. A yes starts it (`Msg::MicAnswered`); a no says the way.
            Kind::Audio if self.mode == Mode::Mic && self.mic_permission == Permission::Undetermined && !self.demo => {
                if self.mic_asking {
                    return;
                }
                let post = self.engine.post();
                if medio_tap::request_mic_permission(move |granted| post.send(Msg::MicAnswered(granted))) {
                    self.mic_asking = true;
                    return;
                }
            }
            Kind::Screen if !self.demo && self.screen_allowed != Some(true) => {
                if !self.screen_asked {
                    self.screen_asked = true;
                    if medio_screen::request_permission() {
                        self.screen_allowed = Some(true);
                    }
                }
                // Refused, or still asking: on Record with focus on the way to allow it, as the
                // next press would be.
                if self.screen_allowed != Some(true) {
                    self.screen_allowed = Some(false);
                    self.fix_blocker(tx);
                    return self.notify(
                        "Medio can’t see your screen",
                        SEE_WAY,
                        None,
                        true,
                    );
                }
            }
            _ => {}
        }
        let display = self.display().cloned();
        if self.prefs.kind == Kind::Screen && display.is_none() {
            // Found none once allowed to look: Record, with focus on what unblocks it.
            self.fix_blocker(tx);
            return self.notify("Nothing to record", "Medio can’t find a display.", None, true);
        }
        // Who the last look left out. Nothing is said yet: the capture's own look, as it starts,
        // decides who's in, and Started says so from another page.
        let left_out: Vec<String> = self.picked_away().iter().map(|w| w.name.clone()).collect();
        self.take_scope = (self.prefs.kind == Kind::Screen && self.mode == Mode::Apps)
            .then(|| display.as_ref().map(|d| (d.name.split(" · ").next().unwrap_or(&d.name).to_owned(), left_out.clone())))
            .flatten();
        let created = format::now_unix();
        self.last_take = None;
        self.cancel_rename();
        let video = self.prefs.video;
        let dir = self.prefs.folder(self.prefs.kind);
        let extension = match self.prefs.kind {
            Kind::Audio => self.prefs.audio.format.extension(),
            Kind::Screen => video.codec.extension(),
        };
        let path = library::fresh_path(&dir, &format!("{} {source}", format::stamp(created)), extension);
        let mut draft = Recording {
            id: format!("{created}-{}", path.file_stem().map(|s| s.to_string_lossy().len()).unwrap_or(0)),
            title: format!("{source}, {}", format::title_stamp(created, created)),
            path: path.clone(),
            source,
            mic: self.prefs.kind == Kind::Audio && self.mode == Mode::Mic,
            apps,
            created,
            seconds: 0.0,
            bytes: 0,
            format: self.prefs.audio.format,
            sample_rate: 48_000.0,
            audio: Some(self.prefs.audio),
            video: None,
            wave: Vec::new(),
            silent: false,
            stopped: None,
            file: None,
            disk: None,
            may_not_play: false,
            renamed: 0,
            gone: None,
        };
        // An area's take is sized as a display that big.
        let area = self.screen_area();
        if let (Kind::Screen, Some(d)) = (self.prefs.kind, &self.region()) {
            let (width, height) = video.output_size(d);
            draft.format = if video.codec.is_prores() { medio_tap::Format::Wav } else { medio_tap::Format::Aac };
            draft.audio = None;
            draft.video = Some(library::Video { codec: video.codec, width, height, fps: video.effective_fps(d), sound: video.audio, dropped: 0, sound_gaps: 0, sounds: None });
        }
        self.scope.reset();
        self.preview_size = None;
        self.stop_playback();
        if self.demo {
            self.rec = Rec::Recording(Session::new(None, draft));
            self.started();
            return;
        }
        match (self.prefs.kind, display) {
            (Kind::Screen, Some(d)) => {
                let target = match self.mode {
                    // Screen has no Microphone source (`set_kind`).
                    Mode::EntireMac | Mode::Mic => medio_screen::Target::Display(d.id),
                    Mode::Apps => {
                        // Every picked app, whatever the last look had: the capture's fresh look
                        // decides which are on the display, so one that just arrived is in. Their
                        // names and icons are kept as they are now, for naming the take.
                        let keys = &self.screen_picked;
                        self.take_picked = keys.iter().filter_map(|k| self.windows.iter().chain(&self.picked_seen).find(|w| &w.key == k).cloned()).collect();
                        medio_screen::Target::Apps {
                            display: d.id,
                            bundle_ids: keys.iter().filter(|k| !k.starts_with("pid:")).cloned().collect(),
                            pids: keys.iter().filter_map(|k| k.strip_prefix("pid:")?.parse().ok()).collect(),
                        }
                    }
                };
                self.engine.start_screen(target, draft.clone(), video, area);
            }
            _ => {
                let target = match self.mode {
                    Mode::EntireMac => medio_tap::Target::EntireMac,
                    Mode::Apps => medio_tap::Target::Apps(self.picked_apps().into_iter().map(|p| p.0).collect()),
                    // The one picked, or the Mac's input as the take starts.
                    Mode::Mic => medio_tap::Target::Microphone(self.prefs.mic.clone()),
                };
                self.engine.start_audio(target, draft.clone(), self.prefs.audio);
            }
        }
        self.rec = Rec::Starting(draft);
        self.update_tray();
    }

    /// A take is under way: an earlier start's failure has come right, and saying it still
    /// would contradict the REC beside it. One for the other kind's folder still stands.
    fn started(&mut self) {
        let kind = match &self.rec {
            Rec::Recording(session) if session.draft.video.is_some() => Kind::Screen,
            _ => Kind::Audio,
        };
        if self.alert.as_ref().is_some_and(|a| a.title == START_FAILED || a.action == Some(NoticeAction::Folder(kind))) {
            self.dismiss_alert();
        }
    }

    fn stop_recording(&mut self) {
        // However it ends, the take a quit asked about is gone.
        self.quit_ask = false;
        self.quit_waives = false;
        // Only a running take stops. One starting or saving keeps its state: a quit then waits
        // for it (Started stops it at once, Saved goes on to quit), never cuts it off.
        if !matches!(self.rec, Rec::Recording(_)) {
            return;
        }
        let Rec::Recording(session) = std::mem::replace(&mut self.rec, Rec::Idle) else { return };
        let title = session.draft.title.clone();
        match (session.capture, session.output) {
            (Some(capture), Some(output)) => {
                self.rec = Rec::Stopping(title);
                self.engine.stop(capture, output, session.draft);
            }
            _ => {
                // A scripted take: keep it in the list so the flow can be seen end to end.
                let mut take = session.draft;
                take.seconds = session.seconds;
                take.wave = library::wave_from_peaks(&session.peaks);
                take.bytes = (session.seconds * self.bytes_per_second()) as u64;
                self.saved(take);
            }
        }
        self.scope.reset();
        self.preview_size = None;
        self.update_tray();
    }

    pub fn saved(&mut self, take: Recording) {
        let stopped = take.stopped.clone();
        let (title, warn) = if take.no_sound() {
            ("Saved, but without sound".to_owned(), true)
        } else if take.sound_gaps() {
            ("Saved, but the sound skips".to_owned(), true)
        } else if take.silent {
            ("Saved, but it’s silent".to_owned(), true)
        } else {
            (format!("Saved “{}”", take.title), false)
        };
        let advice = if take.no_sound() && take.sound_turned_away() {
            Some("no sound could be saved; try a lower frame rate or quality")
        } else if take.sound_gaps() {
            Some("some sound couldn’t be saved; try a lower frame rate or quality")
        } else if take.silent {
            Some("nothing played, or Medio can’t hear the Mac yet")
        } else {
            None
        };
        // Its length as a clock for the eye, in words for VoiceOver, and no "·" read aloud.
        let size = format::bytes(take.bytes);
        let line = |length: String| std::iter::once(length).chain(std::iter::once(size.clone())).chain(advice.map(str::to_owned)).collect::<Vec<_>>().join(" · ");
        let (detail, spoken) = (line(format::clock(take.seconds)), line(format::spoken(take.seconds)));
        let id = take.id.clone();
        for p in &take.apps {
            let p = p.clone();
            self.ensure_icon(&p);
        }
        // Where it was saved: for a take still in its stage, the folder the stage is in.
        if let Some(dir) = library::meant_path(&take.path).as_deref().unwrap_or(&take.path).parent() {
            self.prefs.saved_in(dir);
        }
        self.made.push(id.clone());
        self.library.insert(0, take);
        self.ensure_thumb(&id);
        if !self.demo {
            self.engine.save_library(&self.library);
        }
        // The Record page shows the take in its own card, and the Library lights its new row;
        // elsewhere (or when it's silent) a notice says where it went.
        self.last_take = Some(id.clone());
        if let Some(why) = stopped {
            // Cut short: say how much was kept, wherever Medio is, until it's seen. On Record
            // the take's card says it too, so the alert stands for a user in another app.
            let seconds = self.library[0].seconds;
            // What macOS said when it stopped stays with the alert that replaces "Saving…".
            let system = self.alert.as_ref().filter(|a| a.action.is_none() && a.title == "Recording stopped early").and_then(|a| a.system.clone());
            self.alert("Recording stopped early", &format::kept(&why, seconds), Some(NoticeAction::Take(id)));
            if let Some(alert) = &mut self.alert {
                alert.spoken = Some(format::kept_spoken(&why, seconds));
                alert.system = system;
            }
            return;
        }
        // The kind filter and the search each say why the row isn't listed, so the notice names
        // the one control that hides it.
        let take = &self.library[0];
        let (kind, found) = (self.filter.keeps(take), self.visible_in(Filter::All).any(|r| r.id == id));
        let saved_to = if take.is_video() { "Screen" } else { "Audio" };
        let viewing = if self.filter == Filter::Audio { "audio" } else { "screen" };
        let why = match (kind, found) {
            (true, true) if self.list_scrolled.get() => Some("at the top of the list".to_owned()),
            (true, true) => None,
            (false, true) => Some(format!("saved to {saved_to}; you’re viewing {viewing} recordings")),
            (true, false) => Some("hidden by your search".to_owned()),
            (false, false) => Some(format!("saved to {saved_to}, and your search hides it")),
        };
        // On Record the take's own card says it was saved, unless it stands aside for the source
        // card's notes in a short window: then a notice does, as elsewhere.
        let slim = self.mode == Mode::Apps && self.scope.compact.get() && take.stopped.is_none();
        let why = match (&self.screen, why) {
            (Screen::Record, _) if slim && self.scope.take_squeezed(crate::ui::chips_least(self)) => None,
            (Screen::Record, _) => return,
            (Screen::Library, None) if !warn => return self.fresh = Some((id, self.clock + FRESH_SECONDS)),
            // Saved, but out of sight: say where, rather than seem to fail.
            (Screen::Library, Some(why)) => Some(why),
            _ => None,
        };
        let (detail, spoken) = match &why {
            Some(why) => (format!("{detail} · {why}"), format!("{spoken} · {why}")),
            None => (detail, spoken),
        };
        self.notify(&title, &detail, Some(NoticeAction::Take(id.clone())), warn);
        if let Some(n) = self.notice.as_mut().filter(|n| n.action == Some(NoticeAction::Take(id))) {
            n.spoken = Some(format::said(&spoken));
            n.context = why;
        }
    }

    /// A bare toast's Details: its words shown, or hidden again. A passing one stays while
    /// they're read, and goes a little after they're closed, not at once.
    pub fn toggle_notice_details(&mut self, title: &str) {
        if self.notice_open.as_deref() == Some(title) {
            self.notice_open = None;
            let clock = self.clock;
            if let Some(n) = self.notice.as_mut().filter(|n| n.title == title) {
                if n.until.is_finite() {
                    n.until = n.until.max(clock + 4.0);
                }
                n.answers = n.answers.map(|a| a.max(clock + 4.0));
            }
        } else {
            self.notice_open = Some(title.to_owned());
        }
    }

    /// Whether the toast shown has its words open with Details: Esc closes them before anything
    /// else. Not where it's in full anyway, or the words are another notice's.
    pub fn notice_details_open(&self) -> bool {
        self.notice_open.is_some() && *self.scope.toggle_toast.borrow() == self.notice_open
    }

    pub fn notify(&mut self, title: &str, detail: &str, action: Option<NoticeAction>, error: bool) {
        // A pending quit keeps its notice, and with it the one way to cancel.
        if self.quitting {
            return;
        }
        // One that sends Medio's user to System Settings or Finder stays for their way back. So
        // does one on a take macOS keeps Medio out of, whose way on is Files & Folders: until it
        // can open the take, or it's dismissed (`Notice::remedy`).
        let remedy = matches!(&action, Some(NoticeAction::Take(id)) if self.library.iter().any(|r| &r.id == id && r.gone == Some(library::Gone::Blocked)));
        let seconds = match &action {
            _ if remedy => f64::INFINITY,
            Some(NoticeAction::Rescan(_, way)) if way.out() => f64::INFINITY,
            Some(NoticeAction::MoveOut(_) | NoticeAction::Review(_)) => f64::INFINITY,
            Some(_) => 10.0,
            None => 6.0,
        };
        // A Locate refusal waiting for its answer keeps its place in front (see `poll`): this
        // is the toast until then, for its caller to finish.
        if self.held.is_none() && let Some(n) = self.notice.take_if(|n| n.paged.is_some()) {
            self.held = Some((n, self.notice_open.take()));
        }
        // One for the same thing (a take's Move Again again, failed) answers for the one before:
        // that one goes, showing or put by, rather than come back once this one is closed.
        self.retry.retain(|n| !same_subject(n.action.as_ref(), action.as_ref()));
        self.notice.take_if(|n| same_subject(n.action.as_ref(), action.as_ref()));
        self.keep_retry();
        self.notice = Some(Notice { title: title.into(), detail: detail.into(), spoken: None, action, error, until: self.clock + seconds, system: None, context: None, named: false, paged: None, place: None, paged_words: None, list: None, from: None, looking: None, answers: None, remedy, about: None });
        self.notice_open = None;
    }

    /// The toast showing, put by for a newer one to take its place when it mustn't go (see
    /// [`put_by`](Self::put_by)). Its words close with it, so the newer one doesn't come in open.
    fn keep_retry(&mut self) {
        let Some(n) = self.notice.take() else { return };
        let title = n.title.clone();
        self.notice = self.put_by(n);
        if self.notice.is_none() && self.notice_open.as_deref() == Some(title.as_str()) {
            self.notice_open = None;
        }
    }

    /// A toast a newer one takes the place of, kept when it mustn't go (`retry`): a folder
    /// look's way in, in place of any its folder had put by before; a look still on its way; a
    /// take's Move Again; the word on takes recovered at launch that aren't listed. Or an Undo
    /// (`parked`): one that can't act yet, or one that can, with the time it had left, which
    /// waits while it's put by. Any other comes back, to go or to wait behind.
    fn put_by(&mut self, mut n: Notice) -> Option<Notice> {
        let waits = self.restoring.is_some() && self.undo.is_some();
        let same = |a: &Notice, b: &Notice| same_subject(a.action.as_ref(), b.action.as_ref()) || a.looking.is_some() && a.looking == b.looking;
        match &n.action {
            Some(NoticeAction::Rescan(_, way)) if way.out() => {}
            Some(NoticeAction::MoveOut(_) | NoticeAction::Review(_)) => {}
            Some(NoticeAction::Recovered(_)) if n.until.is_infinite() => {}
            _ if n.remedy => {}
            None if n.looking.is_some() => {}
            Some(NoticeAction::Undo(_)) if waits => {
                self.parked = Some(n);
                return None;
            }
            // Its `until` is the seconds it had left while it's put by.
            Some(NoticeAction::Undo(_)) if self.undo.is_some() && n.until.is_finite() => {
                n.until = (n.until - self.clock).max(0.0);
                self.parked = Some(n);
                return None;
            }
            _ => return Some(n),
        }
        self.retry.retain(|r| !same(r, &n));
        self.retry.push(n);
        None
    }

    /// `n`, a toast another took the front from, waits behind it to show once it closes. One
    /// already waiting there is put by if it mustn't go: only one waits.
    fn wait_behind(&mut self, n: Option<Notice>) {
        let Some(n) = n else { return };
        if let Some(old) = self.behind.take() {
            let _ = self.put_by(old);
        }
        self.behind = Some(n);
    }

    /// The next look in `dir` answers for it: its last way in, and its word that it's on its
    /// way, showing or put by, go.
    fn forget_retry(&mut self, dir: &Path) {
        let ours = |n: &Notice| matches!(&n.action, Some(NoticeAction::Rescan(d, _)) if d == dir) || n.looking.as_deref() == Some(dir);
        self.retry.retain(|n| !ours(n));
        if self.notice.as_ref().is_some_and(ours) {
            self.notice = None;
        }
    }

    /// [`State::notify`] for a failure: Medio's words in the body, and what macOS said behind them.
    pub fn notify_failure(&mut self, title: &str, f: &Failure, action: Option<NoticeAction>) {
        if self.quitting {
            return;
        }
        self.notify(title, &f.words, action, true);
        if let Some(n) = &mut self.notice {
            n.system = f.system.clone();
            if let Some(details) = n.details() {
                self.last_error = Some(details);
            }
        }
    }

    /// A failure that stays until it's dismissed: a take that didn't start, stopped early or
    /// wasn't saved is news even to someone who was in another app when it happened. The
    /// menu-bar item carries it too.
    pub fn alert(&mut self, title: &str, detail: &str, action: Option<NoticeAction>) {
        // The settings' warning replaced unanswered: the next quit asks again.
        if self.alert.as_ref().is_some_and(|a| matches!(a.action, Some(NoticeAction::Unsaved(_)))) && !matches!(action, Some(NoticeAction::Unsaved(_))) {
            self.leave_unsaved = false;
        }
        // An unlisted recovery waits behind the newer alert, rather than go with it.
        let recovered = |a: &Notice| matches!(a.action, Some(NoticeAction::Recovered(_)));
        if self.alert.as_ref().is_some_and(recovered) && !matches!(action, Some(NoticeAction::Recovered(_))) {
            self.alert_behind = self.alert.take();
        }
        self.alert = Some(Notice { title: title.into(), detail: detail.into(), spoken: None, action, error: true, until: f64::INFINITY, system: None, context: None, named: false, paged: None, place: None, paged_words: None, list: None, from: None, looking: None, answers: None, remedy: false, about: None });
        self.notice_open = None;
        self.update_tray();
    }

    /// Whether the unlisted recovery `recoveries` says still stands: the alert, or under a newer
    /// one, not yet dismissed.
    fn recovery_standing(&self) -> bool {
        let files: Vec<PathBuf> = self.recoveries.iter().map(|m| m.to.clone()).collect();
        let said = Some(NoticeAction::Recovered(files));
        !self.recoveries.is_empty() && [&self.alert, &self.alert_behind].into_iter().flatten().any(|a| a.action == said)
    }

    /// The standing alert has gone: an unlisted recovery waiting behind it is back in its place.
    fn alert_closed(&mut self) {
        if self.alert.is_none() && let Some(a) = self.alert_behind.take() {
            self.alert = Some(a);
            self.notice_open = None;
        }
        self.update_tray();
    }

    /// [`State::alert`] for a failure: its words in the body, and what macOS said kept for Copy Details.
    pub fn alert_failure(&mut self, title: &str, f: &Failure, action: Option<NoticeAction>) {
        self.alert(title, &f.words, action);
        if let Some(a) = &mut self.alert {
            a.system = f.system.clone();
            if let Some(details) = a.details() {
                self.last_error = Some(details);
            }
        }
    }

    /// Focus on the standing alert's way out, wherever it's shown with its buttons: on Record,
    /// the last take's card when that's what it's about (its Show in Finder); otherwise the
    /// Library's strip, which always holds it, at its first button or its Dismiss. With no
    /// other alert, the index's Retry.
    pub fn focus_alert(&mut self, tx: &mut Tx) {
        let key = match &self.alert {
            // The take's card is in sight only at rest; mid-take the Library's alert is the way.
            // Away, its Show in Finder is unavailable, and its Play is Locate….
            Some(a) if self.screen == Screen::Record && !self.busy() && matches!(&a.action, Some(NoticeAction::Take(id)) if self.last_take.as_ref() == Some(id)) => {
                // Where it is but can't be read, Play is off and Show in Finder is the way.
                let away = self.last_take.as_ref().is_some_and(|id| crate::ui::away(self, id));
                return tx.focus_when_shown(if away { "last-play" } else { "last-reveal" }, true);
            }
            Some(a) => self.alert_key(a),
            None if self.index_alert.is_some() => "index-retry",
            None => return,
        };
        if self.screen != Screen::Library {
            self.open(Screen::Library);
        }
        tx.focus_when_shown(key, true);
    }

    /// The Library strip's first button for the alert: what fixes it, else its Dismiss.
    fn alert_key(&self, a: &Notice) -> &'static str {
        match &a.action {
            Some(NoticeAction::Take(id)) if crate::ui::away(self, id) => "alert-locate",
            Some(NoticeAction::Take(_)) => "alert-reveal",
            Some(NoticeAction::Retry) => "alert-retry",
            Some(NoticeAction::Folder(_)) => "alert-folder",
            Some(NoticeAction::Unsaved(_)) => "alert-quit",
            Some(NoticeAction::Recovered(_)) => "alert-reveal",
            _ => "alert-dismiss",
        }
    }

    /// What a start failure's words about the picks and the display speak of.
    fn pick_scope(&self) -> (Vec<String>, Option<u32>, Kind, Mode) {
        (self.screen_picked.clone(), self.prefs.display, self.prefs.kind, self.mode)
    }

    /// A start failure's alert speaks of the picks and the display as they are now: it goes once
    /// either changes.
    pub fn scope_start_failure(&mut self) {
        self.start_scope = Some(self.pick_scope());
    }

    /// Closes the standing alert, and its menu-bar item with it. The index's stays: only a
    /// write that lands closes that one.
    pub fn dismiss_alert(&mut self) {
        self.start_scope = None;
        if let Some(a) = self.alert.take() {
            // Closed rather than quit through: the next quit asks again.
            if matches!(a.action, Some(NoticeAction::Unsaved(_))) {
                self.leave_unsaved = false;
            }
            self.alert_closed();
        }
    }

    /// Dismiss, on the recovery's strip that waits under a newer alert: it goes, and doesn't come
    /// back when that one does. With the keyboard on it, focus goes on to what came after it, as
    /// a list's next item takes the place of one removed: the index's Retry, the kind filter, or
    /// the rows. Not back up to the other alert, whose Dismiss is the one a second press would hit.
    pub fn dismiss_behind(&mut self, tx: &mut Tx) {
        let inside = tx.focus_within("library-behind");
        self.alert_behind = None;
        folds(tx);
        if inside {
            tx.focus_when_shown(self.after_strips(), tx.focus_visible());
        }
    }

    /// Dismiss, on the standing alert's Library strip. With focus on it, focus goes on to what
    /// takes its place, as `dismiss_behind`'s does: the recovery that waited under it, now the
    /// alert, at its first button; else what comes after the strips. Not to that recovery's
    /// Dismiss, which a second press would hit.
    pub fn dismiss_strip(&mut self, tx: &mut Tx) {
        let inside = tx.focus_within("library-alert");
        self.dismiss_alert();
        folds(tx);
        if inside {
            let to = match &self.alert {
                Some(a) => self.alert_key(a),
                None => self.after_strips(),
            };
            tx.focus_when_shown(to, tx.focus_visible());
        }
    }

    /// What comes after the Library's strips, for focus to go on to as one goes: the index's
    /// Retry, the kind filter, or the rows.
    fn after_strips(&self) -> &'static str {
        let to = ["index-retry", "library-filter"].into_iter().find(|k| self.still_shown(k));
        to.unwrap_or(if self.library.is_empty() { self.library_empty_focus() } else if self.visible().next().is_none() { "library-clear" } else { "takes" })
    }

    /// Quit Anyway, on the warning that the settings couldn't be saved: the warning goes, and the
    /// quit goes on as it said, without asking again. A take that has run a while is asked about
    /// first, as any quit asks: Cancel leaves it running and the warning standing, Stop and Quit
    /// goes on past the settings as this would have.
    pub fn quit_unsaved(&mut self, tx: &mut Tx) {
        self.start_scope = None;
        if let Rec::Recording(session) = &self.rec && session.seconds >= 5.0 && !self.quitting {
            self.quit_waives = true;
            self.close_popups();
            self.quit_ask = true;
            return;
        }
        self.waive_unsaved();
        self.confirm_quit(tx);
    }

    /// The warning that the settings couldn't be saved goes, and the quit goes on past them.
    fn waive_unsaved(&mut self) {
        if self.alert.as_ref().is_some_and(|a| matches!(a.action, Some(NoticeAction::Unsaved(_)))) {
            self.alert = None;
            self.alert_closed();
        }
        self.leave_unsaved = true;
    }

    /// Whether a preferences write's answer is about other preferences than the ones now: a
    /// write sent after it, or a change not sent yet.
    fn prefs_stale(&self, rev: u64) -> bool {
        !self.engine.prefs_current(rev) || self.prefs != self.saved_prefs
    }

    /// Settings' Try Again: the preferences written again, as they are.
    pub fn retry_prefs(&mut self) {
        self.prefs_retried = true;
        if !self.demo {
            self.engine.save_prefs(&self.prefs);
        }
    }

    /// The standing alert's title, else the index's, for the menu-bar item.
    pub fn standing_alert(&self) -> Option<&str> {
        self.alert.as_ref().or(self.index_alert.as_ref()).map(|n| n.title.as_str())
    }

    /// Whether a failure stands: the menu-bar item's badge. Recordings recovered that all play
    /// aren't one, though their alert stands until it's dismissed.
    pub fn failure_standing(&self) -> bool {
        self.alert.iter().chain(&self.index_alert).any(|n| n.error)
    }

    /// What the toast can show, first first: a passing notice over the standing alert, which
    /// comes back when it goes, then the index's alert, unless its toast was closed.
    pub fn notices_shown(&self) -> impl Iterator<Item = (&Notice, Shown)> {
        let index = self.index_alert.iter().filter(|_| !self.index_toast_hidden);
        self.notice.iter().map(|n| (n, Shown::Passing)).chain(self.alert.iter().map(|a| (a, Shown::Alert))).chain(index.map(|a| (a, Shown::Index)))
    }

    /// The notice the toast in sight shows, and which it is: the first the page in sight doesn't
    /// say itself (`ui::page_says`). None where the page says what each would.
    pub fn toast_shown(&self) -> Option<(&Notice, Shown)> {
        let compact = self.scope.compact.get();
        self.notices_shown().find(|(n, _)| !crate::ui::page_says(self, n, compact))
    }

    /// What the toast in sight says: its title, and which notice it is.
    pub fn toast_said(&self) -> Option<(String, Shown)> {
        self.toast_shown().map(|(n, w)| (n.title.clone(), w))
    }

    pub fn start_rename(&mut self, id: &str, at: RenameAt) {
        if self.still_moving(id) || self.still_renaming(id) || self.still_trimming(id) {
            return;
        }
        let Some(r) = self.library.iter().find(|r| r.id == id) else { return };
        self.rename_edit = TextEdit::new(r.title.clone());
        self.rename_edit.anchor = 0;
        self.rename_edit.focus = r.title.len();
        self.rename_edit.focused = true;
        self.renaming = Some((id.to_owned(), at));
    }

    /// Rename on a take's page: back to the page's top first, so the title's field is in sight
    /// as it takes focus, however far the page was scrolled.
    pub fn rename_title(&mut self, id: &str, tx: &mut Tx) {
        tx.scroll_to_y("detail-scroll", 0.0);
        self.start_rename(id, RenameAt::Title);
    }

    pub fn renaming(&self, id: &str, at: RenameAt) -> bool {
        self.renaming.as_ref().is_some_and(|(r, a)| r == id && *a == at)
    }

    pub fn cancel_rename(&mut self) {
        self.renaming = None;
    }

    /// Retitles the take and renames its file to match, so a dragged copy carries the title.
    pub fn commit_rename(&mut self) {
        let Some((id, _)) = self.renaming.take() else { return };
        let title = self.rename_edit.text.trim().to_owned();
        let Some(i) = self.library.iter().position(|r| r.id == id) else { return };
        if title.is_empty() || title == self.library[i].title {
            return;
        }
        self.library[i].title = title.clone();
        self.library[i].renamed += 1;
        // Only the take's own file is renamed: one moved, or replaced in Finder, since the
        // Library last looked is left as it is, and the take is retitled in Medio alone.
        // Checked as it's renamed, off the main thread: here, only what the Library knows already.
        // One whose file isn't there is renamed in Medio alone, as its row says already.
        if self.library[i].gone.is_some() && !self.demo {
            self.engine.save_library(&self.library);
            return;
        }
        if !self.demo {
            let old = self.library[i].path.clone();
            if let (Some(dir), Some(ext)) = (old.parent(), old.extension().and_then(|e| e.to_str())) {
                self.stop_playback_of(&id);
                self.thumbs.remove(&id);
                // Never over another file: one that takes the name meanwhile pushes it to the next.
                // Only the file checked: one put at its path as it's renamed gets its name back.
                // Its name found, and the file renamed, off the main thread, as its disk may be
                // slow to answer (`file_renamed`).
                self.renaming_file.push((id.clone(), self.clock, false));
                self.engine.rename(self.library[i].clone(), dir.to_owned(), ext.to_owned());
            }
            self.engine.save_library(&self.library);
        }
    }

    /// Whether a rename of `id`'s file is on its way.
    pub fn is_renaming(&self, id: &str) -> bool {
        self.renaming_file.iter().any(|(r, _, _)| r == id)
    }

    /// Whether a rename of `id`'s file is on its way, said where it is: what acts on its file
    /// waits for it, as its file is mid-rename.
    fn still_renaming(&mut self, id: &str) -> bool {
        let renaming = self.is_renaming(id);
        if renaming {
            self.notify(STILL_RENAMING, "Medio is renaming its file. Try again once it’s done.", None, false);
        }
        renaming
    }

    /// Rename's work on a take's file answered: the take is listed where its file is now, and
    /// carries its title there; or, where its file kept its name, the toast says why. A toast
    /// saying it was on its way goes, its work done.
    fn file_renamed(&mut self, id: &str, old: &Path, done: Result<(PathBuf, bool), (library::Kept<std::io::Error>, Option<library::Gone>)>) {
        self.renaming_file.retain(|(r, _, _)| r != id);
        self.notice.take_if(|n| [RENAMING, STILL_RENAMING].contains(&n.title.as_str()) && self.renaming_file.is_empty());
        // A quit waiting on it stops for one whose file kept its name, or went: what happened is
        // said, in the window, and quitting again leaves.
        if self.quitting && done.is_err() {
            self.cancel_quit();
            crate::show_window();
        }
        let Some(i) = self.library.iter().position(|r| r.id == id) else { return };
        match done {
            // Checked as it was renamed, where it is now: there, whatever was said of it meanwhile.
            Ok((new, tagged)) => {
                self.library[i].path = new;
                self.mark_gone(id, None);
                self.note_tagged(id, tagged);
            }
            Err((library::Kept::Failed(e), _)) => self.notify_failure("Renamed, but the file kept its name", &crate::engine::rename_failure(old, &e), None),
            Err((library::Kept::Gone(gone), _)) => {
                if self.library[i].gone.is_none() {
                    self.stop_playback_of(id);
                }
                self.mark_gone(id, Some(gone));
                self.notify("Renamed in Medio only", &format!("{} Its file keeps its name.", gone.words(old)), None, true);
            }
            Err((library::Kept::Changed(stray), gone)) => {
                self.mark_gone(id, gone);
                self.changed_notice("Renamed in Medio only", ("rename it", "no file was renamed"), "is now called", stray);
            }
        }
        let Some(i) = self.library.iter().position(|r| r.id == id) else { return };
        self.ensure_thumb(id);
        // On its page, a movie's first frame comes back from the file the rename's worker has
        // just checked: not checked again here, so a slow disk never holds the window.
        if matches!(&self.screen, Screen::Detail(d) if d == id) && self.library[i].is_video() {
            self.checked_player(id);
        }
        self.engine.save_library(&self.library);
    }

    /// The launch's word on takes a Medio that quit or crashed while recording left in their
    /// stage. One that plays but couldn't be moved out is listed in its stage, and said as Stop
    /// says it, with Move Again: each in turn, the rest put by. The rest were moved out to their
    /// folder. Where each is listed, a passing toast says so, and opens the one. Where any isn't
    /// (one that may not play is named so, and never listed), an alert says it, which stays until
    /// it's dismissed, in the Library's strip and the menu bar too, as the Library has no row to
    /// find it by later: its Show in Finder shows each file, in its own folder, and leaves it up.
    /// With another alert standing (an index that couldn't be read, said first), a passing toast
    /// says it, and it waits under that one in the Library, as it does under a newer one, back in
    /// its place once that one is dismissed.
    pub fn unfinished(&mut self, takes: &[library::Recovered]) {
        let stuck = |m: &library::Recovered| m.unmoved.is_some() && m.seconds.is_some() && m.id.is_some();
        for m in takes.iter().filter(|m| stuck(m)) {
            let (kind, why) = m.unmoved.clone().unwrap_or((std::io::ErrorKind::Other, String::new()));
            self.kept_in_stage(m.id.as_deref().unwrap_or_default(), &m.to, &std::io::Error::new(kind, why));
        }
        for m in takes.iter().filter(|m| m.seconds.is_none()) {
            let (Some(id), Some((kind, why))) = (&m.id, &m.unmoved) else { continue };
            // Why it couldn't be moved, where that's known: its page and card say so.
            let dir = library::meant_path(&m.to).and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
            if let Some(reason) = crate::engine::unmoved_reason(&dir, &std::io::Error::new(*kind, why.clone())) {
                self.unmoved.retain(|(d, _)| d != id);
                self.unmoved.push((id.clone(), reason));
            }
            self.doubt(id, true);
        }
        let takes: Vec<&library::Recovered> = takes.iter().filter(|m| !stuck(m)).collect();
        // A folder read after the one whose unlisted recovery still stands, as the alert or under
        // a newer one, with files the Library doesn't list either: they join it, said as one, as
        // a launch that read both at once would, so neither's files lose their Show in Finder.
        let unlisted = takes.iter().any(|m| m.id.as_ref().is_none_or(|id| !self.library.iter().any(|r| &r.id == id)));
        let earlier: Vec<library::Recovered> = match unlisted && self.recovery_standing() {
            true => self.recoveries.iter().filter(|e| !takes.iter().any(|m| m.to == e.to)).cloned().collect(),
            false => Vec::new(),
        };
        let joined = !earlier.is_empty();
        let takes: Vec<&library::Recovered> = earlier.iter().chain(takes).collect();
        let name = |m: &library::Recovered| format::one_line(&m.to.file_name().unwrap_or_default().to_string_lossy());
        let dir = |m: &library::Recovered| library::folder_words(&m.to);
        let listed = |m: &library::Recovered| m.id.as_ref().and_then(|id| self.library.iter().find(|r| &r.id == id));
        let broken = takes.iter().filter(|m| m.seconds.is_none()).count();
        let unsure = takes.iter().filter(|m| m.unsure).count();
        let all_listed = takes.iter().all(|m| listed(m).is_some());
        // Any listed whose file Medio can't open now, as where macOS keeps it out: their pages
        // say why, and the way to let Medio in.
        let shut = takes.iter().filter(|m| listed(m).is_some_and(|r| r.gone.is_some())).count();
        let blocked = takes.iter().filter(|m| listed(m).is_some_and(|r| r.gone == Some(library::Gone::Blocked))).count();
        let saved = takes.iter().filter(|m| m.saved).count();
        let files: Vec<PathBuf> = takes.iter().map(|m| m.to.clone()).collect();
        // What it says short of which it can't open, said again as each is let in (`Found`).
        let mut base = String::new();
        let (title, detail, mut action, warn) = match takes.as_slice() {
            [] => return,
            // Listed, Stop saved it, and couldn't move it out: still in its stage, it's no longer
            // found to play.
            [m] if m.seconds.is_none() && m.unmoved.is_some() && let Some(r) = listed(m) => ("Recording kept in a temporary folder".to_owned(), format!("Medio couldn’t move “{}” out of {}, and its file may not play.", r.title, dir(m)), NoticeAction::Recovered(files), true),
            // Its name, but not the file Medio made, as far as Medio can tell: out where it can be
            // seen, never listed as the take.
            [m] if m.unsure => ("Found a file with the recording’s name".to_owned(), format!("Medio quit while it was recording. “{}” has the recording’s name but may be another file, so it isn’t in the Library. It’s in {}.", name(m), dir(m)), NoticeAction::Recovered(files), true),
            [m] if m.seconds.is_none() => ("Kept an incomplete recording".to_owned(), format!("Medio quit while it was recording, and the file may not play. It’s “{}” in {}.", name(m), dir(m)), NoticeAction::Recovered(files), true),
            [m] => match listed(m) {
                Some(r) => {
                    // Stop saved it, or Move Again moved it, and Medio went before its index
                    // listed it: it wasn't recording then.
                    let said = match m.saved {
                        true => "Medio quit before it finished adding the recording to the Library. It’s there now.",
                        false => "Medio quit while it was recording. What it recorded until then is in the Library.",
                    };
                    match r.gone {
                        // Its file not to be opened now, as where macOS keeps Medio out: found, not
                        // recovered, said with why and the way to let Medio in, as its page has them.
                        Some(gone) => {
                            base = said.to_owned();
                            (format!("Found “{}”", r.title), found_one(said, gone), NoticeAction::Take(r.id.clone()), true)
                        }
                        None => (format!("Recovered “{}”", r.title), said.to_owned(), NoticeAction::Take(r.id.clone()), false),
                    }
                }
                None => ("Recovered a recording".to_owned(), format!("Medio quit while it was recording. What it recorded until then is “{}” in {}.", name(m), dir(m)), NoticeAction::Recovered(files), false),
            },
            _ => {
                let n = takes.len();
                // Audio and screen takes may be in two folders: each is named, and Show in
                // Finder shows each file in its own.
                let mut dirs: Vec<String> = Vec::new();
                for d in takes.iter().map(|m| dir(m)) {
                    if !dirs.contains(&d) {
                        dirs.push(d);
                    }
                }
                let dirs = match dirs.split_last() {
                    Some((last, [])) => last.clone(),
                    Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
                    None => String::new(),
                };
                // Medio is what was recording, as for one take, or what was adding to the Library
                // ones Stop had saved; how many may not play, in words. The one it was recording,
                // of others Stop had saved, is named, so it isn't taken for one named after it.
                let recording: Vec<&&library::Recovered> = takes.iter().filter(|m| !m.saved).collect();
                let named = match recording.as_slice() {
                    [m] => Some(listed(m).map_or_else(|| name(m), |r| format::one_line(&r.title))),
                    _ => None,
                };
                let quit = match (saved, &named) {
                    (0, _) => "Medio quit while it was recording them".to_owned(),
                    (s, _) if s == n => "Medio quit before it finished adding them to the Library".to_owned(),
                    (_, Some(title)) => format!("Medio quit while it was recording “{title}”"),
                    (s, None) => format!("Medio quit while it was recording {} of them", format::spelled(n - s)),
                };
                let its = named.is_some() && recording.iter().all(|m| m.seconds.is_none());
                let detail = match broken {
                    0 if all_listed && saved == n => format!("{quit}. They’re there now."),
                    0 if all_listed => format!("{quit}. What it recorded until then is in the Library."),
                    0 if saved == n => format!("{quit}. They’re in {dirs}."),
                    0 => format!("{quit}. What it recorded until then is in {dirs}."),
                    b if b == n => format!("{quit}, and they may not play. They’re in {dirs}."),
                    1 if its => format!("{quit}, and its file may not play. They’re in {dirs}."),
                    b => format!("{quit}, and {} may not play. They’re in {dirs}.", format::spelled(b)),
                };
                // Any it couldn't confirm are out where they can be seen, and said so.
                let detail = match unsure {
                    0 => detail,
                    1 => format!("{detail} Medio couldn’t confirm one of them is what it recorded, so that one isn’t in the Library."),
                    u => format!("{detail} Medio couldn’t confirm {} of them are what it recorded, so those aren’t in the Library.", format::spelled(u)),
                };
                // Those Medio can't open yet, and the way to let it in: one alone of them, named.
                base = detail.clone();
                let lone: Vec<&Recording> = takes.iter().filter_map(|m| listed(m)).filter(|r| r.gone.is_some()).collect();
                let lone = match lone.as_slice() {
                    [r] => Some(r.title.as_str()),
                    _ => None,
                };
                (found_title(n, broken, shut), found_several(&detail, n, shut, blocked, lone, false), NoticeAction::Recovered(files), broken > 0 || unsure > 0 || shut > 0)
            }
        };
        // The files by name, in the tooltip, as a folder look's are: VoiceOver hears them too.
        // Each with its folder where they're in more than one; the words name the one they share.
        let one = takes.iter().all(|m| dir(m) == dir(takes[0]));
        let names: Vec<String> = takes.iter().map(|m| if one { format!("“{}”", name(m)) } else { format!("“{}” in {}", name(m), dir(m)) }).collect();
        let mut list = format!("{}:\n{}", if names.len() == 1 { "The file" } else { "The files" }, names.join("\n"));
        let mut tail = match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!(" The files are {} and {last}.", rest.join(", ")),
            _ => String::new(),
        };
        // Several in the Library, any of them not to be opened yet: those are the files named, and
        // the ones Show in Finder shows.
        if all_listed && shut > 0 && takes.len() > 1 {
            let rows: Vec<&Recording> = takes.iter().filter_map(|m| listed(m)).collect();
            let (paths, l, t) = found_files(&rows);
            (action, list, tail) = (NoticeAction::Recovered(paths), l, t);
        }
        let spoken = format!("{detail}{tail}");
        // All in the Library, it passes, as a take saved does; several, it names their files as
        // the alert would, since Show in Finder shows each.
        // One it can't open yet stays while its way in is taken, as that may take longer than its
        // while, said again as each is let in, and goes once they can all be opened
        // (`Notice::remedy`). On the one take's page, which says why and has the way in, it says
        // only what happened, with nothing to press (`ui::page_has`).
        if all_listed {
            let ids: Vec<String> = takes.iter().filter_map(|m| m.id.clone()).collect();
            let here = match takes.as_slice() {
                [m] if shut > 0 => Some(match m.saved {
                    true => "Medio quit before it was in the Library.",
                    false => "Medio quit while it was recording it.",
                }),
                _ => None,
            };
            let several = takes.len() > 1;
            let screen = self.screen.clone();
            self.notify(&title, &detail, Some(action), warn);
            if let Some(n) = self.notice.as_mut().filter(|n| n.title == title) {
                if several {
                    (n.list, n.spoken) = (Some(list), Some(spoken.clone()));
                }
                if shut > 0 {
                    (n.until, n.remedy) = (f64::INFINITY, true);
                }
                if let (Some(here), [id]) = (here, ids.as_slice()) {
                    n.paged_words = Some(PagedWords { id: id.clone(), here: (here.to_owned(), None), away: (detail.clone(), None) });
                    n.follow(&screen);
                }
            }
            if shut > 0 {
                let words = (title, detail, several.then_some(spoken));
                self.found = Some(Found { ids, said: base, broken, shut, words });
            }
            return;
        }
        self.recoveries = takes.iter().map(|m| (*m).clone()).collect();
        let n = match self.alert.is_none() || joined && self.alert.as_ref().is_some_and(|a| matches!(a.action, Some(NoticeAction::Recovered(_)))) {
            // Joined to the alert, it's that alert, saying them all in its place.
            true => {
                self.alert(&title, &detail, Some(action));
                self.alert.as_mut()
            }
            // Said as it comes in a passing toast, with its Show in Finder: the strip keeps it,
            // and joined to the one under it, takes that one's place.
            false => {
                let lead = self.alert.take();
                self.alert(&title, &detail, Some(action.clone()));
                self.alert_behind = self.alert.take();
                self.alert = lead;
                self.update_tray();
                self.notify(&title, &detail, Some(action), warn);
                let several = takes.len() > 1;
                if let Some(n) = self.notice.as_mut().filter(|_| several) {
                    (n.list, n.spoken) = (Some(list.clone()), Some(spoken.clone()));
                }
                self.alert_behind.as_mut()
            }
        };
        if let Some(n) = n {
            (n.error, n.list, n.spoken) = (warn, (takes.len() > 1).then_some(list), (takes.len() > 1).then_some(spoken));
            // Raised as an error, it's said again as what it is: one that all plays is no
            // failure, and the menu-bar item mustn't flag one.
            self.update_tray();
        }
    }

    /// A take saved, but left in its stage (at `path`): said wherever Medio is, over the card's
    /// "Saved", with the way to move it out now and to see it. What macOS said is said of the
    /// folder it was meant for, as the words are: the stage's own name means nothing to anyone.
    pub fn kept_in_stage(&mut self, id: &str, path: &Path, e: &std::io::Error) {
        let dir = library::meant_path(path).and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
        let f = Failure { words: crate::engine::unmoved_words(&dir, e), system: Some(format!("{}: {e}", dir.display())) };
        self.note_unmoved(id, &f);
        self.notify_failure("Recording kept in a temporary folder", &f, Some(NoticeAction::MoveOut(id.to_owned())));
    }

    /// Why take `id` is still in its stage, where this launch knows it (`note_unmoved`).
    pub fn unmoved_why(&self, id: &str) -> Option<&str> {
        self.unmoved.iter().find(|(d, _)| d == id).map(|(_, why)| why.as_str())
    }

    /// Why a take is still in its stage, kept for its card: the toast's words, short of what the
    /// card says in its own line.
    fn note_unmoved(&mut self, id: &str, f: &Failure) {
        let why = f.words.strip_suffix(crate::engine::UNMOVED_REST).unwrap_or(&f.words).trim_end().to_owned();
        self.unmoved.retain(|(d, _)| d != id);
        self.unmoved.push((id.to_owned(), why));
    }

    /// Move Again found nothing in the stage to move: the take's file was moved, deleted or
    /// replaced there, or Medio can't read it. Its row says so now, and the toast says why,
    /// with Locate… where the file isn't there to show. Another file, put in its place as it
    /// went, that Medio moved out and couldn't put back (`displaced`): the toast says where.
    /// On the take's page, whose panel says what's wrong in full with the way to it (its own
    /// Locate Recording…, in reach as the toast's buttons aren't), the toast says only what
    /// changed, and the rest off that page: which, follows the page in sight (`PagedWords`).
    fn move_lost(&mut self, id: &str, gone: library::Gone, displaced: Option<&library::Displaced>) {
        let Some(r) = self.library.iter().find(|r| r.id == id) else { return };
        let here = matches!(&self.screen, Screen::Detail(d) if d == id);
        // Off the page, the way to the file is named as the toast's button is, Locate…, without
        // its ellipsis, as prose names a command: the card's and the strip's are Locate… too.
        // Where macOS keeps Medio out, once it's let in the move is Move Again's to make: the
        // card and the take's page have it again then, as the Library's menus do.
        let full = match gone {
            library::Gone::Missing => format!("{} If you moved it, choose Locate to show Medio where it is.", gone.words(&r.path)),
            library::Gone::Blocked => gone.words(&r.path).replace(library::LET_IN, "Then choose Move Again."),
            _ => gone.words(&r.path),
        };
        let mut said = [gone.since().to_owned(), full];
        if let Some(d) = displaced {
            let (name, dir) = (format::one_line(&d.at.file_name().unwrap_or_default().to_string_lossy()), d.at.parent().map(format::tilde).unwrap_or_default());
            // Gone out to the name the take was to have, which is the name its words just gave
            // the take's own file: said so, not named again, as though it were the take's.
            let named = match d.at.file_name() == r.path.file_name() {
                true => format!("in {dir} now, with the recording’s name"),
                false => format!("“{name}” in {dir} now"),
            };
            said = said.map(|words| format!("{words} Another file was put in its place as it moved. That file is {named}."));
            // Off the page, gone, it says what changed and where the other file is, in a sentence:
            // the page's note has the rest, one Open away, and the tooltip where that file is.
            if gone == library::Gone::Missing {
                let other = match d.at.file_name() == r.path.file_name() {
                    true => format!("another file now has its name in {dir}"),
                    false => format!("another file that was in its place is now “{name}” in {dir}"),
                };
                said[1] = format!("“{}” isn’t where Medio left it, and {other}.", format::one_line(&r.title));
            }
        }
        let [page, full] = said;
        self.mark_gone(id, Some(gone));
        self.notify(UNMOVED, if here { &page } else { &full }, Some(NoticeAction::Take(id.to_owned())), true);
        if let Some(n) = self.notice.as_mut().filter(|n| n.title == UNMOVED) {
            n.paged_words = Some(PagedWords { id: id.to_owned(), here: (page, None), away: (full, None) });
        }
        if let Some(d) = displaced {
            self.note_displaced(UNMOVED, d);
        }
        self.answering(UNMOVED);
    }

    /// The toast just raised, `title`, names a file Medio moved and couldn't put back (`d`): its
    /// tooltip, and Help › Copy Last Error Details, say where that file is in full, and what macOS
    /// said as Medio tried, for a search in Finder or a report, once the toast has gone.
    fn note_displaced(&mut self, title: &str, d: &library::Displaced) {
        let Some(n) = self.notice.as_mut().filter(|n| n.title == title) else { return };
        (n.place, n.system) = (Some(d.at.display().to_string()), Some(d.why.clone()));
        self.last_error = n.details();
    }

    /// Move Again couldn't move the take out of its stage: its card and note say why now, and
    /// the toast says so where it was pressed too. One that may not play isn't said to play from
    /// where it is.
    fn move_failed(&mut self, id: &str, mut e: Failure, tx: &mut Tx) {
        self.note_unmoved(id, &e);
        if self.doubtful.iter().any(|d| d == id) {
            let (plays, may_not) = crate::engine::PLAYS_THERE;
            e.words = e.words.replace(plays, may_not);
        }
        self.notify_failure(UNMOVED, &e, Some(NoticeAction::MoveOut(id.to_owned())));
        self.answering(UNMOVED);
        self.move_answered(id, tx);
    }

    /// The toast just raised, `title`, answers a press of a button the page in sight may have
    /// too, Move Again: it shows there all the same for 10 s (`Notice::answers`).
    fn answering(&mut self, title: &str) {
        if let Some(n) = self.notice.as_mut().filter(|n| n.title == title) {
            n.answers = Some(self.clock + 10.0);
        }
    }

    /// Move Again: a take still in its stage, moved out to the folder it was saved to, off the
    /// main thread, once at a time: pressed again while it's on its way, nothing more happens.
    /// The demo moves it 1.2 s later, by its name alone, as a disk that copies it out whole might,
    /// so Moving… shows once its 0.4 s have passed; then it hands focus on as an answer would.
    pub fn move_out(&mut self, id: &str) {
        if self.is_moving(id) || self.still_renaming(id) || self.still_trimming(id) {
            return;
        }
        let Some(take) = self.library.iter().find(|r| r.id == id).cloned() else { return };
        self.stop_playback_of(id);
        self.moving.push((id.to_owned(), self.clock));
        match self.demo {
            true => self.demo_move = Some((self.clock + 1.2, id.to_owned())),
            false => self.engine.move_out(take),
        }
    }

    /// Whether a take's Move Again is on its way.
    pub fn is_moving(&self, id: &str) -> bool {
        self.moving.iter().any(|(m, _)| m == id)
    }

    /// Whether a take's Move Again answered just now, with Moving… drawn, within its hand back.
    pub fn move_just_answered(&self, id: &str) -> bool {
        self.move_answered_at.as_ref().is_some_and(|(m, at)| m == id && self.clock - at < 0.3)
    }

    /// How long a take's Move Again has been on its way, in seconds: 0 when it isn't.
    pub fn moving_for(&self, id: &str) -> f64 {
        self.moving.iter().find(|(m, _)| m == id).map_or(0.0, |(_, at)| self.clock - at)
    }

    /// Whether a take's Move Again is on its way, said where it is: what acts on its file (Rename,
    /// Move to Trash) waits for it, as its file is mid-move.
    fn still_moving(&mut self, id: &str) -> bool {
        let moving = self.is_moving(id);
        if moving {
            self.notify(STILL_MOVING, "Medio is moving it into its folder. Try again once it’s there.", None, false);
        }
        moving
    }

    /// Whether the take's trim is being saved, said where it is: what acts on its file waits for
    /// the copy reading it to finish.
    fn still_trimming(&mut self, id: &str) -> bool {
        let saving = self.trim_saving(id);
        if saving {
            self.notify(STILL_TRIMMING, "Medio is copying the parts kept into a new take. Try again once it’s saved.", None, false);
        }
        saving
    }

    /// Move Again answered for `id`. Focus on its button, which goes as its take moves out or
    /// away, goes on: on its page to the page's first control, on the Last Take card to its Play.
    /// It's asked in the change that takes the button away, so the frame that drops the button
    /// draws focus where it goes, not on a neighbour first.
    fn move_answered(&mut self, id: &str, tx: &mut Tx) {
        // One that answers before Moving… is drawn has nothing to hand back: Move Again stays.
        if self.moving_for(id) >= crate::ui::MOVING_SHOWS {
            self.move_answered_at = Some((id.to_owned(), self.clock));
        }
        self.moving.retain(|(m, _)| m != id);
        let Some(from) = tx.focused().filter(|f| matches!(*f, "detail-move" | "last-move" | "notice-move")).map(str::to_owned) else { return };
        // The toast in sight, and its buttons: a failed move's has Move Again again.
        let compact = self.scope.compact.get();
        let toast = self.notices_shown().find(|(n, _)| !crate::ui::page_says(self, n, compact)).map(|(n, _)| crate::ui::notice_buttons(self, n)).unwrap_or_default();
        if self.still_shown(&from) || (from == "notice-move" && toast.iter().any(|(k, _)| *k == "notice-move")) {
            return;
        }
        // The toast's goes to what took its place, at its first button: "Moved"'s Show in
        // Finder, or where the take went, its Open. The card's to its Play, or Locate… in its
        // place, else Show in Finder where Play can't play; so does the toast's, where the card
        // says what the toast does, in words alone. Where macOS keeps Medio out, the way in is the
        // toast's alone, and the card may go slim for its room: the card's goes to the toast too.
        let (shut, blocked) = self.library.iter().find(|r| r.id == id).map_or((false, false), |r| (r.gone.is_some_and(library::Gone::there), r.gone == Some(library::Gone::Blocked)));
        let card = ["last-play", "last-reveal"].into_iter().filter(|k| !shut || *k != "last-play").find(|k| self.still_shown(k));
        let to = match from.as_str() {
            "notice-move" if let Some((k, _)) = toast.first() => k,
            "last-move" if blocked && let Some((k, _)) = toast.first() => k,
            "last-move" | "notice-move" if let Some(k) = card => k,
            _ => self.page_focus(),
        };
        let ring = tx.focus_visible();
        self.focus_toast(to, ring, tx);
    }

    /// Focus handed on to `to`, a toast's button where it's one, as it's seen. A toast's new row
    /// of buttons takes no input as it waits to fade in, so nothing holds focus meanwhile: no
    /// ring stands for that moment on the close box beside it, as it would were focus left to
    /// find its own way, and Space or Return press nothing not yet seen, nor reach the page
    /// (`toast_waits`). The poll after hands it on once the row shows, unless focus went
    /// somewhere since: Tab's.
    pub fn focus_toast(&mut self, to: &str, ring: bool, tx: &mut Tx) {
        if !to.starts_with("notice-") {
            return tx.focus_when_shown(to, ring);
        }
        tx.blur();
        self.toast_owed = Some((to.to_owned(), ring, self.clock));
        tx.wake_after(std::time::Duration::from_millis(16));
    }

    /// Whether focus is on its way to a toast's button still fading in: Space and Return wait.
    /// One asked more than [`OWED_FOR`] ago is past: that row has long shown.
    pub fn toast_waits(&self) -> bool {
        self.toast_owed.as_ref().is_some_and(|(.., asked)| self.clock - asked < OWED_FOR)
    }

    /// Whether `id`'s file may not play, as a check just found: said on its row and page, and
    /// kept in the index, so the next launch says it too.
    fn doubt(&mut self, id: &str, may_not: bool) {
        self.doubtful.retain(|d| d != id);
        if may_not {
            self.doubtful.push(id.to_owned());
        }
        let Some(r) = self.library.iter_mut().find(|r| r.id == id).filter(|r| r.may_not_play != may_not) else { return };
        r.may_not_play = may_not;
        self.engine.save_library(&self.library);
    }

    /// A take moved out of its stage: listed where it is now, as the file it is there, and
    /// whether its tag went with it. Whether it plays is as its worker found it there (`plays`):
    /// one that does isn't said to be in doubt, and one that doesn't is, whatever was said before.
    fn moved_out(&mut self, moved: Recording, tagged: bool, plays: bool) {
        let Some(i) = self.library.iter().position(|r| r.id == moved.id) else { return };
        self.stop_playback_of(&moved.id);
        self.thumbs.remove(&moved.id);
        // Found not to play where it was thought to, its toast says so as its row and page do.
        let news = !plays && !self.doubtful.contains(&moved.id);
        self.doubt(&moved.id, !plays);
        self.unmoved.retain(|(d, _)| *d != moved.id);
        let r = &mut self.library[i];
        (r.path, r.file, r.disk, r.bytes, r.gone) = (moved.path.clone(), moved.file, moved.disk.clone(), moved.bytes, None);
        let title = format!("Moved “{}”", r.title);
        // Its card in sight holds Move Again's room a moment (`moved_held`).
        if self.screen == Screen::Record && self.last_take.as_deref() == Some(moved.id.as_str()) {
            self.moved_held = Some((moved.id.clone(), self.clock + 1.5));
            self.moved_card = Some(moved.id.clone());
        }
        self.sync_away();
        self.note_tagged(&moved.id, tagged);
        self.ensure_thumb(&moved.id);
        // On its page, a movie's first frame comes back from the file where it is now, which the
        // move's worker has just checked: not checked again here, so a slow disk never holds the
        // window, and Stop for a take going on with it.
        if matches!(&self.screen, Screen::Detail(d) if *d == moved.id) && self.library[i].is_video() {
            self.checked_player(&moved.id);
        }
        self.engine.save_library(&self.library);
        // Said with Show in Finder, not Open: on Record the take's card would stand in for a
        // toast that opens it, and Move Again asked where the file is, not what's in it.
        let dir = moved.path.parent().map(format::tilde).unwrap_or_default();
        let words = match news {
            false => format!("It’s in {dir} now."),
            true => format!("It’s in {dir} now. Medio couldn’t confirm it plays, so its file may be incomplete."),
        };
        self.notify(&title, &words, Some(NoticeAction::Reveal(moved.path)), false);
    }

    /// The card's held room for Move Again closes, once its time has passed: what's to its right
    /// slides over it in 0.2 s, as the room folds, whether the pointer's leaving the row or the
    /// clock closed it.
    pub fn release_moved(&mut self, tx: &mut Tx) {
        if self.moved_held.as_ref().is_none_or(|(_, until)| self.clock < *until) {
            return;
        }
        self.moved_held = None;
        tx.animated();
        tx.motion_curve(rune::Curve::tween(CLOSES, rune::Easing::EASE_IN_OUT));
    }

    /// Moves a take to the Trash at once, as Finder does: Undo (⌘Z) brings it back.
    pub fn trash(&mut self, id: &str) {
        if self.still_moving(id) || self.still_renaming(id) || self.still_trimming(id) {
            return;
        }
        if self.trim.as_ref().is_some_and(|t| t.id == id) {
            self.trim = None;
        }
        if self.renaming.as_ref().is_some_and(|(r, _)| r == id) {
            self.renaming = None;
        }
        let Some(take) = self.library.iter().find(|r| r.id == id).cloned() else { return };
        self.stop_playback_of(id);
        // A take whose file isn't there has nothing to go to the Trash: its entry goes, and
        // whatever is at its path stays.
        if self.demo || take.gone.is_some() {
            self.trashed(id, None);
            return;
        }
        self.engine.trash(take);
    }

    /// Stops the take's playback, if it's the one playing.
    fn stop_playback_of(&mut self, id: &str) {
        if self.playback.as_ref().is_some_and(|p| p.id == id) {
            self.stop_playback();
        }
    }

    /// Tells the engine which takes' files to look for again: those not where they were saved.
    /// What "Recording stopped early" says follows its file.
    fn sync_away(&mut self) {
        self.restate_stopped();
        if self.demo {
            return;
        }
        self.engine.set_away(self.library.iter().filter(|r| r.gone.is_some()).cloned().collect());
    }

    /// "Recording stopped early" says what was saved and, while the take's file can't be had, why
    /// (and so why Locate… or Show in Finder stands there), as a sentence after it: its words follow
    /// the file.
    pub(crate) fn restate_stopped(&mut self) {
        let Some(n) = self.alert.as_mut().filter(|n| n.title == "Recording stopped early") else { return };
        let Some(NoticeAction::Take(id)) = &n.action else { return };
        let Some(r) = self.library.iter().find(|r| &r.id == id) else { return };
        let Some(why) = r.stopped.as_deref() else { return };
        let away = r.gone.map(|g| format!(" {}", g.since())).unwrap_or_default();
        n.detail = format!("{}{away}", format::kept(why, r.seconds));
        n.spoken = Some(format!("{}{away}", format::kept_spoken(why, r.seconds)));
    }

    /// Whether every take notice `n` names can be opened now, or is no longer listed: what a
    /// launch's word on takes it couldn't open stands for (`Notice::remedy`) is done.
    fn let_in(&self, n: &Notice) -> bool {
        if let Some(f) = self.found.as_ref().filter(|f| f.words.0 == n.title) {
            return self.found_words(f).is_none();
        }
        match &n.action {
            Some(NoticeAction::Take(id)) => !self.library.iter().any(|r| &r.id == id && r.gone.is_some()),
            Some(NoticeAction::Recovered(files)) => !self.library.iter().any(|r| files.contains(&r.path) && r.gone.is_some()),
            _ => true,
        }
    }

    /// What the launch's word on takes it found but can't open yet says now (`Found`), by take ID:
    /// its title and words, and how VoiceOver says them. None once they can all be opened, or none
    /// of them is listed.
    fn found_words(&self, f: &Found) -> Option<(String, String, Option<String>)> {
        let listed: Vec<&Recording> = f.ids.iter().filter_map(|id| self.library.iter().find(|r| &r.id == id)).collect();
        let shut = listed.iter().filter(|r| r.gone.is_some()).count();
        let blocked = listed.iter().filter(|r| r.gone == Some(library::Gone::Blocked)).count();
        match (f.ids.len(), listed.as_slice()) {
            _ if shut == 0 => None,
            (1, [r]) => Some((format!("Found “{}”", r.title), found_one(&f.said, r.gone?), None)),
            (n, _) => {
                let lone: Vec<&&Recording> = listed.iter().filter(|r| r.gone.is_some()).collect();
                let lone = match lone.as_slice() {
                    [r] => Some(r.title.as_str()),
                    _ => None,
                };
                let detail = found_several(&f.said, n, shut, blocked, lone, shut < f.shut);
                let spoken = format!("{detail}{}", found_files(&listed).2);
                Some((found_title(n, f.broken, shut), detail, Some(spoken)))
            }
        }
    }

    /// The launch's word on takes it found but can't open yet, showing (`Notice::remedy`), said as
    /// they stand: each let in is said so, as is what's left to do. Once they can all be opened,
    /// it says so in place, neutral and with nothing left to press, and goes 4 s after, as it
    /// would once read; focus on a button it no longer has goes to its close box. Once none of
    /// them is listed, it goes. Whether it changed. A word on one take macOS kept Medio out of,
    /// a failed Move Again's say, says so in place too, as Medio can open it, with Move Again
    /// where the take is still in its temporary folder (`say_restored`).
    fn follow_found(&mut self, t: f64, tx: &mut Tx) -> bool {
        let Some(n) = self.notice.as_ref().filter(|n| n.remedy) else { return false };
        let Some(f) = self.found.as_ref().filter(|f| f.words.0 == n.title) else {
            // One said without them: it goes 4 s after they can all be opened, or says so.
            if !self.let_in(n) {
                return false;
            }
            // On a take still in its temporary folder, a failed Move Again's among them, the words
            // name what's next, as they said it would be: the move, Move Again's to make.
            let one = match &n.action {
                Some(NoticeAction::Take(id)) => self.library.iter().find(|r| &r.id == id).map(|r| {
                    let next = library::meant_path(&r.path).map(|meant| (r.id.clone(), format!(" Choose Move Again to move it into {}.", meant.parent().map(format::tilde).unwrap_or_default())));
                    let words = next.as_ref().map(|(_, w)| w.as_str()).unwrap_or_default();
                    (format!("Medio can open the recording now.{words}"), format!("Medio can open “{}” now.{words}", r.title), next.map(|(id, _)| id))
                }),
                _ => None,
            };
            match one {
                Some((detail, spoken, moves)) => self.say_restored(t, detail, Some(spoken), moves, tx),
                None => {
                    if let Some(n) = self.notice.as_mut() {
                        (n.until, n.remedy) = (t + 4.0, false);
                    }
                }
            }
            return true;
        };
        let (old, now) = (f.words.clone(), self.found_words(f));
        let listed: Vec<&Recording> = f.ids.iter().filter_map(|id| self.library.iter().find(|r| &r.id == id)).collect();
        // In a line, as the take's name may not fit one: VoiceOver hears it named.
        let restored = match listed.as_slice() {
            [] => None,
            [r] => Some(("Medio can open the recording now.".to_owned(), Some(format!("Medio can open “{}” now.", r.title)))),
            [_, _] => Some(("Medio can open both recordings now.".to_owned(), None)),
            rs => Some((format!("Medio can open all {} recordings now.", format::spelled(rs.len())), None)),
        };
        // Several, Show in Finder and the tooltips follow those it can't open yet.
        let files = (f.ids.len() > 1).then(|| found_files(&listed));
        let screen = self.screen.clone();
        match now {
            Some(words) if words == old => false,
            Some((title, detail, spoken)) => {
                if self.notice_open.as_ref() == Some(&old.0) {
                    self.notice_open = Some(title.clone());
                }
                if let Some(n) = self.notice.as_mut() {
                    n.title = title.clone();
                    if let Some((paths, list, _)) = files {
                        (n.action, n.list) = (Some(NoticeAction::Recovered(paths)), Some(list));
                    }
                    match n.paged_words.as_mut() {
                        Some(w) => {
                            w.away = (detail.clone(), spoken.clone());
                            n.follow(&screen);
                        }
                        None => (n.detail, n.spoken) = (detail.clone(), spoken.clone()),
                    }
                }
                if let Some(f) = self.found.as_mut() {
                    f.words = (title, detail, spoken);
                }
                true
            }
            None => {
                match restored {
                    Some((detail, spoken)) => self.say_restored(t, detail, spoken, None, tx),
                    None => {
                        let (inside, ring) = (tx.focus_within("notice"), tx.focus_visible());
                        self.notice_open = None;
                        self.notice = None;
                        if inside {
                            tx.focus_when_shown(self.page_focus(), ring);
                        }
                    }
                }
                self.found = None;
                true
            }
        }
    }

    /// The word on takes Medio couldn't open, once it can open them all: "Access restored", in
    /// place, neutral, with nothing left to say behind it, going 4 s after. On one take still in
    /// its temporary folder (`moves`) it has Move Again and Show in Finder, as the kept take's
    /// toast has, and stays as that one does: where the page in sight has Move Again of its own,
    /// the full card or the take's note, it shows for those 4 s in words alone, then stays away.
    /// Focus on a button it no longer has goes to its first, or the page's Move Again, else its
    /// close box.
    fn say_restored(&mut self, t: f64, detail: String, spoken: Option<String>, moves: Option<String>, tx: &mut Tx) {
        let (inside, ring) = (tx.focus_within("notice") && tx.focused().is_some_and(|k| k.starts_with("notice-")), tx.focus_visible());
        self.notice_open = None;
        let Some(n) = self.notice.as_mut() else { return };
        (n.title, n.detail, n.spoken, n.error) = (ACCESS_RESTORED.to_owned(), detail, spoken, false);
        (n.remedy, n.paged_words, n.list, n.place, n.system) = (false, None, None, None, None);
        (n.action, n.until, n.answers) = match moves {
            Some(id) => (Some(NoticeAction::MoveOut(id)), f64::INFINITY, Some(t + 4.0)),
            None => (None, t + 4.0, None),
        };
        if !inside {
            return;
        }
        let Some(n) = self.notice.as_ref() else { return };
        let card = match (&n.action, &self.screen) {
            (Some(NoticeAction::MoveOut(_)), Screen::Record) => "last-move",
            (Some(NoticeAction::MoveOut(_)), Screen::Detail(_)) => "detail-move",
            _ => "close",
        };
        let to = crate::ui::notice_buttons(self, n).first().map_or(card, |(k, _)| *k);
        self.focus_toast(to, ring, tx);
    }

    /// The first button of an away take's page, which its Space presses: Locate where its file
    /// isn't in its place; where it is, what lets Medio read it: Show in Finder, for its Get Info,
    /// or Privacy & Security, where macOS keeps Medio out. Where its disk isn't answering, Check
    /// Again.
    pub(crate) fn away_lead(&self, id: &str) -> &'static str {
        match self.library.iter().find(|r| r.id == id).and_then(|r| r.gone) {
            Some(library::Gone::Unread) => "detail-show",
            Some(library::Gone::Blocked) => "detail-privacy",
            Some(library::Gone::Quiet) => "detail-check",
            _ => "detail-locate",
        }
    }

    /// Check Again, for a take whose disk wasn't responding: looked at now, waited on as Play is.
    /// Back, it's as when the 2 s look finds it. Away another way now, focus on the button goes
    /// to the page's new first one. Still not responding, it says so, as Medio keeps looking: on
    /// the take's page in its panel, in place of its words, and heard; elsewhere in a toast that
    /// names the take, and goes once that take is no longer so.
    pub fn check_again(&mut self, id: &str, tx: &mut Tx) {
        let pressed = tx.focus_within("detail-away");
        if self.verify(id, None) {
            self.back_here(id, tx);
            self.quiet_answered(id, tx);
            return;
        }
        match self.away_lead(id) {
            "detail-check" => {
                let Some(r) = self.library.iter().find(|r| r.id == id) else { return };
                let (title, still) = (r.title.clone(), library::still_quiet(&r.path));
                if matches!(&self.screen, Screen::Detail(d) if d == id) {
                    self.still_quiet = Some(id.to_owned());
                    tx.announce(&still, rune::LiveRegion::Polite);
                } else {
                    self.notify_about(id, &format!("Couldn’t check “{}”", format::one_line(&title)), &still);
                }
            }
            lead if pressed => tx.focus_when_shown(lead, tx.focus_visible()),
            _ => {}
        }
    }

    /// Takes the index had lost, found in their folders by the entry each carries, listed again.
    fn added_back(&mut self, n: usize) {
        let (title, detail) = match n {
            1 => ("1 recording added back to the Library".to_owned(), "Medio found it in its folder. It was saved while the Library couldn’t be updated, or renamed."),
            _ => (format!("{n} recordings added back to the Library"), "Medio found them in its folders. They were saved while the Library couldn’t be updated, or renamed."),
        };
        self.notify(&title, detail, None, false);
    }

    /// A folder the launch read after it showed the Library ([`library::Part`]). Its takes are
    /// as found now, where nothing has been done to their rows since: a row moved, or found
    /// elsewhere, or removed, stays as it is. A rename since keeps its name. The takes found in
    /// it are listed, in place of the row of one that was away. Those a Medio left in its stages
    /// are said as at launch. Its word over the rows goes.
    fn answered(&mut self, mut part: library::Part, tx: &mut Tx) {
        let said = self.deferred.contains(&part.folder);
        self.deferred.retain(|d| *d != part.folder);
        self.copies = std::mem::take(&mut part.copies);
        let (mut changed, mut listed) = (part.renumbered, false);
        let mut news = Vec::new();
        // What a look at its file found, over the row the launch listed.
        let read = |r: &mut Recording, now: &Recording| {
            let (title, renamed) = if now.renamed > r.renamed { (now.title.clone(), now.renamed) } else { (r.title.clone(), r.renamed) };
            *r = Recording { title, renamed, gone: r.gone, ..now.clone() };
        };
        for (was, now) in &part.listed {
            let Some(r) = self.library.iter_mut().find(|r| r.id == now.id && r.path == *was) else { continue };
            read(r, now);
            news.push((now.id.clone(), now.gone));
            changed = true;
        }
        let mut added = 0;
        for take in &part.found {
            if self.engine.removed.contains(&take.id) {
                continue;
            }
            match self.library.iter_mut().find(|r| r.id == take.id) {
                Some(r) if r.gone.is_some() => {
                    read(r, take);
                    news.push((take.id.clone(), take.gone));
                }
                Some(_) => continue,
                None => {
                    added += usize::from(part.recovered.contains(&take.id));
                    for app in take.apps.clone() {
                        self.ensure_icon(&app);
                    }
                    self.library.push(take.clone());
                    listed = true;
                }
            }
            changed = true;
        }
        self.library.sort_by_key(|r| std::cmp::Reverse(r.created));
        // Its word over the rows fades and folds as they rise, though nothing in the window caused
        // it, where that's all that changes. A row that comes, or comes back, lands at once, as
        // the engine's news does, and the word with it: a word fading out over rows that have
        // already risen would draw over them.
        listed |= news.iter().any(|(id, gone)| self.library.iter().any(|r| r.id == *id && r.gone != *gone));
        if said && !listed {
            tx.animated();
        }
        // Away or back as each is now: back, its page plays it, and what was said of its disk goes.
        for (id, gone) in news {
            let away = self.library.iter().any(|r| r.id == id && r.gone.is_some());
            self.mark_gone(&id, gone);
            if away && gone.is_none() {
                self.back_here(&id, tx);
                self.quiet_answered(&id, tx);
            }
        }
        self.sync_away();
        let doubted: Vec<String> = self.library.iter().filter(|r| r.may_not_play && !self.doubtful.contains(&r.id)).map(|r| r.id.clone()).collect();
        self.doubtful.extend(doubted);
        for id in self.library.iter().filter(|r| r.is_video() && r.gone.is_none()).map(|r| r.id.clone()).collect::<Vec<_>>() {
            self.ensure_thumb(&id);
        }
        if changed {
            self.engine.save_library(&self.library);
        }
        // Said as its word over the rows goes, where nothing else says the look is done.
        let name = library::volume(&part.folder).unwrap_or_else(|| folder_name(&part.folder));
        if added > 0 {
            self.added_back(added);
        } else if part.unfinished.is_empty() {
            tx.announce(&format!("Finished checking “{name}”"), rune::LiveRegion::Polite);
        }
        self.unfinished(&part.unfinished);
        self.nothing_to_search(tx);
    }

    /// A toast about take `id`'s file, which goes once that take is no longer away as it says
    /// ([`quiet_answered`](Self::quiet_answered)).
    fn notify_about(&mut self, id: &str, title: &str, detail: &str) {
        self.notify(title, detail, None, true);
        if let Some(n) = self.notice.as_mut().filter(|n| n.title == title) {
            n.about = Some(id.to_owned());
        }
    }

    /// A take dragged out of the window whose file couldn't be read ([`Msg::Undragged`]), so
    /// nothing went: marked away as Play would mark it, and said, naming the take. What its disk
    /// says once it responds comes back as the 2 s look's would. Back, it's only back: nothing is
    /// dragged in its stead.
    fn undragged(&mut self, id: &str, path: &Path, gone: library::Gone) {
        let Some(r) = self.library.iter().find(|r| r.id == id && r.path == path) else { return };
        let title = format!("Couldn’t drag “{}”", format::one_line(&r.title));
        self.mark_gone(id, Some(gone));
        self.notify_about(id, &title, &gone.words(path));
    }

    /// What was said of take `id` being away, by Check Again or a drag, goes once that take is no
    /// longer so: its panel's word and its toast. Focus on the toast goes to the page, with its
    /// ring as it had it.
    fn quiet_answered(&mut self, id: &str, tx: &mut Tx) {
        if self.library.iter().any(|r| r.id == id && r.gone == Some(library::Gone::Quiet)) {
            return;
        }
        if self.still_quiet.as_deref() == Some(id) {
            self.still_quiet = None;
        }
        if self.notice.as_ref().is_none_or(|n| n.about.as_deref() != Some(id)) {
            return;
        }
        let on = tx.focus_within("notice");
        self.notice = None;
        if on {
            tx.focus_when_shown(self.page_focus(), tx.focus_visible());
        }
    }

    /// A take whose file was away, back while its page shows: a movie's picture comes back with
    /// it. Focus in the page's word on it (Open System Settings, say) goes to Play, with its ring
    /// as it had it: that's what getting it back was for, and the word is going. Focus moved on
    /// elsewhere stays.
    fn back_here(&mut self, id: &str, tx: &mut Tx) {
        let here = matches!(&self.screen, Screen::Detail(d) if d == id);
        if here && self.library.iter().any(|r| r.id == id && r.is_video()) {
            self.checked_player(id);
        }
        if here && tx.focus_within("detail-away") {
            tx.focus_when_shown("detail-play", tx.focus_visible());
        }
    }

    /// The copy of take `id` a folder the launch read holds, while its own disk isn't responding
    /// and its folder hasn't been read: what its page offers in its place ([`Self::use_copy`]).
    pub fn copy_of(&self, id: &str) -> Option<&Recording> {
        let r = self.library.iter().find(|r| r.id == id && r.gone == Some(library::Gone::Quiet))?;
        self.copies.iter().find(|c| c.id == id && c.path != r.path)
    }

    /// Use Copy, on the page of a take whose disk isn't responding: the copy found elsewhere,
    /// checked as the take's as a file Locate chose is, then played from there. Until it's
    /// checked, the row keeps the file the index had.
    pub fn use_copy(&mut self, id: &str, tx: &mut Tx) {
        let Some(path) = self.copy_of(id).map(|c| c.path.clone()) else { return };
        let keys = tx.focus_visible() || tx.by_keys();
        self.locate_at = None;
        self.check_file(id, &path, None, keys, tx);
    }

    /// Presses [`away_lead`](Self::away_lead).
    pub fn press_away_lead(&mut self, id: &str, tx: &mut Tx) {
        match self.away_lead(id) {
            "detail-show" => self.reveal_take(id, tx),
            "detail-check" => self.check_again(id, tx),
            "detail-privacy" => {
                let _ = tx.open_url(FILES_SETTINGS_URL);
            }
            _ => self.locate(id, tx),
        }
    }

    /// A take whose file isn't where it was saved: so marked, and what acts on its file is off.
    fn mark_gone(&mut self, id: &str, gone: Option<library::Gone>) {
        let Some(i) = self.library.iter().position(|r| r.id == id) else { return };
        if self.library[i].gone != gone {
            self.library[i].gone = gone;
            if gone.is_some() {
                self.stop_playback_of(id);
                self.thumbs.remove(id);
                // Its Move Again has nothing in its stage to move now: that toast goes, showing
                // or waiting its turn. Move Again pressed on its page says why, as Locate does.
                let ours = |n: &Notice| matches!(&n.action, Some(NoticeAction::MoveOut(m)) if m == id);
                self.retry.retain(|n| !ours(n));
                if self.behind.as_ref().is_some_and(ours) {
                    self.behind = None;
                }
                if self.notice.as_ref().is_some_and(ours) {
                    self.notice = None;
                }
            } else {
                // Back: its tag says what it's called now, as a rename while away changed it.
                // Written off the main thread: its disk may be slow to answer, a share say.
                if !self.demo {
                    self.engine.retag(self.library[i].clone());
                }
                self.ensure_thumb(id);
            }
        }
        self.sync_away();
    }

    /// Another file was put at a take's path as Medio moved its file (`library::Kept::Changed`),
    /// so Medio left the take's alone. Where the other file couldn't be put back, where it is.
    fn changed_notice(&mut self, title: &str, (verb, kept): (&str, &str), moved: &str, stray: Option<library::Displaced>) {
        let words = match &stray {
            None => format!("The file changed before Medio could {verb}, so {kept}."),
            Some(d) => {
                let name = d.at.file_name().map_or(String::new(), |n| format::one_line(&n.to_string_lossy()));
                format!("The file changed before Medio could {verb}. The file put in its place {moved} “{name}”, and Medio couldn’t put it back.")
            }
        };
        self.notify(title, &words, stray.as_ref().map(|d| NoticeAction::Reveal(d.at.clone())), true);
        if let Some(d) = &stray {
            self.note_displaced(title, d);
        }
    }

    /// Whether a take's file carries its own entry now (`library::tag`): one that doesn't is
    /// listed only by the index, which a failed write leaves it out of.
    fn note_tagged(&mut self, id: &str, tagged: bool) {
        if self.demo {
            return;
        }
        self.untagged.retain(|u| u != id);
        if !tagged {
            self.untagged.push(id.to_owned());
        }
    }

    /// Locate Recording…: the file picker, in the folder the take was saved in, then the file
    /// chosen checked as the take's before the Library plays it from there.
    pub fn locate(&mut self, id: &str, tx: &mut Tx) {
        self.locate_at = None;
        self.locate_again(id, tx);
    }

    /// Locate chosen in a take's menu: focus goes back to the row or card the menu was for.
    pub fn locate_in_menu(&mut self, id: &str, from: RenameAt, tx: &mut Tx) {
        let at = match from {
            RenameAt::Sidebar => format!("recent-{id}"),
            RenameAt::Title => self.away_lead(id).to_owned(),
            RenameAt::LastTake => "last-play".to_owned(),
            RenameAt::Row => format!("take-{id}"),
        };
        self.locate_at = Some((id.to_owned(), at));
        self.locate_again(id, tx);
    }

    /// Locate on the Library's alert strip: focus goes back to it, and once the file is found, to
    /// the Show in Finder that stands there then.
    pub fn locate_from_alert(&mut self, id: &str, tx: &mut Tx) {
        self.locate_at = Some((id.to_owned(), "alert-locate".to_owned()));
        self.locate_again(id, tx);
    }

    /// Locate's Open panel again, for Choose Another…: focus still goes back where Locate was.
    /// A file chosen before, still being checked, goes on being checked until another is chosen
    /// for the take: a picker cancelled leaves it, as does one for another take.
    pub fn locate_again(&mut self, id: &str, tx: &mut Tx) {
        let Some(take) = self.library.iter().find(|r| r.id == id) else { return };
        // It opens in the folder the take was saved in, where that answers in time, asked off
        // this thread: a share gone quiet holds up neither Stop nor the clock as the picker
        // comes. One whose disk isn't responding isn't asked. Else in the recordings folder.
        let quiet = take.gone == Some(library::Gone::Quiet);
        let dir = take.path.parent().filter(|d| !quiet && self.engine.folder_answers(d)).map_or_else(|| self.prefs.folder(if take.is_video() { Kind::Screen } else { Kind::Audio }), Path::to_path_buf);
        let ext = take.path.extension().map(|e| e.to_string_lossy().into_owned());
        let options = rune::FileDialogOptions {
            title: format!("Where is “{}”?", take.title),
            directory: Some(dir),
            filters: ext.map(|e| vec![(if take.is_video() { "Movies" } else { "Recordings" }.to_owned(), vec![e])]).unwrap_or_default(),
            ..rune::FileDialogOptions::default()
        };
        let id = id.to_owned();
        // Cancelled, focus goes back to the Locate that was pressed, or stood for the question's
        // Choose Another…, with its ring if it was reached by the keyboard.
        let keys = tx.focus_visible() || tx.by_keys();
        tx.open_file(options, move |s: &mut State, answer, tx| match answer {
            Ok(Some(path)) => s.located(&id, &path, keys, tx),
            Ok(None) => {
                s.focus_soon(s.locate_from(&id), keys, tx);
                s.locate_at = None;
            }
            Err(e) => {
                s.notify("Couldn’t show the file picker", &e.0, None, true);
                s.focus_soon(s.locate_from(&id), keys, tx);
                s.locate_at = None;
            }
        });
    }

    /// Where Locate is for take `id`: where its menu was, when Locate was chosen there; else on
    /// the page that's open, the take's page's Locate…, the Last Take card's on Record, its own
    /// row in the Library. Where the page has none for it (another take's page, or Record with
    /// another card), its row in the sidebar, else the Library's.
    pub(crate) fn locate_from(&self, id: &str) -> String {
        // The alert strip's Locate only while the strip stands for this take: dismissed, or another
        // alert in its place, the take's own place.
        let strip = self.alert.as_ref().is_some_and(|a| a.action.as_ref() == Some(&NoticeAction::Take(id.to_owned())));
        if let Some((of, at)) = &self.locate_at && of == id && (at != "alert-locate" || strip) {
            return at.clone();
        }
        match &self.screen {
            Screen::Detail(d) if d == id => self.away_lead(id).to_owned(),
            Screen::Record if self.last_take.as_deref() == Some(id) => "last-play".to_owned(),
            Screen::Library => format!("take-{id}"),
            _ if crate::ui::sidebar::recent(self).iter().any(|r| r.id == id) => format!("recent-{id}"),
            _ => "nav-library".to_owned(),
        }
    }

    /// The file chosen for take `id`, checked as the take's off the UI thread, as a disk slow to
    /// respond holds up nothing else: not Stop, the clock or the rest of the Library
    /// ([`Engine::locate`]). What it finds comes back to [`Self::found_file`].
    fn located(&mut self, id: &str, path: &Path, keys: bool, tx: &mut Tx) {
        self.check_file(id, path, None, keys, tx);
    }

    /// [`Self::located`], for Locate's file or Use This File's (with what it was when chosen,
    /// `stamp`). In the demo, the Library's own takes alone tell whose it is, at once, but for a
    /// file whose name begins "slow", which answers 1.5 s on, as one on a disk slow to respond.
    fn check_file(&mut self, id: &str, path: &Path, stamp: Option<library::Stamp>, keys: bool, tx: &mut Tx) {
        let Some(take) = self.library.iter().find(|r| r.id == id).cloned() else { return };
        self.drop_locating(id);
        // A question still waiting on another file chosen for it is put by, with its toast.
        self.reviews.retain(|r| r.id != id);
        if self.notice.as_ref().is_some_and(|n| n.action == Some(NoticeAction::Review(id.to_owned()))) {
            self.notice = None;
        }
        let focus = tx.focused().map(str::to_owned);
        let look = self.engine.locate(take, path.to_owned(), self.library.clone(), stamp.clone());
        let slow = self.demo && path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("slow"));
        let due = slow.then_some(self.clock + 1.5);
        let (page, busy) = (self.screen.clone(), self.busy());
        self.locating.push(Locating { id: id.to_owned(), path: path.to_owned(), look, since: self.clock, keys, said: false, focus, stamp, due, page, busy });
        if self.demo && !slow {
            self.demo_found(look);
        }
        tx.wake_after(std::time::Duration::ZERO);
    }

    /// The demo's answer to the file chosen under look `look`: the take's, unless another take's
    /// in the Library, or its name says "unproven", when it's the take's size and nothing more.
    fn demo_found(&mut self, look: u64) {
        let Some(l) = self.locating.iter().find(|l| l.look == look) else { return };
        let Some(take) = self.library.iter().find(|r| r.id == l.id) else { return };
        let unproven = l.path.file_name().is_some_and(|n| n.to_string_lossy().contains("unproven"));
        let found = match self.owned_by_another(&l.id, &l.path) {
            Some(why) => Err(library::Refused::Other(why)),
            None if unproven && l.stamp.is_none() => Ok(library::Located::Unproven { take: Recording { path: l.path.clone(), gone: None, ..take.clone() }, stamp: library::Stamp::demo(), near: false }),
            None => Ok(library::Located::Found(Recording { path: l.path.clone(), gone: None, ..take.clone() }, true)),
        };
        self.engine.post().send(crate::engine::Msg::Located(l.look, l.id.clone(), l.path.clone(), found));
    }

    /// Puts by the file being checked for take `id`, as another is chosen for it: its answer says
    /// nothing, and its word goes. Another take's goes on.
    fn drop_locating(&mut self, id: &str) {
        if let Some(i) = self.locating.iter().position(|l| l.id == id) {
            self.locating.remove(i);
            self.engine.drop_locate(id);
            self.unsay_checking();
        }
    }

    /// The take a look said to be taking a while is for, the last said where there are more:
    /// the one the toast names.
    pub fn checking_said(&self) -> Option<&Locating> {
        self.locating.iter().rev().find(|l| l.said)
    }

    /// What the toast says of a look at the file chosen for take `id`.
    fn checking_words(&self, id: &str) -> Option<String> {
        self.library.iter().find(|r| r.id == id).map(|r| format!("Medio is checking that it’s the file of “{}”.", format::one_line(&r.title)))
    }

    /// Says a look at a chosen file is taking a while: in the take's panel on its page, which
    /// keeps the toast away there, and in the toast elsewhere, naming the take, as it turns.
    fn say_checking(&mut self, look: u64) {
        let Some(l) = self.locating.iter_mut().find(|l| l.look == look) else { return };
        l.said = true;
        let id = l.id.clone();
        let Some(words) = self.checking_words(&id) else { return };
        self.notify(CHECKING_FILE, &words, None, false);
        if let Some(n) = &mut self.notice {
            n.until = f64::INFINITY;
        }
    }

    /// The look's toast goes as its answer comes or it's put by, or names the take whose look is
    /// still said to be under way, where another's is.
    fn unsay_checking(&mut self) {
        let Some(n) = self.notice.as_ref().filter(|n| n.title == CHECKING_FILE) else { return };
        let left = self.checking_said().map(|l| (l.look, l.id.clone()));
        match left {
            None => self.notice = None,
            Some((look, id)) if self.checking_words(&id).as_deref() != Some(n.detail.as_str()) => self.say_checking(look),
            Some(_) => {}
        }
    }

    /// What the look at a file chosen for take `id` found: the file as the take's, the question
    /// whether to use it, or why not. A look put by since says nothing. Focus goes on as Locate's
    /// always has where it's still where the look left it, or on the Locate it came from; moved
    /// on meanwhile, it stays where the user put it.
    fn found_file(&mut self, look: u64, id: &str, found: Result<library::Located, library::Refused>, tx: &mut Tx) {
        let Some(at) = self.locating.iter().position(|l| l.look == look && l.id == id) else { return };
        let l = self.locating.remove(at);
        self.unsay_checking();
        if !self.library.iter().any(|r| r.id == id) {
            return;
        }
        let now = tx.focused().map(str::to_owned);
        let stayed = now.is_none() || now == l.focus || now.as_deref() == Some(self.locate_from(id).as_str());
        let keys = stayed.then_some(l.keys);
        // Another page open since, or a take started: what it asks or says waits in a toast that
        // names the take, rather than taking the keyboard over what the user moved on to.
        let moved_on = self.screen != l.page || self.busy() && !l.busy;
        match found {
            Ok(library::Located::Found(take, tagged)) => self.adopt(id, take, tagged, keys, tx),
            // Use This File's own file, found unproven again, can't be: it was asked about.
            Ok(library::Located::Unproven { take, stamp, near }) if l.stamp.is_none() && moved_on => self.review_later(id, take.path, stamp, near),
            Ok(library::Located::Unproven { take, stamp, near }) if l.stamp.is_none() => self.ask_use(id, take.path, stamp, near),
            Ok(library::Located::Unproven { .. }) => {}
            Err(why) => self.refused_as(id, why, moved_on),
        }
    }

    /// Whose file `path` is, when it's another entry's in the Library: in the demo, by its path.
    pub(crate) fn owned_by_another(&self, id: &str, path: &Path) -> Option<String> {
        self.library.iter().find(|r| r.id != id && r.gone.is_none_or(|g| g == library::Gone::Quiet) && r.path == path).map(|other| format!("That’s the file of another recording in the Library, “{}”.", other.title))
    }

    /// Why the file chosen isn't used: another file, said so; one that couldn't be read to tell,
    /// with Choose Another, as it may be the right one once it can be.
    pub fn refused(&mut self, id: &str, why: library::Refused) {
        self.refused_as(id, why, false);
    }

    /// [`Self::refused`], said after the user moved on from where the file was chosen
    /// (`moved_on`): its title names the take, and it goes as any toast with a button does,
    /// rather than stand over the page now open.
    fn refused_as(&mut self, id: &str, why: library::Refused, moved_on: bool) {
        let Some(title) = self.library.iter().find(|r| r.id == id).map(|r| format::one_line(&r.title)) else { return };
        let (head, words) = match why {
            library::Refused::Other(why) if moved_on => (format!("That isn’t the file of “{title}”"), format!("{why} Choose the recording’s own file instead.")),
            library::Refused::Other(why) => ("That isn’t this recording".to_owned(), format!("{why} Choose this recording’s own file instead.")),
            library::Refused::Unread(why) if moved_on => (format!("Couldn’t check the file for “{title}”"), why),
            library::Refused::Unread(why) => ("Couldn’t check that file".to_owned(), why),
            library::Refused::Unkept if moved_on => (format!("Medio can’t keep track of the file for “{title}”"), UNKEPT.to_owned()),
            library::Refused::Unkept => ("Medio can’t keep track of that file".to_owned(), UNKEPT.to_owned()),
            library::Refused::Dropped => return,
        };
        self.notify(&head, &words, Some(NoticeAction::Relocate(id.to_owned())), true);
        if moved_on {
            return;
        }
        // A choice that can take reading names against each other: it stays until it's answered,
        // closed or its page is left, not timed out from under the keyboard.
        if let Some(n) = &mut self.notice {
            n.paged = Some(self.screen.clone());
            n.until = f64::INFINITY;
        }
    }

    /// A file the take's size with nothing else that proves it: used only on the user's word, so
    /// asked in an alert, Choose Another… its default. It goes with the page it was asked on.
    pub fn ask_use(&mut self, id: &str, path: PathBuf, stamp: library::Stamp, near: bool) {
        let Some(ask) = self.use_question(id, path, stamp, near) else { return };
        self.ask(ask);
    }

    /// The question [`Self::ask_use`] asks.
    fn use_question(&self, id: &str, path: PathBuf, stamp: library::Stamp, near: bool) -> Option<UseAsk> {
        let take = self.library.iter().find(|r| r.id == id)?;
        let name = path.file_name().map_or(String::new(), |n| format::one_line(&n.to_string_lossy()));
        let title = format!("Use “{name}” for “{}”?", take.title);
        let detail = format!("{} Use it only if you’re sure.", unproven_words(near));
        Some(UseAsk { id: id.to_owned(), path, stamp, title, detail })
    }

    fn ask(&mut self, ask: UseAsk) {
        // A passing notice would sit under the alert, saying something else. A folder look's
        // way in comes back after.
        self.keep_retry();
        self.notice = None;
        self.use_ask = Some(ask);
    }

    /// [`Self::ask_use`], where its answer came after the user moved on: a toast that names the
    /// take, with Review File… for the question, which stays until it's answered or closed, put
    /// by for any other and back after it, as a take's Move Again is.
    fn review_later(&mut self, id: &str, path: PathBuf, stamp: library::Stamp, near: bool) {
        let Some(ask) = self.use_question(id, path, stamp, near) else { return };
        let Some(title) = self.library.iter().find(|r| r.id == id).map(|r| format::one_line(&r.title)) else { return };
        self.reviews.retain(|r| r.id != id);
        self.reviews.push(ask);
        self.notify(&format!("Review the file for “{title}”"), &unproven_words(near), Some(NoticeAction::Review(id.to_owned())), false);
    }

    /// Review File…: the question about the file chosen for take `id`, as it would have come.
    pub fn review(&mut self, id: &str) {
        let Some(i) = self.reviews.iter().position(|r| r.id == id) else { return };
        let ask = self.reviews.remove(i);
        if self.library.iter().any(|r| r.id == id) {
            self.ask(ask);
        }
    }

    /// The Locate alert answered: this file, or another chosen (`Choose Another…`).
    pub fn answer_use(&mut self, this: bool, tx: &mut Tx) {
        let Some(ask) = self.use_ask.take() else { return };
        if this {
            self.use_file(&ask.id, &ask.path, &ask.stamp, tx);
        } else {
            self.locate_again(&ask.id, tx);
        }
    }

    /// The Locate alert's Cancel, or Esc: nothing is used, and focus goes back to the Locate it
    /// came from, on the take's page or its row: with its ring when a key closed it, as focus a
    /// key moves is shown, and as the alert had it otherwise.
    pub fn cancel_use(&mut self, by_key: bool, tx: &mut Tx) {
        let Some(ask) = self.use_ask.take() else { return };
        tx.focus_when_shown(self.locate_from(&ask.id), by_key || tx.focus_visible());
        self.locate_at = None;
    }

    /// The file the user says is the take's, used while it's still the file they chose and no
    /// other entry's: tagged, so it's found by itself from here on. Checked off the UI thread,
    /// as Locate's file is ([`Self::located`]).
    pub fn use_file(&mut self, id: &str, path: &Path, stamp: &library::Stamp, tx: &mut Tx) {
        let keys = tx.focus_visible() || tx.by_keys();
        self.check_file(id, path, Some(stamp.clone()), keys, tx);
    }

    /// The take, played from where its file was found: by its tag from here on, if its file
    /// carries it (`tagged`), else only by the index. Focus goes on with a ring where the way
    /// here was by the keyboard (`keys`), as a cancelled Locate's goes back; None where it has
    /// moved on since the file was chosen, and stays.
    fn adopt(&mut self, id: &str, take: Recording, tagged: bool, keys: Option<bool>, tx: &mut Tx) {
        let Some(i) = self.library.iter().position(|r| r.id == id) else { return };
        // Over the row as it is now: a rename while the file was checked keeps its title, in the
        // index and, written again off this thread, on the file.
        let (take, behind) = found_over(&self.library[i], take);
        let dir = take.path.parent().map(|d| d.to_owned());
        if let Some(dir) = take.path.parent().filter(|_| !self.demo) {
            self.prefs.saved_in(dir);
        }
        self.library[i] = take;
        if behind && tagged && !self.demo {
            self.engine.retag(self.library[i].clone());
        }
        self.ensure_thumb(id);
        if matches!(&self.screen, Screen::Detail(d) if d == id) && self.library[i].is_video() {
            self.ensure_player(id);
        }
        self.sync_away();
        if !self.demo {
            self.note_tagged(id, tagged);
            self.engine.save_library(&self.library);
        }
        // By its folder's name, cut in the middle where long, so the toast stays a line or two even
        // over a running take's scope: the whole path is in its tooltip, and VoiceOver says it.
        // The name holds together on one line, its spaces and hyphens no place to break, and any
        // line breaks in it are spaces: at most 20 columns, so it fits the toast's line.
        let full = dir.as_deref().map(format::tilde).unwrap_or_default();
        let name = dir.as_deref().and_then(|d| d.file_name()).map(|n| format::middle(&format::one_line(&n.to_string_lossy()), 20)).filter(|n| !n.trim().is_empty() && full != "~");
        let name = name.as_deref().map(format::unbroken);
        // A folder whose name is only spaces has none to show: it's said to be in its parent.
        let blank = dir.as_deref().filter(|d| d.file_name().is_some_and(|n| format::one_line(&n.to_string_lossy()).is_empty()));
        let plain = blank.and_then(Path::parent).map_or_else(|| full.clone(), |p| format!("a folder in {}", format::tilde(p)));
        // Off its page (from Recent's menu, on another take's page, or on Record), the toast names
        // the take it found, so it doesn't read as the open page's: cut as the folder is, whole
        // for VoiceOver. On its page it says "it", and names it once that page is left.
        let title = self.library[i].title.clone();
        let here = matches!(&self.screen, Screen::Detail(d) if d == id);
        // What's linked, not that it plays: a file Medio can read may still not play, which only
        // playing it tells, and its page says so then. The take is what uses it, "it" on its page.
        let which = |it: bool, cut: bool| if it { "It".to_owned() } else if cut { format!("“{}”", format::unbroken(&format::middle(&format::one_line(&title), 24))) } else { format!("“{title}”") };
        let words = |it: bool, cut: bool, at: &str| format!("{} uses the file in {at} now.", which(it, cut));
        let shown = |it: bool| name.as_deref().map_or_else(|| words(it, true, &plain), |name| words(it, true, &format!("the “{name}” folder")));
        self.notify(RECORDING_LINKED, &shown(here), None, false);
        if let Some(n) = self.notice.as_mut() {
            n.spoken = Some(words(here, false, &full));
            n.paged_words = Some(PagedWords { id: id.to_owned(), here: (shown(true), Some(words(true, false, &full))), away: (shown(false), Some(words(false, false, &full))) });
            n.place = Some(full);
        }
        // On its page, Play; on Record, the Last Take card's Play, where Locate was; in the
        // Library, its own row, where Locate was pressed; on the alert's strip, its Show in Finder.
        let to = match self.locate_from(id) {
            at if at.starts_with("detail-") => "detail-play".to_owned(),
            at if at == "alert-locate" => "alert-reveal".to_owned(),
            at => at,
        };
        self.locate_at = None;
        if let Some(keys) = keys {
            self.focus_soon(to, keys, tx);
        }
    }

    /// Focus asked from a file dialog's answer goes on the next frame: in the answer's own, the
    /// window taking focus back from the dialog puts it back where it was before the dialog.
    fn focus_soon(&mut self, key: String, ring: bool, tx: &mut Tx) {
        self.focus_next = Some((key, ring));
        tx.wake_after(std::time::Duration::ZERO);
    }

    /// The empty Library's first button: back to the take while one is on, else Record.
    fn library_empty_focus(&self) -> &'static str {
        if self.busy() { "library-show-recording" } else { "library-new" }
    }

    /// The page's first control, where focus goes when what held it goes: in the Library its
    /// alert's way out, the index's Retry, the rows (Clear, when a search hides them all); on a
    /// take's page Play, or what brings its file back; on Record its button.
    fn page_focus(&self) -> &'static str {
        match &self.screen {
            Screen::Library if self.alert.is_some() => self.alert.as_ref().map_or("takes", |a| self.alert_key(a)),
            Screen::Library if self.index_alert.is_some() => "index-retry",
            Screen::Library if self.library.is_empty() => self.library_empty_focus(),
            Screen::Library if self.visible().next().is_none() => "library-clear",
            Screen::Library => "takes",
            Screen::Detail(id) if self.library.iter().any(|r| r.id == *id && r.gone.is_some()) => self.away_lead(id),
            Screen::Detail(_) => "detail-play",
            _ => "record-button",
        }
    }

    /// Closes the toast in sight, `shown`, as its close box does: that one only. Closing the
    /// quit's notice cancels the quit; closing the index's leaves its strip. With the keyboard in
    /// it, focus goes back where the toast came from (a refusal's Locate, what copied), else to
    /// the page's first control: never out of the page to the window's first.
    pub fn close_toast(&mut self, shown: Shown, tx: &mut Tx) {
        let n = match shown {
            Shown::Passing => self.notice.as_ref(),
            Shown::Alert => self.alert.as_ref(),
            Shown::Index => self.index_alert.as_ref(),
        };
        let Some(n) = n else { return };
        let quit = n.action == Some(NoticeAction::CancelQuit);
        let back = match &n.action {
            Some(NoticeAction::Relocate(id)) => Some(id.clone()),
            _ => None,
        };
        let from = n.from.clone();
        let inside = tx.focus_within("notice");
        self.notice_open = None;
        match shown {
            Shown::Alert => self.dismiss_alert(),
            Shown::Index => self.index_toast_hidden = true,
            Shown::Passing if quit => self.cancel_quit(),
            Shown::Passing => self.notice = None,
        }
        if inside {
            let to = match (back, from) {
                (Some(id), _) => self.locate_from(&id),
                (None, Some(from)) if self.still_shown(&from) => from,
                (None, _) => self.page_focus().to_owned(),
            };
            tx.focus_when_shown(to, tx.focus_visible());
        }
    }

    /// Whether what focus was on is still there to go back to: not on a page left since, a Library
    /// row a search or the kind filter has hidden, a strip dismissed, Clear once the search is,
    /// the Last Take card under a take, a title scrolled into the toolbar, a button a file's
    /// going or coming back has swapped, nor a Recent row gone from the sidebar or a sidebar hidden.
    fn still_shown(&self, key: &str) -> bool {
        let library = self.screen == Screen::Library;
        let take = self.recording();
        if let Some(row) = key.strip_prefix("take-") {
            // The row, or a button in it: Play, or in its place the way to its file.
            let on = |r: &Recording| {
                let what = row.strip_suffix(r.id.as_str()).and_then(|w| w.strip_suffix('-'));
                row == r.id || match what {
                    Some("play") => r.gone.is_none(),
                    Some(w @ ("show" | "privacy" | "locate")) => r.gone.is_some() && self.away_lead(&r.id).strip_prefix("detail-") == Some(w),
                    Some("title-edit") => self.renaming.as_ref().is_some_and(|(id, at)| *id == r.id && *at == RenameAt::Row),
                    _ => false,
                }
            };
            return library && self.visible().any(on);
        }
        if let Some(id) = key.strip_prefix("recent-") {
            return self.sidebar.is_open() && crate::ui::sidebar::recent(self).iter().any(|r| r.id == id);
        }
        if key.starts_with("nav-") {
            return self.sidebar.is_open();
        }
        // A Library strip's button, while its strip stands and has it.
        for (at, n) in [("alert-", &self.alert), ("behind-", &self.alert_behind), ("index-", &self.index_alert)] {
            if let Some(on) = key.strip_prefix(at) {
                return library && n.as_ref().is_some_and(|n| self.strip_has(n, at == "index-", on));
            }
        }
        if let Some(on) = key.strip_prefix("last-") {
            let last = self.last_take.as_deref().and_then(|id| self.library.iter().find(|r| r.id == id));
            let card = self.screen == Screen::Record && !self.busy() && !self.scope.yields.get() && last.is_some();
            // Slim, the card keeps Play, Open and its close: the rest are on the take's page.
            let slim = last.is_some_and(|r| self.mode == Mode::Apps && self.scope.compact.get() && r.stopped.is_none());
            // Play where it plays, or Locate… in its place; Show in Finder where its file is
            // there to show; Copy where it can be read. Dimmed, they can't take focus.
            return card && match on {
                "play" => last.is_some_and(|r| !r.gone.is_some_and(library::Gone::there)),
                "reveal" => !slim && last.is_some_and(|r| r.gone.is_none_or(library::Gone::there)),
                "copy" => !slim && last.is_some_and(|r| r.gone.is_none()),
                "trash" => !slim,
                "move" => !slim && last.is_some_and(|r| r.stopped.is_none() && r.gone.is_none() && library::meant_path(&r.path).is_some()),
                // The card's word on the index is about its take: there while it isn't listed.
                "retry" | "index" => self.index_alert.is_some() && last.is_some_and(|r| self.unindexed(&r.id)),
                "title-edit" => self.renaming.as_ref().is_some_and(|(id, at)| self.last_take.as_ref() == Some(id) && *at == RenameAt::LastTake),
                _ => true,
            };
        }
        if key.starts_with("record-") {
            return self.screen == Screen::Record;
        }
        match key {
            "library-clear" => library && !self.library.is_empty() && self.visible().next().is_none(),
            "library-new" | "library-show-recording" => library && self.library.is_empty() && key == self.library_empty_focus(),
            "library-pick" => library && self.library.is_empty() && !self.busy(),
            "library-search" => library && self.searchable(),
            // The kind filter, only while there are both kinds: trashing the one screen recording
            // takes it away.
            "library-filter" => library && self.library.iter().any(|r| r.is_video()) && self.library.iter().any(|r| !r.is_video()),
            k if k.starts_with("library-") => library,
            "detail-rename" => take.is_some() && !self.title_handed.get(),
            "detail-move" => take.is_some_and(|r| r.gone.is_none() && library::meant_path(&r.path).is_some()),
            "detail-title-edit" => take.is_some() && self.renaming.as_ref().is_some_and(|(_, at)| *at == RenameAt::Title),
            "detail-play" | "detail-wave" | "detail-back" | "detail-forward" | "detail-copy" => take.is_some_and(|r| r.gone.is_none()),
            "detail-reveal" => take.is_some_and(|r| r.gone.is_none_or(library::Gone::there)),
            "detail-remove" => take.is_some_and(|r| r.gone.is_some()),
            "detail-locate" | "detail-show" | "detail-privacy" => take.is_some_and(|r| r.gone.is_some() && self.away_lead(&r.id) == key),
            k if k.starts_with("detail-") => take.is_some(),
            "facts-toggle" => take.is_some() && self.facts_folded.get(),
            "sidebar-toggle" => true,
            "live-open" => self.busy() && self.screen != Screen::Record,
            "live-stop" => self.is_recording() && self.screen != Screen::Record,
            "kind" => self.screen == Screen::Record,
            "mode" | "quality-button" => self.screen == Screen::Record && !self.busy(),
            "display" => self.screen == Screen::Record && !self.busy() && self.prefs.kind == Kind::Screen && (self.displays.len() > 1 || self.display_missing()),
            "mic" => self.screen == Screen::Record && !self.busy() && self.prefs.kind == Kind::Audio && self.mode == Mode::Mic && (self.inputs.len() > 1 || self.mic_missing()),
            k if k.starts_with("app-") => {
                let app = &k["app-".len()..];
                let listed = match self.prefs.kind {
                    Kind::Screen => self.windows.iter().any(|w| w.key == app),
                    Kind::Audio => self.apps.iter().any(|a| a.key == app),
                };
                self.screen == Screen::Record && !self.busy() && self.mode == Mode::Apps && listed
            }
            // Anything else may have gone with what it was part of (a note's button, an alert's,
            // a popover's): the page's first control, rather than a key another control shares.
            _ => false,
        }
    }

    /// Whether a Library strip for `n` has the button `on` (`ui::library::strip`): what its action
    /// offers, a take's Locate… and Show in Finder swapping as its file goes and comes back, Copy
    /// Details where macOS said why, and Dismiss on any but the index's.
    fn strip_has(&self, n: &Notice, index: bool, on: &str) -> bool {
        let away = |id: &str| crate::ui::away(self, id);
        match (on, &n.action) {
            ("dismiss", _) => !index,
            ("copy", _) => n.system.is_some() && n.details().is_some(),
            ("locate", Some(NoticeAction::Take(id))) => away(id),
            ("reveal", Some(NoticeAction::Take(id))) => !away(id),
            ("open", Some(NoticeAction::Take(_))) => true,
            ("reveal", Some(NoticeAction::Retry)) => self.unindexed_reveal().is_some(),
            ("retry", Some(NoticeAction::Retry)) => true,
            ("folder", Some(NoticeAction::Folder(_))) => true,
            ("reveal", Some(NoticeAction::Recovered(_))) => true,
            ("reveal", Some(NoticeAction::Unsaved(folder))) => folder.is_some(),
            ("quit", Some(NoticeAction::Unsaved(_))) => true,
            _ => false,
        }
    }

    /// The key focus is on, as a toast or the quit alert keeps it to give focus back: a switch's
    /// own key rather than its segment's, which every switch's shares ("segment0"), and for a
    /// name being edited, what it's the name of, which stays once the editing ends.
    fn focus_key(&self, tx: &Tx) -> Option<String> {
        let focused = tx.focused()?;
        if !focused.starts_with("segment") && focused != "input" {
            return Some(focused.to_owned());
        }
        let named = self.renaming.as_ref().map(|(id, at)| match at {
            RenameAt::Title => "detail-rename".to_owned(),
            RenameAt::LastTake => "last-rename".to_owned(),
            RenameAt::Row => format!("take-{id}"),
            RenameAt::Sidebar => format!("recent-{id}"),
        });
        let owner = ["kind", "mode", "library-filter", "library-search"].into_iter().find(|k| tx.focus_within(k)).map(str::to_owned);
        owner.or(named)
    }

    fn trashed(&mut self, id: &str, landed: Option<PathBuf>) {
        // Focus on the take goes to the row after it, or before, or the way back to rows when
        // none are left: not to the sidebar. On Record, the card's gone, so to Record.
        let shown: Vec<&str> = self.visible().map(|r| r.id.as_str()).collect();
        let near = match shown.iter().position(|r| *r == id) {
            Some(i) => shown.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| shown.get(j))),
            // Not in the list as it shows (trashed from its page, which a search or the kind
            // filter hides it from): the first row it does show; Clear only where it shows none.
            None => shown.first(),
        };
        let to = match (&self.screen, near) {
            (Screen::Record, _) => "record-button".to_owned(),
            (_, Some(near)) => format!("take-{near}"),
            _ if self.library.len() > 1 => "library-clear".to_owned(),
            _ => self.library_empty_focus().to_owned(),
        };
        // From the sidebar, to the Recent row after it, or before, or to Library.
        let recent: Vec<&str> = crate::ui::sidebar::recent(self).into_iter().map(|r| r.id.as_str()).collect();
        let side = recent.iter().position(|r| *r == id).and_then(|i| recent.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| recent.get(j))));
        let side = side.map_or("nav-library".to_owned(), |r| format!("recent-{r}"));
        let from = if self.screen == Screen::Record { "last-".to_owned() } else { id.to_owned() };
        self.trash_focus = Some((to, from, matches!(&self.screen, Screen::Detail(d) if d == id), side));
        let index = self.library.iter().position(|r| r.id == id);
        if let Some(i) = index {
            let take = self.library.remove(i);
            if !self.engine.loaded {
                self.early_out.push(take.id.clone());
            }
            self.thumbs.remove(id);
            // Its Undo button, and Edit › Undo Move to Trash (⌘Z), say how to put it back. A
            // take whose file is away only leaves the list.
            // One removed while its file is away stays removed: a launch that finds its file in a
            // folder Medio looks in doesn't list it again.
            if take.gone.is_some() {
                self.engine.removed.push(take.id.clone());
                self.notify("Removed from the Library", &format!("The file for “{}” wasn’t touched.", take.title), Some(NoticeAction::Undo(true)), false);
            } else {
                self.notify("Moved to the Trash", &take.title, Some(NoticeAction::Undo(false)), false);
                if let Some(n) = &mut self.notice {
                    n.named = true;
                }
            }
            // While an earlier take is being put back, this Undo can't act yet: its toast stays
            // until it can, and then has its 10 seconds (`behind_undo`), so it never runs out
            // before it was ever of use.
            if self.restoring.is_some() && let Some(n) = self.notice.as_mut().filter(|n| matches!(n.action, Some(NoticeAction::Undo(_)))) {
                n.until = f64::INFINITY;
            }
            // An earlier take's Undo put by meanwhile is no longer what Undo does.
            self.parked = None;
            self.undo = Some(Trashed { take, index: i, landed });
            self.sync_away();
        }
        if self.last_take.as_deref() == Some(id) {
            self.last_take = None;
        }
        // Its page goes with it, as any page left does: Locate's question and place with it.
        if matches!(&self.screen, Screen::Detail(d) if d == id) {
            self.open(Screen::Library);
        }
        if !self.demo {
            self.engine.save_library(&self.library);
        }
    }

    /// Brings back the last take moved to the Trash.
    pub fn undo_trash(&mut self, tx: &mut Tx) {
        // One put back at a time: the next Undo waits for the last one's file.
        if self.restoring.is_some() {
            return;
        }
        let Some(t) = self.undo.take() else { return };
        let on_undo = tx.focused() == Some("notice-undo");
        let in_list = self.screen == Screen::Library && tx.focused().is_none_or(|f| f == "takes" || f.starts_with("take-"));
        self.undo_focus = (on_undo || in_list).then(|| (tx.focus_visible(), on_undo, tx.focused().map(str::to_owned)));
        // Its own toast goes; any other gives way as the put-back's toast comes in, a folder's
        // way in put by to come back (`keep_retry`). One put by for it has nothing left to do.
        self.notice.take_if(|n| matches!(n.action, Some(NoticeAction::Undo(_))));
        self.parked = None;
        match (&t.landed, self.demo) {
            _ if t.take.gone.is_some() => self.restored(t, false, tx),
            (Some(from), false) => {
                self.engine.untrash(t.take.clone(), from.clone());
                self.notify(PUTTING_BACK, &t.take.title, None, false);
                // Until the file's back, however long its disk takes: not timed out first.
                if let Some(n) = &mut self.notice {
                    n.named = true;
                    n.until = f64::INFINITY;
                }
                self.restoring = Some(t);
            }
            (None, false) => self.notify("Couldn’t put it back", "Open the Trash and choose Put Back.", None, true),
            (_, true) => self.restored(t, false, tx),
        }
    }

    /// The take's back in the Library; `renamed` when a file had taken its name, so it's back
    /// under a new one.
    fn restored(&mut self, t: Trashed, renamed: bool, tx: &mut Tx) {
        let id = t.take.id.clone();
        self.engine.removed.retain(|r| *r != id);
        // Listed again already, from where its file is now: that row stays, and isn't doubled.
        if self.library.iter().any(|r| r.id == id) {
            self.notify("It’s in the Library already", &format!("“{}” was listed again from its folder.", t.take.title), Some(NoticeAction::Take(id.clone())), false);
            return self.focus_restored(&id, tx);
        }
        let title = t.take.title.clone();
        let file = t.take.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let index = t.index.min(self.library.len());
        self.library.insert(index, t.take);
        self.ensure_thumb(&id);
        self.sync_away();
        if !self.demo {
            self.engine.save_library(&self.library);
        }
        let detail = if renamed { format!("Another file has its name now, so it’s back as “{file}”.") } else { format!("“{title}” is back in the Library.") };
        self.notify("Put back", &detail, Some(NoticeAction::Take(id.clone())), false);
        self.focus_restored(&id, tx);
    }

    /// Focus after Undo, where it was in the list or on Undo: on the take's row, back in the
    /// list; where the list doesn't show it (another page, a search), from Undo to the toast's
    /// Open, which takes Undo's place.
    fn focus_restored(&mut self, id: &str, tx: &mut Tx) {
        let Some((ring, on_undo, at)) = self.undo_focus.take() else { return };
        // Not from where focus has gone since it was asked: another row, or the Undo of a take
        // trashed meanwhile, whose toast stays in front.
        let undo_up = self.undo_in_front || self.notice.as_ref().is_some_and(|n| matches!(n.action, Some(NoticeAction::Undo(_))));
        let moved = match tx.focused() {
            None => false,
            Some("notice-undo") => undo_up,
            Some(k) => on_undo || at.as_deref() != Some(k),
        };
        if moved {
            return;
        }
        if self.screen == Screen::Library && self.visible().any(|r| r.id == id) {
            self.selected = Some(id.to_owned());
            tx.focus_when_shown(format!("take-{id}"), ring);
        } else if on_undo && !undo_up {
            self.focus_toast("notice-open", ring, tx);
        }
    }

    /// What a put-back says when it lands, said behind the toast of a take trashed meanwhile:
    /// that toast, whose Undo is now ready, stays in front for its full while, and this shows
    /// once it closes. What VoiceOver is told then, once, wherever focus is: that Undo is ready.
    fn behind_undo(&mut self, say: impl FnOnce(&mut State)) -> Option<String> {
        let next = self.undo.is_some();
        let undo = self.notice.take_if(|n| next && matches!(n.action, Some(NoticeAction::Undo(_))));
        let open = if undo.is_some() { self.notice_open.take() } else { None };
        self.undo_in_front = undo.is_some();
        say(self);
        self.undo_in_front = false;
        let mut n = undo?;
        n.until = self.clock + 10.0;
        let shown = self.notice.replace(n);
        self.wait_behind(shown);
        self.notice_open = open;
        self.undo.as_ref().map(|t| format!("Undo is ready for “{}”", format::one_line(&t.take.title)))
    }

    // Playback

    pub fn playing(&self, id: &str) -> bool {
        self.playback.as_ref().is_some_and(|p| p.id == id && p.player.is_playing())
    }

    pub fn play_time(&self, id: &str) -> f64 {
        if let Some((demo_id, t)) = &self.demo_position {
            return if demo_id == id { *t } else { 0.0 };
        }
        match &self.playback {
            Some(p) if p.id == id => p.player.time(),
            _ => 0.0,
        }
    }

    pub fn ensure_player(&mut self, id: &str) -> Option<&Player> {
        let fresh = self.playback.as_ref().is_none_or(|p| p.id != id);
        // Mid-rename or mid-move, its file is on its way to its new place: it plays once it's
        // there, from where its worker checked it (`file_renamed`, `moved_out`).
        if fresh && (self.is_renaming(id) || self.is_moving(id)) {
            return None;
        }
        // Only the take's own file plays: one moved or replaced since is found out here.
        if fresh && !self.verify(id, None) {
            return None;
        }
        self.checked_player(id)
    }

    /// [`ensure_player`](Self::ensure_player) for a take whose file a worker has just checked
    /// (a look, Locate, a check that found it back): not checked again here, so a slow disk
    /// never holds the window, and Stop with it.
    pub fn checked_player(&mut self, id: &str) -> Option<&Player> {
        if self.playback.as_ref().is_none_or(|p| p.id != id) {
            let r = self.library.iter().find(|r| r.id == id && r.gone.is_none())?;
            let player = if r.is_video() {
                // Movies start muted; a recording is watched with its sound.
                let p = Player::file(r.path.clone());
                p.set_muted(false);
                p
            } else {
                Player::audio(r.path.clone())
            };
            if let Some(wake) = self.waker.clone() {
                player.set_waker(wake);
            }
            self.playback = Some(Playback { id: id.to_owned(), player });
        }
        self.playback.as_ref().map(|p| &p.player)
    }

    /// Play from a list: audio plays in place; a movie opens on its page, where its picture
    /// shows, and plays there.
    pub fn play_from_list(&mut self, id: &str, tx: &mut Tx) {
        // A take whose file is away has nothing to play: its page says why, and how to find it.
        if self.library.iter().any(|r| r.id == id && r.gone.is_some()) {
            return self.open_take(id, tx);
        }
        let movie = self.library.iter().any(|r| r.id == id && r.is_video());
        if movie && !self.playing(id) {
            self.open_take(id, tx);
        }
        self.toggle_play(id);
    }

    pub fn toggle_play(&mut self, id: &str) {
        if self.demo {
            return;
        }
        let ended = self.playback.as_ref().is_some_and(|p| p.id == id && matches!(p.player.state(), rune::PlayerState::Ended));
        // Pressed while its file is on its way to a new name or folder, it says so, and waits.
        if self.playback.as_ref().is_none_or(|p| p.id != id) && (self.still_renaming(id) || self.still_moving(id)) {
            return;
        }
        let keep = self.trim.as_ref().filter(|t| t.id == id).map(|t| t.edit.clone());
        let Some(player) = self.ensure_player(id) else { return };
        if player.is_playing() {
            player.pause();
        } else {
            let at = player.time();
            let from = match &keep {
                // Trimming, it plays what's kept: from its start, at its end or before it.
                Some(e) if ended || e.ended(at) || at < e.start => Some(e.start),
                Some(e) => e.skip(at),
                None if ended => Some(0.0),
                None => None,
            };
            if let Some(to) = from {
                player.seek(to);
            }
            // At the speed the trim gives where it plays from; as recorded otherwise.
            let rate = keep.as_ref().map_or(1.0, |e| e.rate_at(from.unwrap_or(at))) as f32;
            if player.rate() != rate {
                player.set_rate(rate);
            }
            player.play();
        }
    }

    pub fn seek(&mut self, id: &str, fraction: f32, exact: bool) {
        let Some(seconds) = self.library.iter().find(|r| r.id == id).map(|r| r.seconds) else { return };
        if self.demo {
            return;
        }
        let Some(player) = self.ensure_player(id) else { return };
        let to = seconds * fraction.clamp(0.0, 1.0) as f64;
        if exact { player.seek(to) } else { player.seek_fast(to) }
    }

    pub fn skip(&mut self, id: &str, by: f64) {
        let Some(seconds) = self.library.iter().find(|r| r.id == id).map(|r| r.seconds) else { return };
        if self.demo {
            return;
        }
        let Some(player) = self.ensure_player(id) else { return };
        player.seek((player.time() + by).clamp(0.0, seconds));
    }

    pub fn stop_playback(&mut self) {
        if let Some(p) = self.playback.take() {
            p.player.pause();
        }
    }

    // Trim

    /// The take's trim, while its page has one.
    pub fn trimming(&self, id: &str) -> Option<&crate::trim::Trim> {
        self.trim.as_ref().filter(|t| t.id == id)
    }

    /// Whether the take's trim is being saved: its file is being read, so nothing moves it.
    pub fn trim_saving(&self, id: &str) -> bool {
        self.trimming(id).is_some_and(|t| t.saving.is_some())
    }

    /// Whether Trim can start on the take: one whose file is here, long enough to cut, and not on
    /// its way to a new name or folder.
    pub fn can_trim(&self, id: &str) -> bool {
        self.trim.as_ref().is_none_or(|t| t.saving.is_none())
            && !self.is_renaming(id)
            && !self.is_moving(id)
            && self.library.iter().any(|r| r.id == id && r.gone.is_none() && r.seconds >= 2.0 * crate::trim::LEAST)
    }

    /// Trim (⌘T): the take's scrubber becomes a bar with an end to drag at each side, and a part
    /// dragged across it can be cut out. Focus goes to the bar, whose keys do the rest.
    pub fn start_trim(&mut self, id: &str, tx: &mut Tx) {
        if self.trimming(id).is_some() {
            tx.focus("detail-wave", tx.by_keys() || tx.focus_visible());
            return;
        }
        if !self.can_trim(id) {
            return;
        }
        let Some(seconds) = self.library.iter().find(|r| r.id == id).map(|r| r.seconds) else { return };
        self.cancel_rename();
        // File Info folds away while trimming, whose row of buttons takes its place.
        self.facts_open = false;
        self.trim = Some(crate::trim::Trim::new(id, seconds));
        tx.focus("detail-wave", tx.by_keys() || tx.focus_visible());
    }

    /// Cancel: the take as it was, its trim let go. Not while it's being saved.
    pub fn cancel_trim(&mut self, tx: &mut Tx) {
        if self.trim.as_ref().is_some_and(|t| t.saving.is_none()) {
            self.trim = None;
            tx.focus("detail-trim", tx.focus_visible());
        }
    }

    /// I and O: the start, or the end, where the playhead is.
    pub fn trim_end_here(&mut self, start: bool) {
        let Some(id) = self.trim.as_ref().filter(|t| t.saving.is_none()).map(|t| t.id.clone()) else { return };
        let at = self.play_time(&id);
        if let Some(trim) = &mut self.trim {
            trim.chosen = None;
            trim.step(|e| {
                if start { e.set_start(at) } else { e.set_end(at) }
                true
            });
        }
    }

    /// X, or Cut with nothing chosen: marking a part to cut starts, a click where it starts and
    /// one where it ends, or stops if it had.
    pub fn trim_toggle_marking(&mut self) {
        if let Some(trim) = self.trim.as_mut().filter(|t| t.saving.is_none()) {
            trim.toggle_marking();
        }
    }

    /// Return while marking: a mark at the playhead, as a click there. Whether it was marking.
    pub fn trim_mark_here(&mut self) -> bool {
        let Some(id) = self.trim.as_ref().filter(|t| t.saving.is_none() && t.marking.is_some()).map(|t| t.id.clone()) else { return false };
        let at = self.play_time(&id);
        self.trim.as_mut().is_some_and(|t| t.mark(at))
    }

    /// Esc while marking: marking stops, and the trim stays. Whether it was marking.
    pub fn trim_stop_marking(&mut self) -> bool {
        match self.trim.as_mut().filter(|t| t.saving.is_none() && t.marking.is_some()) {
            Some(t) => {
                t.toggle_marking();
                true
            }
            None => false,
        }
    }

    /// The pointer over the trim bar while marking, `x` into it of `w`, or gone from it: where a
    /// click would mark, drawn.
    pub fn trim_over(&mut self, id: &str, at: Option<[f32; 2]>) {
        if let Some(trim) = self.trim.as_mut().filter(|t| t.id == id && t.marking.is_some()) {
            trim.over = at.filter(|[_, w]| *w > 0.0).map(|[x, w]| (x / w).clamp(0.0, 1.0) as f64 * trim.edit.length);
        }
    }

    /// ⌫: the part dragged across, cut out. Whether there was one to cut.
    pub fn trim_cut(&mut self) -> bool {
        let Some(trim) = self.trim.as_mut().filter(|t| t.saving.is_none()) else { return false };
        let Some((a, b)) = trim.chosen.take() else { return false };
        trim.step(|e| e.cut(a, b));
        true
    }

    /// A speed for the part chosen, or for the whole take between its ends where none is: a step
    /// Undo goes back on. The part stays chosen, to be given another. Whether it changed anything.
    pub fn trim_speed(&mut self, rate: f64) -> bool {
        let Some(trim) = self.trim.as_mut().filter(|t| t.saving.is_none()) else { return false };
        let (a, b) = trim.chosen.unwrap_or((trim.edit.start, trim.edit.end));
        trim.step(|e| e.set_speed(a, b, rate))
    }

    /// Size's menu: the take made smaller as `shrink` says, and whether it changed.
    pub fn trim_shrink(&mut self, shrink: medio_screen::Shrink) -> bool {
        let Some(trim) = self.trim.as_mut().filter(|t| t.saving.is_none()) else { return false };
        trim.step(|e| std::mem::replace(&mut e.shrink, shrink) != shrink)
    }

    /// How the take being trimmed is encoded again where it's made smaller, at the quality
    /// recordings are made at where Size doesn't say.
    pub fn trim_plan(&self, r: &Recording, edit: &crate::trim::Edit) -> Option<medio_screen::Plan> {
        r.plan(edit.shrink, self.prefs.video.quality, edit.kept())
    }

    /// [ and ]: the part chosen, or the whole take where none is, a speed slower or faster, as
    /// Speed's menu lists them. Whether it changed.
    pub fn trim_speed_step(&mut self, by: i32) -> bool {
        use crate::trim::SPEEDS;
        let Some(trim) = self.trim.as_ref().filter(|t| t.saving.is_none() && t.marking.is_none()) else { return false };
        let (a, b) = trim.chosen.unwrap_or((trim.edit.start, trim.edit.end));
        // Where it plays at more than one speed, the step is from as recorded.
        let now = trim.edit.rate_of(a, b).unwrap_or(1.0);
        let at = SPEEDS.iter().position(|&r| r >= now - 1e-9).unwrap_or(SPEEDS.len() - 1) as i32;
        let to = SPEEDS[(at + by).clamp(0, SPEEDS.len() as i32 - 1) as usize];
        self.trim_speed(to)
    }

    /// ⌘Z while trimming: back a step. Whether there was one.
    pub fn trim_undo(&mut self) -> bool {
        self.trim.as_mut().filter(|t| t.saving.is_none()).is_some_and(crate::trim::Trim::undo)
    }

    /// A drag on the trim bar, `w` wide, at `x` from its leading edge (from `from` where it
    /// began), or on an end's handle (`end`, the start's for true), `dx` from where it began:
    /// from an end, that end, with the picture showing where it is; from anywhere else, the
    /// playhead, choosing the part dragged across once it moves. A click, without moving, only
    /// moves the playhead, or, marking, marks where the part starts, then where it ends. A
    /// cancelled drag leaves the trim as it was.
    pub fn trim_drag(&mut self, id: &str, end: Option<bool>, phase: rune::Phase, [x, from, dx, w]: [f32; 4], cancelled: bool) {
        use crate::trim::Grab;
        use rune::Phase;
        /// How near an end, in points, a press takes hold of it.
        const GRIP: f32 = 8.0;
        let Some(trim) = self.trim.as_mut().filter(|t| t.id == id && t.saving.is_none()) else { return };
        let length = trim.edit.length;
        if length <= 0.0 || w <= 0.0 {
            return;
        }
        let at = |x: f32| (x / w).clamp(0.0, 1.0) as f64 * length;
        let px = |t: f64| (t / length) as f32 * w;
        let t = at(x);
        // Marking, with where the part starts marked, a press marks where it ends.
        if phase == Phase::Down && end.is_none() && matches!(trim.marking, Some(Some(_))) {
            trim.mark(t);
            self.scrub = None;
            self.seek(id, (t / length) as f32, true);
            return;
        }
        let to = match phase {
            Phase::Down => {
                let (from_start, from_end) = ((x - px(trim.edit.start)).abs(), (x - px(trim.edit.end)).abs());
                let grab = match end {
                    Some(true) => Grab::Start,
                    Some(false) => Grab::End,
                    // Marking, a press by an end marks there, rather than taking hold of it.
                    None if trim.marking.is_some() => Grab::Choose(t),
                    None if from_start <= GRIP && from_start <= from_end => Grab::Start,
                    None if from_end <= GRIP => Grab::End,
                    None => Grab::Choose(t),
                };
                trim.before = Some(trim.edit.clone());
                trim.grab = Some(grab);
                match grab {
                    Grab::Start => trim.edit.start,
                    Grab::End => trim.edit.end,
                    Grab::Choose(_) => {
                        trim.chosen = None;
                        t
                    }
                }
            }
            Phase::Move | Phase::Up => match trim.grab {
                // A handle moves its end by as far as it's dragged, wherever it's drawn now.
                Some(Grab::Start) => {
                    let t = match (end, &trim.before) {
                        (Some(_), Some(was)) => was.start + (dx / w) as f64 * length,
                        _ => t,
                    };
                    trim.edit.set_start(t);
                    trim.chosen = None;
                    trim.edit.start
                }
                Some(Grab::End) => {
                    let t = match (end, &trim.before) {
                        (Some(_), Some(was)) => was.end + (dx / w) as f64 * length,
                        _ => t,
                    };
                    trim.edit.set_end(t);
                    trim.chosen = None;
                    trim.edit.end
                }
                Some(Grab::Choose(began)) => {
                    if (x - from).abs() > 3.0 {
                        let (a, b) = (began.min(t).max(trim.edit.start), began.max(t).min(trim.edit.end));
                        trim.chosen = (b - a >= crate::trim::LEAST).then_some((a, b));
                    }
                    t
                }
                None => return,
            },
        };
        let up = phase == Phase::Up;
        if up {
            // Marking, a click marks where the part starts; a drag across it chooses it at once.
            if let (Some(Grab::Choose(began)), Some(None), false) = (trim.grab, trim.marking, cancelled) {
                match trim.chosen {
                    Some(_) => trim.toggle_marking(),
                    None => {
                        trim.mark(began);
                    }
                }
            }
            trim.grab = None;
            match trim.before.take() {
                Some(was) if cancelled => {
                    trim.edit = was;
                    trim.chosen = None;
                }
                Some(was) if was != trim.edit => trim.past.push(was),
                _ => {}
            }
        }
        self.scrub = (!up).then_some((to / length) as f32);
        if !(up && cancelled) {
            self.seek(id, (to / length) as f32, up);
        }
    }

    /// Save as New Take, or Replace: the parts kept copied into a new take beside this one, in
    /// its folder. Replace moves this one to the Trash once the new one is saved: Undo (⌘Z)
    /// brings it back.
    pub fn save_trim(&mut self, replace: bool) {
        let Some(trim) = self.trim.as_ref().filter(|t| t.saving.is_none() && t.edit.changed()) else { return };
        let (id, edit) = (trim.id.clone(), trim.edit.clone());
        if self.still_renaming(&id) || self.still_moving(&id) {
            return;
        }
        // Only the take's own file is cut: one moved or replaced since is found out here.
        if !self.verify(&id, Some("Couldn’t save the trimmed take")) {
            self.trim = None;
            return;
        }
        let Some(from) = self.library.iter().find(|r| r.id == id).cloned() else { return };
        let draft = self.trimmed_draft(&from, &edit, replace);
        if let Some(p) = self.playback.as_ref().filter(|p| p.id == id) {
            p.player.pause();
        }
        if let Some(trim) = &mut self.trim {
            trim.saving = Some((0.0, replace));
            trim.chosen = None;
        }
        if !self.demo {
            // A part at another speed is encoded at the take's own frame rate, and at the
            // quality recordings are made at now; one made smaller, as Size says.
            let how = medio_screen::Reencode { fps: from.video.as_ref().map(|v| v.fps), quality: self.prefs.video.quality, shrink: edit.shrink };
            self.engine.trim(from, draft, edit.pieces(), how, replace);
        }
    }

    /// The new take a trim makes, as it's begun: beside the take in its folder, named for it,
    /// "Trimmed" (Replace keeps its title), listed beside it, with its waveform cut to match.
    fn trimmed_draft(&self, from: &Recording, edit: &crate::trim::Edit, replace: bool) -> Recording {
        let dir = from.path.parent().unwrap_or(Path::new("/"));
        let stem = from.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| from.title.clone());
        // A sound made smaller is Apple Lossless or AAC, in an .m4a, whatever it was.
        let ext = match from.sound_shrunk(edit.shrink) {
            Some((a, _)) => a.format.extension().to_owned(),
            None => from.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
        };
        let path = library::fresh_path(dir, &crate::trim::title(&stem), &ext);
        let len = path.file_stem().map_or(0, |s| s.to_string_lossy().len());
        let mut now = format::now_unix();
        while self.library.iter().any(|r| r.id == format!("{now}-{len}")) {
            now += 1;
        }
        // Made smaller, it's listed as it will be until the engine says how it was; a sound, as
        // it will be.
        let mut from = from.clone();
        if let Some(plan) = self.trim_plan(&from, edit).filter(|_| !edit.shrink.is_none()) {
            from.encoded(&plan);
        }
        from.shrink_sound(edit.shrink);
        Recording {
            id: format!("{now}-{len}"),
            title: if replace { from.title.clone() } else { crate::trim::title(&from.title) },
            path,
            seconds: edit.kept(),
            bytes: 0,
            wave: edit.wave(&from.wave),
            stopped: None,
            file: None,
            disk: None,
            may_not_play: false,
            renamed: 0,
            gone: None,
            ..from
        }
    }

    /// Trim's new take is saved: listed beside the take it came from, and its page opens in that
    /// one's place. Replace moves that one to the Trash, whose toast has its Undo.
    fn trimmed(&mut self, from: &str, take: Recording, tagged: bool, unmoved: Option<std::io::Error>, replace: bool, tx: &mut Tx) {
        let id = take.id.clone();
        if !tagged {
            self.untagged.push(id.clone());
        }
        let (path, title, line) = (take.path.clone(), take.title.clone(), format!("{} · {}", format::clock(take.seconds), format::bytes(take.bytes)));
        let spoken = format!("{}, {}", format::spoken(take.seconds), format::bytes(take.bytes));
        self.made.push(id.clone());
        let at = self.library.iter().position(|r| r.id == from).unwrap_or(0);
        self.library.insert(at, take);
        self.ensure_thumb(&id);
        if !self.demo {
            self.engine.save_library(&self.library);
        }
        if self.trim.as_ref().is_some_and(|t| t.id == from) {
            self.trim = None;
        }
        let here = self.screen == Screen::Detail(from.to_owned());
        if here {
            self.stop_playback_of(from);
            self.open_take(&id, tx);
        }
        match unmoved {
            // Kept in a temporary folder: the take it came from stays, whatever was asked.
            Some(e) => self.kept_in_stage(&id, &path, &e),
            None if replace => self.trash(from),
            None => {
                self.notify(&format!("Saved “{title}”"), &line, (!here).then(|| NoticeAction::Take(id.clone())), false);
                if let Some(n) = self.notice.as_mut().filter(|n| n.title.starts_with("Saved")) {
                    n.spoken = Some(spoken);
                }
            }
        }
    }

    /// Trimming, playback keeps to what's kept: over each cut, each part at its speed, and it
    /// stops at the end. A drag on the bar has the playhead where the pointer is. How long until
    /// it next has to look, while it plays.
    fn keep_to_trim(&mut self) -> Option<f64> {
        let clock = self.clock;
        // Away from a trim, a take plays as it was recorded.
        if let Some(p) = self.playback.as_ref().filter(|p| self.trim.as_ref().is_none_or(|t| t.id != p.id) && p.player.rate() != 1.0) {
            p.player.set_rate(1.0);
        }
        let trim = self.trim.as_mut().filter(|t| t.grab.is_none() && t.saving.is_none())?;
        let player = self.playback.as_ref().filter(|p| p.id == trim.id && p.player.is_playing()).map(|p| &p.player)?;
        let t = player.time();
        if trim.edit.ended(t) {
            player.pause();
            player.seek(trim.edit.end);
            return None;
        }
        if let Some(to) = trim.edit.skip(t) {
            // A seek still on its way isn't asked for again.
            if !trim.jumped.is_some_and(|(was, when)| was == to && clock - when < 0.5) {
                player.seek(to);
                trim.jumped = Some((to, clock));
            }
            return Some(0.03);
        }
        // Each part at its speed, the wait until the next change taken at that speed.
        let rate = trim.edit.rate_at(t);
        if player.rate() != rate as f32 {
            player.set_rate(rate as f32);
        }
        let next = trim.edit.cuts_shown().map(|c| c.0).chain([trim.edit.end]).chain(trim.edit.next_speed(t)).filter(|&b| b > t).fold(f64::INFINITY, f64::min);
        Some((next - t) / rate)
    }

    // Frame loop

    /// Applies worker results and steps the scope. True when the view must rebuild.
    /// Opens the microphone Microphone's waveform hears while it shows in a window that can be
    /// seen, lets it go as soon as it doesn't, and draws what it heard since the last frame.
    /// Scenes and `--demo` hear a scripted voice, and open nothing.
    fn follow_listen(&mut self, seen: bool, t: f64, tx: &mut Tx) {
        let want = self.listen_to().filter(|_| seen).map(|m| m.uid.clone());
        if self.listen.on.as_ref().map(|(uid, _)| uid) != want.as_ref() {
            if let Some(monitor) = self.listen.stop() {
                self.engine.unlisten(monitor);
            }
            if let Some(uid) = want {
                if !self.demo {
                    self.engine.listen(uid.clone());
                }
                self.listen.on = Some((uid, None));
            }
        }
        if self.listen.on.is_none() {
            return;
        }
        if self.demo {
            self.listen.hear_demo(t, 8.0);
        } else if let Some((uid, Some(monitor))) = &self.listen.on {
            // Unplugged as it was heard: the waveform goes until the inputs change.
            if monitor.error().is_some() {
                let uid = uid.clone();
                if let Some(monitor) = self.listen.stop() {
                    self.engine.unlisten(monitor);
                }
                self.listen.failed = Some(uid);
                return;
            }
            self.listen.hear();
        }
        self.listen.draw(t);
        tx.wake_after(std::time::Duration::ZERO);
    }

    pub fn poll(&mut self, t: f64, tx: &mut Tx) -> bool {
        let was = self.clock;
        self.clock = t;
        self.toast_came = false;
        // What the toast says as the frame starts, whichever notice it shows: a standing alert's
        // as much as a passing one's (`toast_came`, below).
        let toast_was = self.toast_said();
        if let Some((key, ring)) = self.focus_next.take() {
            tx.focus_when_shown(key, ring);
        }
        // A start failure's words about the picks and the display go once either changes.
        if self.start_scope.as_ref().is_some_and(|was| *was != self.pick_scope()) {
            self.start_scope = None;
            if self.alert.as_ref().is_some_and(|a| a.title == START_FAILED) {
                self.dismiss_alert();
            }
        }
        crate::sync_menus(self.menu_state());
        // Its folder item by its words, which a change in Settings to where takes go changes too.
        let shown = (self.standing_alert().map(str::to_owned), self.blocked_fix(), self.tray_folder(), self.failure_standing());
        if shown != self.tray_shown {
            self.tray_shown = shown;
            self.update_tray();
        }
        if self.screen == Screen::Record && self.mode == Mode::Apps && !self.busy() {
            let now = (self.last_take.clone(), self.prefs.kind);
            if self.chips_shown.as_ref() != Some(&now) {
                self.chips_shown = Some(now);
                self.reveal_chip = self.first_picked().map(|key| (format!("app-{key}"), t + 0.1));
            }
            if let Some((key, _)) = self.reveal_chip.take_if(|(_, due)| t >= *due) {
                tx.scroll_into_view(key);
            }
        } else {
            self.chips_shown = None;
            self.reveal_chip = None;
        }
        // What the engine brings lands as it comes. A toast that comes, goes or says something new
        // in its place, though, moves as one a click brings does, and so does the room its page
        // makes for it, whether the engine brings it (a take saved or moved, or one that couldn't
        // be) or the clock (its time up, one that waited behind it, a launch's word on takes as
        // they're let in). What else changes with it still lands (`toast_came`): a take's card,
        // row or page says its new words in place of the old, not over them.
        let mut changed = false;
        for msg in self.engine.drain() {
            // A read of the room left changes the page only where what it says changes.
            if let Msg::Room(dir, free, bytes) = msg {
                changed |= self.roomed(dir, free, bytes);
                continue;
            }
            // So does a new picture of the display for Screen › Area, which draws without one.
            if let Msg::Shot(id, frame) = msg {
                changed |= self.shot(id, frame);
                continue;
            }
            changed = true;
            self.apply(msg, tx);
        }
        // Trimming, playback keeps to what's kept, woken as it reaches the next cut or the end.
        if let Some(wait) = self.keep_to_trim() {
            tx.wake_after(std::time::Duration::from_secs_f64(wait.clamp(0.004, 0.25)));
        }
        // The Record page says the room left where the next take goes, for either kind, read
        // every 2 s off the UI thread, so switching kinds has it already. Only while the window
        // shows: Rune wakes this once as it shows again, which reads it at once.
        let seen = tx.window_visible();
        if !self.demo && seen && self.screen == Screen::Record && matches!(self.rec, Rec::Idle) {
            if t - self.room_t >= 2.0 {
                self.room_t = t;
                for kind in [Kind::Audio, Kind::Screen] {
                    self.ask_room(self.prefs.folder(kind), None);
                }
            }
            tx.wake_after(std::time::Duration::from_secs(2));
        }
        // Screen › Area shows its display as it is: a picture taken off the UI thread about once
        // a second while the editor shows, and at once for a display just chosen. Never before
        // the grant, which would make macOS prompt, nor while the window is hidden or covered.
        if seen && self.screen == Screen::Record && self.screen_allowed == Some(true)
            && let Some((id, width)) = crate::ui::area_drawn(self) {
                if self.area_asked.is_none_or(|(on, at)| on != id || t - at >= AREA_SHOT_EVERY) {
                    self.area_asked = Some((id, t));
                    // Pixels for points on a Retina screen; a smaller one scales it down.
                    self.engine.snapshot(id, (width * 2.0).ceil() as u32);
                }
                tx.wake_after(std::time::Duration::from_secs_f64(AREA_SHOT_EVERY));
            }
        let pending = self.icons.values().filter(|i| !i.is_ready()).count();
        if pending != self.icons_pending {
            self.icons_pending = pending;
            changed = true;
        }
        if self.prefs != self.saved_prefs {
            self.saved_prefs = self.prefs.clone();
            // A quit stopped for settings that couldn't be written spoke of those: these are
            // new, and the next quit says whether they were kept.
            self.leave_unsaved = false;
            crate::update_settings({
                let prefs = self.prefs.clone();
                move |st, _| st.prefs = prefs
            });
            if !self.demo {
                self.engine.save_prefs(&self.prefs);
            }
        }
        // Kept fresh off the Record page too, so a take started with the shortcut knows which
        // picked apps the display holds; Entire Screen's display map shows whose windows are where.
        let want = self.prefs.kind == Kind::Screen;
        self.engine.want_windows.store(want, Ordering::Release);
        // Hidden with nothing recording, the apps' watch slows to every 5 s; showing again, or a
        // take starting from the shortcut or the menu bar, wakes it at once.
        self.engine.set_quiet(!seen && matches!(self.rec, Rec::Idle));

        // The rate the settings estimate, until a take has grown long enough to give its own.
        let draft_rate = self.bytes_per_second();
        if let Rec::Recording(session) = &mut self.rec {
            let started = *session.started_t.get_or_insert(t);
            let wall = t - started;
            let levels = match &session.capture {
                Some(capture) => {
                    let lv = capture.levels();
                    let from = session.peaks.len();
                    capture.peaks_since(from, &mut session.peaks);
                    session.seconds = lv.seconds;
                    session.heard = lv.heard;
                    session.flowing = lv.flowing;
                    session.sounds = (lv.sounds, lv.dropped_sounds);
                    // Every few seconds of the clock (not of what was written, which a stall stops),
                    // how many of the frames offered the encoder dropped.
                    // The same for its sound, whose every lost buffer is a gap anyone would hear.
                    let (at, frames, dropped, skipped) = session.drop_mark;
                    if wall - at >= QUIET_SECONDS {
                        let (new, lost) = (lv.frames.saturating_sub(frames), lv.dropped.saturating_sub(dropped));
                        session.dropping = lost > 2 && lost * 20 > new + lost;
                        session.skipping = lv.dropped_sounds.saturating_sub(skipped) > 2;
                        session.drop_mark = (wall, lv.frames, lv.dropped, lv.dropped_sounds);
                    }
                    if lv.seconds > session.progress.0 || session.progress.1 == 0.0 {
                        session.progress = (lv.seconds, wall.max(f64::MIN_POSITIVE));
                    }
                    // The picture streams without a rebuild; only its first frame changes the layout.
                    if let Some(f) = capture.take_preview() {
                        if self.preview_size != Some((f.width, f.height)) {
                            self.preview_size = Some((f.width, f.height));
                            changed = true;
                        }
                        self.preview.set(f.width, f.height, f.rgba);
                    }
                    if let Some(f) = capture.error() {
                        // Save what came before, marked, and say so until it's seen.
                        session.draft.stopped = Some(f.words.clone());
                        self.stop_recording();
                        self.alert_failure("Recording stopped early", &Failure { words: format!("{}. Saving what was recorded…", f.words), system: f.system }, None);
                        return true;
                    }
                    lv.peak
                }
                None => {
                    crate::demo::step(session, wall);
                    let last = session.peaks.last().copied().unwrap_or(0.0);
                    [last, last * 0.92]
                }
            };
            // The note above the scope follows what the take hears; it rebuilds the view only
            // when that changes.
            let window = (QUIET_SECONDS * medio_tap::PEAKS_PER_SECOND) as usize;
            let gone_quiet = session.heard
                && session.peaks.len() >= window
                && session.peaks[session.peaks.len() - window..].iter().all(|&p| p < QUIET_LEVEL);
            // Once something was written, the length must keep growing with the clock.
            let stalled = session.capture.is_some() && session.progress.0 > 0.0 && wall - session.progress.1 > QUIET_SECONDS;
            // And something must be written soon after Start: a take that never begins says so.
            let unstarted = session.capture.is_some() && session.progress.0 <= 0.0 && wall > FIRST_SECONDS;
            // Minutes of room left at the rate the file grows (the estimate until it has a rate).
            let rate = if session.seconds > 10.0 && session.bytes > 0 { session.bytes as f64 / session.seconds } else { draft_rate };
            let minutes = session.free.filter(|_| rate > 0.0).map(|free| free as f64 / rate / 60.0);
            // A movie with sound and none of it in the file: the soundtrack is empty so far,
            // whether the encoder turned it away or none arrived.
            let soundless = (session.capture.is_some() || session.sounds.1 > 0) && session.draft.video.is_some_and(|v| v.sound) && session.flowing && wall > FIRST_SECONDS && session.sounds.0 == 0;
            let signal = match (session.flowing, session.heard) {
                _ if stalled => Signal::Stalled,
                _ if unstarted => Signal::Unstarted,
                (false, false) => Signal::Waiting,
                _ if minutes.is_some_and(|m| m < LOW_SPACE_MINUTES) => Signal::LowSpace(minutes.unwrap_or(0.0).floor() as u32),
                _ if session.dropping => Signal::Dropping,
                _ if soundless => Signal::Soundless(session.sounds.1 > 0),
                _ if session.skipping => Signal::Skipping,
                _ if gone_quiet => Signal::Lost,
                (_, true) => Signal::Heard,
                (true, false) if session.seconds > 2.0 => Signal::Silent,
                (true, false) => Signal::Heard,
            };
            if signal != session.signal {
                session.signal = signal;
                changed = true;
            }
            let lead = (wall - session.seconds).max(0.0);
            session.lag += (lead - session.lag) * 0.02;
            if lead < session.lag {
                session.lag = lead;
            }
            let shown = (wall - session.lag - 0.012).clamp(0.0, session.seconds.max(0.0));
            let whole = shown.floor() as u64;
            let tick = whole != session.last_whole_second;
            session.last_whole_second = whole;
            // Once a second, so VoiceOver can read the elapsed time without it being announced.
            changed |= tick;
            // On the clock, not the take's length, which a stall stops: a stalled take on a
            // filling disk must still see it fill.
            // Read off the UI thread, one read at a time: a disk slow to answer never holds Stop
            // up. Until the first answer, the room as the Record page read it last, said but
            // never acted on.
            let dir = session.draft.path.parent().map(Path::to_path_buf);
            match &session.capture {
                // Once a second, as a read is.
                None => if tick || session.bytes == 0 || wall - session.read_t >= 1.0 {
                    session.read_t = wall;
                    session.bytes = (session.seconds * demo_rate(&session.draft)) as u64;
                    (session.free, session.sized) = (Some(DEMO_FREE), Some(true));
                },
                Some(_) => if let Some(dir) = dir {
                    if session.free.is_none() && !session.room_late {
                        session.free = self.room.get(&dir).copied().flatten();
                    }
                    let asked = self.room_asked.iter().find(|(d, _)| *d == dir).map(|(_, at)| *at);
                    if asked.is_none() && (tick || session.bytes == 0 || t - session.read_t >= 1.0) {
                        (session.read_t, session.asking) = (t, Some(t));
                        self.room_asked.push((dir.clone(), t));
                        self.engine.sample_room(dir, session.output.as_ref().and_then(library::Output::watch));
                    } else if asked.is_some_and(|at| t - at > ROOM_LATE) && (!session.room_late || session.sized.is_some()) {
                        // Unanswered: what was read last isn't said, or acted on, until it's read.
                        (session.free, session.room_late, session.sized) = (None, true, None);
                        changed = true;
                    }
                },
            }
            // Near full, the take stops while there's still room to finish the file, and is kept
            // as any take cut short is: on room this take's own read found, asked for in the
            // last few seconds, never on room read before it started.
            let reserve = RESERVE_BYTES + (rate * RESERVE_SECONDS) as u64;
            let fresh = session.checked.is_some_and(|at| t - at <= ROOM_LATE);
            if session.capture.is_some() && fresh && session.free.is_some_and(|f| f < reserve) {
                session.draft.stopped = Some("The disk is almost full".into());
                self.stop_recording();
                self.alert("Recording stopped early", "The disk is almost full. Saving what was recorded…", None);
                return true;
            }
            // The format shows in the toolbar and the source card: the live line is the file
            // growing, and the room left for it. Narrow, the two take a line each.
            let free = match session.room_late {
                true => Some("Free space unavailable".to_owned()),
                false => session.free.map(|f| format!("{} free", format::rough_bytes(f))),
            };
            // Its size only as its own last read said it: before that read answers, where it
            // couldn't say, or where one has gone unanswered too long, unavailable, as the room is.
            let size = match session.sized {
                Some(true) => format::bytes(session.bytes),
                _ => "Size unavailable".to_owned(),
            };
            let info = if self.scope.narrow.get() { [size, free.unwrap_or_default()] } else { [format::pair(&size, free, false), String::new()] };
            let peaks = std::mem::take(&mut session.peaks);
            self.scope.draw(&peaks, shown, levels, t, info);
            if let Rec::Recording(session) = &mut self.rec {
                session.peaks = peaks;
            }
            if tick {
                self.update_tray();
            }
            tx.wake_after(std::time::Duration::ZERO);
        }

        self.follow_listen(seen, t, tx);

        if let Some(p) = &self.playback {
            let time = p.player.time();
            if p.player.is_playing() || p.player.is_seeking() {
                tx.wake_after(std::time::Duration::from_millis(16));
            }
            // Rebuilt only as what shows moves: the elapsed and remaining clocks' seconds, or the
            // playhead by half a pixel on the widest waveform, a take's page's (1,280 pt at 2×).
            // A long take moves less than that in a frame: a 4-minute one rebuilds about 11
            // times a second rather than 60, an hour-long one once.
            let length = self.library.iter().find(|r| r.id == p.id).map_or(0.0, |r| r.seconds);
            let step = (length / 2560.0).max(1e-3);
            let shown = |t: f64| ((t / step).floor(), t.floor(), (length - t).floor());
            if shown(time) != shown(self.last_play_time) {
                self.last_play_time = time;
                changed = true;
            }
        }

        // The selection lasts as long as the row's focus: a click elsewhere, Tab or leaving the
        // Library ends it.
        if let Some(id) = &self.selected {
            if self.screen != Screen::Library || tx.focused() != Some(format!("take-{id}").as_str()) {
                self.selected = None;
                changed = true;
            }
        }
        if let Some((id, until)) = &self.fresh {
            if t >= *until {
                // The glow fades. A row that took focus from Stop stays selected, as Finder keeps
                // a new file selected, so Return opens it and Space plays it; focus elsewhere
                // stays where the user put it.
                if self.screen == Screen::Library && tx.focused() == Some(format!("take-{id}").as_str()) {
                    self.selected = Some(id.clone());
                }
                self.fresh = None;
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((until - t).max(0.05)));
            }
        }
        if let Some(until) = self.copied_until {
            if t >= until {
                self.copied_until = None;
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((until - t).max(0.05)));
            }
        }
        // Its 0.5 s past, the empty region held over Record as it came in goes, at once, as a
        // poll's changes land: one held longer would be where the next toast over another page
        // sprang from.
        if self.screen == Screen::Record && self.entered_record.is_finite() {
            let until = self.entered_record + 0.5;
            if t < until {
                tx.wake_after(std::time::Duration::from_secs_f64((until - t).max(0.05)));
            } else {
                self.entered_record = f64::NEG_INFINITY;
                changed = true;
            }
        }
        // Its 1.5 s past, Move Again's held room closes, unless the pointer is on the row: then
        // as it leaves (`release_moved`).
        if let Some((_, until)) = self.moved_held {
            if t < until {
                tx.wake_after(std::time::Duration::from_secs_f64((until - t).max(0.05)));
            } else if !tx.is_hovered("last-actions") {
                self.release_moved(tx);
                changed = true;
            }
        }
        if let Some((_, until)) = self.details_copied {
            if t >= until {
                self.details_copied = None;
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((until - t).max(0.05)));
            }
        }
        // A look at a chosen file that's taking a while says so, until it answers.
        for (look, at) in self.locating.iter().filter(|l| !l.said).map(|l| (l.look, l.since + CHECKING_SAID)).collect::<Vec<_>>() {
            if t >= at {
                self.say_checking(look);
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.016)));
            }
        }
        // The demo's answer to a file whose name begins "slow", 1.5 s on.
        for (look, at) in self.locating.iter().filter_map(|l| l.due.map(|at| (l.look, at))).collect::<Vec<_>>() {
            if t >= at {
                if let Some(l) = self.locating.iter_mut().find(|l| l.look == look) {
                    l.due = None;
                }
                self.demo_found(look);
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.05)));
            }
        }
        // A look that's taking a while says so, until what it found takes the toast's place.
        for (dir, at) in self.looking.clone().into_iter().filter(|(_, at)| at.is_finite()) {
            if t >= at && !self.quitting {
                self.say_looking(&dir);
                changed = true;
            } else if t < at {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.05)));
            }
        }
        // A toast's new buttons, kept from VoiceOver and input as they wait to fade in, are there
        // for them once they do.
        let ready = self.scope.toast_shape.borrow().as_ref().filter(|shape| shape.hidden).map(|shape| shape.ready.max(shape.shows));
        if let Some(at) = ready {
            if t >= at {
                if let Some(shape) = self.scope.toast_shape.borrow_mut().as_mut() {
                    shape.hidden = false;
                }
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.016)));
            }
        }
        // Focus handed to one (`focus_toast`), asked a frame ago or more, so the toast is built
        // in its new form: it lands once they show, unless focus went somewhere since.
        if let Some((key, ring, asked)) = self.toast_owed.clone() && t > asked && ready.is_none_or(|at| t >= at) {
            self.toast_owed = None;
            if t - asked < OWED_FOR && tx.focused().is_none() {
                tx.focus_when_shown(key, ring);
                changed = true;
            }
        }
        if let Some((at, step)) = self.demo_later {
            if t >= at {
                self.demo_later = None;
                step(self);
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.05)));
            }
        }
        // A rename its disk is slow to answer: said once it has taken half a second, until it
        // answers, so a fast one never flashes a toast.
        if let Some(i) = self.renaming_file.iter().position(|(_, _, said)| !said) {
            let (id, waited) = (self.renaming_file[i].0.clone(), t - self.renaming_file[i].1);
            if waited >= 0.5 {
                self.renaming_file[i].2 = true;
                let title = self.library.iter().find(|r| r.id == id).map(|r| r.title.clone()).unwrap_or_default();
                self.notify(RENAMING, &title, None, false);
                if let Some(n) = &mut self.notice {
                    n.named = true;
                    n.until = f64::INFINITY;
                }
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((0.5 - waited).max(0.05)));
            }
        }
        if let Some((at, id)) = self.demo_move.clone() {
            if t >= at {
                self.demo_move = None;
                let take = self.library.iter().find(|r| r.id == id).cloned();
                match (self.demo_stuck, take.and_then(|r| library::meant_path(&r.path).map(|p| (r, p)))) {
                    (Some(Some(gone)), meant) => {
                        let why = std::io::Error::from_raw_os_error(libc::EACCES).to_string();
                        let displaced = meant.filter(|_| self.demo_displaced).map(|(_, at)| library::Displaced { at, why });
                        self.move_lost(&id, gone, displaced.as_ref());
                        self.move_answered(&id, tx);
                    }
                    (Some(None), Some((_, path))) => {
                        let dir = path.parent().unwrap_or(Path::new("/"));
                        let e = std::io::Error::from_raw_os_error(libc::ENOSPC);
                        let f = Failure { words: crate::engine::unmoved_words(dir, &e), system: Some(format!("{}: {e}", dir.display())) };
                        self.move_failed(&id, f, tx);
                    }
                    (None, Some((take, path))) => {
                        let plays = !self.doubtful.contains(&id);
                        self.moved_out(Recording { path, ..take }, true, plays);
                        self.move_answered(&id, tx);
                    }
                    _ => self.move_answered(&id, tx),
                }
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.05)));
            }
        }
        // The demo has no writer: its Retry fails again a moment later, as a full disk would.
        if let Some((until, _)) = self.retrying.filter(|(until, _)| until.is_finite()) {
            if t >= until {
                match self.index_failure.clone() {
                    Some(e) => self.index_failed_again(&e, tx),
                    None => self.retrying = None,
                }
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((until - t).max(0.05)));
            }
        }
        if !self.demo {
            let now = format::now_unix();
            let local = format::local(now);
            if local.day_number != format::local(self.now).day_number {
                self.now = now;
                changed = true;
            }
            // Wake just after the next local midnight to move the headings on. Across a clock
            // change it wakes an hour early or late, and the next wake corrects it.
            let since = (local.hour * 3600 + local.minute * 60 + local.second) as u64;
            tx.wake_after(std::time::Duration::from_secs(86_400u64.saturating_sub(since) + 1));
        }
        if let Some((to, from, anywhere, side)) = self.trash_focus.take() {
            // The take's row and the controls in it ("take-play-ID"), or the Last Take card's.
            let gone = |f: &str| if from == "last-" { f.starts_with(&from) } else { f.starts_with("take-") && f.ends_with(&format!("-{from}")) };
            let after = if tx.focused().is_some_and(|f| f == format!("recent-{from}")) {
                // The row arrowed to had its page open, and the row taking its place does too, as
                // an arrow key to it would: the list's selection and its focus stay one row.
                if anywhere && let Some(next) = side.strip_prefix("recent-") {
                    self.open(Screen::Detail(next.to_owned()));
                    changed = true;
                }
                tx.focus_when_shown(side.clone(), tx.focus_visible());
                Some(side)
            } else if anywhere || tx.focused().is_none_or(gone) {
                tx.focus_when_shown(to.clone(), tx.focus_visible());
                Some(to)
            } else {
                // Unless the trash took that away too (the kind filter, with the one screen
                // recording): then the row that took the take's place.
                self.focus_key(tx).filter(|k| self.still_shown(k)).or(Some(to))
            };
            // Where focus is once the take's gone is where closing its toast from the keyboard
            // gives it back, as for "Copied": not the page's first row.
            if let Some(n) = self.notice.as_mut().filter(|n| matches!(n.action, Some(NoticeAction::Undo(_)))) {
                n.from = after.filter(|f| *f != "close" && !f.starts_with("notice-"));
            }
        }
        // The quit alert takes focus to its default button: what had it is kept for Cancel. It's
        // followed until the alert opens, since the alert may take focus before this sees it.
        if !self.quit_ask {
            let now = self.focus_key(tx).filter(|f| !f.starts_with("quit-"));
            if self.quit_from != now {
                self.quit_from = now;
            }
        }
        if let Some(at) = self.quit_note_at {
            if t >= at {
                self.quit_note_at = None;
                self.notice = Some(Self::quit_notice("Finishing the Library update…", "Medio quits as soon as it’s written."));
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.05)));
            }
        }
        // A Locate refusal waiting for its answer stays in front while its page shows and no
        // newer refusal took its place: what was raised meanwhile waits behind it, and shows,
        // for its own while, once it's answered, closed or its page is left.
        if let Some((refusal, open)) = self.held.take() {
            // The page it was raised on: the Library, Record, or any recording's page.
            let page = refusal.paged.as_ref() == Some(&self.screen);
            if page && !self.notice.as_ref().is_some_and(|n| n.paged.is_some()) {
                let shown = self.notice.replace(refusal);
                self.wait_behind(shown);
                self.notice_open = open;
                changed = true;
            }
        }
        if self.notice.is_none() && let Some(mut n) = self.behind.take() {
            if n.until.is_finite() {
                n.until = t + if n.action.is_some() { 10.0 } else { 6.0 };
            }
            self.notice = Some(n);
            changed = true;
        }
        // Then an Undo that a newer toast took the place of, once nothing else is showing and no
        // alert is asking (Use This File, or Stop and quit). One put by while it could act has
        // the time it had left (4 s at least). One put by while it waited, ready by now, has its
        // 10 seconds from now, and that it's ready is said once, wherever focus is. Its take put
        // back another way meanwhile, there's nothing for it to do.
        let free = self.notice.is_none() && self.held.is_none() && self.use_ask.is_none() && !self.quit_ask && !self.quitting;
        if free && let Some(mut n) = self.parked.take().filter(|_| self.undo.is_some()) {
            n.until = match (self.restoring.is_none(), n.until.is_finite()) {
                (true, true) => t + n.until.max(4.0),
                (true, false) => {
                    if let Some(u) = &self.undo {
                        tx.announce(format!("Undo is ready for “{}”", format::one_line(&u.take.title)), rune::LiveRegion::Polite);
                    }
                    t + 10.0
                }
                (false, _) => f64::INFINITY,
            };
            self.notice = Some(n);
            changed = true;
        }
        // Then the latest of those kept (`put_by`): a folder look's way in, a look still on its
        // way, a take's Move Again. One with nothing left to do is dropped: its look answered,
        // its take moved out, trashed or removed meanwhile.
        while free && self.notice.is_none() && let Some(n) = self.retry.pop() {
            changed = true;
            let done = match &n.action {
                _ if n.remedy => self.let_in(&n),
                Some(NoticeAction::MoveOut(id)) => !self.library.iter().any(|r| &r.id == id && r.gone.is_none() && library::meant_path(&r.path).is_some()),
                Some(NoticeAction::Review(id)) => !self.reviews.iter().any(|r| &r.id == id) || !self.library.iter().any(|r| &r.id == id && r.gone.is_some()),
                _ => n.looking.as_ref().is_some_and(|d| !self.looking.iter().any(|(l, _)| l == d)),
            };
            if !done {
                self.notice = Some(n);
            }
        }
        // The Library's launch read, unanswered: its page says so once it's taken a while.
        if let Some(at) = self.reading.map(|at| at + LOADING_SHOWN) {
            if t < at {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.05)));
            } else if was < at {
                changed = true;
            }
        }
        // A launch's word on takes it couldn't open, kept for the way in, said as they stand
        // (`follow_found`): once they can all be opened, it says so, and goes 4 s after.
        changed |= self.follow_found(t, tx);
        // One with the keyboard's focus on any of its controls (Undo, Details, its close box)
        // stays while it has it, and goes 4 s after: nothing is timed out from under the keyboard.
        // A click leaves focus there too, but the pointer moves on, and the toast goes as it would.
        if tx.focus_within("notice") && tx.focus_visible() && let Some(n) = self.notice.as_mut() {
            if n.until.is_finite() {
                n.until = n.until.max(t + 4.0);
            }
            n.answers = n.answers.map(|a| a.max(t + 4.0));
        }
        // Its words open with a Details the toast in sight no longer has (another page shows it in
        // full, or not at all): they're closed, and it goes 4 s after, as on Hide Details, rather
        // than be held open by a disclosure that can't be closed. What the last layout drew says.
        let open = self.notice_open.clone().filter(|o| self.scope.toggle_toast.borrow().as_ref() != Some(o));
        if let Some(open) = open {
            self.notice_open = None;
            if let Some(n) = self.notice.as_mut().filter(|n| n.title == open) {
                if n.until.is_finite() {
                    n.until = n.until.max(t + 4.0);
                }
                n.answers = n.answers.map(|a| a.max(t + 4.0));
            }
            changed = true;
        }
        // A failed Move Again's, over a page that says the same, keeps to it for its 10 s, then
        // stands for the other pages (`Notice::answers`). Its words open, it stays while they're
        // read, and 4 s after they're closed, as a passing one does.
        // A click's focus on it goes back where it came from as it goes, as a close puts it, not to
        // the window's first control.
        let back = |s: &State, tx: &mut Tx| {
            if tx.focus_within("notice") {
                let from = s.notice.as_ref().and_then(|n| n.from.clone()).filter(|from| s.still_shown(from)).unwrap_or_else(|| s.page_focus().to_owned());
                tx.focus_when_shown(from, false);
            }
        };
        // Its 10 s up, it leaves that page as one whose time is up leaves every page, and focus
        // on it goes back. Over a page that doesn't say the same, it stays, and so does focus:
        // a Space or Return pressed next is still its own, not Record's.
        let mut left_page = false;
        if let Some(n) = self.notice.as_ref().filter(|n| self.notice_open.as_deref() != Some(n.title.as_str())) && let Some(at) = n.answers {
            if t >= at {
                if let Some(n) = self.notice.as_mut() {
                    n.answers = None;
                }
                if self.notice.as_ref().is_some_and(|n| crate::ui::page_says(self, n, self.scope.compact.get())) {
                    back(self, tx);
                }
                left_page = true;
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64((at - t).max(0.05)));
            }
        }
        // One whose words are open stays while they're read.
        if let Some(n) = self.notice.as_ref().filter(|n| self.notice_open.as_deref() != Some(n.title.as_str())) {
            if t >= n.until {
                back(self, tx);
                self.notice = None;
                changed = true;
            } else {
                if n.until.is_finite() {
                    tx.wake_after(std::time::Duration::from_secs_f64((n.until - t).max(0.05)));
                }
            }
        }
        let said = self.toast_said();
        if left_page || said != toast_was {
            self.toast_came = true;
            tx.animated();
        }
        // One that leaves Record's page at rest, by a click or by itself, fades before the room
        // the page made for it springs back, so nothing grows under its words as they fade: what
        // its going changes there waits for it (`ui::SWAP_OUT`), as the page keeps its room.
        let rests = self.screen == Screen::Record && !self.busy();
        // Once it has, the room springs back, and the page takes the form it has without a toast
        // (`record::apps_compact`): a Last Take card it turned slim says its full self at once as
        // it opens, as it went slim at once when the toast came (`toast_came`).
        let faded = self.room_back + crate::ui::SWAP_OUT as f64;
        if rests && was < faded && t >= faded {
            self.toast_came = true;
            tx.animated();
            tx.motion(rune::Spring::new(0.28, 0.0));
            changed = true;
        }
        if self.toast_seen.is_some() && said.is_none() && rests {
            self.room_back = t;
            tx.motion_curve(rune::AnimExt::delay(rune::Spring::new(0.28, 0.0), crate::ui::SWAP_OUT));
            tx.wake_after(std::time::Duration::from_secs_f64(crate::ui::SWAP_OUT as f64));
        }
        self.toast_seen = said.filter(|_| rests);
        changed
    }

    fn apply(&mut self, msg: Msg, tx: &mut Tx) {
        match msg {
            Msg::Room(dir, free, bytes) => {
                self.roomed(dir, free, bytes);
            }
            Msg::Shot(id, frame) => {
                self.shot(id, frame);
            }
            Msg::Apps(apps) => {
                for p in apps.iter().filter_map(|a| a.app_path.clone()).collect::<Vec<_>>() {
                    self.ensure_icon(&p);
                }
                self.apps = apps;
            }
            Msg::Permission(p) => self.permission = p,
            Msg::Inputs(inputs) => {
                // A microphone that couldn't be heard is tried again as the inputs change.
                self.listen.failed = None;
                self.inputs = inputs;
            }
            Msg::MicPermission(p) => {
                self.listen.failed = None;
                self.mic_permission = p;
            }
            Msg::Listening(uid, monitor) => match (&mut self.listen.on, monitor) {
                (Some((on, slot @ None)), Ok(monitor)) if *on == uid => *slot = Some(monitor),
                (Some((on, None)), Err(_)) if *on == uid => {
                    self.listen.stop();
                    self.listen.failed = Some(uid);
                }
                // No longer wanted by the time it opened.
                (_, Ok(monitor)) => self.engine.unlisten(monitor),
                (_, Err(_)) => {}
            },
            Msg::MicAnswered(granted) => {
                self.mic_asking = false;
                self.mic_permission = medio_tap::mic_permission();
                let still = matches!(self.rec, Rec::Idle) && !self.quitting && self.prefs.kind == Kind::Audio && self.mode == Mode::Mic;
                if granted && still {
                    // Some systems answer before the stored answer reads yes.
                    if self.mic_permission == Permission::Undetermined {
                        self.mic_permission = Permission::Granted;
                    }
                    self.start_recording(tx);
                } else if still {
                    self.mic_permission = Permission::Denied;
                    self.fix_blocker(tx);
                    self.notify("Medio can’t hear your microphone", MIC_WAY, None, true);
                }
            }
            Msg::Screen(allowed, displays) => {
                self.screen_allowed = Some(allowed);
                // Without the grant, a picture kept from before it would never change again.
                if !allowed {
                    self.area_shot_of = None;
                }
                self.displays = displays;
            }
            Msg::Windows(windows) => {
                for p in windows.iter().filter_map(|w| self.window_icon(w)).collect::<Vec<_>>() {
                    self.ensure_icon(&p);
                }
                // The picked apps as last seen, this look's where it has them.
                let picked = |w: &&WindowedApp| self.screen_picked.contains(&w.key);
                let mut seen: Vec<WindowedApp> = windows.iter().filter(picked).cloned().collect();
                let older: Vec<WindowedApp> = self.picked_seen.iter().chain(&self.windows).filter(picked).filter(|w| !seen.iter().any(|n| n.key == w.key)).cloned().collect();
                for w in older {
                    if !seen.iter().any(|n| n.key == w.key) {
                        seen.push(w);
                    }
                }
                self.picked_seen = seen;
                // Picks that were here and have all moved to another display take the display along.
                let here = !self.picked_apps().is_empty();
                self.windows = windows;
                if here {
                    self.follow_picks();
                }
            }
            Msg::Library(loaded) => {
                // What was done while the index was read stands over what it read: a take
                // recorded, found in a folder, moved or renamed since is as it is now, one taken
                // out stays out, and one removed while away stays removed, unless it's been listed
                // again since.
                let early = std::mem::take(&mut self.early_out);
                let mut removed: Vec<String> = loaded.removed.into_iter().filter(|id| !self.library.iter().any(|r| &r.id == id)).collect();
                for id in std::mem::take(&mut self.engine.removed) {
                    if !removed.contains(&id) {
                        removed.push(id);
                    }
                }
                self.engine.removed = removed;
                // Read: what was asked to be written before is written now, with what it holds.
                self.engine.loaded = true;
                self.reading = None;
                self.deferred = loaded.deferred;
                self.copies = loaded.copies;
                let held = std::mem::take(&mut self.engine.held);
                let mut recordings: Vec<Recording> = loaded.recordings.into_iter().filter(|r| !early.contains(&r.id) && !self.library.iter().any(|x| x.id == r.id)).collect();
                recordings.append(&mut self.library);
                recordings.sort_by_key(|r| std::cmp::Reverse(r.created));
                for p in recordings.iter().flat_map(|r| r.apps.clone()).collect::<Vec<_>>() {
                    self.ensure_icon(&p);
                }
                self.library = recordings;
                // Read, and empty, with no folder left to read: a search typed as it loaded goes.
                self.nothing_to_search(tx);
                self.sync_away();
                // What an earlier launch found may not play still may not.
                let doubted: Vec<String> = self.library.iter().filter(|r| r.may_not_play && !self.doubtful.contains(&r.id)).map(|r| r.id.clone()).collect();
                self.doubtful.extend(doubted);
                for id in self.library.iter().filter(|r| r.is_video() && r.gone.is_none()).map(|r| r.id.clone()).collect::<Vec<_>>() {
                    self.ensure_thumb(&id);
                }
                // Takes the index had lost, found in their folders by the entry each carries:
                // listed again, and written down now. With the index unreadable, its alert counts
                // them: a cheerful notice first would hide it, and say the wrong reason.
                // What the index lists, and where, until a write lands: one that landed first
                // already says.
                self.on_disk.get_or_insert(loaded.indexed);
                let n = loaded.recovered.len();
                let listed = loaded.unfinished.iter().any(|m| m.id.is_some());
                if held || n > 0 || listed || (loaded.renumbered && loaded.unreadable.is_none()) {
                    self.engine.save_library(&self.library);
                }
                if n > 0 && loaded.unreadable.is_none() {
                    self.added_back(n);
                }
                match loaded.unreadable {
                    Some(Ok(kept)) => self.index_kept(&kept, n),
                    // Kept where it is, and nothing written over it: the index's alert says so,
                    // and its Retry tries to move it aside again.
                    Some(Err(system)) => self.index_failed(&Failure { words: library::UNKEPT.into(), system: Some(system) }),
                    None => {}
                }
                // Takes a Medio that quit or crashed while recording left behind, said after:
                // what can be played, what may not, and what couldn't be moved out. With the
                // index unreadable too, beside its alert, never instead of it.
                self.unfinished(&loaded.unfinished);
            }
            Msg::Answered(part) => self.answered(part, tx),
            Msg::Started(capture, output) => {
                if self.quitting && matches!(self.rec, Rec::Starting(_)) {
                    // Quit while it started: nothing has been recorded, so it goes unsaved, its
                    // new file with it. It's let go off the main thread, still "starting" until
                    // it's gone (Discarded), and then Medio goes as it would had it never started.
                    self.engine.discard(capture, output);
                } else if let Rec::Starting(draft) = std::mem::replace(&mut self.rec, Rec::Idle) {
                    let mut draft = draft;
                    if let Capture::Audio(_) = &capture {
                        draft.sample_rate = capture.sample_rate();
                    }
                    // The capture looked again as it began, and its look is the take's scope: the
                    // apps it found on the display name the take, its icons and its file; the
                    // rest are the ones it leaves out, whatever the picker's last look said.
                    if let Capture::Screen(screen) = &capture && let Some((place, _)) = self.take_scope.clone() {
                        let all = std::mem::take(&mut self.take_picked);
                        let gone = |w: &&WindowedApp| screen.left_out().iter().any(|k| k == &w.key || w.bundle_id.is_none() && k == &format!("pid:{}", w.pid));
                        let kept: Vec<&WindowedApp> = all.iter().filter(|w| !gone(w)).collect();
                        let out: Vec<String> = all.iter().filter(gone).map(|w| w.name.clone()).collect();
                        let names: Vec<&str> = kept.iter().map(|w| w.name.as_str()).collect();
                        if !kept.is_empty() {
                            draft.apps = kept.iter().filter_map(|w| self.window_icon(w)).collect();
                        }
                        if let Some(label) = apps_label(&names).filter(|l| *l != draft.source) {
                            draft.title = format!("{label}, {}", format::title_stamp(draft.created, draft.created));
                            // The file is named for what it holds too, as it's moved out of its stage.
                            let ext = draft.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                            if let Some(dir) = draft.path.parent() {
                                draft.path = library::fresh_path(dir, &format!("{} {label}", format::stamp(draft.created)), &ext);
                            }
                            draft.source = label;
                        }
                        // From another page, the scope as the capture found it: the Record page's
                        // source card says it there.
                        if !out.is_empty() && self.screen != Screen::Record {
                            let verb = if out.len() == 1 { "has" } else { "have" };
                            self.notify(&format!("Recording {} only", draft.source), &format!("{} {verb} no window on {place}.", format::names(&out, 3)), None, false);
                        }
                        self.take_scope = Some((place, out));
                    }
                    self.rec = Rec::Recording(Session { output: Some(output), ..Session::new(Some(capture), draft) });
                    self.started();
                    self.update_tray();
                } else {
                    // Stopped before it started: finalize and forget it, and its file.
                    self.engine.release(capture, output);
                }
            }
            Msg::Discarded => {
                if matches!(self.rec, Rec::Starting(_)) {
                    self.rec = Rec::Idle;
                }
                (self.take_picked, self.take_scope) = (Vec::new(), None);
                self.update_tray();
                if self.quitting && self.quit_go() {
                    return tx.quit();
                }
            }
            Msg::StartFailed(e, fix) => {
                self.rec = Rec::Idle;
                let picked = std::mem::take(&mut self.take_picked);
                self.take_scope = None;
                // Nothing was recorded, so nothing is lost by going, once the index is whole.
                if self.quitting {
                    if self.quit_go() {
                        return tx.quit();
                    }
                    return;
                }
                // A folder that can't be made is fixed in Settings, where the folders are chosen.
                let (title, action) = match fix {
                    Some(Fix::Folder(kind)) => (if kind == Kind::Audio { "Couldn’t start recording in the audio folder" } else { "Couldn’t start recording in the screen folder" }, Some(NoticeAction::Folder(kind))),
                    _ => (START_FAILED, None),
                };
                if fix == Some(Fix::Display) {
                    // The capture's own look found the display gone, or none of the picks on it,
                    // maybe with Medio behind another app: Record comes forward on what fixes it
                    // (the display picker, or Remove where the picks have closed), and the alert
                    // names who it didn't find where.
                    let e = match self.display_words(&picked) {
                        Some(words) => Failure { words, system: e.system },
                        None => e,
                    };
                    self.scope_start_failure();
                    self.open(Screen::Record);
                    crate::show_window();
                    tx.focus_when_shown(self.display_fix(), true);
                    self.alert_failure(title, &e, None);
                } else {
                    self.alert_failure(title, &e, action);
                }
                self.update_tray();
            }
            Msg::Saved(take, tagged, unmoved) => {
                self.rec = Rec::Idle;
                let id = take.id.clone();
                if !tagged {
                    self.untagged.push(id.clone());
                }
                // A take cut short says so in an alert, which quitting would hide: stay to show it.
                let cut = take.stopped.is_some();
                let path = take.path.clone();
                self.saved(take);
                self.land(&id, tx);
                if let Some(e) = unmoved {
                    self.kept_in_stage(&id, &path, &e);
                }
                self.update_tray();
                if self.quitting && cut {
                    self.cancel_quit();
                    crate::show_window();
                } else if self.quitting && !self.index_behind() {
                    // Through the same last checks as any quit: settings that can't be written
                    // still say so.
                    if self.quit_go() {
                        tx.quit();
                    }
                } else if self.quitting && self.notice.as_ref().is_some_and(|n| n.action == Some(NoticeAction::CancelQuit)) {
                    // The file is whole: what's left is the index, and the notice says so.
                    self.notice = Some(Self::quit_notice("Finishing the Library update…", "Medio quits as soon as it’s written."));
                }
                // Otherwise the file is whole and its index write is on its way, with the window
                // live: `Indexed` quits, and a failure stays to say why.
            }
            Msg::SaveFailed(e, kept) => {
                self.rec = Rec::Idle;
                self.follow = false;
                // Stay: the alert says what happened, and quitting would hide it. A quit from the
                // Dock or the menu bar brings the window forward to say so.
                let was_quitting = self.quitting;
                self.cancel_quit();
                // What the recorder wrote is kept as no take: the alert says where, and whether
                // it plays, with Show in Finder.
                let (e, action) = match kept {
                    Some(kept) => {
                        let (name, dir) = (kept.path.file_name().unwrap_or_default().to_string_lossy().into_owned(), kept.path.parent().map(format::tilde).unwrap_or_default());
                        let words = match kept.plays {
                            true => format!("{} What it recorded until then is kept as “{name}” in {dir}.", e.words),
                            false => format!("{} What it recorded is kept as “{name}” in {dir}, but it may not play.", e.words),
                        };
                        (Failure { words, ..e }, Some(NoticeAction::Reveal(kept.path)))
                    }
                    None => (e, None),
                };
                self.alert_failure("The recording couldn’t be saved", &e, action);
                if was_quitting {
                    crate::show_window();
                }
                self.update_tray();
            }
            Msg::Trimming(id, done) => {
                if let Some((p, _)) = self.trim.as_mut().filter(|t| t.id == id).and_then(|t| t.saving.as_mut()) {
                    *p = done;
                }
            }
            Msg::Trimmed { from, take, tagged, unmoved, replace } => self.trimmed(&from, take, tagged, unmoved, replace, tx),
            Msg::TrimFailed(id, e) => {
                // Its trim stays, as it was, to try again or cancel.
                if let Some(trim) = self.trim.as_mut().filter(|t| t.id == id) {
                    trim.saving = None;
                }
                self.notify_failure("Couldn’t save the trimmed take", &e, None);
            }
            Msg::MovedOut(moved, tagged, plays) => {
                let id = moved.id.clone();
                self.moved_out(moved, tagged, plays);
                self.move_answered(&id, tx);
            }
            Msg::MoveOutFailed(id, e) => self.move_failed(&id, e, tx),
            Msg::FileRenamed(id, old, done) => self.file_renamed(&id, &old, done),
            // Nothing in its stage to move: its row says why, and the toast's Locate… finds it.
            Msg::MoveOutLost(id, gone, displaced) => {
                self.move_lost(&id, gone, displaced.as_ref());
                self.move_answered(&id, tx);
            }
            Msg::Retagged(id, tagged) => self.note_tagged(&id, tagged),
            Msg::Trashed(id, landed) => self.trashed(&id, landed),
            Msg::TrashFailed(e) => self.notify_failure("Couldn’t move it to the Trash", &e, None),
            // Its file moved, or was replaced, since the Library last looked: nothing went.
            // Another file was put in its place as it went: that one is put back, and nothing of
            // the take's went.
            Msg::TrashChanged(id, stray) => {
                if let Some(r) = self.library.iter().find(|r| r.id == id) {
                    let gone = self.engine.check(r).err();
                    self.mark_gone(&id, gone);
                }
                self.changed_notice("Couldn’t move it to the Trash", ("move it", "nothing was moved"), "went to the Trash as", stray);
            }
            Msg::TrashRefused(id, gone) => {
                self.mark_gone(&id, Some(gone));
                if let Some(r) = self.library.iter().find(|r| r.id == id) {
                    let words = format!("{} Nothing was moved. To take it off the list, choose Remove from Library.", gone.words(&r.path));
                    self.notify("Couldn’t move it to the Trash", &words, None, true);
                }
            }
            // About a file the take no longer has, or as it was before it was found meanwhile (a
            // Locate while the check was out): old news, which would undo what was done since.
            // Not answering is only how long a look took: what the look finds, once its disk
            // answers, is news whatever it began from.
            Msg::Rechecked(id, path, was, ..) if !self.library.iter().any(|r| r.id == id && r.path == path && (r.gone == was || r.gone == Some(library::Gone::Quiet))) => {}
            Msg::Rechecked(id, _, _, gone, at) => {
                let (file, disk) = at.map_or((None, None), |(f, d)| (Some(f), d));
                let renumbered = gone.is_none() && file.is_some() && self.library.iter().any(|r| r.id == id && (r.file != file || r.disk != disk));
                if let Some(r) = self.library.iter_mut().find(|r| r.id == id).filter(|_| renumbered) {
                    (r.file, r.disk) = (file, disk);
                }
                self.mark_gone(&id, gone);
                if renumbered {
                    self.engine.save_library(&self.library);
                }
                if gone.is_none() {
                    self.back_here(&id, tx);
                }
                self.quiet_answered(&id, tx);
            }
            Msg::Located(look, id, _, found) => self.found_file(look, &id, found, tx),
            Msg::Undragged(id, path, gone) => self.undragged(&id, &path, gone),
            // A save that more changes came after says nothing of those: what it wrote is on disk,
            // but the warning, and a Try Again's answer, wait for the latest's own. That includes
            // a change made since that isn't on its way yet (one made in Settings as it wrote).
            Msg::PrefsWritten(folders, rev) if self.prefs_stale(rev) => self.remembered = folders,
            Msg::PrefsFailed(_, rev) if self.prefs_stale(rev) => {}
            Msg::PrefsWritten(folders, _) => {
                self.remembered = folders;
                self.prefs_failure = None;
                self.leave_unsaved = false;
                crate::update_settings(|st, tx| st.set_unsaved(None, tx));
                // What warned they weren't saved goes once they are, with its Quit Anyway, here
                // and in the menu bar. Focus on it goes to the page, with its ring as it had it.
                if self.notice.as_ref().is_some_and(|n| n.title == PREFS_FAILED) {
                    self.notice = None;
                }
                let retried = std::mem::take(&mut self.prefs_retried);
                if self.alert.as_ref().is_some_and(|a| matches!(a.action, Some(NoticeAction::Unsaved(_)))) {
                    let on = tx.focus_within("notice") || tx.focused().is_some_and(|k| k.starts_with("alert-"));
                    self.alert = None;
                    self.notice_open = None;
                    self.alert_closed();
                    if !retried {
                        tx.announce("Settings saved", rune::LiveRegion::Polite);
                    }
                    if on {
                        tx.focus_when_shown(self.page_focus(), tx.focus_visible());
                    }
                }
            }
            // Said once, not at every write that fails the same way after. Settings says so for
            // as long as it lasts, where they're changed.
            Msg::PrefsFailed(e, _) => {
                self.prefs_retried = false;
                let words = e.words.clone();
                crate::update_settings(move |st, tx| st.set_unsaved(Some(words), tx));
                if self.prefs_failure.replace(e.clone()).is_none() {
                    let f = Failure { words: format!("{} Your changes apply until Medio quits.", e.words), system: e.system };
                    self.notify_failure(PREFS_FAILED, &f, None);
                }
            }
            // Its number and disk as read through the handle it was checked and moved through,
            // not by its path again, where another file may be by now.
            Msg::Restored(id, back) => {
                if let Some(mut t) = self.restoring.take_if(|t| t.take.id == id) {
                    let renamed = t.take.path != back.at;
                    (t.take.file, t.take.disk) = (Some(back.file), back.disk);
                    t.take.path = back.at;
                    if let Some(ready) = self.behind_undo(|s| s.restored(t, renamed, tx)) {
                        tx.announce(ready, rune::LiveRegion::Polite);
                    }
                }
            }
            // While the file's in the Trash, Undo stays, unless another take has gone to the
            // Trash since, whose Undo it is: a disk reconnected, it can work. A file that moved
            // in its place and couldn't go back to the Trash is shown where it was left.
            Msg::RestoreFailed(id, e, again, stray) => {
                let t = self.restoring.take_if(|t| t.take.id == id);
                let ours = t.is_some() && again && self.undo.is_none();
                if ours {
                    self.undo = t;
                }
                let action = if ours { Some(NoticeAction::Undo(false)) } else { stray.map(NoticeAction::Reveal) };
                if let Some(ready) = self.behind_undo(|s| s.notify_failure("Couldn’t put it back", &e, action)) {
                    tx.announce(ready, rune::LiveRegion::Polite);
                }
            }
            // The last take's card reads the writer's count, so this redraws it too.
            Msg::IndexKept(kept) => self.index_kept(&kept, 0),
            Msg::Found(dir, Ok(found)) => self.found(&dir, found),
            Msg::Found(dir, Err((e, blocked))) => self.look_failed(dir, &e, blocked),
            Msg::Indexed(listing) => {
                // What the index on disk lists now, a newer write queued or not: what a quit
                // that goes now leaves the next launch.
                self.on_disk = Some(listing);
                // Whole again: the index's alert goes, a quit asks for the index again, and
                // focus on its buttons moves somewhere that stays: the other alert's, else the rows.
                // Only the newest write speaks for the index: an older one landing while a newer is
                // queued leaves the newest takes out still.
                let whole = !self.engine.stale() && !self.engine.writing();
                if whole && self.index_alert.is_some() {
                    // On its strip, its toast (on Record and a take's page), or the Last Take
                    // card's Retry, which go with it.
                    let toast = self.scope.toast.get() == Some(Shown::Index) && tx.focus_within("notice");
                    let card = tx.focused() == Some("last-retry");
                    let on_it = toast || card || tx.focused().is_some_and(|k| k.starts_with("index-"));
                    (self.index_alert, self.index_toast_hidden, self.quit_anyway, self.retrying) = (None, false, false, None);
                    self.update_tray();
                    self.notify("Library updated", "Every recording will be listed the next time Medio opens.", None, false);
                    if on_it {
                        tx.focus_when_shown(if card { "last-open" } else { self.page_focus() }, tx.focus_visible());
                    }
                }
                if self.quitting && !self.busy() && !self.index_behind() && self.quit_go() {
                    tx.quit();
                }
            }
            // A write still on its way, or one that has already landed since, has the last word.
            Msg::IndexFailed(e) => {
                if !self.engine.writing() && self.engine.stale() {
                    self.index_failed_again(&e, tx);
                }
            }
            Msg::Tray(event) => match event {
                // A click only brings Medio forward: it never starts or stops a take by accident.
                TrayEvent::Activate { .. } => crate::show_window(),
                TrayEvent::Menu(id) if id == "show" => crate::show_window(),
                // The failure the menu names: Medio forward, with focus on what fixes it.
                TrayEvent::Menu(id) if id == "alert" => {
                    crate::show_window();
                    self.focus_alert(tx);
                }
                TrayEvent::Menu(id) if id == "record-fix" => self.fix_blocker(tx),
                TrayEvent::Menu(id) if id == "settings" => crate::open_settings(),
                TrayEvent::Menu(id) if id == "folder" => {
                    crate::ui::open_dir(tx, self.prefs.folder(self.prefs.kind));
                }
                TrayEvent::Menu(id) if id == "record" => self.toggle_record(tx),
                TrayEvent::Menu(id) if id == "quit" => {
                    if self.quit_request() == rune::QuitResponse::Quit {
                        tx.quit();
                    }
                }
                _ => {}
            },
        }
    }

    /// What the menu bar reflects right now.
    /// The Library's takes under its scope and search: every word must match the title,
    /// the source or an app's name, ignoring case.
    pub fn visible(&self) -> impl Iterator<Item = &Recording> {
        self.visible_in(self.filter)
    }

    /// What the search finds under `filter`.
    pub fn visible_in(&self, filter: Filter) -> impl Iterator<Item = &Recording> {
        let query = self.search.text.to_lowercase();
        let words: Vec<String> = query.split_whitespace().map(str::to_owned).collect();
        self.library.iter().filter(move |r| {
            filter.keeps(r)
                && words.iter().all(|w| {
                    r.title.to_lowercase().contains(w.as_str()) || r.source.to_lowercase().contains(w.as_str()) || r.apps.iter().any(|a| a.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains(w.as_str())))
                })
        })
    }

    pub fn searching(&self) -> bool {
        !self.search.text.trim().is_empty() || self.filter != Filter::All
    }

    pub fn menu_state(&self) -> crate::MenuState {
        let take = match &self.screen {
            Screen::Detail(id) => self.recording().is_some().then_some(id.as_str()),
            _ => None,
        };
        let record = match self.rec {
            Rec::Idle if self.quitting => crate::Phase::Quitting,
            Rec::Idle => crate::Phase::Idle,
            Rec::Starting(_) => crate::Phase::Starting,
            Rec::Recording(_) => crate::Phase::Recording,
            Rec::Stopping(_) => crate::Phase::Saving,
        };
        let open = take.and_then(|id| self.library.iter().find(|r| r.id == id));
        let gone = open.and_then(|r| r.gone);
        let (away, there) = (gone.is_some(), gone.is_some_and(library::Gone::there));
        let staged = open.is_some_and(|r| r.gone.is_none() && library::meant_path(&r.path).is_some());
        let undo = self.undo.as_ref().filter(|_| self.renaming.is_none() && self.restoring.is_none()).map(|t| t.take.gone.is_some());
        crate::MenuState { record, hotkey: self.prefs.shortcut().filter(|_| self.hotkey_bound), undo, away, there, staged, moving: take.is_some_and(|id| self.is_moving(id)), renaming: take.is_some_and(|id| self.is_renaming(id)), trim: take.is_some_and(|id| self.trimming(id).is_none() && self.can_trim(id)), take: take.is_some(), playing: take.is_some_and(|id| self.playing(id)), sidebar: self.sidebar.is_open(), blocked: self.blocked_fix(), error: self.last_error.is_some() }
    }

    /// What File › Record becomes while recording can't start: the step that unblocks it.
    pub fn blocked_fix(&self) -> Option<String> {
        if !matches!(self.rec, Rec::Idle) || self.quitting {
            return None;
        }
        self.blocker().map(|b| match (b.kind, self.away_display()) {
            // Where the picked apps are is known: the item makes the switch the source card offers.
            (Block::Away, Some((_, name))) => format!("Switch to {name}"),
            (Block::NoDisplay | Block::Away, _) => "Choose a Display…".to_owned(),
            (Block::NoApp, _) => "Choose Apps…".to_owned(),
            (Block::NoMic, _) if self.inputs.is_empty() => "Choose a Source…".to_owned(),
            (Block::NoMic, _) => "Choose a Microphone…".to_owned(),
            (Block::Permission, _) => "Allow Recording…".to_owned(),
        })
    }

    /// The one display every picked app's windows are on, when they're all away from this one.
    pub fn away_display(&self) -> Option<(u32, String)> {
        let mut on: Vec<u32> = self.picked_away().iter().flat_map(|w| w.windows.iter().copied()).collect();
        on.sort_unstable();
        on.dedup();
        match on.as_slice() {
            [one] => self.displays.iter().find(|d| d.id == *one).map(|d| (d.id, d.name.split(" · ").next().unwrap_or(&d.name).to_owned())),
            _ => None,
        }
    }

    /// What a start that found none of the picks on the display says of them. Picks with no window
    /// open anywhere aren't a display's to fix, however many there are: the way on is a window, or
    /// Remove. Where some have windows on another display, it names those, and choosing another
    /// display is a way on. With one display there's no other to choose. None outside Apps, or
    /// with the display gone, where the capture's own words stand.
    pub fn display_words(&self, picked: &[WindowedApp]) -> Option<String> {
        let here = self.display().filter(|_| !self.display_missing() && self.mode == Mode::Apps && !picked.is_empty())?;
        let here_id = here.id;
        let here = here.name.split(" · ").next().unwrap_or(&here.name);
        // Away: open, but not here. One whose last window here has just closed, before the list
        // has caught up, is one with none open, not one somewhere else.
        let away: Vec<&str> = picked.iter().filter(|w| self.windows.iter().any(|n| n.key == w.key && n.on(here_id) == 0)).map(|w| w.name.as_str()).collect();
        let names: Vec<&str> = picked.iter().map(|w| w.name.as_str()).collect();
        Some(match (away.as_slice(), names.as_slice()) {
            ([one], _) if self.displays.len() > 1 => format!("{one} has no window on {here}. Move one here, or choose another display."),
            ([_, _, ..], _) if self.displays.len() > 1 => format!("{} have no windows on {here}. Move one here, or choose another display.", format::names(&away, 3)),
            (_, [one]) => format!("{one} has no window open. Open one, then record again, or remove {one} from the picked apps."),
            _ => format!("{} have no windows open. Open one, then record again, or remove them from the picked apps.", format::names(&names, 3)),
        })
    }

    /// Where Record puts focus once the capture couldn't find the display, or the picks on it:
    /// the display picker where there is one (it fixes either); else the amber note's way on for
    /// picks left out, its Switch where they share a display, else Remove; else the first pick's
    /// chip; else the switch to Audio with no display at all, or the Entire/Apps switch.
    fn display_fix(&self) -> String {
        let (away, closed) = (self.picked_away(), self.picked_closed());
        // Picks that have only closed are no display's to fix, however many there are: Remove is.
        if self.display_missing() {
            return "display".to_owned();
        }
        if self.mode == Mode::Apps && away.is_empty() && !closed.is_empty() {
            return "windows-unpick".to_owned();
        }
        if self.displays.len() > 1 {
            return "display".to_owned();
        }
        if self.mode == Mode::Apps && !(away.is_empty() && closed.is_empty()) {
            let mut on: Vec<u32> = away.iter().flat_map(|w| w.windows.iter().copied()).collect();
            on.sort_unstable();
            on.dedup();
            let shared = matches!(on.as_slice(), [one] if self.displays.iter().any(|d| d.id == *one));
            return if shared { "windows-switch" } else { "windows-unpick" }.to_owned();
        }
        let first = self.windows_here().filter(|w| self.screen_picked.contains(&w.key)).map(|w| (w.name.to_lowercase(), w.key.clone())).min();
        match first {
            Some((_, key)) if self.mode == Mode::Apps => format!("app-{key}"),
            _ if self.displays.is_empty() => "kind".to_owned(),
            _ => "mode".to_owned(),
        }
    }

    /// The File and menu-bar item under a dimmed Start: Record opens on the control that unblocks
    /// it, with its ring showing, so Return or Space takes the step the item names.
    pub fn fix_blocker(&mut self, tx: &mut Tx) {
        let Some(block) = self.blocker().map(|b| b.kind) else { return };
        self.open(Screen::Record);
        crate::show_window();
        let key = match block {
            Block::Away if let Some((id, _)) = self.away_display() => {
                self.prefs.display = Some(id);
                tx.scroll_to_instant("chips", 0.0, 0.0);
                "record-button".to_owned()
            }
            Block::Permission => "open-settings".to_owned(),
            // With no display at all there's no picker: the switch to Audio is the way on.
            Block::NoDisplay if self.displays.is_empty() => "kind".to_owned(),
            Block::NoDisplay | Block::Away => "display".to_owned(),
            Block::NoApp => self.first_choice(),
            // With none connected there's nothing to pick: the switch to Entire Mac is the way on.
            Block::NoMic if self.inputs.is_empty() => "mode".to_owned(),
            Block::NoMic => "mic".to_owned(),
        };
        tx.focus_when_shown(key, true);
    }

    /// Where choosing what to record starts, in Apps: the first app or window by name, else the
    /// switch between Entire Mac and Apps.
    pub fn first_choice(&self) -> String {
        let first = match self.prefs.kind {
            Kind::Audio => self.apps.iter().map(|a| (a.name.to_lowercase(), a.key.clone())).min(),
            Kind::Screen => self.windows_here().map(|w| (w.name.to_lowercase(), w.key.clone())).min(),
        };
        first.map_or("mode".to_owned(), |(_, key)| format!("app-{key}"))
    }

    /// The keys that start and stop recording from any app, as "⌥⌘R"; None when there are none.
    pub fn hotkey(&self) -> Option<String> {
        self.prefs.shortcut().filter(|_| self.hotkey_bound).map(|chord| chord.keycaps().concat())
    }

    /// Settings recorded a new shortcut, already registered.
    pub fn set_shortcut(&mut self, chord: String) {
        self.prefs.shortcut = chord;
        self.hotkey_bound = true;
        // The launch alert about a taken chord is answered now.
        if self.alert.as_ref().is_some_and(|n| n.title.ends_with(" is taken")) {
            self.dismiss_alert();
        }
        self.update_tray();
    }

    /// Settings' Format and Quality row: the Record page with its quality popover open.
    pub fn show_quality(&mut self, tx: &mut Tx) {
        self.open(Screen::Record);
        if self.busy() {
            // Locked while a take runs: say so, rather than open a popover on controls that can't move.
            return self.notify("Quality can change after this recording", "A recording keeps the settings it started with.", None, false);
        }
        self.close_popups();
        self.quality_open = true;
        // Into the form at its first choice, as from the toolbar.
        tx.focus_when_shown(if self.prefs.kind == Kind::Audio { "field-format" } else { "field-codec" }, false);
    }

    pub fn update_tray(&self) {
        crate::sync_menus(self.menu_state());
        let Some(tray) = &self.tray else { return };
        let title = match &self.rec {
            Rec::Recording(s) => format::clock(s.seconds),
            Rec::Starting(_) | Rec::Stopping(_) => "…".to_owned(),
            Rec::Idle => String::new(),
        };
        // The same words as the File menu, from the same place.
        let m = self.menu_state();
        tray.set_title(title);
        let alert = self.alert.as_ref().or(self.index_alert.as_ref()).map(|n| (n.title.as_str(), n.error));
        tray.set_menu(crate::tray::menu(m.record.title(), m.record.acts(), m.blocked.as_deref(), alert, self.tray_folder()));
        tray.set_tooltip(crate::tray::tooltip(self.hotkey().as_deref(), self.standing_alert()));
        let _ = tray.set_icon(crate::tray::icon(self.is_recording(), self.failure_standing()));
    }

    /// The menu-bar item's folder, named as the Library's menu names it: the kind being recorded,
    /// where sound and screen takes are saved apart, as that's the one it opens; else the one.
    fn tray_folder(&self) -> &'static str {
        match (crate::ui::both_folders(self), self.prefs.kind) {
            (false, _) => "Open Recordings Folder",
            (true, Kind::Audio) => "Open Audio Recordings Folder",
            (true, Kind::Screen) => "Open Screen Recordings Folder",
        }
    }

    /// Asked to quit (⌘Q, the Dock, the menu-bar item, logout). A take that's running, starting
    /// or saving holds the quit until its file is whole and in the index: a failure keeps Medio
    /// open to say so, rather than vanishing with the take.
    pub fn quit_request(&mut self) -> rune::QuitResponse {
        // A take that has run a while is work in progress, and ending it can't be undone (a call
        // or a stream goes on without it): ask first, as Audio Hijack does. A blip of a few
        // seconds goes the plain way.
        if let Rec::Recording(session) = &self.rec && session.seconds >= 5.0 && !self.quitting {
            self.close_popups();
            self.quit_ask = true;
            crate::show_window();
            return rune::QuitResponse::Defer;
        }
        self.quit_now()
    }

    /// The quit alert's Cancel, or Esc: the take goes on, and focus goes back to where it was,
    /// else to the page's first control: on Record its button, the take's Stop.
    pub fn cancel_quit_ask(&mut self, by_key: bool, tx: &mut Tx) {
        self.quit_ask = false;
        self.quit_waives = false;
        let back = self.quit_from.take().filter(|k| self.still_shown(k)).unwrap_or_else(|| self.page_focus().to_owned());
        // Focus a key moves is shown, as after the "Use … for …?" alert.
        tx.focus_when_shown(back, by_key || tx.focus_visible());
    }

    /// "Stop and Quit": the take saves, then Medio goes.
    pub fn confirm_quit(&mut self, tx: &mut Tx) {
        self.quit_ask = false;
        if std::mem::take(&mut self.quit_waives) {
            self.waive_unsaved();
        }
        if self.quit_now() == rune::QuitResponse::Quit {
            tx.quit();
        }
    }

    /// Quits, saving a take first if one is running, starting or saving.
    fn quit_now(&mut self) -> rune::QuitResponse {
        // A running take starts saving now; a scripted one is saved at once.
        self.stop_recording();
        let busy = self.busy();
        // The index on disk must hold a take saved a moment ago: a write on its way is waited
        // for, without holding up the window, and one that failed is tried again. A quit that
        // already stopped once for it goes.
        if !busy && (!self.index_behind() || self.quit_anyway) {
            return self.settings_kept();
        }
        if !busy && self.engine.stale() {
            self.engine.save_library(&self.library);
        }
        self.quitting = true;
        // File › Start Recording and the menu-bar item say so, and stay off.
        self.update_tray();
        // A folder look's way in comes back if the quit's cancelled.
        self.keep_retry();
        if matches!(self.rec, Rec::Starting(_)) {
            // Started, it's let go unsaved: nothing has been recorded yet.
            self.notice = Some(Self::quit_notice("Quitting before the recording starts…", "Nothing has been recorded yet."));
        } else if busy {
            self.notice = Some(Self::quit_notice("Saving the recording before quitting…", "Medio quits as soon as the file is complete."));
        } else {
            self.quit_note_at = Some(self.clock + 0.4);
        }
        rune::QuitResponse::Defer
    }

    /// The last step before a quit goes: the preferences written, and waited for, as the folders
    /// they name are where the next launch looks for takes. Where they can't be, the quit stops
    /// once to say what's lost: a take the Library would lose sight of first, with its folder.
    fn settings_kept(&mut self) -> rune::QuitResponse {
        if self.demo || self.leave_unsaved {
            return rune::QuitResponse::Quit;
        }
        let Err(f) = self.engine.flush_prefs(&self.prefs) else { return rune::QuitResponse::Quit };
        // The quit stops here, a waited one too: Medio is open and usable again, and the alert
        // says how to leave anyway.
        self.cancel_quit();
        self.leave_unsaved = true;
        let why = f.words.trim_end_matches('.');
        let lost = self.unremembered();
        // A folder's look finds only takes that carry their tag. One that doesn't is listed at
        // its old place, to locate again, if it was found elsewhere; else not at all.
        let (scan, untagged): (Vec<_>, Vec<_>) = lost.iter().partition(|l| !l.2);
        let (moved, new): (Vec<_>, Vec<_>) = untagged.into_iter().partition(|l| l.3);
        let mut words = Vec::new();
        if let [(title, dir, ..), rest @ ..] = scan.as_slice() {
            let folder = format::tilde(dir);
            words.push(match rest {
                [] => format!("“{title}” is in {folder}, but Medio couldn’t remember that folder. To list it again after you quit, choose File › Add Recordings from Folder."),
                _ if rest.iter().all(|l| l.1 == *dir) => format!("{} recordings are in {folder}, but Medio couldn’t remember that folder. To list them again after you quit, choose File › Add Recordings from Folder.", format::spelled_first(scan.len())),
                _ => format!("{} recordings are in {folder} and other folders, but Medio couldn’t remember those folders. To list them again after you quit, choose File › Add Recordings from Folder.", format::spelled_first(scan.len())),
            });
        }
        words.extend(match moved.as_slice() {
            [] => None,
            [(title, ..)] => Some(format!("Medio couldn’t save where “{title}” is now. To play it after you quit, open it in the Library and choose Locate Recording.")),
            many => Some(format!("Medio couldn’t save where {} recordings are now. To play them after you quit, open each in the Library and choose Locate Recording.", format::spelled(many.len()))),
        });
        words.extend(match new.as_slice() {
            [] => None,
            [(title, dir, ..)] => Some(format!("“{title}” stays in {}, but the Library won’t list it after you quit.", format::tilde(dir))),
            many => Some(format!("{} recordings stay in their folders, but the Library won’t list them after you quit.", format::spelled_first(many.len()))),
        });
        let (detail, folder) = match lost.first() {
            None => (format!("{why}. The next time Medio opens, it uses the settings it saved before. Quit again to leave anyway."), None),
            Some((_, dir, ..)) => (format!("{why}. {}", words.join(" ")), Some(dir.clone())),
        };
        // What macOS said stays behind the words, for Copy Details.
        let f = Failure { words: detail, system: f.system };
        self.alert_failure(PREFS_FAILED, &f, Some(NoticeAction::Unsaved(folder)));
        crate::show_window();
        rune::QuitResponse::Defer
    }

    /// Takes the index on disk doesn't list where they are now: saved or added from a folder
    /// since a write last landed, or found again, or renamed. The ones a write that fails leaves
    /// out, which the index alert's Show in Finder points at, newest first.
    fn unlisted(&self) -> impl Iterator<Item = &Recording> {
        self.library.iter().filter(|r| self.on_disk.as_ref().and_then(|d| d.get(&r.id)) != Some(&r.path))
    }

    /// Whether the index on disk lacks the take where it is now.
    pub fn unindexed(&self, id: &str) -> bool {
        self.unlisted().any(|r| r.id == id)
    }

    /// Whether the index on disk lists the take at another path than it has now (found again
    /// elsewhere, or renamed): not one it has never listed, which a quit now leaves out.
    fn moved_in_index(&self, r: &Recording) -> bool {
        self.on_disk.as_ref().and_then(|d| d.get(&r.id)).is_some_and(|at| at != &r.path)
    }

    /// Takes the next launch wouldn't find: the index on disk doesn't list them where they are,
    /// and the folder they're in isn't one the preferences on disk name. Their titles and
    /// folders, newest first; whether each carries no tag, so no folder's look finds it; and
    /// whether the index has it elsewhere.
    fn unremembered(&self) -> Vec<(String, PathBuf, bool, bool)> {
        self.unlisted()
            .filter_map(|r| r.path.parent().filter(|d| !self.remembered.iter().any(|m| m == d)).map(|d| (r.title.clone(), d.to_path_buf(), self.untagged.contains(&r.id), self.moved_in_index(r))))
            .collect()
    }

    /// A quit that waited on a take that never started goes on: at once, or once the index is
    /// written, saying so as any quit does.
    fn quit_go(&mut self) -> bool {
        if self.notice.as_ref().is_some_and(|n| n.action == Some(NoticeAction::CancelQuit)) {
            self.notice = None;
        }
        self.quit_now() == rune::QuitResponse::Quit
    }

    pub fn quit_notice(title: &str, detail: &str) -> Notice {
        Notice { title: title.into(), detail: detail.into(), spoken: None, action: Some(NoticeAction::CancelQuit), error: false, until: f64::INFINITY, system: None, context: None, named: false, paged: None, place: None, paged_words: None, list: None, from: None, looking: None, answers: None, remedy: false, about: None }
    }

    /// Whether the index on disk is missing something: a write is on its way, or the last failed.
    fn index_behind(&self) -> bool {
        !self.demo && (self.engine.writing() || self.engine.stale() || !self.renaming_file.is_empty())
    }

    /// An index that couldn't be read is kept beside the new one: where.
    fn index_kept(&mut self, kept: &Path, found: usize) {
        let name = kept.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let listed = match found {
            0 => "Recordings found in Medio’s folders are listed.".to_owned(),
            1 => "Medio found one recording in its folders and listed it again.".to_owned(),
            n => format!("Medio found {} recordings in its folders and listed them again.", format::spelled(n)),
        };
        self.alert("Medio couldn’t read its Library file", &format!("{listed} The old file is kept as “{name}” in {}.", kept.parent().map(format::tilde).unwrap_or_default()), None);
    }

    /// A folder's look that couldn't finish: why, and Try Again; where macOS's privacy settings
    /// kept Medio out, Open System Settings first.
    pub(crate) fn look_failed(&mut self, dir: PathBuf, e: &Failure, blocked: bool) {
        self.forget_retry(&dir);
        self.looking.retain(|(d, _)| *d != dir);
        self.notify_failure(&format!("Couldn’t look in “{}”", folder_name(&dir)), e, Some(NoticeAction::Rescan(dir, if blocked { LookWay::Privacy } else { LookWay::Again })));
    }

    /// Takes Medio made, found in a folder the Library didn't list them from: listed now, the
    /// folder looked in at every launch from now on.
    pub(crate) fn found(&mut self, dir: &Path, look: library::Found) {
        let folder = format::tilde(dir);
        let library::Found { found, all, unreadable, blocked, changed, others, went } = look;
        self.forget_retry(dir);
        self.looking.retain(|(d, _)| d != dir);
        // Each was checked again as it was taken in, on the look's thread (`Found::settle`): one
        // that changed after the look read it (moved, replaced, rewritten at its own size, shut
        // to Medio) is neither listed nor counted, a row it would have taken stays away, and Try
        // Again looks again.
        // Listed takes whose file was away, found here by their tag: their rows take the path
        // found, keeping the title they have in Medio, which their tag takes too. A take removed
        // from the Library while away comes back only by being added here, as it is now.
        let mut back: Vec<String> = Vec::new();
        let mut new: Vec<Recording> = Vec::new();
        for c in found {
            let f = &c.take;
            // Not over another entry's file: that is another take's, or its replacement. An away
            // entry's path is only where its file was.
            let over = self.library.iter().any(|x| x.path == f.path && x.id != f.id && x.gone.is_none());
            match self.library.iter().position(|x| x.id == f.id && x.gone.is_some()).filter(|_| !over) {
                Some(i) => {
                    let mut row = self.library[i].clone();
                    (row.path, row.file, row.disk, row.gone) = (f.path.clone(), f.file, f.disk.clone(), None);
                    back.push(row.id.clone());
                    self.library[i] = row;
                }
                // Looked for against the Library as it was when the look began: another look, or
                // a take saved since, may have listed some of these already.
                None if self.library.iter().any(|x| x.id == f.id || (x.path == f.path && x.gone.is_none())) => {}
                None => new.push(c.take),
            }
        }
        let found = new;
        for id in &back {
            // Found by the tag it carries, whether or not it took the row's.
            self.note_tagged(id, true);
            self.ensure_thumb(id);
            // Back while its page shows: a movie's picture comes back with it.
            if matches!(&self.screen, Screen::Detail(d) if d == id) && self.library.iter().any(|r| &r.id == id && r.is_video()) {
                self.checked_player(id);
            }
        }
        if !back.is_empty() {
            self.sync_away();
        }
        self.engine.removed.retain(|id| !found.iter().any(|r| &r.id == id));
        // A take removed and listed again here: Undo has nothing left to put back.
        if self.undo.as_ref().is_some_and(|t| found.iter().any(|r| r.id == t.take.id)) {
            self.undo = None;
        }
        // Files whose tag couldn't be read may be takes: the look isn't whole, and says so. Those
        // macOS's privacy settings kept Medio out of are told from those their own permissions
        // did, and both from a read that failed, as each has its own way in: a switch in Files &
        // Folders, Finder's Get Info for the files named, or Try Again. Any one kept out gives
        // the toast Open System Settings first; any named, Show in Finder, every one of them
        // selected. Each way is named, and each said has its button.
        let other = others.len();
        let name = |p: &Path| p.file_name().map_or(String::new(), |n| format::one_line(&n.to_string_lossy()));
        let first = others.first().map(|p| name(p)).unwrap_or_default();
        // The first by name, cut as a take's title is in a toast, and the count of the rest.
        let cut = format!("“{}”", format::unbroken(&format::middle(&first, 24)));
        let files = match other {
            0 | 1 => cut.clone(),
            2 => format!("{cut} and one other file"),
            n => format!("{cut} and {} other files", format::spelled(n - 1)),
        };
        // The button's name on one line, as other names in sentences are, and counts in words
        // from one to nine.
        const AGAIN: &str = "Choose Try\u{a0}Again to look again.";
        let (spelled, lead) = (format::spelled, format::spelled_first);
        let remedy = match (blocked, other) {
            // A read that failed: Try Again, said once, with what changed where anything did.
            (0, 0) if unreadable > 0 && changed + went == 0 => AGAIN.to_owned(),
            (0, 0) => String::new(),
            (_, 0) => format!("{}, then try again.", library::privacy_way(dir)),
            (0, _) => format!("Check the permissions of {files} in Finder’s Get Info, then try again."),
            (_, _) => format!("{}, check the permissions of {files} in Finder’s Get Info, then try again.", library::privacy_way(dir)),
        };
        // Each named in full, the first few: in the tooltip, one to a line. VoiceOver hears the
        // first in full in the words, then all of them.
        const NAMED: usize = 8;
        let more = other.saturating_sub(NAMED);
        let names: Vec<String> = others.iter().take(NAMED).map(|p| name(p)).collect();
        let list = (other > 0).then(|| {
            let head = if other == 1 { "The file to check in Get Info:" } else { "The files to check in Get Info:" };
            let lines = names.iter().map(|n| format!("“{}”", format::shown(n, 44))).chain((more > 0).then(|| format!("and {more} more")));
            std::iter::once(head.to_owned()).chain(lines).collect::<Vec<_>>().join("\n")
        });
        // For VoiceOver, every one, however many: the tooltip's list stops at the first few.
        let every: Vec<String> = others.iter().map(|p| name(p)).collect();
        let also = match every.split_last() {
            None | Some((_, [])) => None,
            Some((last, rest)) => Some(format!("The files to check are {} and “{last}”.", rest.iter().map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", "))),
        };
        // The toast just raised, where its words name the first: that file in full for VoiceOver,
        // then every one, and the first few in its tooltip.
        let named = |s: &mut State| {
            let Some(n) = s.notice.as_mut().filter(|n| other > 0 && n.detail.contains(&cut)) else { return };
            let spoken = n.detail.replacen(&cut, &format!("“{first}”"), 1);
            n.spoken = Some(also.as_ref().map_or_else(|| spoken.clone(), |also| format!("{spoken} {also}")));
            n.list = list.clone();
        };
        // Beside what the look did find, or put back: the rest may be recordings too.
        let unread = match (unreadable, blocked) {
            (0, _) => String::new(),
            (1, 1) => format!("macOS doesn’t let Medio open one other file there, which may also be a recording. {remedy}"),
            (1, _) => format!("Medio couldn’t read one other file there, which may also be a recording. {remedy}"),
            (n, b) if b == n => format!("macOS doesn’t let Medio open {} other files there, which may be recordings too. {remedy}", spelled(n)),
            (n, 0) => format!("Medio couldn’t read {} other files there, which may be recordings too. {remedy}", spelled(n)),
            (n, b) => format!("Medio couldn’t read {} other files there, which may be recordings too. macOS doesn’t let it open {} of them. {remedy}", spelled(n), spelled(b)),
        };
        // Files that changed as they were read: the takes among them aren't listed yet, and one
        // gone before its tag was read may have been a take. Nothing to check in Get Info: a look
        // again reads the folder as it is now.
        let moved = match (changed, went) {
            (0, 0) => String::new(),
            (1, 0) => "One recording there changed while Medio was looking, so it isn’t listed yet.".to_owned(),
            (n, 0) => format!("{} recordings there changed while Medio was looking, so they aren’t listed yet.", lead(n)),
            (0, 1) => "One other file there changed while Medio was looking, and may be a recording too.".to_owned(),
            (0, n) => format!("{} other files there changed while Medio was looking, and may be recordings too.", lead(n)),
            (1, n) => format!("{} other files there changed while Medio was looking, one of them a recording, so it isn’t listed yet.", lead(n + 1)),
            (c, n) => format!("{} other files there changed while Medio was looking, {} of them recordings, so those aren’t listed yet.", lead(c + n), spelled(c)),
        };
        // Try Again said once, after what changed: last, unless the way into the files Medio
        // couldn't read ends the words, with its own "then try again", which looks at the files
        // that changed too.
        let said = |head: &[String], changed: &str| {
            let again = (!changed.is_empty() && remedy.is_empty()).then_some(AGAIN);
            let parts = head.iter().map(String::as_str).chain([changed, unread.trim_end()]).chain(again);
            parts.filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
        };
        let way = match (blocked > 0, others.is_empty()) {
            (true, true) => LookWay::Privacy,
            (true, false) => LookWay::Both(others.clone()),
            (false, false) => LookWay::Reveal(others.clone()),
            (false, true) => LookWay::Again,
        };
        let again = (unreadable > 0 || changed > 0 || went > 0).then(|| NoticeAction::Rescan(dir.to_owned(), way));
        if found.is_empty() && !back.is_empty() {
            self.prefs.saved_in(dir);
            if !self.demo {
                self.engine.save_library(&self.library);
            }
            let title = match back.as_slice() {
                [one] => format!("“{}” found again", self.library.iter().find(|r| &r.id == one).map_or("", |r| r.title.as_str())),
                many => format!("{} recordings found again", many.len()),
            };
            // Show for the one found, unless the words ask for Try Again, or a way in first.
            let action = again.or_else(|| (back.len() == 1).then(|| NoticeAction::Take(back[0].clone())));
            let them = if back.len() == 1 { "it" } else { "them" };
            let detail = said(&[format!("Medio plays {them} from {folder} now.")], &moved);
            self.notify(&title, &detail, action, false);
            return named(self);
        }
        if found.is_empty() && changed + went > 0 {
            let (title, them) = match (changed, went) {
                (1, 0) => ("A recording changed while Medio looked".to_owned(), "It changed in {folder} after Medio found it, so it isn’t listed yet."),
                (n, 0) => (format!("{n} recordings changed while Medio looked"), "They changed in {folder} after Medio found them, so they aren’t listed yet."),
                (0, 1) => ("A file changed while Medio looked".to_owned(), "It changed in {folder} as Medio read it, so Medio can’t tell yet whether it’s a recording."),
                (0, n) => (format!("{n} files changed while Medio looked"), "They changed in {folder} as Medio read them, so it can’t tell yet whether they’re recordings."),
                (c, n) => (format!("{} files changed while Medio looked", c + n), "They changed in {folder} as Medio read them, so they aren’t listed yet."),
            };
            let detail = said(&[], &them.replace("{folder}", &folder));
            self.notify(&title, &detail, again, true);
            return named(self);
        }
        // Nothing found: the title counts what couldn't be read, and the words say why and the way
        // in, short enough to read whole over a running take.
        if found.is_empty() {
            let detail = match (unreadable, blocked, all) {
                (1, 1, _) => format!("macOS doesn’t let Medio open it. {remedy}"),
                (n, b, _) if n > 0 && b == n => format!("macOS doesn’t let Medio open them. {remedy}"),
                (n, b @ 1.., _) if n > 0 => format!("macOS doesn’t let Medio open {} of them. {remedy}", spelled(b)),
                (1, _, _) => format!("Medio can’t tell whether it’s a recording. {remedy}"),
                (1.., _, _) => format!("Medio can’t tell whether they’re recordings. {remedy}"),
                (_, _, 0) => format!("There are no Medio recordings in {folder}."),
                _ => format!("Every Medio recording in {folder} is already in the Library."),
            };
            let title = match unreadable {
                0 => "No recordings to add".to_owned(),
                1 => format!("Couldn’t read 1 file in “{}”", folder_name(dir)),
                n => format!("Couldn’t read {n} files in “{}”", folder_name(dir)),
            };
            self.notify(&title, &detail, again, unreadable > 0);
            return named(self);
        }
        self.prefs.saved_in(dir);
        let n = found.len();
        for r in &found {
            for p in r.apps.clone() {
                self.ensure_icon(&p);
            }
        }
        let ids: Vec<String> = found.iter().map(|r| r.id.clone()).chain(back.iter().cloned()).collect();
        self.library.extend(found);
        self.library.sort_by_key(|r| std::cmp::Reverse(r.created));
        for id in &ids {
            self.ensure_thumb(id);
        }
        if !self.demo {
            self.engine.save_library(&self.library);
        }
        let title = if n == 1 { "1 recording added to the Library".to_owned() } else { format!("{n} recordings added to the Library") };
        let back = match back.len() {
            0 => String::new(),
            1 => "One recording that had gone missing was found too.".to_owned(),
            b => format!("{} recordings that had gone missing were found too.", lead(b)),
        };
        let detail = said(&[format!("Found in {folder}."), back], &moved);
        self.notify(&title, &detail, again, false);
        named(self);
    }

    /// A folder's look again, as it stands now: its Try Again.
    pub fn rescan(&mut self, dir: PathBuf) {
        if self.demo {
            return self.found(&dir, library::Found::default());
        }
        self.look(dir);
    }

    /// A look in `dir`, on its own thread; said in a toast if it takes a while (`looking`). One
    /// already on its way there goes on, and asked for again once said, is said again: a second
    /// would answer for the first, which would then answer for nothing.
    fn look(&mut self, dir: PathBuf) {
        match self.looking.iter().find(|(d, _)| *d == dir) {
            Some((_, at)) if at.is_infinite() => self.say_looking(&dir),
            Some(_) => {}
            None => {
                self.looking.push((dir.clone(), self.clock + 0.6));
                self.engine.find_takes(dir, self.library.clone());
            }
        }
    }

    /// The demo's look in `dir`, one that's never done: only its toast, at the usual 0.6 s.
    pub fn demo_look(&mut self, dir: PathBuf) {
        self.looking.retain(|(d, _)| *d != dir);
        self.looking.push((dir, self.clock + 0.6));
    }

    /// The toast saying the look in `dir` is taking a while, until what it found takes its place.
    fn say_looking(&mut self, dir: &Path) {
        let name = folder_name(dir);
        self.notify(&format!("Looking in “{name}”…"), "Medio checks each file there for recordings it made.", None, false);
        if let Some(n) = &mut self.notice {
            (n.until, n.looking) = (f64::INFINITY, Some(dir.to_path_buf()));
        }
        if let Some(l) = self.looking.iter_mut().find(|(d, _)| d == dir) {
            l.1 = f64::INFINITY;
        }
    }

    /// Whether the Library has its search field: while it has takes, or may yet, as the launch's
    /// read of it goes on, or of a folder it showed the Library without.
    pub fn searchable(&self) -> bool {
        !self.library.is_empty() || self.reading.is_some() || !self.deferred.is_empty()
    }

    /// Whether the Library's page says it's loading: its launch read has taken 0.6 s or more,
    /// unanswered (`reading`). Before that, it's left blank rather than flash a line.
    pub fn loading_library(&self) -> bool {
        self.reading.is_some_and(|at| self.clock >= at + LOADING_SHOWN)
    }

    /// The looks that have been said, while their toast is out of sight (closed, or behind a
    /// newer one), in words for a line of their own: "Looking in “Name”", or "Looking in two
    /// folders". Closing a toast doesn't stop its look, so the page says it goes on until what it
    /// found takes the toast's place.
    pub fn looking_unseen(&self) -> Option<String> {
        let shown = self.notice.as_ref().and_then(|n| n.looking.as_ref());
        let unseen: Vec<&PathBuf> = self.looking.iter().filter(|(d, at)| at.is_infinite() && shown != Some(d)).map(|(d, _)| d).collect();
        match unseen.as_slice() {
            [] => None,
            [dir] => Some(format!("Looking in “{}”", folder_name(dir))),
            dirs => Some(format!("Looking in {} folders", format::spelled(dirs.len()))),
        }
    }

    /// Folders the launch is still reading (`deferred`), said over the rows until each is read: a
    /// disk in /Volumes by its name, any other folder by its own.
    pub fn still_reading(&self) -> Option<String> {
        let names = self.unread();
        match names.as_slice() {
            [] => None,
            [one] => Some(format!("Still checking “{one}” for recordings")),
            [one, two] => Some(format!("Still checking “{one}” and “{two}” for recordings")),
            more => Some(format!("Still checking {} folders for recordings", format::spelled(more.len()))),
        }
    }

    /// The names of the folders the launch is still reading, as [`still_reading`](Self::still_reading)
    /// says them, each once.
    pub fn unread(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for dir in &self.deferred {
            let name = library::volume(dir).unwrap_or_else(|| folder_name(dir));
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// What a search, or the kind filter, waits for while the launch still reads a folder and
    /// none of what it's read so far shows: it may yet, so the page says what it's still
    /// checking for, not that nothing matches. "matches", or the kind filtered for.
    pub fn matches_pending(&self) -> Option<&'static str> {
        if self.deferred.is_empty() || self.reading.is_some() || !self.searching() || self.visible().next().is_some() {
            return None;
        }
        Some(match (self.search.text.trim().is_empty(), self.filter) {
            (true, Filter::Audio) => "audio recordings",
            (true, Filter::Screen) => "screen recordings",
            _ => "matches",
        })
    }

    /// A search typed as the launch read the Library, and nothing in it once it's all read: the
    /// search has nothing to look in, and goes with its field. Focus in it goes to the empty
    /// page's first button.
    fn nothing_to_search(&mut self, tx: &mut Tx) {
        if !self.library.is_empty() || !self.deferred.is_empty() || self.reading.is_some() {
            return;
        }
        self.search = rune::TextEdit::new("");
        if tx.focus_within("library-search") {
            tx.focus_when_shown(self.library_empty_focus(), tx.focus_visible());
        }
    }

    /// File › Add Recordings from Folder…: the folder picker, then a look in what's chosen.
    pub fn find_recordings(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions { title: "Add Medio recordings from which folder?".into(), directory: Some(self.prefs.folder(self.prefs.kind)), ..rune::FileDialogOptions::default() };
        tx.open_folder(options, |s: &mut State, answer, _| match answer {
            Ok(Some(dir)) if s.demo => s.found(&dir, library::Found::default()),
            Ok(Some(dir)) => s.look(dir),
            Ok(None) => {}
            Err(e) => s.notify("Couldn’t show the folder picker", &e.0, None, true),
        });
    }

    /// The index couldn't be written: its own alert, with Retry, stays until a write lands, beside
    /// whatever other alert is up (a take cut short keeps its own). A quit waiting on the write
    /// stays open to say so, and says how to go anyway.
    pub fn index_failed(&mut self, e: &Failure) {
        let again = self.retrying.take().is_some();
        self.index_failure = Some(e.clone());
        let quitting = self.quitting;
        // Once a quit has stopped for it, the next goes, however many failures come between.
        self.quit_anyway |= quitting;
        self.cancel_quit();
        // A take that carries no entry of its own (its disk keeps no tags) is listed only by the
        // index: leaving without it leaves the take out, though its file stays.
        // So is one in a folder the preferences on disk don't name (they couldn't be written):
        // the next launch doesn't look there, though File › Add Recordings from Folder… finds it.
        // A take the index has at an old path (found again elsewhere, or renamed) is listed by it
        // there: the next launch shows it away, to locate again, unless its tag finds it first.
        let forgotten = |r: &Recording| r.path.parent().is_some_and(|d| !self.demo && !self.remembered.iter().any(|m| m == d));
        let lost: Vec<&Recording> = self.unlisted().filter(|r| self.untagged.contains(&r.id) || forgotten(r)).collect();
        let (moved, new): (Vec<&Recording>, Vec<&Recording>) = lost.into_iter().partition(|r| self.moved_in_index(r));
        let findable = !new.is_empty() && new.iter().all(|r| !self.untagged.contains(&r.id));
        let unlisted = match new.as_slice() {
            [] => None,
            [one] if findable => Some(format!("“{}” stays in {}, but the Library won’t list it until you choose File › Add Recordings from Folder.", one.title, one.path.parent().map(format::tilde).unwrap_or_default())),
            [one] => Some(format!("“{}” stays in its folder, but the Library won’t list it.", one.title)),
            many if findable => Some(format!("{} recordings stay in their folders, but the Library won’t list them until you choose File › Add Recordings from Folder.", format::spelled_first(many.len()))),
            many => Some(format!("{} recordings stay in their folders, but the Library won’t list them.", format::spelled_first(many.len()))),
        };
        let away = match moved.as_slice() {
            [] => None,
            [one] => Some(format!("You’ll need to locate “{}” again.", one.title)),
            many => Some(format!("You’ll need to locate {} recordings again.", format::spelled(many.len()))),
        };
        let then = match (self.quit_anyway, unlisted, away) {
            // Before a quit, what a quit now would cost a take found again, which the Library
            // otherwise says nothing of: its file is safe, where it was found. Each sentence fits
            // the strip's line, so its two lines break between sentences; Retry is beside them.
            (false, _, None) => String::new(),
            (false, _, Some(_)) => match moved.as_slice() {
                [one] => format!(" If you quit now, you’ll need to locate “{}” again.", one.title),
                many => format!(" If you quit now, you’ll need to locate {} recordings again.", format::spelled(many.len())),
            },
            (true, None, None) => " Quit again to leave anyway.".to_owned(),
            (true, Some(a), None) | (true, None, Some(a)) => format!(" Quit again to leave anyway. {a}"),
            (true, Some(a), Some(b)) => format!(" Quit again to leave anyway. {a} {b}"),
        };
        let detail = format!("{SAFE_ON_DISK}{}.{then}", e.words.trim_end_matches('.'));
        // An unreadable index kept from being written over: no take was just saved.
        // After a Retry, the title says it's the same failure again, not a new one.
        // "Saved" only where a take was, since Medio opened: one found again, renamed, added
        // from a folder or recovered at launch wasn't.
        let saved = self.unlisted().any(|r| self.made.contains(&r.id) && !self.moved_in_index(r));
        let title = match (e.words == library::UNKEPT, again) {
            (true, false) => "The Library can’t be updated",
            (true, true) => "The Library still can’t be updated",
            (false, false) if saved => "Saved, but the Library couldn’t be updated",
            (false, false) => "The Library couldn’t be updated",
            (false, true) => "The Library still couldn’t be updated",
        };
        self.index_alert = Some(Notice { title: title.into(), detail, spoken: None, action: Some(NoticeAction::Retry), error: true, until: f64::INFINITY, system: e.system.clone(), context: None, named: false, paged: None, place: None, paged_words: None, list: None, from: None, looking: None, answers: None, remedy: false, about: None });
        if let Some(details) = self.index_alert.as_ref().and_then(Notice::details) {
            self.last_error = Some(details);
        }
        // A failure again after its toast was closed is news again, unless it answers a Retry
        // pressed elsewhere: that Retry says it, where it was pressed.
        self.index_toast_hidden &= again;
        self.update_tray();
        if quitting {
            crate::show_window();
        }
    }

    /// A failure that may answer a Retry: said aloud, unless the toast that asked says it.
    fn index_failed_again(&mut self, e: &Failure, tx: &mut Tx) {
        let said = self.retrying.is_some_and(|(_, said)| said);
        self.index_failed(e);
        if let Some(n) = self.index_alert.as_ref().filter(|_| said) {
            tx.announce(n.title.clone(), rune::LiveRegion::Polite);
        }
    }

    /// What the index alert's Show in Finder shows: the one take the index is missing, else the
    /// folder the newest of them is in. Named for its tooltip.
    fn unindexed_target(&self) -> Option<(Result<String, PathBuf>, String)> {
        let takes: Vec<&Recording> = self.unlisted().collect();
        match takes.as_slice() {
            [] => None,
            [one] => Some((Ok(one.id.clone()), format!("Show “{}” in Finder", one.title))),
            [newest, ..] => {
                let dir = newest.path.parent()?.to_path_buf();
                let (n, here) = (takes.len(), takes.iter().filter(|r| r.path.parent() == Some(dir.as_path())).count());
                let help = if here == n { format!("Open the folder holding the {} recordings the Library is missing", format::spelled(n)) } else { format!("Open the folder holding {} of the {} recordings the Library is missing", format::spelled(here), format::spelled(n)) };
                Some((Err(dir), help))
            }
        }
    }

    /// The index alert's Show in Finder tooltip, while it has one to show: with a long title cut
    /// in its middle to one line, and in full, for VoiceOver.
    pub fn unindexed_reveal(&self) -> Option<(String, String)> {
        self.unindexed_target().map(|(at, help)| match at {
            Ok(id) => {
                let title = self.library.iter().find(|r| r.id == id).map_or(String::new(), |r| r.title.clone());
                (format!("Show “{}” in Finder", format::shown(&title, 44)), help)
            }
            Err(_) => (help.clone(), help),
        })
    }

    /// The index alert's Show in Finder, looked at as it's pressed: the one take by its own file
    /// only, as everywhere else, or the folder.
    pub fn reveal_unindexed(&mut self, tx: &mut Tx) {
        match self.unindexed_target() {
            Some((Ok(id), _)) => self.reveal_take(&id, tx),
            Some((Err(dir), _)) => {
                let _ = tx.open_path(&dir);
            }
            None => {}
        }
    }

    /// The standing alert's Retry: the index again, as it stands now. The alert stays until the
    /// write lands, and says so if it fails again. `said`: the answer is announced, as the
    /// toast's own words aren't there to say it.
    pub fn retry_index(&mut self, said: bool) {
        if self.retrying.is_some() {
            return;
        }
        self.retrying = Some((if self.demo { self.clock + 1.2 } else { f64::INFINITY }, said));
        if !self.demo {
            self.engine.save_library(&self.library);
        }
    }

    /// Stays open after all: the take saves as usual.
    pub fn cancel_quit(&mut self) {
        self.quit_note_at = None;
        if std::mem::take(&mut self.quitting) {
            if self.notice.as_ref().is_some_and(|n| n.action == Some(NoticeAction::CancelQuit)) {
                self.notice = None;
            }
            self.update_tray();
        }
    }

    /// The last word on a quit that didn't ask first (a programmatic quit, or one that bypassed
    /// the request): finalizes a running capture and writes the index then and there, through
    /// the writer, since nothing after this can say what failed.
    pub fn finish_for_quit(&mut self) {
        let mut changed = false;
        if let Rec::Recording(session) = std::mem::replace(&mut self.rec, Rec::Idle)
            && let (Some(capture), Some(mut output)) = (session.capture, session.output)
            && let Ok((take, _)) = capture.finish(&mut output, session.draft)
        {
            // Carrying no tag (a disk that keeps none), its stage stays with the record of where
            // it went, as Stop's does, until the write below lists it: one that fails, or takes
            // too long, leaves it for the next launch to list.
            if !output.tag(&take) && let Some(handoff) = output.hand_off(&take) {
                self.engine.hand_off(handoff);
            }
            // Where it was saved is remembered, as a take stopped by hand has it remembered: a
            // take still in its stage is moved out at the next launch.
            if let Some(dir) = library::meant_path(&take.path).as_deref().unwrap_or(&take.path).parent() {
                self.prefs.saved_in(dir);
            }
            self.made.push(take.id.clone());
            self.library.insert(0, take);
            changed = true;
        }
        // Chosen to leave without the index after it failed: no write that could hold the quit
        // up, unless this very take is new to it.
        let behind = (self.engine.writing() || self.engine.stale()) && !self.quit_anyway;
        if (changed || behind) && !self.demo {
            let _ = self.engine.flush_library(&self.library);
        }
        // Where takes were saved, remembered for the next launch to look in, is on disk too.
        if !self.demo {
            let _ = self.engine.flush_prefs(&self.prefs);
        }
    }
}

impl Session {
    pub fn new(capture: Option<Capture>, draft: Recording) -> Self {
        Session {
            capture,
            output: None,
            draft,
            started_t: None,
            peaks: Vec::new(),
            seconds: 0.0,
            heard: false,
            flowing: false,
            signal: Signal::Waiting,
            drop_mark: (0.0, 0, 0, 0),
            skipping: false,
            sounds: (0, 0),
            dropping: false,
            progress: (0.0, 0.0),
            lag: 0.0,
            last_whole_second: 0,
            bytes: 0,
            sized: None,
            free: None,
            read_t: f64::NEG_INFINITY,
            asking: None,
            checked: None,
            room_late: false,
        }
    }

    /// Scripted takes start this many seconds in.
    pub fn backdate(&mut self, t: f64) {
        self.started_t = Some(-t);
    }
}

/// The free space scenes show, so snapshots don't depend on this Mac's disk.
pub const DEMO_FREE: u64 = 212_400_000_000;

/// A Library strip dismissed folds on a 0.2 s ease-in-out, slow at first, so its fade (0.12 s,
/// ease-out: `ui::library::leaving`) leads: its clip never cuts through words still drawn whole.
fn folds(tx: &mut Tx) {
    tx.motion_curve(rune::Curve::tween(0.2, rune::Easing::EASE_IN_OUT));
}

/// Why a file chosen for a take is asked about rather than used.
fn unproven_words(near: bool) -> String {
    let made = if near { " and was made around the same time" } else { "" };
    format!("It’s the same size{made}, but Medio can’t confirm it’s the same recording.")
}

/// Why a file on a disk that keeps no tag, and can't be told apart, isn't used.
const UNKEPT: &str = "That disk won’t let Medio mark it. Copy it to your Mac, then choose the copy.";

/// What a look at the file chosen for a take found, over the take as it is now: the file's place,
/// its number and its disk are the look's, and the rest is the row's, a title renamed as the
/// file was checked among it. With whether the entry the look wrote onto the file is behind it.
fn found_over(now: &Recording, found: Recording) -> (Recording, bool) {
    let behind = found.title != now.title || found.renamed != now.renamed;
    (Recording { path: found.path, file: found.file, disk: found.disk, gone: None, ..now.clone() }, behind)
}

/// A folder's name for a title, on one line: its whole path where it has none, or only spaces.
fn folder_name(dir: &Path) -> String {
    let name = dir.file_name().map(|n| format::one_line(&n.to_string_lossy())).unwrap_or_default();
    if name.is_empty() { format::one_line(&format::tilde(dir)) } else { name }
}

/// A take of picked apps is named for them: "Safari", "Safari + Music", "Safari + 3 more".
pub fn apps_label(names: &[&str]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some((*one).to_owned()),
        [a, b] => Some(format!("{a} + {b}")),
        [a, rest @ ..] => Some(format!("{a} + {} more", rest.len())),
    }
}

fn demo_rate(draft: &Recording) -> f64 {
    match &draft.video {
        Some(v) => v.width as f64 * v.height as f64 * v.fps as f64 * 0.06 / 8.0,
        None => draft.audio_settings().bytes_per_second(draft.sample_rate),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(title: &str, path: &str, gone: Option<library::Gone>) -> Recording {
        let json = serde_json::json!({"id": title, "title": title, "path": path, "source": "Entire Mac", "created": 7, "seconds": 1.0, "bytes": 8, "format": "aac", "sample_rate": 48000.0});
        Recording { gone, ..serde_json::from_value(json).unwrap() }
    }

    #[test]
    fn copied_details_name_the_take_its_page_calls_it() {
        let mut n = Notice { title: UNMOVED.into(), detail: "Medio can’t find its file now.".into(), spoken: None, action: None, error: true, until: 0.0, system: Some("Permission denied".into()), context: None, named: false, paged: None, place: Some("~/Music/Medio/A.m4a".into()), paged_words: None, list: None, from: None, looking: None, answers: None, remedy: false, about: None };
        let shown = "Couldn’t move the recording\nMedio can’t find its file now.\n\n~/Music/Medio/A.m4a\nmacOS reported: Permission denied";
        assert_eq!(n.details().as_deref(), Some(shown));
        n.paged_words = Some(PagedWords { id: "A".into(), here: (n.detail.clone(), None), away: ("“A” isn’t where Medio left it.".into(), None) });
        let named = "Couldn’t move the recording\n“A” isn’t where Medio left it.\n\n~/Music/Medio/A.m4a\nmacOS reported: Permission denied";
        assert_eq!(n.details().as_deref(), Some(named));
    }

    #[test]
    fn a_file_found_keeps_a_title_renamed_as_it_was_checked() {
        let chosen = take("Mix", "/tmp/Music/Medio/Mix.m4a", Some(library::Gone::Missing));
        let mut now = chosen.clone();
        now.title = "Mix v2".into();
        now.renamed = 1;
        let found = Recording { path: "/tmp/Music/Elsewhere/Mix.m4a".into(), file: Some(9), disk: Some("disk".into()), gone: None, ..chosen.clone() };
        let (r, behind) = found_over(&now, found.clone());
        assert!(behind);
        assert_eq!((r.title.as_str(), r.renamed), ("Mix v2", 1));
        assert_eq!((r.path, r.file, r.disk.as_deref(), r.gone), (found.path.clone(), Some(9), Some("disk"), None));
        // Unchanged as it was checked: the file's entry is the row's.
        let (_, behind) = found_over(&chosen, found);
        assert!(!behind);
    }

    #[test]
    fn a_launch_word_names_the_one_take_it_still_cannot_open() {
        let said = "What it recorded until then is in the Library.";
        assert_eq!(found_several(said, 2, 1, 1, Some("Onboarding"), true), format!("{said} Medio still can’t open “Onboarding”. Give Medio access in System Settings to play it."));
        assert_eq!(found_several(said, 2, 1, 1, Some("Onboarding"), false), format!("{said} macOS doesn’t let Medio open “Onboarding” now. Give Medio access in System Settings to play it."));
        assert_eq!(found_several(said, 2, 1, 0, Some("Onboarding"), false), format!("{said} Medio can’t open “Onboarding” yet: its page says why."));
        // Both, or one alone, as before: not named, as the toast's title or its page does.
        assert_eq!(found_several(said, 2, 2, 2, None, false), format!("{said} macOS doesn’t let Medio open their files now. Give Medio access in System Settings to play them."));
        assert_eq!(found_several(said, 3, 2, 0, None, true), format!("{said} Medio can’t open two of them yet: their pages say why."));
    }

    #[test]
    fn a_take_found_there_says_now_once() {
        let saved = "Medio quit before it finished adding the recording to the Library. It’s there now.";
        let head = "Medio quit before it finished adding the recording to the Library.";
        assert_eq!(found_one(saved, library::Gone::Unread), format!("{head} It’s there now, but Medio can’t read its file. Show it in Finder to open its Get Info."));
        assert_eq!(found_one(saved, library::Gone::Blocked), format!("{head} It’s there now, but macOS doesn’t let Medio open its file. Give Medio access in System Settings to play it."));
        assert_eq!(found_one(saved, library::Gone::Offline), format!("{head} It’s there now, but its disk isn’t connected."));
        // What it recorded, rather than the take, is what's there: why follows as its own sentence.
        let recorded = "Medio quit while it was recording. What it recorded until then is in the Library.";
        assert_eq!(found_one(recorded, library::Gone::Unread), format!("{recorded} Medio can’t read its file now. Show it in Finder to open its Get Info."));
    }

    #[test]
    fn a_launch_word_shows_in_finder_only_the_files_it_cannot_open() {
        let music = take("Stage night", "/tmp/Music/Medio/Stage night.m4a", None);
        let movie = take("Onboarding", "/tmp/Movies/Medio/Onboarding.mp4", Some(library::Gone::Blocked));
        let (paths, list, tail) = found_files(&[&music, &movie]);
        assert_eq!(paths, vec![movie.path.clone()]);
        assert_eq!(list, "The file Medio can’t open yet:\n“Onboarding.mp4” in /tmp/Movies/Medio");
        assert_eq!(tail, " Its file is “Onboarding.mp4” in /tmp/Movies/Medio.");
        // Neither yet: both, each in its own folder.
        let shut = take("Stage night", "/tmp/Music/Medio/Stage night.m4a", Some(library::Gone::Blocked));
        let (paths, list, tail) = found_files(&[&shut, &movie]);
        assert_eq!(paths, vec![shut.path.clone(), movie.path.clone()]);
        assert_eq!(list, "The files:\n“Stage night.m4a” in /tmp/Music/Medio\n“Onboarding.mp4” in /tmp/Movies/Medio");
        assert_eq!(tail, " The files are “Stage night.m4a” in /tmp/Music/Medio and “Onboarding.mp4” in /tmp/Movies/Medio.");
        // Both in one folder: by name alone, as the words name the folder.
        let beside = take("Beside", "/tmp/Movies/Medio/Beside.mp4", Some(library::Gone::Blocked));
        let open = take("Open", "/tmp/Movies/Medio/Open.mp4", None);
        let (paths, list, tail) = found_files(&[&open, &beside, &movie]);
        assert_eq!(paths, vec![beside.path.clone(), movie.path.clone()]);
        assert_eq!(list, "The files Medio can’t open yet:\n“Beside.mp4”\n“Onboarding.mp4”");
        assert_eq!(tail, " The files Medio can’t open yet are “Beside.mp4” and “Onboarding.mp4”.");
    }
}
