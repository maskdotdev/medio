//! The menu-bar item: a record dot that shows the elapsed time.
//! A click brings Medio forward; the secondary click opens the menu, which starts and stops.

use crate::engine::{Msg, Post};
use rune::{Tray, TrayIcon, TrayItem, TraySpec};

const SIZE: u32 = 36;

/// A ring with a dot (template, tinted by macOS), or a solid red dot while recording. With a
/// failure still standing, the ring breaks at its top right for a badge, as a mail count sits
/// on an icon, so the item says "look at me" without opening it.
pub fn icon(recording: bool, alert: bool) -> TrayIcon {
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let c = SIZE as f32 / 2.0;
    let badge = (SIZE as f32 - 7.0, 7.0);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((px - c).powi(2) + (py - c).powi(2)).sqrt();
            let cover = |d: f32, inner: f32, outer: f32| ((d - inner + 0.5).clamp(0.0, 1.0)) * ((outer - d + 0.5).clamp(0.0, 1.0));
            let i = ((y * SIZE + x) * 4) as usize;
            if recording {
                let a = cover(d, -1.0, 13.0);
                rgba[i..i + 4].copy_from_slice(&[255, 59, 48, (a * 255.0) as u8]);
            } else {
                let mut a = cover(d, 13.0, 16.0).max(cover(d, -1.0, 8.0));
                if alert {
                    let b = ((px - badge.0).powi(2) + (py - badge.1).powi(2)).sqrt();
                    // Clear a moat around the badge, then the badge itself.
                    a = (a * (b - 9.5).clamp(0.0, 1.0)).max(cover(b, -1.0, 6.5));
                }
                rgba[i..i + 4].copy_from_slice(&[0, 0, 0, (a * 255.0) as u8]);
            }
        }
    }
    TrayIcon::rgba(SIZE, SIZE, rgba).template(!recording)
}

/// `alert` is what Medio is still showing until it's dismissed, and whether it's a failure,
/// which is marked "⚠︎": it heads the menu, and choosing it opens Medio.
/// The recording shortcut is in the item's tooltip: a tray item has no key equivalent to show
/// it right-aligned, and spaces in the title would read as part of its name.
/// `fix` is the step that unblocks recording ("Choose Apps…"), shown under a dimmed Start.
/// `folder` names the folder its item opens, as the Library's menu does (`State::tray_folder`).
pub fn menu(record_label: &str, enabled: bool, fix: Option<&str>, alert: Option<(&str, bool)>, folder: &str) -> Vec<TrayItem> {
    let mut items = Vec::new();
    if let Some((alert, failed)) = alert {
        items.push(TrayItem::action("alert", if failed { format!("⚠︎ {alert}") } else { alert.to_owned() }));
        items.push(TrayItem::Separator);
    }
    items.push(TrayItem::action("record", record_label).enabled(enabled && fix.is_none()));
    items.extend(fix.map(|fix| TrayItem::action("record-fix", fix)));
    items.extend([
        TrayItem::Separator,
        TrayItem::action("show", "Show Medio"),
        TrayItem::action("folder", folder),
        TrayItem::action("settings", "Settings…"),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit Medio"),
    ]);
    items
}

/// What hovering the item says: a standing failure first, then the shortcut, when there is one.
pub fn tooltip(hotkey: Option<&str>, alert: Option<&str>) -> String {
    let keys = hotkey.map(|keys| format!("{keys} starts or stops recording"));
    match (alert, keys) {
        (Some(alert), Some(keys)) => format!("Medio · {alert} · {keys}"),
        (Some(alert), None) => format!("Medio · {alert}"),
        (None, Some(keys)) => format!("Medio · {keys}"),
        (None, None) => "Medio".to_owned(),
    }
}

/// Must run on the main thread (setup does).
pub fn create(post: Post, hotkey: Option<&str>) -> Option<Tray> {
    let spec = TraySpec::new("com.medio.app", "Medio", icon(false, false)).tooltip(tooltip(hotkey, None)).menu(menu("Start Recording", true, None, None, "Open Recordings Folder"));
    match Tray::new(spec, move |event| post.send(Msg::Tray(event))) {
        Ok(tray) => Some(tray),
        Err(e) => {
            eprintln!("medio: no menu-bar item: {e}");
            None
        }
    }
}
