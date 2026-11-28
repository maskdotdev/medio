//! Medio: a personal media tool. v1 records what the Mac plays, from every app or a few.

mod demo;
mod engine;
mod format;
mod library;
mod state;
mod tray;
mod ui;

use rune::{AppSpec, Chrome, Key, KeyEvent, Tx};
use state::{Screen, State};

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if rune_kit::shell::is_sidebar_toggle(ev) {
        s.sidebar.toggle();
        return true;
    }
    if s.confirm_trash.is_some() {
        match ev.key {
            Key::Escape => s.confirm_trash = None,
            Key::Enter => {
                if let Some(id) = s.confirm_trash.clone() {
                    s.trash(&id);
                }
            }
            _ => return false,
        }
        return true;
    }
    if ev.is_command('1') {
        s.open(Screen::Record);
        return true;
    }
    if ev.is_command('2') {
        s.open(Screen::Library);
        return true;
    }
    if ev.is_command('r') && !ev.mods.alt && !ev.mods.shift {
        s.toggle_record(tx);
        return true;
    }
    let detail = match &s.screen {
        Screen::Detail(id) => Some(id.clone()),
        _ => None,
    };
    match (&ev.key, detail) {
        (Key::Text(t), Some(id)) if t == " " => s.toggle_play(&id),
        (Key::Left, Some(id)) => s.skip(&id, -5.0),
        (Key::Right, Some(id)) => s.skip(&id, 5.0),
        (Key::Command('\u{8}'), Some(id)) | (Key::Backspace, Some(id)) if ev.mods.cmd => s.confirm_trash = Some(id),
        (Key::Enter, Some(id)) => s.start_rename(&id, state::RenameAt::Title),
        (Key::Escape, Some(_)) => s.open(Screen::Library),
        (Key::Escape, None) if s.format_open => s.format_open = false,
        _ => return false,
    }
    true
}

fn main() {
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
            ("empty", demo::scene_empty),
        ],
        setup: Some(state::setup),
        poll: Some(|s, t, tx| s.poll(t, tx)),
        on_key: Some(on_key),
        ..AppSpec::new("Medio", (1080.0, 720.0), state::init, ui::view)
    };
    rune::App::new(spec)
        .chrome(Chrome { full_size_content: true, traffic_lights: Some((16.0, 25.0)), drag_regions: true })
        .global_shortcut("alt+cmd+r", |s, tx| s.toggle_record(tx))
        .on_quit(|s, _| s.finish_for_quit())
        .run();
}
