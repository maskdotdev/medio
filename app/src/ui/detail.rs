//! One take: its waveform to scrub, transport, the file's facts and actions.

use super::wave::Wave;
use super::{BACK, FORWARD, Look, PAUSE, PLAY, REVEAL, SHARE, TRASH, source_tile};
use crate::format;
use crate::library::Recording;
use crate::state::{RenameAt, State};
use rune::{Align, Cx, Drag, DragItem, El, Phase, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, TextInput};
use std::sync::Arc;

const WAVE_H: f32 = 150.0;
const SKIP: f64 = 15.0;

pub fn toolbar(_s: &State, r: &Recording, l: &Look) -> El {
    let k = &l.k;
    let (reveal, trash) = (r.path.clone(), r.id.clone());
    row()
        .gap(2.0)
        .center_y()
        .child(
            IconButton::new(&REVEAL)
                .variant(IconButtonVariant::GhostMuted)
                .label("Show in Finder")
                .help("Show in Finder")
                .on_press_tx(move |_: &mut State, tx| {
                    let _ = tx.reveal_path(&reveal);
                })
                .build(k)
                .key("detail-reveal-top"),
        )
        .child(
            IconButton::new(&TRASH)
                .variant(IconButtonVariant::GhostMuted)
                .label("Move to Trash")
                .help("Move to Trash (⌘⌫)")
                .on_press(move |s: &mut State| s.confirm_trash = Some(trash.clone()))
                .build(k)
                .key("detail-trash-top"),
        )
}

const TITLE: rune::TextStyle = rune::TextStyle::new(21.0, 650.0);
/// A plain kit field insets its text by the kit's field padding (`FieldMetrics::padding_x`,
/// not public); the title field is pulled back by it so the text doesn't move as editing starts.
const FIELD_INSET: f32 = 8.0;

/// The take's title; double-click (or Return) edits it in place.
fn title(s: &State, r: &Recording, l: &Look) -> El {
    let k = &l.k;
    if s.renaming(&r.id, RenameAt::Title) {
        return TextInput::new(&s.rename_edit)
            .plain()
            .text_style(TITLE)
            .height(28.0)
            .width(None)
            .label("Title")
            .on_edit(|s: &mut State| &mut s.rename_edit)
            .on_submit(|s: &mut State, _| s.commit_rename())
            .on_key(|s: &mut State, ev, _| {
                let esc = ev.key == rune::Key::Escape;
                if esc {
                    s.cancel_rename();
                }
                esc
            })
            .on_blur(|s: &mut State, _| s.commit_rename())
            .build(k)
            .key("detail-title-edit")
            .w_full()
            .ml(-FIELD_INSET);
    }
    let id = r.id.clone();
    text(r.title.clone())
        .key("detail-title")
        .font(TITLE)
        .color(k.c.text_strong)
        .truncate()
        .help("Double-click to rename")
        .on_double_press(move |s: &mut State| s.start_rename(&id, RenameAt::Title))
}

fn fact(l: &Look, key: &str, label: &str, value: String) -> El {
    let k = &l.k;
    col()
        .key(format!("fact-{key}"))
        .min_w(0.0)
        .gap(3.0)
        .child(text(label.to_owned()).font(k.ty.text_xsmall).color(k.c.text_faint))
        .child(text(value).font(k.ty.ui_medium).color(k.c.text_base).truncate())
}

pub fn view(s: &State, r: &Recording, l: &Look, _cx: &mut Cx<State>) -> El {
    let k = &l.k;
    let playing = s.playing(&r.id);
    let time = match s.scrub {
        Some(f) => r.seconds * f as f64,
        None => s.play_time(&r.id).min(r.seconds),
    };
    let fraction = if r.seconds > 0.0 { (time / r.seconds) as f32 } else { 0.0 };

    let header = row()
        .key("detail-header")
        .w_full()
        .gap(14.0)
        .center_y()
        .child(source_tile(s, l, r, 48.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(title(s, r, l))
                .child(
                    text(format!("{} · {}", r.source, format::when(r.created, s.now)))
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .truncate(),
                ),
        );

    let levels: Arc<[f32]> = r.levels().into();
    let wave = Wave::new(levels, l.wave_rest).played(fraction, l.wave_played, Some(l.red)).build().w_full().h_full();
    let id = r.id.clone();
    let scrubber = el()
        .key("detail-wave")
        .w_full()
        .h(WAVE_H)
        .cursor(rune::Cursor::Pointer)
        .role("slider")
        .label("Playback position")
        .on_drag(move |s: &mut State, d: &mut Drag, _| {
            let f = if d.w > 0.0 { (d.x / d.w).clamp(0.0, 1.0) } else { 0.0 };
            match d.phase {
                Phase::Down | Phase::Move => {
                    s.scrub = Some(f);
                    s.seek(&id, f, false);
                }
                Phase::Up => {
                    s.scrub = None;
                    s.seek(&id, f, true);
                }
            }
        })
        .child(wave);
    let times = row()
        .key("detail-times")
        .w_full()
        .justify_between()
        .child(text(format::clock(time)).font(l.tnum(12.0, 500.0)).color(k.c.text_muted))
        .child(text(format!("−{}", format::clock((r.seconds - time).max(0.0)))).font(l.tnum(12.0, 500.0)).color(k.c.text_faint).align(Align::End));

    let (back, play, fwd) = (r.id.clone(), r.id.clone(), r.id.clone());
    let skip = |glyph, key: &str, label: &str, f: Box<dyn Fn(&mut State)>| {
        el().key(key.to_owned())
            .size(44.0, 44.0)
            .radius(22.0)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .press_scale(0.94)
            .role("button")
            .label(label.to_owned())
            .help(label.to_owned())
            .on_press(move |s: &mut State| f(s))
            .child(icon(glyph, 30.0).color(k.c.icon_muted).absolute(7.0, 6.0))
            .child(
                text("15")
                    .font(rune::TextStyle::new(8.5, 650.0).features("'tnum' 1"))
                    .color(k.c.text_muted)
                    .align(Align::Center)
                    .w(44.0)
                    .absolute(0.0, 17.0),
            )
    };
    let play_button = row()
        .key("detail-play")
        .size(52.0, 52.0)
        .radius(26.0)
        .center()
        .fill(k.c.text_strong)
        .role("button")
        .label(if playing { "Pause" } else { "Play" })
        .help(if playing { "Pause (Space)" } else { "Play (Space)" })
        .press_scale(0.94)
        .on_press(move |s: &mut State| s.toggle_play(&play))
        .child(if playing {
            icon(&PAUSE, 20.0).color(k.c.page)
        } else {
            icon(&PLAY, 20.0).color(k.c.page).ml(2.0)
        });
    let transport = row()
        .key("transport")
        .w_full()
        .center()
        .gap(22.0)
        .child(skip(&BACK, "detail-back", "Back 15 seconds", Box::new(move |s| s.skip(&back, -SKIP))))
        .child(play_button)
        .child(skip(&FORWARD, "detail-forward", "Forward 15 seconds", Box::new(move |s| s.skip(&fwd, SKIP))));

    let player = l
        .card()
        .key("player")
        .px(20.0)
        .pt(26.0)
        .pb(18.0)
        .gap(10.0)
        .child(scrubber)
        .child(times)
        .child(transport);

    let folder = r.path.parent().map(format::tilde).unwrap_or_default();
    let format_value = match r.format() {
        medio_tap::Format::Aac => "AAC · 256 kbps".to_owned(),
        f => f.label().to_owned(),
    };
    let facts = l
        .card()
        .key("facts")
        .padding(16.0)
        .child(
            el().w_full()
                .equal_columns(4)
                .gap(16.0)
                .child(fact(l, "format", "Format", format_value))
                .child(fact(l, "rate", "Sample rate", format!("{} kHz", trim_khz(r.sample_rate))))
                .child(fact(l, "size", "Size", format::bytes(r.bytes)))
                .child(fact(l, "where", "Location", folder).help(r.path.to_string_lossy().into_owned())),
        );

    let (reveal, trash, drag) = (r.path.clone(), r.id.clone(), r.path.clone());
    let drag_chip = row()
        .key("detail-drag")
        .h(32.0)
        .px(12.0)
        .gap(7.0)
        .center_y()
        .radius(k.radius.md)
        .border(1.0, k.c.border_weak)
        .hover_border(k.c.border_base)
        .cursor(rune::Cursor::Grab)
        .help("Drag into Finder, Mail or Messages")
        .drag_out(move |_: &State| Some(DragItem::new().file(drag.clone())))
        .child(icon(&SHARE, 14.0).color(k.c.icon_muted))
        .child(text("Drag to share").font(k.ty.ui).color(k.c.text_muted));
    let actions = row()
        .key("detail-actions")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            Button::new("Show in Finder")
                .variant(ButtonVariant::Neutral)
                .icon(&REVEAL)
                .on_press_tx(move |_: &mut State, tx| {
                    let _ = tx.reveal_path(&reveal);
                })
                .build(k)
                .key("detail-reveal"),
        )
        .child(drag_chip)
        .child(el().grow(1.0))
        .child(
            Button::new("Move to Trash")
                .variant(ButtonVariant::GhostMuted)
                .icon(&TRASH)
                .on_press(move |s: &mut State| s.confirm_trash = Some(trash.clone()))
                .build(k)
                .key("detail-trash"),
        );

    let mut page = col().key("detail-page").w_full().max_w(760.0).gap(18.0).child(header);
    if r.silent {
        page = page.child(
            row()
                .key("silent")
                .w_full()
                .gap(10.0)
                .px(14.0)
                .py(10.0)
                .center_y()
                .radius(k.radius.lg)
                .fill(k.c.warning.bg)
                .border(1.0, k.c.warning.border)
                .child(icon(&super::WARNING, 16.0).color(k.c.warning.icon))
                .child(text("Medio heard only silence in this take.").font(k.ty.ui).color(k.c.text_base)),
        );
    }
    page = page.child(player).child(facts).child(actions);
    col()
        .key("detail")
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .items_center()
        .px(28.0)
        .pt(18.0)
        .pb(32.0)
        .child(page)
}

fn trim_khz(rate: f64) -> String {
    let khz = rate / 1000.0;
    if (khz - khz.round()).abs() < 0.05 { format!("{}", khz.round() as i64) } else { format!("{khz:.1}") }
}
