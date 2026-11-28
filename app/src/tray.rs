//! The menu-bar item: a record button that shows the elapsed time.
//! A click starts or stops; the secondary click opens the menu.

use crate::engine::{Msg, Post};
use rune::{Tray, TrayIcon, TrayItem, TraySpec};

const SIZE: u32 = 36;

/// A ring with a dot (template, tinted by macOS), or a solid red dot while recording.
pub fn icon(recording: bool) -> TrayIcon {
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let c = SIZE as f32 / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let d = (dx * dx + dy * dy).sqrt();
            let cover = |inner: f32, outer: f32| ((d - inner + 0.5).clamp(0.0, 1.0)) * ((outer - d + 0.5).clamp(0.0, 1.0));
            let i = ((y * SIZE + x) * 4) as usize;
            if recording {
                let a = cover(-1.0, 13.0);
                rgba[i..i + 4].copy_from_slice(&[255, 59, 48, (a * 255.0) as u8]);
            } else {
                let a = cover(13.0, 16.0).max(cover(-1.0, 8.0));
                rgba[i..i + 4].copy_from_slice(&[0, 0, 0, (a * 255.0) as u8]);
            }
        }
    }
    TrayIcon::rgba(SIZE, SIZE, rgba).template(!recording)
}

pub fn menu(record_label: &str, enabled: bool) -> Vec<TrayItem> {
    vec![
        TrayItem::action("record", record_label).enabled(enabled),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit Medio"),
    ]
}

/// Must run on the main thread (setup does).
pub fn create(post: Post) -> Option<Tray> {
    let spec = TraySpec::new("com.medio.app", "Medio", icon(false))
        .tooltip("Medio: click to record what your Mac plays")
        .menu(menu("Start Recording", true));
    match Tray::new(spec, move |event| post.send(Msg::Tray(event))) {
        Ok(tray) => Some(tray),
        Err(e) => {
            eprintln!("medio: no menu-bar item: {e}");
            None
        }
    }
}
