//! Medio's window: a sidebar of places and recent takes beside one page.

mod detail;
mod icons;
mod library;
mod record;
mod sidebar;
mod wave;

use crate::state::{Screen, State};
use rune::{Color, Cx, El, Image, Spring, TextStyle, col, el, oklch, row, text};
use rune_kit::shell::{PaneMotion, SidebarToggle, SplitView, Toolbar};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Kit, Toast, ToastRegion};

pub use icons::*;

/// Kit tokens plus Medio's own colours.
pub struct Look {
    pub k: Kit,
    /// The record red, Medio's one accent.
    pub red: Color,
    pub red_soft: Color,
    pub red_line: Color,
    pub card: Color,
    pub card_line: Color,
    pub well: Color,
    pub wave_rest: Color,
    pub wave_played: Color,
}

impl Look {
    pub fn new(dark: bool) -> Look {
        let k = Kit::neutral(dark);
        let red = if dark { oklch(0.665, 0.205, 26.0) } else { oklch(0.6, 0.215, 27.0) };
        Look {
            red,
            red_soft: red.alpha(if dark { 0.14 } else { 0.09 }),
            red_line: red.alpha(if dark { 0.5 } else { 0.42 }),
            card: if dark { k.c.layer_01 } else { oklch(0.985, 0.002, 270.0) },
            card_line: k.c.border_weak,
            well: if dark { oklch(0.17, 0.004, 270.0) } else { oklch(0.965, 0.003, 270.0) },
            wave_rest: k.c.text_faint.alpha(if dark { 0.55 } else { 0.5 }),
            wave_played: k.c.text_base,
            k,
        }
    }

    pub fn tnum(&self, size: f32, weight: f32) -> TextStyle {
        TextStyle::new(size, weight).features("'tnum' 1")
    }

    pub fn card(&self) -> El {
        col().w_full().radius(self.k.radius.lg).fill(self.card).border(1.0, self.card_line)
    }
}

/// An app's Finder icon, or a lettered tile while it loads or when it has none.
pub fn app_icon(s: &State, l: &Look, path: Option<&std::path::Path>, name: &str, size: f32) -> El {
    let image: Option<&Image> = path.and_then(|p| s.icon(p)).filter(|i| i.is_ready() && i.error().is_none());
    match image {
        Some(img) => el().size(size, size).pixels(img.pixels()),
        None => {
            let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
            row()
                .size(size, size)
                .radius(size * 0.24)
                .center()
                .fill(l.k.c.layer_03)
                .child(text(initial).font(TextStyle::new(size * 0.48, 600.0)).color(l.k.c.text_muted))
        }
    }
}

/// The tile for a recording: its app's icon, or a Mac or waveform glyph.
pub fn source_tile(s: &State, l: &Look, r: &crate::library::Recording, size: f32) -> El {
    match r.apps.first() {
        Some(p) => app_icon(s, l, Some(p), &r.source, size),
        None => row()
            .size(size, size)
            .radius(size * 0.24)
            .center()
            .fill(l.red_soft)
            .child(rune::icon(&DISPLAY, size * 0.55).color(l.red)),
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = Look::new(cx.system_dark());
    let k = &l.k;
    let mut layer = Vec::new();

    let (title, trailing, body) = match &s.screen {
        Screen::Record => ("Record".to_owned(), record::toolbar(s, &l, &mut layer), record::view(s, &l)),
        Screen::Library => ("Library".to_owned(), library::toolbar(s, &l), library::view(s, &l)),
        Screen::Detail(_) => match s.recording() {
            Some(r) => (r.title.clone(), detail::toolbar(s, r, &l), detail::view(s, r, &l, cx)),
            None => ("Library".to_owned(), library::toolbar(s, &l), library::view(s, &l)),
        },
    };

    let split = SplitView::new(body)
        .sidebar(&s.sidebar, |s: &mut State| &mut s.sidebar, sidebar::view(s, &l))
        .toolbar(Toolbar::new().title(title).trailing(trailing))
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        .sidebar_padding(18.0, 10.0)
        .sidebar_toggle(SidebarToggle::new().size(ControlSize::Large).past_lights(16.0).edge(18.0).gap(4.0).in_header())
        .pane_motion(PaneMotion::new().spring(Spring::new(0.3, 0.0)).scale_with_width(480.0, 0.15, 0.3).fade_tail(0.15))
        .reduced_motion(cx.is_reduced_motion())
        .build(k);

    if let Some(n) = &s.notice {
        let mut toast = Toast::new("notice", n.title.clone()).description(n.detail.clone());
        toast = if n.error { toast.icon(k, &WARNING) } else { toast.icon(k, &rune_kit::glyphs::CHECK) };
        if let Some(id) = n.id.clone() {
            let (a, b) = (id.clone(), id);
            toast = toast
                .action(k, "Open", true, move |s: &mut State, _| {
                    s.notice = None;
                    s.open(Screen::Detail(a.clone()));
                })
                .action(k, "Show in Finder", false, move |s: &mut State, tx| {
                    if let Some(r) = s.library.iter().find(|r| r.id == b) {
                        let _ = tx.reveal_path(&r.path);
                    }
                    s.notice = None;
                });
        }
        let toast = toast.on_close(|s: &mut State| s.notice = None).build(k);
        layer.push(ToastRegion::new().toast(toast).build(k));
    }

    if let Some(id) = &s.confirm_trash {
        let title = s.library.iter().find(|r| &r.id == id).map_or(String::new(), |r| r.title.clone());
        let id = id.clone();
        Dialog::new("trash", format!("Move “{title}” to the Trash?"))
            .open(true)
            .description("The audio file goes to the Trash, so you can put it back from Finder.")
            .width(400.0)
            .child(
                row()
                    .w_full()
                    .justify_end()
                    .gap(8.0)
                    .child(
                        Button::new("Cancel")
                            .variant(ButtonVariant::Ghost)
                            .on_press(|s: &mut State| s.confirm_trash = None)
                            .build(k)
                            .key("trash-cancel"),
                    )
                    .child(
                        Button::new("Move to Trash")
                            .variant(ButtonVariant::Danger)
                            .on_press(move |s: &mut State| s.trash(&id))
                            .build(k)
                            .key("trash-confirm"),
                    ),
            )
            .on_close(|s: &mut State| s.confirm_trash = None)
            .build(k, &mut layer);
    }

    rune_kit::root(split, layer)
}
