//! Every take, newest first, grouped by day like Voice Memos.

use super::wave::Wave;
use super::{Look, PAUSE, PLAY, RECORD, REVEAL, source_tile};
use crate::format;
use crate::library::{self, Recording};
use crate::state::{Screen, State};
use rune::{Align, DragItem, El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};
use std::sync::Arc;

pub fn toolbar(s: &State, l: &Look) -> El {
    let k = &l.k;
    let total: u64 = s.library.iter().map(|r| r.bytes).sum();
    let seconds: f64 = s.library.iter().map(|r| r.seconds).sum();
    let summary = if s.library.is_empty() {
        String::new()
    } else {
        format!("{} · {} · {}", count(s.library.len()), format::clock(seconds), format::bytes(total))
    };
    row()
        .gap(10.0)
        .center_y()
        .child(text(summary).font(k.ty.small).color(k.c.text_faint))
        .child(
            IconButton::new(&REVEAL)
                .variant(IconButtonVariant::GhostMuted)
                .label("Show recordings folder")
                .help("Show the recordings folder in Finder")
                .on_press_tx(|_: &mut State, tx| {
                    let dir = library::recordings_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = tx.open_path(dir);
                })
                .build(k)
                .key("library-folder"),
        )
}

fn count(n: usize) -> String {
    if n == 1 { "1 recording".into() } else { format!("{n} recordings") }
}

/// "Today", "Yesterday", the weekday this week, then the date.
fn day_heading(unix: i64, now: i64) -> String {
    let (d, n) = (format::local(unix), format::local(now));
    match n.day_number - d.day_number {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => format::when(unix, now).split(" at ").next().unwrap_or_default().to_owned(),
    }
}

const WAVE_W: f32 = 168.0;
/// The narrowest a take's title gets before the waveform beside it shrinks instead.
const TITLE_MIN: f32 = 170.0;

fn take(s: &State, l: &Look, r: &Recording) -> El {
    let k = &l.k;
    let playing = s.playing(&r.id);
    let progress = match &s.playback {
        Some(p) if p.id == r.id && r.seconds > 0.0 => Some((s.play_time(&r.id) / r.seconds) as f32),
        _ => None,
    };
    let levels: Arc<[f32]> = r.levels().into();
    let mut wave = Wave::new(levels, l.wave_rest).pitch(2.5, 1.5);
    if let Some(f) = progress {
        wave = wave.played(f, l.wave_played, None);
    }
    let meta = format!("{} · {}", r.source, format::short_when(r.created, s.now));
    let (open, play, drag) = (r.id.clone(), r.id.clone(), r.path.clone());
    row()
        .key(format!("take-{}", r.id))
        .w_full()
        .h(60.0)
        .px(12.0)
        .gap(14.0)
        .center_y()
        .radius(l.k.radius.md)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .role("button")
        .label(r.title.clone())
        .on_press(move |s: &mut State| s.open(Screen::Detail(open.clone())))
        .drag_out(move |_: &State| Some(DragItem::new().file(drag.clone())))
        .child(source_tile(s, l, r, 34.0))
        .child(
            col()
                .grow(1.0)
                .min_w(TITLE_MIN)
                .gap(3.0)
                .child(text(r.title.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate())
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .min_w(0.0)
                        .child(text(meta).font(k.ty.small).color(k.c.text_faint).truncate())
                        .children(r.silent.then(|| {
                            text("Silent").font(k.ty.text_xsmall).color(k.c.warning.fg).px(5.0).py(1.0).radius(4.0).fill(k.c.warning.bg)
                        })),
                ),
        )
        // In a narrow window the waveform gives up its width before the title does.
        .child(el().key(format!("take-wave-{}", r.id)).w(WAVE_W).shrink().min_w(0.0).h(26.0).clip_rounded(0.0).child(wave.build().w_full().h_full()))
        .child(
            col()
                .w(124.0)
                .items_end()
                .gap(3.0)
                .child(text(format::clock(r.seconds)).font(l.tnum(13.0, 500.0)).color(k.c.text_muted).align(Align::End))
                .child(text(format!("{} · {}", r.format().label(), format::bytes(r.bytes))).font(k.ty.text_xsmall).color(k.c.text_faint).align(Align::End)),
        )
        .child(
            IconButton::new(if playing { &PAUSE } else { &PLAY })
                .variant(IconButtonVariant::GhostMuted)
                .label(if playing { "Pause" } else { "Play" })
                .on_press(move |s: &mut State| s.toggle_play(&play))
                .build(k)
                .key(format!("take-play-{}", r.id)),
        )
}

fn empty(l: &Look) -> El {
    let k = &l.k;
    col()
        .key("library-empty")
        .w_full()
        .h_full()
        .center()
        .gap(10.0)
        .child(
            row()
                .size(56.0, 56.0)
                .radius(16.0)
                .center()
                .fill(l.red_soft)
                .child(icon(&RECORD, 26.0).color(l.red)),
        )
        .child(text("No recordings yet").font(rune::TextStyle::new(17.0, 600.0)).color(k.c.text_strong).mt(6.0))
        .child(
            text("Record a call, a stream or a song from one app, or everything your Mac plays.")
                .font(k.ty.body)
                .color(k.c.text_muted)
                .align(Align::Center)
                .max_w(320.0)
                .wrap(),
        )
        .child(
            Button::new("New Recording")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Large)
                .icon(&RECORD)
                .on_press(|s: &mut State| s.open(Screen::Record))
                .build(k)
                .key("library-new")
                .mt(8.0),
        )
}

pub fn view(s: &State, l: &Look) -> El {
    if s.library.is_empty() {
        return empty(l);
    }
    let k = &l.k;
    let mut list = col().key("takes").w_full().max_w(920.0).gap(2.0);
    let mut heading: Option<String> = None;
    for r in &s.library {
        let h = day_heading(r.created, s.now);
        if heading.as_ref() != Some(&h) {
            let first = heading.is_none();
            list = list.child(
                text(h.clone()).key(format!("day-{h}")).font(k.ty.small_medium).color(k.c.text_faint).px(12.0).mt(if first { 0.0 } else { 14.0 }).mb(4.0),
            );
            heading = Some(h);
        }
        list = list.child(take(s, l, r));
    }
    col()
        .key("library")
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .items_center()
        .px(16.0)
        .pt(10.0)
        .pb(24.0)
        .child(list)
}
