//! The recordings Medio has made: audio in ~/Music/Medio, screen recordings
//! in ~/Movies/Medio, and an index with titles and waveforms in
//! ~/Library/Application Support/Medio.

use medio_screen::Codec;
use medio_tap::{AudioSettings, Format};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Bars kept per recording for list and detail waveforms.
pub const WAVE_POINTS: usize = 720;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
    /// "Entire Mac", "Safari", "Safari + Music", or a microphone's name.
    pub source: String,
    /// Recorded from a microphone, which `source` names.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mic: bool,
    /// App bundles recorded, for their icons. Empty for the whole Mac.
    #[serde(default)]
    pub apps: Vec<PathBuf>,
    /// Unix seconds.
    pub created: i64,
    pub seconds: f64,
    pub bytes: u64,
    /// The sound's encoding. A screen recording's track is AAC, or PCM (`wav`) beside ProRes.
    pub format: Format,
    pub sample_rate: f64,
    /// How the sound was encoded. Takes from before Medio could tune it have none: AAC 256 kbps
    /// or 24-bit stereo.
    #[serde(default)]
    pub audio: Option<AudioSettings>,
    /// Set for screen recordings.
    #[serde(default)]
    pub video: Option<Video>,
    /// Display heights 0..=255 on a decibel scale, at most [`WAVE_POINTS`].
    #[serde(default)]
    pub wave: Vec<u8>,
    /// Nothing but silence reached the file.
    #[serde(default)]
    pub silent: bool,
    /// Why the take ended before Stop was pressed (a capture error): what's saved is what came before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// Its file's number on its disk, which a move or rename keeps and a replacement doesn't:
    /// how a file without its tag (a disk that keeps none) is known to be the take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<u64>,
    /// The disk that number is on, by what stays the same each time it's connected (see
    /// [`disk_id`]), not by its name, which another disk can have: a number proves a take only on
    /// its own disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<String>,
    /// Its file didn't play when Medio checked it (a take whose Medio quit as it recorded, found
    /// at the next launch): its row and page say it may not, every launch, until a check finds
    /// it plays where it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub may_not_play: bool,
    /// How many times it's been renamed: a record of where a rename put its file, kept with this,
    /// is known to be newer than an index that missed the rename, and older than one that has it
    /// renamed since, in Medio alone, as its file was away.
    #[serde(default, skip_serializing_if = "never")]
    pub renamed: u32,
    /// Set while its file isn't where `path` says: the take stays listed, with a way to find it
    /// again, and nothing acts on whatever is at its path. Worked out afresh, never written down.
    #[serde(skip)]
    pub gone: Option<Gone>,
}

/// Why a take's file isn't where the Library has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    /// The disk it was saved on isn't connected.
    Offline,
    /// Nothing is where it was saved: it was moved, renamed or deleted in Finder.
    Missing,
    /// A different file is in its place.
    Replaced,
    /// A file is in its place that carries nothing to tell it by.
    Unsure,
    /// Medio isn't allowed to read the file, or the folder it's in, to tell: by their permissions,
    /// which Finder's Get Info shows.
    Unread,
    /// macOS doesn't let Medio open files where it is (Privacy & Security › Files & Folders):
    /// Desktop, Documents, Downloads, iCloud Drive, a removable or network disk.
    Blocked,
    /// Its disk didn't answer in time when Medio looked (a share gone quiet, a disk spinning up):
    /// it's looked at again every 2 seconds, and is as that finds it once the disk responds.
    Quiet,
}

impl Gone {
    /// A row's few words for it.
    pub fn short(self) -> &'static str {
        match self {
            Gone::Offline => "Disk not connected",
            Gone::Missing => "File not found",
            Gone::Replaced => "File replaced",
            Gone::Unsure => "File can’t be checked",
            Gone::Unread => "File can’t be read",
            Gone::Blocked => "Access not allowed",
            Gone::Quiet => "Disk not responding",
        }
    }

    /// Its file is still in its place, which Finder can show: only Medio can't read it.
    pub fn there(self) -> bool {
        matches!(self, Gone::Unread | Gone::Blocked)
    }

    /// Why a take's Locate… stands where what was said of it went on, as a sentence after it.
    pub fn since(self) -> &'static str {
        match self {
            Gone::Offline => "Its disk isn’t connected now.",
            Gone::Missing => "Medio can’t find its file now.",
            Gone::Replaced => "Another file is in its place now.",
            Gone::Unsure => "Medio can’t check its file now.",
            Gone::Unread => "Medio can’t read its file now.",
            Gone::Blocked => "macOS doesn’t let Medio open its file now.",
            Gone::Quiet => "Its disk isn’t responding now.",
        }
    }

    /// What's wrong, in a sentence or two, for the take at `path`: in tooltips, toasts and what
    /// VoiceOver reads, where nothing beside the words opens System Settings.
    pub fn words(self, path: &Path) -> String {
        self.said(path, false)
    }

    /// The same on the take's own page, whose first button opens Files & Folders: there a
    /// blocked file's switch is named by that pane alone, so each sentence fits the page's line.
    pub fn page_words(self, path: &Path) -> String {
        self.said(path, true)
    }

    fn said(self, path: &Path, page: bool) -> String {
        // Each as one line: a name can hold line breaks, which a sentence mustn't.
        let name = path.file_name().map(|n| crate::format::one_line(&n.to_string_lossy())).unwrap_or_default();
        // A take kept in its stage is in "a temporary folder in" the folder it was meant for.
        let folder = crate::format::one_line(&folder_words(path));
        match self {
            Gone::Offline => match volume(path) {
                Some(disk) => format!("It’s on “{disk}”, which isn’t connected. Connect the disk to play it."),
                None => "The disk it was saved on isn’t connected. Connect the disk to play it.".to_owned(),
            },
            Gone::Missing => format!("“{name}” isn’t in {folder} now. It may have been moved, renamed or deleted in Finder."),
            Gone::Replaced => format!("“{name}” in {folder} is now a different file, so Medio leaves it alone."),
            Gone::Unsure => format!("Medio can’t tell whether “{name}” in {folder} is this recording, so it leaves the file alone."),
            // Looked for again every 2 seconds: once it can be read, its page plays it, unless it
            // doesn't play, which only playing it can tell, so nothing promises it plays.
            Gone::Unread => format!("Medio isn’t allowed to read “{name}” in {folder}. Check its permissions, and its folder’s, in Finder’s Get Info. Medio will check the file again when it can read it."),
            // The switch by its name, where macOS has one for the place: Files & Folders lists a
            // switch for each place under an app, none for the app itself.
            Gone::Blocked => match (privacy_switch(path).map(whole), page) {
                (Some(switch), true) => format!("macOS doesn’t let Medio open files in {folder}. In {FILES_PANE}, turn on {switch} under Medio. {LET_IN}"),
                (Some(switch), false) => format!("macOS doesn’t let Medio open files in {folder}. In {FILES_WAY}, turn on {switch} under Medio. {LET_IN}"),
                (None, _) => format!("macOS doesn’t let Medio open files in {folder}. Give Medio access in {FILES_WAY}. {LET_IN}"),
            },
            // Looked for again every 2 seconds, as an unread file is: what the disk says once it
            // responds may be that the file is gone, so nothing promises it plays.
            Gone::Quiet => match volume(path) {
                Some(disk) => format!("It’s on “{disk}”, which isn’t responding. Medio will check this recording when the disk responds."),
                None => format!("{folder} isn’t responding. Medio will check this recording when it responds."),
            },
        }
    }
}

/// Check Again's word on a take whose disk still isn't responding: the disk by its name, where
/// it's one in /Volumes, else the folder.
pub fn still_quiet(path: &Path) -> String {
    match volume(path) {
        Some(disk) => format!("“{disk}” still isn’t responding."),
        None => format!("{} still isn’t responding.", crate::format::one_line(&folder_words(path))),
    }
}

/// `why`, then how to let Medio into `dir` in System Settings, then try again: by the switch
/// for the place it's in, where Medio can tell which.
pub fn privacy_words(why: &str, dir: &Path) -> String {
    format!("{why} {}, then try again.", privacy_way(dir))
}

/// How to let Medio into `dir`, for a folder look's toast, whose first button, under the words,
/// opens Files & Folders: there the pane alone names the way, as on a take's page, so the words
/// stay short enough to read over a running take. "In Files & Folders, turn on Documents Folder
/// under Medio", with no stop, for the sentence it ends.
pub fn privacy_way(dir: &Path) -> String {
    match privacy_switch(dir).map(whole) {
        Some(switch) => format!("In {FILES_PANE}, turn on {switch} under Medio"),
        None => format!("Give Medio access in {FILES_PANE}"),
    }
}

/// What a blocked take's words end with: what letting Medio in does. It's checked again, as an
/// unread file is: not promised to play, which only playing it can tell.
pub const LET_IN: &str = "Medio will check the file again when it has access.";

/// System Settings' pane for files, and the way to it, as the words name them. Where the words
/// wrap, a line never ends on "&" or starts with "›": each name holds together.
const FILES_PANE: &str = "Files\u{a0}&\u{a0}Folders";
const FILES_WAY: &str = "Privacy\u{a0}&\u{a0}Security\u{a0}› Files\u{a0}&\u{a0}Folders";

/// A switch's name on one line where the words wrap: "Documents Folder", not "Documents" at a
/// line's end and "Folder" at the next one's start.
fn whole(switch: &str) -> String {
    switch.replace(' ', "\u{a0}")
}

/// The switch under Medio in Privacy & Security › Files & Folders that lets it open files at
/// `path`: one for each place macOS guards there. None for a place it has no switch for.
pub fn privacy_switch(path: &Path) -> Option<&'static str> {
    // A path through the startup disk's own link in /Volumes ("Macintosh HD" → /) is one from /.
    let on_root = volume(path).map(|name| Path::new("/Volumes").join(name)).filter(|disk| std::fs::read_link(disk).is_ok_and(|to| to == Path::new("/")));
    let path = &match on_root {
        Some(disk) => Path::new("/").join(path.strip_prefix(&disk).unwrap_or(path)),
        None => path.to_path_buf(),
    };
    let home = home();
    for (dir, switch) in [("Desktop", "Desktop Folder"), ("Documents", "Documents Folder"), ("Downloads", "Downloads Folder")] {
        if path.starts_with(home.join(dir)) {
            return Some(switch);
        }
    }
    // A disk under /Volumes: its own, or a network share's. Asked of the disk, not the file,
    // which macOS may keep Medio from asking of.
    let disk = Path::new("/Volumes").join(volume(path)?);
    let c = std::ffi::CString::new(disk.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: an all-zero statfs is a valid value to fill; the path is NUL-terminated.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut fs) } != 0 {
        return None;
    }
    // A share's switch is Network Volumes. A disk outside the Mac is marked removable (a disk
    // image too), and its switch is Removable Volumes. A second disk inside it is neither, and
    // has no switch of its own to name.
    if fs.f_flags & libc::MNT_LOCAL as u32 == 0 {
        Some("Network Volumes")
    } else if fs.f_flags & MNT_REMOVABLE != 0 {
        Some("Removable Volumes")
    } else {
        None
    }
}

/// The mount flag for a disk outside the Mac (sys/mount.h), which the libc crate doesn't name.
const MNT_REMOVABLE: u32 = 0x0000_0200;

/// The disk a path under /Volumes is on, by its name.
pub fn volume(path: &Path) -> Option<String> {
    let mut parts = path.strip_prefix("/Volumes").ok()?.components();
    parts.next().map(|c| c.as_os_str().to_string_lossy().into_owned())
}

/// What a screen recording's picture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Video {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// The take has a sound track.
    #[serde(default = "yes")]
    pub sound: bool,
    /// Frames the encoder couldn't keep up with, so the movie skips there.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped: u64,
    /// Sound buffers it couldn't keep up with, so the soundtrack has gaps there.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sound_gaps: u64,
    /// Sound buffers the file took. Takes from before Medio counted them have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sounds: Option<u64>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn never(n: &u32) -> bool {
    *n == 0
}

fn yes() -> bool {
    true
}

impl Recording {
    pub fn is_video(&self) -> bool {
        self.video.is_some()
    }

    /// A movie that asked for sound and has none in its file: the encoder took none of it. It
    /// says so before it says silent, since nothing that was heard could have been kept.
    pub fn no_sound(&self) -> bool {
        self.video.is_some_and(|v| v.sound && v.sounds == Some(0))
    }

    /// A movie whose encoder turned sound away: a lower frame rate or quality leaves it room.
    pub fn sound_turned_away(&self) -> bool {
        self.video.is_some_and(|v| v.sound && v.sound_gaps > 0)
    }

    /// A movie whose sound the encoder skipped in places, though some was saved. It says so
    /// over "Silent": what was kept being quiet doesn't mean nothing played.
    pub fn sound_gaps(&self) -> bool {
        !self.no_sound() && self.video.is_some_and(|v| v.sound && v.sound_gaps > 0)
    }

    /// Whether the title is still the one Medio gave it: its source and when it began.
    pub fn auto_title(&self) -> bool {
        self.title == format!("{}, {}", self.source, crate::format::title_stamp(self.created, self.created))
    }

    /// The warning a take's row and card carry about its sound, and its tooltip: no sound kept
    /// comes first, then gaps, then silence.
    pub fn sound_badge(&self) -> Option<(&'static str, &'static str)> {
        if self.no_sound() {
            Some(("No sound", if self.sound_turned_away() { "No sound could be saved while it recorded" } else { "No sound reached the movie while it recorded" }))
        } else if self.sound_gaps() {
            Some(("Sound gaps", "The sound skipped in places while it recorded"))
        } else if self.silent {
            Some(("Silent", "Nothing was heard while it recorded"))
        } else {
            None
        }
    }

    /// The settings the sound was encoded with, old takes filled in.
    pub fn audio_settings(&self) -> AudioSettings {
        self.audio.unwrap_or(AudioSettings { format: self.format, ..AudioSettings::default() })
    }

    /// The short format label lists show: "AAC", "Lossless", "HEVC".
    pub fn kind_label(&self) -> &'static str {
        match &self.video {
            Some(v) => v.codec.label(),
            None => self.format.label(),
        }
    }

    /// "AAC · 256 kbps", "WAV · 24-bit", or for a screen recording "HEVC · 60 fps".
    pub fn format_line(&self) -> String {
        match &self.video {
            Some(v) => format!("{} · {} fps", v.codec.label(), v.fps),
            None => {
                let a = self.audio_settings();
                match a.file_depth() {
                    None => format!("AAC · {} kbps", a.aac_bit_rate() / 1000),
                    Some(d) => format!("{} · {}", a.format.label(), d.label()),
                }
            }
        }
    }

    /// [`Self::format_line`] cut to the format's name, for a facts line with no room for the rest.
    pub fn format_name(&self) -> String {
        match &self.video {
            Some(v) => v.codec.label().to_owned(),
            None => {
                let a = self.audio_settings();
                if a.file_depth().is_none() { "AAC".to_owned() } else { a.format.label().to_owned() }
            }
        }
    }

    /// Its picture, for planning how it's made smaller: what it spent a second on it is the
    /// whole file's rate, near enough beside a picture's.
    pub fn picture(&self) -> Option<medio_screen::Picture> {
        let v = self.video.as_ref()?;
        let rate = if self.seconds > 0.0 { self.bytes as f64 * 8.0 / self.seconds } else { 0.0 };
        Some(medio_screen::Picture { width: v.width, height: v.height, fps: v.fps, codec: v.codec, rate })
    }

    /// How `seconds` of it are encoded again, made smaller as `shrink` says, at `quality` where
    /// it doesn't say. None for a sound, or where it can't fit under the size asked for.
    pub fn plan(&self, shrink: medio_screen::Shrink, quality: medio_screen::Quality, seconds: f64) -> Option<medio_screen::Plan> {
        let picture = self.picture()?;
        let channels = self.video.as_ref().filter(|v| v.sound).map(|_| 2);
        shrink.plan(picture, quality, seconds, channels)
    }

    /// Its picture and sound, as `plan` encoded them again.
    pub fn encoded(&mut self, plan: &medio_screen::Plan) {
        if let Some(v) = &mut self.video {
            (v.codec, v.width, v.height, v.fps) = (plan.codec, plan.width, plan.height, plan.fps);
        }
        if plan.sound.is_some() {
            self.format = Format::Aac;
            self.sample_rate = self.sample_rate.min(48_000.0);
        }
    }

    /// The ways Size makes a sound smaller, each smaller than it is: Apple Lossless for WAV, the
    /// same sound in about half the room; Apple Lossless at 48 kHz for one recorded faster; and
    /// AAC at each rate Medio records at, only those under its own for AAC, whose sound another
    /// pass at its rate or higher would only lose. None for a movie, made smaller by its picture.
    pub fn sound_shrinks(&self) -> Vec<medio_screen::Shrink> {
        use medio_screen::{Shrink, Sound};
        if self.video.is_some() {
            return Vec::new();
        }
        let lossless = |rate| Shrink { sound: Some(Sound::Lossless), rate, ..Shrink::default() };
        let own = self.audio_settings().kbps;
        let mut all = Vec::new();
        if self.format == Format::Wav {
            all.push(lossless(None));
        }
        if self.format != Format::Aac && self.sample_rate > Shrink::RATE as f64 {
            all.push(lossless(Some(Shrink::RATE)));
        }
        let aac = Shrink::AAC_KBPS.into_iter().filter(|&k| self.format != Format::Aac || k < own);
        all.extend(aac.map(|k| Shrink { sound: Some(Sound::Aac(k)), ..Shrink::default() }));
        all
    }

    /// Its sound as `shrink` writes it again: how it's encoded, and at what sample rate. None
    /// where it's kept as it is, and for a movie.
    pub fn sound_shrunk(&self, shrink: medio_screen::Shrink) -> Option<(AudioSettings, f64)> {
        use medio_screen::Sound;
        if self.video.is_some() || (shrink.sound.is_none() && shrink.rate.is_none()) {
            return None;
        }
        let mut a = self.audio_settings();
        let mut rate = shrink.rate.map_or(self.sample_rate, |top| self.sample_rate.min(top as f64));
        match shrink.sound {
            // At its own depth: a float's at 24 bits, as Lossless records it ([`AudioSettings::file_depth`]).
            Some(Sound::Lossless) => a.format = Format::Alac,
            Some(Sound::Aac(kbps)) => {
                (a.format, a.kbps) = (Format::Aac, kbps);
                rate = rate.min(medio_tap::AAC_MAX_RATE);
            }
            None => {}
        }
        if rate != self.sample_rate {
            a.rate = Some(rate.round() as u32);
        }
        Some((a, rate))
    }

    /// Its sound, as `shrink` wrote it again.
    pub fn shrink_sound(&mut self, shrink: medio_screen::Shrink) {
        if let Some((a, rate)) = self.sound_shrunk(shrink) {
            (self.format, self.audio, self.sample_rate) = (a.format, Some(a), rate);
        }
    }

    /// About how many bytes `seconds` of its sound take written as `shrink` says: AAC at its bit
    /// rate, Apple Lossless made from WAV as the recorder estimates it, and Apple Lossless at a
    /// lower rate as its own file is now, for as many samples. Kept as it is, at its file's rate.
    pub fn sound_bytes(&self, shrink: medio_screen::Shrink, seconds: f64) -> f64 {
        let own = if self.seconds > 0.0 { self.bytes as f64 / self.seconds } else { 0.0 };
        let per_second = match self.sound_shrunk(shrink) {
            None => own,
            Some((a, rate)) if a.format == Format::Alac && self.format == Format::Alac => own * rate / self.sample_rate.max(1.0),
            Some((a, rate)) => a.bytes_per_second(rate),
        };
        per_second * seconds.max(0.0)
    }

    /// The waveform as 0..1 heights.
    pub fn levels(&self) -> Vec<f32> {
        self.wave.iter().map(|&v| v as f32 / 255.0).collect()
    }
}

/// Quantizes linear peaks to display heights, max-pooled to [`WAVE_POINTS`].
pub fn wave_from_peaks(peaks: &[f32]) -> Vec<u8> {
    medio_tap::downsample(peaks, WAVE_POINTS)
        .into_iter()
        .map(|p| (medio_tap::display_level(p) * 255.0).round() as u8)
        .collect()
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from)
}

/// Where new audio recordings are saved.
pub fn recordings_dir() -> PathBuf {
    home().join("Music").join("Medio")
}

/// Where new screen recordings are saved.
pub fn movies_dir() -> PathBuf {
    home().join("Movies").join("Medio")
}

pub fn prefs_path() -> PathBuf {
    index_path().with_file_name("prefs.json")
}

/// Where the index lives, for an error's details.
pub fn index_file() -> PathBuf {
    index_path()
}

fn index_path() -> PathBuf {
    home().join("Library").join("Application Support").join("Medio").join("library.json")
}

#[derive(Serialize, Deserialize)]
struct Index {
    version: u32,
    recordings: Vec<Recording>,
    /// Takes taken off the list while their file was away (Remove from Library): a look through
    /// the folders at launch leaves them out, so a file found again doesn't bring them back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    removed: Vec<String>,
}

/// The Library as it's found at launch: the index, and what the folders hold that it doesn't.
#[derive(Debug, Default)]
pub struct Loaded {
    pub recordings: Vec<Recording>,
    /// Takes found by their tag that the index had lost or never heard of (a failed write, a
    /// quit that went anyway, a rename the index missed), now listed again: their ids.
    pub recovered: Vec<String>,
    /// The index was there but couldn't be read: where it was set aside, so it's never written
    /// over, or why it couldn't be (then no write replaces it until it can be).
    pub unreadable: Option<Result<PathBuf, String>>,
    /// A listed take's file number was new to the index: the index wants writing again.
    pub renumbered: bool,
    /// Takes removed from the Library while their file was away, kept out of what's found.
    pub removed: Vec<String>,
    /// Where the index as read lists each take, before any was found again: what the next
    /// launch reads too, until a write lands.
    pub indexed: Listing,
    /// Takes a Medio that quit or crashed while recording left in their stage, moved out to
    /// their folder at this launch ([`recover_stages`]). Not a take the index had in its stage,
    /// whose row just follows it out.
    pub unfinished: Vec<Recovered>,
    /// Folders not read by the time the Library was shown: their takes are listed as the index
    /// has them, and what each holds comes once it's read ([`Part`]).
    pub deferred: Vec<PathBuf>,
    /// Listed takes found by their tag in a folder read, whose row is in one not read yet: kept
    /// back, as that folder may have the take in its place, and offered on the take's page while
    /// its disk isn't responding, so a share gone quiet doesn't keep a copy on a disk that answers.
    pub copies: Vec<Recording>,
}

/// Where an index lists each take, by its id: what a launch looks for a take at first.
pub type Listing = std::collections::HashMap<String, PathBuf>;

/// The `Listing` of an index that holds `recordings`.
pub fn listing(recordings: &[Recording]) -> Listing {
    recordings.iter().map(|r| (r.id.clone(), r.path.clone())).collect()
}

/// An index that couldn't be read, and couldn't be moved aside either: until it can be, no
/// write takes its place, so whatever it holds is never lost to a rebuilt list.
static STUCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How the index alert says it, after "The recordings are safe on disk.".
pub const UNKEPT: &str = "Medio couldn’t read its old Library file or move it aside, so it won’t write over it";

/// Why a write didn't happen: the old index it would replace couldn't be read or kept.
#[derive(Debug)]
pub struct Unkept(pub std::io::Error);

impl std::fmt::Display for Unkept {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "the old index couldn’t be read or moved aside: {}", self.0)
    }
}

impl std::error::Error for Unkept {}

/// Reads the index, newest first, dropping recordings whose file is gone, and finds again the
/// takes in `folders` it's missing, by the tag each carries. Runs off the UI thread. Each folder
/// is read on a thread of its own, so a share gone quiet, or slow partway through, holds up
/// neither the others nor the Library: it's `shown` once every folder is read, or 1 s has gone
/// by, and a folder read after that is said as it is (`late`).
pub fn load(folders: &[PathBuf], shown: impl FnOnce(Loaded), late: impl FnMut(Part)) {
    load_in(&index_path(), folders, ANSWER_WAIT, Arc::new(|_: &Path, _| {}), shown, late);
}

/// What comes as a launch reads a folder: before it answers, and once it has ([`load_in`]).
type Holding = Arc<dyn Fn(&Path, bool) + Send + Sync>;

/// Tests: [`load`] from the index at `index`, every folder read in its time.
#[cfg(test)]
fn load_from(index: &Path, folders: &[PathBuf]) -> Loaded {
    let mut shown = None;
    load_in(index, folders, std::time::Duration::from_secs(60), Arc::new(|_: &Path, _| {}), |loaded| shown = Some(loaded), |_| panic!("a folder read late"));
    shown.expect("the Library shown")
}

/// How long a launch waits for its folders to be read before it shows the Library without the
/// rest.
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// What one folder held at launch, read on its own ([`load`]).
#[derive(Debug, Default)]
pub struct Part {
    pub folder: PathBuf,
    /// The index's takes in it, as found now (in their place, followed out of a stage, or away,
    /// saying why), each with the path the index had it at: a row moved since, or removed, stays
    /// as it is now.
    pub listed: Vec<(PathBuf, Recording)>,
    /// Takes in it found by their tag: one the index lacks, or one it has away elsewhere.
    pub found: Vec<Recording>,
    /// Of those, the ones told of as added back: not one a Medio left in its stage.
    pub recovered: Vec<String>,
    /// Takes a Medio left in its stages, as [`Loaded::unfinished`].
    pub unfinished: Vec<Recovered>,
    /// A listed take's file number was new to the index: the index wants writing again.
    pub renumbered: bool,
    /// [`Loaded::copies`] as they are once this folder is read: all of them, in place of those
    /// said before.
    pub copies: Vec<Recording>,
}

/// The index at `index`: its takes, those removed while away, and, where it can't be read,
/// where it was set aside, or why it couldn't be.
fn read_index(index: &Path) -> (Vec<Recording>, Vec<String>, Option<Result<PathBuf, String>>) {
    match std::fs::read(index) {
        Ok(bytes) => match serde_json::from_slice::<Index>(&bytes) {
            Ok(index) => (index.recordings, index.removed, None),
            Err(_) => (Vec::new(), Vec::new(), Some(keep_unread(index))),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), Vec::new(), None),
        Err(_) => (Vec::new(), Vec::new(), Some(keep_unread(index))),
    }
}

/// The folder a listed take is read with at launch: the one it's saved in, or, staged, the one
/// its stage is in.
fn fold_of(r: &Recording) -> PathBuf {
    meant_path(&r.path).unwrap_or_else(|| r.path.clone()).parent().map(Path::to_path_buf).unwrap_or_default()
}

/// [`load`], from the index at `index`, waiting `wait` for the folders. `held` comes before each
/// folder answers, and again once it has (`true`), on its thread: tests hold a folder there, as
/// a share gone quiet, or slow, would be.
fn load_in(index: &Path, folders: &[PathBuf], wait: std::time::Duration, held: Holding, shown: impl FnOnce(Loaded), mut late: impl FnMut(Part)) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (listed, removed, unreadable) = read_index(index);
    let mut loaded = Loaded { removed, unreadable, indexed: listing(&listed), ..Loaded::default() };
    // The folders the index's takes are in, then Medio's own, each read once.
    let mut folds: Vec<PathBuf> = Vec::new();
    for dir in listed.iter().map(fold_of).chain(folders.iter().cloned()) {
        if !folds.contains(&dir) {
            folds.push(dir);
        }
    }
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Part)>();
    let answered: Vec<Arc<AtomicBool>> = folds.iter().map(|_| Arc::default()).collect();
    let shared = Arc::new((loaded.removed.clone(), loaded.indexed.clone()));
    for (i, fold) in folds.iter().enumerate() {
        let mine: Vec<Recording> = listed.iter().filter(|r| fold_of(r) == *fold).cloned().collect();
        let ours = folders.contains(fold);
        let (tx, fold, shared, answered, held) = (tx.clone(), fold.clone(), shared.clone(), answered[i].clone(), held.clone());
        let read = move || {
            held(&fold, false);
            // Its first file answered for, it isn't quiet, only slow: its takes are listed as the
            // index has them till it's read.
            let _ = std::fs::read_dir(&fold).map(|mut list| list.next());
            answered.store(true, Ordering::Release);
            held(&fold, true);
            let _ = tx.send((i, read_folder(&fold, mine, ours, &shared.0, &shared.1)));
        };
        // Not given a thread, it's read on this one.
        let job = Arc::new(std::sync::Mutex::new(Some(read)));
        let given = job.clone();
        let spawned = std::thread::Builder::new().name("medio-load-folder".into()).spawn(move || given.lock().ok().and_then(|mut j| j.take()).into_iter().for_each(|read| read()));
        if spawned.is_err() {
            job.lock().ok().and_then(|mut j| j.take()).into_iter().for_each(|read| read());
        }
    }
    drop(tx);
    let mut parts: Vec<Option<Part>> = folds.iter().map(|_| None).collect();
    let by = std::time::Instant::now() + wait;
    while parts.iter().any(Option::is_none) && let Some(left) = by.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok((i, part)) => parts[i] = Some(part),
            Err(_) => break,
        }
    }
    // Which folder holds each listed take: a take found in one folder whose row is in a folder
    // not yet read waits for that one, which may have it in its place.
    let mut sift = Sift { owner: listed.iter().map(|r| (r.id.clone(), folds.iter().position(|f| *f == fold_of(r)).unwrap_or_default())).collect(), read: parts.iter().map(Option::is_some).collect(), ..Sift::default() };
    for part in parts.iter().flatten() {
        sift.present.extend(part.listed.iter().filter(|(_, r)| r.gone.is_none()).map(|(_, r)| r.id.clone()));
    }
    let mut found = Vec::new();
    for part in parts.iter_mut().flatten() {
        found.extend(sift.sift(std::mem::take(&mut part.found)));
    }
    let mut recordings: Vec<Recording> = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        match part {
            Some(part) => {
                recordings.extend(part.listed.into_iter().map(|(_, r)| r).filter(|r| !found.iter().any(|f| f.id == r.id)));
                loaded.unfinished.extend(part.unfinished);
                loaded.renumbered |= part.renumbered;
            }
            // Not read in time: its takes as the index has them, saying their disk isn't
            // responding where it hasn't answered at all, and looked at again every 2 s from then
            // on, as any away take is. What it holds that the index lacks comes once it's read.
            None => {
                let quiet = !answered[i].load(Ordering::Acquire);
                recordings.extend(listed.iter().filter(|r| fold_of(r) == folds[i]).cloned().map(|r| Recording { gone: quiet.then_some(Gone::Quiet), ..r }));
                loaded.deferred.push(folds[i].clone());
            }
        }
    }
    // Those are told of as recovered, not as found again.
    loaded.recovered = found.iter().filter(|r| !loaded.unfinished.iter().any(|m| m.id.as_ref() == Some(&r.id))).map(|r| r.id.clone()).collect();
    recordings.extend(found);
    recordings.sort_by_key(|r| std::cmp::Reverse(r.created));
    loaded.recordings = recordings;
    loaded.copies = sift.waiting.clone();
    shown(loaded);
    // The rest, as each is read.
    for (i, mut part) in rx {
        sift.read[i] = true;
        sift.present.extend(part.listed.iter().filter(|(_, r)| r.gone.is_none()).map(|(_, r)| r.id.clone()));
        let waiting = std::mem::take(&mut sift.waiting);
        let found = sift.sift(waiting.into_iter().chain(std::mem::take(&mut part.found)).collect());
        part.listed.retain(|(_, r)| !found.iter().any(|f| f.id == r.id));
        part.recovered = found.iter().filter(|r| !part.unfinished.iter().any(|m| m.id.as_ref() == Some(&r.id))).map(|r| r.id.clone()).collect();
        part.found = found;
        part.copies = sift.waiting.clone();
        late(part);
    }
}

/// Which takes found in folders are news, as folders are read one by one: not one in its place
/// in a folder read, nor one found already; and one whose row is in a folder not read yet
/// waits for it.
#[derive(Default)]
struct Sift {
    /// The folder each listed take is in, by its index in the launch's.
    owner: std::collections::HashMap<String, usize>,
    /// Which of those have been read.
    read: Vec<bool>,
    /// Listed takes found in their place.
    present: std::collections::HashSet<String>,
    /// Takes found already.
    taken: std::collections::HashSet<String>,
    /// Found, waiting for their row's folder.
    waiting: Vec<Recording>,
}

impl Sift {
    fn sift(&mut self, found: Vec<Recording>) -> Vec<Recording> {
        let mut news = Vec::new();
        for take in found {
            if self.taken.contains(&take.id) || self.present.contains(&take.id) {
                continue;
            }
            if self.owner.get(&take.id).is_some_and(|&i| !self.read[i]) {
                self.waiting.push(take);
                continue;
            }
            self.taken.insert(take.id.clone());
            news.push(take);
        }
        news
    }
}

/// One folder read at launch ([`load`]): `listed`, the index's takes in it, as found now, and
/// what it holds that the index lacks, found by their tags. A take a Medio couldn't finish is
/// moved out of its stage first, so it's found with the rest. Looked through where it's one of
/// Medio's folders (`ours`), or a listed take is in it.
fn read_folder(fold: &Path, listed: Vec<Recording>, ours: bool, removed: &[String], indexed: &Listing) -> Part {
    let mut part = Part { folder: fold.to_owned(), ..Part::default() };
    let was = listing(&listed);
    // A file where the index says a take is counts as the take only if it is that take (see
    // `is_take`): a different file put in its place (by Finder, or another take renamed there)
    // is never listed under the take's title. Proved through one handle, which its number and
    // disk are read from and its tag written through: a file put at its path meanwhile is
    // neither listed nor tagged. Takes from before the tag, or whose tag a copy lost, carry it
    // from now on, with their file's number; an index that lacked a number is written again.
    // A take a Medio couldn't finish is moved out of its stage first, so it's found by its tag
    // with the rest: in the folder, and in any stage of it a listed take is in (its move out
    // failed at Stop), whose row then follows it to where it went, as the file it is now. And
    // where a listed take is in it, where Rename may have left a record of its new name.
    let mut unfinished = recover_stages(fold);
    let mut listed = listed;
    // A take an earlier launch moved out carrying no tag, known by the record its stage kept
    // (`handed`): where the index as read lists it where it went, or it was removed since, that
    // launch's write landed, and the stage goes. Where the index lists it in its stage still,
    // its row follows it out, below; where the index lacks it, it's listed from the record.
    let handed = |m: &Recovered| m.stage.is_some() && m.from == m.to;
    unfinished.retain(|m| {
        let Some(entry) = m.entry.as_ref().filter(|_| handed(m)) else { return true };
        let landed = indexed.get(&entry.id) == Some(&m.to) || removed.contains(&entry.id);
        if landed {
            m.stage.iter().for_each(|dir| clear_stage(dir));
        }
        !landed
    });
    // Its row follows it out only as the take it is, by its own tag (or its stage's record, on
    // a disk that keeps none), and only where it plays. One kept in its stage again stays listed
    // there, and is said. One that may not play leaves its row away, and is said too, as does one
    // Medio couldn't confirm is the take.
    unfinished.retain_mut(|m| {
        if m.unsure {
            return true;
        }
        // Listed in its stage under another name (renamed there as its Medio quit), it's the row
        // with the take's own id.
        let ours = |r: &Recording| same_staged(&r.path, &m.from) || ((handed(m) || meant_path(&r.path).is_some()) && m.tag.as_ref() == Some(&r.id));
        let Some(r) = listed.iter_mut().find(|r| ours(r)) else { return true };
        // Never as another take: a file whose tag names another isn't this row's.
        if m.tag.as_ref().is_some_and(|t| *t != r.id) {
            return true;
        }
        if m.unmoved.is_some() {
            m.id = Some(r.id.clone());
            return true;
        }
        if m.seconds.is_none() {
            return true;
        }
        // Checked to play as it came out: one an earlier launch found may not play isn't said
        // so now. One an earlier launch moved out, known by the record of where it went, wasn't
        // checked now: it's as that launch's check found it, which the record keeps.
        let went = m.entry.as_ref().filter(|_| handed(m));
        let doubted = went.is_some_and(|went| went.may_not_play);
        (r.path, r.file, r.may_not_play) = (m.to.clone(), Some(m.file), doubted);
        // Renamed as it went, before an index had its new title: that title, unless the index's
        // is from a rename since.
        if let Some(went) = went.filter(|went| went.renamed >= r.renamed) {
            (r.title, r.renamed) = (went.title.clone(), went.renamed);
        }
        part.renumbered = true;
        false
    });
    let (mut recordings, mut missing) = (Vec::new(), Vec::new());
    for mut r in listed {
        use std::os::unix::fs::MetadataExt;
        let held = Held::open(&r.path).ok().filter(|held| held.is_take(&r) == Ok(Some(true)) && held.still_at(&r.path));
        let Some(held) = held else {
            missing.push(r);
            continue;
        };
        let (file, disk) = (Some(held.meta.ino()), held.disk());
        part.renumbered |= r.file != file || r.disk != disk;
        (r.file, r.disk) = (file, disk);
        if held.tag().ok().flatten().is_none_or(|t| t.id != r.id || t.file != r.file || t.disk != r.disk) {
            held.write_tag(&r);
        }
        recordings.push(r);
    }
    // Where takes have been saved: the folder, where it's Medio's, and wherever its takes are.
    // And the stage of a take that couldn't be moved out of it, which plays from there and is
    // listed there, as one Stop couldn't move out is, with Move Again.
    let stuck = unfinished.iter().filter(|m| m.unmoved.is_some() && m.seconds.is_some() && m.id.is_none()).filter_map(|m| m.to.parent().map(Path::to_path_buf));
    let dirs: Vec<PathBuf> = ours.then(|| fold.to_owned()).into_iter().chain(recordings.iter().chain(&missing).filter_map(|r| r.path.parent().map(Path::to_path_buf))).chain(stuck).collect();
    // A take removed from the Library while its file was away stays removed, wherever it turns up.
    // Checked again as they're taken in: one that changed after the look read it stays as the
    // index had it (away, saying why), and isn't counted as found. Found by their tag, with where
    // they are now: the tag says so too, written through the handle that checked it.
    // One a Medio couldn't finish has its length as checked as it came out: its tag, written at
    // its start, says nothing of it.
    let found: Vec<Recording> = found_in(&dirs, &recordings).0.found.into_iter().filter(|c| !removed.contains(&c.take.id)).map(|mut c| {
        if let Some(seconds) = unfinished.iter().find(|m| m.to == c.take.path).and_then(|m| m.seconds) {
            c.take.seconds = seconds;
        }
        c
    }).filter(|c| c.take_in(Some(&c.take))).map(|c| c.take).collect();
    // One carrying no tag (a disk that keeps none) isn't found by it: it's listed from its stage's
    // record, where it plays, as the file it is now. Not where it's been removed, or is listed.
    let mut found = found;
    for m in unfinished.iter().filter(|m| m.id.is_none()) {
        use std::os::unix::fs::MetadataExt;
        let (Some(entry), Some(seconds)) = (&m.entry, m.seconds) else { continue };
        if removed.contains(&entry.id) || found.iter().chain(&recordings).any(|r| r.id == entry.id || r.path == m.to) {
            continue;
        }
        let held = match Held::open(&m.to) {
            Ok(held) => held,
            // Where an earlier launch moved it can't be read now: listed as its record has it,
            // saying why, so the index keeps it until it can be, and its record can go.
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && handed(m) => {
                missing.push(Recording { path: m.to.clone(), seconds, file: Some(m.file), ..entry.clone() });
                continue;
            }
            Err(_) => continue,
        };
        if !held.meta.is_file() || held.meta.ino() != m.file || !held.still_at(&m.to) {
            continue;
        }
        let take = Recording { path: m.to.clone(), seconds, bytes: held.meta.len(), file: Some(m.file), disk: held.disk(), ..entry.clone() };
        held.write_tag(&take);
        found.push(take);
    }
    for m in unfinished.iter_mut().filter(|m| m.id.is_none()) {
        m.id = found.iter().chain(&missing).find(|r| r.path == m.to).map(|r| r.id.clone());
    }
    // The rest stay listed, saying why their file isn't there (a disk not connected, a file
    // moved or replaced in Finder), so a write never drops them while their disk is away: a
    // take found again under another name is listed there instead.
    missing.retain(|m| !found.iter().any(|f| f.id == m.id));
    for m in missing.iter_mut() {
        m.gone = check(m).err();
    }
    // Each with where the index had it. One listed from its stage's record, which the index
    // lacks, is found, as one found by its tag is.
    let (listed, recorded): (Vec<Recording>, Vec<Recording>) = recordings.into_iter().chain(missing).partition(|r| was.contains_key(&r.id));
    part.listed = listed.into_iter().map(|r| (was[&r.id].clone(), r)).collect();
    part.found = found.into_iter().chain(recorded).collect();
    part.unfinished = unfinished;
    part
}

/// What a look through folders found: the takes the Library lacked, how many Medio takes there
/// are in all, and how many files couldn't be read to tell.
#[derive(Debug, Default)]
pub struct Found {
    pub found: Vec<Candidate>,
    pub all: usize,
    pub unreadable: usize,
    /// Of those, how many macOS's privacy settings kept Medio from opening.
    pub blocked: usize,
    /// Of those, the ones their own permissions kept Medio out of, by path: the toast names them,
    /// for Finder's Get Info. The rest of them failed to read some other way (a disk's error), and
    /// Try Again is their way.
    pub others: Vec<PathBuf>,
    /// Takes found that changed before they could be taken in: another file put in one's place as
    /// its tag was read, or one changed since (`Found::settle`). Not listed, only counted, for Try
    /// Again.
    pub changed: usize,
    /// Files gone from where the folder listed them as they were read: moved, renamed or replaced
    /// meanwhile, so not known to be takes or not. Not unreadable: Try Again looks again.
    pub went: usize,
}

impl Found {
    /// Each take found, checked again as it's taken in (`Candidate::take_in`), on the look's own
    /// thread, so a slow disk never holds up the window or Stop: a listed take whose file was away
    /// has its row written to it as its tag, through the handle checked. One changed since the
    /// look read it is only counted. One whose way back would be over another listed take's file
    /// is left, as the Library leaves it.
    pub fn settle(&mut self, listed: &[Recording]) {
        let mut changed = 0;
        self.found.retain(|c| {
            let f = &c.take;
            let row = listed.iter().find(|x| x.id == f.id && x.gone.is_some());
            if row.is_some() && listed.iter().any(|x| x.path == f.path && x.id != f.id && x.gone.is_none()) {
                return false;
            }
            let row = row.map(|r| Recording { path: f.path.clone(), file: f.file, disk: f.disk.clone(), gone: None, ..r.clone() });
            let kept = c.take_in(row.as_ref());
            changed += usize::from(!kept);
            kept
        });
        self.changed += changed;
    }
}

/// The takes in `dirs` that `listed` lacks, found by the entry each carries: renamed since the
/// index last heard, or never in it (the tag has its title, as a rename writes it, and the file
/// says where it is now). A copy of a take carries its tag too, so one entry per take. A folder
/// that can't be read keeps none of the others' takes out; the first such error comes with
/// what was found, for File › Add Recordings from Folder…, whose look must be whole.
pub fn found_in(dirs: &[PathBuf], listed: &[Recording]) -> (Found, Option<std::io::Error>) {
    let mut out = Found::default();
    let mut seen: Vec<&PathBuf> = Vec::new();
    let mut failed = None;
    for dir in dirs {
        if seen.contains(&dir) {
            continue;
        }
        seen.push(dir);
        if let Err(e) = look_in(dir, listed, &mut out) {
            failed.get_or_insert(e);
        }
    }
    (out, failed)
}

/// One folder, read once through: a folder that can't be opened, or stops partway (its disk
/// gone), is an error, as a look that didn't finish can't say what isn't there. A file whose
/// tag can't be read is counted, not passed over as one Medio didn't make.
fn look_in(dir: &Path, listed: &[Recording], out: &mut Found) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        // Counted, and told apart by why, as each has its own way in: macOS's privacy settings (a
        // switch in System Settings), the file's own permissions (kept by path, to be named for
        // Get Info), or a read that failed (Try Again). One gone as it was read changed meanwhile:
        // not unreadable, and nothing to check in Get Info.
        let unread = |out: &mut Found, e: &std::io::Error| match denied(e) {
            _ if e.kind() == std::io::ErrorKind::NotFound => out.went += 1,
            Some(Gone::Blocked) => (out.unreadable, out.blocked) = (out.unreadable + 1, out.blocked + 1),
            Some(_) => {
                out.unreadable += 1;
                out.others.push(path.clone());
            }
            None => out.unreadable += 1,
        };
        match std::fs::metadata(&path) {
            Ok(m) if !m.is_file() => continue,
            Ok(_) => {}
            // A link to nothing is no file, as a folder is none: it never changed as it was read.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && std::fs::symlink_metadata(&path).is_ok() => continue,
            Err(e) => {
                unread(out, &e);
                continue;
            }
        }
        // Opened to read, and read through that one handle (its tag, size, number and disk):
        // a file Medio may see but not read can't be played, so it isn't found, only counted.
        let held = match Held::open(&path) {
            Ok(held) => held,
            Err(e) => {
                unread(out, &e);
                continue;
            }
        };
        if !held.meta.is_file() {
            continue;
        }
        let mut take = match held.tag() {
            Ok(Some(take)) => take,
            Ok(None) => continue,
            Err(e) => {
                unread(out, &e);
                continue;
            }
        };
        out.all += 1;
        // A listed take whose file is away, found here by its tag, is found: its row takes this
        // path. Any other listed take, or one found already, isn't news. A path an away take
        // keeps names where its file was, not a file it has: another take's file there is news.
        let back = listed.iter().any(|r| r.id == take.id && r.gone.is_some());
        if out.found.iter().any(|c| c.take.path == path || c.take.id == take.id) || (!back && listed.iter().any(|r| (r.path == path && r.gone.is_none()) || r.id == take.id)) {
            continue;
        }
        // Another file put at the path while it was read isn't the one found: a take that changed,
        // counted for Try Again, not found. Its path names the other file now, not one to check.
        if !held.still_at(&path) {
            out.changed += 1;
            continue;
        }
        take.path = path.clone();
        take.bytes = held.meta.len();
        (take.file, take.disk) = (Some(held.meta.ino()), held.disk());
        out.found.push(Candidate { take, stamp: Stamp::of(&held.meta) });
    }
    // A folder gone by the look's end (its disk ejected, say) is a look that didn't finish, not
    // one whose files all changed: its error says to reconnect the disk.
    std::fs::metadata(dir)?;
    Ok(())
}

/// A take a look found, and its file as the look read it.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub take: Recording,
    stamp: Stamp,
}

impl Candidate {
    /// Whether the file is still the one the look read, as it's taken in: at its path, readable,
    /// its number on its disk, its size, when it last changed, and its tag. A file moved,
    /// replaced, changed (at its own size too) or shut to Medio since isn't taken in; the next
    /// look finds it as it is then. Checked through one handle, which `entry`, the row it
    /// becomes, is written through as its tag: only onto the file checked.
    pub fn take_in(&self, entry: Option<&Recording>) -> bool {
        let Ok(held) = Held::open(&self.take.path) else { return false };
        let same = held.meta.is_file() && Stamp::of(&held.meta) == self.stamp && held.disk() == self.take.disk && matches!(held.tag(), Ok(Some(t)) if t.id == self.take.id) && held.still_at(&self.take.path);
        if same && let Some(entry) = entry {
            held.write_tag(entry);
        }
        same
    }
}

/// Moves an index that can't be read out of the way, beside it, so the next write can't lose it.
fn set_aside(index: &Path) -> std::io::Result<PathBuf> {
    let dir = index.parent().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
    let kept = fresh_path(dir, "library (unreadable)", "json");
    rename_new(index, &kept).map(|()| kept)
}

/// Sets an unreadable index aside, or, when it can't be moved, keeps every write off it.
fn keep_unread(index: &Path) -> Result<PathBuf, String> {
    set_aside(index).map_err(|e| {
        STUCK.store(true, std::sync::atomic::Ordering::Release);
        format!("{}: {e}", index.display())
    })
}

/// Renames `from` to `to` only if nothing is at `to` (never over another file). On a disk without
/// exclusive renames (exFAT, some shares), nothing is moved: any other move there is a look and
/// then a move, or a second name and then the first taken off, and a file Finder puts at either
/// path between the two steps would be lost to it.
#[cfg(target_os = "macos")]
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if SHARE.get() {
        return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, NoSafeMove));
    }
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).map_err(std::io::Error::other);
    let (f, t) = (c(from)?, c(to)?);
    // SAFETY: both strings are NUL-terminated and outlive the call.
    match unsafe { libc::renamex_np(f.as_ptr(), t.as_ptr(), libc::RENAME_EXCL) } {
        0 => Ok(()),
        _ => match std::io::Error::last_os_error() {
            e if e.raw_os_error() == Some(libc::ENOTSUP) => Err(std::io::Error::new(std::io::ErrorKind::Unsupported, NoSafeMove)),
            e => Err(e),
        },
    }
}

/// Why a file wasn't moved: its disk can't rename it only to a free name, so no move there can be
/// sure not to replace a file.
#[derive(Debug)]
pub struct NoSafeMove;

impl std::fmt::Display for NoSafeMove {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("this disk can’t move a file without risking another file with its new name")
    }
}

impl std::error::Error for NoSafeMove {}

#[cfg(not(target_os = "macos"))]
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

#[cfg(test)]
thread_local! {
    /// Tests: the disk is a share without exclusive renames that takes a file's bytes but none of
    /// its tags, as one that stops taking them does.
    static SHARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests: Medio goes as Move Again's move lands, before anything after it is written.
    static GOES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The extended attribute a take carries its own Library entry in. It goes where the file goes
/// (a rename, Finder's Put Back), so a take the index never heard of is found again in its folder.
const TAG: &std::ffi::CStr = c"com.medio.take";

/// Writes `take`'s entry onto its file, and says whether it's there: the index is what's read
/// first, and a take with neither can't be found again by itself. Only onto the take's own file,
/// checked through the handle the entry is written through: the take's number on the take's disk,
/// as last proved, carrying its tag or none. A file put at its path since is left as it is.
pub fn tag(take: &Recording) -> bool {
    Held::open(&take.path).is_ok_and(|held| held.retag(take, false))
}

/// Where a new take is written while it records: a hidden folder of Medio's own, made new for the
/// take in the folder it's saved to. Nothing else has a file in it, so the recorder can't write
/// over one, and none put in the recordings folder meanwhile is taken for the take: the take is
/// moved out to its name as it's finished ([`Output::publish`]), and only what's in here is ever
/// deleted. Its name says which Medio made it, so one found at launch whose Medio is gone holds a
/// take that Medio couldn't finish ([`recover_stages`]).
pub struct Stage {
    dir: PathBuf,
}

/// The start of a stage's name: then the process that made it, then mkdtemp's six characters.
const STAGE: &str = ".Medio recording ";

/// The stage's record of its take, beside it: the take's entry as it starts, which names its
/// file, and the file's number once it's made ([`Stage::note`]). After a crash, a take on a disk
/// that keeps no tags, or whose tag couldn't be written, is known by it. It's never taken for a
/// take ([`litter`]), and it goes with its stage.
const RECORD: &str = ".Medio take";

/// Where a take carrying no tag went, once a launch moved it out of its stage: a record kept in
/// the stage with the take's entry as it is there, until an index lists it ([`recover_stages`]).
const MOVED: &str = ".Medio take (moved)";

impl Stage {
    /// A new stage in `folder`, made only if no file has its name. An error is the folder's: it
    /// can't be written to.
    pub fn make(folder: &Path) -> std::io::Result<Stage> {
        use std::os::unix::ffi::OsStringExt;
        let template = folder.join(format!("{STAGE}{} XXXXXX", std::process::id()));
        let mut buf = std::ffi::CString::new(template.into_os_string().into_vec()).map_err(std::io::Error::other)?.into_bytes_with_nul();
        // SAFETY: mkdtemp fills in the template's X's in place, in a buffer ending in a NUL.
        if unsafe { libc::mkdtemp(buf.as_mut_ptr().cast()) }.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        buf.pop();
        Ok(Stage { dir: PathBuf::from(std::ffi::OsString::from_vec(buf)) })
    }

    /// Where the take to be saved as `path` is written: under its name, in the stage.
    pub fn file(&self, path: &Path) -> PathBuf {
        self.dir.join(path.file_name().unwrap_or_default())
    }

    /// Keeps `entry` as the stage's record of its take ([`RECORD`]), whole or not at all, in place
    /// of the one before. Whether it's kept.
    pub fn note(&self, entry: &Recording) -> bool {
        self.keep_record(RECORD, entry).is_ok()
    }

    /// Keeps `entry` in the stage as `name`, whole or not at all.
    fn keep_record(&self, name: &str, entry: &Recording) -> std::io::Result<()> {
        keep_record(&self.dir, name, entry)
    }

    /// The file the recorder has just made at `staged`, held from now to the end. The stage back
    /// where it can't be opened.
    pub fn hold(self, staged: &Path) -> Result<Output, (Stage, std::io::Error)> {
        match Held::open(staged) {
            Ok(held) => Ok(Output { held, staged: staged.to_owned(), stage: self, noted: false }),
            Err(e) => Err((self, e)),
        }
    }

    /// Deletes the file the recorder was to make at `staged`, then the stage: a take that never
    /// started. Nothing else in it is touched, and a stage something else was put in stays.
    pub fn discard(self, staged: &Path) {
        if staged.parent() == Some(self.dir.as_path()) {
            let _ = std::fs::remove_file(staged);
        }
    }
}

impl Drop for Stage {
    /// The stage goes once it's empty. One that still holds a take stays, for the next launch.
    fn drop(&mut self) {
        if !self.dir.as_os_str().is_empty() {
            clear_stage(&self.dir);
        }
    }
}

impl Stage {
    /// The stage's folder, kept as it is: it doesn't go with the stage.
    fn keep(mut self) -> PathBuf {
        std::mem::take(&mut self.dir)
    }
}

/// Keeps `entry` in the stage `dir` as `name`, whole or not at all: written beside it, then
/// renamed over it. Not kept, why, as its disk said: a move or rename that needed it isn't made,
/// and says that.
fn keep_record(dir: &Path, name: &str, entry: &Recording) -> std::io::Result<()> {
    let (record, new) = (dir.join(name), dir.join(format!("{RECORD} (new)")));
    let json = serde_json::to_vec(entry).map_err(std::io::Error::other)?;
    std::fs::write(&new, json).and_then(|()| std::fs::rename(&new, &record))
}

/// Whether a file in `stage` is one made beside its take, rather than a take: the stage's own
/// records ([`RECORD`], [`MOVED`]), Finder's .DS_Store, once the stage is shown in Finder, or the
/// "._" file where a disk keeps another file's tag beside it ([`apple_double`]). Only those: any
/// other file, a dot first or not, may be what someone put there, and is never deleted with the
/// stage.
fn litter(stage: &Path, name: &std::ffi::OsStr) -> bool {
    let bytes = name.as_encoded_bytes();
    let record = bytes.strip_prefix(RECORD.as_bytes());
    matches!(record, Some(b"" | b" (new)" | b" (moved)")) || bytes == b".DS_Store" || apple_double(stage, name)
}

/// Whether `name` in `dir` is where a disk that keeps no tags keeps another file's: "._" and that
/// file's name, which is there too, and AppleDouble's header first. A take an older Medio named
/// "._Interview.wav" is neither, and is never taken for one.
fn apple_double(dir: &Path, name: &std::ffi::OsStr) -> bool {
    use std::io::Read;
    let Some(of) = name.as_encoded_bytes().strip_prefix(b"._").filter(|of| !of.is_empty()) else { return false };
    // SAFETY: what follows "._" in an OsStr's bytes is still an OsStr's: it splits on ASCII.
    let of = unsafe { std::ffi::OsStr::from_encoded_bytes_unchecked(of) };
    let mut magic = [0u8; 4];
    let header = std::fs::File::open(dir.join(name)).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && magic == [0x00, 0x05, 0x16, 0x07];
    header && std::fs::symlink_metadata(dir.join(of)).is_ok()
}

/// A staged file's name as it's moved out: never starting with a dot, which would hide it, as a
/// title an older Medio was given made in a stage (".Interview.m4a" is "Interview.m4a").
fn shown_name(name: &std::ffi::OsStr) -> std::ffi::OsString {
    let full = name.to_string_lossy();
    let rest = full.trim_start_matches('.');
    match Path::new(rest).extension() {
        _ if rest.len() == full.len() => name.to_owned(),
        Some(_) => rest.into(),
        None => format!("Recording{full}").into(),
    }
}

/// Removes a stage once it's empty, or holds only what macOS made beside its take, which goes
/// with it. A stage holding anything else stays.
fn clear_stage(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let names: Vec<std::ffi::OsString> = entries.flatten().map(|e| e.file_name()).collect();
    if names.iter().all(|name| litter(dir, name)) {
        for name in &names {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Where a take in a stage was to be saved: beside its stage, under its own name. None for a
/// file that isn't in a stage.
pub fn meant_path(path: &Path) -> Option<PathBuf> {
    let (stage, name) = (path.parent()?, path.file_name()?);
    let staged = stage.file_name()?.to_string_lossy().starts_with(STAGE);
    staged.then(|| stage.parent().map(|dir| dir.join(name))).flatten()
}

/// Where `path` is, as Medio says it: its folder, with `~` for home. A take kept in its stage is
/// "a temporary folder in" the folder it was meant for: the stage's own name means nothing to
/// anyone, and Finder hides it.
pub fn folder_words(path: &Path) -> String {
    match meant_path(path) {
        Some(meant) => format!("a temporary folder in {}", meant.parent().map(crate::format::tilde).unwrap_or_default()),
        None => path.parent().map(crate::format::tilde).unwrap_or_default(),
    }
}

/// Whether `a` and `b` name the same file in the same stage, however the folder above is
/// spelled: a stage's name is made new for its take, so its name and the file's tell.
fn same_staged(a: &Path, b: &Path) -> bool {
    let tail = |p: &Path| (p.file_name().map(ToOwned::to_owned), p.parent().and_then(Path::file_name).map(ToOwned::to_owned));
    meant_path(a).is_some() && tail(a) == tail(b)
}

/// `path`, named for a file that may not play: "Take 3 (incomplete).m4a".
pub fn incomplete(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(match path.extension() {
        Some(ext) => format!("{stem} (incomplete).{}", ext.to_string_lossy()),
        None => format!("{stem} (incomplete)"),
    })
}

/// A take a Medio that quit or crashed while recording left in its stage, moved out by
/// [`recover_stages`]: where it was, where it is now, its file's number there (moved, or copied
/// whole), and how long it plays, where it plays at all.
#[derive(Debug, Clone, PartialEq)]
pub struct Recovered {
    pub from: PathBuf,
    pub to: PathBuf,
    pub file: u64,
    /// None where it can't be played (a movie cut off before its end was written): its name says
    /// "(incomplete)" then, and it carries no tag, so it's never listed as a take.
    pub seconds: Option<f64>,
    /// The take its tag names, written as it started, or its stage's record, where it carries
    /// no tag.
    pub tag: Option<String>,
    /// Where it carries no tag (a disk that keeps none), the entry its stage's record kept as it
    /// started: it's listed from that, where it plays, as one found by its tag is.
    pub entry: Option<Recording>,
    /// The take it's listed as, found by the tag written as it started.
    pub id: Option<String>,
    /// Why it couldn't be moved out, where it couldn't: it's still in its stage (`to`), and the
    /// next launch tries again.
    pub unmoved: Option<(std::io::ErrorKind, String)>,
    /// It carries no tag, and its stage's record names its name but not its number: it may be
    /// another file put in its place (a copy back from a backup, say). It's moved out all the
    /// same, but never listed, and is said as a file Medio couldn't confirm.
    pub unsure: bool,
    /// Where it carries no tag, its stage, kept with only its record, which says where the take
    /// went: until an index lists it there, each launch lists it from that ([`load`]).
    pub stage: Option<PathBuf>,
    /// Stop moved it out, or Move Again, rather than a launch: Medio went before its index listed
    /// the take, not while it recorded ([`Output::hand_off`]).
    pub saved: bool,
}

/// A take carrying no tag that an earlier launch moved out of its stage, by the record its stage
/// kept ([`recover_stages`]): the file where the record says it went, where it's still that
/// file, by its number, and carries no other take's tag. Where that can't be read now (a disk
/// slow to answer, or one shut to Medio), it's the take as the record has it, and the record
/// stays for a launch that can. Renamed beside where it went (by Rename, as its Medio went before
/// the record had the new name, or after), it's that file by its number, under the name it has.
/// None where it isn't there: it never went, as a launch ended before it moved it, or it went on
/// from there.
fn handed(r: &Recording) -> Option<Recovered> {
    use std::os::unix::fs::MetadataExt;
    let ours = |held: &Held, at: &Path| held.meta.is_file() && r.file == Some(held.meta.ino()) && held.still_at(at) && held.tag().ok().flatten().is_none_or(|t| t.id == r.id);
    let (at, file) = match Held::open(&r.path) {
        Ok(held) if ours(&held, &r.path) => (r.path.clone(), held.meta.ino()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => (r.path.clone(), r.file?),
        _ => renamed_beside(r, ours)?,
    };
    let entry = Recording { path: at.clone(), ..r.clone() };
    Some(Recovered { from: at.clone(), to: at, file, seconds: Some(r.seconds), tag: Some(r.id.clone()), entry: Some(entry), id: None, unmoved: None, unsure: false, stage: None, saved: false })
}

/// The file in the folder `r` names that has `r`'s number, under another name, where `ours`
/// says it's the take: read by the folder's own list, which has each file's number.
fn renamed_beside(r: &Recording, ours: impl Fn(&Held, &Path) -> bool) -> Option<(PathBuf, u64)> {
    use std::os::unix::fs::DirEntryExt;
    let (file, dir) = (r.file?, r.path.parent()?);
    std::fs::read_dir(dir).ok()?.flatten().filter(|f| f.ino() == file).find_map(|f| {
        let at = f.path();
        let held = Held::open(&at).ok()?;
        ours(&held, &at).then_some((at, file))
    })
}

/// Finds the stages in `folder` whose Medio is gone (it quit or crashed while recording) and moves
/// the take in each out to its name, never over another file, as a take stopped by hand would be.
/// Each is checked first, off the UI thread, for whether it plays: one that doesn't is named
/// "… (incomplete)" and loses its tag once it's out. A stage whose Medio is still running is its
/// own, and is left alone. Only the take Medio made is moved: the file in the stage carrying the
/// entry written as it started ([`Output::mark`]), or, where it carries none (a disk that keeps
/// no tags), the file the stage's record names ([`Stage::note`]), by its name and its number.
/// Anything else put in a stage stays where it is. One that can't be moved out stays in its
/// stage, and says why. One that carries no tag keeps its stage, with a record of where it went,
/// until an index lists it: a launch that ends before its index is written loses nothing.
pub fn recover_stages(folder: &Path) -> Vec<Recovered> {
    use std::os::unix::fs::MetadataExt;
    let mut kept = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else { return kept };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix(STAGE).and_then(|rest| rest.split(' ').next()).and_then(|p| p.parse::<i32>().ok()).filter(|&p| p > 0) else { continue };
        // SAFETY: signal 0 sends nothing; it asks only whether the process is there.
        if !entry.file_type().is_ok_and(|t| t.is_dir()) || unsafe { libc::kill(pid, 0) } == 0 {
            continue;
        }
        let stage = Stage { dir: entry.path() };
        let read = |name: &str| -> Option<Recording> { std::fs::read(stage.dir.join(name)).ok().and_then(|json| serde_json::from_slice(&json).ok()) };
        let record = read(RECORD);
        // Where an earlier launch moved its take out, carrying no tag: the stage stays while that
        // take is where it went, until an index lists it there ([`load`]). Not there, it may
        // never have gone: the record is written before the move, so it's looked for in its stage.
        // Stop and Move Again take the stage's first record away once their move is done, so one
        // whose record of where it went is all there is was saved, and Medio went before its
        // index listed it.
        if let Some(m) = read(MOVED).as_ref().and_then(handed) {
            kept.push(Recovered { stage: Some(stage.keep()), saved: record.is_none(), ..m });
            continue;
        }
        let Ok(files) = std::fs::read_dir(&stage.dir) else { continue };
        // What was made beside the take isn't one, and isn't counted: the file the record names
        // always is, whatever its name, as is the one with its number.
        let recorded = |f: &std::fs::DirEntry| record.as_ref().is_some_and(|r| r.path.file_name() == Some(f.file_name().as_os_str()) || r.file.is_some() && r.file == f.metadata().ok().map(|m| m.ino()));
        let files: Vec<std::fs::DirEntry> = files.flatten().filter(|f| recorded(f) || !litter(&stage.dir, &f.file_name())).collect();
        let mut handoff = None;
        for file in files {
            let from = file.path();
            let Ok(held) = Held::open(&from) else { continue };
            if !held.meta.is_file() || !held.still_at(&from) {
                continue;
            }
            // Without its tag, it's the take where the stage's record names it: by its name, and
            // by its number where the record has one (none yet, where its Medio crashed as it
            // started). A tag that can't be read is no tag: the record still names the file.
            // Renamed in its stage as its Medio quit, before the record had its new name (or with
            // the record named first, before the file was), it has the record's number and
            // another name: it's the take all the same, under the name it has.
            let named = |r: &&Recording| r.path.file_name() == Some(file.file_name().as_os_str()) || r.file == Some(held.meta.ino());
            let carried = held.tag().ok().flatten();
            let (tag, entry, unsure) = match &carried {
                Some(t) => (Some(t.id.clone()), None, false),
                None => match record.as_ref().filter(named) {
                    Some(r) if r.file.is_none_or(|n| n == held.meta.ino()) => (Some(r.id.clone()), Some(Recording { path: from.clone(), ..r.clone() }), false),
                    // Its name but another number: never taken for the take, as a copy put in its
                    // place may be another file. It's moved out unlisted, to be seen.
                    Some(_) => (None, None, true),
                    None => continue,
                },
            };
            let seconds = medio_screen::playable(&from);
            let to = folder.join(shown_name(&file.file_name()));
            let to = if seconds.is_some() { to } else { incomplete(&to) };
            let took = |to: PathBuf, file: u64, unmoved: Option<std::io::Error>| Recovered { from: from.clone(), to, file, seconds, tag: tag.clone(), entry: entry.clone(), id: None, unmoved: unmoved.map(|e| (e.kind(), e.to_string())), unsure, stage: None, saved: false };
            // Carrying no tag, and to be listed: its stage keeps a record of where it goes, and
            // stays, so the take is listed from it again if this launch's index never lands. The
            // record is written before each move is tried, so a launch that ends as it moves
            // loses nothing: not written, it isn't moved.
            // With what proves it's the take on a disk that keeps no tags: its size and its disk.
            let disk = held.disk();
            let went = |at: &Path, file: u64| entry.as_ref().zip(seconds).map(|(e, seconds)| Recording { path: at.to_owned(), file: Some(file), seconds, bytes: held.meta.len(), disk: disk.clone(), ..e.clone() });
            let note = |at: &Path, file: u64| went(at, file).map_or(Ok(()), |went| stage.keep_record(MOVED, &went));
            let forget = || {
                if went(&from, 0).is_some() {
                    let _ = std::fs::remove_file(stage.dir.join(MOVED));
                }
            };
            let m = match publish_after(&held, &from, &to, |at| note(at, held.meta.ino())) {
                Ok(Put::Moved(at)) if held.still_at(&at) => {
                    if seconds.is_none() {
                        held.untag();
                    }
                    took(at, held.meta.ino(), None)
                }
                // Another file went in its place: back it goes, and the take waits for the next
                // launch, where it is now.
                // Where that one couldn't go back, the words say where it is.
                Ok(Put::Moved(at)) => {
                    let why = match rename_new(&at, &from) {
                        Ok(()) => "another file took its place as it moved".to_owned(),
                        Err(_) => format!("another file took its place as it moved, and is at {}", at.display()),
                    };
                    forget();
                    let now = held.path_now().filter(|p| held.still_at(p)).unwrap_or_else(|| from.clone());
                    took(now, held.meta.ino(), Some(std::io::Error::other(why)))
                }
                // The file it came from goes only once the record names the copy, by its own
                // number: until then, the take is the one in its stage. A copy its tag didn't
                // follow onto (a share that takes a file's bytes but not its tags) is known by a
                // record too, of the take the tag names, where it plays: listed from that, as
                // one on a disk that keeps none is.
                Ok(Put::Copied(at, copy)) => {
                    let ino = copy.meta.ino();
                    let lost = carried.as_ref().zip(seconds).filter(|(t, _)| !matches!(copy.tag(), Ok(Some(c)) if c.id == t.id));
                    let lost = lost.map(|(t, seconds)| Recording { path: at.clone(), file: Some(ino), seconds, bytes: held.meta.len(), disk: copy.disk(), ..t.clone() });
                    let noted = match &lost {
                        Some(went) => stage.keep_record(MOVED, went),
                        None => note(&at, ino),
                    };
                    match noted {
                        Ok(()) => {
                            if held.still_at(&from) {
                                let _ = std::fs::remove_file(&from);
                            }
                            if seconds.is_none() {
                                copy.untag();
                            }
                            let mut m = took(at, ino, None);
                            if lost.is_some() {
                                m.entry = lost;
                            }
                            m
                        }
                        Err(e) => {
                            if copy.still_at(&at) {
                                let _ = std::fs::remove_file(&at);
                            }
                            forget();
                            took(from.clone(), held.meta.ino(), Some(e))
                        }
                    }
                }
                Err(e) => {
                    forget();
                    took(from.clone(), held.meta.ino(), Some(e))
                }
            };
            if m.unmoved.is_none() && m.entry.is_some() && m.seconds.is_some() {
                handoff = Some(kept.len());
            }
            kept.push(m);
        }
        if let Some(i) = handoff {
            kept[i].stage = Some(stage.keep());
        }
    }
    kept
}

/// A new recording's file, opened in its stage as soon as the recorder made it and held to the
/// end, so what's read of it then, and the tag written onto it, are that file's. Where its disk
/// can't move it safely, it's copied out whole, and the copy is held from then on.
pub struct Output {
    held: Held,
    staged: PathBuf,
    stage: Stage,
    /// The stage's record names where the take went ([`MOVED`]), as it carries no tag: the stage
    /// stays until an index lists it ([`Output::hand_off`]).
    noted: bool,
}

/// A take moved out of its stage by Stop or Move Again, carrying no tag (a disk that keeps none),
/// and its stage, kept with the record of where it went: until an index lists the take, a launch
/// lists it from that record, so a Medio that goes before its index is written loses nothing.
/// Once one lists it, the stage goes ([`Handoff::retire`]).
pub struct Handoff {
    pub id: String,
    stage: PathBuf,
    /// Where the take is now: where it went, or where Rename took it since ([`rename_file`]).
    at: PathBuf,
    /// Renames of the take's file on their way ([`Handoff::reserve`]): until each is done, no
    /// write retires the stage, as the write sent with a rename still lists the old name.
    renaming: u32,
}

impl Handoff {
    /// Whether an index of `takes`, keeping out `removed`, has the take's last word: it lists it
    /// where it is now, or keeps it out. One that lists it in its stage still (Move Again's take,
    /// in a write sent before it moved), or where it was before Rename, doesn't, nor does any
    /// while a rename of its file is on its way.
    pub fn listed(&self, takes: &[Recording], removed: &[String]) -> bool {
        self.renaming == 0 && (takes.iter().any(|r| r.id == self.id && r.path == self.at) || removed.contains(&self.id))
    }

    /// Held for a rename of the take's file, from before the rename's write of the index is sent
    /// until [`Handoff::renamed`]: its stage, whose record the rename names the take in.
    pub fn reserve(&mut self) -> PathBuf {
        self.renaming += 1;
        self.stage.clone()
    }

    /// The rename [`Handoff::reserve`] held it for is done: the take is at `at` now, where it was
    /// renamed. A write that lists it there retires the stage.
    pub fn renamed(&mut self, at: Option<&Path>) {
        self.renaming = self.renaming.saturating_sub(1);
        if let Some(at) = at {
            self.at = at.to_owned();
        }
    }

    /// Keeps `entry` as the record of where the take went, in place of the one before: what a
    /// check found of it since, which a launch before an index lists it says too. Whether it's
    /// kept.
    pub fn note(&self, entry: &Recording) -> bool {
        keep_record(&self.stage, MOVED, entry).is_ok()
    }

    /// The stage goes, its record with it: an index lists the take ([`Handoff::listed`]).
    pub fn retire(self) {
        clear_stage(&self.stage);
    }
}

/// The record of where a take in a stage went, written before it's moved: `entry`, as the file
/// `held` is at `at`, with what proves it's the take on a disk that keeps no tags.
fn went(entry: &Recording, at: &Path, held: &Held) -> Recording {
    use std::os::unix::fs::MetadataExt;
    let bytes = held.file.metadata().map_or(held.meta.len(), |m| m.len());
    Recording { path: at.to_owned(), file: Some(held.meta.ino()), disk: held.disk(), bytes, ..entry.clone() }
}

/// A finished recording's file: where it is, its number, its disk and its size, read through
/// the handle held since it was made.
pub struct Made {
    pub path: PathBuf,
    pub file: u64,
    pub disk: Option<String>,
    pub bytes: u64,
    /// Why it's still in its stage, where it couldn't be moved out to its name: it plays from
    /// there, and the next launch moves it out ([`recover_stages`]), or Move Again does now
    /// ([`move_out`]).
    pub unmoved: Option<std::io::Error>,
}

impl Output {
    /// The file's size as it's written.
    pub fn bytes(&self) -> Option<u64> {
        self.held.file.metadata().ok().map(|m| m.len())
    }

    /// The file as held, a second handle to it, for its size to be read off the UI thread as
    /// it's written. Opens nothing on its disk.
    pub fn watch(&self) -> Option<std::fs::File> {
        self.held.file.try_clone().ok()
    }

    /// Writes `draft`'s entry onto the file as it starts, as the file it is, and keeps it as the
    /// stage's record, with the file's number: so a take whose Medio quits or crashes before Stop
    /// is listed when the next launch moves it out, on a disk that keeps no tags too. Whether
    /// either holds it.
    pub fn mark(&self, draft: &Recording) -> bool {
        use std::os::unix::fs::MetadataExt;
        let entry = Recording { file: Some(self.held.meta.ino()), disk: self.held.disk(), ..draft.clone() };
        let tagged = self.held.meta.is_file() && self.held.write_tag(&entry);
        self.stage.note(&entry) || tagged
    }

    /// Moves the finished take out of its stage to `to`, or the next free name beside it, never
    /// over another file; then the file as it is there, read through its handle. One moved out
    /// of the stage meanwhile (in Finder) is read where it is now, and stays there. One that
    /// can't be moved out stays in its stage, and says why. None where it has been deleted, or
    /// can't be found by a name. A take (`entry`, as Stop has it) carrying no tag, as on a disk
    /// that keeps none, has its stage's record name where it goes before it's moved, and
    /// isn't moved where that can't be written: until an index lists it, that record is all
    /// that knows it ([`Output::hand_off`]). So does one copied out to a file its tag didn't
    /// follow onto.
    pub fn publish(&mut self, to: &Path, entry: Option<&Recording>) -> Option<Made> {
        use std::os::unix::fs::MetadataExt;
        if self.held.file.metadata().ok()?.nlink() == 0 {
            return None;
        }
        let given = entry;
        let entry = entry.filter(|e| !matches!(self.held.tag(), Ok(Some(t)) if t.id == e.id));
        let stage = &self.stage;
        let note = |at: &Path, held: &Held| entry.map_or(Ok(()), |e| stage.keep_record(MOVED, &went(e, at, held)));
        let forget = || {
            if entry.is_some() {
                let _ = std::fs::remove_file(stage.dir.join(MOVED));
            }
        };
        let mut why = None;
        let at = match self.held.still_at(&self.staged) {
            true => match publish_after(&self.held, &self.staged, to, |at| note(at, &self.held)) {
                Ok(Put::Moved(at)) if self.held.still_at(&at) => {
                    self.noted = entry.is_some();
                    at
                }
                // Another file, put in the take's place in its stage as it went, moved instead:
                // back it goes, never over another file, and the take is read where it is now.
                Ok(Put::Moved(at)) => {
                    forget();
                    if rename_new(&at, &self.staged).is_err() {
                        why = Some(std::io::Error::other(format!("another file took its place as it moved, and is at {}", at.display())));
                    }
                    self.held.path_now().filter(|p| self.held.still_at(p))?
                }
                // Copied whole: the copy is the take from now on, and the stage's file goes,
                // while it's still the one the recorder made: only once the record names the
                // copy, by its own number, where there's one to keep. A copy that didn't take the
                // tag the stage's file carries (a share that takes a file's bytes but not its
                // tags) is known by that record too, as one on a disk that keeps none is: where
                // that can't be written either, the take stays in its stage, and plays there.
                Ok(Put::Copied(at, copy)) => {
                    let lost = given.filter(|e| entry.is_none() && !matches!(copy.tag(), Ok(Some(t)) if t.id == e.id));
                    let noted = match lost {
                        Some(e) => stage.keep_record(MOVED, &went(e, &at, &copy)),
                        None => note(&at, &copy),
                    };
                    match noted {
                        Ok(()) => {
                            let made = std::mem::replace(&mut self.held, copy);
                            if made.still_at(&self.staged) {
                                let _ = std::fs::remove_file(&self.staged);
                            }
                            self.noted = entry.is_some() || lost.is_some();
                            at
                        }
                        Err(e) => {
                            if copy.still_at(&at) {
                                let _ = std::fs::remove_file(&at);
                            }
                            forget();
                            why = Some(e);
                            self.staged.clone()
                        }
                    }
                }
                // Not moved: where it is, in its stage unless something else moved it meanwhile.
                Err(e) => {
                    forget();
                    why = Some(e);
                    match self.held.still_at(&self.staged) {
                        true => self.staged.clone(),
                        false => self.held.path_now().filter(|p| self.held.still_at(p)).unwrap_or_else(|| self.staged.clone()),
                    }
                }
            },
            false => self.held.path_now().filter(|p| self.held.still_at(p))?,
        };
        let now = self.held.file.metadata().ok()?;
        let staged = at.parent() == Some(self.stage.dir.as_path());
        let unmoved = staged.then(|| why.unwrap_or_else(|| std::io::Error::other("it was put back in its temporary folder")));
        Some(Made { path: at, file: now.ino(), disk: self.held.disk(), bytes: now.len(), unmoved })
    }

    /// [`tag`] for the file the recorder made, through the handle held since: onto that file and
    /// no other, and on a disk whose ID can't be read, by its number alone.
    pub fn tag(&self, take: &Recording) -> bool {
        self.held.retag(take, true)
    }

    /// `take`, moved out carrying no tag, with its stage kept, holding only the record of
    /// where it went: the record of the take as it started goes, so a launch that finds it knows
    /// Medio went after Stop, not while it recorded ([`Recovered::saved`]). None where publish
    /// noted nothing, as the take carries its tag: the stage goes with the output.
    pub fn hand_off(&mut self, take: &Recording) -> Option<Handoff> {
        if !self.noted || self.stage.dir.as_os_str().is_empty() {
            return None;
        }
        let _ = std::fs::remove_file(self.stage.dir.join(RECORD));
        Some(Handoff { id: take.id.clone(), stage: std::mem::take(&mut self.stage.dir), at: take.path.clone(), renaming: 0 })
    }

    /// Takes the entry written at the start ([`Output::mark`]) off the file: what a recorder that
    /// failed wrote isn't a take.
    pub fn untag(&self) {
        self.held.untag();
    }

    /// Whether the file plays, read where it is now. Reads the file: never on the main thread.
    pub fn plays(&self) -> bool {
        self.held.path_now().is_some_and(|p| self.held.still_at(&p) && medio_screen::playable(&p).is_some())
    }

    /// Deletes the take's file while it's still in its stage as the one the recorder made: a take
    /// with nothing in it. Nothing put in its place is touched; the file moved elsewhere since
    /// only loses its entry.
    pub fn delete(&self) {
        match self.held.still_at(&self.staged) {
            true => {
                let _ = std::fs::remove_file(&self.staged);
            }
            false => self.held.untag(),
        }
    }

    /// [`Output::delete`], then its stage, if that's empty: a take given up before anything was
    /// recorded.
    pub fn discard(self) {
        self.delete();
    }
}

/// Where [`publish_after`] put a take: moved there, or, on a disk without exclusive renames, copied
/// there whole, to a file of its own (held), while the one it came from stays where it was.
enum Put {
    Moved(PathBuf),
    Copied(PathBuf, Held),
}

/// Moves a file of Medio's own stage (`held`, at `from`) to `to`, or the next free name beside it,
/// as [`move_new`] does, with `before` done first for each name it tries, as it tries it: where
/// `before` fails, nothing is moved, and that's why. On a disk without exclusive renames (exFAT,
/// some shares), no move can be sure not to replace a file, so it's copied instead
/// ([`copy_new`]), into a file made only where nothing has the name.
fn publish_after(held: &Held, from: &Path, to: &Path, mut before: impl FnMut(&Path) -> std::io::Result<()>) -> std::io::Result<Put> {
    let mut copy = None;
    let at = move_by(from, to, |from, to| match before(to).and_then(|()| rename_new(from, to)) {
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => copy_new(held, to).map(|c| copy = Some(c)),
        done => done,
    })?;
    Ok(match copy {
        Some(copy) => Put::Copied(at, copy),
        None => Put::Moved(at),
    })
}

/// [`publish_after`]'s copy where a disk has no exclusive rename: a new file at `to`, made only if no
/// file has the name, written from `from`'s own handle through the new file's, then flushed to
/// the disk, with `from`'s tag. Where the copy fails, the part written is taken off again while
/// it's still the file made here. The copy, held, and only while `to` still names it once it's
/// whole: one moved or deleted as it was written (by a sync client, or in Finder) can't stand
/// for the take, so it fails, its tag taken off, and the file it came from stays.
fn copy_new(from: &Held, to: &Path) -> std::io::Result<Held> {
    use std::io::Write;
    use std::os::unix::fs::{FileExt, MetadataExt};
    let mut file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(to)?;
    let made = Held { meta: file.metadata()?, file: file.try_clone()? };
    let copied = (|| {
        let mut buf = vec![0u8; 1 << 20];
        let mut at = 0u64;
        loop {
            match from.file.read_at(&mut buf, at) {
                Ok(0) => break,
                Ok(n) => {
                    file.write_all(&buf[..n])?;
                    at += n as u64;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        if at != from.file.metadata()?.len() {
            return Err(std::io::Error::other("the copy came out short"));
        }
        file.sync_all()
    })();
    match copied {
        Ok(()) => {
            if let Ok(Some(tag)) = from.tag() {
                made.write_tag(&tag);
            }
            let now = made.file.metadata()?;
            if now.nlink() == 0 || !made.still_at(to) {
                made.untag();
                return Err(std::io::Error::other("the copy was moved or deleted as it was made"));
            }
            Ok(Held { meta: now, ..made })
        }
        Err(e) => {
            if made.still_at(to) {
                let _ = std::fs::remove_file(to);
            }
            Err(e)
        }
    }
}

/// Another file, put at a take's path as Medio moved the take's file, that went in its place and
/// couldn't be put back: where it is now, in full, and what macOS said as Medio tried. Its toast
/// names its folder; its tooltip and Help › Copy Last Error Details, this.
#[derive(Debug)]
pub struct Displaced {
    pub at: PathBuf,
    pub why: String,
}

/// Puts `at`, a file that moved in a take's place, back at `to`, never over another file: where
/// it stays, and why, where it can't go back.
fn put_back(at: &Path, to: &Path) -> Option<Displaced> {
    rename_new(at, to).err().map(|e| Displaced { at: at.to_path_buf(), why: e.to_string() })
}

/// Why Move Again didn't move a take out of its stage.
#[derive(Debug)]
pub enum Unmoved {
    /// Its file isn't in the stage as the take now (moved, deleted, replaced, or shut to Medio):
    /// why, as its row says it. There's nothing there to move. With where another file put in
    /// its place is, where Medio moved that one out and couldn't put it back.
    Lost(Gone, Option<Displaced>),
    /// It's there, as the take, but couldn't be moved out: why. It still plays from its stage.
    Stuck(std::io::Error),
}

/// Moves a take kept in its stage (its move out failed at Stop) out to the name it was meant to
/// have, or the next free name beside it, never over another file, as Stop would have: only
/// while the file there is still the take's. Then its stage goes, if that's empty. The take as
/// it is there, whether its tag was written through its file's handle, and, where it carries
/// none (a disk that keeps none), its stage, kept with the record of where it went, which was
/// written before it moved, until an index lists it there ([`Handoff`]): the index on disk
/// still lists it in its stage, and a launch's look can't find it by a tag. Its tag, or that
/// record, says it may not play until a check where it is now says it does ([`Handoff::note`],
/// [`tag`]), from before it moves: a launch before an index lists it never says it plays
/// unchecked, however far the move got.
pub fn move_out(take: &Recording) -> Result<(Recording, bool, Option<Handoff>), Unmoved> {
    use std::os::unix::fs::MetadataExt;
    let meant = meant_path(&take.path).ok_or_else(|| Unmoved::Stuck(std::io::Error::other("it isn’t in a temporary folder now")))?;
    let held = hold(take).map_err(|gone| Unmoved::Lost(gone, None))?;
    // Carrying its tag, the tag says it may not play before it moves, as it goes with the file:
    // where that can't be written, or it carries none, it's known by its stage's record of where
    // it goes, written before each move is tried. Not written, it isn't moved.
    let stage = take.path.parent().map(Path::to_path_buf).unwrap_or_default();
    let doubted = Recording { may_not_play: true, ..take.clone() };
    let tagged = matches!(held.tag(), Ok(Some(t)) if t.id == take.id) && held.write_tag(&doubted);
    let note = |at: &Path, held: &Held| if tagged { Ok(()) } else { keep_record(&stage, MOVED, &went(&doubted, at, held)) };
    // Not moved, it's as it was: its tag says what it said, or its record goes.
    let forget = |held: &Held| {
        if tagged {
            held.write_tag(take);
        } else {
            let _ = std::fs::remove_file(stage.join(MOVED));
        }
    };
    // Not moved: stuck there only while it's still there as the take. Gone from its stage as it
    // went (moved or deleted in Finder), it's away, and says so.
    let put = publish_after(&held, &take.path, &meant, |at| note(at, &held)).map_err(|e| {
        forget(&held);
        hold(take).err().map_or(Unmoved::Stuck(e), |gone| Unmoved::Lost(gone, None))
    })?;
    #[cfg(test)]
    if GOES.get() {
        return Err(Unmoved::Stuck(std::io::Error::other("Medio went as it moved")));
    }
    let (at, held) = match put {
        Put::Moved(at) if held.still_at(&at) => (at, held),
        // Another file, put in its place in its stage as it went, moved instead: back it goes,
        // and the take is said as it is now. Gone from its stage meanwhile, it's away; where the
        // other file couldn't go back, its words say where it is.
        Put::Moved(at) => {
            forget(&held);
            let back = put_back(&at, &take.path);
            return Err(match (hold(take), back) {
                (Err(gone), back) => Unmoved::Lost(gone, back),
                (Ok(_), None) => Unmoved::Stuck(std::io::Error::other("another file took its place as it moved")),
                (Ok(_), Some(_)) => Unmoved::Stuck(std::io::Error::other(format!("another file took its place as it moved, and is at {}", at.display()))),
            });
        }
        // Copied whole: the file it came from goes only once the record names the copy, by its
        // own number. Until then, the take is the one in its stage. A copy its tag didn't follow
        // onto (a share that takes a file's bytes but not its tags) is known by that record too.
        Put::Copied(at, copy) => {
            let lost = tagged && !matches!(copy.tag(), Ok(Some(t)) if t.id == take.id);
            let noted = if lost { keep_record(&stage, MOVED, &went(&doubted, &at, &copy)) } else { note(&at, &copy) };
            match noted {
                Ok(()) => {
                    if held.still_at(&take.path) {
                        let _ = std::fs::remove_file(&take.path);
                    }
                    (at, copy)
                }
                Err(e) => {
                    if copy.still_at(&at) {
                        let _ = std::fs::remove_file(&at);
                    }
                    forget(&held);
                    return Err(Unmoved::Stuck(e));
                }
            }
        }
    };
    let moved = Recording { path: at, file: Some(held.meta.ino()), disk: held.disk(), bytes: held.meta.len(), ..take.clone() };
    let tagged = held.write_tag(&Recording { may_not_play: true, ..moved.clone() });
    // Its tag written, it's found by that: the stage goes, if that's empty. Without, it stays with
    // the record of where the take went alone, as Stop leaves it.
    if tagged || !stage.join(MOVED).exists() {
        clear_stage(&stage);
        return Ok((moved, tagged, None));
    }
    let _ = std::fs::remove_file(stage.join(RECORD));
    let at = moved.path.clone();
    Ok((moved, false, Some(Handoff { id: take.id.clone(), stage, at, renaming: 0 })))
}

/// The file's number on its disk (its inode), which a move or a rename keeps.
#[cfg(test)]
fn file_id(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.ino())
}

/// The disk `path` is on, by what stays the same each time it's connected: its volume's UUID,
/// or a network share's address. Not its name, which another disk can have, nor its device
/// number, which changes as disks come and go. None where neither can be read.
pub fn disk_id(path: &Path) -> Option<String> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: an all-zero statfs is a valid value to fill; the path is NUL-terminated.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut fs) } != 0 {
        return None;
    }
    disk_of(&fs)
}

/// [`disk_id`] of the volume `fs` describes.
fn disk_of(fs: &libc::statfs) -> Option<String> {
    #[repr(C, packed)]
    struct Uuid {
        len: u32,
        uuid: [u8; 16],
    }
    // SAFETY: an all-zero attrlist asks for nothing until its fields are set.
    let mut list: libc::attrlist = unsafe { std::mem::zeroed() };
    list.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    list.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
    let mut got = Uuid { len: 0, uuid: [0; 16] };
    // SAFETY: the mount point is NUL-terminated within its array; the buffer is `got`'s size.
    let read = unsafe { libc::getattrlist(fs.f_mntonname.as_ptr(), (&raw mut list).cast(), (&raw mut got).cast(), std::mem::size_of::<Uuid>(), 0) } == 0;
    let uuid = got.uuid;
    if read && uuid != [0; 16] {
        return Some(uuid.iter().map(|b| format!("{b:02X}")).collect());
    }
    // SAFETY: as above, NUL-terminated within its array.
    let from = unsafe { std::ffi::CStr::from_ptr(fs.f_mntfromname.as_ptr()) }.to_string_lossy().into_owned();
    (!from.is_empty() && !from.starts_with("/dev/")).then(|| format!("share:{from}"))
}

/// A file opened to read: what's checked of it (its kind, its tag, its size, its number and its
/// disk) and the tag written to it are all that one file's, whatever is put at its path
/// meanwhile. Opened to read, so a file Medio may see but not read (a permission or an access
/// list that denies reading) is told apart before it's played. Not waited on: a pipe or a device
/// put at a take's path opens at once, and isn't a file.
struct Held {
    file: std::fs::File,
    meta: std::fs::Metadata,
}

impl Held {
    fn open(path: &Path) -> std::io::Result<Held> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
        let meta = file.metadata()?;
        Ok(Held { file, meta })
    }

    /// [`tag_of`], read through the handle.
    fn tag(&self) -> std::io::Result<Option<Recording>> {
        use std::os::fd::AsRawFd;
        let fd = self.file.as_raw_fd();
        // SAFETY: the handle is open for the call; the buffer is the size given.
        tag_read(|buf, len| unsafe { libc::fgetxattr(fd, TAG.as_ptr(), buf, len, 0, 0) })
    }

    /// [`disk_id`] of the disk the file is on.
    fn disk(&self) -> Option<String> {
        use std::os::fd::AsRawFd;
        // SAFETY: an all-zero statfs is a valid value to fill, through the handle open for the call.
        let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
        (unsafe { libc::fstatfs(self.file.as_raw_fd(), &mut fs) } == 0).then(|| disk_of(&fs)).flatten()
    }

    /// Writes `take`'s entry onto the file, through the handle.
    fn write_tag(&self, take: &Recording) -> bool {
        use std::os::fd::AsRawFd;
        #[cfg(test)]
        if SHARE.get() {
            return false;
        }
        let fd = self.file.as_raw_fd();
        // SAFETY: the handle is open for the call; the value is a plain buffer of its length.
        serde_json::to_vec(take).is_ok_and(|json| unsafe { libc::fsetxattr(fd, TAG.as_ptr(), json.as_ptr().cast(), json.len(), 0, 0) } == 0)
    }

    /// Takes the file's tag off, through the handle: a file that can't be played isn't listed as
    /// a take.
    fn untag(&self) {
        use std::os::fd::AsRawFd;
        // SAFETY: the handle is open for the call; the name is NUL-terminated.
        unsafe { libc::fremovexattr(self.file.as_raw_fd(), TAG.as_ptr(), 0) };
    }

    /// [`tag`]: `take`'s entry written only where this file is the take's: its number, on its
    /// disk, and its tag or none. On a disk whose ID can't be read, its number and its tag, or
    /// (`new`) its number alone.
    fn retag(&self, take: &Recording, new: bool) -> bool {
        use std::os::unix::fs::MetadataExt;
        let tag = self.tag();
        let mine = matches!(&tag, Ok(Some(t)) if t.id == take.id);
        // A disk without an ID: its number alone, for a file just made or one carrying the tag.
        let disk = match (&take.disk, self.disk()) {
            (Some(was), Some(is)) => *was == is,
            (None, None) => new || mine,
            _ => false,
        };
        let ours = mine || matches!(tag, Ok(None));
        take.file == Some(self.meta.ino()) && disk && ours && self.meta.is_file() && self.write_tag(take)
    }

    /// Where the file is now, by its handle: wherever it has been moved or renamed since.
    fn path_now(&self) -> Option<PathBuf> {
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStringExt;
        let mut buf = vec![0u8; libc::PATH_MAX as usize];
        // SAFETY: F_GETPATH writes at most PATH_MAX bytes, ending in a NUL, into a buffer that
        // size, through the handle open for the call.
        if unsafe { libc::fcntl(self.file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
            return None;
        }
        buf.truncate(buf.iter().position(|&b| b == 0)?);
        Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
    }

    /// Whether `path` still names this file: nothing put in its place since it was opened.
    fn still_at(&self, path: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).is_ok_and(|m| (m.dev(), m.ino()) == (self.meta.dev(), self.meta.ino()))
    }

    /// [`read_take`] of this file.
    fn is_take(&self, take: &Recording) -> Result<Option<bool>, Gone> {
        use std::os::unix::fs::MetadataExt;
        let m = &self.meta;
        if !m.is_file() {
            return Ok(Some(false));
        }
        match self.tag() {
            Ok(Some(t)) => return Ok(Some(t.id == take.id)),
            // Its tag couldn't be read for another reason: it can't be told, by its number or not.
            Err(e) => return denied(&e).map_or(Ok(None), Err),
            Ok(None) => {}
        }
        if m.len() != take.bytes || take.file.is_some_and(|file| file != m.ino()) {
            return Ok(Some(false));
        }
        Ok(match (take.file, &take.disk, self.disk()) {
            (Some(_), Some(disk), Some(now)) => Some(*disk == now),
            _ => None,
        })
    }
}

/// Whether the file at `path` is `take`. By the tag it carries, which names its take; on a disk
/// that keeps no tags, by its size (Medio never changes a take's file) and its number on its
/// disk, which a move or a rename keeps and a copy doesn't, on the take's own disk by that
/// disk's ID, as numbers repeat across disks. `None` for a file at the take's size with nothing
/// that proves it: a take with no number or disk kept, or a disk whose ID can't be read. When
/// the file was made proves nothing, as another file made then may be the same size. A file
/// that can't be read to tell isn't taken as the take's.
#[cfg(test)]
fn is_take(take: &Recording, path: &Path) -> Option<bool> {
    read_take(take, path).unwrap_or(None)
}

/// [`is_take`], with `Err` where Medio isn't allowed to read the file, its folder or its tag to
/// tell (which says why): not a file that's gone, nor another file. Opened to read, so a file
/// whose media can't be read is that too, though its details can.
#[cfg(test)]
fn read_take(take: &Recording, path: &Path) -> Result<Option<bool>, Gone> {
    match Held::open(path) {
        Ok(held) => held.is_take(take),
        Err(e) => denied(&e).map_or(Ok(Some(false)), Err),
    }
}

/// Why Medio may not read a file, from the error reading it: macOS's privacy settings, which say
/// EPERM, else the file's or its folder's permissions (EACCES). None for any other error.
fn denied(e: &std::io::Error) -> Option<Gone> {
    (e.kind() == std::io::ErrorKind::PermissionDenied).then(|| if e.raw_os_error() == Some(libc::EPERM) { Gone::Blocked } else { Gone::Unread })
}

/// Whether `path` is `take`'s file by another way to it (a folder's alias or link, the same share
/// mounted twice): the same file on the same disk now, or its number on the disk it was kept on.
#[cfg(test)]
pub fn same_file(take: &Recording, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Some(chosen) = Chosen::read(path) else { return false };
    std::fs::metadata(&take.path).is_ok_and(|m| (m.dev(), m.ino()) == (chosen.dev, chosen.file)) || kept_claim(take, &chosen).is_some()
}

/// A file chosen as a take's, read once: its path, the disk it's on and its number there, and
/// that disk's ID. Which other take may hold it is told from this, not by reading it again.
#[derive(Debug, Clone)]
pub struct Chosen {
    pub path: PathBuf,
    pub dev: u64,
    pub file: u64,
    pub disk: Option<String>,
}

impl Chosen {
    /// None where it can't be read: whose it is, is then told by its path alone.
    pub fn read(path: &Path) -> Option<Chosen> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok()?;
        Some(Chosen { path: path.to_owned(), dev: m.dev(), file: m.ino(), disk: disk_id(path) })
    }
}

/// How another take holds a file chosen for one, by what the index keeps of it, without reading
/// its disk: at its path (`true`), or by the number its file had on the disk it was kept on.
/// One whose disk isn't responding holds it so too: nothing says its file is elsewhere now.
/// A take whose file is away another way holds nothing.
pub fn kept_claim(other: &Recording, chosen: &Chosen) -> Option<bool> {
    if !other.gone.is_none_or(|g| g == Gone::Quiet) {
        return None;
    }
    if other.path == chosen.path {
        return Some(true);
    }
    (other.file == Some(chosen.file) && other.disk.is_some() && other.disk == chosen.disk).then_some(false)
}

/// When the file was made, in seconds since 1970, where its disk keeps it.
fn born(m: &std::fs::Metadata) -> Option<i64> {
    m.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)
}

/// What a chosen file was when it was chosen: its disk, its number there, its size and when it
/// last changed. A file put in its place since, or changed, has another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    disk: u64,
    file: u64,
    bytes: u64,
    changed: (i64, i64),
}

impl Stamp {
    /// A stand-in for the demo's files, which aren't on disk.
    pub fn demo() -> Stamp {
        Stamp { disk: 0, file: 0, bytes: 0, changed: (0, 0) }
    }

    fn of(m: &std::fs::Metadata) -> Stamp {
        use std::os::unix::fs::MetadataExt;
        Stamp { disk: m.dev(), file: m.ino(), bytes: m.len(), changed: (m.mtime(), m.mtime_nsec()) }
    }
}

/// The take's file as [`check`] found it: its number and its disk then, read from the file it
/// checked, not from whatever its path names after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub file: u64,
    pub disk: Option<String>,
}

/// Where `take`'s file is: at its path, or why not. A take that's not there is never acted on,
/// so whatever is in its place now is left alone. Checked through one handle; a file put at its
/// path while it was checked can't be told, and is looked at again on the next check.
pub fn check(take: &Recording) -> Result<Seen, Gone> {
    use std::os::unix::fs::MetadataExt;
    hold(take).map(|held| Seen { file: held.meta.ino(), disk: held.disk() })
}

/// [`check`], with the take's file held open: what's done to it next is checked against the
/// file that was checked, not whatever its path names by then.
fn hold(take: &Recording) -> Result<Held, Gone> {
    let path = take.path.as_path();
    let held = Held::open(path);
    let is = match &held {
        Ok(held) => held.is_take(take),
        Err(e) => denied(e).map_or(Ok(Some(false)), Err),
    };
    match is {
        Ok(Some(true)) => match held {
            Ok(held) if held.still_at(path) => Ok(held),
            _ => Err(Gone::Unsure),
        },
        Err(denied) => Err(denied),
        Ok(Some(false)) if path.exists() => Err(Gone::Replaced),
        Ok(None) => Err(Gone::Unsure),
        // Nothing there: a disk that isn't mounted, else a file moved or deleted.
        Ok(Some(false)) => match volume(path) {
            Some(disk) if !Path::new("/Volumes").join(&disk).exists() => Err(Gone::Offline),
            _ => Err(Gone::Missing),
        },
    }
}

/// What the file the user picked as a take's turned out to be.
#[derive(Debug)]
pub enum Located {
    /// The take's file, by its tag, or by its size with its number on the take's disk: tagged
    /// now, so it's found by itself from here on, if its disk takes the tag (the `bool`).
    Found(Recording, bool),
    /// A file the take's size with nothing else that proves it: the take there, only if the user
    /// says it is, and only while it's still the file chosen. Not tagged until then. `near` when
    /// it was made within ten minutes of the take's start, which the question says.
    Unproven { take: Recording, stamp: Stamp, near: bool },
}

/// Why a file the user picked isn't used as a take's.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// It's another file: another take's, or not the take's size.
    Other(String),
    /// It couldn't be read to tell. The right file, perhaps, once it can be.
    Unread(String),
    /// The user's word for it can't be kept: its disk takes no tag and can't be told apart from
    /// others, so nothing would find it again, and the take would be away once more.
    Unkept,
    /// The look was put by before the file was marked (another file chosen since): nothing to
    /// say, and the file is as it was found.
    Dropped,
}

/// The file the user picked as `take`'s, checked as [`check`] checks a take at its own path: one
/// that carries another take's tag isn't it, nor one of another size (Medio never changes a
/// take's file). Its number on its disk proves it only on the disk the take was last on, known by
/// that disk's ID, not its name, as numbers repeat across disks and names too; a date proves
/// nothing, as another take made near it may be the same size. One whose attributes can't be
/// read can't be told. Opened to read, and checked and tagged through that one handle, as
/// [`approved`] is: a file Medio can't read isn't found, and one put at the path while it was
/// checked is refused, never tagged.
#[cfg(test)]
pub fn located(take: &Recording, path: &Path) -> Result<Located, Refused> {
    located_if(take, path, &|| true)
}

/// [`located`], marking the file only while `wanted` says the look still is: one put by as it
/// went (another file chosen since) leaves the file as it found it.
pub fn located_if(take: &Recording, path: &Path, wanted: &dyn Fn() -> bool) -> Result<Located, Refused> {
    use std::os::unix::fs::MetadataExt;
    // In Medio's words, not the system's with its error number.
    let held = Held::open(path).map_err(|e| Refused::Unread(match (e.kind(), denied(&e)) {
        (std::io::ErrorKind::NotFound, _) => "That file isn’t there now.".to_owned(),
        (_, Some(why)) => unread_chosen(why, path),
        _ => "Medio couldn’t read that file.".to_owned(),
    }))?;
    let m = &held.meta;
    if !m.is_file() {
        return Err(Refused::Other("That isn’t a file.".to_owned()));
    }
    let disk = held.disk();
    let there = Recording { path: path.to_owned(), file: Some(m.ino()), disk: disk.clone(), gone: None, ..take.clone() };
    // It keeps the take's tag if it had it, whether or not the new one could be written.
    let found = |r: Recording, had: bool| {
        if !wanted() {
            return Err(Refused::Dropped);
        }
        let tagged = held.write_tag(&r) || had;
        if !held.still_at(path) {
            return Err(Refused::Unread(CHANGED_CHECKING.to_owned()));
        }
        Ok(Located::Found(r, tagged))
    };
    match held.tag() {
        Ok(Some(t)) if t.id != take.id => Err(Refused::Other(format!("That’s another recording, “{}”.", t.title))),
        Ok(Some(_)) => found(there, true),
        Err(_) => Err(Refused::Unread("Medio couldn’t read that file’s details. Check its permissions in Finder’s Get Info.".to_owned())),
        Ok(None) if m.len() != take.bytes => Err(Refused::Other("It’s a different size, so it’s another file.".to_owned())),
        Ok(None) if take.file == Some(m.ino()) && take.disk.is_some() && take.disk == disk => found(there, false),
        Ok(None) => {
            let near = born(&m).is_some_and(|b| (b - take.created).abs() <= 600);
            Ok(Located::Unproven { take: there, stamp: Stamp::of(&m), near })
        }
    }
}

/// The file the user says is `take`'s, as it was when chosen (`stamp`), checked again now: still
/// that file, unchanged, and carrying no other take's tag. Tagged if its disk keeps tags; where
/// it doesn't, its number and its disk's ID, kept in the index, find it from here on; with
/// neither, it's refused, as it would be lost again. Opened once, to read, and checked, read and
/// tagged through that one handle, so a file put at its path meanwhile is never the one tagged.
/// With whether it carries the tag now.
#[cfg(test)]
pub fn approved(take: &Recording, path: &Path, chosen: &Stamp) -> Result<(Recording, bool), Refused> {
    approved_if(take, path, chosen, &|| true)
}

/// [`approved`], marking the file only while `wanted` says the look still is, as [`located_if`].
pub fn approved_if(take: &Recording, path: &Path, chosen: &Stamp, wanted: &dyn Fn() -> bool) -> Result<(Recording, bool), Refused> {
    let changed = || Refused::Unread("That file changed after you chose it. Choose the recording’s file again.".to_owned());
    let held = Held::open(path).map_err(|e| denied(&e).map_or_else(changed, |why| Refused::Unread(unread_chosen(why, path))))?;
    if Stamp::of(&held.meta) != *chosen {
        return Err(changed());
    }
    match held.tag() {
        Ok(Some(t)) if t.id != take.id => return Err(Refused::Other(format!("That’s another recording, “{}”.", t.title))),
        Err(_) => return Err(Refused::Unread("Medio couldn’t read that file’s details. Check its permissions in Finder’s Get Info.".to_owned())),
        _ => {}
    }
    let r = Recording { path: path.to_owned(), file: Some(chosen.file), disk: held.disk(), gone: None, ..take.clone() };
    if !wanted() {
        return Err(Refused::Dropped);
    }
    let tagged = held.write_tag(&r);
    if !tagged && r.disk.is_none() {
        return Err(Refused::Unkept);
    }
    if !held.still_at(path) {
        return Err(Refused::Unread(CHANGED_CHECKING.to_owned()));
    }
    Ok((r, tagged))
}

/// A chosen file Medio isn't allowed to open, or to read: by its permissions, or by macOS's
/// privacy settings, by the switch there that lets it.
fn unread_chosen(why: Gone, path: &Path) -> String {
    match (why, privacy_switch(path).map(whole)) {
        (Gone::Blocked, Some(switch)) => format!("macOS doesn’t let Medio open files in that folder. In {FILES_WAY}, turn on {switch} under Medio."),
        (Gone::Blocked, None) => format!("macOS doesn’t let Medio open files in that folder. Give Medio access in {FILES_WAY}."),
        _ => "Medio isn’t allowed to read that file. Check its permissions in Finder’s Get Info.".to_owned(),
    }
}

/// A chosen file another was put in place of while it was checked.
const CHANGED_CHECKING: &str = "The file changed while Medio was checking it. Choose the recording’s file again.";

/// The entry a file carries, if Medio recorded it.
#[cfg(test)]
fn read_tag(path: &Path) -> Option<Recording> {
    tag_of(path).ok().flatten()
}

/// The entry a file carries: none for a file Medio didn't make, an error where the file's
/// attributes couldn't be read to tell. By path, for the tests: Medio reads it through a handle.
#[cfg(test)]
fn tag_of(path: &Path) -> std::io::Result<Option<Recording>> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(std::io::Error::other)?;
    // SAFETY: the path is NUL-terminated and outlives the call; the buffer is the size given.
    tag_read(|buf, len| unsafe { libc::getxattr(c.as_ptr(), TAG.as_ptr(), buf, len, 0, 0) })
}

/// A file's entry through `get`, which reads the tag into a buffer of a length, by path or by handle.
fn tag_read(get: impl Fn(*mut std::ffi::c_void, usize) -> isize) -> std::io::Result<Option<Recording>> {
    // No tag, or a disk that keeps none: not a take by its tag.
    let none = |e: std::io::Error| if matches!(e.raw_os_error(), Some(libc::ENOATTR | libc::ENOTSUP)) { Ok(None) } else { Err(e) };
    // A null buffer asks only for the size.
    let size = get(std::ptr::null_mut(), 0);
    if size < 0 {
        return none(std::io::Error::last_os_error());
    }
    let mut buf = vec![0u8; size as usize];
    // The buffer holds `size` bytes, the size just asked for.
    let read = get(buf.as_mut_ptr().cast(), buf.len());
    if read < 0 {
        return none(std::io::Error::last_os_error());
    }
    buf.truncate(read as usize);
    // A tag that isn't a take's entry is another app's, under Medio's name: not a take.
    Ok(serde_json::from_slice(&buf).ok())
}

/// Writes the index atomically, and says where an unreadable index it first set aside is kept.
/// Runs off the UI thread.
pub fn save(recordings: &[Recording], removed: &[String]) -> std::io::Result<Option<PathBuf>> {
    save_to(&index_path(), recordings, removed)
}

/// [`save`] before this launch has read the index ([`load`]), as a quit that can't wait for it
/// must: what the index lists is kept, and the takes it keeps out, with `recordings` over its
/// rows by id. An index that can't be read isn't written over.
pub fn save_over(recordings: &[Recording], removed: &[String]) -> std::io::Result<Option<PathBuf>> {
    save_over_to(&index_path(), recordings, removed)
}

fn save_over_to(path: &Path, recordings: &[Recording], removed: &[String]) -> std::io::Result<Option<PathBuf>> {
    let (mut all, mut out) = (recordings.to_vec(), removed.to_vec());
    match std::fs::read(path) {
        Ok(bytes) => {
            let unkept = |e: serde_json::Error| std::io::Error::new(std::io::ErrorKind::InvalidData, Unkept(std::io::Error::other(e)));
            let index = serde_json::from_slice::<Index>(&bytes).map_err(unkept)?;
            all.extend(index.recordings.into_iter().filter(|r| !recordings.iter().any(|x| x.id == r.id)));
            out.extend(index.removed.into_iter().filter(|id| !removed.contains(id)));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(std::io::Error::new(e.kind(), Unkept(e))),
    }
    all.sort_by_key(|r| std::cmp::Reverse(r.created));
    save_to(path, &all, &out)
}

fn save_to(path: &Path, recordings: &[Recording], removed: &[String]) -> std::io::Result<Option<PathBuf>> {
    let path = path.to_owned();
    // An unreadable index is kept before anything takes its place; while it can't be, nothing does.
    let kept = match STUCK.load(std::sync::atomic::Ordering::Acquire) {
        false => None,
        true => match set_aside(&path) {
            Ok(kept) => Some(kept),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(std::io::Error::new(e.kind(), Unkept(e))),
        },
    };
    STUCK.store(false, std::sync::atomic::Ordering::Release);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let index = Index { version: 1, recordings: recordings.to_vec(), removed: removed.to_vec() };
    let json = serde_json::to_vec_pretty(&index).map_err(std::io::Error::other)?;
    // Each write gets its own temporary file, so the writer thread and a save on quit can't
    // write into the same one; whichever renames last wins, whole.
    static WRITES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{n}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(tmp, path)?;
    Ok(kept)
}

/// A file name that doesn't exist yet in `dir`. A name never starts with a dot, which would hide
/// the file: a title ".Interview" makes "Interview.m4a". One with nothing else is "Recording".
pub fn fresh_path(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    let clean: String = stem.chars().map(|c| if matches!(c, '/' | ':' | '\0') { '-' } else { c }).collect();
    let clean = match clean.trim_start_matches(['.', ' ']) {
        "" => "Recording",
        rest => rest,
    };
    let mut path = dir.join(format!("{clean}.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{clean} {n}.{extension}"));
        n += 1;
    }
    path
}

/// Moves a recording's file to the Trash, where Finder's Put Back works.
#[cfg(target_os = "macos")]
/// Moves the file to the Trash and says where it went, so Undo can bring it back.
pub fn trash(path: &Path) -> Result<Option<PathBuf>, String> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let mut landed: Option<Retained<NSURL>> = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut landed))
        .map_err(|e| e.localizedDescription().to_string())?;
    Ok(landed.and_then(|u| u.path()).map(|p| PathBuf::from(p.to_string())))
}

#[cfg(not(target_os = "macos"))]
pub fn trash(path: &Path) -> Result<Option<PathBuf>, String> {
    std::fs::remove_file(path).map(|()| None).map_err(|e| e.to_string())
}

/// Why a take's file wasn't moved to the Trash or renamed.
#[derive(Debug)]
pub enum Kept<E> {
    /// It isn't at its path now (why): nothing was done.
    Gone(Gone),
    /// The move itself failed: why.
    Failed(E),
    /// Another file was put at its path as it was moved: that file has its own place back, or,
    /// where it couldn't get it, is where the move left it. The take's file wasn't moved.
    Changed(Option<Displaced>),
}

/// Moves `take`'s own file to the Trash: held open from its check to the move, so the file that
/// went is known to be the one checked. Where it isn't (another put at the path meanwhile), that
/// file is put back, never over another. Where it landed, so Undo can bring it back.
pub fn trash_take(take: &Recording) -> Result<Option<PathBuf>, Kept<String>> {
    let held = hold(take).map_err(Kept::Gone)?;
    match trash(&take.path).map_err(Kept::Failed)? {
        Some(at) if !held.still_at(&at) => Err(Kept::Changed(put_back(&at, &take.path))),
        landed => Ok(landed),
    }
}

/// Renames `take`'s own file to `to`, or the next free name beside it, checked as
/// [`trash_take`] checks: a file put at its path meanwhile gets its own name back. Its new path.
pub fn rename_take(take: &Recording, to: &Path) -> Result<PathBuf, Kept<std::io::Error>> {
    let held = hold(take).map_err(Kept::Gone)?;
    let new = move_new(&take.path, to).map_err(Kept::Failed)?;
    if held.still_at(&new) {
        return Ok(new);
    }
    Err(Kept::Changed(put_back(&new, &take.path)))
}

/// Rename's work on the take's file, off the UI thread, as its disk may be slow to answer:
/// checked to be there as the take, renamed to `to` or the next free name beside it
/// ([`rename_take`]), then its entry written onto it with its title, so a lost index finds it
/// renamed. One kept in its stage has its stage's record named so too ([`RECORD`]), first: a
/// launch after a crash finds it by that on a disk that keeps no tags, by its number whichever
/// name it has then ([`recover_stages`]). Where the record can't be written, the file keeps its
/// name. One moved out carrying no tag that no index lists yet has the record of where it went,
/// in its stage (`handed`, its [`Handoff`]'s, reserved for the rename), named so the same way,
/// and the handoff waits for an index that lists it at the new name. One that carries no tag of
/// its own and has neither (an index listing its old name retired its handoff) is given a
/// record first: a stage made for it beside it, holding only that record, which names it at the
/// new name by its number, with a handoff of its own. A Medio that goes before an index lists the
/// new name finds it by that, under either name; where none can be made, the file keeps its
/// name. Its new path, whether its tag was written and that handoff; or why it kept its name,
/// with, where another file was put at its path as it went, why its row says it isn't there now.
pub fn rename_file(take: &Recording, to: &Path, handed: Option<&Path>) -> Result<(PathBuf, bool, Option<Handoff>), (Kept<std::io::Error>, Option<Gone>)> {
    use std::os::unix::fs::MetadataExt;
    let held = hold(take).map_err(|gone| (Kept::Gone(gone), None))?;
    // The stage stays as it is, whatever happens here: it holds the take, or the record of where
    // it went. That record keeps what proves the file is the take: its number, disk and size.
    let staged = meant_path(&take.path).and(take.path.parent()).map(|dir| (dir.to_owned(), RECORD, None));
    let went = |stage: &Path| -> Option<Recording> { std::fs::read(stage.join(MOVED)).ok().and_then(|json| serde_json::from_slice(&json).ok()) };
    let handed_off = handed.map(|dir| (dir.to_owned(), MOVED, went(dir)));
    let mine = matches!(held.tag(), Ok(Some(t)) if t.id == take.id);
    let mut journal = None;
    let stage = match staged.or(handed_off) {
        None if !mine => {
            let dir = take.path.parent().unwrap_or(Path::new("/"));
            let made = Stage::make(dir).map_err(|e| (Kept::Failed(e), None))?.keep();
            let proof = Recording { file: Some(held.meta.ino()), disk: held.disk(), bytes: held.meta.len(), ..take.clone() };
            journal = Some(Handoff { id: take.id.clone(), stage: made.clone(), at: take.path.clone(), renaming: 0 });
            Some((made, MOVED, Some(proof)))
        }
        stage => stage,
    };
    drop(held);
    let note = |at: &Path| stage.as_ref().map_or(Ok(()), |(dir, name, went)| {
        let proof = went.as_ref().unwrap_or(take);
        keep_record(dir, name, &Recording { path: at.to_owned(), file: proof.file, disk: proof.disk.clone(), bytes: proof.bytes, ..take.clone() })
    });
    // Its stage's record not given the new name, the file keeps its name, and says why.
    let done = note(to).map_err(Kept::Failed).and_then(|()| {
        let done = rename_take(take, to);
        // Landed beside the name asked for, the record has the name it landed at; kept its
        // name, the record has that again.
        let _ = match &done {
            Ok(new) if new != to => note(new),
            Ok(_) => Ok(()),
            Err(_) => note(&take.path),
        };
        done
    });
    match done {
        Ok(new) => {
            if let Some(h) = journal.as_mut() {
                h.at = new.clone();
            }
            let renamed = Recording { path: new.clone(), ..take.clone() };
            Ok((new, tag(&renamed), journal))
        }
        // It kept its name, which the index lists already: the stage made for it goes.
        Err(e) => {
            journal.into_iter().for_each(Handoff::retire);
            match e {
                Kept::Changed(stray) => Err((Kept::Changed(stray), check(take).err())),
                e => Err((e, None)),
            }
        }
    }
}

/// Why Undo left a file alone: the one in the Trash where the take went isn't the take (the
/// Trash was emptied, and another file sent there took the name).
#[derive(Debug)]
pub struct NotTheTake;

impl std::fmt::Display for NotTheTake {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("the file in the Trash under the recording’s name isn’t the recording")
    }
}

impl std::error::Error for NotTheTake {}

/// Why Undo put nothing back: the file in the Trash changed as it was moved, so the file that
/// moved wasn't the take. It went back into the Trash, or, where it couldn't, stays where the
/// move left it.
#[derive(Debug)]
pub struct TrashChanged(pub Option<Displaced>);

impl std::fmt::Display for TrashChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("the file in the Trash changed as Medio moved it")?;
        match &self.0 {
            Some(d) => write!(f, "; the file that moved is at {}, as {}", d.at.display(), d.why),
            None => Ok(()),
        }
    }
}

impl std::error::Error for TrashChanged {}

/// Where a take put back from the Trash is, and its number and disk there: read through the
/// handle it was checked through, so they're the take's, whatever is put at its path since.
#[derive(Debug)]
pub struct Back {
    pub at: PathBuf,
    pub file: u64,
    pub disk: Option<String>,
}

/// Puts a trashed file back where it was, or beside a file that has taken its name since, as
/// Finder's Keep Both does, and says where it landed. Never over another file, and only the
/// take: the file in the Trash must be it (its tag, or its size, number and date, say so),
/// checked through a handle held to the move, so the file that moves is the one checked. A take
/// Finder put back already is back, if the file there is that take: another file with its
/// name, or one that can't be told apart, is left alone.
pub fn untrash(take: &Recording, from: &Path) -> std::io::Result<Back> {
    use std::os::unix::fs::MetadataExt;
    let to = take.path.as_path();
    let found = |held: &Held, at: &Path| Back { at: at.to_owned(), file: held.meta.ino(), disk: held.disk() };
    let back = || {
        let (held, is) = match Held::open(to) {
            Ok(held) => {
                let is = held.is_take(take).unwrap_or(None);
                (Some(held), is)
            }
            Err(e) => (None, denied(&e).map_or(Some(false), |_| None)),
        };
        match (held, is) {
            (Some(held), Some(true)) => Ok(found(&held, to)),
            (_, Some(false)) => Err(std::io::Error::new(std::io::ErrorKind::NotFound, "another file has the recording’s name")),
            _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a file with the recording’s name carries nothing to tell it by")),
        }
    };
    let not_it = || back().map_err(|_| std::io::Error::other(NotTheTake));
    if !from.exists() && to.exists() {
        return back();
    }
    let held = match Held::open(from) {
        Ok(held) => held,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(e),
        // Another file in the Trash under its name, or one that can't be read to tell: the take
        // may be back already, by Finder.
        Err(_) => return not_it(),
    };
    if !matches!(held.is_take(take), Ok(Some(true))) {
        return not_it();
    }
    let at = move_new(from, to)?;
    if held.still_at(&at) {
        return Ok(found(&held, &at));
    }
    // Another file took the take's place in the Trash as it moved: back where it was, never
    // over another file.
    Err(std::io::Error::other(TrashChanged(put_back(&at, from))))
}

/// Moves `from` to `to`, or to the next free name beside it if a file has that name: never over
/// another file. A file that takes the name between the look and the move is found by the move,
/// and the next free name is tried. Where it landed.
pub fn move_new(from: &Path, to: &Path) -> std::io::Result<PathBuf> {
    move_by(from, to, rename_new)
}

/// [`move_new`] by `mv`, a move that fails with AlreadyExists where `to` has a file.
fn move_by(from: &Path, to: &Path, mut mv: impl FnMut(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<PathBuf> {
    let (dir, stem, ext) = (to.parent(), to.file_stem().and_then(|s| s.to_str()), to.extension().and_then(|e| e.to_str()));
    let mut at = to.to_owned();
    for _ in 0..100 {
        match mv(from, &at) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => match (dir, stem, ext) {
                (Some(dir), Some(stem), Some(ext)) => at = fresh_path(dir, stem, ext),
                _ => return Err(e),
            },
            done => return done.map(|()| at),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One index's stuck flag (`STUCK`) is the process's: a test that saves an index holds this,
    /// so another's save can't clear the flag between its load and its save.
    static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A test's file given `r`'s tag as it is, as Medio's own tagged it, whatever its number.
    fn put_tag(r: &Recording) {
        assert!(Held::open(&r.path).unwrap().write_tag(r));
    }

    #[test]
    fn a_sound_is_offered_only_what_makes_it_smaller() {
        use medio_screen::{Shrink, Sound};
        let song = |format: &str, rate: f64, audio: serde_json::Value, bytes_per_second: f64| -> Recording {
            let path = format!("/tmp/Song.{}", if format == "wav" { "wav" } else { "m4a" });
            let json = serde_json::json!({"id":"s","title":"Song","path":path,"source":"Music","created":7,"seconds":200.0,"bytes":(bytes_per_second * 200.0) as u64,"format":format,"sample_rate":rate,"audio":audio});
            serde_json::from_value(json).unwrap()
        };
        let lossless = |rate| Shrink { sound: Some(Sound::Lossless), rate, ..Shrink::default() };
        let aac = |kbps| Shrink { sound: Some(Sound::Aac(kbps)), ..Shrink::default() };

        // WAV at 96 kHz: Apple Lossless, as it is or at 48 kHz, and AAC at every rate.
        let wav = song("wav", 96_000.0, serde_json::json!({"format":"wav","depth":"bits24"}), 96_000.0 * 2.0 * 3.0);
        assert_eq!(wav.sound_shrinks(), [lossless(None), lossless(Some(48_000)), aac(320), aac(256), aac(192), aac(128)]);
        // Lossless keeps its rate and depth; AAC is at most 48 kHz, AAC's highest.
        let (a, rate) = wav.sound_shrunk(lossless(None)).unwrap();
        assert_eq!((a.format, a.file_depth(), rate), (Format::Alac, Some(medio_tap::Depth::Bits24), 96_000.0));
        let (a, rate) = wav.sound_shrunk(aac(256)).unwrap();
        assert_eq!((a.format, a.kbps, a.rate, rate), (Format::Aac, 256, Some(48_000), 48_000.0));
        assert_eq!(wav.sound_shrunk(Shrink::default()), None);
        // About its room for 100 s: as it is, by its file; AAC by its rate; Lossless from WAV as the
        // recorder estimates it; and at half the rate, half of that.
        assert_eq!(wav.sound_bytes(Shrink::default(), 100.0).round(), 57_600_000.0);
        assert_eq!(wav.sound_bytes(aac(256), 100.0).round(), 3_200_000.0);
        assert_eq!(wav.sound_bytes(lossless(None), 100.0).round(), 31_680_000.0);
        assert_eq!(wav.sound_bytes(lossless(Some(48_000)), 100.0).round(), 15_840_000.0);
        // Written again, it's listed as it is now.
        let mut made = wav.clone();
        made.shrink_sound(aac(320));
        assert_eq!((made.format, made.sample_rate, made.format_line().as_str()), (Format::Aac, 48_000.0, "AAC · 320 kbps"));

        // 32-bit float WAV: Apple Lossless at 24 bits, as Lossless records it.
        let float = song("wav", 48_000.0, serde_json::json!({"format":"wav","depth":"float32"}), 48_000.0 * 2.0 * 4.0);
        assert_eq!(float.sound_shrinks()[0], lossless(None));
        let mut made = float.clone();
        made.shrink_sound(lossless(None));
        assert_eq!(made.format_line(), "Lossless · 24-bit");

        // Apple Lossless: AAC, and at 48 kHz only from faster, by its own file's room.
        let alac = song("alac", 48_000.0, serde_json::json!({"format":"alac","depth":"bits24"}), 150_000.0);
        assert_eq!(alac.sound_shrinks(), [aac(320), aac(256), aac(192), aac(128)]);
        let fast = song("alac", 96_000.0, serde_json::json!({"format":"alac","depth":"bits24"}), 300_000.0);
        assert_eq!(fast.sound_shrinks()[0], lossless(Some(48_000)));
        assert_eq!(fast.sound_bytes(lossless(Some(48_000)), 100.0).round(), 15_000_000.0);

        // AAC: only lower rates, and nothing under its lowest. Mono at half the bits.
        let aac256 = song("aac", 48_000.0, serde_json::json!({"format":"aac","kbps":256}), 32_000.0);
        assert_eq!(aac256.sound_shrinks(), [aac(192), aac(128)]);
        assert!(song("aac", 48_000.0, serde_json::json!({"format":"aac","kbps":128}), 16_000.0).sound_shrinks().is_empty());
        let mono = song("aac", 48_000.0, serde_json::json!({"format":"aac","kbps":256,"channels":"mono"}), 16_000.0);
        assert_eq!(mono.sound_bytes(aac(192), 100.0).round(), 1_200_000.0);

        // A movie is made smaller by its picture.
        let movie = Recording { video: Some(Video { codec: Codec::H264, width: 1920, height: 1080, fps: 30, sound: true, dropped: 0, sound_gaps: 0, sounds: None }), ..wav.clone() };
        assert!(movie.sound_shrinks().is_empty());
        assert_eq!(movie.sound_shrunk(aac(256)), None);
    }

    #[test]
    fn a_new_recording_is_the_file_the_recorder_made() {
        let dir = std::env::temp_dir().join(format!("medio-made-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let names = || {
            let mut n: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            n.sort();
            n
        };
        // Another file has the take's name already: the take is written in a stage of its own,
        // never over it.
        let path = dir.join("Take.m4a");
        std::fs::write(&path, b"another!").unwrap();
        let stage = Stage::make(&dir).unwrap();
        let staged = stage.file(&path);
        assert_ne!(staged.parent(), Some(dir.as_path()));
        std::fs::write(&staged, b"recorded").unwrap();
        let mut output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        assert_eq!(output.bytes(), Some(8));
        // A stage whose Medio is still running is left alone.
        assert!(recover_stages(&dir).is_empty());
        // Finished: moved out beside the file with its name, which stays as it was.
        let made = output.publish(&path, None).unwrap();
        assert_eq!((made.path.clone(), made.bytes), (dir.join("Take 2.m4a"), 8));
        assert_eq!(std::fs::read(&path).unwrap(), b"another!");
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"made","title":"Take","path":made.path,"source":"Entire Mac","created":7,"seconds":1.0,"bytes":made.bytes,"format":"aac","sample_rate":48000.0})).unwrap();
        let take = Recording { file: Some(made.file), disk: made.disk.clone(), ..take };
        assert!(output.tag(&take));
        assert_eq!(read_tag(&made.path).map(|t| t.id), Some("made".to_owned()));
        assert!(read_tag(&path).is_none());
        // Its stage goes with it.
        drop(output);
        assert_eq!(names(), ["Take 2.m4a", "Take.m4a"]);
        // Moved out of its stage in Finder before it's finished: found where it went, and left there.
        let second = dir.join("Second.m4a");
        let stage = Stage::make(&dir).unwrap();
        let staged = stage.file(&second);
        std::fs::write(&staged, b"second").unwrap();
        let mut output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        let moved = dir.join("Moved.m4a");
        std::fs::rename(&staged, &moved).unwrap();
        assert_eq!(output.publish(&second, None).unwrap().path.file_name(), moved.file_name());
        // Deleted: nothing to list.
        std::fs::remove_file(&moved).unwrap();
        assert!(output.publish(&second, None).is_none());
        drop(output);
        // Given up: its file and its stage go, and nothing else.
        let stage = Stage::make(&dir).unwrap();
        let staged = stage.file(&path);
        std::fs::write(&staged, b"given up").unwrap();
        stage.hold(&staged).map_err(|(_, e)| e).unwrap().discard();
        assert_eq!(names(), ["Take 2.m4a", "Take.m4a"]);
        // A file put in the stage that isn't the take stays, and so does its stage; and one put
        // in the take's place is never deleted as the take.
        let stage = Stage::make(&dir).unwrap();
        let (staged, stray) = (stage.file(&path), stage.file(&dir.join("Stray.m4a")));
        let held_in = staged.parent().unwrap().to_owned();
        std::fs::write(&staged, b"given up").unwrap();
        let output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        std::fs::write(&stray, b"stray").unwrap();
        std::fs::rename(&staged, held_in.join("Elsewhere.m4a")).unwrap();
        std::fs::write(&staged, b"in its place").unwrap();
        output.discard();
        assert_eq!(std::fs::read(&staged).unwrap(), b"in its place");
        assert_eq!(std::fs::read(&stray).unwrap(), b"stray");
        assert!(held_in.join("Elsewhere.m4a").exists());
        // A take that never started: the recorder's file goes, and nothing else in its stage.
        let stage = Stage { dir: held_in.clone() };
        std::fs::remove_file(held_in.join("Elsewhere.m4a")).unwrap();
        stage.discard(&staged);
        assert!(!staged.exists() && stray.exists() && held_in.exists());
        std::fs::remove_dir_all(&held_in).unwrap();
        assert_eq!(names(), ["Take 2.m4a", "Take.m4a"]);
        // A stage whose Medio is gone: its take, known by the entry written on it as it started,
        // moved out to its name, never over another file, once it's found to play. One that
        // doesn't play is named so, and loses its tag. A file there without an entry isn't a
        // take Medio made, and stays where it is.
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let left = dir.join(format!("{STAGE}{} abcdef", gone.id()));
        std::fs::create_dir(&left).unwrap();
        std::fs::write(left.join("Take.m4a"), b"left").unwrap();
        put_tag(&Recording { path: left.join("Take.m4a"), ..take.clone() });
        let plays = dir.join(format!("{STAGE}{} ghijkl", gone.id()));
        std::fs::create_dir(&plays).unwrap();
        std::fs::write(plays.join("Take.wav"), wav(0.5)).unwrap();
        put_tag(&Recording { id: "plays".into(), path: plays.join("Take.wav"), ..take.clone() });
        // What Finder and a disk without tags make beside a take is neither a take nor kept: a
        // tag's "._" file goes with the file it's beside, and the one beside .DS_Store with it.
        std::fs::write(plays.join(".DS_Store"), b"finder").unwrap();
        std::fs::write(plays.join("._.DS_Store"), [0x00, 0x05, 0x16, 0x07, 0x00, 0x02, 0x00, 0x00]).unwrap();
        let stray = dir.join(format!("{STAGE}{} mnopqr", gone.id()));
        std::fs::create_dir(&stray).unwrap();
        std::fs::write(stray.join("Stray.wav"), wav(0.5)).unwrap();
        let mut back = recover_stages(&dir);
        back.sort_by(|a, b| a.to.cmp(&b.to));
        let back: Vec<(PathBuf, Option<f64>)> = back.into_iter().map(|m| (m.to, m.seconds.map(|s| (s * 10.0).round()))).collect();
        assert_eq!(back, [(dir.join("Take (incomplete).m4a"), None), (dir.join("Take.wav"), Some(5.0))]);
        assert!(read_tag(&dir.join("Take (incomplete).m4a")).is_none());
        assert!(!left.exists() && !plays.exists());
        assert_eq!(std::fs::read(stray.join("Stray.wav")).unwrap(), wav(0.5));
        std::fs::remove_dir_all(&stray).unwrap();
        assert_eq!(names(), ["Take (incomplete).m4a", "Take 2.m4a", "Take.m4a", "Take.wav"]);
        // Where it can't be moved out to its name, it stays in its stage, saying why, and plays
        // from there. Move Again takes it out to the name it was meant to have, and its stage goes.
        let stage = Stage::make(&dir).unwrap();
        let third = dir.join("Third.m4a");
        let staged = stage.file(&third);
        std::fs::write(&staged, b"third").unwrap();
        let mut output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        let made = output.publish(&dir.join("gone/Third.m4a"), None).unwrap();
        assert_eq!(made.path, staged);
        assert_eq!(made.unmoved.map(|e| e.kind()), Some(std::io::ErrorKind::NotFound));
        assert_eq!(meant_path(&made.path), Some(third.clone()));
        let kept = Recording { id: "third".into(), path: made.path.clone(), bytes: made.bytes, file: Some(made.file), disk: made.disk.clone(), ..take.clone() };
        assert!(output.tag(&kept));
        drop(output);
        assert!(staged.exists());
        std::fs::write(staged.with_file_name(".DS_Store"), b"finder").unwrap();
        // Medio gone as it moved, before its tag was written where it went: the tag that went with
        // it says it may not play, as no check where it is said it does.
        GOES.set(true);
        let went = move_out(&kept);
        GOES.set(false);
        assert!(matches!(went, Err(Unmoved::Stuck(_))));
        assert_eq!(read_tag(&third).map(|t| (t.id, t.may_not_play)), Some(("third".to_owned(), true)));
        std::fs::rename(&third, &staged).unwrap();
        put_tag(&kept);
        // Where it can't be moved, it's as it was: its tag says what it said.
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            let stuck = move_out(&kept);
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(matches!(stuck, Err(Unmoved::Stuck(_))));
        }
        assert_eq!(read_tag(&staged).map(|t| t.may_not_play), Some(false));
        let (moved, tagged, _) = move_out(&kept).unwrap();
        assert!(tagged);
        assert_eq!(moved.path, third);
        assert_eq!(std::fs::read(&third).unwrap(), b"third");
        assert!(!staged.parent().unwrap().exists());
        assert_eq!(read_tag(&third).map(|t| t.path), Some(third.clone()));
        // Not again: it isn't in a stage now.
        assert!(matches!(move_out(&moved), Err(Unmoved::Stuck(_))));
        // Its file deleted from the stage since: nothing there to move, which says it's missing,
        // so the Library can offer Locate… rather than Move Again.
        let stage = Stage::make(&dir).unwrap();
        let fourth = stage.file(&dir.join("Fourth.m4a"));
        std::fs::write(&fourth, b"fourth").unwrap();
        let lost = Recording { id: "fourth".into(), path: fourth.clone(), file: file_id(&fourth), ..take.clone() };
        std::fs::remove_file(&fourth).unwrap();
        assert!(matches!(move_out(&lost), Err(Unmoved::Lost(Gone::Missing, None))));
        drop(stage);
        assert!(!fourth.parent().unwrap().exists());
        // Where a disk has no exclusive rename: copied whole to a new file at a free name, from
        // the take's own handle, with its tag, and never onto a name that's taken.
        let loose = dir.join("loose.m4a");
        std::fs::write(&loose, b"loose").unwrap();
        put_tag(&Recording { path: loose.clone(), ..take.clone() });
        let held = Held::open(&loose).unwrap();
        assert_eq!(copy_new(&held, &path).err().map(|e| e.kind()), Some(std::io::ErrorKind::AlreadyExists));
        assert_eq!(std::fs::read(&path).unwrap(), b"another!");
        let copied = dir.join("Copied.m4a");
        let copy = copy_new(&held, &copied).unwrap();
        assert_eq!(std::fs::read(&copied).unwrap(), b"loose");
        assert!(copy.still_at(&copied) && !held.still_at(&copied) && loose.exists());
        assert_eq!(read_tag(&copied).map(|t| t.id), Some(take.id.clone()));
        // A move over a taken name: never over it.
        assert_eq!(rename_new(&copied, &path).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"another!");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A WAV file of `seconds` of silence, 8 kHz mono, 16-bit: one that plays.
    fn wav(seconds: f64) -> Vec<u8> {
        let data = (8000.0 * seconds) as u32 * 2;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + data).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(8000u32.to_le_bytes());
        b.extend(16000u32.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(data.to_le_bytes());
        b.resize(b.len() + data as usize, 0);
        b
    }

    #[test]
    fn a_take_kept_in_its_stage_follows_it_out_at_launch() {
        let root = std::env::temp_dir().join(format!("medio-staged-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let entry = |id: &str, path: &Path, seconds: f64| -> Recording {
            let take: Recording = serde_json::from_value(serde_json::json!({"id":id,"title":id,"path":path,"source":"Entire Mac","created":id.parse::<i64>().unwrap(),"seconds":seconds,"bytes":std::fs::metadata(path).unwrap().len(),"format":"aac","sample_rate":8000.0})).unwrap();
            Recording { file: file_id(path), ..take }
        };
        // Listed in its stage, as Stop couldn't move it out.
        let left = dir.join(format!("{STAGE}{} mnopqr", gone.id()));
        std::fs::create_dir_all(&left).unwrap();
        let staged = left.join("Kept.wav");
        std::fs::write(&staged, wav(0.5)).unwrap();
        let kept = entry("7", &staged, 0.5);
        put_tag(&kept);
        // Never listed: its Medio crashed with the entry written at its start, which has no length.
        let crashed = dir.join(format!("{STAGE}{} stuvwx", gone.id()));
        std::fs::create_dir(&crashed).unwrap();
        std::fs::write(crashed.join("Crashed.wav"), wav(1.0)).unwrap();
        put_tag(&entry("8", &crashed.join("Crashed.wav"), 0.0));
        let index = support.join("library.json");
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![kept.clone()], removed: Vec::new() }).unwrap()).unwrap();
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        // The listed one follows its file out, and the index wants writing again.
        let back = loaded.recordings.iter().find(|r| r.id == "7").unwrap();
        assert_eq!(back.path, dir.join("Kept.wav"));
        assert!(back.gone.is_none() && loaded.renumbered);
        // The crashed one is listed with its length as it plays, and told of as recovered.
        let found = loaded.recordings.iter().find(|r| r.id == "8").unwrap();
        assert_eq!((found.path.clone(), (found.seconds * 10.0).round()), (dir.join("Crashed.wav"), 10.0));
        assert_eq!(loaded.unfinished.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), [Some("8".to_owned())]);
        assert!(loaded.recovered.is_empty());
        assert!(!left.exists() && !crashed.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_that_doesnt_answer_in_time_is_read_once_it_does() {
        let root = std::env::temp_dir().join(format!("medio-quiet-{}", std::process::id()));
        let (here, share, support) = (root.join("Recordings"), root.join("Share"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        for dir in [&here, &share, &support] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let entry = |id: &str, path: &Path| -> Recording {
            std::fs::write(path, wav(0.5)).unwrap();
            let take: Recording = serde_json::from_value(serde_json::json!({"id":id,"title":id,"path":path,"source":"Entire Mac","created":id.parse::<i64>().unwrap(),"seconds":0.5,"bytes":std::fs::metadata(path).unwrap().len(),"format":"wav","sample_rate":8000.0})).unwrap();
            let take = Recording { file: file_id(path), ..take };
            put_tag(&take);
            take
        };
        let (near, far) = (entry("31", &here.join("Near.wav")), entry("32", &share.join("Far.wav")));
        // On the share, and not in the index: found at a launch it answers.
        entry("33", &share.join("Unlisted.wav"));
        // A stage a Medio left there as it crashed: moved out at a launch it answers.
        let left = share.join(format!("{STAGE}{} abcdef", gone.id()));
        std::fs::create_dir(&left).unwrap();
        entry("34", &left.join("Left.wav"));
        let index = support.join("library.json");
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![near.clone(), far.clone()], removed: Vec::new() }).unwrap()).unwrap();
        // The share answers nothing till it's let go, as one gone quiet doesn't; then it's slow.
        let hold = |at: bool| -> (std::sync::mpsc::Sender<()>, Holding) {
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let (wait, share) = (std::sync::Mutex::new(wait), share.clone());
            (go, Arc::new(move |dir: &Path, answered| if dir == share && answered == at { let _ = wait.lock().unwrap().recv(); }))
        };
        let folders = [here.clone(), share.clone()];
        let (go, held) = hold(false);
        let (mut first, mut late) = (None, Vec::new());
        load_in(&index, &folders, std::time::Duration::from_millis(200), held, |loaded| {
            // Shown without it: nothing on it is touched till it answers.
            assert!(left.join("Left.wav").exists());
            first = Some(loaded);
            go.send(()).unwrap();
        }, |part| late.push(part));
        let loaded = first.unwrap();
        let listed: Vec<_> = loaded.recordings.iter().map(|r| (r.id.as_str(), r.path.clone(), r.gone)).collect();
        assert_eq!(listed, [("32", far.path.clone(), Some(Gone::Quiet)), ("31", near.path.clone(), None)]);
        assert!(loaded.unfinished.is_empty() && loaded.recovered.is_empty());
        assert_eq!(loaded.deferred, [share.clone()]);
        // Read once it answers: its listed take in its place, the one the index lacks found, and
        // the one left in a stage moved out, said as that, not as added back.
        let [part] = &late[..] else { panic!("the share read late, once") };
        assert_eq!(part.folder, share);
        assert_eq!(part.listed.iter().map(|(was, r)| (was.clone(), r.id.as_str(), r.gone)).collect::<Vec<_>>(), [(far.path.clone(), "32", None)]);
        let mut found: Vec<_> = part.found.iter().map(|r| r.id.as_str()).collect();
        found.sort();
        assert_eq!(found, ["33", "34"]);
        assert_eq!(part.recovered, ["33"]);
        assert_eq!(part.unfinished.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), [Some("34".to_owned())]);
        assert!(!left.exists());
        // Answering but slow, its takes are listed as the index has them, not as not responding.
        let (go, held) = hold(true);
        let mut first = None;
        load_in(&index, &folders, std::time::Duration::from_millis(200), held, |loaded| {
            first = Some(loaded);
            go.send(()).unwrap();
        }, |_| {});
        let loaded = first.unwrap();
        assert!(loaded.recordings.iter().all(|r| r.gone.is_none()));
        assert_eq!(loaded.deferred, [share.clone()]);
        // Answering in time, it's read as any other.
        let again = load_from(&index, &folders);
        let mut ids: Vec<_> = again.recordings.iter().filter(|r| r.gone.is_none()).map(|r| r.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["31", "32", "33", "34"]);
        assert!(again.deferred.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_copy_found_while_its_share_is_quiet_is_offered_not_listed() {
        let root = std::env::temp_dir().join(format!("medio-copy-{}", std::process::id()));
        let (here, share, support) = (root.join("Recordings"), root.join("Share"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        for dir in [&here, &share, &support] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let tagged = |take: &Recording, path: &Path| {
            std::fs::write(path, wav(0.5)).unwrap();
            put_tag(&Recording { path: path.to_owned(), file: file_id(path), ..take.clone() });
        };
        let far: Recording = serde_json::from_value(serde_json::json!({"id":"41","title":"Far","path":share.join("Far.wav"),"source":"Entire Mac","created":41,"seconds":0.5,"bytes":0,"format":"wav","sample_rate":8000.0})).unwrap();
        tagged(&far, &far.path);
        let far = Recording { file: file_id(&far.path), bytes: std::fs::metadata(&far.path).unwrap().len(), ..far };
        // The same take, by its tag, in the recordings folder too.
        let copy = here.join("Far copy.wav");
        tagged(&far, &copy);
        let index = support.join("library.json");
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![far.clone()], removed: Vec::new() }).unwrap()).unwrap();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (wait, quiet) = (std::sync::Mutex::new(wait), share.clone());
        let held: Holding = Arc::new(move |dir: &Path, answered| if dir == quiet && !answered { let _ = wait.lock().unwrap().recv(); });
        let (mut first, mut late) = (None, Vec::new());
        load_in(&index, &[here.clone(), share.clone()], std::time::Duration::from_millis(200), held, |loaded| {
            first = Some(loaded);
            go.send(()).unwrap();
        }, |part| late.push(part));
        // Shown with the share quiet: its row stays where the index has it, and the copy is
        // offered, not listed in its place.
        let loaded = first.unwrap();
        assert_eq!(loaded.recordings.iter().map(|r| (r.id.as_str(), r.path.clone(), r.gone)).collect::<Vec<_>>(), [("41", far.path.clone(), Some(Gone::Quiet))]);
        assert_eq!(loaded.copies.iter().map(|r| (r.id.as_str(), r.path.clone())).collect::<Vec<_>>(), [("41", copy.clone())]);
        // The share read, with the take in its place: no copy is offered any more, and none found.
        let [part] = &late[..] else { panic!("the share read late, once") };
        assert!(part.copies.is_empty() && part.found.is_empty());
        assert_eq!(part.listed.iter().map(|(_, r)| (r.id.as_str(), r.gone)).collect::<Vec<_>>(), [("41", None)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_take_without_its_tag_is_known_by_its_stages_record() {
        let root = std::env::temp_dir().join(format!("medio-record-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let draft = |id: &str, name: &str| -> Recording {
            serde_json::from_value(serde_json::json!({"id":id,"title":id,"path":dir.join(name),"source":"Entire Mac","created":id.parse::<i64>().unwrap(),"seconds":0.0,"bytes":0,"format":"wav","sample_rate":8000.0})).unwrap()
        };
        let stage_at = |tail: &str| {
            let at = dir.join(format!("{STAGE}{} {tail}", gone.id()));
            std::fs::create_dir_all(&at).unwrap();
            Stage { dir: at }
        };
        // Its tag gone, as on a disk that keeps none: its stage's record, written as the stage was
        // made and again with its number once the file was, names it.
        let stage = stage_at("abcdef");
        let taken = draft("21", "Untagged.wav");
        assert!(stage.note(&taken));
        let staged = stage.file(&taken.path);
        std::fs::write(&staged, wav(1.0)).unwrap();
        let output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        assert!(output.mark(&taken));
        output.untag();
        drop(output);
        assert!(read_tag(&staged).is_none() && staged.exists());
        // Its Medio crashed as it started: the record has no number yet, and names the stage's
        // one file.
        let early = stage_at("ghijkl");
        let first = draft("22", "Early.wav");
        assert!(early.note(&first));
        std::fs::write(early.file(&first.path), wav(0.5)).unwrap();
        drop(early);
        // A file the record doesn't name isn't the take, and stays.
        let other = stage_at("mnopqr");
        assert!(other.note(&draft("23", "Named.wav")));
        let stray = other.file(&dir.join("Stray.wav"));
        std::fs::write(&stray, wav(0.5)).unwrap();
        drop(other);
        let index = support.join("library.json");
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        let listed = |id: &str| loaded.recordings.iter().find(|r| r.id == id).map(|r| (r.path.clone(), (r.seconds * 10.0).round(), r.file.is_some()));
        assert_eq!(listed("21"), Some((dir.join("Untagged.wav"), 10.0, true)));
        assert_eq!(listed("22"), Some((dir.join("Early.wav"), 5.0, true)));
        assert_eq!(listed("23"), None);
        let mut ids: Vec<Option<String>> = loaded.unfinished.iter().map(|m| m.id.clone()).collect();
        ids.sort();
        assert_eq!(ids, [Some("21".to_owned()), Some("22".to_owned())]);
        assert!(loaded.recovered.is_empty());
        // Their stages hold only a record of where each went, kept until an index lists it; the
        // one holding another file stays as it was.
        for stage in [staged.parent().unwrap().to_owned(), dir.join(format!("{STAGE}{} ghijkl", gone.id()))] {
            let names: Vec<std::ffi::OsString> = std::fs::read_dir(&stage).unwrap().flatten().map(|e| e.file_name()).collect();
            assert!(names.contains(&MOVED.into()) && names.iter().all(|n| litter(&stage, n)), "{names:?}");
        }
        assert!(stray.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_recovery_is_never_lost_or_taken_for_another_file() {
        let root = std::env::temp_dir().join(format!("medio-handoff-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let draft = |id: &str, name: &str| -> Recording {
            serde_json::from_value(serde_json::json!({"id":id,"title":id,"path":dir.join(name),"source":"Entire Mac","created":id.parse::<i64>().unwrap(),"seconds":0.0,"bytes":0,"format":"wav","sample_rate":8000.0})).unwrap()
        };
        let stage_at = |tail: &str| {
            let at = dir.join(format!("{STAGE}{} {tail}", gone.id()));
            std::fs::create_dir_all(&at).unwrap();
            Stage { dir: at }
        };
        // Its take started and marked, carrying no tag after, as on a disk that keeps none.
        let started = |stage: Stage, take: &Recording| {
            let staged = stage.file(&take.path);
            std::fs::write(&staged, wav(1.0)).unwrap();
            let output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
            assert!(output.mark(take));
            output.untag();
            staged
        };
        // A title that starts with a dot never names a hidden file.
        assert_eq!(fresh_path(&dir, ".Interview", "wav").file_name().unwrap(), "Interview.wav");
        assert_eq!(fresh_path(&dir, ". .", "wav").file_name().unwrap(), "Recording.wav");
        assert_eq!(shown_name(std::ffi::OsStr::new(".wav")), "Recording.wav");
        assert!(litter(&dir, std::ffi::OsStr::new(".Medio take (moved)")) && !litter(&dir, std::ffi::OsStr::new(".Interview.wav")));
        // One an older Medio named so in its stage is still the take, and comes out shown.
        let staged = started(stage_at("abcdef"), &draft("31", ".Interview.wav"));
        assert!(staged.exists());
        // So is one named "._", as a disk names where it keeps a tag: it's no AppleDouble file, and
        // the stage's record names it. The tag of a file beside it, where a disk keeps one, is
        // litter, and goes with the stage once the take is out.
        let doubled = started(stage_at("stuvwx"), &draft("33", "._Interview.wav"));
        let tag_of = doubled.with_file_name(format!("._{}", RECORD));
        std::fs::write(&tag_of, [0x00, 0x05, 0x16, 0x07, 0x00, 0x02, 0x00, 0x00]).unwrap();
        let stage_dir = doubled.parent().unwrap().to_owned();
        assert!(!litter(&stage_dir, doubled.file_name().unwrap()) && litter(&stage_dir, tag_of.file_name().unwrap()));
        assert!(!litter(&stage_dir, std::ffi::OsStr::new("._Elsewhere.wav")));
        // A file with the take's name but not its number, put in its place: never the take.
        let staged = started(stage_at("ghijkl"), &draft("32", "Swapped.wav"));
        std::fs::remove_file(&staged).unwrap();
        std::fs::write(&staged, wav(0.5)).unwrap();
        let index = support.join("library.json");
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        let listed = |l: &Loaded, id: &str| l.recordings.iter().find(|r| r.id == id).map(|r| r.path.clone());
        assert_eq!(listed(&loaded, "31"), Some(dir.join("Interview.wav")));
        assert_eq!(listed(&loaded, "33"), Some(dir.join("_Interview.wav")));
        assert_eq!(listed(&loaded, "32"), None);
        let unsure: Vec<&Recovered> = loaded.unfinished.iter().filter(|m| m.unsure).collect();
        assert!(matches!(unsure.as_slice(), [m] if m.to == dir.join("Swapped.wav") && m.id.is_none() && m.to.exists()));
        // The take carrying no tag keeps its stage, with where it went, until an index lists it:
        // a launch that ends before its write lands lists it again from that.
        let handoff = dir.join(format!("{STAGE}{} abcdef", gone.id()));
        assert!(handoff.join(MOVED).exists());
        Held::open(&dir.join("Interview.wav")).unwrap().untag();
        let again = load_from(&index, std::slice::from_ref(&dir));
        assert_eq!(listed(&again, "31"), Some(dir.join("Interview.wav")));
        assert!(again.unfinished.iter().any(|m| m.id.as_deref() == Some("31")));
        // Once an index lists it there, the stage goes, and it isn't said again.
        let json = serde_json::to_vec(&Index { version: 1, recordings: again.recordings.clone(), removed: Vec::new() }).unwrap();
        std::fs::write(&index, json).unwrap();
        Held::open(&dir.join("Interview.wav")).unwrap().untag();
        let last = load_from(&index, std::slice::from_ref(&dir));
        assert_eq!(listed(&last, "31"), Some(dir.join("Interview.wav")));
        assert!(last.unfinished.is_empty() && !handoff.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_handoff_is_written_before_its_move_and_kept_while_it_cant_be_read() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let root = std::env::temp_dir().join(format!("medio-intent-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let draft = |id: &str, name: &str| -> Recording {
            serde_json::from_value(serde_json::json!({"id":id,"title":id,"path":dir.join(name),"source":"Entire Mac","created":id.parse::<i64>().unwrap(),"seconds":0.0,"bytes":0,"format":"wav","sample_rate":8000.0})).unwrap()
        };
        // Its take started and marked, carrying no tag after, as on a disk that keeps none.
        let started = |tail: &str, take: &Recording| {
            let at = dir.join(format!("{STAGE}{} {tail}", gone.id()));
            std::fs::create_dir_all(&at).unwrap();
            let stage = Stage { dir: at };
            let staged = stage.file(&take.path);
            std::fs::write(&staged, wav(1.0)).unwrap();
            let output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
            assert!(output.mark(take));
            output.untag();
            staged
        };
        // A launch that ended as it moved its take out: the record of where it was going is
        // written, the take is still in its stage, and the next launch moves it out.
        let first = draft("41", "Intent.wav");
        let staged = started("abcdef", &first);
        let stage = Stage { dir: staged.parent().unwrap().to_owned() };
        let going = Recording { path: dir.join("Intent.wav"), file: Some(std::fs::metadata(&staged).unwrap().ino()), seconds: 1.0, ..first.clone() };
        assert!(stage.keep_record(MOVED, &going).is_ok());
        let stage = stage.keep();
        // One whose record names where it went, which can't be read now.
        let shut = draft("42", "Shut.wav");
        started("ghijkl", &shut);
        let index = support.join("library.json");
        let listed = |l: &Loaded, id: &str| l.recordings.iter().find(|r| r.id == id).map(|r| r.path.clone());
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        assert_eq!(listed(&loaded, "41"), Some(dir.join("Intent.wav")));
        assert_eq!(listed(&loaded, "42"), Some(dir.join("Shut.wav")));
        assert!(dir.join("Intent.wav").exists() && !staged.exists() && stage.join(MOVED).exists());
        // Its index never landed, and its file is shut to Medio: listed as the record has it,
        // and the record stays, for a launch that can read it.
        let to = dir.join("Shut.wav");
        Held::open(&to).unwrap().untag();
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o000)).unwrap();
        let again = load_from(&index, std::slice::from_ref(&dir));
        assert_eq!(listed(&again, "42"), Some(to.clone()));
        assert!(again.recordings.iter().any(|r| r.id == "42" && r.gone.is_some()));
        let handoff = dir.join(format!("{STAGE}{} ghijkl", gone.id()));
        assert!(handoff.join(MOVED).exists());
        // Once an index lists it there, its record goes; it plays again once it can be read.
        let json = serde_json::to_vec(&Index { version: 1, recordings: again.recordings.clone(), removed: Vec::new() }).unwrap();
        std::fs::write(&index, json).unwrap();
        let last = load_from(&index, std::slice::from_ref(&dir));
        assert!(!handoff.exists() && listed(&last, "42") == Some(to.clone()));
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o644)).unwrap();
        let read = load_from(&index, std::slice::from_ref(&dir));
        assert!(read.recordings.iter().any(|r| r.id == "42" && r.gone.is_none()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stop_and_move_again_keep_a_take_without_its_tag_known_until_an_index_lists_it() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let root = std::env::temp_dir().join(format!("medio-stopped-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let draft = |id: &str, name: &str| -> Recording {
            serde_json::from_value(serde_json::json!({"id":id,"title":id,"path":dir.join(name),"source":"Entire Mac","created":id.parse::<i64>().unwrap(),"seconds":1.0,"bytes":0,"format":"wav","sample_rate":8000.0})).unwrap()
        };
        let names = |d: &Path| -> Vec<std::ffi::OsString> { std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name()).collect() };
        let listed = |l: &Loaded, id: &str| l.recordings.iter().find(|r| r.id == id).map(|r| r.path.clone());
        // Stop, on a disk that keeps no tags: the take carries none as it's finished, so its
        // stage's record names where it goes before it moves, and the stage stays, holding only
        // that, once its own tag can't be written either.
        let take = draft("51", "Stopped.wav");
        let stage = Stage::make(&dir).unwrap();
        let staged = stage.file(&take.path);
        std::fs::write(&staged, wav(1.0)).unwrap();
        let mut output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        assert!(output.mark(&take));
        output.untag();
        let made = output.publish(&take.path, Some(&take)).unwrap();
        assert!(made.path == take.path && made.unmoved.is_none());
        let handoff = output.hand_off(&take).unwrap();
        drop(output);
        let kept = staged.parent().unwrap().to_owned();
        assert_eq!(names(&kept), [std::ffi::OsString::from(MOVED)]);
        // An index that doesn't list it isn't its last word; one that lists it where it went is.
        let row = Recording { file: Some(made.file), disk: made.disk.clone(), bytes: made.bytes, ..take.clone() };
        assert!(!handoff.listed(&[], &[]) && handoff.listed(std::slice::from_ref(&row), &[]));
        // Medio went before its index was written: the next launch lists it from the record, as
        // saved, not as cut off while it recorded.
        let crashed = dir.join(format!("{STAGE}{} stoppd", gone.id()));
        std::fs::rename(&kept, &crashed).unwrap();
        let index = support.join("library.json");
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        assert_eq!(listed(&loaded, "51"), Some(take.path.clone()));
        assert!(matches!(loaded.unfinished.as_slice(), [m] if m.id.as_deref() == Some("51") && m.saved));
        // Once an index lists it there, the stage goes, and it isn't said again.
        let json = serde_json::to_vec(&Index { version: 1, recordings: loaded.recordings.clone(), removed: Vec::new() }).unwrap();
        std::fs::write(&index, json).unwrap();
        Held::open(&take.path).unwrap().untag();
        let last = load_from(&index, std::slice::from_ref(&dir));
        assert!(last.unfinished.is_empty() && !crashed.exists() && listed(&last, "51") == Some(take.path.clone()));
        // Move Again, on such a disk: the take kept in its stage, listed there, whose tag can't be
        // written once it's out (its file shut to writing). Its stage stays with the record of
        // where it went, which an index still listing it in its stage doesn't retire.
        let stuck = dir.join(format!("{STAGE}{} mnopqr", gone.id()));
        std::fs::create_dir_all(&stuck).unwrap();
        let staged = stuck.join("Stuck.wav");
        std::fs::write(&staged, wav(1.0)).unwrap();
        let meta = std::fs::metadata(&staged).unwrap();
        let take = Recording { path: staged.clone(), file: Some(meta.ino()), disk: disk_id(&staged), bytes: meta.len(), ..draft("52", "Stuck.wav") };
        assert!(keep_record(&stuck, RECORD, &take).is_ok());
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o444)).unwrap();
        let (moved, tagged, handoff) = move_out(&take).unwrap();
        assert!(moved.path == dir.join("Stuck.wav") && !tagged);
        let handoff = handoff.unwrap();
        assert_eq!(names(&stuck), [std::ffi::OsString::from(MOVED)]);
        assert!(!handoff.listed(std::slice::from_ref(&take), &[]) && handoff.listed(std::slice::from_ref(&moved), &[]));
        handoff.retire();
        assert!(!stuck.exists() && moved.path.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_staged_rename_notes_the_new_name_first_and_keeps_the_old_where_it_cant() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let root = std::env::temp_dir().join(format!("medio-renamed-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        // A take kept in its stage, on a disk that keeps no tags (its file shut to writing).
        let stage = dir.join(format!("{STAGE}{} renamd", gone.id()));
        std::fs::create_dir_all(&stage).unwrap();
        let staged = stage.join("Old.wav");
        std::fs::write(&staged, wav(1.0)).unwrap();
        let meta = std::fs::metadata(&staged).unwrap();
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"61","title":"Old","path":staged,"source":"Entire Mac","created":61,"seconds":1.0,"bytes":meta.len(),"format":"wav","sample_rate":8000.0,"file":meta.ino()})).unwrap();
        let take = Recording { disk: disk_id(&staged), ..take };
        assert!(keep_record(&stage, RECORD, &take).is_ok());
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o444)).unwrap();
        let record = || -> Recording { serde_json::from_slice(&std::fs::read(stage.join(RECORD)).unwrap()).unwrap() };
        // Renamed, its stage's record has the new name.
        let (new, tagged, journal) = rename_file(&take, &stage.join("New.wav"), None).unwrap();
        assert!(new == stage.join("New.wav") && !tagged && record().path == new && journal.is_none());
        // Named in the record before the file was, as its Medio quit between the two: the next
        // launch knows it by its number, under the name it has, and lists it.
        let named = Recording { path: stage.join("Newer.wav"), ..take.clone() };
        assert!(keep_record(&stage, RECORD, &named).is_ok());
        let loaded = load_from(&support.join("library.json"), std::slice::from_ref(&dir));
        assert!(matches!(loaded.unfinished.as_slice(), [m] if m.id.as_deref() == Some("61") && m.to == dir.join("New.wav")));
        assert!(loaded.recordings.iter().any(|r| r.id == "61" && r.path == dir.join("New.wav")));
        // A stage whose record can't be given the new name: the file keeps its name, and the
        // disk's own words say why.
        let stuck = dir.join(format!("{STAGE}{} shutin", gone.id()));
        std::fs::create_dir_all(&stuck).unwrap();
        let staged = stuck.join("Kept.wav");
        std::fs::write(&staged, wav(1.0)).unwrap();
        let take = Recording { path: staged.clone(), file: Some(std::fs::metadata(&staged).unwrap().ino()), ..take };
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o555)).unwrap();
        let kept = rename_file(&take, &stuck.join("Renamed.wav"), None);
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(kept, Err((Kept::Failed(e), None)) if e.kind() == std::io::ErrorKind::PermissionDenied));
        assert!(staged.exists() && !stuck.join("Renamed.wav").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_take_renamed_before_an_index_lists_it_is_known_by_its_new_name() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("medio-handed-rename-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"71","title":"Handed","path":dir.join("Handed.wav"),"source":"Entire Mac","created":71,"seconds":1.0,"bytes":0,"format":"wav","sample_rate":8000.0})).unwrap();
        // Stopped on a disk that keeps no tags (its file shut to writing once it's out): its stage
        // stays with the record of where it went.
        let stage = Stage::make(&dir).unwrap();
        let staged = stage.file(&take.path);
        std::fs::write(&staged, wav(1.0)).unwrap();
        let mut output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        assert!(output.mark(&take));
        output.untag();
        let made = output.publish(&take.path, Some(&take)).unwrap();
        let mut handoff = output.hand_off(&take).unwrap();
        drop(output);
        std::fs::set_permissions(&take.path, std::fs::Permissions::from_mode(0o444)).unwrap();
        let kept = staged.parent().unwrap().to_owned();
        let record = || -> Recording { serde_json::from_slice(&std::fs::read(kept.join(MOVED)).unwrap()).unwrap() };
        // Renamed before an index lists it: the record of where it went has the new name, with
        // its number still, and only an index that lists it there retires the stage.
        let row = Recording { file: Some(made.file), disk: made.disk.clone(), bytes: made.bytes, ..take.clone() };
        let renamed = Recording { title: "Renamed".into(), ..row.clone() };
        // Reserved for the rename before its write is sent: that write lists the old name, and
        // retires nothing while the rename is on its way, nor does one that lists the new.
        let reserved = handoff.reserve();
        assert!(!handoff.listed(std::slice::from_ref(&row), &[]) && !handoff.listed(&[], std::slice::from_ref(&take.id)));
        let (new, tagged, journal) = rename_file(&renamed, &dir.join("Renamed.wav"), Some(&reserved)).unwrap();
        assert!(new == dir.join("Renamed.wav") && !tagged && !take.path.exists() && journal.is_none());
        assert!(record().path == new && record().file == Some(made.file) && record().title == "Renamed");
        let now = Recording { path: new.clone(), ..renamed.clone() };
        assert!(!handoff.listed(std::slice::from_ref(&now), &[]));
        handoff.renamed(Some(&new));
        assert!(!handoff.listed(std::slice::from_ref(&row), &[]) && handoff.listed(std::slice::from_ref(&now), &[]));
        // Found since not to play (Move Again's check), the record says so too.
        assert!(handoff.note(&Recording { may_not_play: true, ..record() }));
        // Medio went before an index listed the new name: the next launch lists it there, its
        // row from the last write following it, as the last check found it.
        let crashed = dir.join(format!("{STAGE}{} hndrnm", gone.id()));
        std::fs::rename(&kept, &crashed).unwrap();
        let index = support.join("library.json");
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![row.clone()], removed: Vec::new() }).unwrap()).unwrap();
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        assert!(loaded.recordings.iter().any(|r| r.id == "71" && r.path == new && r.may_not_play), "{:?}", loaded.recordings);
        // Named in the record before the file was, as its Medio went between the two: it's found
        // beside it by its number, under the name it has.
        let ahead = Recording { path: dir.join("Newest.wav"), ..record_at(&crashed) };
        assert!(keep_record(&crashed, MOVED, &ahead).is_ok());
        let loaded = load_from(&support.join("none.json"), std::slice::from_ref(&dir));
        assert!(loaded.recordings.iter().any(|r| r.id == "71" && r.path == new), "{:?}", loaded.recordings);
        let _ = std::fs::remove_dir_all(&root);

        fn record_at(stage: &Path) -> Recording {
            serde_json::from_slice(&std::fs::read(stage.join(MOVED)).unwrap()).unwrap()
        }
    }

    #[test]
    fn a_take_carrying_no_tag_renamed_once_its_handoff_went_has_a_record_of_the_new_name() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let root = std::env::temp_dir().join(format!("medio-journal-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        // Listed by the index, on a disk that keeps no tags (its file shut to writing): the write
        // that listed it retired its handoff.
        let old = dir.join("Old.wav");
        std::fs::write(&old, wav(1.0)).unwrap();
        let meta = std::fs::metadata(&old).unwrap();
        let before: Recording = serde_json::from_value(serde_json::json!({"id":"81","title":"Old","path":old,"source":"Entire Mac","created":81,"seconds":1.0,"bytes":meta.len(),"format":"wav","sample_rate":8000.0,"file":meta.ino()})).unwrap();
        let before = Recording { disk: disk_id(&old), ..before };
        let take = Recording { title: "New".into(), renamed: 1, ..before.clone() };
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o444)).unwrap();
        // Renamed: a record names it at the new name first, by its number, in a stage of its own,
        // and only a write that lists it there retires that.
        let (new, tagged, journal) = rename_file(&take, &dir.join("New.wav"), None).unwrap();
        let journal = journal.unwrap();
        assert!(new == dir.join("New.wav") && !tagged && !old.exists());
        let record: Recording = serde_json::from_slice(&std::fs::read(journal.stage.join(MOVED)).unwrap()).unwrap();
        assert!(record.path == new && record.file == take.file && record.disk == take.disk && record.title == "New");
        let listed = Recording { path: new.clone(), ..take.clone() };
        assert!(!journal.listed(std::slice::from_ref(&take), &[]) && journal.listed(std::slice::from_ref(&listed), &[]));
        // Medio went before an index listed the new name, or the new title: the next launch lists
        // it there, its row from the last write following it, in a folder it looks in as a listed
        // take's, with the title it was given.
        let crashed = dir.join(format!("{STAGE}{} jrnl81", gone.id()));
        std::fs::rename(&journal.stage, &crashed).unwrap();
        let index = support.join("library.json");
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![before.clone()], removed: Vec::new() }).unwrap()).unwrap();
        let loaded = load_from(&index, &[]);
        assert!(loaded.recordings.iter().any(|r| r.id == "81" && r.path == new && r.title == "New" && r.renamed == 1 && r.gone.is_none()), "{:?}", loaded.recordings);
        // Renamed again since, in Medio alone, as its file was away: that title stands.
        let since = Recording { title: "Newer".into(), renamed: 2, ..before.clone() };
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![since], removed: Vec::new() }).unwrap()).unwrap();
        let loaded = load_from(&index, &[]);
        assert!(loaded.recordings.iter().any(|r| r.id == "81" && r.path == new && r.title == "Newer" && r.gone.is_none()), "{:?}", loaded.recordings);
        // An index that lists it there: the stage goes.
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![listed.clone()], removed: Vec::new() }).unwrap()).unwrap();
        load_from(&index, &[]);
        assert!(!crashed.exists());
        // A folder no record can be made in: the file keeps its name, and the disk's words say why.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let kept = rename_file(&listed, &dir.join("Newer.wav"), None);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(kept, Err((Kept::Failed(e), None)) if e.kind() == std::io::ErrorKind::PermissionDenied));
        assert!(new.exists() && !dir.join("Newer.wav").exists());
        // Carrying its tag, it needs none: it's found by that.
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o644)).unwrap();
        put_tag(&listed);
        let (newest, tagged, journal) = rename_file(&listed, &dir.join("Newest.wav"), None).unwrap();
        assert!(newest == dir.join("Newest.wav") && tagged && journal.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_copy_its_tag_didnt_follow_onto_is_known_by_a_record() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("medio-untagged-copy-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&support).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let moved = |stage: &Path| -> Recording { serde_json::from_slice(&std::fs::read(stage.join(MOVED)).unwrap()).unwrap() };
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"91","title":"Copied","path":dir.join("Copied.wav"),"source":"Entire Mac","created":91,"seconds":1.0,"bytes":0,"format":"wav","sample_rate":8000.0})).unwrap();
        // Stop, on a share that took the take's tag as it started and takes none now, and can't
        // rename a file only to a free name: copied out, and known by a record of the copy.
        let stage = Stage::make(&dir).unwrap();
        let staged = stage.file(&take.path);
        std::fs::write(&staged, wav(1.0)).unwrap();
        let mut output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        assert!(output.mark(&take));
        SHARE.set(true);
        let made = output.publish(&take.path, Some(&take)).unwrap();
        assert!(made.path == take.path && made.unmoved.is_none() && !staged.exists());
        let done = Recording { file: Some(made.file), disk: made.disk.clone(), bytes: made.bytes, ..take.clone() };
        assert!(!output.tag(&done));
        let handoff = output.hand_off(&done).unwrap();
        drop(output);
        SHARE.set(false);
        let kept = staged.parent().unwrap().to_owned();
        assert!(moved(&kept).path == take.path && moved(&kept).file == Some(made.file) && !kept.join(RECORD).exists());
        assert!(handoff.listed(std::slice::from_ref(&done), &[]));
        // Medio went before an index listed it: the next launch lists it from that record.
        let crashed = dir.join(format!("{STAGE}{} cpy091", gone.id()));
        std::fs::rename(&kept, &crashed).unwrap();
        let loaded = load_from(&support.join("none.json"), std::slice::from_ref(&dir));
        assert!(loaded.recordings.iter().any(|r| r.id == "91" && r.path == take.path), "{:?}", loaded.recordings);
        // Where the record can't be written either: the take stays in its stage, and plays from
        // there, and the copy is taken off again.
        let second = Recording { id: "92".into(), path: dir.join("Second.wav"), ..take.clone() };
        let stage = Stage::make(&dir).unwrap();
        let staged = stage.file(&second.path);
        std::fs::write(&staged, wav(1.0)).unwrap();
        let mut output = stage.hold(&staged).map_err(|(_, e)| e).unwrap();
        assert!(output.mark(&second));
        let shut = staged.parent().unwrap().to_owned();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o555)).unwrap();
        SHARE.set(true);
        let made = output.publish(&second.path, Some(&second)).unwrap();
        SHARE.set(false);
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(made.path == staged && made.unmoved.is_some() && staged.exists() && !second.path.exists());
        drop(output);
        // Move Again, from that stage, on the same share: its record names the copy.
        let stuck = Recording { path: staged.clone(), file: Some(made.file), disk: made.disk.clone(), bytes: made.bytes, ..second.clone() };
        SHARE.set(true);
        let out = move_out(&stuck);
        SHARE.set(false);
        let (out, tagged, handoff) = out.unwrap();
        assert!(out.path == second.path && !tagged && handoff.is_some() && !staged.exists());
        // It may not play, the record says, until a check where it is now says it does.
        assert!(moved(&shut).path == second.path && moved(&shut).file == out.file && moved(&shut).may_not_play);
        // A launch's recovery of a take a Medio left in its stage, on the same share.
        let left = dir.join(format!("{STAGE}{} left93", gone.id()));
        std::fs::create_dir_all(&left).unwrap();
        let fourth = Recording { id: "93".into(), path: left.join("Fourth.wav"), ..take.clone() };
        std::fs::write(&fourth.path, wav(1.0)).unwrap();
        put_tag(&fourth);
        SHARE.set(true);
        let recovered = recover_stages(&dir);
        SHARE.set(false);
        let m = recovered.iter().find(|m| m.tag.as_deref() == Some("93")).unwrap();
        assert!(m.to == dir.join("Fourth.wav") && m.unmoved.is_none() && m.entry.as_ref().is_some_and(|e| e.id == "93") && m.stage.as_deref() == Some(left.as_path()));
        assert!(moved(&left).path == m.to && moved(&left).file == Some(m.file));
        let loaded = load_from(&support.join("none.json"), std::slice::from_ref(&dir));
        assert!(loaded.recordings.iter().any(|r| r.id == "93" && r.path == m.to), "{:?}", loaded.recordings);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_blocked_file_names_the_switch_that_lets_medio_in() {
        let h = home();
        assert_eq!(privacy_switch(&h.join("Documents/Recordings/2.m4a")), Some("Documents Folder"));
        assert_eq!(privacy_switch(&h.join("Desktop/2.m4a")), Some("Desktop Folder"));
        assert_eq!(privacy_switch(&h.join("Downloads/2.m4a")), Some("Downloads Folder"));
        assert_eq!(privacy_switch(&h.join("Documentary/2.m4a")), None);
        assert_eq!(privacy_switch(&h.join("Music/Medio/2.m4a")), None);
        // Through the startup disk's link in /Volumes, the same place: not a removable disk.
        if std::fs::read_link("/Volumes/Macintosh HD").is_ok_and(|to| to == Path::new("/")) {
            let through = Path::new("/Volumes/Macintosh HD").join(h.strip_prefix("/").unwrap());
            assert_eq!(privacy_switch(&through.join("Documents/2.m4a")), Some("Documents Folder"));
            assert_eq!(privacy_switch(&through.join("Music/2.m4a")), None);
        }
        // The page's Open System Settings opens the pane its words name; a tooltip or a toast
        // names the way there.
        // Each name holds together where the words wrap: spaces that don't break, read as spaces.
        let page = Gone::Blocked.page_words(&h.join("Documents/Recordings/2.m4a"));
        assert!(page.ends_with("In Files\u{a0}&\u{a0}Folders, turn on Documents\u{a0}Folder under Medio. Medio will check the file again when it has access."), "{page}");
        let words = Gone::Blocked.words(&h.join("Documents/Recordings/2.m4a"));
        assert!(words.ends_with("In Privacy\u{a0}&\u{a0}Security\u{a0}› Files\u{a0}&\u{a0}Folders, turn on Documents\u{a0}Folder under Medio. Medio will check the file again when it has access."), "{words}");
        assert!(Gone::Blocked.words(&h.join("Music/2.m4a")).replace('\u{a0}', " ").contains("Give Medio access in Privacy & Security › Files & Folders."));
    }

    #[test]
    fn waves_are_bounded_and_logarithmic() {
        let peaks: Vec<f32> = (0..5000).map(|i| if i % 2 == 0 { 0.5 } else { 0.01 }).collect();
        let wave = wave_from_peaks(&peaks);
        assert_eq!(wave.len(), WAVE_POINTS);
        assert!(wave.iter().all(|&v| v > 200));
        assert!(wave_from_peaks(&[]).is_empty());
    }

    #[test]
    fn old_index_entries_still_load() {
        // An entry written before screen recording and tunable audio existed.
        let json = r#"{"id":"1","title":"Take","path":"/tmp/a.m4a","source":"Entire Mac","created":1,
            "seconds":2.0,"bytes":3,"format":"alac","sample_rate":48000.0}"#;
        let r: Recording = serde_json::from_str(json).unwrap();
        assert_eq!(r.format, Format::Alac);
        assert!(!r.is_video());
        assert_eq!(r.format_line(), "Lossless · 24-bit");
        let back: Recording = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn video_takes_describe_their_picture() {
        let json = r#"{"id":"1","title":"Take","path":"/tmp/a.mp4","source":"Entire Mac","created":1,
            "seconds":2.0,"bytes":3,"format":"aac","sample_rate":48000.0,
            "video":{"codec":"hevc","width":3024,"height":1964,"fps":60}}"#;
        let r: Recording = serde_json::from_str(json).unwrap();
        assert_eq!(r.format_line(), "HEVC · 60 fps");
        assert_eq!(r.kind_label(), "HEVC");
        assert!(r.video.unwrap().sound);
        assert!(!r.no_sound());
    }

    #[test]
    fn titles_medio_gave_are_known_as_such() {
        let created = 1_764_300_000;
        let title = format!("Discord + Music, {}", crate::format::title_stamp(created, created));
        let r: Recording = serde_json::from_value(serde_json::json!({"id":"1","title":title,"path":"/tmp/a.m4a","source":"Discord + Music","created":created,"seconds":1.0,"bytes":1,"format":"aac","sample_rate":48000.0})).unwrap();
        assert!(r.auto_title());
        let renamed = Recording { title: "Stage night".into(), ..r };
        assert!(!renamed.auto_title());
    }

    #[test]
    fn takes_the_index_lost_are_found_again_by_their_tag() {
        let root = std::env::temp_dir().join(format!("medio-load-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&support).unwrap();
        let take = |id: &str, name: &str| -> Recording {
            serde_json::from_value(serde_json::json!({"id":id,"title":name,"path":dir.join(name),"source":"Entire Mac","created":id.parse::<i64>().unwrap(),"seconds":1.0,"bytes":1,"format":"aac","sample_rate":48000.0})).unwrap()
        };
        // Listed, and there; listed, then renamed behind the index's back; never listed; and a
        // file Medio didn't make, which stays out.
        let (kept, renamed, lost) = (take("1", "kept.m4a"), take("2", "old.m4a"), take("3", "lost.m4a"));
        let moved = Recording { path: dir.join("new.m4a"), title: "new".into(), ..renamed.clone() };
        for r in [&kept, &moved, &lost] {
            std::fs::write(&r.path, b"sound").unwrap();
            put_tag(r);
        }
        std::fs::write(dir.join("other.m4a"), b"not ours").unwrap();
        let index = support.join("library.json");
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![kept.clone(), renamed.clone()], removed: Vec::new() }).unwrap()).unwrap();
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        let ids: Vec<&str> = loaded.recordings.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["3", "2", "1"]);
        let mut found = loaded.recovered.clone();
        found.sort();
        assert_eq!(found, ["2", "3"]);
        // The renamed take has its new name and place, as its tag says.
        let back = loaded.recordings.iter().find(|r| r.id == "2").unwrap();
        assert_eq!((back.path.clone(), back.title.as_str()), (dir.join("new.m4a"), "new"));
        assert_eq!(loaded.unreadable, None);
        // What the index on disk still says until a write lands: the renamed take where it was,
        // and the one it never listed not at all, so a quit now leaves one to locate and the
        // other out.
        assert_eq!(loaded.indexed, Listing::from([("1".to_owned(), dir.join("kept.m4a")), ("2".to_owned(), dir.join("old.m4a"))]));
        // An index that can't be read is set aside, never written over, and the folder still lists.
        std::fs::write(&index, b"{ not json").unwrap();
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        assert_eq!(loaded.recordings.len(), 3);
        // None of them is listed by an index on disk any more.
        assert!(loaded.indexed.is_empty());
        let aside = loaded.unreadable.unwrap().unwrap();
        assert!(aside.exists() && !index.exists());
        assert_eq!(std::fs::read(aside).unwrap(), b"{ not json");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_put_in_a_takes_place_is_never_listed_as_that_take() {
        let root = std::env::temp_dir().join(format!("medio-swap-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&support).unwrap();
        let take = |id: &str, name: &str, created: i64| -> Recording {
            serde_json::from_value(serde_json::json!({"id":id,"title":name,"path":dir.join(name),"source":"Entire Mac","created":created,"seconds":1.0,"bytes":5,"format":"aac","sample_rate":48000.0})).unwrap()
        };
        // Take 1 moved away in Finder and take 2 renamed into its place; take 3's file replaced
        // by an untagged one of another size; take 4 untagged, at its size, from before the tag,
        // its file made as it started, which proves nothing; take 6 tagged, from before numbers.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let (one, two, three, four) = (take("1", "a.m4a", 1), take("2", "b.m4a", 2), take("3", "c.m4a", 3), take("4", "d.m4a", now));
        std::fs::write(&one.path, b"sound").unwrap();
        put_tag(&Recording { path: one.path.clone(), ..two.clone() });
        std::fs::write(&three.path, b"a different file").unwrap();
        std::fs::write(&four.path, b"sound").unwrap();
        let six = take("6", "f.m4a", 6);
        std::fs::write(&six.path, b"sound").unwrap();
        put_tag(&six);
        let index = support.join("library.json");
        std::fs::write(&index, serde_json::to_vec(&Index { version: 1, recordings: vec![one.clone(), three.clone(), four.clone(), six.clone()], removed: Vec::new() }).unwrap()).unwrap();
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        // Takes 1 and 3 stay listed, as replaced, so no write drops them; nothing is listed at
        // their paths as them, and the files there are left as they were.
        let listed: Vec<(&str, &Path, Option<Gone>)> = loaded.recordings.iter().map(|r| (r.id.as_str(), r.path.as_path(), r.gone)).collect();
        assert_eq!(listed, [("4", four.path.as_path(), Some(Gone::Unsure)), ("6", six.path.as_path(), None), ("3", three.path.as_path(), Some(Gone::Replaced)), ("2", one.path.as_path(), None), ("1", one.path.as_path(), Some(Gone::Replaced))]);
        assert_eq!(std::fs::read(&three.path).unwrap(), b"a different file");
        assert!(read_tag(&three.path).is_none() && read_tag(&one.path).is_some_and(|t| t.id == "2"));
        // Each take that's there carries its tag, its file's number and its disk's ID now, and the
        // index wants them.
        assert!(loaded.renumbered);
        assert!(loaded.recordings.iter().filter(|r| r.gone.is_none()).all(|r| r.file.is_some() && r.disk.is_some() && read_tag(&r.path).is_some_and(|t| t.id == r.id && t.file == r.file && t.disk == r.disk)));
        // An untagged file at a take's size with no number kept can't be told, whenever it was made.
        std::fs::write(dir.join("e.m4a"), b"sound").unwrap();
        assert_eq!(is_take(&take("5", "e.m4a", 5), &dir.join("e.m4a")), None);
        // A take on a disk that isn't connected says so.
        assert_eq!(check(&Recording { path: "/Volumes/Medio Test Disk Not Here/a.m4a".into(), ..one.clone() }), Err(Gone::Offline));
        assert_eq!(check(&Recording { path: dir.join("nowhere.m4a"), ..one.clone() }), Err(Gone::Missing));
        // Untagged (a disk that keeps none), its number on its own disk says it's take 4; the
        // same number on another disk doesn't, whatever that disk is called.
        let four = Recording { file: file_id(&four.path), disk: disk_id(&four.path), ..four.clone() };
        assert!(four.disk.is_some());
        assert_eq!(check(&four), Ok(Seen { file: four.file.unwrap(), disk: four.disk.clone() }));
        assert_eq!(check(&Recording { disk: Some("another disk".into()), ..four.clone() }), Err(Gone::Replaced));
        tag(&four);
        assert_eq!(is_take(&Recording { bytes: 0, ..four.clone() }, &four.path), Some(true));
        // A take in a folder Medio isn't allowed into can't be read: it isn't called missing.
        {
            use std::os::unix::fs::PermissionsExt;
            let shut = dir.join("shut");
            std::fs::create_dir_all(&shut).unwrap();
            let inside = Recording { path: shut.join("g.m4a"), ..four.clone() };
            std::fs::write(&inside.path, b"sound").unwrap();
            std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
            assert_eq!(check(&inside), Err(Gone::Unread));
            assert_eq!(is_take(&inside, &inside.path), None);
            std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
            // Nor one whose details can be read but not its sound: it isn't played, nor found.
            put_tag(&inside);
            std::fs::set_permissions(&inside.path, std::fs::Permissions::from_mode(0o000)).unwrap();
            assert!(std::fs::metadata(&inside.path).is_ok());
            assert_eq!(check(&inside), Err(Gone::Unread));
            assert!(matches!(located(&inside, &inside.path), Err(Refused::Unread(w)) if w.contains("isn’t allowed to read")));
            std::fs::set_permissions(&inside.path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_index_that_cant_be_read_or_kept_is_never_written_over() {
        use std::os::unix::fs::PermissionsExt;
        let _saving = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let support = std::env::temp_dir().join(format!("medio-stuck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&support);
        std::fs::create_dir_all(&support).unwrap();
        let index = support.join("library.json");
        std::fs::write(&index, b"{ not json").unwrap();
        // Its folder can't be changed: it can't be moved aside, so no write replaces it.
        std::fs::set_permissions(&support, std::fs::Permissions::from_mode(0o555)).unwrap();
        let loaded = load_from(&index, &[]);
        assert!(loaded.unreadable.as_ref().is_some_and(|u| u.is_err()));
        let refused = save_to(&index, &[], &[]).unwrap_err();
        assert!(refused.get_ref().is_some_and(|e| e.is::<Unkept>()));
        assert_eq!(std::fs::read(&index).unwrap(), b"{ not json");
        // Once it can be, the first write keeps it first, and says where.
        std::fs::set_permissions(&support, std::fs::Permissions::from_mode(0o755)).unwrap();
        let kept = save_to(&index, &[], &[]).unwrap().unwrap();
        assert_eq!(std::fs::read(kept).unwrap(), b"{ not json");
        assert!(serde_json::from_slice::<Index>(&std::fs::read(&index).unwrap()).is_ok());
        assert_eq!(save_to(&index, &[], &[]).unwrap(), None);
        let _ = std::fs::remove_dir_all(&support);
    }

    #[test]
    fn a_write_before_the_index_is_read_keeps_what_it_lists() {
        let _saving = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let support = std::env::temp_dir().join(format!("medio-over-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&support);
        std::fs::create_dir_all(&support).unwrap();
        let index = support.join("library.json");
        let take = |id: &str, created: u64| -> Recording {
            serde_json::from_value(serde_json::json!({"id":id,"title":id,"path":support.join(format!("{id}.m4a")),"source":"Entire Mac","created":created,"seconds":1.0,"bytes":5,"format":"aac","sample_rate":48000.0})).unwrap()
        };
        // None there yet: what this launch has is the index.
        save_over_to(&index, &[take("new", 3)], &[]).unwrap();
        let read = |index: &Path| serde_json::from_slice::<Index>(&std::fs::read(index).unwrap()).unwrap();
        assert_eq!(read(&index).recordings.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["new"]);
        // An index with its own takes, and one it keeps out: kept, under a take this launch has
        // newer, which is written as this launch has it.
        save_to(&index, &[take("old", 1), take("new", 2)], &["gone".to_owned()]).unwrap();
        let newer = Recording { title: "Renamed".into(), ..take("new", 2) };
        save_over_to(&index, &[take("newest", 4), newer], &[]).unwrap();
        let now = read(&index);
        assert_eq!(now.recordings.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["newest", "new", "old"]);
        assert_eq!(now.recordings[1].title, "Renamed");
        assert_eq!(now.removed, ["gone"]);
        // One that can't be read is left as it is.
        std::fs::write(&index, b"{ not json").unwrap();
        assert!(save_over_to(&index, &[take("new", 3)], &[]).unwrap_err().get_ref().is_some_and(|e| e.is::<Unkept>()));
        assert_eq!(std::fs::read(&index).unwrap(), b"{ not json");
        let _ = std::fs::remove_dir_all(&support);
    }

    #[test]
    fn undo_puts_back_only_the_take_and_never_over_a_file() {
        let dir = std::env::temp_dir().join(format!("medio-untrash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Trash")).unwrap();
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"7","title":"Take","path":dir.join("Take.m4a"),"source":"Entire Mac","created":7,"seconds":1.0,"bytes":5,"format":"aac","sample_rate":48000.0})).unwrap();
        let trashed = dir.join("Trash").join("Take.m4a");
        // Put back in Finder already: the file there is the take, by its tag.
        std::fs::write(&take.path, b"sound").unwrap();
        put_tag(&take);
        assert_eq!(untrash(&take, &trashed).unwrap().at, take.path);
        // Another file with its name, the take gone from the Trash: left alone, and not the take,
        // even at the take's size, untagged.
        std::fs::remove_file(&take.path).unwrap();
        std::fs::write(&take.path, b"someone else's").unwrap();
        assert!(untrash(&take, &trashed).is_err());
        assert_eq!(std::fs::read(&take.path).unwrap(), b"someone else's");
        std::fs::remove_file(&take.path).unwrap();
        std::fs::write(&take.path, b"other").unwrap();
        assert_eq!(take.bytes, 5);
        assert!(untrash(&take, &trashed).is_err());
        assert!(untrash(&Recording { file: Some(1), ..take.clone() }, &trashed).is_err());
        // Untagged but the same file (a disk that keeps no tags): its number on its disk says it's
        // the take.
        assert!(untrash(&Recording { file: file_id(&take.path), disk: disk_id(&take.path), ..take.clone() }, &trashed).is_ok());
        std::fs::write(&take.path, b"someone else's").unwrap();
        // Still in the Trash, with its tag, its name taken: beside it, as Keep Both, the other
        // file untouched.
        std::fs::write(&trashed, b"sound").unwrap();
        put_tag(&Recording { path: trashed.clone(), ..take.clone() });
        let back = untrash(&take, &trashed).unwrap();
        let at = back.at;
        assert_eq!(at, dir.join("Take 2.m4a"));
        // Its number as the handle read it, which it keeps there.
        assert_eq!(Some(back.file), file_id(&at));
        assert_eq!(std::fs::read(&at).unwrap(), b"sound");
        assert_eq!(std::fs::read(&take.path).unwrap(), b"someone else's");
        // Gone from the Trash with nothing where it was: an error Undo can't fix.
        let gone = Recording { path: dir.join("Gone.m4a"), ..take.clone() };
        assert!(untrash(&gone, &dir.join("Trash").join("Gone.m4a")).is_err());
        // The Trash emptied and another file sent there under its name: left in the Trash.
        let (other, binned) = (Recording { path: dir.join("Other.m4a"), ..take.clone() }, dir.join("Trash").join("Other.m4a"));
        std::fs::write(&binned, b"not the take").unwrap();
        let refused = untrash(&other, &binned).unwrap_err();
        assert!(refused.get_ref().is_some_and(|e| e.is::<NotTheTake>()));
        assert!(binned.exists() && !other.path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_movie_with_no_sound_kept_says_so_before_gaps() {
        let json = r#"{"id":"1","title":"Take","path":"/tmp/a.mp4","source":"Entire Mac","created":1,
            "seconds":2.0,"bytes":3,"format":"aac","sample_rate":48000.0,"silent":true,
            "video":{"codec":"hevc","width":3024,"height":1964,"fps":60,"sound_gaps":40,"sounds":0}}"#;
        let r: Recording = serde_json::from_str(json).unwrap();
        assert!(r.no_sound());
        assert!(!r.sound_gaps());
        assert_eq!(r.sound_badge().map(|b| b.0), Some("No sound"));
        let back: Recording = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        // Some sound kept, all of it quiet, some turned away: the gaps are what to say.
        let quiet = json.replace(r#""sounds":0"#, r#""sounds":900"#);
        let r: Recording = serde_json::from_str(&quiet).unwrap();
        assert!(r.silent && r.sound_gaps());
        assert_eq!(r.sound_badge().map(|b| b.0), Some("Sound gaps"));
    }

    #[test]
    fn trash_and_rename_move_only_the_file_checked() {
        let dir = std::env::temp_dir().join(format!("medio-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"8","title":"Take","path":dir.join("Take.m4a"),"source":"Entire Mac","created":8,"seconds":1.0,"bytes":5,"format":"aac","sample_rate":48000.0})).unwrap();
        std::fs::write(&take.path, b"sound").unwrap();
        put_tag(&take);
        let take = Recording { file: file_id(&take.path), disk: disk_id(&take.path), ..take };
        // Renamed: the file checked, to the name asked for, or the next free one.
        std::fs::write(dir.join("New.m4a"), b"in the way").unwrap();
        let new = rename_take(&take, &dir.join("New.m4a")).unwrap();
        assert_eq!(new, dir.join("New 2.m4a"));
        assert_eq!(std::fs::read(&new).unwrap(), b"sound");
        let take = Recording { path: new, ..take };
        // Another file at its path: refused before anything moves, and that file stays.
        let other = Recording { path: dir.join("Other.m4a"), ..take.clone() };
        std::fs::write(&other.path, b"not the take").unwrap();
        assert!(matches!(rename_take(&other, &dir.join("Renamed.m4a")), Err(Kept::Gone(_))));
        assert!(matches!(trash_take(&other), Err(Kept::Gone(_))));
        assert!(other.path.exists() && !dir.join("Renamed.m4a").exists());
        // Nothing at its path: nothing to move.
        assert!(matches!(trash_take(&Recording { path: dir.join("Nowhere.m4a"), ..take.clone() }), Err(Kept::Gone(Gone::Missing))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_scan_finds_only_files_it_can_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("medio-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"9","title":"Shut","path":dir.join("Shut.m4a"),"source":"Entire Mac","created":9,"seconds":1.0,"bytes":5,"format":"aac","sample_rate":48000.0})).unwrap();
        std::fs::write(&take.path, b"sound").unwrap();
        put_tag(&take);
        // Its tag can be read, its sound can't: counted, not found, so nothing offers to play it.
        std::fs::set_permissions(&take.path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let mut out = Found::default();
        look_in(&dir, &[], &mut out).unwrap();
        assert!(out.found.is_empty());
        assert_eq!(out.unreadable, 1);
        // Named, for its Get Info: its own permissions keep it shut, not macOS's privacy settings.
        assert_eq!((out.blocked, out.others), (0, vec![take.path.clone()]));
        // Readable: found, with its file's number and disk, read through the handle that read it.
        std::fs::set_permissions(&take.path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut out = Found::default();
        look_in(&dir, &[], &mut out).unwrap();
        assert!(out.found.iter().map(|c| &c.take).any(|r| r.id == "9" && r.file == file_id(&take.path) && r.disk == disk_id(&take.path) && r.bytes == 5));
        // A link to nothing is passed over, as a folder is: not unreadable, not a file that changed.
        std::os::unix::fs::symlink(dir.join("Nowhere.m4a"), dir.join("Link.m4a")).unwrap();
        let mut out = Found::default();
        look_in(&dir, &[], &mut out).unwrap();
        assert_eq!((out.found.len(), out.unreadable, out.went, out.changed, out.others.len()), (1, 0, 0, 0, 0));
        // A folder that's gone is an error, never a look that found nothing.
        let _ = std::fs::remove_dir_all(&dir);
        assert!(look_in(&dir, &[], &mut Found::default()).is_err());
    }

    #[test]
    fn a_found_take_is_checked_again_as_it_is_taken_in() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("medio-refound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"7","title":"Back","path":dir.join("Back.m4a"),"source":"Entire Mac","created":7,"seconds":1.0,"bytes":5,"format":"aac","sample_rate":48000.0})).unwrap();
        std::fs::write(&take.path, b"sound").unwrap();
        put_tag(&take);
        let look = || {
            let mut out = Found::default();
            look_in(&dir, &[], &mut out).unwrap();
            out.found.into_iter().next().unwrap()
        };
        let found = look();
        assert!(found.take_in(None));
        // Shut to Medio after the look: not taken in.
        std::fs::set_permissions(&take.path, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(!found.take_in(None));
        std::fs::set_permissions(&take.path, std::fs::Permissions::from_mode(0o644)).unwrap();
        // Changed in place at its own size, keeping its tag: its size can't tell, but when it
        // last changed can. Nothing is written onto it.
        std::fs::write(&take.path, b"SOUND").unwrap();
        let renamed = Recording { title: "Taken in".into(), ..found.take.clone() };
        assert!(!found.take_in(Some(&renamed)));
        assert_eq!(tag_of(&take.path).ok().flatten().map(|t| t.title), Some("Back".to_owned()));
        // Taken in as the look read it: its row's entry goes onto it, through the handle checked.
        let found = look();
        assert!(found.take_in(Some(&renamed)));
        assert_eq!(tag_of(&take.path).ok().flatten().map(|t| t.title), Some("Taken in".to_owned()));
        // A copy put in its place carries its tag, but isn't its file.
        let found = look();
        std::fs::copy(&take.path, dir.join("copy")).unwrap();
        std::fs::rename(dir.join("copy"), &take.path).unwrap();
        put_tag(&take);
        assert!(!found.take_in(None));
        // A look settles on its own thread: a listed take whose file was away has its row's
        // entry written as it's checked, at the path found; one changed since is only counted.
        let away = Recording { title: "Listed".into(), path: dir.join("Elsewhere.m4a"), gone: Some(Gone::Missing), ..take.clone() };
        let settled = |listed: &[Recording]| {
            let mut out = Found::default();
            look_in(&dir, listed, &mut out).unwrap();
            out
        };
        let mut out = settled(std::slice::from_ref(&away));
        out.settle(std::slice::from_ref(&away));
        assert_eq!((out.found.len(), out.changed), (1, 0));
        assert_eq!(tag_of(&take.path).ok().flatten().map(|t| (t.title, t.path)), Some(("Listed".to_owned(), take.path.clone())));
        let mut out = settled(&[]);
        std::fs::write(&take.path, b"SOUNDS").unwrap();
        out.settle(&[]);
        assert_eq!((out.found.len(), out.changed), (0, 1));
        // Its way back over another listed take's file: left, and not counted.
        put_tag(&take);
        let other = Recording { id: "8".into(), title: "Other".into(), path: take.path.clone(), gone: None, ..take.clone() };
        let mut out = settled(&[away.clone(), other.clone()]);
        out.settle(&[away, other]);
        assert_eq!((out.found.len(), out.changed), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn locate_takes_only_a_file_it_can_tell_is_the_take() {
        let dir = std::env::temp_dir().join(format!("medio-locate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Made long before any file here: a file's date never vouches for it.
        let take: Recording = serde_json::from_value(serde_json::json!({"id":"1","title":"Take","path":dir.join("gone.m4a"),"source":"Entire Mac","created":1,"seconds":1.0,"bytes":5,"format":"aac","sample_rate":48000.0})).unwrap();
        let other = Recording { id: "2".into(), title: "Other".into(), path: dir.join("other.m4a"), ..take.clone() };
        std::fs::write(&other.path, b"sound").unwrap();
        put_tag(&other);
        assert!(matches!(located(&take, &other.path), Err(Refused::Other(w)) if w.contains("“Other”")));
        // A take's entry is never written onto another take's file, nor onto an untagged file
        // that isn't its number: one put at its path keeps what it carries.
        assert!(!tag(&Recording { path: other.path.clone(), ..take.clone() }));
        assert_eq!(read_tag(&other.path).map(|t| t.id), Some("2".into()));
        let stranger = dir.join("stranger.m4a");
        std::fs::write(&stranger, b"sound").unwrap();
        assert!(!tag(&Recording { path: stranger.clone(), file: Some(1), ..take.clone() }));
        // Its number alone isn't enough where its disk has an ID: on another disk the same
        // number is another file.
        assert!(!tag(&Recording { path: stranger.clone(), file: file_id(&stranger), ..take.clone() }));
        assert!(!tag(&Recording { path: stranger.clone(), file: file_id(&stranger), disk: Some("another disk".into()), ..take.clone() }));
        assert!(read_tag(&stranger).is_none());
        assert!(tag(&Recording { path: stranger.clone(), file: file_id(&stranger), disk: disk_id(&stranger), ..take.clone() }));
        std::fs::remove_file(&stranger).unwrap();
        let small = dir.join("small.m4a");
        std::fs::write(&small, b"snd").unwrap();
        assert!(matches!(located(&take, &small), Err(Refused::Other(w)) if w.contains("different size")));
        assert!(matches!(located(&take, &dir.join("nothing.m4a")), Err(Refused::Unread(_))));
        // The same file by a folder's alias is that file, whatever the path says; a copy isn't.
        std::os::unix::fs::symlink(&dir, dir.join("alias")).unwrap();
        assert!(same_file(&other, &dir.join("alias").join("other.m4a")));
        std::fs::copy(&other.path, dir.join("copy.m4a")).unwrap();
        assert!(!same_file(&other, &dir.join("copy.m4a")));
        // Who holds a chosen file is told by what the index keeps, not by reading the take's disk:
        // its path, else its number on its disk. One whose disk isn't responding still holds it;
        // one whose file is missing holds nothing.
        let kept = Recording { file: file_id(&other.path), disk: disk_id(&other.path), ..other.clone() };
        let chosen = Chosen::read(&other.path).unwrap();
        assert_eq!(kept_claim(&kept, &chosen), Some(true));
        assert_eq!(kept_claim(&Recording { gone: Some(Gone::Quiet), ..kept.clone() }, &chosen), Some(true));
        assert_eq!(kept_claim(&Recording { gone: Some(Gone::Missing), ..kept.clone() }, &chosen), None);
        let moved = Recording { path: dir.join("elsewhere.m4a"), ..kept.clone() };
        assert_eq!(kept_claim(&moved, &chosen), Some(false));
        assert_eq!(kept_claim(&Recording { gone: Some(Gone::Quiet), ..moved.clone() }, &chosen), Some(false));
        assert_eq!(kept_claim(&Recording { disk: Some("another disk".into()), ..moved.clone() }, &chosen), None);
        assert_eq!(kept_claim(&Recording { disk: None, ..moved.clone() }, &chosen), None);
        // The take's size, nothing else to tell by: only on the user's word, and not tagged yet.
        // Made just now, near a take made now: still only on the user's word, said to be near.
        let same = dir.join("same.m4a");
        std::fs::write(&same, b"sound").unwrap();
        assert!(matches!(located(&take, &same), Ok(Located::Unproven { near: false, .. })));
        let now = Recording { created: born(&std::fs::metadata(&same).unwrap()).unwrap(), ..take.clone() };
        let Ok(Located::Unproven { stamp, near: true, .. }) = located(&now, &same) else { panic!("a date proves nothing") };
        assert!(read_tag(&same).is_none());
        // Used once it's still the file chosen; another file put in its place isn't.
        let swapped = dir.join("swapped.m4a");
        std::fs::write(&swapped, b"sound").unwrap();
        std::fs::rename(&swapped, &same).unwrap();
        assert!(matches!(approved(&take, &same, &stamp), Err(Refused::Unread(w)) if w.contains("changed")));
        let Ok(Located::Unproven { stamp, .. }) = located(&take, &same) else { panic!() };
        let (used, tagged) = approved(&take, &same, &stamp).unwrap();
        assert!(tagged);
        assert_eq!((used.file, read_tag(&same).map(|t| t.id)), (file_id(&same), Some("1".into())));
        assert!(used.disk.is_some() && used.disk == disk_id(&same) && read_tag(&same).is_some_and(|t| t.disk == used.disk));
        // Its number on the take's disk is the take's: it's the take, and it's tagged now. The same
        // number with no disk kept, or on another disk, is only on the user's word.
        let fresh = dir.join("fresh.m4a");
        std::fs::write(&fresh, b"sound").unwrap();
        let known = Recording { file: file_id(&fresh), disk: disk_id(&fresh), ..take.clone() };
        assert!(matches!(located(&Recording { disk: None, ..known.clone() }, &fresh), Ok(Located::Unproven { .. })));
        assert!(matches!(located(&Recording { disk: Some("another disk".into()), ..known.clone() }, &fresh), Ok(Located::Unproven { .. })));
        assert!(read_tag(&fresh).is_none());
        assert!(matches!(located(&known, &fresh), Ok(Located::Found(r, true)) if r.path == fresh && r.disk == known.disk));
        assert_eq!(read_tag(&fresh).map(|t| t.id), Some("1".into()));
        // At its own path, untagged, its number on its disk decides, however long ago the file
        // was made; with no disk kept, nothing does.
        let bare = dir.join("bare.m4a");
        std::fs::write(&bare, b"sound").unwrap();
        let kept = Recording { path: bare.clone(), file: file_id(&bare), disk: disk_id(&bare), ..take.clone() };
        assert_eq!(is_take(&kept, &bare), Some(true));
        assert_eq!(is_take(&Recording { file: Some(1), ..kept.clone() }, &bare), Some(false));
        assert_eq!(is_take(&Recording { disk: Some("another disk".into()), ..kept.clone() }, &bare), Some(false));
        assert_eq!(is_take(&Recording { disk: None, ..kept.clone() }, &bare), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_take_removed_while_away_stays_removed_and_one_found_away_reconnects() {
        let root = std::env::temp_dir().join(format!("medio-removed-{}", std::process::id()));
        let (dir, support) = (root.join("Recordings"), root.join("Support"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&support).unwrap();
        let take = |id: &str, name: &str| -> Recording {
            serde_json::from_value(serde_json::json!({"id":id,"title":name,"path":dir.join(name),"source":"Entire Mac","created":1,"seconds":1.0,"bytes":5,"format":"aac","sample_rate":48000.0})).unwrap()
        };
        let (removed, kept) = (take("1", "removed.m4a"), take("2", "kept.m4a"));
        for r in [&removed, &kept] {
            std::fs::write(&r.path, b"sound").unwrap();
            put_tag(r);
        }
        let index = support.join("library.json");
        let _saving = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        save_to(&index, std::slice::from_ref(&kept), &["1".to_owned()]).unwrap();
        let loaded = load_from(&index, std::slice::from_ref(&dir));
        assert_eq!(loaded.recordings.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["2"]);
        assert_eq!(loaded.removed, ["1"]);
        // A listed take whose file is away, found by its tag in a folder looked in: found, at
        // its new place. One listed and there isn't news.
        let away = Recording { path: dir.join("was-here.m4a"), gone: Some(Gone::Missing), ..kept.clone() };
        let mut out = Found::default();
        look_in(&dir, &[away], &mut out).unwrap();
        assert!(out.found.iter().any(|c| c.take.id == "2" && c.take.path == kept.path));
        let mut out = Found::default();
        look_in(&dir, std::slice::from_ref(&kept), &mut out).unwrap();
        assert!(!out.found.iter().any(|c| c.take.id == "2"));
        // An away take's path is only where its file was: another take's file there is news.
        let replaced = Recording { id: "3".to_owned(), path: kept.path.clone(), gone: Some(Gone::Replaced), ..kept.clone() };
        let mut out = Found::default();
        look_in(&dir, &[replaced], &mut out).unwrap();
        assert!(out.found.iter().any(|c| c.take.id == "2" && c.take.path == kept.path));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fresh_paths_skip_existing_files() {
        let dir = std::env::temp_dir().join(format!("medio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = fresh_path(&dir, "Safari: tab/1", "m4a");
        assert_eq!(first.file_name().unwrap(), "Safari- tab-1.m4a");
        std::fs::write(&first, b"x").unwrap();
        assert_eq!(fresh_path(&dir, "Safari: tab/1", "m4a").file_name().unwrap(), "Safari- tab-1 2.m4a");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// Bytes free on the volume holding `dir` (or its nearest existing parent).
pub fn free_space(dir: &Path) -> Option<u64> {
    let mut at = dir;
    while !at.exists() {
        at = at.parent()?;
    }
    let c = std::ffi::CString::new(at.as_os_str().as_encoded_bytes()).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid C string and `st` a zeroed statfs the call fills in.
    if unsafe { libc::statfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some(st.f_bavail as u64 * st.f_bsize as u64)
}
