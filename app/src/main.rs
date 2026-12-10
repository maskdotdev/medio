//! Medio: a personal media tool. Records what the Mac plays, or its screen, from every app or a few.

mod demo;
mod engine;
mod format;
mod library;
mod listen;
mod login;
mod prefs;
mod settings;
mod state;
mod tray;
mod trim;
mod ui;

use rune::{AppHandle, AppSpec, Chrome, Key, KeyEvent, MenuItem, ShortcutError, ShortcutId, Tx, WindowHandle, WindowOptions, WindowSpec};
use settings::Settings;
use state::{Screen, State};
use std::cell::{Cell, RefCell};

thread_local! {
    static APP: RefCell<Option<AppHandle<State>>> = const { RefCell::new(None) };
    static SETTINGS: RefCell<Option<(AppHandle<Settings>, WindowHandle)>> = const { RefCell::new(None) };
    /// The registration behind the recording shortcut, released when another replaces it.
    static HOTKEY: Cell<Option<ShortcutId>> = const { Cell::new(None) };
}

/// Runs `f` on the main window's state, from the Settings window.
pub fn update_main(f: impl FnOnce(&mut State, &mut Tx) + Send + 'static) {
    APP.with(|a| {
        if let Some(app) = a.borrow().as_ref() {
            app.update(f);
        }
    });
}

/// Runs `f` on the Settings window's state, from the main window.
pub fn update_settings(f: impl FnOnce(&mut Settings, &mut Tx) + Send + 'static) {
    SETTINGS.with(|w| {
        if let Some((app, _)) = w.borrow().as_ref() {
            app.update(f);
        }
    });
}

/// Medio › Settings…: shows the window, reading Login Items afresh.
pub fn open_settings() {
    SETTINGS.with(|w| {
        if let Some((app, window)) = w.borrow().as_ref() {
            app.update(|s, _| s.refresh());
            window.open();
            app.activate("");
        }
    });
}

/// Settings, at the Change… button of the folder a take couldn't start in, with why in its row.
pub fn open_settings_at(kind: prefs::Kind, why: String) {
    SETTINGS.with(|w| {
        if let Some((app, window)) = w.borrow().as_ref() {
            app.update(move |s, tx| {
                s.refresh();
                s.problem = Some(settings::Problem::Folder(kind, why));
                tx.focus(if kind == prefs::Kind::Audio { "audio-folder-change" } else { "screen-folder-change" }, true);
            });
            window.open();
            app.activate("");
        }
    });
}

/// Makes `shortcut` start and stop recording from any app, then lets the old one go, so a
/// refused chord leaves the old one working.
pub fn bind_shortcut(shortcut: Option<&rune::Shortcut>) -> Result<(), ShortcutError> {
    APP.with(|a| {
        let a = a.borrow();
        let Some(app) = a.as_ref() else { return Ok(()) };
        let new = match shortcut {
            Some(chord) => Some(app.register_shortcut(chord.clone(), |s: &mut State, tx: &mut Tx| s.toggle_record(tx))?),
            None => None,
        };
        if let Some(old) = HOTKEY.with(|h| h.replace(new)) {
            let _ = app.unregister_shortcut(old);
        }
        Ok(())
    })
}

/// Brings the window forward, as a click on the menu-bar item does.
pub fn show_window() {
    APP.with(|a| {
        if let Some(app) = a.borrow().as_ref() {
            app.activate("");
        }
    });
}

/// What the menus reflect: titles that flip, and items that only work with a take open.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MenuState {
    /// What the record item says, and whether it can act: not while a take starts or saves.
    pub record: Phase,
    /// The shortcut that records from any app, which the record item shows as its own.
    pub hotkey: Option<rune::Shortcut>,
    /// Why Start can't work now, as the item that fixes it says it ("Choose Apps…"): Start is
    /// greyed out and that item follows it, opening the Record page on the control that fixes it.
    pub blocked: Option<String>,
    /// A trashed take that Undo can put back: whether it only left the Library, its file away.
    pub undo: Option<bool>,
    pub take: bool,
    /// The take's file isn't where it was saved: what acts on the file is off, and Move to Trash
    /// only takes it off the list.
    pub away: bool,
    /// Away, its file is still in its place, which Finder can show: only Medio can't read it.
    pub there: bool,
    /// The take is kept in a temporary folder, Stop or a launch couldn't move it out of: Move
    /// Again is in the File menu, under Show in Finder.
    pub staged: bool,
    /// Its Move Again is on its way: the item says "Moving…", dimmed, and Rename and Move to
    /// Trash wait for it, as in its context menu.
    pub moving: bool,
    /// Its file is being renamed, on a disk slow to answer: Rename, Move Again and Move to Trash
    /// wait for it, dimmed, as for a move.
    pub renaming: bool,
    /// Edit › Trim can start on the take: its file is here, and it isn't being trimmed already.
    pub trim: bool,
    pub playing: bool,
    pub sidebar: bool,
    /// A failure has details to copy: Help › Copy Last Error Details.
    pub error: bool,
}

/// Where the recorder is, as the File menu and menu-bar item name it.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Starting,
    Recording,
    Saving,
    /// A quit is on its way: a new take would be thrown away as it started.
    Quitting,
}

impl Phase {
    pub fn title(self) -> &'static str {
        match self {
            Phase::Idle => "Start Recording",
            Phase::Starting => "Starting…",
            Phase::Recording => "Stop Recording",
            Phase::Saving => "Saving…",
            Phase::Quitting => "Quitting…",
        }
    }

    /// Start and Stop act; Starting and Saving only report.
    pub fn acts(self) -> bool {
        matches!(self, Phase::Idle | Phase::Recording)
    }
}

/// What Edit › Undo would put back, which its title names, as in Finder.
static UNDO_TRASH: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Rebuilds the menus when what they reflect changes.
pub fn sync_menus(m: MenuState) {
    thread_local! {
        static SHOWN: RefCell<MenuState> = RefCell::new(MenuState { sidebar: true, ..MenuState::default() });
    }
    if SHOWN.with(|c| *c.borrow() == m) {
        return;
    }
    SHOWN.with(|c| *c.borrow_mut() = m.clone());
    // The standard Undo item sends ⌘Z to the window, where `on_key` puts the take back; only its
    // title needs to say so, and the menu bar takes labels when the menus are set.
    UNDO_TRASH.store(match m.undo { None => 0, Some(false) => 1, Some(true) => 2 }, std::sync::atomic::Ordering::Relaxed);
    APP.with(|a| {
        if let Some(app) = a.borrow().as_ref() {
            let _ = app.set_menu(menus(m));
        }
    });
}

fn detail_id(s: &State) -> Option<String> {
    match &s.screen {
        Screen::Detail(id) => Some(id.clone()),
        _ => None,
    }
}

fn shortcut(keys: &str) -> rune::Shortcut {
    keys.parse().expect("a valid shortcut")
}

fn skip(s: &mut State, by: f64) {
    if let Some(id) = detail_id(s) {
        s.skip(&id, by);
    }
}

/// File, Edit, View and Controls items. Each lets the window's own keys go first, so a text
/// field keeps ⌘⌫, ⌘Z, Space and the arrows while it's editing.
fn menus(m: MenuState) -> Vec<MenuItem<State>> {
    vec![
        MenuItem::new("Settings…", |_: &mut State, _: &mut Tx| open_settings()).id("settings").key_equivalent(shortcut("mod+comma")),
        // The shortcut shown is the one that works from any app; macOS hands that chord to the
        // hot key before any menu sees it. Without one, ⌘R works while Medio is in front.
        MenuItem::new(m.record.title(), |s: &mut State, tx: &mut Tx| s.toggle_record(tx))
            .id("record")
            .menu("File")
            .enabled(m.record.acts() && m.blocked.is_none())
            .key_equivalent(m.hotkey.clone().unwrap_or_else(|| shortcut("mod+r")))
            .keys_first(),
    ]
    .into_iter()
    .chain(m.blocked.map(|fix| {
        MenuItem::new(fix, |s: &mut State, tx: &mut Tx| s.fix_blocker(tx))
        .id("record-fix")
        .menu("File")
    }))
    .chain([
        MenuItem::separator().menu("File"),
        MenuItem::new("Show in Finder", |s: &mut State, tx: &mut Tx| {
            if let Some(id) = detail_id(s) {
                s.reveal_take(&id, tx);
            }
        })
        .id("reveal")
        .menu("File")
        .enabled(m.take && (!m.away || m.there))
        .key_equivalent(shortcut("mod+shift+r"))
        .keys_first(),
        MenuItem::new("Copy Path", |s: &mut State, tx: &mut Tx| {
            if let Some(id) = detail_id(s) {
                s.copy_path(&id, tx);
            }
        })
        .id("copy-path")
        .menu("File")
        .enabled(m.take && (!m.away || m.there) && !m.moving && !m.renaming)
        .key_equivalent(shortcut("mod+alt+c"))
        .keys_first(),
    ])
    .chain(m.staged.then(|| {
        MenuItem::new(if m.moving { "Moving…" } else { "Move Again" }, |s: &mut State, _: &mut Tx| {
            if let Some(id) = detail_id(s) {
                s.move_out(&id);
            }
        })
        .id("move-again")
        .menu("File")
        .enabled(!m.moving && !m.renaming)
    }))
    .chain([
        MenuItem::new("Rename", |s: &mut State, tx: &mut Tx| {
            if let Some(id) = detail_id(s) {
                s.rename_title(&id, tx);
            }
        })
        .id("rename")
        .menu("File")
        .enabled(m.take && !m.moving && !m.renaming),
    ])
    .chain(m.away.then(|| {
        MenuItem::new("Locate Recording…", |s: &mut State, tx: &mut Tx| {
            if let Some(id) = detail_id(s) {
                s.locate(&id, tx);
            }
        })
        .id("locate")
        .menu("File")
    }))
    .chain([
        MenuItem::new(if m.away { "Remove from Library" } else { "Move to Trash" }, |s: &mut State, _: &mut Tx| {
            if let Some(id) = detail_id(s) {
                s.trash(&id);
            }
        })
        .id("trash")
        .menu("File")
        .enabled(m.take && !m.moving && !m.renaming)
        .key_equivalent(shortcut("mod+backspace"))
        .keys_first(),
        // Takes in a folder the Library doesn't look in (an old one, or another disk), found
        // again by the entry each carries.
        MenuItem::separator().menu("File"),
        MenuItem::new("Add Recordings from Folder…", |s: &mut State, tx: &mut Tx| s.find_recordings(tx)).id("find-takes").menu("File"),
        MenuItem::new("Find", |s: &mut State, tx: &mut Tx| {
            s.open(Screen::Library);
            tx.focus("library-search", true);
        })
        .id("find")
        .menu("Edit")
        .key_equivalent(shortcut("mod+f"))
        .keys_first(),
        MenuItem::separator().menu("Edit"),
        MenuItem::new("Trim…", |s: &mut State, tx: &mut Tx| {
            if let Some(id) = detail_id(s) {
                s.start_trim(&id, tx);
            }
        })
        .id("trim")
        .menu("Edit")
        .enabled(m.trim)
        .key_equivalent(shortcut("mod+t"))
        .keys_first(),
        MenuItem::new("Record", |s: &mut State, _: &mut Tx| s.open(Screen::Record)).id("go-record").menu("View").key_equivalent(shortcut("mod+1")).keys_first(),
        MenuItem::new("Library", |s: &mut State, _: &mut Tx| s.open(Screen::Library)).id("go-library").menu("View").key_equivalent(shortcut("mod+2")).keys_first(),
        MenuItem::new("Back", |s: &mut State, tx: &mut Tx| s.back_to_library(tx))
        .id("back")
        .menu("View")
        .enabled(m.take)
        .key_equivalent(shortcut("mod+["))
        .keys_first(),
        MenuItem::separator().menu("View"),
        MenuItem::new(if m.sidebar { "Hide Sidebar" } else { "Show Sidebar" }, |s: &mut State, _: &mut Tx| s.sidebar.toggle())
            .id("sidebar")
            .menu("View")
            .key_equivalent(shortcut("ctrl+mod+s"))
            .keys_first(),
        MenuItem::new(if m.playing { "Pause" } else { "Play" }, |s: &mut State, _: &mut Tx| {
            if let Some(id) = detail_id(s) {
                s.toggle_play(&id);
            }
        })
        .id("play")
        .menu("Controls")
        .enabled(m.take && !m.away)
        .key_equivalent(shortcut("space"))
        .keys_first(),
        MenuItem::separator().menu("Controls"),
        MenuItem::new("Skip Back 5 Seconds", |s: &mut State, _: &mut Tx| skip(s, -ui::NUDGE))
            .id("back-5")
            .menu("Controls")
            .enabled(m.take && !m.away)
            .key_equivalent(shortcut("left"))
            .keys_first(),
        MenuItem::new("Skip Forward 5 Seconds", |s: &mut State, _: &mut Tx| skip(s, ui::NUDGE))
            .id("forward-5")
            .menu("Controls")
            .enabled(m.take && !m.away)
            .key_equivalent(shortcut("right"))
            .keys_first(),
        MenuItem::new("Skip Back 15 Seconds", |s: &mut State, _: &mut Tx| skip(s, -ui::SKIP))
            .id("back-15")
            .menu("Controls")
            .enabled(m.take && !m.away)
            .key_equivalent(shortcut("shift+left"))
            .keys_first(),
        MenuItem::new("Skip Forward 15 Seconds", |s: &mut State, _: &mut Tx| skip(s, ui::SKIP))
            .id("forward-15")
            .menu("Controls")
            .enabled(m.take && !m.away)
            .key_equivalent(shortcut("shift+right"))
            .keys_first(),
        MenuItem::new("Copy Last Error Details", |s: &mut State, tx: &mut Tx| {
            if let Some(details) = s.last_error.clone() {
                tx.copy(details);
                tx.announce("Error details copied", rune::LiveRegion::Polite);
            }
        })
        .id("copy-error")
        .menu("Help")
        .enabled(m.error),
    ])
    .collect()
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // "Stop recording and quit?": Return is its default button, Esc its Cancel. With Cancel
    // chosen by Tab, Return is Cancel: a take is never stopped by a key that looks like keeping it.
    if s.quit_ask && s.is_recording() {
        match ev.key {
            Key::Enter if tx.focused() == Some("quit-cancel") => s.cancel_quit_ask(true, tx),
            Key::Enter => s.confirm_quit(tx),
            Key::Escape => s.cancel_quit_ask(true, tx),
            _ => return false,
        }
        return true;
    }
    // Locate's "Use this file?": Return is its default, Choose Another…, or the button Tab chose;
    // Esc is Cancel. Nothing else reaches the page under it.
    if s.use_ask.is_some() && !s.quit_ask {
        match ev.key {
            Key::Enter if tx.focused() == Some("use-cancel") => s.cancel_use(true, tx),
            Key::Enter => s.answer_use(tx.focused() == Some("use-this"), tx),
            Key::Escape => s.cancel_use(true, tx),
            _ => return false,
        }
        return true;
    }
    // Focus on its way to a toast's button still fading in: Space and Return wait for it, rather
    // than press the page under it, as Space plays a take's.
    if s.toast_waits() && !ev.mods.cmd && (ev.key == Key::Enter || matches!(&ev.key, Key::Text(t) if t == " ")) {
        return true;
    }
    if rune_kit::shell::is_sidebar_toggle(ev) {
        s.sidebar.toggle();
        return true;
    }
    // Return presses a focused button, as everywhere in Medio's window: the kit's sidebar toggle
    // doesn't take it itself, and on a take's page it would reach the page's Rename.
    if ev.key == Key::Enter && !ev.mods.cmd && tx.focused() == Some("sidebar-toggle") {
        s.sidebar.toggle();
        return true;
    }
    // Trimming, ⌘Z steps back through the trim first; with none to step back, it undoes a Trash.
    if ev.is_command('z') && !ev.mods.shift && s.renaming.is_none() && s.trim_undo() {
        return true;
    }
    if ev.is_command('z') && !ev.mods.shift && s.undo.is_some() && s.restoring.is_none() && s.renaming.is_none() {
        s.undo_trash(tx);
        return true;
    }
    if ev.is_command('[') {
        s.back_to_library(tx);
        return true;
    }
    if ev.key == Key::Escape {
        if s.quality_open || s.display_open {
            s.close_popups();
            return true;
        }
        // A toast's words opened with Details close first, as a disclosure does.
        if let Some(title) = s.notice_open.clone().filter(|_| s.notice_details_open()) {
            s.toggle_notice_details(&title);
            ui::keep_notice_focus(tx);
            return true;
        }
        // A pending quit is the most urgent thing Esc can answer: its notice is the one way
        // to cancel it, wherever Medio is. Closed as its Cancel Quit closes it: focus in it goes
        // back to the page, not to the window's first control.
        if s.quitting {
            match s.notice.as_ref().is_some_and(|n| n.action == Some(state::NoticeAction::CancelQuit)) {
                true => s.close_toast(state::Shown::Passing, tx),
                false => s.cancel_quit(),
            }
            return true;
        }
        // Then the toast in sight, as its close box closes it, focus in it going back where it
        // came from: the nearest layer first, as the words it opened did. Then a take's page.
        if let Some(shown) = s.scope.toast.get() {
            s.close_toast(shown, tx);
            return true;
        }
        // Marking a part to cut stops first, then the trim is cancelled, before its page is
        // left; one being saved waits.
        if s.trim_stop_marking() {
            return true;
        }
        if s.trim.is_some() {
            s.cancel_trim(tx);
            return true;
        }
        if detail_id(s).is_some() {
            s.back_to_library(tx);
            return true;
        }
        return false;
    }
    let Some(id) = detail_id(s) else { return false };
    // ⌥⌘C is File › Copy Path's.
    if ev.is_command('c') && !ev.mods.shift && !ev.mods.alt && s.renaming.is_none() {
        s.copy_take(&id, tx);
        return true;
    }
    // A take whose file is away has nothing to play: Space presses its page's first button, which
    // finds its file, or lets Medio read it.
    let away = s.library.iter().any(|r| r.id == id && r.gone.is_some());
    // Trimming: I and O put an end at the playhead, X marks a part (a click, or Return at the
    // playhead, at each end), ⌫ cuts the part chosen, [ and ] play it slower and faster (the
    // whole take, with none chosen), Return saves it as a new take. The title's field, while it
    // edits, keeps its keys.
    if let Some(marking) = s.trimming(&id).filter(|_| s.renaming.is_none()).map(|t| t.marking.is_some()) {
        let plain = !ev.mods.cmd && !ev.mods.ctrl;
        match &ev.key {
            Key::Text(t) if plain && t.eq_ignore_ascii_case("i") => s.trim_end_here(true),
            Key::Text(t) if plain && t.eq_ignore_ascii_case("o") => s.trim_end_here(false),
            Key::Text(t) if plain && t.eq_ignore_ascii_case("x") => s.trim_toggle_marking(),
            Key::Text(t) if plain && t == "[" => return s.trim_speed_step(-1),
            Key::Text(t) if plain && t == "]" => return s.trim_speed_step(1),
            Key::Backspace | Key::Delete if !ev.mods.cmd => return s.trim_cut(),
            Key::Enter if !ev.mods.cmd && marking && matches!(tx.focused(), None | Some("detail-wave")) => {
                s.trim_mark_here();
            }
            Key::Enter if !ev.mods.cmd && matches!(tx.focused(), None | Some("detail-wave")) => s.save_trim(false),
            _ => return on_page_key(s, &id, ev, away, tx),
        }
        return true;
    }
    on_page_key(s, &id, ev, away, tx)
}

/// A key on a take's page: Space plays it, the arrows skip, ⌘⌫ moves it to the Trash and Return
/// renames it.
fn on_page_key(s: &mut State, id: &str, ev: &KeyEvent, away: bool, tx: &mut Tx) -> bool {
    let by = if ev.mods.shift { ui::SKIP } else { ui::NUDGE };
    let trimming = s.trimming(id).is_some();
    let id = id.to_owned();
    match &ev.key {
        Key::Text(t) if t == " " && !ev.mods.cmd && away => s.press_away_lead(&id, tx),
        Key::Text(t) if t == " " && !ev.mods.cmd => s.toggle_play(&id),
        Key::Left | Key::Right if !ev.mods.cmd && away => {}
        Key::Left if !ev.mods.cmd => s.skip(&id, -by),
        Key::Right if !ev.mods.cmd => s.skip(&id, by),
        Key::Backspace if ev.mods.cmd => s.trash(&id),
        // From the page, its title or its wave: a control that has focus and doesn't take Return
        // itself (the sidebar's, a pending Moving…) never renames the take behind it.
        Key::Enter if !ev.mods.cmd && !trimming && matches!(tx.focused(), None | Some("detail-title" | "detail-rename" | "detail-wave")) => s.rename_title(&id, tx),
        _ => return false,
    }
    true
}

fn main() {
    // Paragraphs break as Chromium's text-wrap: pretty does, so none ends on a lone word. Heights
    // don't change: only the last lines' breaks move.
    rune::text::set_pretty_wrap(true);
    let spec = AppSpec {
        min_size: Some((780.0, 560.0)),
        scenes: &[
            ("record", |_| {}),
            ("apps", demo::scene_apps),
            ("recording", demo::scene_recording),
            ("library", demo::scene_library),
            ("detail", demo::scene_detail),
            ("permission", demo::scene_permission),
            ("saved", demo::scene_saved),
            ("last-take", demo::scene_last_take),
            ("last-take-away", demo::scene_last_take_away),
            ("last-take-unread", demo::scene_last_take_unread),
            ("stopped", demo::scene_stopped),
            ("stopped-away", demo::scene_stopped_away),
            ("stopped-take", demo::scene_stopped_take),
            ("stopped-detail", demo::scene_stopped_detail),
            ("trashed", demo::scene_trashed),
            ("undo-waiting", demo::scene_undo_waiting),
            ("look-blocked", demo::scene_look_blocked),
            ("look-blocked-files", demo::scene_look_blocked_files),
            ("look-blocked-two", demo::scene_look_blocked_two),
            ("look-mixed-files", demo::scene_look_mixed_files),
            ("look-unread-files", demo::scene_look_unread_files),
            ("look-changed-files", demo::scene_look_changed_files),
            ("looking", demo::scene_looking),
            ("looking-empty", demo::scene_looking_empty),
            ("library-loading", demo::scene_library_loading),
            ("library-loading-early", demo::scene_library_loading_early),
            ("library-loading-lands", demo::scene_library_loading_lands),
            ("kept-stage", demo::scene_kept_stage),
            ("kept-stage-mac", demo::scene_kept_stage_mac),
            ("kept-moving", demo::scene_kept_moving),
            ("kept-stuck", demo::scene_kept_stuck),
            ("kept-lost", demo::scene_kept_lost),
            ("kept-blocked", demo::scene_kept_blocked),
            ("kept-blocked-let-in", demo::scene_kept_blocked_let_in),
            ("kept-displaced", demo::scene_kept_displaced),
            ("kept-moving-detail", demo::scene_kept_moving_detail),
            ("kept-doubtful", demo::scene_kept_doubtful),
            ("recovered", demo::scene_recovered),
            ("recovered-blocked", demo::scene_recovered_blocked),
            ("recovered-blocked-several", demo::scene_recovered_blocked_several),
            ("recovered-blocked-let-in", demo::scene_recovered_blocked_let_in),
            ("recovered-blocked-let-in-one", demo::scene_recovered_blocked_let_in_one),
            ("recovered-unread", demo::scene_recovered_unread),
            ("recovered-incomplete", demo::scene_recovered_incomplete),
            ("recovered-unsure", demo::scene_recovered_unsure),
            ("recovered-then-failed", demo::scene_recovered_then_failed),
            ("recovered-several", demo::scene_recovered_several),
            ("recovered-two-folders", demo::scene_recovered_two_folders),
            ("empty", demo::scene_empty),
            ("empty-failed", demo::scene_empty_failed),
            ("blocked-apps", demo::scene_blocked_apps),
            ("quality", demo::scene_quality),
            ("screen", demo::scene_screen),
            ("screen-apps", demo::scene_screen_apps),
            ("screen-apps-away", demo::scene_screen_apps_away),
            ("screen-apps-gone", demo::scene_screen_apps_gone),
            ("screen-apps-closed", demo::scene_screen_apps_closed),
            ("screen-recording", demo::scene_screen_recording),
            ("quality-screen", demo::scene_quality_screen),
            ("screen-area", demo::scene_screen_area),
            ("screen-area-shot", demo::scene_screen_area_shot),
            ("quality-area", demo::scene_quality_area),
            ("video-detail", demo::scene_video_detail),
            ("library-recording", demo::scene_library_recording),
            ("library-saving", demo::scene_library_saving),
            ("quit-ask", demo::scene_quit_ask),
            ("screen-apps-narrow", demo::scene_screen_apps_narrow),
            ("library-narrow", demo::scene_library_narrow),
            ("library-search", demo::scene_library_search),
            ("display-gone", demo::scene_display_gone),
            ("library-no-match", demo::scene_library_no_match),
            ("detail-narrow", demo::scene_detail_narrow),
            ("trim", demo::scene_trim),
            ("trim-tall", demo::scene_trim_tall),
            ("trim-marking", demo::scene_trim_marking),
            ("trim-speed", demo::scene_trim_speed),
            ("trim-size", demo::scene_trim_size),
            ("trim-under", demo::scene_trim_under),
            ("video-tall", demo::scene_video_tall),
            ("trim-audio", demo::scene_trim_audio),
            ("trim-sound-size", demo::scene_trim_sound_size),
            ("trim-saving", demo::scene_trim_saving),
            ("record-narrow", demo::scene_record_narrow),
            ("mic", demo::scene_mic),
            ("mic-narrow", demo::scene_mic_narrow),
            ("mic-missing", demo::scene_mic_missing),
            ("mic-permission", demo::scene_mic_permission),
            ("mic-recording", demo::scene_mic_recording),
            ("index-failed", demo::scene_index_failed),
            ("stopped-index-failed", demo::scene_stopped_index_failed),
            ("stopped-index-take", demo::scene_stopped_index_take),
            ("index-take", demo::scene_index_take),
            ("index-found", demo::scene_index_found),
            ("index-found-quit", demo::scene_index_found_quit),
            ("quit-finishing", demo::scene_quit_finishing),
            ("start-failed", demo::scene_start_failed),
            ("take-failed", demo::scene_take_failed),
            ("start-failed-closed", demo::scene_start_failed_closed),
            ("soundless", demo::scene_soundless),
            ("gaps-take", demo::scene_gaps_take),
            ("gaps-detail", demo::scene_gaps_detail),
            ("no-sound-detail", demo::scene_no_sound_detail),
            ("library-away", demo::scene_library_away),
            ("detail-away", demo::scene_detail_away),
            ("video-away", demo::scene_video_away),
            ("locate-unproven", demo::scene_locate_unproven),
            ("locate-refused", demo::scene_locate_refused),
            ("locate-other", demo::scene_locate_other),
            ("locate-unkept", demo::scene_locate_unkept),
            ("detail-unread", demo::scene_detail_unread),
            ("detail-blocked", demo::scene_detail_blocked),
            ("detail-quiet", demo::scene_detail_quiet),
            ("detail-quiet-answers", demo::scene_detail_quiet_answers),
            ("detail-quiet-copy", demo::scene_detail_quiet_copy),
            ("library-quiet", demo::scene_library_quiet),
            ("library-still-reading", demo::scene_library_still_reading),
            ("library-still-reading-empty", demo::scene_library_still_reading_empty),
            ("library-still-reading-long", demo::scene_library_still_reading_long),
            ("recovered-two-shares", demo::scene_recovered_two_shares),
        ],
        setup: Some(state::setup),
        poll: Some(|s, t, tx| s.poll(t, tx)),
        on_key: Some(on_key),
        ..AppSpec::new("Medio", (1080.0, 720.0), state::init, ui::view)
    };
    rune::set_labels(|label| match label {
        rune::Label::Undo => match UNDO_TRASH.load(std::sync::atomic::Ordering::Relaxed) {
            1 => Some("Undo Move to Trash".into()),
            2 => Some("Undo Remove from Library".into()),
            _ => None,
        },
        _ => None,
    });
    let mut app = rune::App::new(spec)
        .chrome(Chrome { full_size_content: true, traffic_lights: Some((16.0, 25.0)), drag_regions: true })
        .on_quit_request(|s, _| s.quit_request())
        .on_quit(|s, _| s.finish_for_quit());
    for item in menus(MenuState { sidebar: true, ..MenuState::default() }) {
        app = app.menu_item(item);
    }
    APP.with(|a| *a.borrow_mut() = Some(app.handle()));
    let window = WindowSpec::new(
        "settings",
        AppSpec { min_size: Some(settings::SIZE), poll: Some(|s: &mut settings::Settings, t, tx| s.poll(t, tx)), ..AppSpec::new("Medio Settings", settings::SIZE, settings::init, settings::view) },
    )
    // Its buttons sit in its title band, as the main window's sit in its toolbar.
    .chrome(Chrome { full_size_content: true, traffic_lights: Some(settings::LIGHTS), drag_regions: true })
    // Not resizable by hand; Medio fits it to what it holds (a save failure's words, a folder's reason).
    .options(WindowOptions { visible: false, resizable: false, min_size: Some(settings::SIZE), ..WindowOptions::default() });
    let settings = app.window(window);
    SETTINGS.with(|w| *w.borrow_mut() = Some(settings));
    app.run();
}
