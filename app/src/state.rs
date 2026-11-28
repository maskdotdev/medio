//! What the window shows and the actions that change it.

use crate::engine::{Engine, Msg};
use crate::format;
use crate::library::{self, Recording};
use medio_tap::{AppSource, Capture, Format, PEAKS_PER_SECOND, Permission, Target};
use rune::{Image, ImageCache, Live, LiveText, Player, Tray, TrayEvent, Tx, Waker};
use rune::TextEdit;
use rune_kit::PaneState;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Bars in the live scope, newest on the right. 3 pt apart they cover 720 pt.
pub const SCOPE_BARS: usize = 240;
pub const SCOPE_PITCH: f32 = 3.0;
pub const SCOPE_BAR_W: f32 = 2.0;
pub const SCOPE_H: f32 = 116.0;
pub const METER_W: f32 = 132.0;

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    EntireMac,
    Apps,
}

/// A capture that is running, or a scripted one for demos and snapshots.
pub struct Session {
    pub capture: Option<Box<Capture>>,
    pub draft: Recording,
    /// Poll clock when the first frame saw it.
    started_t: Option<f64>,
    pub peaks: Vec<f32>,
    pub seconds: f64,
    pub heard: bool,
    pub flowing: bool,
    /// Smoothed wall-clock lead over the samples written, so the scope
    /// scrolls on the display clock without running ahead of the audio.
    lag: f64,
    last_whole_second: u64,
}

pub enum Rec {
    Idle,
    Starting(Recording),
    Recording(Session),
    Stopping(String),
}

/// Values the scope, meters and timer draw from, set every frame without
/// rebuilding the view.
pub struct Scope {
    pub bars: Vec<Live<[f32; 4]>>,
    pub strip: Live<[f32; 2]>,
    pub meters: [Live<[f32; 4]>; 2],
    pub timer: LiveText,
    pub info: LiveText,
    meter: [f32; 2],
    last_t: f64,
    last_timer: String,
    last_info: String,
}

fn idle_bar(i: usize) -> [f32; 4] {
    [i as f32 * SCOPE_PITCH, (SCOPE_H - 2.0) / 2.0, SCOPE_BAR_W, 2.0]
}

impl Scope {
    fn new() -> Self {
        Scope {
            bars: (0..SCOPE_BARS).map(|i| Live::new(idle_bar(i))).collect(),
            strip: Live::new([0.0, 0.0]),
            meters: [Live::new([0.0, 0.0, 0.0, 4.0]), Live::new([0.0, 0.0, 0.0, 4.0])],
            timer: LiveText::new(format::timer(0.0)),
            info: LiveText::new(""),
            meter: [0.0; 2],
            last_t: 0.0,
            last_timer: format::timer(0.0),
            last_info: String::new(),
        }
    }

    fn reset(&mut self) {
        for (i, bar) in self.bars.iter().enumerate() {
            bar.set(idle_bar(i));
        }
        self.strip.set([0.0, 0.0]);
        self.meter = [0.0; 2];
        for m in &self.meters {
            m.set([0.0, 0.0, 0.0, 4.0]);
        }
        self.last_timer = format::timer(0.0);
        self.timer.set(self.last_timer.as_str());
        self.last_info.clear();
        self.info.set("");
    }

    /// Draws the newest peaks ending at `shown` seconds of audio.
    fn draw(&mut self, peaks: &[f32], shown: f64, levels: [f32; 2], t: f64, info: String) {
        let position = (shown * PEAKS_PER_SECOND).min(peaks.len() as f64);
        let whole = position.floor() as usize;
        let frac = position - whole as f64;
        let start = whole.saturating_sub(SCOPE_BARS);
        let visible = &peaks[start..whole];
        let pad = SCOPE_BARS - visible.len();
        for (i, bar) in self.bars.iter().enumerate() {
            let h = if i < pad { 2.0 } else { (medio_tap::display_level(visible[i - pad]) * (SCOPE_H - 8.0)).max(2.0) };
            bar.set([i as f32 * SCOPE_PITCH, (SCOPE_H - h) / 2.0, SCOPE_BAR_W, h]);
        }
        self.strip.set([-(frac as f32) * SCOPE_PITCH, 0.0]);

        // Meters fall at about 20 dB a second and jump up at once.
        let dt = (t - self.last_t).clamp(0.0, 0.1) as f32;
        self.last_t = t;
        for (ch, live) in self.meters.iter().enumerate() {
            let target = medio_tap::display_level(levels[ch]);
            let fallen = (self.meter[ch] - dt * 0.37).max(0.0);
            self.meter[ch] = target.max(fallen);
            live.set([0.0, 0.0, self.meter[ch] * METER_W, 4.0]);
        }

        let timer = format::timer(shown);
        if timer != self.last_timer {
            self.timer.set(timer.as_str());
            self.last_timer = timer;
        }
        if info != self.last_info {
            self.info.set(info.as_str());
            self.last_info = info;
        }
    }
}

pub struct Playback {
    pub id: String,
    pub player: Player,
}

pub struct Notice {
    pub title: String,
    pub detail: String,
    /// The recording the toast's actions open.
    pub id: Option<String>,
    pub error: bool,
    pub until: f64,
}

pub struct State {
    pub screen: Screen,
    pub sidebar: PaneState,
    pub mode: Mode,
    pub apps: Vec<AppSource>,
    pub picked: Vec<String>,
    pub format: Format,
    pub format_open: bool,
    pub permission: Permission,
    pub rec: Rec,
    pub scope: Scope,
    pub library: Vec<Recording>,
    pub playback: Option<Playback>,
    /// Pointer position over the detail waveform while scrubbing, 0..1.
    pub scrub: Option<f32>,
    pub notice: Option<Notice>,
    pub confirm_trash: Option<String>,
    /// The take whose title is being edited, and the field holding the new one.
    /// The take being renamed, and where its field is: one field at a time holds focus.
    pub renaming: Option<(String, RenameAt)>,
    pub rename_edit: TextEdit,
    pub icons: HashMap<PathBuf, Image>,
    pub image_cache: Option<ImageCache>,
    pub engine: Engine,
    pub waker: Option<Waker>,
    pub tray: Option<Tray>,
    /// A scripted capture (scenes, `--demo`), so nothing real is recorded.
    pub demo: bool,
    pub now: i64,
    pub clock: f64,
    pub last_play_time: f64,
    /// App icons still rasterizing; the view rebuilds when this drops.
    pub icons_pending: usize,
    /// A scripted playhead for scenes: (recording id, seconds).
    pub demo_position: Option<(String, f64)>,
}

pub fn init() -> State {
    let demo = rune::is_headless() || rune::extra_args().iter().any(|a| a == "--demo");
    let mut s = State {
        screen: Screen::Record,
        sidebar: PaneState::new(248.0).range(200.0, 360.0),
        mode: Mode::EntireMac,
        apps: Vec::new(),
        picked: Vec::new(),
        format: Format::Aac,
        format_open: false,
        permission: Permission::Unknown,
        rec: Rec::Idle,
        scope: Scope::new(),
        library: Vec::new(),
        playback: None,
        scrub: None,
        notice: None,
        confirm_trash: None,
        renaming: None,
        rename_edit: TextEdit::new(""),
        icons: HashMap::new(),
        image_cache: None,
        engine: Engine::new(),
        waker: None,
        tray: None,
        demo,
        now: format::now_unix(),
        clock: 0.0,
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
    s.image_cache = Some(ImageCache::new(waker.clone()));
    s.engine.set_waker(waker.clone());
    s.waker = Some(waker);
    let paths: Vec<PathBuf> = s.apps.iter().filter_map(|a| a.app_path.clone()).chain(s.library.iter().flat_map(|r| r.apps.clone())).collect();
    for p in paths {
        s.ensure_icon(&p);
    }
    if s.demo {
        // Scenes are deterministic: draw every icon in the first frame.
        for image in s.icons.values() {
            let _ = image.wait();
        }
        return;
    }
    s.engine.watch_apps();
    s.engine.load_library();
    s.tray = crate::tray::create(s.engine.post());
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
        if let Screen::Detail(id) = &screen
            && self.playback.as_ref().is_some_and(|p| &p.id != id) {
                self.stop_playback();
            }
        self.format_open = false;
        self.screen = screen;
    }

    pub fn toggle_app(&mut self, key: &str) {
        if self.busy() {
            return;
        }
        if let Some(i) = self.picked.iter().position(|k| k == key) {
            self.picked.remove(i);
        } else {
            self.picked.push(key.to_owned());
        }
    }

    /// What the next recording captures, or why it can't start.
    fn target(&self) -> Result<(Target, String, Vec<PathBuf>), String> {
        match self.mode {
            Mode::EntireMac => Ok((Target::EntireMac, "Entire Mac".into(), Vec::new())),
            Mode::Apps => {
                let picked: Vec<&AppSource> = self.apps.iter().filter(|a| self.picked.contains(&a.key)).collect();
                if picked.is_empty() {
                    return Err("Pick at least one app to record.".into());
                }
                let label = match picked.as_slice() {
                    [one] => one.name.clone(),
                    [a, b] => format!("{} + {}", a.name, b.name),
                    [a, rest @ ..] => format!("{} + {} more", a.name, rest.len()),
                    [] => unreachable!(),
                };
                let keys = picked.iter().map(|a| a.key.clone()).collect();
                let icons = picked.iter().filter_map(|a| a.app_path.clone()).collect();
                Ok((Target::Apps(keys), label, icons))
            }
        }
    }

    pub fn toggle_record(&mut self, tx: &mut Tx) {
        match self.rec {
            Rec::Idle => self.start_recording(tx),
            Rec::Recording(_) => self.stop_recording(),
            Rec::Starting(_) | Rec::Stopping(_) => {}
        }
    }

    fn start_recording(&mut self, _tx: &mut Tx) {
        let (target, source, apps) = match self.target() {
            Ok(t) => t,
            Err(e) => return self.notify("Nothing to record", &e, None, true),
        };
        if self.permission == Permission::Denied {
            return self.notify(
                "Medio can't hear your Mac",
                "Turn on Medio under System Audio Recording in Privacy & Security.",
                None,
                true,
            );
        }
        let created = format::now_unix();
        let path = library::fresh_path(&library::recordings_dir(), &format!("{} {source}", format::stamp(created)), self.format.extension());
        let draft = Recording {
            id: format!("{created}-{}", path.file_stem().map(|s| s.to_string_lossy().len()).unwrap_or(0)),
            title: source.clone(),
            path: path.clone(),
            source,
            apps,
            created,
            seconds: 0.0,
            bytes: 0,
            format: self.format.into(),
            sample_rate: 48_000.0,
            wave: Vec::new(),
            silent: false,
        };
        self.scope.reset();
        self.stop_playback();
        if self.demo {
            self.rec = Rec::Recording(Session::new(None, draft));
            return;
        }
        self.rec = Rec::Starting(draft);
        self.engine.start(target, path, self.format);
        self.update_tray();
    }

    fn stop_recording(&mut self) {
        let Rec::Recording(session) = std::mem::replace(&mut self.rec, Rec::Idle) else { return };
        let title = session.draft.title.clone();
        match session.capture {
            Some(capture) => {
                self.rec = Rec::Stopping(title);
                self.engine.stop(capture, session.draft);
            }
            None => {
                // A scripted take: keep it in the list so the flow can be seen end to end.
                let mut take = session.draft;
                take.seconds = session.seconds;
                take.wave = library::wave_from_peaks(&session.peaks);
                take.bytes = (session.seconds * 32_000.0) as u64;
                self.saved(take);
            }
        }
        self.scope.reset();
        self.update_tray();
    }

    fn saved(&mut self, take: Recording) {
        let detail = format!("{} · {}", format::clock(take.seconds), format::bytes(take.bytes));
        let (title, warn) = if take.silent {
            ("Saved, but it's silent".to_owned(), true)
        } else {
            (format!("Saved “{}”", take.title), false)
        };
        let detail = if take.silent { format!("{detail} · nothing played, or Medio can't hear the Mac yet") } else { detail };
        let id = take.id.clone();
        for p in &take.apps {
            let p = p.clone();
            self.ensure_icon(&p);
        }
        self.library.insert(0, take);
        if !self.demo {
            self.engine.save_library(&self.library);
        }
        self.notify(&title, &detail, Some(id), warn);
    }

    pub fn notify(&mut self, title: &str, detail: &str, id: Option<String>, error: bool) {
        self.notice = Some(Notice { title: title.into(), detail: detail.into(), id, error, until: self.clock + 6.0 });
    }

    pub fn start_rename(&mut self, id: &str, at: RenameAt) {
        let Some(r) = self.library.iter().find(|r| r.id == id) else { return };
        self.rename_edit = TextEdit::new(r.title.clone());
        self.rename_edit.anchor = 0;
        self.rename_edit.focus = r.title.len();
        self.rename_edit.focused = true;
        self.renaming = Some((id.to_owned(), at));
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
        if !self.demo {
            let old = self.library[i].path.clone();
            if let (Some(dir), Some(ext)) = (old.parent(), old.extension().and_then(|e| e.to_str())) {
                let new = library::fresh_path(dir, &title, ext);
                if self.playback.as_ref().is_some_and(|p| p.id == id) {
                    self.stop_playback();
                }
                match std::fs::rename(&old, &new) {
                    Ok(()) => self.library[i].path = new,
                    Err(e) => self.notify("Renamed, but the file kept its name", &e.to_string(), None, true),
                }
            }
            self.engine.save_library(&self.library);
        }
    }

    pub fn trash(&mut self, id: &str) {
        self.confirm_trash = None;
        let Some(path) = self.library.iter().find(|r| r.id == id).map(|r| r.path.clone()) else { return };
        if self.playback.as_ref().is_some_and(|p| p.id == id) {
            self.stop_playback();
        }
        if self.demo {
            self.trashed(id);
            return;
        }
        self.engine.trash(id.to_owned(), path);
    }

    fn trashed(&mut self, id: &str) {
        let index = self.library.iter().position(|r| r.id == id);
        if let Some(i) = index {
            let r = self.library.remove(i);
            self.notify("Moved to the Trash", &r.title, None, false);
        }
        if matches!(&self.screen, Screen::Detail(d) if d == id) {
            self.screen = Screen::Library;
        }
        if !self.demo {
            self.engine.save_library(&self.library);
        }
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

    fn ensure_player(&mut self, id: &str) -> Option<&Player> {
        if self.playback.as_ref().is_none_or(|p| p.id != id) {
            let r = self.library.iter().find(|r| r.id == id)?;
            let player = Player::audio(r.path.clone());
            if let Some(wake) = self.waker.clone() {
                player.set_waker(wake);
            }
            self.playback = Some(Playback { id: id.to_owned(), player });
        }
        self.playback.as_ref().map(|p| &p.player)
    }

    pub fn toggle_play(&mut self, id: &str) {
        if self.demo {
            return;
        }
        let ended = self.playback.as_ref().is_some_and(|p| p.id == id && matches!(p.player.state(), rune::PlayerState::Ended));
        let Some(player) = self.ensure_player(id) else { return };
        if player.is_playing() {
            player.pause();
        } else {
            if ended {
                player.seek(0.0);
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

    // Frame loop

    /// Applies worker results and steps the scope. True when the view must rebuild.
    pub fn poll(&mut self, t: f64, tx: &mut Tx) -> bool {
        self.clock = t;
        let mut changed = false;
        for msg in self.engine.drain() {
            changed = true;
            self.apply(msg, tx);
        }
        let pending = self.icons.values().filter(|i| !i.is_ready()).count();
        if pending != self.icons_pending {
            self.icons_pending = pending;
            changed = true;
        }

        if let Rec::Recording(session) = &mut self.rec {
            let started = *session.started_t.get_or_insert(t);
            let wall = t - started;
            let levels = match &session.capture {
                Some(capture) => {
                    let lv = capture.levels();
                    let from = session.peaks.len();
                    capture.peaks_since(from, &mut session.peaks);
                    session.seconds = lv.seconds;
                    if lv.heard_signal != session.heard || lv.flowing != session.flowing {
                        session.heard = lv.heard_signal;
                        session.flowing = lv.flowing;
                        changed = true;
                    }
                    if let Some(e) = capture.error() {
                        let message = e.to_string();
                        self.stop_recording();
                        self.notify("Recording stopped", &message, None, true);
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
            let lead = (wall - session.seconds).max(0.0);
            session.lag += (lead - session.lag) * 0.02;
            if lead < session.lag {
                session.lag = lead;
            }
            let shown = (wall - session.lag - 0.012).clamp(0.0, session.seconds.max(0.0));
            let size = estimate_bytes(session.draft.format.into(), session.draft.sample_rate, session.seconds);
            // The format already shows in the toolbar's picker, so the live line is rate and size.
            let info = format!("{:.0} kHz · {}", session.draft.sample_rate / 1000.0, format::bytes(size));
            let whole = shown.floor() as u64;
            let tick = whole != session.last_whole_second;
            session.last_whole_second = whole;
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

        if let Some(p) = &self.playback {
            let time = p.player.time();
            if p.player.is_playing() || p.player.is_seeking() {
                tx.wake_after(std::time::Duration::from_millis(16));
            }
            if (time - self.last_play_time).abs() > 1e-3 {
                self.last_play_time = time;
                changed = true;
            }
        }

        if let Some(n) = &self.notice {
            if t >= n.until {
                self.notice = None;
                changed = true;
            } else {
                if n.until.is_finite() {
                    tx.wake_after(std::time::Duration::from_secs_f64((n.until - t).max(0.05)));
                }
            }
        }
        changed
    }

    fn apply(&mut self, msg: Msg, tx: &mut Tx) {
        match msg {
            Msg::Apps(apps) => {
                for p in apps.iter().filter_map(|a| a.app_path.clone()).collect::<Vec<_>>() {
                    self.ensure_icon(&p);
                }
                self.apps = apps;
            }
            Msg::Permission(p) => self.permission = p,
            Msg::Library(mut recordings) => {
                // Keep anything recorded before the index finished loading.
                for r in self.library.drain(..) {
                    if !recordings.iter().any(|x| x.id == r.id) {
                        recordings.push(r);
                    }
                }
                recordings.sort_by_key(|r| std::cmp::Reverse(r.created));
                for p in recordings.iter().flat_map(|r| r.apps.clone()).collect::<Vec<_>>() {
                    self.ensure_icon(&p);
                }
                self.library = recordings;
            }
            Msg::Started(capture) => {
                if let Rec::Starting(draft) = std::mem::replace(&mut self.rec, Rec::Idle) {
                    let mut draft = draft;
                    draft.sample_rate = capture.sample_rate();
                    self.rec = Rec::Recording(Session::new(Some(capture), draft));
                    self.update_tray();
                } else {
                    // Stopped before it started: finalize and forget it.
                    drop(capture);
                }
            }
            Msg::StartFailed(e) => {
                self.rec = Rec::Idle;
                self.notify("Couldn't start recording", &e, None, true);
                self.update_tray();
            }
            Msg::Saved(take) => {
                self.rec = Rec::Idle;
                self.saved(take);
                self.update_tray();
            }
            Msg::SaveFailed(e) => {
                self.rec = Rec::Idle;
                self.notify("The recording couldn't be saved", &e, None, true);
                self.update_tray();
            }
            Msg::Trashed(id) => self.trashed(&id),
            Msg::TrashFailed(e) => self.notify("Couldn't move it to the Trash", &e, None, true),
            Msg::Tray(event) => match event {
                TrayEvent::Activate { .. } => self.toggle_record(tx),
                TrayEvent::Menu(id) if id == "record" => self.toggle_record(tx),
                TrayEvent::Menu(id) if id == "quit" => {
                    self.finish_for_quit();
                    tx.quit();
                }
                _ => {}
            },
        }
    }

    pub fn update_tray(&self) {
        let Some(tray) = &self.tray else { return };
        let (title, label) = match &self.rec {
            Rec::Recording(s) => (format::clock(s.seconds), "Stop Recording"),
            Rec::Starting(_) => ("…".to_owned(), "Starting…"),
            Rec::Stopping(_) => ("…".to_owned(), "Saving…"),
            Rec::Idle => (String::new(), "Start Recording"),
        };
        tray.set_title(title);
        tray.set_menu(crate::tray::menu(label, matches!(self.rec, Rec::Idle | Rec::Recording(_))));
        let _ = tray.set_icon(crate::tray::icon(self.is_recording()));
    }

    /// Finalizes a running capture before the process ends.
    pub fn finish_for_quit(&mut self) {
        if let Rec::Recording(session) = std::mem::replace(&mut self.rec, Rec::Idle)
            && let Some(capture) = session.capture
                && let Ok(done) = capture.stop() {
                    let bytes = std::fs::metadata(&done.path).map_or(0, |m| m.len());
                    let take = Recording {
                        path: done.path,
                        seconds: done.seconds,
                        sample_rate: done.sample_rate,
                        bytes,
                        wave: library::wave_from_peaks(&done.peaks),
                        silent: !done.heard_signal,
                        ..session.draft
                    };
                    self.library.insert(0, take);
                    let _ = library::save(&self.library);
                }
    }
}

impl Session {
    pub fn new(capture: Option<Box<Capture>>, draft: Recording) -> Self {
        Session {
            capture,
            draft,
            started_t: None,
            peaks: Vec::new(),
            seconds: 0.0,
            heard: false,
            flowing: false,
            lag: 0.0,
            last_whole_second: 0,
        }
    }

    /// Scripted takes start this many seconds in.
    pub fn backdate(&mut self, t: f64) {
        self.started_t = Some(-t);
    }
}

/// Rough file size so far, for the line under the timer.
pub fn estimate_bytes(format: Format, sample_rate: f64, seconds: f64) -> u64 {
    let per_second = match format {
        Format::Aac => 32_000.0,
        Format::Alac => sample_rate * 2.0 * 3.0 * 0.55,
        Format::Wav => sample_rate * 2.0 * 3.0,
    };
    (per_second * seconds) as u64
}
