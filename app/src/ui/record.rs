//! The Record page: what to record, a live scope, the timer and the button.

use super::{APPS, CIRCLE, DISPLAY, Look, SHIELD, WARNING, app_icon};
use crate::engine::Msg;
use crate::format;
use crate::library;
use crate::state::{METER_W, Mode, Rec, SCOPE_BARS, SCOPE_BAR_W, SCOPE_H, SCOPE_PITCH, State};
use medio_tap::{AppSource, Format, Permission};
use rune::{Align, El, LoopSpec, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, SegmentedControl, Select};

const SETTINGS_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture";

pub fn toolbar(s: &State, l: &Look, layer: &mut Vec<El>) -> El {
    let labels: Vec<&str> = Format::ALL.iter().map(|f| f.label()).collect();
    let details: Vec<Option<&str>> = Format::ALL.iter().map(|f| Some(f.detail())).collect();
    Select::new("format", &labels)
        .details(&details)
        .current(Some(s.format.label()))
        .open(s.format_open)
        .disabled(s.busy())
        .menu_width(220.0)
        .on_toggle(|s: &mut State| s.format_open = !s.format_open)
        .on_close(|s: &mut State| s.format_open = false)
        .on_choose(|s: &mut State, v: &str, _| {
            if let Some(f) = Format::ALL.iter().find(|f| f.label() == v) {
                s.format = *f;
            }
            s.format_open = false;
        })
        .build(&l.k, layer)
}

pub fn view(s: &State, l: &Look) -> El {
    let top = col().w_full().max_w(760.0).gap(14.0).children(banner(s, l)).child(source(s, l));
    let dock = col().w_full().max_w(760.0).gap(16.0).child(scope(s, l)).child(readout(s, l)).child(button(s, l));
    col()
        .key("record")
        .w_full()
        .h_full()
        .min_h(0.0)
        .justify_center()
        .child(
            col()
                .key("record-sources")
                .w_full()
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .items_center()
                .px(28.0)
                .pt(14.0)
                .pb(14.0)
                .child(top),
        )
        .child(col().key("record-dock").w_full().items_center().px(28.0).pt(2.0).pb(20.0).child(dock))
}

fn banner(s: &State, l: &Look) -> Option<El> {
    let k = &l.k;
    let (colors, glyph, title, body, action): (_, _, &str, &str, El) = match s.permission {
        Permission::Denied => (
            &k.c.danger,
            &WARNING,
            "Medio can't hear your Mac",
            "Turn on Medio under Privacy & Security › System Audio Recording, then record again.",
            Button::new("Open Settings")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Regular)
                .on_press_tx(|_: &mut State, tx| {
                    let _ = tx.open_url(SETTINGS_URL);
                })
                .build(k)
                .key("open-settings"),
        ),
        Permission::Undetermined => (
            &k.c.info,
            &SHIELD,
            "macOS asks once before the first recording",
            "Medio needs System Audio Recording. It listens only while the timer runs.",
            Button::new("Allow…")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut State| {
                    let post = s.engine.post();
                    medio_tap::request_permission(move |_| post.send(Msg::Permission(medio_tap::permission())));
                })
                .build(k)
                .key("allow"),
        ),
        Permission::Granted | Permission::Unknown => return None,
    };
    Some(
        row()
            .key("permission")
            .w_full()
            .gap(12.0)
            .px(14.0)
            .py(12.0)
            .center_y()
            .radius(k.radius.lg)
            .fill(colors.bg)
            .border(1.0, colors.border)
            .child(icon(glyph, 18.0).color(colors.icon))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(title).font(k.ty.ui_medium).color(k.c.text_strong))
                    .child(text(body).font(k.ty.small).color(k.c.text_muted).wrap()),
            )
            .child(action),
    )
}

/// Three bars that bounce while an app plays.
fn playing_bars(l: &Look) -> El {
    let c = l.k.c.success.icon;
    let bar = |h: f32, delay: f64| {
        el().w(2.0).h(h).radius(1.0).fill(c).looping(LoopSpec::opacity(0.9, delay, 0.3, 1.0))
    };
    row().h(10.0).gap(1.5).items_end().child(bar(6.0, 0.0)).child(bar(10.0, 0.3)).child(bar(7.0, 0.6))
}

fn chip(s: &State, l: &Look, app: &AppSource) -> El {
    let k = &l.k;
    let picked = s.picked.contains(&app.key);
    let key = app.key.clone();
    let status = if app.playing {
        row()
            .gap(5.0)
            .center_y()
            .child(playing_bars(l))
            .child(text("Playing").font(k.ty.text_xsmall).color(k.c.text_muted))
    } else {
        row().child(text("Quiet").font(k.ty.text_xsmall).color(k.c.text_faint))
    };
    let mut chip = row()
        .key(format!("app-{}", app.key))
        .h(48.0)
        .pl(10.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.md)
        .fill(if picked { l.red_soft } else { l.well })
        .border(1.0, if picked { l.red_line } else { l.card_line })
        .role("checkbox")
        .label(app.name.clone())
        .child(app_icon(s, l, app.app_path.as_deref(), &app.name, 26.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(app.name.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate())
                .child(status),
        )
        .child(if picked {
            row().size(18.0, 18.0).radius(9.0).center().fill(l.red).child(icon(&rune_kit::glyphs::CHECK, 12.0).color(rune::Color::WHITE))
        } else {
            row().size(18.0, 18.0).center().child(icon(&CIRCLE, 18.0).color(k.c.icon_faint))
        });
    if s.busy() {
        chip = chip.opacity(if picked { 1.0 } else { 0.45 });
    } else {
        chip = chip
            .hover_border(if picked { l.red } else { k.c.border_base })
            .press_scale(0.98)
            .on_press(move |s: &mut State| s.toggle_app(&key));
    }
    chip
}

fn source(s: &State, l: &Look) -> El {
    let k = &l.k;
    let busy = s.busy();
    let mut seg = SegmentedControl::new(&["Entire Mac", "Apps"], Some(if s.mode == Mode::EntireMac { 0 } else { 1 }))
        .icon(0, &DISPLAY)
        .icon(1, &APPS)
        .label("Source")
        .fit();
    if !busy {
        seg = seg.on_pick(|s: &mut State, i, _| s.mode = if i == 0 { Mode::EntireMac } else { Mode::Apps });
    }
    let playing: Vec<&AppSource> = s.apps.iter().filter(|a| a.playing).collect();
    let summary = {
        let names: Vec<&str> = playing.iter().map(|a| a.name.as_str()).collect();
        let line = match names.as_slice() {
            [] => "Nothing is playing".to_owned(),
            [a] => format!("{a} is playing"),
            [a, b] => format!("{a} and {b} are playing"),
            [a, b, rest @ ..] => format!("{a}, {b} and {} more are playing", rest.len()),
        };
        let mut stack = row().center_y();
        for (i, app) in playing.iter().take(4).enumerate() {
            let tile = app_icon(s, l, app.app_path.as_deref(), &app.name, 18.0).key(format!("now-{}", app.key));
            stack = stack.child(if i == 0 { tile } else { tile.ml(-4.0) });
        }
        row()
            .key("playing-now")
            .gap(8.0)
            .center_y()
            .child(stack)
            .child(text(line).font(k.ty.small).color(if playing.is_empty() { k.c.text_faint } else { k.c.text_muted }).truncate())
            .min_w(0.0)
            .shrink()
    };
    let header = row().w_full().gap(16.0).center_y().justify_between().child(seg.build(k)).child(summary);

    let body = match s.mode {
        Mode::EntireMac => row()
            .key("entire-mac")
            .w_full()
            .gap(14.0)
            .center_y()
            .child(
                row()
                    .size(44.0, 44.0)
                    .radius(11.0)
                    .center()
                    .fill(l.well)
                    .border(1.0, l.card_line)
                    .child(icon(&DISPLAY, 22.0).color(k.c.icon_muted)),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text("Everything your Mac plays").font(k.ty.ui_medium).color(k.c.text_base))
                    .child(
                        text("Every app mixed to stereo, except Medio itself. Alerts and notification sounds are included.")
                            .font(k.ty.small)
                            .color(k.c.text_muted)
                            .wrap(),
                    ),
            ),
        Mode::Apps if s.apps.is_empty() => col().key("no-apps").w_full().py(18.0).items_center().child(
            text("No app has opened audio yet. Play something and it appears here.").font(k.ty.small).color(k.c.text_faint),
        ),
        Mode::Apps => {
            let busy = s.busy();
            let mut apps: Vec<&AppSource> = s.apps.iter().filter(|a| !busy || s.picked.contains(&a.key)).collect();
            apps.sort_by_key(|a| (!a.playing, !s.picked.contains(&a.key), a.name.to_lowercase()));
            col()
                .key("apps")
                .w_full()
                .gap(10.0)
                .child(el().w_full().auto_fill_columns(176.0).gap(8.0).children(apps.into_iter().map(|a| chip(s, l, a))))
                .children((!busy).then(|| {
                    text("Every window, tab and helper process of an app is included. Pick several to mix them.")
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_faint)
                }))
        }
    };
    l.card().key("source").padding(14.0).gap(14.0).child(header).child(body)
}

/// Height of the scope's label band above the bars.
const SCOPE_HEAD: f32 = 34.0;

fn scope(s: &State, l: &Look) -> El {
    let k = &l.k;
    let live = matches!(s.rec, Rec::Recording(_));
    let color = if live { l.red } else { l.wave_rest };
    let bars = (0..SCOPE_BARS).map(|i| {
        el().key(format!("bar-{i}"))
            .absolute(i as f32 * SCOPE_PITCH, 0.0)
            .size(SCOPE_BAR_W, SCOPE_H)
            .radius(1.0)
            .fill(color)
            .live_rect(&s.scope.bars[i])
    });
    let strip = el()
        .key("scope-strip")
        .pin(None, Some(0.0), Some(18.0), None)
        .w(SCOPE_BARS as f32 * SCOPE_PITCH)
        .h(SCOPE_H)
        .live_offset(&s.scope.strip)
        .children(bars);
    let field = el()
        .key("scope-field")
        .pin(Some(0.0), Some(SCOPE_HEAD), Some(0.0), None)
        .h(SCOPE_H)
        .clip_fade(160.0, 0.0, 0.0, 0.0)
        .child(el().key("scope-axis").pin(Some(0.0), Some(SCOPE_H / 2.0 - 0.5), Some(0.0), None).h(1.0).fill(l.card_line))
        .child(strip);

    let source_name = match s.mode {
        Mode::EntireMac => "Entire Mac".to_owned(),
        Mode::Apps => {
            let names: Vec<&str> = s.apps.iter().filter(|a| s.picked.contains(&a.key)).map(|a| a.name.as_str()).collect();
            match names.as_slice() {
                [] => "Pick an app".into(),
                [a] => (*a).to_owned(),
                [a, b] => format!("{a} + {b}"),
                [a, rest @ ..] => format!("{a} + {} more", rest.len()),
            }
        }
    };
    let dot = |c| el().size(7.0, 7.0).radius(3.5).fill(c);
    let (badge, note): (El, Option<(String, rune::Color)>) = match &s.rec {
        Rec::Recording(session) => {
            let note = if !session.flowing && session.seconds < 0.01 {
                Some(("Waiting for macOS to send audio…".to_owned(), k.c.warning.fg))
            } else if session.flowing && !session.heard && session.seconds > 2.0 {
                Some(("Silence so far. Is something playing?".to_owned(), k.c.text_muted))
            } else {
                None
            };
            (
                row()
                    .gap(7.0)
                    .center_y()
                    .child(dot(l.red).looping(LoopSpec::opacity(1.4, 0.0, 0.3, 1.0)))
                    .child(text("REC").font(rune::TextStyle::new(11.0, 650.0).features("'tnum' 1")).color(l.red))
                    .child(text(session.draft.source.clone()).font(k.ty.small).color(k.c.text_muted)),
                note,
            )
        }
        Rec::Starting(_) => (row().child(text("Starting…").font(k.ty.small).color(k.c.text_muted)), None),
        Rec::Stopping(title) => (row().child(text(format!("Saving “{title}”…")).font(k.ty.small).color(k.c.text_muted)), None),
        Rec::Idle => (
            row()
                .gap(7.0)
                .center_y()
                .child(dot(k.c.text_faint))
                .child(text("Ready").font(k.ty.small_medium).color(k.c.text_muted))
                .child(text(source_name).font(k.ty.small).color(k.c.text_faint)),
            None,
        ),
    };
    let head = row()
        .key("scope-head")
        .pin(Some(14.0), Some(0.0), Some(14.0), None)
        .h(SCOPE_HEAD)
        .center_y()
        .justify_between()
        .child(badge)
        .children(note.map(|(message, color)| text(message).key("scope-note").font(k.ty.small).color(color)));
    let mut wrap = el()
        .key("scope")
        .w_full()
        .h(SCOPE_HEAD + SCOPE_H + 8.0)
        .radius(k.radius.lg)
        .fill(l.well)
        .border(1.0, l.card_line)
        .clip_rounded(k.radius.lg)
        .child(head)
        .child(field);
    if live {
        wrap = wrap.child(el().key("scope-now").pin(None, Some(SCOPE_HEAD + 4.0), Some(17.0), Some(12.0)).w(1.0).fill(l.red_line));
    }
    wrap
}

/// Width of the meter and info columns beside the timer.
const SIDE: f32 = 220.0;

fn readout(s: &State, l: &Look) -> El {
    let k = &l.k;
    let live = matches!(s.rec, Rec::Recording(_));
    let meter = |ch: usize, name: &str| {
        row()
            .gap(8.0)
            .center_y()
            .child(text(name.to_owned()).font(k.ty.text_xsmall).color(k.c.text_faint).w(8.0))
            .child(
                el().key(format!("meter-{ch}"))
                    .w(METER_W)
                    .h(4.0)
                    .radius(2.0)
                    .fill(l.card_line)
                    .clip_rounded(2.0)
                    .child(
                        el().absolute(0.0, 0.0)
                            .size(0.0, 4.0)
                            .gradient(l.red, l.red)
                            .linear_gradient(90.0, [(0.0, k.c.success.icon), (0.72, k.c.warning.icon), (1.0, l.red)])
                            .live_rect(&s.scope.meters[ch]),
                    ),
            )
    };
    let meters = col().key("meters").gap(8.0).child(meter(0, "L")).child(meter(1, "R")).opacity(if live { 1.0 } else { 0.55 });
    let timer = text(format::timer(0.0))
        .key("timer")
        .font(l.tnum(48.0, 300.0))
        .color(if live { k.c.text_strong } else { k.c.text_faint })
        .live_text(&s.scope.timer);
    let info = if live {
        text("").key("info-live").w(SIDE).shrink().min_w(0.0).font(k.ty.small).color(k.c.text_muted).align(Align::End).truncate().live_text(&s.scope.info)
    } else {
        text(s.format.detail()).key("info").w(SIDE).shrink().min_w(0.0).font(k.ty.small).color(k.c.text_faint).align(Align::End).truncate()
    };
    // In a narrow window both columns give back their spare width: the meters down to their own
    // (bars keep METER_W, so a level still reads true), the info until its text clips.
    let side = |e: El, end: bool| {
        let c = col().w(SIDE).shrink().justify_center();
        let c = if end { c.min_w(0.0).clip_rounded(0.0) } else { c.min_w(16.0 + METER_W) };
        if end { c.items_end().child(e) } else { c.child(e) }
    };
    row()
        .key("readout")
        .w_full()
        .gap(16.0)
        .center_y()
        .justify_between()
        .child(side(meters, false))
        .child(timer)
        .child(side(info, true))
}

fn button(s: &State, l: &Look) -> El {
    let k = &l.k;
    let (inner, r, alpha) = match s.rec {
        Rec::Idle => (56.0, 28.0, 1.0),
        Rec::Recording(_) => (26.0, 6.5, 1.0),
        Rec::Starting(_) | Rec::Stopping(_) => (40.0, 12.0, 0.55),
    };
    let live = s.is_recording();
    let ring = if live { l.red_line } else { k.c.border_strong };
    let label = if live { "Stop recording" } else { "Start recording" };
    let control = row()
        .key("record-button")
        .size(72.0, 72.0)
        .radius(36.0)
        .border(3.0, ring)
        .center()
        .role("button")
        .label(label)
        .help(format!("{label} (⌥⌘R)"))
        .press_scale(0.94)
        .on_press_tx(|s: &mut State, tx| s.toggle_record(tx))
        .child(el().key("record-inner").size(inner, inner).radius(r).fill(l.red).opacity(alpha));
    let hint = match &s.rec {
        Rec::Idle => "⌥⌘R starts and stops from any app".to_owned(),
        Rec::Starting(_) => "Starting…".to_owned(),
        Rec::Recording(_) => format!("Saving to {}", format::tilde(&library::recordings_dir())),
        Rec::Stopping(_) => "Saving…".to_owned(),
    };
    col()
        .key("record-control")
        .w_full()
        .items_center()
        .gap(10.0)
        .child(control)
        .child(text(hint).font(k.ty.small).color(k.c.text_faint))
}
