//! The Record page: what to record, a live scope, the timer and the button.
//! The toolbar picks audio or screen and opens the quality settings.

use super::{EditingField, APPS, AREA, CHECK, CHEVRON_RIGHT, CIRCLE, CLOSE, COLUMN, COPY, DISPLAY, LOCK, Look, MIC, PAUSE, PENCIL, PLAY, REMOVE, REVEAL, SEARCH, SHIELD, TRASH, TUNE, WARNING, WAVE, app_icon, srgb};
use super::wave::Wave;
use crate::engine::Msg;
use crate::format;
use crate::listen::{LISTEN_BARS, LISTEN_BAR_W, LISTEN_H, LISTEN_PITCH, LISTEN_SMALL_H};
use crate::prefs::Kind;
use crate::library::Recording;
use crate::state::{Grid, METER_H, Mode, NoticeAction, Rec, RenameAt, SCOPE_BARS, SCOPE_BAR_W, SCOPE_H, SCOPE_PITCH, Signal, State};
use medio_screen::{Area, Codec, Display, FRAME_RATES, Quality, Resolution, VideoSettings, WindowFrame, WindowedApp};
use medio_tap::{AAC_KBPS, AudioSettings, Channels, Depth, Format, Permission, SAMPLE_RATES};
use rune::{Align, Color, Drag, El, Phase, Pixels, PopupItem, PopupMenu, ScrollFade, ScrollSpec, col, el, icon, row, text};
use std::sync::Arc;
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Placement, Popover, SegmentedControl, TextInput};
use std::path::Path;

const AUDIO_SETTINGS_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture";
const SCREEN_SETTINGS_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
const MIC_SETTINGS_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";

/// The rate estimates assume until a capture reports the Mac's own.
const TYPICAL_RATE: f64 = 48_000.0;

pub fn toolbar(s: &State, l: &Look, layer: &mut Vec<El>) -> El {
    quality(s, l, layer)
}

/// Audio or Screen, in the toolbar's centre where the page title would be: it is what this
/// page is about, and it never moves as the quality label changes.
pub fn kind_switch(s: &State, l: &Look) -> El {
    let current = if s.prefs.kind == Kind::Audio { 0 } else { 1 };
    let mut seg = SegmentedControl::new(&["Audio", "Screen"], Some(current))
        .icon(0, &WAVE)
        .icon(1, &DISPLAY)
        .help(0, "Record what your Mac plays, or a microphone")
        .help(1, "Record the screen, with its sound")
        .label("Recording type")
        .fit();
    if s.busy() {
        seg = seg.segment_state(1 - current, rune_kit::State::Disabled);
    } else {
        seg = seg.on_pick(|s: &mut State, i, _| s.set_kind(if i == 0 { Kind::Audio } else { Kind::Screen }));
    }
    seg.build(&l.seg).key("kind")
}

/// "AAC · 256 kbps", "WAV · 24-bit".
pub fn audio_label(a: &AudioSettings) -> String {
    match a.file_depth() {
        // What the file gets: mono takes half the stereo rate.
        None => format!("AAC · {} kbps", a.aac_bit_rate() / 1000),
        Some(d) => format!("{} · {}", a.format.label(), d.label()),
    }
}

/// "AAC · 256 kbps", "WAV · 24-bit", "HEVC · 60 fps".
fn quality_label(s: &State) -> String {
    match s.prefs.kind {
        Kind::Audio => audio_label(&s.prefs.audio),
        Kind::Screen => {
            let v = &s.prefs.video;
            let fps = s.display().map_or(v.fps, |d| v.effective_fps(d));
            format!("{} · {fps} fps", v.codec.label())
        }
    }
}

/// "About 1.9 MB a minute", "Up to 1.1 GB a minute".
/// What an hour of the chosen format takes, the one unit the page and the popover both use.
pub fn estimate(s: &State) -> String {
    estimate_as(s, false)
}

/// `short` for a narrow window: "About" goes, so the line fits its column; the words stay.
fn estimate_as(s: &State, short: bool) -> String {
    let hour = format::estimate((s.bytes_per_second() * 3600.0) as u64);
    let ceiling = s.prefs.kind == Kind::Screen && s.prefs.video.estimate_is_ceiling();
    match (ceiling, short) {
        (true, _) => format!("Up to {hour} an hour"),
        (false, false) => format!("About {hour} an hour"),
        (false, true) => format!("{hour} an hour"),
    }
}

fn quality(s: &State, l: &Look, layer: &mut Vec<El>) -> El {
    let k = &l.k;
    let open = s.quality_open;
    let busy = s.busy();
    let mut trigger = row()
        .key("quality-button")
        .h(28.0)
        .pl(8.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .radius(k.radius.md)
        .role("button")
        .label(format!("Format and Quality: {}", format::said(&quality_label(s))))
        .expanded(open && !busy)
        .help(if busy { "Format and quality can change after this recording" } else { "Choose the format and quality of new recordings" })
        .child(icon(&TUNE, 15.0).color(k.c.icon_muted))
        .child(text(quality_label(s)).font(k.ty.ui).color(k.c.text_base).a11y_hidden())
        .child(icon(k.glyph.chevron_down, 12.0).color(k.c.icon_faint));
    if open {
        trigger = trigger.fill(k.c.pressed);
    }
    if busy {
        trigger = trigger.opacity(0.5).aria_disabled(true);
    } else {
        trigger = trigger.hover_fill(k.c.hover).press_fill(k.c.pressed).focusable(true).keyboard_focus_only().press_on_return().on_press_tx(|s: &mut State, tx| {
            s.display_open = false;
            s.quality_open = !s.quality_open;
            // Into the form at its first choice, as a Mac popover's first control takes focus.
            if s.quality_open {
                tx.focus(if s.prefs.kind == Kind::Audio { "field-format" } else { "field-codec" }, false);
            }
        });
    }
    let body = match s.prefs.kind {
        Kind::Audio => audio_quality(s, l),
        Kind::Screen => screen_quality(s, l),
    };
    let footer = row()
        .key("quality-footer")
        .w_full()
        .pt(12.0)
        .center_y()
        .justify_between()
        .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_weak)
        .child(text(estimate(s)).key("quality-estimate").font(k.ty.small_medium).color(k.c.text_muted))
        .child(
            Button::new("Use Defaults")
                .variant(ButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .disabled(match s.prefs.kind {
                    Kind::Audio => s.prefs.audio == AudioSettings::default(),
                    Kind::Screen => s.prefs.video == VideoSettings::default(),
                })
                .on_press(|s: &mut State| match s.prefs.kind {
                    Kind::Audio => s.prefs.audio = AudioSettings::default(),
                    Kind::Screen => s.prefs.video = VideoSettings::default(),
                })
                .build(k)
                .press_on_return()
                .key("quality-defaults"),
        );
    let title = match s.prefs.kind {
        // One name everywhere: Settings' row and its Show in Record button say the same words.
        Kind::Audio => "Audio Format and Quality",
        Kind::Screen => "Screen Format and Quality",
    };
    let close = |s: &mut State, tx: &mut rune::Tx| {
        s.quality_open = false;
        tx.focus("quality-button", true);
    };
    let header = row()
        .key("quality-header")
        .w_full()
        .gap(8.0)
        .center_y()
        .justify_between()
        .child(text(title).font(k.ty.body_medium).color(k.c.text_strong).truncate().role("heading").level(2))
        .child(
            IconButton::new(&CLOSE)
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .label("Close")
                .help("Close the quality settings (Esc)")
                .on_press_tx(close)
                .build(k)
                .press_on_return()
                .key("quality-close"),
        );
    Popover::new("quality")
        .trigger(trigger)
        .label(title)
        .open(open && !busy)
        .placement(Placement::BottomEnd)
        .on_close_tx(close)
        // Focus stays in the form until it closes, and goes back to Quality then. The form
        // scrolls in a short window; the estimate and Use Defaults stay put below it.
        .child(
            col()
                .key("quality-form")
                .w(FORM_W)
                .shrink()
                .min_h(0.0)
                .gap(12.0)
                .modal_tx(true, close)
                .child(header)
                // The scroll's clip stands 4 pt out from the controls on each side and under the
                // last (2 pt over the first, the gap above takes it back), into the popover's
                // padding: a selected segment's outline and a focus ring show whole at its edges.
                .child(
                    col()
                        .key("quality-body")
                        .w(FORM_W + 8.0)
                        .mx(-4.0)
                        .px(4.0)
                        .mt(-2.0)
                        .pt(2.0)
                        .shrink()
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .scroll_edge_fade(14.0)
                        .child(body)
                        .child(el().w_full().h(4.0).a11y_hidden()),
                )
                .child(footer),
        )
        .build(k, layer)
}

/// The quality form's width inside the popover's 320 pt surface.
const FORM_W: f32 = 296.0;

/// A labelled control with an optional line of explanation under it.
fn field(l: &Look, key: &str, label: &str, control: El, note: Option<String>) -> El {
    let k = &l.k;
    col()
        .key(format!("field-{key}"))
        .w_full()
        .gap(6.0)
        .child(text(label.to_owned()).font(k.ty.small_medium).color(k.c.text_muted))
        .child(control)
        .children(note.map(|n| text(n).font(k.ty.text_xsmall).color(k.c.text_faint).wrap()))
}

/// Equal segments across the form; `enabled` greys out choices that don't apply.
fn segments<F>(l: &Look, key: &str, label: &str, labels: &[String], current: Option<usize>, enabled: impl Fn(usize) -> bool, pick: F) -> El
where
    F: Fn(&mut State, usize) + Clone + 'static,
{
    let mut seg = SegmentedControl::new(labels, current).width(Some(FORM_W)).label(label.to_owned());
    for i in 0..labels.len() {
        if !enabled(i) {
            seg = seg.segment_state(i, rune_kit::State::Disabled);
        }
    }
    seg.on_pick(move |s: &mut State, i, _| pick(s, i)).build(&l.seg).key(format!("seg-{key}"))
}

fn strings<T>(items: &[T], f: impl Fn(&T) -> String) -> Vec<String> {
    items.iter().map(f).collect()
}

fn audio_quality(s: &State, l: &Look) -> El {
    let a = s.prefs.audio;
    let formats = strings(&Format::ALL, |f| f.label().to_owned());
    let format = segments(
        l,
        "format",
        "Format",
        &formats,
        Format::ALL.iter().position(|f| *f == a.format),
        |_| true,
        |s, i| s.prefs.audio.format = Format::ALL[i],
    );
    let detail = match a.format {
        Format::Aac => "Small files for sharing. Plays everywhere.",
        Format::Alac => "Bit-perfect, about half the size of WAV. Plays in Music, QuickTime and Logic.",
        Format::Wav => "Uncompressed. The largest files, ready for any editor.",
    };
    let mut form = col().w_full().gap(16.0).child(field(l, "format", "Format", format, Some(detail.into())));

    form = form.child(match a.format {
        Format::Aac => {
            // Mono spends half the stereo rate for the same quality, and the choices say so.
            let mono = a.channels == Channels::Mono;
            let labels = strings(&AAC_KBPS, |k| if mono { (k / 2).to_string() } else { k.to_string() });
            let rate = segments(l, "kbps", "Bit rate in kbps", &labels, AAC_KBPS.iter().position(|k| *k == a.kbps), |_| true, |s, i| {
                s.prefs.audio.kbps = AAC_KBPS[i]
            });
            let note = mono.then(|| "Halved for mono: the same quality as twice the rate in stereo.".to_owned());
            field(l, "kbps", "Bit rate (kbps)", rate, note)
        }
        f => {
            let depths: Vec<Depth> = Depth::ALL.into_iter().filter(|d| d.fits(f)).collect();
            let labels = strings(&depths, |d| d.label().to_owned());
            let current = a.file_depth().and_then(|d| depths.iter().position(|x| *x == d));
            let picks = depths.clone();
            let depth = segments(l, "depth", "Bit depth", &labels, current, |_| true, move |s, i| s.prefs.audio.depth = picks[i]);
            let note = match a.file_depth() {
                Some(Depth::Bits16) => "CD quality.",
                Some(Depth::Float32) => "The Mac’s own samples, untouched. Nothing clips.",
                _ => "Studio quality, with room to spare for quiet sources.",
            };
            field(l, "depth", "Bit depth", depth, Some(note.into()))
        }
    });

    let mut rates = vec!["Auto".to_owned()];
    rates.extend(SAMPLE_RATES.iter().map(|r| medio_tap::khz(*r as f64).trim_end_matches(" kHz").to_owned()));
    let aac = a.format == Format::Aac;
    // A rate AAC can't take is kept for the other formats, while AAC shows the rate it records.
    let over = a.rate.filter(|r| aac && *r as f64 > medio_tap::AAC_MAX_RATE);
    let shown = if over.is_some() { Some(medio_tap::AAC_MAX_RATE as u32) } else { a.rate };
    let current = match shown {
        None => Some(0),
        Some(r) => SAMPLE_RATES.iter().position(|x| *x == r).map(|i| i + 1),
    };
    let rate = segments(
        l,
        "rate",
        "Sample rate in kHz",
        &rates,
        current,
        // AAC tops out at 48 kHz.
        move |i| !(aac && i > 0 && SAMPLE_RATES[i - 1] as f64 > medio_tap::AAC_MAX_RATE),
        |s, i| s.prefs.audio.rate = if i == 0 { None } else { Some(SAMPLE_RATES[i - 1]) },
    );
    let note = match a.rate {
        None if aac => "Records at the rate your Mac plays, up to AAC’s limit of 48 kHz.".to_owned(),
        None => "Records at the rate your Mac plays, usually 48 kHz.".to_owned(),
        Some(r) if over.is_some() => format!("AAC uses 48 kHz. Your {} setting is kept for WAV and Lossless.", medio_tap::khz(r as f64)),
        Some(r) if r > 48_000 => "Higher than the Mac plays: files grow, detail doesn’t.".to_owned(),
        Some(_) => "Converted from the rate your Mac plays.".to_owned(),
    };
    form = form.child(field(l, "rate", "Sample rate (kHz)", rate, Some(note)));

    let channels = [Channels::Stereo, Channels::Mono];
    let labels = strings(&channels, |c| c.label().to_owned());
    let ch = segments(l, "channels", "Channels", &labels, channels.iter().position(|c| *c == a.channels), |_| true, move |s, i| {
        s.prefs.audio.channels = channels[i]
    });
    let note = (a.channels == Channels::Mono).then(|| "Left and right mixed together. Good for voices.".to_owned());
    form.child(field(l, "channels", "Channels", ch, note))
}

fn screen_quality(s: &State, l: &Look) -> El {
    let k = &l.k;
    let v = s.prefs.video;
    // With the chosen display gone, no other display's sizes stand in for it. In Area, the
    // sizes are the area's, as a display that big; in Apps, those of the part around the windows.
    let region = if s.display_missing() { None } else { s.region() };
    let display = region.as_ref();
    let part = if s.screen_area().is_some() {
        Some("the area")
    } else if s.windows_rect().is_some() {
        Some("the windows")
    } else {
        None
    };

    // Three formats; ProRes's two flavours are its Quality choice below.
    let formats = ["H.264", "HEVC", "ProRes"].map(str::to_owned);
    let current = match v.codec {
        Codec::H264 => 0,
        Codec::Hevc => 1,
        _ => 2,
    };
    let codec = segments(l, "codec", "Format", &formats, Some(current), |_| true, |s, i| {
        let was = s.prefs.video.codec;
        s.prefs.video.codec = match i {
            0 => Codec::H264,
            1 => Codec::Hevc,
            _ if was.is_prores() => was,
            _ => Codec::ProRes422,
        }
    });
    let detail = match v.codec {
        Codec::H264 => "MP4 that plays on any device and site.",
        Codec::Hevc => "MP4 at about 60% of H.264’s size, same picture. Plays on Apple devices and modern browsers.",
        _ => "QuickTime movie for Final Cut and Premiere. Every frame stands alone, so files are large.",
    };
    // A short window keeps every field in view: tighter gaps, and the notes that only restate
    // the choice (the size is in Resolution's value) give way.
    let short = s.scope.short.get();
    let mut form = col().w_full().gap(if short { 10.0 } else { 16.0 }).child(field(l, "codec", "Format", codec, Some(detail.into())));
    // What the file holds comes first: whether it has sound is never below the fold. Each is a
    // chip that picks as the Apps chips do, with the accent and a check when it's in.
    let toggle = |key: &str, label: &str, on: bool, why_not: Option<&str>, f: fn(&mut State)| {
        let check = if on {
            row().size(16.0, 16.0).radius(8.0).center().fill(l.accent).child(icon(&rune_kit::glyphs::CHECK, 10.0).color(rune::Color::WHITE))
        } else {
            row().size(16.0, 16.0).center().child(icon(&CIRCLE, 16.0).color(k.c.icon_faint))
        };
        let chip = row()
            .key(format!("opt-{key}"))
            .grow(1.0)
            .h(30.0)
            .pl(10.0)
            .pr(7.0)
            .gap(6.0)
            .center_y()
            .justify_between()
            .radius(k.radius.md)
            // Off, a chip sits on the same groove as the segments around it.
            .fill(if on { l.accent_soft } else { k.c.layer_01 })
            .border(1.0, if on { l.accent_line } else { l.card_line })
            .role("checkbox")
            .checked(on)
            .label(label.to_owned())
            .child(text(label.to_owned()).font(k.ty.ui).color(k.c.text_base).a11y_hidden())
            .child(check.a11y_hidden());
        match why_not {
            Some(why) => chip.opacity(0.5).aria_disabled(true).help(why.to_owned()),
            None => chip
                .hover_border(if on { l.accent } else { k.c.border_base })
                .press_scale(0.98)
                .focusable(true)
                .keyboard_focus_only()
                .focus_ring(2.0, -2.0, l.ring)
                .on_press(f),
        }
    };
    let rings = medio_screen::click_rings();
    // Where macOS can't draw the rings (before 15), the chip is out and says why; the choice is
    // kept for a Mac that can.
    let no_rings = if !rings {
        Some("Requires macOS 15 or later")
    } else if !v.cursor {
        Some("Rings are drawn around the pointer: include it to show them")
    } else {
        None
    };
    let show = col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(toggle("sound", "Sound", v.audio, None, |s| s.prefs.video.audio = !s.prefs.video.audio))
                .child(toggle("cursor", "Pointer", v.cursor, None, |s| s.prefs.video.cursor = !s.prefs.video.cursor))
                .child(toggle("clicks", "Click rings", v.clicks && v.cursor && rings, no_rings, |s| {
                    s.prefs.video.clicks = !s.prefs.video.clicks
                })),
        )
        .children((!rings).then(|| text("Click rings require macOS 15 or later.").key("clicks-note").font(k.ty.text_xsmall).color(k.c.text_faint)));
    form = form.child(field(l, "show", "Include", show, None));

    let tall = display.map_or(u32::MAX, |d| d.height);
    // A size at or above the display's own is the same as Native, so it shows as Native; the
    // choice is kept for a bigger display.
    let fits = move |r: Resolution| r.max_height().is_none_or(|h| h < tall);
    let shown = if fits(v.resolution) { v.resolution } else { Resolution::Native };
    let size = |r: Resolution| display.map(|d| VideoSettings { resolution: r, ..v }.output_size(d));
    let labels = strings(&Resolution::ALL, |r| r.label().to_owned());
    let mut seg = SegmentedControl::new(&labels, Resolution::ALL.iter().position(|r| *r == shown)).width(Some(FORM_W)).label("Resolution");
    for (i, r) in Resolution::ALL.into_iter().enumerate() {
        if !fits(r) {
            seg = seg.segment_state(i, rune_kit::State::Disabled).help(i, match part {
                Some(part) => format!("As big as {part} or bigger: the same as Native"),
                None => "As big as this display or bigger: the same as Native".to_owned(),
            });
        } else if let Some((w, h)) = size(r) {
            seg = seg.help(i, format!("{w} × {h}"));
        }
    }
    // Five across the form leave each 59 pt: closer sides keep "Native" and "1440p" whole.
    let mut tight = l.seg.clone();
    tight.metrics.segmented = Some(rune_kit::SegmentedMetrics { padding_x: 4.0, ..rune_kit::SegmentedMetrics::kit(&l.seg) });
    let resolution = seg.on_pick(|s: &mut State, i, _| s.prefs.video.resolution = Resolution::ALL[i]).build(&tight).key("seg-resolution");
    // The size the file gets, which the choices' names only round to.
    let note = display.zip(size(shown)).map(|(d, (w, h))| {
        if short {
            format!("{w} × {h}")
        } else if let (Resolution::Native, Some(part)) = (shown, part) {
            format!("{w} × {h}, every pixel of {part}.")
        } else if shown == Resolution::Native {
            format!("{w} × {h}, every pixel {} has.", if d.name.starts_with("Built-in") { "the built-in display" } else { "the display" })
        } else {
            format!("{w} × {h}, scaled down from {} × {}.", d.width, d.height)
        }
    });
    form = form.child(field(l, "resolution", "Resolution", resolution, note));

    let refresh = display.map_or(60, |d| if d.refresh > 1.0 { d.refresh.round() as u32 } else { 60 });
    let labels = strings(&FRAME_RATES, |f| format!("{f} fps"));
    let fps_now = display.map_or(v.fps, |d| v.effective_fps(d));
    let fps = segments(
        l,
        "fps",
        "Frame rate",
        &labels,
        FRAME_RATES.iter().position(|f| *f == fps_now),
        move |i| FRAME_RATES[i] <= refresh.max(24),
        |s, i| s.prefs.video.fps = FRAME_RATES[i],
    );
    let note = match fps_now {
        f if f >= 60 => "Smooth motion for games, scrolling and animation.",
        30 => "Plenty for slides, documents and most tutorials.",
        _ => "A film look, and the smallest files.",
    };
    form = form.child(field(l, "fps", "Frame rate", fps, (!short).then(|| note.into())));

    let (quality, note) = if v.codec.is_prores() {
        let flavours = ["422", "422 HQ"].map(str::to_owned);
        let quality = segments(l, "quality", "Profile", &flavours, Some(usize::from(v.codec == Codec::ProRes422Hq)), |_| true, |s, i| {
            s.prefs.video.codec = if i == 0 { Codec::ProRes422 } else { Codec::ProRes422Hq }
        });
        let note = match v.codec {
            Codec::ProRes422Hq => "The highest ProRes quality, for grading and effects. Very large files.",
            _ => "Near-lossless and fast to edit.",
        };
        (quality, note.to_owned())
    } else {
        let labels = strings(&Quality::ALL, |q| if *q == Quality::Max { "Max".to_owned() } else { q.label().to_owned() });
        let quality = segments(l, "quality", "Quality", &labels, Quality::ALL.iter().position(|q| *q == v.quality), |_| true, |s, i| {
            s.prefs.video.quality = Quality::ALL[i]
        });
        let note = match v.quality {
            Quality::Low => "Text stays readable; motion softens.",
            Quality::Medium => "Sharp text, light on space.",
            Quality::High => "Crisp text and smooth motion.",
            Quality::Max => "As close to the screen as the format gets.",
        };
        (quality, note.to_owned())
    };
    let heading = if v.codec.is_prores() { "Profile" } else { "Quality" };
    form = form.child(field(l, "quality", heading, quality, Some(note)));

    form
}

/// The band or the readout, stepped aside under a notice at rest (ui::view says when): unseen
/// and unspoken, as the notice says what matters then. They fade out over `SWAP_OUT`, before the
/// notice fades in, and back in once it has faded out and its room has started to spring back.
fn aside(s: &State, e: El) -> El {
    let out = super::SWAP_OUT;
    if s.scope.under_toast.get() {
        e.opacity(0.0).opacity_motion(rune::Curve::tween(out, rune::Easing::EASE_OUT)).a11y_hidden()
    } else if s.clock < s.room_back + 0.5 {
        e.opacity_motion(rune::AnimExt::delay(rune::Spring::new(0.28, 0.0), out))
    } else {
        e
    }
}

/// Whether the scope stands between the source card and the dock: only while a take starts, runs
/// or saves. At rest the page holds what to record and the button, as Voice Memos does: the card
/// says what a take would hold, and the caption under the button what's in its way.
pub fn band_shows(s: &State) -> bool {
    !matches!(s.rec, Rec::Idle)
}

/// Sources at the top and the button at the bottom, which never moves. While a take runs, the
/// scope opens between them into all the room the sources leave, and the meters, the timer and
/// the file's size stand over the button. At rest the source card takes that room instead and
/// shows what a take would hold. `compact` is a short window: the timer and button shrink.
pub fn view(s: &State, l: &Look, compact: bool, narrow: bool, toast: Option<El>) -> El {
    // Set again if the source card shows the picks under its chips.
    s.scope.summary.set(false);
    // One column for both kinds, so switching Audio and Screen changes what's in the frame, not the frame.
    let column = COLUMN;
    let fill = fills(s);
    let mut top = col().w_full().max_w(column).shrink().min_h(0.0).gap(14.0).children(banner(s, l)).child(source(s, l, narrow, compact));
    if fill {
        top = top.grow(1.0);
    }
    let take = s.last_take.as_deref().filter(|_| !s.busy() && !s.scope.yields.get()).and_then(|id| s.library.iter().find(|r| r.id == id));
    let band = band_shows(s).then(|| aside(s, scope(s, l)));
    // The notice gets room for its words under the card over it: the slot under a take, or the
    // middle itself, is at least as tall as it needs.
    let [alone, under_take] = s.scope.toast_slot.get();
    let band = match take {
        Some(_) if under_take > 0.0 => Some(col().key("toast-slot").w_full().min_h(under_take).justify_end().children(band)),
        _ => band,
    };
    let middle = col().w_full().max_w(column).gap(12.0).children(take.map(|t| last_take(s, l, t, compact, narrow))).children(band);
    let dock = col().w_full().max_w(column).gap(if compact { 10.0 } else { 16.0 }).children(s.busy().then(|| aside(s, readout(s, l, compact, narrow)))).child(button(s, l, compact, narrow));
    // While a take runs, the card holds only what's recording, and keeps its height: the scope
    // under it gives way instead, as its height follows the room it's left.
    let mut sources = col().key("record-sources").w_full().items_center().px(28.0).pt(14.0).pb(10.0).child(top);
    if !s.busy() {
        sources = sources.shrink().min_h(0.0).clip_rounded(0.0);
    }
    // Empty, it gives its padding to the card above: a short window's chips need every point.
    let empty = take.is_none() && s.mode == Mode::Apps && compact && matches!(s.rec, Rec::Idle);
    let mut between = col().key("record-middle").w_full().items_center().px(28.0).py(if empty { 0.0 } else { 6.0 }).child(middle);
    if take.is_none() && alone > 0.0 {
        between = between.min_h(alone);
    }
    // Spare height goes to the source card at rest in the Entire modes; otherwise it collects
    // above the band, so the band and the dock stay together. A live scope grows into it up to
    // its picture's shape or its most; what it can't use goes under it, so the scope always sits
    // the same way under the card, at every window size.
    if fill {
        sources = sources.grow(1.0);
    } else if s.busy() {
        between = between.grow(1.0).shrink().min_h(0.0).justify_start();
    } else {
        between = between.grow(1.0).justify_end();
    }
    col()
        .key("record")
        .w_full()
        .h_full()
        .min_h(0.0)
        // The page's heading, for VoiceOver's rotor: the toolbar's centre holds the type switch.
        .child(el().key("record-heading").absolute(0.0, 0.0).size(1.0, 1.0).role("heading").level(1).label("Record"))
        .child(sources)
        .child(between)
        // A notice's toast, placed over the band's room: after the card and before the button,
        // in Tab order as on screen. Painted over the dock all the same, should it ever reach it.
        .children(toast.map(|t| t.paint_order(1)))
        .child(col().key("record-dock").w_full().items_center().px(28.0).pt(4.0).pb(if compact { 14.0 } else { 20.0 }).child(dock))
}

fn banner(s: &State, l: &Look) -> Option<El> {
    let k = &l.k;
    let neutral = |label: &str| Button::new(label.to_owned()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular);
    let settings = |url: &'static str| {
        neutral("Open System Settings")
            .on_press_tx(move |_: &mut State, tx| {
                let _ = tx.open_url(url);
            })
            .build(k)
            .press_on_return()
            .key("open-settings")
    };
    let (colors, glyph, title, body, action): (_, _, &str, &str, El) = match s.prefs.kind {
        Kind::Audio if s.mode == Mode::Mic => match s.mic_permission {
            Permission::Denied => (
                &k.c.warning,
                &WARNING,
                "Medio can’t hear your microphone",
                crate::state::MIC_WAY,
                settings(MIC_SETTINGS_URL),
            ),
            Permission::Undetermined => (
                &k.c.info,
                &SHIELD,
                "macOS asks once before the first recording",
                "Medio needs the microphone. It listens only while the timer runs.",
                neutral("Allow…")
                    .on_press(|s: &mut State| {
                        let post = s.engine.post();
                        medio_tap::request_mic_permission(move |_| post.send(Msg::MicPermission(medio_tap::mic_permission())));
                    })
                    .build(k)
                    .press_on_return()
                    .key("allow"),
            ),
            Permission::Granted | Permission::Unknown => return None,
        },
        Kind::Audio => match s.permission {
            Permission::Denied => (
                &k.c.warning,
                &WARNING,
                "Medio can’t hear your Mac",
                crate::state::HEAR_WAY,
                settings(AUDIO_SETTINGS_URL),
            ),
            Permission::Undetermined => (
                &k.c.info,
                &SHIELD,
                "macOS asks once before the first recording",
                "Medio needs System Audio Recording. It listens only while the timer runs.",
                neutral("Allow…")
                    .on_press(|s: &mut State| {
                        let post = s.engine.post();
                        medio_tap::request_permission(move |_| post.send(Msg::Permission(medio_tap::permission())));
                    })
                    .build(k)
                    .press_on_return()
                    .key("allow"),
            ),
            Permission::Granted | Permission::Unknown => return None,
        },
        Kind::Screen => match s.screen_allowed {
            Some(false) if s.screen_asked => (
                &k.c.warning,
                &WARNING,
                "Medio can’t see your screen",
                crate::state::SEE_WAY,
                settings(SCREEN_SETTINGS_URL),
            ),
            Some(false) => (
                &k.c.info,
                &SHIELD,
                "Screen recording needs your permission",
                "macOS asks once. Medio sees the screen only while the timer runs.",
                neutral("Allow…")
                    .on_press_tx(|s: &mut State, tx| {
                        s.screen_asked = true;
                        if medio_screen::request_permission() {
                            s.screen_allowed = Some(true);
                        } else {
                            let _ = tx.open_url(SCREEN_SETTINGS_URL);
                        }
                    })
                    .build(k)
                    .press_on_return()
                    .key("allow-screen"),
            ),
            Some(true) | None => return None,
        },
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
            .role("alert")
            .label(format!("{title}. {body}"))
            .child(icon(glyph, 18.0).color(colors.icon))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(title).font(k.ty.ui_medium).color(k.c.text_strong).a11y_hidden())
                    .child(text(body).font(k.ty.small).color(k.c.text_muted).wrap().a11y_hidden()),
            )
            .child(action),
    )
}

/// Hidden for its first 0.4 s, then fades in: for a status that only matters if it lasts.
const LATE: &[rune::Beat] = &[rune::Beat::new(0.0).opacity(0.0), rune::Beat::new(0.4).opacity(0.0), rune::Beat::new(0.6)];

/// One bar's bounce, as the heights it steps through in a second: it sinks and rises again.
const POSES: [f32; 6] = [10.0, 8.0, 6.0, 5.0, 6.0, 8.0];
/// A pose shows for its sixth of the second and is gone for the rest: a step, not a fade.
const POSE_STOPS: &[(f32, f32)] = &[(0.0, 1.0), (1.0 / 6.0 - 0.0005, 1.0), (1.0 / 6.0, 0.0), (1.0, 0.0)];

/// Three bars that bounce while an app plays; still, at three heights, under Reduce Motion. They
/// move rather than fade, so the green stays solid (over 4.5:1 on the pill) at every frame. Each
/// steps through its heights 12 times a second, as the Mac's spinner ticks, one solid at a time:
/// a bounce at display rate held the window at 120 frames a second while anything played.
fn playing_bars(l: &Look) -> El {
    let c = if l.dark { super::srgb(0x79, 0xda, 0x89) } else { super::srgb(0x00, 0x7a, 0x35) };
    let bar = |h: f32, lag: usize| match l.calm {
        true => el().w(2.0).h(h).radius(1.0).fill(c),
        false => POSES.iter().enumerate().fold(el().w(2.0).h(10.0), |bar, (i, &p)| {
            let phase = ((i + lag) % POSES.len()) as f32 / POSES.len() as f32;
            let still = if (i + lag).is_multiple_of(POSES.len()) { 1.0 } else { 0.0 };
            bar.child(el().absolute(0.0, 10.0 - p).w(2.0).h(p).radius(1.0).fill(c).cycle(rune::Cycle { period: 1.0, phase, stops: POSE_STOPS, still, fps: 12.0 }))
        }),
    };
    row().h(10.0).gap(1.5).items_end().a11y_hidden().child(bar(6.0, 0)).child(bar(10.0, 1)).child(bar(7.0, 3))
}

/// A pickable app: its icon, name and a status line. Picked chips take the Mac's accent.
fn chip(s: &State, l: &Look, key: &str, name: &str, path: Option<&Path>, status: El, said: &str, picked: bool) -> El {
    let k = &l.k;
    let toggle = key.to_owned();
    row()
        .key(format!("app-{key}"))
        .h(48.0)
        .pl(10.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.md)
        .fill(if picked { l.accent_soft } else { l.well })
        .border(1.0, if picked { l.accent_line } else { l.card_line })
        .hover_border(if picked { l.accent } else { k.c.border_base })
        .press_scale(0.98)
        .role("checkbox")
        .checked(picked)
        .focus_selected(picked)
        .label(name.to_owned())
        .description(said.to_owned())
        .focusable(true)
        .keyboard_focus_only()
        // Inside the chip's edge, so the grid's clip never cuts it.
        .focus_ring(2.0, -2.0, l.ring)
        // A chip picked from a peek scrolls up whole, so the pick's check is seen.
        .on_press_tx(move |s: &mut State, tx| {
            s.toggle_app(&toggle);
            reveal_chip(s, tx, &toggle);
        })
        .child(app_icon(s, l, path, name, 26.0).a11y_hidden())
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .a11y_hidden()
                // The whole name only where the chip cuts it: shown whole, a tooltip would repeat it.
                .child(text(name.to_owned()).font(k.ty.ui_medium).color(k.c.text_base).truncate().help_when_truncated(name.to_owned()))
                .child(status),
        )
        .child(if picked {
            row().size(18.0, 18.0).radius(9.0).center().fill(l.accent).a11y_hidden().child(icon(&rune_kit::glyphs::CHECK, 12.0).color(rune::Color::WHITE))
        } else {
            row().size(18.0, 18.0).center().a11y_hidden().child(icon(&CIRCLE, 18.0).color(k.c.icon_faint))
        })
}

/// The big tile and two lines that say what "everything" means.
fn everything(l: &Look, key: &str, glyph: &'static rune::Icon, title: String, body: String) -> El {
    everything_and(l, key, glyph, title, body, None)
}

/// [`everything`] with something at its end, which gives way to the words in a narrow card:
/// they keep the width they need, and it takes what's left, up to its own width.
fn everything_and(l: &Look, key: &str, glyph: &'static rune::Icon, title: String, body: String, end: Option<El>) -> El {
    let k = &l.k;
    let words = col()
        .min_w(0.0)
        .gap(3.0)
        .child(text(title).font(k.ty.ui_medium).color(k.c.text_base))
        // A sentence a line, as the larger forms set them, rather than one paragraph
        // that leaves the second's last words alone under a full line.
        .child(col().children(body.split_inclusive(". ").map(|sentence| text(sentence.trim_end().to_owned()).font(k.ty.small).color(k.c.text_muted).wrap())));
    let row = row()
        .key(key.to_owned())
        .w_full()
        .gap(14.0)
        .center_y()
        .child(row().size(44.0, 44.0).radius(11.0).center().fill(k.c.layer_03).child(icon(glyph, 22.0).color(k.c.icon_muted)));
    match end {
        None => row.child(words.grow(1.0)),
        // The end grows far faster than the gap before it, so it fills to its width first.
        Some(end) => row.child(words.shrink()).child(el().grow(1.0).min_w(0.0).a11y_hidden()).child(end.grow(1000.0).min_w(0.0)),
    }
}

fn hint(l: &Look, key: &str, message: &str) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .py(18.0)
        .items_center()
        .child(text(message.to_owned()).font(l.k.ty.small).color(l.k.c.text_muted).align(Align::Center).wrap())
}

fn source(s: &State, l: &Look, narrow: bool, compact: bool) -> El {
    if s.busy() {
        return recording_from(s, l);
    }
    let screen = s.prefs.kind == Kind::Screen;
    let seg = if screen {
        let at = match s.mode {
            Mode::EntireMac if s.area => 1,
            // Screen has no Microphone source (`State::set_kind`).
            Mode::EntireMac | Mode::Mic => 0,
            Mode::Apps => 2,
        };
        SegmentedControl::new(&["Entire Screen", "Area", "Apps"], Some(at))
            .icon(0, &DISPLAY)
            .icon(1, &AREA)
            .icon(2, &APPS)
            .help(0, "Record everything on a display")
            .help(1, "Record part of a display")
            .help(2, "Record only some apps’ windows")
            .on_pick(|s: &mut State, i, _| match i {
                0 => s.set_area(false),
                1 => s.set_area(true),
                _ => s.set_mode(Mode::Apps),
            })
    } else {
        let at = match s.mode {
            Mode::EntireMac => 0,
            Mode::Apps => 1,
            Mode::Mic => 2,
        };
        SegmentedControl::new(&["Entire Mac", "Apps", "Microphone"], Some(at))
            .icon(0, &DISPLAY)
            .icon(1, &APPS)
            .icon(2, &MIC)
            .help(0, "Record everything the Mac plays")
            .help(1, "Record only some apps, each with every window, tab and helper process")
            .help(2, "Record a microphone, headset or audio interface, and none of what the Mac plays")
            .on_pick(|s: &mut State, i, _| {
                s.set_mode(match i {
                    0 => Mode::EntireMac,
                    1 => Mode::Apps,
                    _ => Mode::Mic,
                })
            })
    }
    .label("Source")
    .fit();
    let fill = fills(s);
    let mic = !screen && s.mode == Mode::Mic;
    // The large form needs the room for its picture and three lines; a short window keeps the row.
    // Microphone's waveform needs its own room under the words; without it, the row shows it small.
    let least = match () {
        _ if screen => LARGE_MIN_SCREEN,
        _ if mic && s.listen_to().is_some() => LARGE_MIN + LISTEN_H + 14.0,
        _ => LARGE_MIN,
    };
    let large = fill && matches!(s.mode, Mode::EntireMac | Mode::Mic) && s.scope.room.get()[1] >= least;
    let trailing = if screen {
        Some(display_picker(s, l))
    } else if mic {
        Some(mic_picker(s, l))
    } else {
        // The large Entire Mac form lists what's playing itself.
        (!large).then(|| playing_now(s, l, narrow))
    };
    // Where the display or microphone picker would clip its name beside the switch, it takes a
    // row of its own. The name is measured whole by an unseen copy; the picker adds 52 pt of
    // icon, chevron, gaps and padding.
    let shown_name = match (screen, mic) {
        (true, _) if s.display_missing() => "Disconnected display".to_owned(),
        (true, _) => s.display().map_or(String::new(), |d| short_display(&d.name)),
        (_, true) => mic_name(s),
        _ => String::new(),
    };
    let measure = (screen || mic).then(|| text(shown_name).key("display-measure").font(l.k.ty.ui).nowrap().absolute(0.0, 0.0).opacity(0.0).inert().a11y_hidden());
    let body = match (fill, s.mode, screen) {
        (true, Mode::EntireMac | Mode::Mic, _) => {
            let inner = match (large, screen) {
                (true, true) if s.area => area_large(s, l),
                (true, true) => screen_large(s, l),
                (true, false) if mic => mic_large(s, l),
                (true, false) => mac_large(s, l),
                (false, true) => screen_body(s, l, compact),
                (false, false) => audio_body(s, l),
            };
            // Measured each frame: its size comes from the card's room, never from what's inside.
            col().key("source-room").w_full().grow(1.0).min_h(0.0).justify_center().items_center().child(inner)
        }
        // The chips keep the height they need; the room left under them shows the picks.
        (true, Mode::Apps, _) => {
            // The chips set their cut as they're built; a display with no windows has none.
            s.scope.cut.set(0.0);
            s.scope.hidden.set(0);
            s.scope.summary.set(false);
            let lead = if screen { screen_body(s, l, compact) } else { audio_body(s, l) };
            col()
                .key("apps-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(col().key("apps-lead").w_full().shrink().min_h(0.0).child(lead))
                .child(apps_spare(s, l))
        }
        (false, _, true) => screen_body(s, l, compact),
        (false, _, false) => audio_body(s, l),
    };
    // Built after the body, whose chips say whether the picker's row carries their count.
    let header = if picker_own_row(s) {
        let unsaid = s.scope.unsaid.take();
        let count = (!unsaid.is_empty() && s.mode == Mode::Apps).then(|| {
            text(unsaid).key("chips-more").font(l.k.ty.text_xsmall).color(l.k.c.text_muted).shrink().min_w(0.0).truncate().a11y_hidden()
        });
        col().w_full().gap(8.0).child(row().child(seg.build(&l.seg).key("mode"))).children(trailing.map(|t| row().w_full().gap(12.0).center_y().justify_between().child(t).children(count)))
    } else {
        row().w_full().gap(16.0).center_y().justify_between().child(seg.build(&l.seg).key("mode")).children(trailing)
    };
    // Clipped to its own rounded frame, so what leaves as it springs smaller (the note under the
    // chips, as a toast or the take's card takes its room) fades within it, never under its edge.
    let card = l.card().key("source").shrink().min_h(0.0).padding(14.0).gap(14.0).clip_rounded(l.k.radius.lg).role("group").label("Source").child(header).child(body).children(measure);
    if fill { card.grow(1.0) } else { card }
}

/// Apps mode at rest gives the page's height to its chips first. The roomy dock, the readiness
/// band and the note under the chips cost about two rows, so they wait until every chip fits
/// whole with them: a taller window never shows fewer apps. Each form's chrome is learned as it's
/// shown and the other form's room predicted from it; a form not yet seen is shown once to learn.
/// A toast's room counts while there's a notice, or one is fading: once it has faded, the forms
/// are judged by their chrome without one, so the page a toast made compact, the Last Take card
/// slim with it, is roomy again once the toast has gone.
pub fn apps_compact(s: &State, short: bool, page: Option<f32>) -> bool {
    let shown = s.scope.compact.get();
    let room = s.scope.apps.get();
    let total = chips_total(s);
    // Measured with one while its room is held, as it is until it has faded (`State::room_back`).
    let toast = s.notices_shown().next().is_some() || s.clock < s.room_back + super::SWAP_OUT as f64;
    let held = toast || s.scope.toast_slot.get() != [0.0; 2];
    let compact = match page {
        Some(page) if !short && room > 0.0 && total > 0.0 && s.mode == Mode::Apps && fills(s) => {
            let (mut chrome, mut bare) = (s.scope.chrome.get(), s.scope.bare_chrome.get());
            chrome[shown as usize] = page - room;
            if !held {
                bare[shown as usize] = page - room;
            }
            s.scope.chrome.set(chrome);
            s.scope.bare_chrome.set(bare);
            let roomy = if toast { chrome[0] } else { bare[0] };
            roomy > 0.0 && page - roomy < total - CHIP_SLACK
        }
        _ => short,
    };
    // A new form starts from the room it's known to leave, so its first view cuts the chips right.
    let chrome = if toast { s.scope.chrome.get() } else { s.scope.bare_chrome.get() }[compact as usize];
    if let Some(page) = page.filter(|_| compact != shown && room > 0.0 && chrome > 0.0) {
        s.scope.apps.set((page - chrome).max(1.0));
    }
    s.scope.compact.set(compact);
    compact
}

/// At rest the source card takes the page's spare height. The Entire modes centre what a take
/// would hold in it; Apps mode keeps its chips' height and shows the picks in the room under them.
/// With nothing to pick, the hint keeps its own height, and the room collects above the band.
fn fills(s: &State) -> bool {
    if s.busy() {
        return false;
    }
    match (s.mode, s.prefs.kind) {
        (Mode::EntireMac | Mode::Mic, _) => true,
        (Mode::Apps, Kind::Audio) => !s.apps.is_empty(),
        (Mode::Apps, Kind::Screen) => (s.screen_allowed == Some(true) || s.demo) && !s.windows.is_empty(),
    }
}

/// The least spare room under Screen › Apps's chips for the display map, and the tallest map.
const MAP_MIN: f32 = 56.0;
const MAP_MAX: f32 = 420.0;
/// The line under a grid cut at a whole row, saying how many are below: its line box, the gap
/// above it, and so the room under the last whole row it needs. It belongs to the grid, so it
/// sits right under the chips whatever notes follow them.
const MORE_LINE: f32 = 18.0;
const MORE_GAP: f32 = 4.0;
const MORE_H: f32 = MORE_GAP + MORE_LINE;
/// The line's gap under a peek, which gives up the difference down to its own least depth.
const PEEK_GAP: f32 = 10.0;
const PEEK_LINED: f32 = 18.0;
/// The least spare room under Audio › Apps's chips for the picked apps as a row, and in the large form.
const SUMMARY_ROW: f32 = 56.0;
const SUMMARY_LARGE: f32 = 140.0;

/// The room Apps mode leaves under its chips at rest: where the picked apps' windows are, or what
/// the take will hold. It gets what the chips' cut leaves of the measured room, so the chips
/// always come first and what's shown here never changes their cut. Too little and it's empty.
fn apps_spare(s: &State, l: &Look) -> El {
    let spare = (s.scope.apps.get() - s.scope.cut.get()).max(0.0);
    let hidden = s.scope.hidden.get();
    let inner = match s.prefs.kind {
        // A cut grid takes the room: what's under it waits until every chip shows. Where the
        // room would show nothing, a notice at rest has it (`given`).
        _ if hidden > 0 || s.scope.given.get() > 0.0 => None,
        Kind::Screen if spare_shows(s, spare) => {
            let (w, h) = map_box(s, spare);
            Some(display_map(s, l, w, h, true))
        }
        Kind::Screen => None,
        Kind::Audio => picked_summary(s, l, spare),
    };
    s.scope.summary.set(s.prefs.kind == Kind::Audio && inner.is_some());
    // The map and the tall summary are pictures, centred like Entire's (the tall summary fills
    // the width to centre itself). The short summary is words, so it starts at the chips' edge.
    let spare = col().key("apps-spare").w_full().grow(1.0).min_h(0.0).justify_center().clip_rounded(0.0).children(inner);
    if s.prefs.kind == Kind::Audio { spare.items_start() } else { spare.items_center() }
}

/// The display map's box in `spare` points under the chips.
fn map_box(s: &State, spare: f32) -> (f32, f32) {
    ((s.scope.chips.get()[0] - 32.0).max(120.0), (spare - 16.0).min(MAP_MAX))
}

/// Whether `spare` points under a whole grid of chips show anything: the display map, where
/// every tile can be named, or the picked apps. Where they don't, a notice at rest takes the
/// room, and the source card ends under its last line rather than around an empty strip.
pub fn spare_shows(s: &State, spare: f32) -> bool {
    match s.prefs.kind {
        Kind::Screen => spare >= MAP_MIN && {
            let (w, h) = map_box(s, spare);
            map_names(s, w, h)
        },
        Kind::Audio => spare >= SUMMARY_ROW,
    }
}

/// Whether the source card at rest is Apps mode's, taking the page's spare height.
pub fn apps_fill(s: &State) -> bool {
    s.mode == Mode::Apps && fills(s)
}

/// The height of Apps mode's whole grid of chips at the width last measured; 0 before then.
/// The least room the chips take: a row, and the line under it where the grid has more than
/// that row shows (`chip_grid`'s own least).
pub fn chips_least(s: &State) -> f32 {
    if chips_total(s) - CHIP_SLACK > CHIP_H { CHIP_H + MORE_H } else { CHIP_H }
}

fn chips_total(s: &State) -> f32 {
    let count = if s.prefs.kind == Kind::Screen { s.windows.len() } else { s.apps.len() };
    let width = s.scope.chips.get()[0];
    if width > 0.0 && count > 0 { grid(width, count).1 } else { 0.0 }
}

/// What the middle takes past `least` for a notice at rest, from Apps mode's room under a whole
/// grid of chips that would show nothing there (`spare_shows`). `middle` is the middle's height
/// as measured with the room the chips had, `s.scope.apps`: their sum is the same however the
/// card gives way, so the answer holds once it has, and a resize finds it from the room it left.
/// Worked out from the grid's own height rather than the last build's cut, which may be a pass
/// behind. A grid that has to be cut leaves no room under it, and nothing is given.
pub fn given(s: &State, middle: f32, least: f32) -> f32 {
    let (apps, total) = (s.scope.apps.get(), chips_total(s));
    if !apps_fill(s) || apps <= 0.0 || total <= 0.0 {
        return 0.0;
    }
    let spare = middle + apps - total - least;
    if spare > 0.5 && !spare_shows(s, spare) { spare.floor() } else { 0.0 }
}

/// The chips' names and whether each is picked, in the grid's order.
fn grid_items<'a>(s: &'a State, keys: &[String]) -> Vec<(&'a str, bool)> {
    keys.iter()
        .map(|k| match s.prefs.kind {
            Kind::Screen => (s.windows.iter().find(|w| &w.key == k).map_or("", |w| w.name.as_str()), s.screen_picked.contains(k)),
            Kind::Audio => (s.apps.iter().find(|a| &a.key == k).map_or("", |a| a.name.as_str()), s.picked.contains(k)),
        })
        .collect()
}

/// The line under a cut grid, from where it's scrolled to: how many chips are below the whole
/// rows, naming any picked app out of sight above them or below them, past a peek too shallow to
/// show it. The header counts the picks but doesn't say which are out of view.
fn more_line(items: &[(&str, bool)], top: usize, below: usize, seen_to: usize) -> String {
    let (top, below, seen_to) = (top.min(items.len()), below.min(items.len()), seen_to.min(items.len()));
    let hidden = items.len() - below;
    let under: Vec<&str> = items[seen_to..].iter().filter(|a| a.1).map(|a| a.0).collect();
    let over: Vec<&str> = items[..top].iter().filter(|a| a.1).map(|a| a.0).collect();
    let more = match hidden {
        0 => String::new(),
        1 => "1 more app below".to_owned(),
        n => format!("{n} more apps below"),
    };
    let more = match under.len() {
        0 => more,
        1 if hidden == 1 => format!("{more}: {}, which is picked", under[0]),
        1 => format!("{more}, including {}, which is picked", under[0]),
        n if n == hidden => format!("{more}: {}, all picked", format::names(&under, 3)),
        _ => format!("{more}, including {}, which are picked", format::names(&under, 2)),
    };
    let above = (!over.is_empty()).then(|| format!("Picked above: {}", format::names(&over, 2)));
    match (above, more.is_empty()) {
        (Some(above), false) => format!("{above} · {more}"),
        (Some(above), true) => above,
        (None, false) => more,
        (None, true) => match top {
            0 => String::new(),
            1 => "1 more app above".to_owned(),
            n => format!("{n} more apps above"),
        },
    }
}

/// `more_line` in short, names first, for a line too narrow for the sentence: "Picked above:
/// Discord · Below: Safari, TV (+1 more app)", so the names above don't read as all that's there;
/// in shortest, `picked` false, "Above: Discord · …". The sentence goes to its tooltip.
fn more_short(items: &[(&str, bool)], top: usize, below: usize, seen_to: usize, picked: bool) -> String {
    let (top, below, seen_to) = (top.min(items.len()), below.min(items.len()), seen_to.min(items.len()));
    let hidden = items.len() - below;
    let under: Vec<&str> = items[seen_to..].iter().filter(|a| a.1).map(|a| a.0).collect();
    let over: Vec<&str> = items[..top].iter().filter(|a| a.1).map(|a| a.0).collect();
    let apps = |n: usize| if n == 1 { "1 more app".to_owned() } else { format!("{n} more apps") };
    let more = match (hidden, under.len()) {
        (0, _) => String::new(),
        (n, 0) => format!("{} below", apps(n)),
        (n, picked) if n == picked => format!("Below: {}", under.join(", ")),
        (n, picked) => format!("Below: {} (+{})", under.join(", "), apps(n - picked)),
    };
    let above = (!over.is_empty()).then(|| format!("{}: {}", if picked { "Picked above" } else { "Above" }, over.join(", ")));
    match (above, more.is_empty()) {
        (Some(above), false) => format!("{above} · {more}"),
        (Some(above), true) => above,
        (None, false) => more,
        (None, true) => format!("{} above", apps(top)),
    }
}

/// Audio › Apps at rest: the picked apps and what a take does with them. The large form when the
/// room allows, a row when it's short, nothing under that.
fn picked_summary(s: &State, l: &Look, spare: f32) -> Option<El> {
    if spare < SUMMARY_ROW {
        return None;
    }
    let k = &l.k;
    let mut picked: Vec<_> = s.apps.iter().filter(|a| s.picked.contains(&a.key)).collect();
    picked.sort_by_key(|a| a.name.to_lowercase());
    let names: Vec<&str> = picked.iter().map(|a| a.name.as_str()).collect();
    let big = spare >= SUMMARY_LARGE;
    let size = if big { 44.0 } else { 30.0 };
    // The picked apps' icons side by side, a little overlapped, as one group.
    const MOST: usize = 5;
    let picture = if picked.is_empty() {
        row().size(size, size).radius(size * 0.26).center().fill(k.c.layer_03).child(icon(&APPS, size * 0.5).color(k.c.icon_muted))
    } else {
        let shown = &picked[..picked.len().min(MOST)];
        let pitch = (size * 0.78).round();
        el().size(size + pitch * (shown.len() - 1) as f32, size).children(
            shown.iter().enumerate().map(|(i, a)| app_icon(s, l, a.app_path.as_deref(), &a.name, size).pin(Some(i as f32 * pitch), Some(0.0), None, None)),
        )
    }
    .a11y_hidden();
    let mix = if s.prefs.audio.channels == Channels::Mono { "mono" } else { "stereo" };
    let only = match picked.len() {
        0 => String::new(),
        1 => format!("Only this app, in {mix}."),
        _ => format!("Only these apps, mixed to {mix}."),
    };
    let (title, body): (String, [&str; 1]) = if picked.is_empty() { ("No apps picked yet".into(), ["Pick the apps to record above."]) } else { (format::names(&names, 3), [only.as_str()]) };
    // Tall, it's a picture with a caption, centred in the room like the Screen map and the
    // Entire forms. Short, it's a line of words, so it starts where the chips and the note do.
    if big {
        return Some(large(l, "apps-summary", picture, title, &body, None));
    }
    Some(
        row().key("apps-summary").max_w(LARGE_TEXT_W).gap(12.0).center_y().child(picture).child(
            col()
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text(title).font(k.ty.ui_medium).color(k.c.text_strong).wrap())
                .child(text(body.join(" ")).font(k.ty.small).color(k.c.text_muted).wrap()),
        ),
    )
}

/// The least room the source card's large form needs: picture, title and two lines of body.
/// Entire Screen's picture is the display map, which scales down to 56 pt tall, so it fits less.
const LARGE_MIN: f32 = 172.0;
const LARGE_MIN_SCREEN: f32 = 136.0;
/// The widest the large form's words run.
const LARGE_TEXT_W: f32 = 520.0;
/// The microphone's waveform at the end of the row a short window shows.
const LISTEN_SMALL_W: f32 = 168.0;

/// The large form of an Entire source: a picture, a title and what it means, centred in the card.
/// The body comes as its sentences, one a line, so it never leaves a word alone on the last line.
fn large(l: &Look, key: &str, picture: El, title: String, body: &[&str], under: Option<El>) -> El {
    let k = &l.k;
    col()
        .key(key.to_owned())
        .w_full()
        .items_center()
        .gap(14.0)
        .child(picture)
        .child(
            col()
                .w_full()
                .max_w(LARGE_TEXT_W)
                .items_center()
                .gap(4.0)
                .child(text(title).font(rune::TextStyle::new(15.0, 600.0)).color(k.c.text_strong).align(Align::Center).wrap())
                .child(
                    col().w_full().items_center().role("paragraph").label(body.join(" ")).children(
                        body.iter().map(|line| text(*line).font(k.ty.small).color(k.c.text_muted).align(Align::Center).wrap().a11y_hidden()),
                    ),
                ),
        )
        .children(under.map(|u| u.mt(4.0)))
}

/// Entire Mac at rest: what it records, and the apps playing right now, read from the same
/// process list the Apps chips use. Nothing is tapped, so macOS's recording indicator stays off.
fn mac_large(s: &State, l: &Look) -> El {
    let k = &l.k;
    let tile = row().size(56.0, 56.0).radius(14.0).center().fill(k.c.layer_03).a11y_hidden().child(icon(&DISPLAY, 28.0).color(k.c.icon_muted));
    let body = [if s.prefs.audio.channels == Channels::Mono { "Every app, mixed to mono, alerts included." } else { "Every app, mixed to stereo, alerts included." }];
    let mut playing: Vec<_> = s.apps.iter().filter(|a| a.playing).collect();
    playing.sort_by_key(|a| a.name.to_lowercase());
    let names: Vec<&str> = playing.iter().map(|a| a.name.as_str()).collect();
    let under = if playing.is_empty() {
        text("Nothing is playing right now").key("playing-now").font(k.ty.small).color(k.c.text_muted).role("status")
    } else {
        const MOST: usize = 5;
        let shown = if playing.len() > MOST { MOST - 1 } else { playing.len() };
        let pill = |key: String| {
            row()
                .key(key)
                .h(30.0)
                .pl(6.0)
                .pr(10.0)
                .gap(7.0)
                .center_y()
                .radius(15.0)
                .fill(if l.dark { k.c.layer_02 } else { l.well })
                .border(1.0, l.card_line)
        };
        let mut pills: Vec<El> = playing[..shown]
            .iter()
            .map(|a| {
                pill(format!("now-{}", a.key))
                    .child(app_icon(s, l, a.app_path.as_deref(), &a.name, 18.0))
                    .child(text(a.name.clone()).font(k.ty.small).color(k.c.text_base))
                    .child(playing_bars(l))
            })
            .collect();
        if playing.len() > shown {
            pills
                .push(pill("now-more".into()).pl(10.0).child(text(format!("{} more", playing.len() - shown)).font(k.ty.small).color(k.c.text_muted)));
        }
        let said = format!("Playing now: {}", format::names(&names, MOST));
        // Named in words, so the bars aren't the only sign of what the pills mean.
        let label = row().h(30.0).center_y().child(text("Playing now").key("playing-label").font(k.ty.small).color(k.c.text_muted));
        row()
            .key("playing-now")
            .w_full()
            .flex_wrap()
            .justify_center()
            .gap(8.0)
            .role("status")
            .label(said)
            .child(label.a11y_hidden())
            .children(pills.into_iter().map(|p| p.a11y_hidden()))
    };
    large(l, "entire-mac", tile, "Everything your Mac plays".into(), &body, Some(under))
}

/// The microphone's name as its picker shows it.
fn mic_name(s: &State) -> String {
    match s.mic() {
        _ if s.mic_missing() => "Disconnected microphone".to_owned(),
        Some(input) => input.name.clone(),
        None => "No microphone".to_owned(),
    }
}

/// What Microphone records, or why it can't: a title and its sentences, for either form.
fn mic_words(s: &State) -> (String, Vec<&'static str>) {
    match s.mic() {
        _ if s.mic_missing() => ("The microphone you chose isn’t connected".into(), vec!["Reconnect it, or choose another microphone."]),
        None => ("No microphone".into(), vec!["Connect a microphone, a headset or an audio interface to record it."]),
        Some(input) => {
            let mut body = vec!["Only what it hears, none of the sound your Mac plays."];
            if input.channels > 2 {
                body.push("Its first two inputs, as left and right.");
            }
            (input.name.clone(), body)
        }
    }
}

/// Microphone at rest: which one, what it records, and whether it follows the Mac's input.
/// Nothing is opened to draw it, so macOS's microphone indicator stays off.
fn mic_large(s: &State, l: &Look) -> El {
    let k = &l.k;
    let gone = s.mic().is_none() || s.mic_missing();
    let tile = row()
        .size(56.0, 56.0)
        .radius(14.0)
        .center()
        .fill(k.c.layer_03)
        .a11y_hidden()
        .child(icon(if gone { &WARNING } else { &MIC }, 28.0).color(if gone { k.c.warning.icon } else { k.c.icon_muted }));
    let (title, body) = mic_words(s);
    let follows = (!gone && s.prefs.mic.is_none())
        .then(|| text("The input chosen in System Settings › Sound").key("mic-follows").font(k.ty.small).color(k.c.text_muted));
    let hears = s.listen_to().map(|m| listening(s, l, "listen", LISTEN_H, &m.name).w_full().max_w(LARGE_TEXT_W).mt(14.0));
    let under = match (follows, hears) {
        (None, None) => None,
        (follows, hears) => Some(col().w_full().items_center().children(follows).children(hears)),
    };
    large(l, "microphone", tile, title, &body, under)
}

/// What the microphone hears at rest (`State::listen_to`), `h` tall: the newest on the right and
/// the oldest fading out on the left, as a take's scope draws it, in grey until a take turns it red.
/// The bars move without the view being built again (`Listen::draw`). The caller sets its width.
fn listening(s: &State, l: &Look, key: &str, h: f32, name: &str) -> El {
    s.listen.set_height(h);
    let bars = (0..LISTEN_BARS).map(|i| {
        el().key(format!("{key}-{i}"))
            .radius(1.0)
            .fill(l.wave_rest)
            .absolute(i as f32 * LISTEN_PITCH, 0.0)
            .size(LISTEN_BAR_W, h)
            .live_rect(&s.listen.bars[i])
    });
    let strip = el()
        .key(format!("{key}-strip"))
        .pin(None, Some(0.0), Some(0.0), None)
        .w(LISTEN_BARS as f32 * LISTEN_PITCH)
        .h(h)
        .live_offset(&s.listen.strip)
        .children(bars);
    el().key(key.to_owned())
        .h(h)
        .clip_fade((h * 1.5).min(96.0), 0.0, 0.0, 0.0)
        .child(strip)
        .role("img")
        .label(format!("What {name} hears now"))
}

/// Entire Screen at rest: the displays as they're arranged, the chosen one marked, each with the
/// apps whose windows are on it. Clicking one records it. Nothing is captured to draw it.
fn screen_large(s: &State, l: &Look) -> El {
    let sound = s.prefs.video.audio;
    let room = s.scope.room.get();
    // What the words under it take: title, two lines of body and the gaps.
    let map_h = (room[1] - 78.0).clamp(MAP_MIN, MAP_MAX);
    let map_w = (room[0] - 32.0).max(120.0);
    let map = display_map(s, l, map_w, map_h, false);
    if s.display_missing() {
        return large(
            l,
            "entire-screen",
            map,
            "The display you chose isn’t connected".into(),
            &["Reconnect it, or choose another display to record."],
            None,
        );
    }
    let name = s.display().map_or("the screen".to_owned(), |d| short_display(&d.name));
    let body = [if sound { "Every window, with everything the Mac plays." } else { "Every window, without sound." }];
    large(l, "entire-screen", map, format!("Everything on {name}"), &body, None)
}

/// Screen › Area's display and the size its picture takes, as big as the card allows.
fn area_fit(s: &State) -> Option<(&Display, f32, f32)> {
    let d = s.display().filter(|d| !s.display_missing() && d.frame[2] > 0.0 && d.frame[3] > 0.0)?;
    let room = s.scope.room.get();
    // What the words under it take, as for the map.
    let (bw, bh) = ((room[0] - 32.0).max(120.0), (room[1] - 78.0).clamp(MAP_MIN, MAP_MAX));
    let scale = (bw as f64 / d.frame[2]).min(bh as f64 / d.frame[3]);
    Some((d, (d.frame[2] * scale).floor() as f32, (d.frame[3] * scale).floor() as f32))
}

/// Whether the Record page shows Screen › Area's editor, the card's room allowing, as
/// [`source`] decides: the display it's for, and how wide its picture is in points. What the
/// page takes a picture of, and how large (`State::poll`).
pub fn area_drawn(s: &State) -> Option<(u32, f32)> {
    let large = s.prefs.kind == Kind::Screen && s.mode == Mode::EntireMac && s.area && fills(s) && s.scope.room.get()[1] >= LARGE_MIN_SCREEN;
    if !large {
        return None;
    }
    area_fit(s).map(|(d, w, _)| (d.id, w))
}

/// Screen › Area at rest: the chosen display alone, as big as the card allows, with the area
/// marked on it. It shows the display as it is, a picture taken about once a second; until one
/// comes, a sketch drawn from the window list, as Entire Screen's map is.
fn area_large(s: &State, l: &Look) -> El {
    let Some((d, w, h)) = area_fit(s) else { return screen_large(s, l) };
    let part = d.area(s.area_of(d.id));
    let name = if s.displays.len() > 1 { short_display(&d.name) } else { "the screen".to_owned() };
    let body = ["Drag to draw the area, or drag inside it to move it."];
    large(l, "screen-area", area_editor(s, l, d, w, h), format!("{} × {} of {name}", part.width, part.height), &body, None)
}

/// Which of an area's edges a drag moves: left, top, right and bottom. All four move it whole.
#[derive(Clone, Copy)]
struct Grip(bool, bool, bool, bool);

/// An area dragged on display `id`'s `size`-point picture: from where it was at the press, by
/// the pointer's travel. With no `grip`, a new one is drawn from the press to the pointer.
/// Escape puts it back; letting go keeps it, for that display, from then on.
fn drag_area(s: &mut State, d: &Drag, id: u32, size: [f32; 2], grip: Option<Grip>) {
    match d.phase {
        Phase::Down => {
            let at = s.area_of(id);
            s.area_edit = Some((id, at, at));
        }
        Phase::Move => {
            let Some((on, from, _)) = s.area_edit.filter(|e| e.0 == id) else { return };
            let (fx, fy) = ((d.dx / size[0]) as f64, (d.dy / size[1]) as f64);
            let now = match grip {
                // A press that hasn't travelled is a click, which leaves the area as it was.
                None if d.dx.hypot(d.dy) < 4.0 => from,
                None => Area::spanning(
                    (d.start_x / size[0]) as f64,
                    (d.start_y / size[1]) as f64,
                    (d.x / size[0]) as f64,
                    (d.y / size[1]) as f64,
                    true,
                    true,
                ),
                Some(Grip(true, true, true, true)) => from.moved(fx, fy),
                Some(Grip(left, top, right, bottom)) => {
                    let [x, y, w, h] = from.fractions();
                    let by = |at: f64, moves: bool, by: f64| if moves { at + by } else { at };
                    Area::spanning(by(x, left, fx), by(y, top, fy), by(x + w, right, fx), by(y + h, bottom, fy), !left, !top)
                }
            };
            s.area_edit = Some((on, from, now));
        }
        Phase::Up => {
            if let Some((on, from, now)) = s.area_edit.take() && on == id && !d.cancelled() && now != from {
                s.prefs.areas.insert(id, now);
            }
        }
    }
}

/// The arrow keys move display `id`'s area by 1% of the display, 10% with ⇧; with ⌥ they move
/// its right and bottom edges instead.
fn nudge_area(s: &mut State, id: u32, ev: &rune::KeyEvent) -> bool {
    let step = if ev.mods.shift { 0.1 } else { 0.01 };
    let (dx, dy) = match ev.key {
        rune::Key::Left => (-step, 0.0),
        rune::Key::Right => (step, 0.0),
        rune::Key::Up => (0.0, -step),
        rune::Key::Down => (0.0, step),
        _ => return false,
    };
    let at = s.area_of(id);
    let now = if ev.mods.alt {
        let [x, y, w, h] = at.fractions();
        Area::spanning(x, y, x + w + dx, y + h + dy, true, true)
    } else {
        at.moved(dx, dy)
    };
    s.prefs.areas.insert(id, now);
    true
}

/// Display `d` as a `w` × `h` picture with its area marked: the rest dimmed, the area outlined,
/// a handle at each corner and its size in pixels inside it. Drag across the picture to draw a
/// new area, inside the area to move it, and at an edge or a corner to resize it.
fn area_editor(s: &State, l: &Look, d: &Display, w: f32, h: f32) -> El {
    use rune::Cursor::{Crosshair, Move, ResizeEw, ResizeNesw, ResizeNs, ResizeNwse};
    let (id, size) = (d.id, [w, h]);
    let area = s.area_of(id);
    let part = d.area(area);
    let [fx, fy, fw, fh] = area.fractions();
    let (ax, ay) = ((fx * w as f64).round() as f32, (fy * h as f64).round() as f32);
    let (aw, ah) = (((fx + fw) * w as f64).round() as f32 - ax, ((fy + fh) * h as f64).round() as f32 - ay);
    let name = short_display(&d.name);
    let tile = el().pin(Some(0.0), Some(0.0), None, None).size(w, h).radius(6.0);
    let picture = match s.area_shot_of {
        Some((on, ..)) if on == id => display_shot(l, &s.area_shot, w, &name, tile),
        _ => display_picture(s, l, d, w, h, false, true, &name, tile, (1.0, l.meter_edge), Some([ax, ay, aw, ah])),
    }
    .inert();
    // What's left out, dimmed: four bands around the area, inside the picture's rounded corners.
    let shade = srgb(0, 0, 0).alpha(if l.dark { 0.62 } else { 0.38 });
    let band = |x: f32, y: f32, bw: f32, bh: f32| (bw > 0.0 && bh > 0.0).then(|| el().pin(Some(x), Some(y), None, None).size(bw, bh).fill(shade));
    let dim = el()
        .pin(Some(0.0), Some(0.0), None, None)
        .size(w, h)
        .clip_rounded(6.0)
        .inert()
        .children(band(0.0, 0.0, w, ay))
        .children(band(0.0, ay + ah, w, h - ay - ah))
        .children(band(0.0, ay, ax, ah))
        .children(band(ax + aw, ay, w - ax - aw, ah));
    let pill = (aw >= 104.0 && ah >= 36.0).then(|| {
        row()
            .h(20.0)
            .px(7.0)
            .radius(5.0)
            .center_y()
            .fill(l.accent)
            .child(text(format!("{} × {}", part.width, part.height)).font(l.tnum(11.0, 600.0)).color(Color::WHITE).nowrap())
    });
    let frame = el()
        .key("area-frame")
        .pin(Some(ax), Some(ay), None, None)
        .size(aw, ah)
        .border(1.5, l.accent)
        .cursor(Move)
        .on_drag(move |s: &mut State, d: &mut Drag, _| drag_area(s, d, id, size, Some(Grip(true, true, true, true))))
        .child(row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().inert().children(pill));
    // Grips straddle the outline: the edges between the corners, the corners over both.
    const EDGE: f32 = 8.0;
    const CORNER: f32 = 16.0;
    let grab = |key: &str, x: f32, y: f32, gw: f32, gh: f32, cursor: rune::Cursor, grip: Grip| {
        el().key(format!("area-{key}"))
            .pin(Some(x), Some(y), None, None)
            .size(gw.max(0.0), gh.max(0.0))
            .cursor(cursor)
            .on_drag(move |s: &mut State, d: &mut Drag, _| drag_area(s, d, id, size, Some(grip)))
    };
    let (between_w, between_h) = (aw - CORNER, ah - CORNER);
    let edges = [
        grab("left", ax - EDGE / 2.0, ay + CORNER / 2.0, EDGE, between_h, ResizeEw, Grip(true, false, false, false)),
        grab("right", ax + aw - EDGE / 2.0, ay + CORNER / 2.0, EDGE, between_h, ResizeEw, Grip(false, false, true, false)),
        grab("top", ax + CORNER / 2.0, ay - EDGE / 2.0, between_w, EDGE, ResizeNs, Grip(false, true, false, false)),
        grab("bottom", ax + CORNER / 2.0, ay + ah - EDGE / 2.0, between_w, EDGE, ResizeNs, Grip(false, false, false, true)),
    ];
    let corner = |key: &str, x: f32, y: f32, cursor: rune::Cursor, grip: Grip| {
        let knob = el().size(8.0, 8.0).radius(2.0).fill(Color::WHITE).border(1.5, l.accent);
        grab(key, x - CORNER / 2.0, y - CORNER / 2.0, CORNER, CORNER, cursor, grip).child(row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().child(knob))
    };
    let corners = [
        corner("top-left", ax, ay, ResizeNwse, Grip(true, true, false, false)),
        corner("top-right", ax + aw, ay, ResizeNesw, Grip(false, true, true, false)),
        corner("bottom-left", ax, ay + ah, ResizeNesw, Grip(true, false, false, true)),
        corner("bottom-right", ax + aw, ay + ah, ResizeNwse, Grip(false, false, true, true)),
    ];
    let across = (fx * 100.0).round();
    let down = (fy * 100.0).round();
    el()
        .key("area-map")
        .size(w, h)
        // The picture's corners, for the focus ring.
        .radius(6.0)
        .cursor(Crosshair)
        .role("group")
        .label("Area to record")
        .description(format!(
            "{} by {} pixels of {name}, {across}% from the left and {down}% from the top. The arrow keys move it; with Option they resize it.",
            part.width, part.height
        ))
        .focusable(true)
        .keyboard_focus_only()
        .focus_ring(2.0, 2.0, l.ring)
        .on_drag(move |s: &mut State, d: &mut Drag, _| drag_area(s, d, id, size, None))
        .on_key(move |s: &mut State, ev, _| nudge_area(s, id, ev))
        .child(picture)
        .child(dim)
        .child(frame.a11y_hidden())
        .children(edges.map(|e| e.a11y_hidden()))
        .children(corners.map(|e| e.a11y_hidden()))
}

/// How many of a display tile's `apps` icons show across `room`, and whether a "+N" follows:
/// as many as fit, the `picked` ones (which come first) never given up for the count.
fn map_slots(apps: usize, picked: usize, room: f32, size: f32, gap: f32) -> (usize, bool) {
    const COUNT_W: f32 = 18.0;
    let fits = |n: usize, count: bool| n as f32 * size + n.saturating_sub(1) as f32 * gap + if count { gap + COUNT_W } else { 0.0 } <= room;
    if apps <= 6 && fits(apps, false) {
        return (apps, false);
    }
    let fit = (0..=apps.min(6)).rev().find(|n| fits(*n, false)).unwrap_or(0);
    let shown = (0..=fit).rev().find(|n| fits(*n, true)).unwrap_or(0).max(picked.min(fit));
    // Never a count alone: with no room for an icon beside it, the icons that fit, uncounted.
    if shown == 0 {
        return (fit, false);
    }
    (shown, apps > shown && fits(shown, true))
}

/// Whether each display's tile in a `w` × `h` map is big enough to show its name beside its
/// icons: 76 × 40 pt. Where one isn't, Apps mode's map of several displays steps aside, as tiles
/// showing a stray icon or a count don't say which display is which. The picker over the chips
/// names the one chosen, and a note under them where a picked app is.
fn map_names(s: &State, w: f32, h: f32) -> bool {
    let frames: Vec<_> = s.displays.iter().filter(|d| d.frame[2] > 0.0 && d.frame[3] > 0.0).collect();
    if frames.len() < 2 {
        return true;
    }
    let x0 = frames.iter().map(|d| d.frame[0]).fold(f64::MAX, f64::min);
    let y0 = frames.iter().map(|d| d.frame[1]).fold(f64::MAX, f64::min);
    let x1 = frames.iter().map(|d| d.frame[0] + d.frame[2]).fold(f64::MIN, f64::max);
    let y1 = frames.iter().map(|d| d.frame[1] + d.frame[3]).fold(f64::MIN, f64::max);
    let scale = (w as f64 / (x1 - x0)).min(h as f64 / (y1 - y0));
    // Less the gap that keeps the tiles' edges apart, 3 pt each side.
    frames.iter().all(|d| (d.frame[2] * scale) as f32 - 6.0 >= 76.0 && (d.frame[3] * scale) as f32 - 6.0 >= 40.0)
}

/// The displays drawn to scale in a `w` × `h` box, as System Settings arranges them. With `picks`,
/// for Apps mode: the picked apps' icons come first and the rest are faint, and a display holding
/// a picked app the chosen one doesn't gets an amber ring; clicking it records there.
fn display_map(s: &State, l: &Look, w: f32, h: f32, picks: bool) -> El {
    let k = &l.k;
    let away = if picks { s.picked_away() } else { Vec::new() };
    let picked = |a: &WindowedApp| picks && s.screen_picked.contains(&a.key);
    let frames: Vec<_> = s.displays.iter().filter(|d| d.frame[2] > 0.0 && d.frame[3] > 0.0).collect();
    let chosen = if s.display_missing() { None } else { s.display().map(|d| d.id) };
    let known = s.screen_allowed == Some(true) || s.demo;
    if frames.is_empty() {
        return row().size(72.0, 56.0).radius(14.0).center().fill(k.c.layer_03).a11y_hidden().child(icon(&DISPLAY, 28.0).color(k.c.icon_muted));
    }
    let x0 = frames.iter().map(|d| d.frame[0]).fold(f64::MAX, f64::min);
    let y0 = frames.iter().map(|d| d.frame[1]).fold(f64::MAX, f64::min);
    let x1 = frames.iter().map(|d| d.frame[0] + d.frame[2]).fold(f64::MIN, f64::max);
    let y1 = frames.iter().map(|d| d.frame[1] + d.frame[3]).fold(f64::MIN, f64::max);
    let scale = (w as f64 / (x1 - x0)).min(h as f64 / (y1 - y0));
    let (bw, bh) = (((x1 - x0) * scale).round() as f32, ((y1 - y0) * scale).round() as f32);
    let several = frames.len() > 1;
    let pickable = several && !s.busy();
    // Displays touch in the arrangement; a gap keeps their edges apart.
    const GAP: f32 = 3.0;
    let screens = frames.iter().map(|d| {
        let (x, y) = (((d.frame[0] - x0) * scale) as f32, ((d.frame[1] - y0) * scale) as f32);
        let (dw, dh) = ((d.frame[2] * scale) as f32 - 2.0 * GAP, (d.frame[3] * scale) as f32 - 2.0 * GAP);
        let on = chosen == Some(d.id);
        let name = short_display(&d.name);
        let mut apps: Vec<&WindowedApp> = s.windows.iter().filter(|a| a.on(d.id) > 0).collect();
        apps.sort_by_key(|a| (!picked(a), std::cmp::Reverse(a.on(d.id)), a.name.to_lowercase()));
        let warn = !on && away.iter().any(|a| a.on(d.id) > 0);
        let count: usize = apps.iter().map(|a| a.on(d.id)).sum();
        let windows = match count {
            0 => "no windows".to_owned(),
            1 => "1 window".to_owned(),
            n => format!("{n} windows"),
        };
        // As many icons as fit across, the rest counted; a big display gets bigger icons, and a
        // short one smaller ones rather than none, since they're what tells the displays apart.
        // A small tile packs them. The picked apps' icons come first and keep their places: the
        // count takes only room they leave, and with none left it goes, the tooltip naming all.
        let size = (dh / 7.0).clamp(if dh < 56.0 { 14.0 } else { 16.0 }, 22.0).round();
        let (gap, inset) = if dw < 80.0 { (2.0, 10.0) } else { (4.0, 16.0) };
        let (shown, counted) = map_slots(apps.len(), apps.iter().filter(|a| picked(a)).count(), dw - inset, size, gap);
        let mut icons = row().gap(gap).center_y().a11y_hidden();
        for a in &apps[..shown] {
            let tile = app_icon(s, l, s.window_icon(a).as_deref(), &a.name, size).help(a.name.clone());
            icons = icons.child(if picks && !picked(a) { tile.opacity(0.35) } else { tile });
        }
        if counted {
            icons = icons.child(text(format!("+{}", apps.len() - shown)).font(k.ty.text_xsmall).color(k.c.text_muted));
        }
        // Name and icons fit from 40 pt, closer together in a short tile.
        let icons_only = picks && dh < 40.0 && dh >= size + 6.0;
        let fill = if on { l.accent_soft } else { l.well };
        let edge = (if on || warn { 1.5 } else { 1.0 }, if on { l.accent } else if warn { k.c.warning.fg } else { l.meter_edge });
        let tile = |e: El| e.key(format!("map-{}", d.id)).pin(Some(x + GAP), Some(y + GAP), None, None).size(dw, dh).radius(6.0);
        // Big enough, the tile is a picture of the display: its windows where they are, and its
        // name in a corner. Smaller, the name and the apps' icons say what's on it.
        let mut screen = if known && dw >= PICTURE_W && dh >= PICTURE_H {
            display_picture(s, l, d, dw, dh, picks, on, &name, tile(el()), edge, None)
        } else {
            tile(col())
                .center()
                .gap(if dh < 50.0 { 3.0 } else { 6.0 })
                .fill(fill)
                .border(edge.0, edge.1)
                // Too short for both, a tile in Apps mode keeps the icons, which say where the picked
                // apps are; its full name is in the picker and the tooltip.
                .children((dw >= 64.0 && dh >= 28.0 && !(icons_only && !apps.is_empty())).then(|| {
                    text(fit_words(&name, dw - 12.0))
                        .font(if on { k.ty.text_xsmall_medium } else { k.ty.text_xsmall })
                        .color(if on { k.c.text_strong } else { k.c.text_muted })
                        .truncate()
                        .max_w(dw - 12.0)
                        .a11y_hidden()
                }))
                .children((dw >= 40.0 && (dh >= 40.0 || icons_only) && !apps.is_empty()).then_some(icons))
        };
        // Before recording is allowed there's no window list: say so, rather than "no windows".
        let mut said = if known { format!("{name}, {} by {}, {windows}", d.width, d.height) } else { format!("{name}, {} by {}", d.width, d.height) };
        let here: Vec<&str> = apps.iter().filter(|a| picked(a)).map(|a| a.name.as_str()).collect();
        if !here.is_empty() {
            said += &format!(", with {} picked", format::names(&here, 3));
        }
        // The icons, by name: what tells one display from another.
        let all: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        let whose = match (known, all.is_empty()) {
            (false, _) => "Window list unavailable until recording is allowed".to_owned(),
            (true, true) => String::new(),
            (true, false) => format!("Apps on this display: {}", format::names(&all, 4)),
        };
        let verb = if on { "Recording" } else { "Record" };
        let tip = match (known, all.is_empty()) {
            (false, _) => format!("{verb} {name} · window list unavailable until recording is allowed"),
            (true, false) => format!("{verb} {name} · {}", format::names(&all, 4)),
            (true, true) => format!("{verb} {name}"),
        };
        if pickable {
            let id = d.id;
            let main = d.main;
            screen = screen
                .role("radio")
                .checked(on)
                .label(said)
                .description(whose)
                .help(tip)
                .focusable(true)
                .keyboard_focus_only()
                .press_on_return()
                .on_press(move |s: &mut State| {
                    // The main display while following the menu bar stays "Main Display".
                    if !(main && s.prefs.display.is_none()) {
                        s.prefs.display = Some(id);
                    }
                });
            if !on {
                screen = screen.hover_fill(k.c.hover).press_fill(k.c.pressed);
            }
        } else {
            screen = screen.a11y_hidden();
        }
        screen
    });
    let map = el().key("display-map").size(bw, bh).children(screens);
    if pickable {
        map.role("radiogroup").label("Display")
    } else {
        let one = frames[0];
        let on: Vec<&str> = s.windows.iter().filter(|a| a.on(one.id) > 0).map(|a| a.name.as_str()).collect();
        let count: usize = s.windows.iter().map(|a| a.on(one.id)).sum();
        let said = format!("{}, {} window{} open", short_display(&one.name), count, if count == 1 { "" } else { "s" });
        match (known, on.is_empty()) {
            (false, _) => map.role("img").label(short_display(&one.name)).description("Window list unavailable until recording is allowed"),
            (true, true) => map.role("img").label(said),
            (true, false) => map.role("img").label(format!("{said}: {}", format::names(&on, 4))),
        }
    }
}

/// The least size a display's tile draws its windows at, rather than its name and icons.
const PICTURE_W: f32 = 150.0;
const PICTURE_H: f32 = 96.0;

/// A window's close, minimize and zoom buttons, blended into its title bar in the picture.
const LIGHTS: [(u8, u8, u8); 3] = [(0xff, 0x5f, 0x57), (0xfe, 0xbc, 0x2e), (0x28, 0xc8, 0x40)];

/// `t` of the way from `a` to `b`, in linear light.
fn mix(a: Color, b: Color, t: f32) -> Color {
    Color { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: 1.0 }
}

/// A display's tile as a picture of what's on it: each window where it is, front ones over back
/// ones, with its app's icon, and the display's name in a corner. Entire Screen records it all,
/// the menu bar too. In Apps mode a take holds only the picked apps' windows, whole, whatever
/// covered them: they're drawn last, in the accent, over faint shapes of the rest. A display
/// other than the one chosen is dimmed. `tile` is the tile's frame; `edge` its outline. With
/// `area`, a rect in the tile's points, the icons of windows centred outside it are faint, as the
/// area editor's shade dims the rest: app icons draw over shapes drawn after them.
#[allow(clippy::too_many_arguments)]
fn display_picture(s: &State, l: &Look, d: &Display, dw: f32, dh: f32, picks: bool, on: bool, name: &str, tile: El, edge: (f32, Color), area: Option<[f32; 4]>) -> El {
    let full = |e: El| e.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let (sx, sy) = (dw as f64 / d.frame[2], dh as f64 / d.frame[3]);
    let wall = if on { mix(l.well, l.accent, if l.dark { 0.1 } else { 0.06 }) } else { l.well };
    let (base, line, title) = if l.dark {
        (srgb(0x2e, 0x30, 0x35), srgb(0x56, 0x59, 0x61), srgb(0x3e, 0x40, 0x47))
    } else {
        (Color::WHITE, srgb(0xc2, 0xc5, 0xcc), srgb(0xe8, 0xe9, 0xec))
    };
    let lit = |a: &WindowedApp| !picks || s.screen_picked.contains(&a.key);
    let mut all: Vec<(&WindowedApp, WindowFrame)> = s
        .windows
        .iter()
        .flat_map(|a| a.windows.iter().zip(&a.frames).filter(|(at, _)| **at == d.id).map(move |(_, f)| (a, *f)))
        .collect();
    // Back to front; in Apps mode the picked ones after every other.
    all.sort_by_key(|(a, f)| (lit(a), std::cmp::Reverse(f.depth)));
    let windows = all.into_iter().map(|(a, f)| {
        let (x, y) = (((f.x as f64 - d.frame[0]) * sx) as f32, ((f.y as f64 - d.frame[1]) * sy) as f32);
        let (w, h) = (((f.w as f64 * sx) as f32).max(3.0), ((f.h as f64 * sy) as f32).max(3.0));
        let shown = lit(a);
        let (fill, rim, head) = match (picks, shown) {
            (true, true) => (mix(base, l.accent, if l.dark { 0.3 } else { 0.12 }), l.accent, mix(title, l.accent, if l.dark { 0.42 } else { 0.22 })),
            (_, true) => (base, line, title),
            (_, false) => (mix(wall, base, 0.4), mix(wall, line, 0.5), mix(wall, title, 0.45)),
        };
        // A title bar, and its three buttons where there's room, so each reads as a window.
        let bar_h = (28.0 * sy as f32).clamp(3.0, 9.0).round();
        let dot = (bar_h * 0.42).clamp(2.0, 4.0);
        let lights = (shown && w >= 72.0 && bar_h >= 6.0).then(|| {
            let lamp = |c: Color| el().size(dot, dot).radius(dot / 2.0).fill(c);
            row().pin(Some(bar_h * 0.6), Some(0.0), None, Some(0.0)).gap(dot * 0.7).center_y().children(LIGHTS.map(|(r, g, b)| lamp(mix(head, srgb(r, g, b), if l.dark { 0.7 } else { 0.85 }))))
        });
        let bar = el().pin(Some(1.0), Some(1.0), Some(1.0), None).h(bar_h - 1.0).fill(head).children(lights);
        let size = (w.min(h - bar_h) * 0.36).min(28.0).floor();
        let (cx, cy) = (x + w / 2.0, y + (bar_h + h) / 2.0);
        let left_out = area.is_some_and(|[ax, ay, aw, ah]| cx < ax || cx > ax + aw || cy < ay || cy > ay + ah);
        let mark = (size >= 12.0).then(|| {
            let icon = app_icon(s, l, s.window_icon(a).as_deref(), &a.name, size);
            let icon = if !shown { icon.opacity(0.35) } else if left_out { icon.opacity(0.4) } else { icon };
            el().pin(Some(0.0), Some(bar_h), Some(0.0), Some(0.0)).child(full(row()).center().child(icon))
        });
        el().pin(Some(x), Some(y), None, None).size(w, h).radius(if w < 24.0 { 2.0 } else { 3.0 }).fill(fill).border(1.0, rim).clip_rounded(if w < 24.0 { 2.0 } else { 3.0 }).child(bar).children(mark)
    });
    // The menu bar's strip, which Entire Screen records and an app-only take doesn't.
    let bar = (d.main && !picks).then(|| el().pin(Some(0.0), Some(0.0), Some(0.0), None).h((24.0 * sy as f32).clamp(2.0, 5.0)).fill(if l.dark { srgb(0x4a, 0x4c, 0x53) } else { srgb(0xd9, 0xdb, 0xdf) }));
    let label = display_label(l, name, dw, on);
    tile.fill(wall)
        .clip_rounded(6.0)
        .child(full(el()).opacity(if on { 1.0 } else { 0.55 }).children(windows).children(bar))
        .child(label)
        // Drawn over the windows, which run to the display's edges.
        .child(full(el()).radius(6.0).border(edge.0, edge.1))
        .a11y_hidden()
}

/// A display's tile as a picture taken of it, `dw` points wide, with its name in a corner as
/// [`display_picture`] has it. Medio's own window is left out, as a take leaves it out.
fn display_shot(l: &Look, shot: &Pixels, dw: f32, name: &str, tile: El) -> El {
    tile.fill(l.well)
        .clip_rounded(6.0)
        .pixels(shot)
        .child(display_label(l, name, dw, true))
        // A light desktop would melt into the light well without an edge, and a border on the
        // picture itself sits under its pixels: draw it over them.
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(6.0).border(1.0, if l.dark { Color::WHITE.alpha(0.12) } else { Color::BLACK.alpha(0.16) }))
        .a11y_hidden()
}

/// A display tile's name, in its bottom-left corner; `on` for the display chosen.
fn display_label(l: &Look, name: &str, dw: f32, on: bool) -> El {
    let k = &l.k;
    row()
        .pin(Some(6.0), None, None, Some(6.0))
        .h(18.0)
        .px(6.0)
        .radius(4.0)
        .center_y()
        .fill(if l.dark { srgb(0x18, 0x19, 0x1c).alpha(0.88) } else { Color::WHITE.alpha(0.92) })
        .child(
            text(fit_words(name, dw - 24.0))
                .font(if on { k.ty.text_xsmall_medium } else { k.ty.text_xsmall })
                .color(if on { k.c.text_strong } else { k.c.text_muted })
                .truncate()
                .max_w(dw - 24.0),
        )
}

/// While a take runs, the source can't change: say what's being recorded instead.
fn recording_from(s: &State, l: &Look) -> El {
    let k = &l.k;
    let draft = match &s.rec {
        Rec::Recording(session) => Some(&session.draft),
        Rec::Starting(draft) => Some(draft),
        _ => None,
    };
    let (title, line) = match draft {
        Some(d) => {
            let line = match &d.video {
                Some(v) => format!("{} × {} · {} · {} fps{}", v.width, v.height, v.codec.label(), v.fps, if v.sound { "" } else { " · No sound" }),
                None => {
                    let a = d.audio_settings();
                    format!("{} · {}", a.format.label(), a.summary(TYPICAL_RATE))
                }
            };
            // "Recording Built-in Retina Display", but "Recording from Discord".
            let whole_display = d.video.is_some() && d.apps.is_empty();
            (if whole_display { format!("Recording {}", d.source) } else { format!("Recording from {}", d.source) }, line)
        }
        None => ("Saving…".to_owned(), String::new()),
    };
    let tiles = match draft {
        Some(d) if !d.apps.is_empty() => {
            let mut stack = row().center_y();
            for (i, p) in d.apps.iter().take(3).enumerate() {
                let tile = app_icon(s, l, Some(p), &d.source, 32.0);
                stack = stack.child(if i == 0 { tile } else { tile.ml(-8.0) });
            }
            stack
        }
        _ => row()
            .size(32.0, 32.0)
            .radius(8.0)
            .center()
            .fill(k.c.layer_03)
            .child(icon(if draft.is_some_and(|d| d.mic) { &MIC } else { &DISPLAY }, 17.0).color(k.c.icon_muted)),
    };
    // Picked apps on a display: which one, and who the take leaves out.
    let scope = draft.and(s.take_scope.as_ref()).map(|(display, out)| match out.as_slice() {
        [] => (format!("Windows on {display}"), k.c.text_muted),
        [one] => (format!("{one} left out: no window on {display}"), k.c.warning.fg),
        _ => (format!("{} left out: no windows on {display}", format::names(out, 3)), k.c.warning.fg),
    });
    // A card under 480 pt gives the lock's words to the source and format, which wrap.
    let roomy = s.scope.card.get() == 0.0 || s.scope.card.get() >= 480.0;
    // Read as sentences, with the "·" as pauses, rather than the words run together.
    let mut said = if line.is_empty() { format!("{title}.") } else { format!("{title}. {}.", format::said(&line)) };
    if let Some((note, _)) = &scope {
        said += &format!(" {note}.");
    }
    if draft.is_some() {
        said += " Locked while recording.";
    }
    // A toast's opened words over the scope's head (`busy_strip`): its ● REC and note stand
    // here meanwhile, as the head draws them, the note in its short form. VoiceOver still hears
    // them from the head, under the toast.
    let covered = s.scope.covered.get();
    let rec = match &s.rec {
        Rec::Recording(session) if covered => {
            let font = rune::TextStyle::new(11.0, 650.0).features("'tnum' 1");
            let note = live_note(session);
            // The dot, its gap and the word, then the note and its gap.
            let wide = 14.0 + rune::text::measure("REC", &[], font.clone(), None).0
                + note.as_ref().map_or(0.0, |(_, short, _)| 8.0 + rune::text::measure(short, &[], k.ty.small, None).0);
            // Cut short, its whole words show under the pointer, as the scope's note does.
            let note = note.map(|(full, short, warn)| text(short).key("recording-note").font(k.ty.small).color(if warn { k.c.warning.fg } else { k.c.text_muted }).min_w(0.0).truncate().help_when_truncated(full));
            Some((
                wide,
                row()
                    .key("recording-rec")
                    .gap(8.0)
                    .center_y()
                    .shrink()
                    .min_w(0.0)
                    .a11y_hidden()
                    .child(
                        row()
                            .gap(7.0)
                            .center_y()
                            .child(l.pulse(el().size(7.0, 7.0).radius(3.5).fill(l.red), 1.4, 0.0, 0.3))
                            .child(text("REC").font(font).color(l.red_text)),
                    )
                    .children(note),
            ))
        }
        _ => None,
    };
    // Narrow, ● REC and its note stand beside the source and format only where neither then
    // takes a line more. Otherwise they take a line of their own under them, which keep their
    // width. Bare, ● REC mostly fits, and a line of its own would take the toast's room.
    // The words' width without them: the card less its padding, the tiles (32 pt, each more
    // 24) and their gap, and the lock with its gap. Beside, ● REC and its gap come off too.
    let tiles_w = draft.map_or(0, |d| d.apps.len().min(3)).max(1) as f32 * 24.0 + 8.0;
    let alone = s.scope.card.get() - 28.0 - tiles_w - 12.0 - 24.0;
    // The source and format stop at two lines; the scope's words wrap on as far as they go.
    let fits = |wide: f32| {
        let lines = |words: &str, style: rune::TextStyle, most: f32| {
            let one = rune::text::measure("X", &[], style.clone(), None).1;
            let at = |w: f32| (rune::text::measure(words, &[], style.clone(), Some(w.max(1.0))).1 / one).round().min(most);
            at(alone) == at(alone - wide - 12.0)
        };
        lines(&title, k.ty.ui_medium, 2.0) && lines(&format::dotted(&line), k.ty.small, 2.0) && scope.as_ref().is_none_or(|(note, _)| lines(note, k.ty.small, f32::INFINITY))
    };
    let (beside, under) = match rec {
        Some((wide, r)) if !roomy && !fits(wide) => (None, Some(r.mt(2.0).h(14.0))),
        rec => (rec.map(|(_, r)| r), None),
    };
    l.card()
        .key("source")
        .padding(14.0)
        .role("status")
        .label(said)
        .child(
            row()
                .key("recording-from")
                .w_full()
                .gap(12.0)
                .center_y()
                .child(tiles.a11y_hidden())
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .a11y_hidden()
                        // Cut short, each shows in full under the pointer: the apps a long list
                        // of them leaves out, a long codec's name.
                        .child(if roomy { text(title.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate() } else { text(title.clone()).font(k.ty.ui_medium).color(k.c.text_base).wrap().max_lines(2) }.help_when_truncated(title))
                        .child(if roomy { text(line.clone()).font(k.ty.small).color(k.c.text_muted).truncate() } else { text(format::dotted(&line)).font(k.ty.small).color(k.c.text_muted).wrap().max_lines(2) }.help_when_truncated(line))
                        .children(scope.map(|(note, tone)| text(note).key("recording-scope").font(k.ty.small).color(tone).wrap()))
                        .children(under),
                )
                .children(beside)
                .child(
                    row()
                        .gap(5.0)
                        .center_y()
                        .shrink()
                        .min_w(0.0)
                        .a11y_hidden()
                        .help("Source and quality can change once this recording is saved")
                        .child(icon(&LOCK, 12.0).color(k.c.icon_faint))
                        // Narrow, or beside REC, the lock alone says it (its help and the card's
                        // label say it in words), and the source and format get the width.
                        .children((roomy && !covered).then(|| text("Locked while recording").font(k.ty.small).color(k.c.text_muted).truncate())),
                ),
        )
}

fn playing_now(s: &State, l: &Look, narrow: bool) -> El {
    let k = &l.k;
    // Picking apps, the line speaks for the picked ones: another app playing is no comfort.
    let picking = s.mode == Mode::Apps && !s.picked.is_empty();
    let playing: Vec<_> = s.apps.iter().filter(|a| a.playing && (!picking || s.picked.contains(&a.key))).collect();
    let names: Vec<&str> = playing.iter().map(|a| a.name.as_str()).collect();
    let (line, said) = if picking {
        let picked = s.apps.iter().filter(|a| s.picked.contains(&a.key)).count();
        // Counted among the picked, and said so: "2 playing" could mean any two. The checked
        // chips show the count, so wide, where the icons sit beside it, the line says only what
        // they're doing; narrow it loses the icons and keeps the count. VoiceOver hears it all.
        let said = match (playing.len(), picked) {
            (0, 1) => "1 selected, quiet".to_owned(),
            (0, _) => format!("{picked} selected, all quiet"),
            (1, 1) => "1 selected, playing".to_owned(),
            (2, 2) => "2 selected, both playing".to_owned(),
            (n, p) if n == p => format!("{p} selected, all playing"),
            (n, p) => format!("{p} selected, {n} of them playing"),
        };
        let line = match (playing.len(), picked) {
            // Narrow, "of them" goes, so the line keeps its end beside the switch.
            (n, p) if narrow && n > 0 && n < p => format!("{p} selected · {n} playing"),
            _ if narrow => said.replacen(", ", " · ", 1),
            (0, 1) => "Picked app is quiet".to_owned(),
            (0, _) => "Picked apps are quiet".to_owned(),
            (1, 1) => "Playing".to_owned(),
            (2, 2) => "Both playing".to_owned(),
            (n, p) if n == p => "All playing".to_owned(),
            (n, p) => format!("{n} of {p} playing"),
        };
        (line, said)
    } else {
        let line = match names.as_slice() {
            [] => "Nothing is playing".to_owned(),
            [a] => format!("{a} is playing"),
            // Narrow, a count reads whole where names would clip mid-word.
            many if narrow => format!("{} apps playing", many.len()),
            many => format!("{} are playing", format::names(many, 3)),
        };
        (line.clone(), line)
    };
    // Narrow, the words need the room more than the icons do.
    let mut stack = row().center_y().a11y_hidden();
    for (i, app) in playing.iter().take(if narrow && picking { 0 } else { 4 }).enumerate() {
        // Each icon sits in a ring of the card's colour, so overlapping icons stay apart.
        let tile = row()
            .key(format!("now-{}", app.key))
            .size(21.0, 21.0)
            .center()
            .radius(6.0)
            .fill(l.card)
            .child(app_icon(s, l, app.app_path.as_deref(), &app.name, 18.0));
        stack = stack.child(if i == 0 { tile } else { tile.ml(-6.0) });
    }
    row()
        .key("playing-now")
        .gap(8.0)
        .center_y()
        .role("status")
        .label(said)
        .child(stack.a11y_hidden())
        .child(text(line).font(k.ty.small).color(k.c.text_muted).truncate().a11y_hidden())
        .min_w(0.0)
        .shrink()
}

/// The display a screen recording shows: a picker when there are several.
fn display_picker(s: &State, l: &Look) -> El {
    let k = &l.k;
    let Some(current) = s.display() else {
        return text("No display").font(k.ty.small).color(k.c.text_muted);
    };
    // One display shows as a plain label, unless the one picked has gone: then the menu offers it.
    if s.displays.len() < 2 && !s.display_missing() {
        return row()
            .key("display-name")
            .gap(6.0)
            .center_y()
            .min_w(0.0)
            .shrink()
            .child(icon(&DISPLAY, 14.0).color(k.c.icon_muted).a11y_hidden())
            .child(text(format!("{} · {} × {}", short_display(&current.name), current.width, current.height)).font(l.tnum(11.0, 400.0)).color(k.c.text_muted).truncate().a11y_hidden())
            .role("group")
            .label(format!("Display: {}, {} by {}", short_display(&current.name), current.width, current.height));
    }
    // A native menu, so each display shows its size and refresh rate beside its name. "Main
    // Display" follows the menu bar; a named one stays put, and is missed if it disconnects.
    let missing = s.display_missing();
    let follow = s.prefs.display.is_none();
    let menu = PopupMenu::new()
        .item(PopupItem::new("main", "Main Display").symbol("menubar.rectangle").checked(follow))
        .separator()
        .items(s.displays.iter().map(|d| {
            PopupItem::new(d.id.to_string(), format!("{} — {} × {} · {:.0} Hz", short_display(&d.name), d.width, d.height, d.refresh))
                .symbol("display")
                .checked(!follow && d.id == current.id)
        }));
    let name = if missing { "Disconnected display".to_owned() } else { short_display(&current.name) };
    let mut trigger = row()
        .key("display")
        .h(28.0)
        .pl(8.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .min_w(0.0)
        .shrink()
        .radius(k.radius.md)
        .role("button")
        .label(format!("Display: {name}"))
        .has_popup(rune::HasPopup::Menu)
        .help(if missing { "The display you chose isn’t connected. Choose another".to_owned() } else { format!("{} × {} · {:.0} Hz", current.width, current.height, current.refresh) })
        .description(if missing { "The display you chose isn’t connected. Choose another".to_owned() } else { format!("{} by {}, {:.0} hertz", current.width, current.height, current.refresh) })
        .child(icon(if missing { &WARNING } else { &DISPLAY }, 14.0).color(if missing { k.c.warning.icon } else { k.c.icon_muted }))
        .child(text(name).font(k.ty.ui).color(if missing { k.c.warning.fg } else { k.c.text_base }).truncate().min_w(0.0).a11y_hidden())
        .child(icon(k.glyph.chevron_down, 12.0).color(k.c.icon_faint));
    if s.busy() {
        trigger = trigger.opacity(0.5).aria_disabled(true);
    } else {
        trigger = trigger.hover_fill(k.c.hover).press_fill(k.c.pressed).focusable(true).keyboard_focus_only().press_on_return().on_press_tx(
            move |s: &mut State, tx| {
                s.quality_open = false;
                tx.popup_menu(menu.clone(), "display", |s: &mut State, picked, tx| {
                    let before = s.display().map(|d| d.id);
                    match picked {
                        Some("main") => s.prefs.display = None,
                        Some(p) => {
                            if let Ok(id) = p.parse::<u32>() {
                                s.prefs.display = Some(id);
                            }
                        }
                        None => {}
                    }
                    // Another display lists other apps: start at the top of its list, where the
                    // picked ones are.
                    if s.display().map(|d| d.id) != before {
                        tx.scroll_to_instant("chips", 0.0, 0.0);
                    }
                });
            },
        );
    }
    trigger
}

/// The microphone a Microphone take records: a picker when there are several. "Same as System"
/// follows the input chosen in System Settings › Sound; a named one stays put, and is missed if
/// it disconnects, as a display is.
fn mic_picker(s: &State, l: &Look) -> El {
    let k = &l.k;
    let missing = s.mic_missing();
    let name = mic_name(s);
    if s.inputs.is_empty() {
        return text(name).key("mic-name").font(k.ty.small).color(k.c.text_muted);
    }
    // One microphone shows as a plain label, unless the one picked has gone: then the menu offers it.
    if s.inputs.len() < 2 && !missing {
        return row()
            .key("mic-name")
            .gap(6.0)
            .center_y()
            .min_w(0.0)
            .shrink()
            .child(icon(&MIC, 14.0).color(k.c.icon_muted).a11y_hidden())
            .child(text(name.clone()).font(k.ty.ui).color(k.c.text_muted).truncate().a11y_hidden())
            .role("group")
            .label(format!("Microphone: {name}"));
    }
    let follow = s.prefs.mic.is_none();
    let system = s.inputs.iter().find(|i| i.default).map_or("Same as System".to_owned(), |d| format!("Same as System — {}", d.name));
    let menu = PopupMenu::new()
        .item(PopupItem::new("system", system).symbol("gearshape").checked(follow))
        .separator()
        .items(s.inputs.iter().map(|i| {
            PopupItem::new(i.uid.clone(), i.name.clone()).symbol("mic").checked(!follow && s.prefs.mic.as_deref() == Some(i.uid.as_str()))
        }));
    let why = if missing {
        "The microphone you chose isn’t connected. Choose another".to_owned()
    } else if follow {
        "The input chosen in System Settings › Sound".to_owned()
    } else {
        "Chosen here, whatever System Settings › Sound has".to_owned()
    };
    let mut trigger = row()
        .key("mic")
        .h(28.0)
        .pl(8.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .min_w(0.0)
        .shrink()
        .radius(k.radius.md)
        .role("button")
        .label(format!("Microphone: {name}"))
        .has_popup(rune::HasPopup::Menu)
        .help(why.clone())
        .description(why)
        .child(icon(if missing { &WARNING } else { &MIC }, 14.0).color(if missing { k.c.warning.icon } else { k.c.icon_muted }))
        .child(text(name).font(k.ty.ui).color(if missing { k.c.warning.fg } else { k.c.text_base }).truncate().min_w(0.0).a11y_hidden())
        .child(icon(k.glyph.chevron_down, 12.0).color(k.c.icon_faint));
    if s.busy() {
        trigger = trigger.opacity(0.5).aria_disabled(true);
    } else {
        trigger = trigger.hover_fill(k.c.hover).press_fill(k.c.pressed).focusable(true).keyboard_focus_only().press_on_return().on_press_tx(
            move |s: &mut State, tx| {
                s.quality_open = false;
                tx.popup_menu(menu.clone(), "mic", |s: &mut State, picked, _| match picked {
                    Some("system") => s.prefs.mic = None,
                    Some(uid) => s.prefs.mic = Some(uid.to_owned()),
                    None => {}
                });
            },
        );
    }
    trigger
}

/// "Display 2 · 2560×1440" reads as just "Display 2" where the size shows beside it.
fn short_display(name: &str) -> String {
    name.split(" · ").next().unwrap_or(name).to_owned()
}

/// A name for a small tile: whole words from the front while they fit ("Built-in Retina Display"
/// to "Built-in Retina"), rather than a word cut off by an ellipsis. Widths are estimated at the
/// tile's 11 pt type; the label still truncates if a single word is too long.
fn fit_words(name: &str, room: f32) -> String {
    const CHAR_W: f32 = 6.2;
    let words: Vec<&str> = name.split_whitespace().collect();
    (1..=words.len()).rev().map(|n| words[..n].join(" ")).find(|s| s.chars().count() as f32 * CHAR_W <= room).unwrap_or_else(|| name.to_owned())
}

/// The narrowest an app chip gets, so names like "QuickTime Player" fit.
const CHIP_MIN: f32 = 208.0;
/// One row of chips: the least the grid shows before it scrolls.
pub const CHIP_H: f32 = 48.0;

fn audio_body(s: &State, l: &Look) -> El {
    let k = &l.k;
    match s.mode {
        Mode::Mic => {
            let gone = s.mic().is_none() || s.mic_missing();
            let (title, body) = mic_words(s);
            let hears = s.listen_to().map(|m| listening(s, l, "listen", LISTEN_SMALL_H, &m.name).max_w(LISTEN_SMALL_W));
            everything_and(l, "microphone", if gone { &WARNING } else { &MIC }, title, body.join(" "), hears)
        }
        Mode::EntireMac => everything(
            l,
            "entire-mac",
            &DISPLAY,
            "Everything your Mac plays".into(),
            // Says what the file gets, which follows the Channels setting.
            format!("Every app, mixed to {}, alerts included.", if s.prefs.audio.channels == Channels::Mono { "mono" } else { "stereo" }),
        ),
        Mode::Apps if s.apps.is_empty() => hint(l, "no-apps", "No app has opened audio yet. Play something and it appears here."),
        Mode::Apps => {
            // Alphabetical, so a chip never moves under the pointer when an app starts playing.
            let mut apps: Vec<_> = s.apps.iter().collect();
            apps.sort_by_key(|a| a.name.to_lowercase());
            let keys: Vec<String> = apps.iter().map(|a| a.key.clone()).collect();
            let chips = apps.into_iter().map(|a| {
                let (status, said) = if a.playing {
                    (row().gap(5.0).center_y().child(playing_bars(l)).child(text("Playing").font(k.ty.text_xsmall).color(k.c.success.fg)), "Playing")
                } else {
                    (row().child(text("Quiet").font(k.ty.text_xsmall).color(k.c.text_muted)), "Quiet")
                };
                chip(s, l, &a.key, &a.name, a.app_path.as_deref(), status, said, s.picked.contains(&a.key))
            });
            col()
                .key("apps")
                .w_full()
                .shrink()
                .min_h(0.0)
                .gap(10.0)
                // What a pick takes in (every window, tab and helper process) the Apps button's help says.
                .child(chip_grid(s, l, keys, chips.collect()))
        }
    }
}

/// One row of chips and the gap under it.
pub const CHIP_PITCH: f32 = CHIP_H + 8.0;

/// The apps to pick from. In a short window the grid scrolls inside its card, so the card, its
/// header and its notes stay whole. Where it's cut is chosen: whole rows with half of the next
/// under the fade, or whole rows with a line under them, never a sliver or a row a few points short.
/// It's chosen with the grid at its top, so scrolling never moves it, and a pick made where the
/// chip could be seen never moves it either.
///
/// The grid is one Tab stop, as a collection view is: Tab lands on the first picked chip (or the
/// first), the arrows move between chips, Up and Down by a row, and Space picks.
fn chip_grid(s: &State, l: &Look, keys: Vec<String>, chips: Vec<El>) -> El {
    let (columns, total) = grid(s.scope.chips.get()[0], chips.len());
    // All the room the chips could have, down to the foot of the card. The grid is only shown at
    // rest in Apps mode, where that room is measured; until it is, the grid is whole.
    let room = s.scope.apps.get();
    // A resize forgets which picks were made in sight: one it hides is named like any other.
    if (s.scope.seen_room.get() - room).abs() > 0.5 {
        s.scope.seen.borrow_mut().clear();
        s.scope.seen_room.set(room);
    }
    let items = grid_items(s, &keys);
    // The rows a cut shows whole, and the rows it shows enough of to see a pick: a deep peek
    // shows a chip's name and check.
    let whole = |cut: f32| ((cut + 8.0) / CHIP_PITCH).floor() as usize;
    let seen_rows = |cut: f32| whole(cut) + usize::from(cut - whole(cut) as f32 * CHIP_PITCH >= PEEK_SEEN);
    let seen = s.scope.seen.borrow();
    let unseen = |cut: f32| items.iter().zip(&keys).skip(seen_rows(cut) * columns).any(|((_, picked), k)| *picked && !seen.contains(k));
    let mut cut = chip_cut(room, total);
    // A picked app the cut would hide, even half under the fade, is named on a line under the
    // grid: what a take records is never out of sight unsaid. Any cut grid says what's below on
    // that line too, unless the display picker's own row has room to say it. The rows give the
    // line its room, and what's left under the whole ones still peeks at the next, so no strip is
    // left blank.
    let named = cut < total && unseen(cut);
    let beside = cut < total && !named && room - cut < MORE_H && picker_own_row(s);
    if cut < total && !beside && room - cut < MORE_H {
        let rows = ((room - MORE_H + 8.0) / CHIP_PITCH).floor().max(1.0);
        let under = room - MORE_H - rows * CHIP_PITCH;
        cut = if under >= PEEK_LINED { rows * CHIP_PITCH + under.min(PEEK_MAX) } else { rows * CHIP_PITCH - 8.0 };
    }
    let cut_at = cut < total;
    let has_line = cut_at && !beside;
    // Under a peek, the line keeps clear of the titles peeking over it, so it doesn't read as a
    // chip's second line: the peek gives up to the difference for it, down to PEEK_LINED, and
    // then the gap gives, down to MORE_GAP, so the line keeps its room.
    let peeked = |cut: f32| cut_at && (cut + 8.0) % CHIP_PITCH >= 0.5;
    let mut gap = if has_line && peeked(cut) { PEEK_GAP } else { MORE_GAP };
    if has_line && peeked(cut) && cut + MORE_LINE + gap > room + 0.5 {
        let top = whole(cut) as f32 * CHIP_PITCH;
        let peek = cut - top;
        cut = top + (room - MORE_LINE - gap - top).max(PEEK_LINED.min(peek));
        gap = (room - MORE_LINE - cut).clamp(MORE_GAP, PEEK_GAP);
    }
    let rows = whole(cut);
    s.scope.hidden.set(if cut_at { items.len().saturating_sub(rows * columns) } else { 0 });
    // A cut grid says what's below, and names a pick scrolled away above. The line is part of the
    // layout, so it stays while the grid scrolls; what it says follows the scroll. Cut at a whole
    // row, a fade would dim that row's own edge, so it stays sharp.
    let flush = cut_at && !peeked(cut);
    let fade = if flush { ScrollFade::strength(14.0).with_end(ScrollFade::strength(0.0)) } else { ScrollFade::strength(14.0) };
    // Counted from where the rows are, in points, so a scroll's end between two rows counts
    // right: a row is out of sight above once its name and check are, below until it's whole,
    // and a pick under the rows is seen in a peek deep enough to show its name and check.
    let (y, count) = (s.scope.scroll_y.get(), items.len().div_ceil(columns.max(1)));
    let row_top = |r: usize| r as f32 * CHIP_PITCH;
    let over = (0..count).take_while(|&r| row_top(r) + CHIP_H - y < PEEK_SEEN).count();
    let whole_to = (0..count).take_while(|&r| row_top(r) + CHIP_H <= y + cut + 0.5).count();
    let seen_to = (0..count).take_while(|&r| y + cut - row_top(r) >= PEEK_SEEN).count();
    let words = more_line(&items, over * columns, whole_to * columns, seen_to * columns);
    s.scope.unsaid.replace(if beside { words.clone() } else { String::new() });
    // Too long for the card's line (its 14 pt padding each side), it says the names first, with
    // the whole sentence in its tooltip.
    let style = l.k.ty.text_xsmall;
    let width = s.scope.card.get() - 28.0;
    let fit = |line: &str| width <= 0.0 || rune::text::measure(line, &[], style, None).0 <= width;
    let fits = fit(&words);
    let shown = match fits {
        true => words.clone(),
        false => {
            let short = more_short(&items, over * columns, whole_to * columns, seen_to * columns, true);
            if fit(&short) { short } else { more_short(&items, over * columns, whole_to * columns, seen_to * columns, false) }
        }
    };
    // On the card's own fill, there or gone at once: as the grid folds up behind it, or unfolds
    // where it was, no row's words show through it, and it never fades over them. The fill starts
    // where the grid is cut, over the gap and what the cut leaves above the line, and runs on under
    // it as far as the room could ever have reached, cut away at rest by the room's clip: a row
    // folding away is hidden from the cut down at once, never seen sliced above the line or again
    // under it. At rest it covers only the card. Its margins take back what it adds, so the line
    // and the room are where they were.
    let line = if has_line { MORE_LINE + gap } else { 0.0 };
    let more = has_line.then(|| {
        let words_line = text(shown).key("chips-more").font(style).color(l.k.c.text_muted).h(MORE_LINE).w_full().truncate().a11y_hidden();
        let words_line = if fits { words_line.help_when_truncated(words.clone()) } else { words_line.help(words.clone()) };
        let (left, past) = ((room - cut - line).max(0.0), room.max(total));
        col()
            .key("chips-more-room")
            .w_full()
            .mt(-left)
            .h(left + gap + MORE_LINE + past)
            .mb(-past)
            .fill(l.card)
            .transition(rune::Transition::none())
            .child(el().h(left + gap))
            .child(words_line)
    });
    s.scope.cut.set(cut + line);
    *s.scope.grid.borrow_mut() = Grid { keys: keys.clone(), columns, whole: if cut_at { rows.max(1) } else { usize::MAX } };
    // VoiceOver hears every pick, wherever the grid is scrolled.
    let picked: Vec<&str> = items.iter().filter(|a| a.1).map(|a| a.0).collect();
    let description = if picked.is_empty() { "None picked".to_owned() } else { format!("Picked: {}", format::names(&picked, picked.len())) };
    // As tall as the cut, so what the cut leaves goes to the foot of the card, not under the
    // grid; it still shrinks with the card, which is how a smaller window shows. Cut with its
    // line, it takes all the room and the line keeps to its foot: what the cut leaves goes
    // between the grid and the line, so the card's padding under its last line is the same in
    // every state. Whole, it's unclipped: a grid a few points short of fitting runs into the gap
    // under it rather than lose its edge. Cut, it's clipped, so a squeezed grid never draws over
    // the notes under it; squeezed past the room it was cut for, a grid with its line gives the
    // points up, never the line under it.
    let tall = if has_line { room.max(cut + line) } else { cut + line };
    let scroller = col().key("chips").w_full().h(cut);
    let scroller = if has_line { scroller.shrink() } else { scroller };
    let frame = col().key("chips-room").w_full().h(tall).shrink().min_h(CHIP_H + line).justify_between();
    let frame = if cut_at { frame.clip_rounded(0.0) } else { frame };
    frame
        .child(
            scroller.scroll(ScrollSpec::default()).scroll_fade(fade).child(
                el().key("chips-grid")
                    .w_full()
                    .auto_fill_columns(CHIP_MIN)
                    .gap(8.0)
                    .role("group")
                    .label("Apps")
                    .description(description)
                    .focus_group()
                    .children(chips)
                    .on_key(move |s: &mut State, ev, tx| {
                        let step = match ev.key {
                            rune::Key::Up if !ev.mods.shift => -(columns as isize),
                            rune::Key::Down if !ev.mods.shift => columns as isize,
                            rune::Key::Left if !ev.mods.shift => -1,
                            rune::Key::Right if !ev.mods.shift => 1,
                            _ => return false,
                        };
                        let Some(at) = tx.focused().and_then(|f| keys.iter().position(|k| f == format!("app-{k}"))) else { return false };
                        // Past the first or last chip it stays, as a collection view does.
                        if let Some(to) = at.checked_add_signed(step).filter(|&to| to < keys.len()) {
                            tx.focus(&format!("app-{}", keys[to]), true);
                            reveal_chip(s, tx, &keys[to]);
                        }
                        true
                    }),
            ),
        )
        .children(more)
}

/// Scrolls the grid by whole rows until chip `key` shows whole, as an arrow or a pick leaves it:
/// the rows stay where the cut is, and a peek under them stays a peek.
pub fn reveal_chip(s: &State, tx: &mut rune::Tx, key: &str) {
    let g = s.scope.grid.borrow();
    let Some(at) = g.keys.iter().position(|k| k == key) else { return };
    if g.whole == usize::MAX || g.columns == 0 {
        return;
    }
    let (row, first) = (at / g.columns, s.scope.scrolled.get());
    let to = if row < first {
        row
    } else if row >= first + g.whole {
        row + 1 - g.whole
    } else {
        return;
    };
    tx.scroll_to_y("chips", to as f32 * CHIP_PITCH);
}

/// Whether the display picker has a row of its own under the Entire/Apps switch.
fn picker_own_row(s: &State) -> bool {
    (s.prefs.kind == Kind::Screen || s.mode == Mode::Mic) && s.scope.display_name.get() + 52.0 > s.scope.beside_mode.get()
}

/// The columns `count` chips take in a `width`-wide grid (3 before it's measured), and its height whole.
fn grid(width: f32, count: usize) -> (usize, f32) {
    let columns = if width > 0.0 { (((width + 8.0) / (CHIP_MIN + 8.0)).floor() as usize).max(1) } else { 3 };
    (columns, count.div_ceil(columns).max(1) as f32 * CHIP_PITCH - 8.0)
}

/// How far short of fitting a grid may be and still show whole: it runs into the 10 pt gap under it.
const CHIP_SLACK: f32 = 8.0;

/// How much of the next row shows under the whole ones, after their gap: half a chip at least,
/// and up to three quarters where the room is there, so no strip is left blank under it.
const PEEK: f32 = 24.0;
const PEEK_MAX: f32 = 36.0;
/// A peek this deep shows a chip's name and its check, so a picked app there is in sight.
const PEEK_SEEN: f32 = 34.0;

/// How much of a `total`-tall grid to show in `room`: all of it when it fits, or nearly. Otherwise
/// the whole rows that fit, with part of the next under them when the room reaches it, or with
/// the line saying how many are below. Without room for that line, the last whole row gives way to
/// a peek, so a cut grid always says it scrolls. Never less than one row.
fn chip_cut(room: f32, total: f32) -> f32 {
    if room <= 0.0 || room >= total - CHIP_SLACK {
        return total;
    }
    let rows = ((room + 8.0) / CHIP_PITCH).floor().max(1.0);
    let whole = rows * CHIP_PITCH - 8.0;
    let under = room - rows * CHIP_PITCH;
    if under >= PEEK {
        rows * CHIP_PITCH + under.min(PEEK_MAX)
    } else if room - whole < MORE_H && rows >= 2.0 {
        (rows - 1.0) * CHIP_PITCH + (under + CHIP_PITCH).min(PEEK_MAX)
    } else {
        whole
    }
}

fn screen_body(s: &State, l: &Look, compact: bool) -> El {
    let k = &l.k;
    let sound = s.prefs.video.audio;
    match s.mode {
        // Screen has no Microphone source (`State::set_kind`).
        Mode::EntireMac | Mode::Mic => {
            let name = s.display().map_or("the screen".to_owned(), |d| {
                if s.displays.len() > 1 { short_display(&d.name) } else { "the screen".to_owned() }
            });
            let body = if sound { "Every window, with everything the Mac plays." } else { "Every window, without sound." };
            if s.display_missing() {
                everything(l, "entire-screen", &WARNING, "The display you chose isn’t connected".into(), "Reconnect it, or choose another display to record.".into())
            } else if let Some(part) = s.region().filter(|_| s.area) {
                let title = format!("{} × {} of {name}", part.width, part.height);
                everything(l, "screen-area", &AREA, title, "Only that part of the screen is recorded. Make the window taller to change the area.".into())
            } else {
                everything(l, "entire-screen", &DISPLAY, format!("Everything on {name}"), body.into())
            }
        }
        Mode::Apps if s.screen_allowed != Some(true) && !s.demo => {
            hint(l, "no-windows", "Once Medio may record the screen, apps with open windows appear here.")
        }
        // Picks that had windows are still named, with Remove, as they are beside other apps.
        Mode::Apps if s.windows.is_empty() => {
            let closed = s.picked_closed();
            let note = (!closed.is_empty()).then(|| left_out(s, l, &[], &closed, None, &[]));
            col().key("windows").w_full().gap(10.0).child(hint(l, "no-windows", "No app has a window open.")).children(note)
        }
        Mode::Apps => {
            let here = s.display().map(|d| d.id).unwrap_or(0);
            // The apps on this display, then those only on others, which say where they are.
            let apps = s.windows_listed();
            // Apps whose windows are all on other displays: say where, rather than offer what
            // won't show. Picked ones come first and get their own line, since a take leaves them out.
            let place_of = |list: &[&WindowedApp]| {
                let mut on: Vec<u32> = list.iter().flat_map(|w| w.windows.iter().copied()).collect();
                on.sort_unstable();
                on.dedup();
                match on.as_slice() {
                    [one] => s.displays.iter().find(|d| d.id == *one).map(|d| (d.id, short_display(&d.name))),
                    _ => None,
                }
            };
            let picked_away = s.picked_away();
            let closed = s.picked_closed();
            // Nothing picked can be recorded here: the amber line and its button are the one
            // thing to say, so the general note and the hint about other apps step aside.
            let stuck = (!picked_away.is_empty() || !closed.is_empty()) && s.picked_apps().is_empty();
            let gone_to = place_of(&picked_away);
            // Apps only on other displays are chips that say where, so the amber line names only
            // what a take leaves out.
            let left_out = (!picked_away.is_empty() || !closed.is_empty()).then(|| left_out(s, l, &picked_away, &closed, gone_to.clone(), &[]));
            if apps.is_empty() {
                let name = s.display().map_or("this display".to_owned(), |d| short_display(&d.name));
                let empty = hint(l, "no-windows", &format!("No app has a window on {name}. Move one here, or choose another display."));
                return match left_out {
                    Some(line) => col().key("windows").w_full().gap(10.0).child(empty).child(line),
                    None => empty,
                };
            }
            let keys: Vec<String> = apps.iter().map(|w| w.key.clone()).collect();
            let chips = apps.into_iter().map(|w| {
                let n = w.on(here);
                let count = match n {
                    0 => format!("On {}", place_of(&[w]).map_or("other displays".to_owned(), |p| p.1)),
                    1 => "1 window".to_owned(),
                    n => format!("{n} windows"),
                };
                let status = row().child(text(count.clone()).font(k.ty.text_xsmall).color(if n == 0 { k.c.text_faint } else { k.c.text_muted }).truncate());
                let path = s.window_icon(w);
                chip(s, l, &w.key, &w.name, path.as_deref(), status, &count, s.screen_picked.contains(&w.key))
            });
            // The video is cut to fit the picked windows, so say how big it comes out.
            let fitted = s.windows_rect().and(s.region()).map(|d| s.prefs.video.output_size(&d));
            let note = match (fitted, sound) {
                (Some((w, h)), true) => format!("Only their windows and sound, in a {w} × {h} video cut to fit them."),
                (Some((w, h)), false) => format!("Only their windows, without sound, in a {w} × {h} video cut to fit them."),
                (None, true) => "Only their windows and sound.".to_owned(),
                (None, false) => "Only their windows, without sound.".to_owned(),
            };
            col()
                .key("windows")
                .w_full()
                .shrink()
                .min_h(0.0)
                .gap(10.0)
                .child(chip_grid(s, l, keys, chips.collect()))
                .children(left_out)
                // A short window gives the room to the chips, as Audio › Apps does; the amber line and
                // the hint about other displays still say what a take leaves out.
                .children((!stuck && !compact).then(|| text(note).key("windows-note").font(k.ty.text_xsmall).color(k.c.text_muted).w_full().wrap()))
        }
    }
}

/// Picked apps the display doesn't hold, named in amber under the picker: what the take records
/// instead, and the way to their display when they share one. Picks whose windows have all closed
/// are named too, since Start looks again for them. Apps not picked that wait on the display the
/// away ones are on are named here, beside the button that goes there, rather than on a line of
/// their own. In a narrow card the buttons go under the words, so the words keep the width.
fn left_out(s: &State, l: &Look, away: &[&WindowedApp], closed: &[&WindowedApp], place: Option<(u32, String)>, with: &[&str]) -> El {
    let k = &l.k;
    let names: Vec<&str> = away.iter().map(|w| w.name.as_str()).collect();
    let who = format::names(&names, 3);
    let verb = if away.len() == 1 { "is" } else { "are" };
    let there = place.as_ref().map_or("other displays".to_owned(), |p| p.1.clone());
    let here = s.display().map_or("This display".to_owned(), |d| short_display(&d.name));
    let kept: Vec<String> = s.picked_apps().into_iter().map(|p| p.1).collect();
    let also = match with {
        [] => String::new(),
        [one] => format!(", as is {one}"),
        _ => format!(", as are {}", format::names(with, 2)),
    };
    let only = kept.is_empty() && (away.is_empty() || closed.is_empty());
    let mut said = Vec::new();
    if !away.is_empty() {
        said.push(if only { format!("{who} {verb} picked, but only on {there}.") } else { format!("{who} {verb} on {there}{also}.") });
    }
    if !closed.is_empty() {
        let shut: Vec<&str> = closed.iter().map(|w| w.name.as_str()).collect();
        let (is, has) = if closed.len() == 1 { ("is", "has no window open") } else { ("are", "have no windows open") };
        said.push(if only { format!("{} {is} picked, but {has} now.", format::names(&shut, 3)) } else { format!("{} {has} now.", format::names(&shut, 3)) });
    }
    if !kept.is_empty() {
        said.push(format!("{here} will record {} only.", format::names(&kept, 3)));
    }
    let line = said.join(" ");
    let gone: Vec<&str> = away.iter().chain(closed).map(|w| w.name.as_str()).collect();
    let who = format::names(&gone, 3);
    let mut buttons = Vec::new();
    if let Some((id, name)) = place.filter(|_| !s.busy()) {
        // With nothing else to record, the button is the way forward: it says where it goes.
        // One name for the one action, at every width: where it goes, not just that it switches.
        let title = format!("Switch to {name}");
        buttons.push(
            Button::new(title)
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press_tx(move |s: &mut State, tx| {
                    s.prefs.display = Some(id);
                    tx.scroll_to_instant("chips", 0.0, 0.0);
                })
                .build(k)
                .press_on_return()
                .key("windows-switch")
                .label(format!("Switch to {name}"))
                .help(format!("Record {name} instead")),
        );
    }
    if !s.busy() {
        // Or stay on this display and stop asking for them. Beside Switch it's the lesser way,
        // borderless; alone it's the way out, and looks like a button.
        let keys: Vec<String> = away.iter().chain(closed).map(|w| w.key.clone()).collect();
        let them = if gone.len() == 1 { "it" } else { "them" };
        buttons.push(
            Button::new("Remove")
                .variant(if buttons.is_empty() { ButtonVariant::Neutral } else { ButtonVariant::Ghost })
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| s.screen_picked.retain(|k| !keys.contains(k)))
                .build(k)
                .press_on_return()
                .key("windows-unpick")
                .label(format!("Remove {who} from the picked apps"))
                .help(format!("Stop picking {them}")),
        );
    }
    let mark = icon(&WARNING, 13.0).color(k.c.warning.icon).a11y_hidden();
    let words = text(line.clone()).font(k.ty.text_xsmall).color(k.c.warning.fg).grow(1.0).min_w(0.0).wrap().a11y_hidden();
    let card = s.scope.card.get();
    // A narrow card puts Switch and Remove on their own line; Remove alone stays on the words'
    // line until the card is narrower still.
    if card > 0.0 && !buttons.is_empty() && (card < 430.0 || (buttons.len() > 1 && card < 540.0)) {
        // The glyph sits on the first line, and the buttons start where the words do.
        let said = row().w_full().gap(8.0).items_start().child(mark.mt(2.0)).child(words);
        col().key("windows-left-out").w_full().gap(8.0).role("status").label(line).child(said).child(row().ml(21.0).gap(8.0).center_y().children(buttons))
    } else {
        row().key("windows-left-out").w_full().gap(8.0).center_y().role("status").label(line).child(mark).child(words).children(buttons)
    }
}

/// Height of the scope's label band above the bars.
pub const SCOPE_HEAD: f32 = 34.0;

/// What to do first where every app picked has no window open in the last look: Record looks
/// again when pressed, but a take doesn't start by itself when a window opens. None otherwise.
fn open_first(s: &State) -> Option<String> {
    if !s.picked_apps().is_empty() {
        return None;
    }
    match s.picked_closed().as_slice() {
        [] => None,
        [one] => Some(format!("Open a {} window first", one.name)),
        _ => Some("Open a window in a picked app first".to_owned()),
    }
}

/// The sound keeps at least this much of the scope's width beside a screen's picture.
const SOUND_MIN: f32 = 200.0;

/// How wide a screen's live picture may be in a scope `room` points wide: alone, all of it
/// but the insets; beside the sound, what the sound leaves.
fn picture_room(room: f32, mute: bool) -> f32 {
    if mute { room - 28.0 } else { (room - 14.0 - 12.0 - 18.0 - SOUND_MIN).max(room * 0.55 - 14.0) }
}

/// What a running take's note above the scope says, a shorter form for a narrow scope, and
/// whether it's a warning: the Record page shows it there, and the toolbar's recording status
/// on other pages marks it. Each form says what to do, so a narrow page never cuts that off.
pub fn live_note(session: &crate::state::Session) -> Option<(String, String, bool)> {
    let video = session.draft.video.is_some();
    let mute = session.draft.video.is_some_and(|v| !v.sound);
    let warn = |note: &str, short: &str| Some((note.to_owned(), short.to_owned(), true));
    match session.signal {
        Signal::Waiting if video => warn("Waiting for the first frame…", "Waiting for the first frame…"),
        Signal::Waiting => warn("Waiting for macOS to send audio…", "Waiting for audio…"),
        Signal::Stalled if video => warn("No new frames for a few seconds. Stop and record again if it doesn’t pick up.", "No new frames. Stop and retry if it doesn’t pick up."),
        Signal::Stalled => warn("No audio from macOS for a few seconds. Stop and record again if it doesn’t pick up.", "No audio from macOS. Stop and retry if it doesn’t pick up."),
        Signal::Unstarted if video => warn("No picture has been saved yet. Stop and record again if it doesn’t start.", "No picture saved yet. Stop and retry if it doesn’t start."),
        Signal::Unstarted => warn("No audio has been saved yet. Stop and record again if it doesn’t start.", "No audio saved yet. Stop and retry if it doesn’t start."),
        Signal::LowSpace(0) => warn("Under a minute of disk space left. Medio saves the recording before it fills.", "Under a minute of disk left. Medio saves before it fills."),
        Signal::LowSpace(m) => warn(&format!("About {m} min of disk space left. Medio saves the recording before it fills."), &format!("About {m} min of disk left. Medio saves before it fills.")),
        Signal::Dropping => warn("Dropping frames. A lower frame rate or quality helps.", "Dropping frames. A lower frame rate helps."),
        Signal::Skipping => warn("Sound is skipping. A lower frame rate or quality helps.", "Sound is skipping. A lower frame rate helps."),
        Signal::Soundless(true) => warn("No sound has been saved yet. If it stays silent, stop and record again at a lower frame rate or quality.", "No sound yet. If it stays silent, retry at a lower frame rate."),
        Signal::Soundless(false) => warn("No sound has reached the recording yet. Is something playing?", "No sound yet. Is something playing?"),
        _ if mute => Some(("Picture only: sound is off".to_owned(), "Picture only: sound is off".to_owned(), false)),
        Signal::Silent if session.draft.mic => warn("Silence so far. Is the microphone muted?", "Silence so far. Is it muted?"),
        Signal::Silent => warn("Silence so far. Is something playing?", "Silence so far. Is something playing?"),
        Signal::Lost => warn("No sound for a few seconds", "No sound for a few seconds"),
        Signal::Heard => None,
    }
}

/// The scope's field while recording, for a Record middle `middle` points tall: all the room
/// left once its label band and padding are in, the usual height at least. A screen's picture
/// sits in the middle of it, the sound beside it the field's height, as an audio take's does,
/// its bars reaching SCOPE_MAX at most: a tall window doesn't leave a gap between the scope
/// and its readouts.
pub fn scope_height(middle: f32) -> f32 {
    (middle - 12.0 - SCOPE_HEAD - 8.0).max(SCOPE_H).floor()
}

/// The shortest field a live screen's picture is shown in: 18 pt of picture, inset 6 pt.
const PICTURE_LEAST_LIVE: f32 = 24.0;

/// Whether a running take's field is too short to show: under 16 pt of levels, or under 24 pt
/// of a picture with the sound off, the scope folds to its head and REC.
fn live_folds(s: &State, field_h: f32) -> bool {
    let mute = matches!(&s.rec, Rec::Recording(r) if s.prefs.kind == Kind::Screen && r.draft.video.is_some_and(|v| !v.sound));
    !matches!(s.rec, Rec::Idle) && field_h < if mute { PICTURE_LEAST_LIVE } else { 16.0 }
}

/// A running take's scope, head to foot: its head alone once folded, so a toast under it is
/// centred on what shows.
pub fn live_scope_h(s: &State) -> f32 {
    let field_h = s.scope.height.get();
    if live_folds(s, field_h) { SCOPE_HEAD } else { SCOPE_HEAD + field_h + 8.0 }
}

/// The scope, while a take starts, runs or saves (`band_shows`): its state and any note in its
/// head, the live levels under it, and a screen's live picture leading them.
fn scope(s: &State, l: &Look) -> El {
    let k = &l.k;
    let field_h = s.scope.height.get();
    let live = matches!(s.rec, Rec::Recording(_));
    let screen = s.prefs.kind == Kind::Screen;
    let dot = |c| el().size(7.0, 7.0).radius(3.5).fill(c);
    // Each badge comes with its words, so the status reads once, as one sentence.
    // The note is shown, and said in full, which a narrow scope can shorten.
    let (badge, said, note): (El, String, Option<(String, String, rune::Color)>) = match &s.rec {
        Rec::Recording(session) => {
            // The long form when the scope has room for it beside REC: about 6.4 pt a character.
            let room = s.scope.width.get() - 28.0 - 52.0;
            let note = live_note(session).map(|(note, short, warn)| (if note.chars().count() as f32 * 6.4 <= room { note.clone() } else { short }, note, if warn { k.c.warning.fg } else { k.c.text_muted }));
            (
                row()
                    .gap(7.0)
                    .center_y()
                    .child(l.pulse(dot(l.red), 1.4, 0.0, 0.3))
                    // The card above names the source.
                    .child(text("REC").font(rune::TextStyle::new(11.0, 650.0).features("'tnum' 1")).color(l.red_text)),
                "Recording".to_owned(),
                note,
            )
        }
        Rec::Starting(_) => (row().child(text("Starting…").font(k.ty.small).color(k.c.text_muted)), "Starting…".to_owned(), None),
        Rec::Stopping(title) => {
            let saving = format!("Saving “{title}”…");
            (row().child(text(saving.clone()).font(k.ty.small).color(k.c.text_muted)), saving, None)
        }
        // Never shown at rest (`band_shows`).
        Rec::Idle => (row(), String::new(), None),
    };
    let shown = if s.scope.covered.get() && live { 0.0 } else { 1.0 };
    let head = row()
        .key("scope-head")
        .pin(Some(14.0), Some(0.0), Some(14.0), None)
        .h(SCOPE_HEAD)
        .center_y()
        .justify_between()
        .role("status")
        .live_region(rune::LiveRegion::Polite)
        .label(match &note {
            Some((_, full, _)) => format!("{said}. {full}"),
            None => said,
        })
        .gap(12.0)
        // Under a toast's words, its badge and note stand in the source card (`recording_from`):
        // the head keeps only its place, and what VoiceOver hears, not a dot peeking out twice.
        .child(badge.a11y_hidden().opacity(shown))
        .children(note.map(|(message, full, color)| text(message).key("scope-note").font(k.ty.small).color(color).min_w(0.0).truncate().help_when_truncated(full).a11y_hidden().opacity(shown)));
    // Its well and edge go too: beside the toast, an empty field would read as a blank control
    // behind it.
    let well = |color: rune::Color| if shown == 0.0 { rune::Color::TRANSPARENT } else { color };
    let wrap = el()
        .key("scope")
        .w_full()
        .radius(k.radius.lg)
        .fill(well(l.well))
        .border(1.0, well(l.card_line))
        .clip_rounded(k.radius.lg)
        .child(head);
    // While a take runs, a field given way to a toast's opened words (`busy_strip`) shows its
    // levels down to 16 pt, and a picture down to 24 pt; under that it folds to its head and
    // REC, rather than leave a sliver of either.
    let session = match &s.rec {
        Rec::Recording(session) if screen => Some(session),
        _ => None,
    };
    let mute = session.is_some_and(|r| r.draft.video.is_some_and(|v| !v.sound));
    if live_folds(s, field_h) {
        return wrap.h(SCOPE_HEAD);
    }

    let color = if live { l.red } else { l.wave_rest };
    let bars = (0..SCOPE_BARS).map(|i| el().key(format!("bar-{i}")).radius(1.0).fill(color).absolute(i as f32 * SCOPE_PITCH, 0.0).size(SCOPE_BAR_W, field_h).live_rect(&s.scope.bars[i]));
    let strip = el()
        .key("scope-strip")
        .pin(None, Some(0.0), Some(18.0), None)
        .w(SCOPE_BARS as f32 * SCOPE_PITCH)
        .h(field_h)
        .live_offset(&s.scope.strip)
        .children(bars);
    // While a screen records, its picture leads the field and the sound runs beside it. With the
    // sound off there's nothing to run beside it, and the picture takes the middle alone. In a
    // field too short for a picture to know the take by, the sound has it all.
    let room = s.scope.width.get();
    let picture = match (session, s.preview_size) {
        (Some(session), Some((w, h))) if h > 0 && field_h >= PICTURE_LEAST_LIVE => {
            // Inset as far from the bottom as from the side, and never so wide the sound has no room.
            let aspect = w as f32 / h as f32;
            let mut ph = field_h - 6.0;
            if room > 0.0 {
                ph = ph.min(picture_room(room, mute) / aspect);
            }
            let pw = (ph * aspect).round();
            let ph = ph.round();
            // A capped picture sits in the middle of the field's height, as the bars do.
            let top = SCOPE_HEAD + ((field_h - 6.0 - ph) / 2.0).max(0.0).round();
            let left = if mute && room > 0.0 { ((room - pw) / 2.0).round() } else { 14.0 };
            Some((
                pw,
                el().key("scope-picture")
                    .pin(Some(left), Some(top), None, None)
                    .size(pw, ph)
                    .radius(6.0)
                    .clip_rounded(6.0)
                    .pixels(&s.preview)
                    // A light desktop would melt into the light well without an edge, and a
                    // border on the picture itself sits under its pixels: draw it over them.
                    .child(
                        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .radius(6.0)
                            .border(1.0, if l.dark { rune::Color::WHITE.alpha(0.12) } else { rune::Color::BLACK.alpha(0.16) })
                            .a11y_hidden(),
                    )
                    .role("img")
                    .label(format!("Live picture of {}", session.draft.source)),
            ))
        }
        _ => None,
    };
    let mut wrap = wrap.h(SCOPE_HEAD + field_h + 8.0);
    // Sound off, no sound is drawn, even before the first frame: a calm word holds its place.
    if mute {
        return match picture {
            Some((_, p)) => wrap.child(p),
            None => wrap.child(
                row()
                    .key("scope-waiting")
                    .pin(Some(0.0), Some(SCOPE_HEAD), Some(0.0), Some(8.0))
                    .center()
                    .child(text("Waiting for the picture…").font(k.ty.small).color(k.c.text_muted)),
            ),
        };
    }
    // The oldest sound fades out on the left, briefly where the picture already leads.
    let field = el().key("scope-field").h(field_h).a11y_hidden();
    let field = match &picture {
        Some((pw, _)) => field.pin(Some(14.0 + pw + 12.0), Some(SCOPE_HEAD), Some(0.0), None).clip_fade(48.0, 0.0, 0.0, 0.0),
        None => field.pin(Some(0.0), Some(SCOPE_HEAD), Some(0.0), None).clip_fade(160.0, 0.0, 0.0, 0.0),
    };
    let field = field
        .child(el().key("scope-axis").pin(Some(0.0), Some((field_h / 2.0 - 0.5).round()), Some(18.0), None).h(1.0).fill(l.card_line))
        .child(strip);
    wrap = wrap.child(field).children(picture.map(|(_, p)| p));
    if live {
        wrap = wrap.child(el().key("scope-now").pin(None, Some(SCOPE_HEAD + 4.0), Some(17.0), Some(12.0)).w(1.0).fill(l.red_line));
    }
    wrap
}

/// Whether the take just saved shows as the slim one-row card: Apps mode at rest in a short window.
pub fn slim_take(s: &State, compact: bool) -> bool {
    compact && s.mode == Mode::Apps && matches!(s.rec, Rec::Idle) && s.last_take.as_deref().and_then(|id| s.library.iter().find(|r| r.id == id)).is_some_and(|r| r.stopped.is_none())
}

/// Whether the full Last Take card shows take `id` kept in a temporary folder, with why, Move
/// Again and Show in Finder: on Record at rest, not slim, not cut short, away or left out of the
/// Library (each of which takes the card's top line). The toast saying the same stays away then.
pub fn card_moves(s: &State, compact: bool, id: &str) -> bool {
    let shown = s.screen == crate::state::Screen::Record && !s.busy() && !s.scope.yields.get() && !slim_take(s, compact) && s.last_take.as_deref() == Some(id);
    let unlisted = s.index_alert.is_some() && s.unindexed(id);
    shown && !unlisted && s.library.iter().any(|r| r.id == id && r.stopped.is_none() && r.gone.is_none() && crate::library::meant_path(&r.path).is_some())
}

/// The take just saved, where the scope was: rename it, play it, find it.
fn last_take(s: &State, l: &Look, r: &Recording, compact: bool, narrow: bool) -> El {
    let k = &l.k;
    let playing = s.playing(&r.id);
    let folder = crate::library::folder_words(&r.path);
    // Kept in a temporary folder that Stop couldn't move it out of: the card warns where it says
    // where it was saved, and says why in its help, in the words of its page's note.
    let why = s.unmoved_why(&r.id);
    let doubtful = s.doubtful.contains(&r.id);
    let kept = crate::library::meant_path(&r.path).filter(|_| r.gone.is_none()).map(|meant| {
        let dir = meant.parent().map(format::tilde).unwrap_or_default();
        match (why, doubtful) {
            (Some(why), true) => format!("{why} Its file may not play. It’s in a temporary folder there."),
            (Some(why), false) => format!("{why} It plays from a temporary folder there."),
            (None, true) => format!("Medio couldn’t move it into {dir}, and its file may not play. It’s in a temporary folder there."),
            (None, false) => format!("Medio couldn’t move it into {dir}. It plays from a temporary folder there."),
        }
    });
    // Compact Apps gives its room to the chips: the take is one row, its title and facts with Play
    // and Open. Show in Finder, Copy and Trash are on its page, a click away. A take cut short
    // keeps the whole card, since what it says matters more than a row of chips.
    let slim = compact && s.mode == Mode::Apps && r.stopped.is_none();
    // Slim in a narrow card, a title Medio gave gives its date to the facts line: the source
    // stays in the title, the time leads the facts, and the whole title is its help and name.
    let tight = slim && s.scope.card.get() < 440.0;
    let at = (tight && r.auto_title()).then(|| format::time_of_day(r.created));
    let title: El = if s.renaming(&r.id, RenameAt::LastTake) {
        TextInput::new(&s.rename_edit)
            .plain()
            .text_style(k.ty.ui_medium)
            .height(24.0)
            .width(None)
            .label("Title")
            .on_edit(|s: &mut State| &mut s.rename_edit)
            .on_submit(|s: &mut State, tx| s.end_rename(tx, true))
            .on_key(|s: &mut State, ev, tx| {
                let esc = ev.key == rune::Key::Escape;
                if esc {
                    s.end_rename(tx, false);
                }
                esc
            })
            .on_blur(|s: &mut State, _| s.commit_rename())
            .build(k)
            .key("last-title-edit")
            .w_full()
            .ml(-8.0)
            .editing_field(l)
    } else {
        let (id, pencil) = (r.id.clone(), r.id.clone());
        row()
            .gap(4.0)
            .center_y()
            .min_w(0.0)
            .child(
                text(if at.is_some() { r.source.clone() } else { r.title.clone() })
                    .key("last-title")
                    .font(k.ty.ui_medium)
                    .color(k.c.text_strong)
                    .truncate()
                    .shrink()
                    .min_w(0.0)
                    .label(r.title.clone())
                    .help(if at.is_some() { format!("{} · Double-click to rename", r.title) } else { "Double-click to rename".to_owned() })
                    .on_double_press(move |s: &mut State| s.start_rename(&id, RenameAt::LastTake)),
            )
            .child(
                IconButton::new(&PENCIL)
                    .variant(IconButtonVariant::GhostMuted)
                    .control_size(ControlSize::Small)
                    .label("Rename")
                    .help("Rename this recording")
                    .on_press(move |s: &mut State| s.start_rename(&pencil, RenameAt::LastTake))
                    .build(k)
                    .press_on_return()
                    .key("last-rename"),
            )
    };
    let progress = match &s.playback {
        Some(p) if p.id == r.id && r.seconds > 0.0 => (s.play_time(&r.id) / r.seconds) as f32,
        _ => 0.0,
    };
    // A silent movie has no soundtrack to draw; its first frame stands in the tile instead.
    // A short window keeps the card to one row: no waveform, and its actions beside the title.
    let wave = (!compact && r.video.is_none_or(|v| v.sound)).then(|| {
        let levels: Arc<[f32]> = r.levels().into();
        let wave = Wave::new(levels, l.wave_rest).pitch(2.5, 1.5).played(progress, l.wave_played, None).build().w_full().h_full();
        el().key("last-wave").w(200.0).shrink().min_w(0.0).h(28.0).clip_rounded(0.0).a11y_hidden().child(wave)
    });
    let (play, reveal, open) = (r.id.clone(), r.id.clone(), r.id.clone());
    let (copy, trash, drag, mover) = (r.id.clone(), r.id.clone(), r.id.clone(), r.id.clone());
    let tool = |glyph: &'static rune::Icon, label: &str, help: &str| {
        IconButton::new(glyph).variant(IconButtonVariant::GhostMuted).label(label.to_owned()).help(help.to_owned())
    };
    let neutral = |label: &str, glyph: &'static rune::Icon| {
        Button::new(label.to_owned()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).icon(glyph)
    };
    // A badge for what the file lacks: no sound kept, no sound heard, or sound the encoder skipped.
    let silent = r.sound_badge().map(|(badge, why)| text(badge).font(k.ty.text_xsmall).color(k.c.warning.fg).px(5.0).py(1.0).radius(4.0).fill(k.c.warning.bg).help(why));
    let (play_label, play_glyph) = match (playing, r.is_video()) {
        (true, _) => ("Pause", &PAUSE),
        (false, true) => ("Watch", &PLAY),
        (false, false) => ("Play", &PLAY),
    };
    // A take whose file isn't where it was saved has nothing to play: the way to find it, instead,
    // with the Library's magnifier and words, and as Play is, only its glyph when compact. Where it
    // is but Medio can't read it, Play stays, dimmed, and says why: Show in Finder, beside it, and
    // the card's words are the way on.
    let there = r.gone.is_some_and(crate::library::Gone::there);
    // Kept in a temporary folder, the card's row has Move Again too (`move_again`). In a narrow
    // page it keeps its words, and Play and Show in Finder take their glyph forms, as in a short
    // window's card, so the row still fits beside Open Recording.
    let unlisted = s.index_alert.is_some() && s.unindexed(&r.id);
    let moves = !slim && kept.is_some() && r.stopped.is_none() && !unlisted;
    // Just moved out from here, its room stays a moment, as "Moved", and the row as it was.
    let held = !slim && !moves && r.gone.is_none() && r.stopped.is_none() && !unlisted && s.moved_held.as_ref().is_some_and(|(id, _)| *id == r.id);
    let room = moves || held;
    let glyphs = compact || (narrow && room);
    let play = if there {
        let why = format!("Medio can’t read its file to {} it", play_label.to_lowercase());
        if compact {
            IconButton::new(play_glyph).variant(IconButtonVariant::Neutral).label(play_label).help(why).disabled(true).build(k)
        } else {
            neutral(play_label, play_glyph).help(why).disabled(true).build(k)
        }
    } else if r.gone.is_some() {
        let locate = play.clone();
        let find = move |s: &mut State, tx: &mut rune::Tx| s.locate(&locate, tx);
        if compact {
            IconButton::new(&SEARCH).variant(IconButtonVariant::Neutral).label(format!("Locate {}", r.title)).help("Choose where its file is now").on_press_tx(find).build(k)
        } else {
            neutral("Locate…", &SEARCH).help("Choose where its file is now").on_press_tx(find).build(k).label(format!("Locate {}", r.title))
        }
    } else if glyphs {
        let help = match (doubtful && !playing, r.is_video()) {
            (true, true) => "Try watching this recording: its file may not play".to_owned(),
            (true, false) => "Try playing this recording: its file may not play".to_owned(),
            (false, _) => format!("{play_label} this recording"),
        };
        IconButton::new(play_glyph).variant(IconButtonVariant::Neutral).label(play_label).help(help).on_press_tx(move |s: &mut State, tx| s.play_from_list(&play, tx)).build(k)
    } else {
        // One Medio found didn't play when it checked says, under the pointer, that it may not.
        let b = neutral(play_label, play_glyph).on_press_tx(move |s: &mut State, tx| s.play_from_list(&play, tx));
        if doubtful && !playing { b.help("Its file may not play").build(k) } else { b.build(k) }
    };
    // Each acts on the take's own file only, looked at as it's pressed. Away, there's no file
    // here to show or copy, and only the entry to remove, as on its page. One Medio can't read is
    // there to show, not to copy.
    let away = r.gone;
    let hidden = away.filter(|g| !g.there());
    let show = move |s: &mut State, tx: &mut rune::Tx| s.reveal_take(&reveal, tx);
    let reveal = if glyphs {
        tool(&REVEAL, "Show in Finder", if hidden.is_some() { "Its file isn’t here to show" } else { "Show the file in its folder" }).disabled(hidden.is_some()).on_press_tx(show).build(k)
    } else {
        neutral("Show in Finder", &REVEAL).disabled(hidden.is_some()).help(if hidden.is_some() { "Its file isn’t here to show" } else { "" }).on_press_tx(show).build(k)
    };
    let gone = if away.is_some() { tool(&REMOVE, "Remove from Library", "Remove it from the Library; nothing on disk changes") } else { tool(&TRASH, "Move to Trash", "Move to Trash; ⌘Z puts it back") };
    // Kept in a temporary folder, the way into the folder it was saved to: after Show in Finder,
    // which shows where it is now, as the menus have it, and away from the card's close box. The
    // card's top line says why, where it says where it was saved.
    // It keeps its words in every form, a short window's too: it's what the card asks for, and
    // its glyph alone wouldn't say it.
    // Moved, its room holds as "Moved" until 1.5 s have passed and the pointer is off the row:
    // Copy and Trash never slide under a pointer that pressed it.
    let move_again = match moves {
        true => Some(match s.is_moving(&mover) {
            true => super::moving(k, ControlSize::Regular, true, s.moving_for(&mover)).key("last-move"),
            false => super::move_again(k, ControlSize::Regular, true, s.move_just_answered(&mover))
                .on_press(move |s: &mut State| s.move_out(&mover))
                .build(k)
                .press_on_return()
                .key("last-move"),
        }),
        false => held.then(|| super::moved(k, ControlSize::Regular).key("last-move")),
    };
    // Glyphs alone sit close, as in a toolbar; with Move Again's words among them, 8 pt apart.
    let copied = s.copied_until.is_some();
    let actions = move |play: El, reveal: El| row()
        .key("last-actions")
        .gap(if compact && !room { 2.0 } else { 8.0 })
        .center_y()
        .on_hover_change(|s: &mut State, inside, tx| if !inside { s.release_moved(tx) })
        .child(play.press_on_return().key("last-play"))
        .child(reveal.press_on_return().key("last-reveal"))
        .children(move_again)
        // Said by the button that did it, a check in its glyph's place for a moment, and to
        // VoiceOver: nothing covers the card or its warning, and nothing beside it moves.
        .child(
            tool(if copied { &CHECK } else { &COPY }, "Copy File", if hidden.is_some() { "Its file isn’t here to copy" } else if away.is_some() { "Medio can’t read its file to copy it" } else if copied { "Copied" } else { "Copy the file, to paste into Finder, Mail or Messages" })
                .disabled(away.is_some())
                .on_press_tx(move |s: &mut State, tx| {
                    if s.copy_file(&copy, tx) {
                        s.copied_until = Some(s.clock + 2.5);
                        tx.announce("Copied", rune::LiveRegion::Polite);
                    }
                })
                .build(k)
                .press_on_return()
                .key("last-copy"),
        )
        // Red under the pointer only where it trashes a file: away, it only takes the entry out.
        .child({
            let gone = gone.on_press(move |s: &mut State| s.trash(&trash)).build(k).press_on_return().key("last-trash");
            if away.is_some() { gone } else { gone.hover_fill(l.red_soft) }
        });
    // Compact, the title needs the room: the button shows "Open" but still says what it opens.
    let shown = if compact { "Open" } else { "Open Recording" };
    let open = Button::new("Open Recording")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .label_with(move |style, color| row().gap(4.0).center_y().child(text(shown).font(style).color(color)).child(icon(&CHEVRON_RIGHT, 12.0).color(color)))
        .help("Open its page in the Library")
        .on_press_tx(move |s: &mut State, tx| s.open_take(&open, tx))
        .build(k)
        .press_on_return()
        .key("last-open")
        .label("Open Recording");
    let media = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            el().key("last-tile")
                .help(if away.is_some() { "" } else { "Drag into Finder, Mail or Messages" })
                .drag_out(move |s: &State| s.take_file(&drag).map(|path| rune::DragItem::new().file(path)))
                .a11y_hidden()
                .child(super::library::tile(s, l, r, 36.0).opacity(if away.is_some() { 0.5 } else { 1.0 })),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(title)
                .child(
                    row()
                        .gap(6.0)
                        .min_w(0.0)
                        .center_y()
                        // Slim, the card has no "Saved to" line: the check says it, and its help where.
                        // Away, the warning in its place, and what's wrong in words after it, as the
                        // full card says it: a warning needs its words where a check doesn't. Its
                        // help says where the file isn't.
                        .children(slim.then(|| match (away, &kept) {
                            (Some(gone), _) => icon(&WARNING, 11.0).color(k.c.warning.icon).help(gone.words(&r.path)).a11y_hidden(),
                            (None, Some(kept)) => icon(&WARNING, 11.0).color(k.c.warning.icon).help(kept.clone()).a11y_hidden(),
                            (None, None) => icon(&rune_kit::glyphs::CHECK, 11.0).color(k.c.success.icon).help(format!("Saved to {folder}")).a11y_hidden(),
                        }))
                        // Its dot as far from the words either side as the line's other dots. Cut
                        // short, the full card's top line says so, and this says what's wrong now.
                        .children(away.filter(|_| slim || r.stopped.is_some()).map(|gone| {
                            row().center_y().child(text(gone.short()).key("last-away").font(l.tnum(11.0, 500.0)).color(k.c.warning.fg).help(gone.words(&r.path))).child(text(" ·").font(l.tnum(11.0, 400.0)).color(k.c.text_muted).mr(rune::text::measure(" ", &[], l.tnum(11.0, 400.0), None).0 - 6.0).a11y_hidden())
                        }))
                        // Slim, a take kept in a temporary folder says so as an away one does.
                        .children(kept.as_ref().filter(|_| slim).map(|kept| {
                            row().center_y().child(text("Temporary folder").key("last-kept").font(l.tnum(11.0, 500.0)).color(k.c.warning.fg).help(kept.clone())).child(text(" ·").font(l.tnum(11.0, 400.0)).color(k.c.text_muted).mr(rune::text::measure(" ", &[], l.tnum(11.0, 400.0), None).0 - 6.0).a11y_hidden())
                        }))
                        // Tight, the format gives up its rate (fps or kbps) so its name is never cut;
                        // the whole line is the help, and the name says it all. After an away file's
                        // words, the format goes.
                        .child(
                            text(if (slim || r.stopped.is_some()) && away.is_some() || slim && kept.is_some() { format!("{}{} · {}", at.as_ref().map_or(String::new(), |t| format!("{t} · ")), format::clock(r.seconds), format::bytes(r.bytes)) } else { format!("{}{} · {} · {}", at.as_ref().map_or(String::new(), |t| format!("{t} · ")), format::clock(r.seconds), format::bytes(r.bytes), if tight { r.format_name() } else { r.format_line() }) })
                                .font(l.tnum(11.0, 400.0))
                                .color(k.c.text_muted)
                                .shrink()
                                .min_w(0.0)
                                .truncate()
                                .label(format::said(&format!("{}{} · {} · {}", at.as_ref().map_or(String::new(), |t| format!("Began at {t} · ")), format::spoken(r.seconds), format::bytes(r.bytes), r.format_line())))
                                .help(if tight { format!("{}{} · {} · {}", at.as_ref().map_or(String::new(), |t| format!("Began at {t} · ")), format::clock(r.seconds), format::bytes(r.bytes), r.format_line()) } else { String::new() })
                                // The label says the line; the tooltip, said again, would repeat it.
                                .description(""),
                        )
                        .children(silent),
                ),
        )
        .children(wave);
    let dismiss = IconButton::new(&CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .label("Dismiss")
        .help("Hide this card. The recording stays in the Library.")
        .on_press_tx(|s: &mut State, tx| {
            // Seen: an alert about this take goes with it, from the menu bar too.
            if s.alert.as_ref().is_some_and(|n| matches!(&n.action, Some(NoticeAction::Take(id)) if s.last_take.as_ref() == Some(id))) {
                s.dismiss_alert();
            }
            // The card was saying the index left it out; its toast doesn't take over. The
            // Library's strip still says it, with Retry.
            if s.last_take.as_deref().is_some_and(|id| s.unindexed(id)) {
                s.index_toast_hidden = true;
            }
            let gone = s.last_take.take();
            // A toast about the take, its buttons left to the card, takes them back as the card
            // goes: focus, on the card's close box, goes on to its Open as that comes in, not to
            // its close box, the one thing in it until then (`State::focus_toast`).
            let open = s.toast_shown().is_some_and(|(n, _)| matches!(&n.action, Some(NoticeAction::Take(id)) if gone.as_ref() == Some(id)));
            if open && tx.focused() == Some("last-dismiss") {
                let ring = tx.by_keys() || tx.focus_visible();
                s.focus_toast("notice-open", ring, tx);
            }
        })
        .build(k)
        .press_on_return()
        .key("last-dismiss");
    // The file is safe, but the Library learns of it only once its index lands. A slow write
    // says so after a beat; a quick one never flickers it in.
    let adding = (!s.demo && r.stopped.is_none() && s.engine.writing()).then(|| {
        // Slim, beside the title and its buttons, it says less and gives way first.
        text(if slim { "Adding…" } else { "Adding to Library…" })
            .key(format!("indexing-{}", r.id))
            .font(k.ty.small)
            .color(k.c.text_muted)
            .shrink()
            .min_w(0.0)
            .truncate()
            .label("Adding to Library…")
            .help(if slim { "Adding to Library…" } else { "" })
            .sequence(rune::Sequence::new(LATE))
    });
    // The index left this take out: its card says so, with Retry, where a toast would cover it.
    // The Library's strip says it too, with Show in Finder and Copy Details. Its words wrap rather
    // than lose their end (a pending quit's "quit again to leave anyway"), and Retry follows them,
    // apart from the card's close box.
    // Its sentence leads with the alert's own title, as the strip and the toast do: "still
    // couldn’t" after a Retry that failed again, "can’t" where the old file couldn’t be kept. The
    // card shows the take saved, so "Saved, but" goes. Spoken as one status, without Retry's name.
    let unlisted = s.index_alert.as_ref().filter(|_| s.unindexed(&r.id)).map(|n| {
        let title = n.title.strip_prefix("Saved, but the").map_or_else(|| n.title.clone(), |rest| format!("The{rest}"));
        let words = format!("{title}. {}", n.detail.strip_prefix(crate::state::SAFE_ON_DISK).unwrap_or(&n.detail));
        let help = n.system.as_ref().map_or_else(String::new, |system| format!("macOS reported: {system}"));
        let status = row().key("last-index");
        let status = if help.is_empty() { status } else { status.description(help.clone()) };
        status
            .grow(1.0)
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .role("status")
            .label(words.clone())
            .live_region(rune::LiveRegion::Polite)
            .child(icon(&WARNING, 13.0).color(k.c.warning.icon).a11y_hidden())
            .child(text(words).font(k.ty.small_medium).color(k.c.warning.fg).shrink().min_w(0.0).wrap().help(help).a11y_hidden())
            .child(super::retry(s, k, ButtonVariant::Neutral, ControlSize::Small, true).press_on_return().key("last-retry"))
    });
    // A toast that came by itself (Move Again's answer, its time up) moves the card with the room
    // it makes, but what the news changes in the card lands (`lands`): its new line takes the
    // old one's place, never drawn over it, and the card's height is its new one at once.
    if slim {
        return super::lands(s, l.card())
            .key("last-take")
            .px(16.0)
            .py(10.0)
            .gap(8.0)
            .role("region")
            .label("Last recording")
            // Away, the card's status label says what's wrong: said once, not again as its description.
            .description(if away.is_some() { String::new() } else { kept.clone().unwrap_or_else(|| format!("Saved to {folder}")) })
            .child(media.children(adding).child(play.press_on_return().key("last-play")).child(open).child(dismiss))
            .children(unlisted.map(|u| u.w_full()));
    }
    // Saved whole, the card's top line is where it says the Library left it out, in place of
    // where it was saved (Show in Finder has that), so the card keeps its height. Cut short, it
    // says that first and this under it.
    let (unlisted, under) = if r.stopped.is_none() { (unlisted, None) } else { (None, unlisted.map(|u| u.w_full())) };
    let card = super::lands(s, l.card())
        .key("last-take")
        .px(16.0)
        .py(if compact { 10.0 } else { 12.0 })
        .gap(if compact { 8.0 } else { 10.0 })
        .role("region")
        .label("Last recording")
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .children(match (&r.stopped, unlisted) {
                    (None, Some(unlisted)) => vec![unlisted],
                    // Cut short by an error: the card says so for as long as it shows.
                    (Some(why), _) => vec![
                        icon(&WARNING, 13.0).color(k.c.warning.icon),
                        text(format!("Stopped early: {}", format::kept(why, r.seconds)))
                            .font(k.ty.small_medium)
                            .color(k.c.warning.fg)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                            .help(format!("Stopped early: {} {}", format::kept(why, r.seconds), away.map_or_else(|| format!("It’s in {folder}."), |g| g.since().to_owned()))),
                    ],
                    // Away, where it was saved isn't where it is: what the Library knows, instead.
                    (None, None) if let Some(gone) = away => vec![
                        icon(&WARNING, 13.0).color(k.c.warning.icon),
                        text(gone.short()).key("last-away").font(k.ty.small_medium).color(k.c.warning.fg).grow(1.0).min_w(0.0).truncate().help(gone.words(&r.path)),
                    ],
                    // Kept in a temporary folder: why, where it's known, and where it is, in amber;
                    // the way out of it is in the row of buttons. The why is the warning, in place
                    // of where it was kept, so the card keeps its height: it takes a second line
                    // only where one won't hold it. The toast that says the same, with the same two
                    // buttons, stays away while it shows (`card_moves`), so it's said as it shows.
                    (None, None) if let Some(kept) = kept => vec![
                        icon(&WARNING, 13.0).color(k.c.warning.icon),
                        text(match (why, doubtful) {
                            (Some(why), false) => format!("{why} It plays from a temporary folder there."),
                            (Some(why), true) => format!("{why} Its file may not play. It’s in a temporary folder there."),
                            (None, false) => format!("Kept in {folder}"),
                            (None, true) => format!("Kept in {folder}. Its file may not play."),
                        })
                        .key("last-kept")
                        .font(k.ty.small_medium)
                        .color(k.c.warning.fg)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap()
                        .role("status")
                        .live_region(rune::LiveRegion::Polite)
                        .help(format!("{kept} Medio tries again the next time it opens.")),
                    ],
                    (None, None) => vec![
                        icon(&rune_kit::glyphs::CHECK, 13.0).color(k.c.success.icon),
                        text(format!("Saved to {folder}")).font(k.ty.small_medium).color(k.c.text_muted).grow(1.0).min_w(0.0).truncate(),
                    ],
                })
                .children(adding)
                .child(dismiss),
        )
        .children(under);
    // A short window's card has its row of buttons beside the take, unless Move Again's room
    // there would leave its title too little: in a card under `ROW_ROOM` wide, the row goes under
    // the take, as in a narrow page. It stays there once the take's moved out, so nothing hops
    // back up beside the title as the room folds.
    let under = room || s.moved_card.as_deref() == Some(r.id.as_str());
    if compact && !narrow && !(under && s.scope.card.get() < ROW_ROOM) {
        card.child(media.child(actions(play, reveal)).child(open))
    } else {
        card.child(media).child(row().w_full().gap(8.0).center_y().child(actions(play, reveal)).child(el().grow(1.0)).child(open))
    }
}

/// The card width under which a short window's take keeps its row of buttons under its title
/// while Move Again is in it: beside it, Play, Show in Finder, Move Again, Copy, Trash and Open
/// Recording leave the title and its facts less than about 200 pt.
const ROW_ROOM: f32 = 640.0;

/// Width of the meter and info columns beside the timer.
const SIDE: f32 = 220.0;
/// A held peak's readout, after the meter's 8 pt gap.
const PEAK_W: f32 = 22.0;
/// The page width under which the meters' track shortens to keep the held peaks beside it: the
/// meters with them, the timer and a line of info need about this much between the dock's margins.
pub const PEAKS_FROM: f32 = 680.0;

/// Where the meter turns amber (-6 dBFS) and red (-1 dBFS) on Medio's -54..0 dB scale.
const AMBER_AT: f32 = 0.889;
const RED_AT: f32 = 0.981;
/// The meter's scale marks, on the same -54..0 dB scale. 0 dB has its tick and no number: so
/// close after "−6" it would read as "−60", and the bar's end says it.
const DB_TICKS: [(f32, &str); 3] = [(0.667, "−18"), (0.889, "−6"), (1.0, "")];
/// A held peak before anything is heard (the scope's own text replaces it once live).
const NO_PEAK_TEXT: &str = "–";

fn readout(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let k = &l.k;
    let live = matches!(s.rec, Rec::Recording(_));
    let (green, amber) = (k.c.success.icon, k.c.warning.icon);
    // The colours sit at fixed levels; the live width only reveals them.
    let stops = [(0.0, green), (AMBER_AT - 0.004, green), (AMBER_AT, amber), (RED_AT - 0.004, amber), (RED_AT, l.red), (1.0, l.red)];
    // While a take runs, each meter's held peak reads out beside it, so a near-clip can be
    // read, not only glimpsed, at every width: a narrow page shortens the track instead.
    let peaks = s.busy();
    let track = crate::state::meter_track(s.scope.roomy.get());
    let meter = |ch: usize, name: &str| {
        row()
            .gap(8.0)
            .center_y()
            .child(text(name.to_owned()).font(k.ty.text_xsmall).color(k.c.text_muted).w(8.0).a11y_hidden())
            .child(
                el().key(format!("meter-{ch}"))
                    .role("meter")
                    .label(if ch == 0 { "Left level, dBFS" } else { "Right level, dBFS" })
                    .range_value(-54.0, -54.0, 0.0)
                    .live_range_value(&s.scope.db[ch])
                    .w(track)
                    .h(METER_H)
                    .radius(METER_H / 2.0)
                    .fill(k.c.border_weak)
                    // The empty track's edge reads at 3:1, so the meter's range shows with no sound.
                    .border(1.0, l.meter_edge)
                    .clip_rounded(METER_H / 2.0)
                    .child(
                        el().key(format!("meter-fill-{ch}"))
                            .absolute(0.0, 0.0)
                            .size(0.0, METER_H)
                            .clip_rounded(0.0)
                            .live_rect(&s.scope.meters[ch])
                            .child(el().absolute(0.0, 0.0).size(track, METER_H).linear_gradient(90.0, stops)),
                    )
                    .child(el().key(format!("meter-hold-{ch}")).absolute(0.0, 0.0).size(0.0, METER_H).fill(k.c.text_strong).live_rect(&s.scope.holds[ch])),
            )
            .children(peaks.then(|| {
                text(NO_PEAK_TEXT)
                    .key(format!("meter-peak-{ch}"))
                    .font(l.tnum(10.0, 500.0))
                    .color(k.c.text_muted)
                    .w(PEAK_W)
                    .align(Align::End)
                    // VoiceOver reads the number, then what it is.
                    .description(if ch == 0 { "Left held peak, dBFS" } else { "Right held peak, dBFS" })
                    .live_text(&s.scope.peaks[ch])
            }))
    };
    // A scale under the bars: −18 dB (a typical mix), −6 dB (loud) and 0 dB (clipping).
    let ticks = DB_TICKS.iter().fold(el().key("meter-scale").w(track).h(14.0).ml(16.0), |scale, (at, label)| {
        let x = at * track;
        scale
            // Marks at 3:1 or more against the dock, as the track's edge is.
            .child(el().absolute(if *at >= 1.0 { x - 1.0 } else { x - 0.5 }, 0.0).size(1.0, 4.0).fill(l.meter_edge))
            .children((!label.is_empty()).then(|| {
                text(*label).font(l.tnum(10.0, 500.0)).color(k.c.text_muted).w(24.0).align(Align::Center).absolute(x - 12.0, 4.0)
            }))
    });
    // A screen take with its sound off has no levels to show: the meters step back.
    let muted = matches!(&s.rec, Rec::Recording(r) if r.draft.video.is_some_and(|v| !v.sound));
    let meters = col()
        .key("meters")
        .gap(7.0)
        .role("group")
        .label(if muted { "Levels, sound is off" } else { "Levels" })
        .help(if muted { "Sound is off for this recording" } else { "Green is safe, amber is above −6 dB, red is near clipping" })
        .opacity(if muted { 0.4 } else { 1.0 })
        .child(meter(0, "L"))
        .child(meter(1, "R"))
        .child(ticks.mt(-4.0).a11y_hidden());
    let timer = text(format::timer(0.0))
        .key("timer")
        .font(l.tnum(timer_size(compact), 300.0))
        .color(if live { k.c.text_strong } else { k.c.text_muted })
        .role("timer")
        .label("Elapsed")
        .description(match &s.rec {
            Rec::Recording(r) => format::spoken(r.seconds),
            _ => format::spoken(0.0),
        })
        .live_text(&s.scope.timer);
    // Narrow, the two facts stack rather than clip into the timer.
    let fit = |t: El| if narrow { t.wrap() } else { t.truncate() };
    // The format shows in the toolbar: this side says what a take costs and the room left.
    let info = if live {
        // One line each, so a narrow page keeps both: live text keeps the height it was laid out at.
        let line = |n: usize| text("").key(format!("info-live-{n}")).w_full().font(l.tnum(11.0, 400.0)).color(k.c.text_muted).align(Align::End).truncate().live_text(&s.scope.info[n]);
        // VoiceOver hears the lines as of this build, as the timer's description is.
        col().key("info-live").w_full().items_end().gap(2.0).role("group").label(s.scope.info_said()).child(line(0).a11y_hidden()).children(narrow.then(|| line(1).a11y_hidden()))
    } else {
        // The two facts stack where one line wouldn't fit the side whole: a narrow or middling
        // page, or a long pair ("About 386 GB an hour · 212 GB free, about 32 min").
        let (line, spoken) = room_words(s, narrow);
        let stack = narrow || !s.scope.roomy.get() || line.chars().count() > 34;
        let line = if stack { line.replacen(" · ", "\n", 1) } else { line };
        let t = text(line).key("info").w_full().font(l.tnum(11.0, 400.0)).color(k.c.text_muted).align(Align::End);
        if stack { t.wrap() } else { fit(t) }.label(format::said(&spoken))
    };
    // In a narrow window both columns give back their spare width: the meters down to their own
    // (bars keep their track, so a level still reads true), the info until its text clips.
    let side = |e: El, end: bool| {
        let c = col().w(SIDE).shrink().justify_center();
        let c = if end { c.min_w(0.0).clip_rounded(0.0) } else { c.min_w(16.0 + crate::state::meter_track(s.scope.roomy.get()) + if peaks { 8.0 + PEAK_W } else { 0.0 }) };
        if end { c.items_end().child(e) } else { c.child(e) }
    };
    // The timer sits on the Record button's centre line. Where the meters and the info can't
    // flank it there, it takes a line of its own over them, rather than slide off the button.
    if s.scope.stacked.get() {
        return col()
            .key("readout")
            .w_full()
            .gap(4.0)
            .items_center()
            .child(timer)
            .child(row().w_full().gap(16.0).center_y().justify_between().child(side(meters, false)).child(side(info, true)));
    }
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

/// What a take costs at this quality and the room left where it goes, as shown and as said:
/// "About 115 MB an hour · 212 GB free". Under an hour of room it says how long that is; with
/// the display gone there's no picture to estimate from, only the room. Narrow, the estimate
/// drops its "About", and VoiceOver still hears it whole.
fn room_words(s: &State, narrow: bool) -> (String, String) {
    let rate = s.bytes_per_second();
    let left = s.free_space().filter(|_| rate > 0.0).map(|f| f as f64 / rate / 60.0).filter(|m| *m < 60.0);
    let free = s.free_space().map(|f| match left {
        Some(m) if narrow => format!("{} free, ~{} min", format::rough_bytes(f), m.floor()),
        Some(m) => format!("{} free, about {} min", format::rough_bytes(f), m.floor()),
        None => format!("{} free", format::rough_bytes(f)),
    });
    match free {
        Some(free) if s.prefs.kind == Kind::Screen && s.display_missing() => (free.clone(), free),
        free => (format::pair(&estimate_as(s, narrow), free.clone(), false), format::pair(&estimate_as(s, false), free, false)),
    }
}

/// The timer's type size: smaller in the compact dock.
pub fn timer_size(compact: bool) -> f32 {
    if compact { 36.0 } else { 48.0 }
}

/// Whether a `width`-wide readout stacks its timer over the meters and info: it does when the
/// meters' column (with the held peaks while busy) can't sit each side of a `timer`-wide timer.
pub fn readout_stacks(s: &State, width: f32, timer: f32) -> bool {
    let side = 16.0 + crate::state::meter_track(s.scope.roomy.get()) + if s.busy() { 8.0 + PEAK_W } else { 0.0 };
    width + 2.0 < 2.0 * side + timer + 32.0
}

/// Why Record is off while a quit is on its way.
pub const QUIT_HOLD: &str = "Medio is quitting. Cancel Quit to start another recording.";

fn button(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let k = &l.k;
    // A quit on its way would throw a new take away as it started: the button is off, and says
    // how to call the quit off.
    let quitting = s.quitting && matches!(s.rec, Rec::Idle);
    let blocker = if s.busy() || quitting { None } else { s.blocker() };
    let off = blocker.is_some() || quitting;
    let (inner, r, alpha) = match s.rec {
        Rec::Idle => (56.0, 28.0, 1.0),
        Rec::Recording(_) => (26.0, 6.5, 1.0),
        Rec::Starting(_) | Rec::Stopping(_) => (40.0, 12.0, 0.55),
    };
    // Blocked, the disc goes grey: plainly off, not a faded red that still reads as Record.
    let disc = match off {
        true if l.dark => super::srgb(0x5b, 0x5e, 0x65),
        true => super::srgb(0xc5, 0xc7, 0xcc),
        false => l.red,
    };
    let size = if compact { 64.0 } else { 72.0 };
    let scale = size / 72.0;
    let live = s.is_recording();
    let ring = if live {
        l.red_line
    } else if off {
        k.c.border_weak
    } else {
        k.c.border_strong
    };
    let label = match (live, s.prefs.kind) {
        (true, _) => "Stop recording",
        (false, Kind::Audio) => "Record audio",
        (false, Kind::Screen) => "Record screen",
    };
    // Screen sound off, the caption says so beside Record Screen, and VoiceOver hears it with the
    // button: the band's own "Sound is off" steps aside in a short window, or for a picked app
    // left out, and a take is never started thinking it has sound.
    let mute = matches!(s.rec, Rec::Idle) && s.prefs.kind == Kind::Screen && !s.prefs.video.audio;
    let muted = |words: String| match mute {
        true if words.ends_with('.') => format!("{words} Sound off."),
        true => format!("{words}. Sound off."),
        false => words,
    };
    let mut control = row()
        .key("record-button")
        .size(size, size)
        .radius(size / 2.0)
        .border(3.0, ring)
        .center()
        .role("button")
        .label(label)
        .focusable(true)
        .keyboard_focus_only()
        .press_on_return()
        .child(el().key("record-inner").size(inner * scale, inner * scale).radius(r * scale).fill(disc).opacity(alpha));
    // In the glyphs menus and tooltips use, which VoiceOver reads as "option command R".
    if let Some(keys) = s.hotkey() {
        control = control.shortcut_hint(keys);
    }
    control = match &blocker {
        Some(b) => control.aria_disabled(true).description(muted(b.detail.to_string())).help(b.detail.to_string()),
        None if quitting => control.aria_disabled(true).description(muted(QUIT_HOLD.to_owned())).help(QUIT_HOLD),
        None if matches!(s.rec, Rec::Starting(_) | Rec::Stopping(_)) => control.aria_disabled(true),
        // No tooltip: the caption under the button already says what it does and its keys. What
        // to do first, where every app picked has no window, is said with the button too, so
        // VoiceOver hears it on the way to pressing, not only from the caption after it.
        None => {
            let control = control.press_scale(0.94).on_press_tx(|s: &mut State, tx| s.toggle_record(tx));
            match open_first(s).filter(|_| !live) {
                Some(first) => control.description(muted(first)),
                None if mute => control.description("Sound off."),
                None => control,
            }
        }
    };
    let folder = match &s.rec {
        Rec::Recording(session) => session.draft.path.parent().map(format::tilde).unwrap_or_default(),
        _ => String::new(),
    };
    // The button's action in words, then what to know about it: the circle alone only says "record".
    let action = match (&s.rec, s.prefs.kind) {
        (Rec::Idle, Kind::Audio) => Some("Record Audio"),
        (Rec::Idle, Kind::Screen) => Some("Record Screen"),
        (Rec::Recording(_), _) => Some("Stop Recording"),
        _ => None,
    };
    let hint = match (&s.rec, &blocker) {
        (Rec::Idle, _) if quitting => "Cancel Quit to start another recording".to_owned(),
        (Rec::Idle, Some(b)) => b.hint.to_string(),
        (Rec::Idle, None) if let Some(open) = open_first(s) => open,
        (Rec::Idle, None) => match s.hotkey() {
            Some(keys) => format!("{keys} from any app"),
            None => "Set a shortcut in Settings to record from any app".to_owned(),
        },
        (Rec::Starting(_), _) => "Starting…".to_owned(),
        (Rec::Recording(_), _) => format!("Saving to {folder}"),
        (Rec::Stopping(_), _) => "Saving…".to_owned(),
    };
    let caption = row()
        .key("record-hint")
        .gap(6.0)
        .center_y()
        .children(action.map(|a| {
            let tone = if off { k.c.text_muted } else { k.c.text_base };
            text(a).key("record-action").font(k.ty.small_medium).color(tone).a11y_hidden()
        }))
        // A state, not part of the action: set in its own outline, as the Library's badges are.
        .children(mute.then(|| {
            row()
                .key("record-mute")
                .px(5.0)
                .py(1.0)
                .radius(4.0)
                .border(1.0, k.c.border_strong)
                .child(text("Sound off").font(rune::TextStyle::new(11.0, 500.0)).color(k.c.text_muted))
                .a11y_hidden()
        }))
        .children(action.map(|_| text("·").font(k.ty.small).color(k.c.text_faint).a11y_hidden()))
        .child({
            // What to do first is the button's description; read again here, it would be twice.
            let said = matches!(s.rec, Rec::Idle) && blocker.is_none() && !quitting && open_first(s).is_some();
            let hint = text(hint).font(k.ty.small).color(k.c.text_muted);
            if said { hint.a11y_hidden() } else { hint }
        });
    // At rest, what a take costs and the room left go quietly under the caption; once a take
    // runs, the readout over the button says them.
    let room = matches!(s.rec, Rec::Idle).then(|| {
        let (line, spoken) = room_words(s, narrow);
        text(line).key("info").font(l.tnum(11.0, 400.0)).color(k.c.text_faint).align(Align::Center).wrap().label(format::said(&spoken))
    });
    col()
        .key("record-control")
        .w_full()
        .items_center()
        .gap(if compact { 8.0 } else { 10.0 })
        .child(control)
        .child(col().items_center().gap(5.0).child(caption).children(room))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_cut_shows_whole_rows_and_a_peek() {
        // Three rows: 160 pt.
        let total = 3.0 * CHIP_PITCH - 8.0;
        assert_eq!(chip_cut(0.0, total), total, "unmeasured");
        assert_eq!(chip_cut(400.0, total), total, "fits");
        assert_eq!(chip_cut(total - 2.0, total), total, "a few points short shows whole");
        assert_eq!(chip_cut(30.0, total), CHIP_H, "never less than a row");
        assert_eq!(chip_cut(110.0, total), CHIP_PITCH + PEEK_MAX, "no room for the line under two rows: one and the most peek");
        assert_eq!(chip_cut(136.0, total), 2.0 * CHIP_PITCH + PEEK, "the least peek is kept");
        assert_eq!(chip_cut(150.0, total), 2.0 * CHIP_PITCH + PEEK_MAX, "the peek grows to its most, no further");
        assert_eq!(chip_cut(130.0, total), 2.0 * CHIP_PITCH - 8.0, "short of the least peek, whole rows and the line");
        // Five rows: three whole and a peek that takes what's under them, up to its most.
        let five = 5.0 * CHIP_PITCH - 8.0;
        assert_eq!(chip_cut(202.0, five), 3.0 * CHIP_PITCH + 34.0);
        assert_eq!(chip_cut(212.0, five), 3.0 * CHIP_PITCH + PEEK_MAX);
    }

    #[test]
    fn the_line_under_a_cut_grid_names_what_is_out_of_sight() {
        let items = [("Discord", true), ("FaceTime", false), ("Music", false), ("Podcasts", false), ("Safari", true), ("TV", true)];
        // Two whole rows of two, the third unseen: both of its apps picked.
        assert_eq!(more_line(&items, 0, 4, 4), "2 more apps below: Safari and TV, all picked");
        // Two of three below, picked.
        assert_eq!(more_line(&items, 0, 3, 3), "3 more apps below, including Safari and TV, which are picked");
        // Scrolled to the end, the first row out of sight above.
        assert_eq!(more_line(&items, 2, 6, 6), "Picked above: Discord");
        assert_eq!(more_line(&items, 2, 5, 5), "Picked above: Discord · 1 more app below: TV, which is picked");
        // In short, names first.
        assert_eq!(more_short(&items, 2, 3, 3, false), "Above: Discord · Below: Safari, TV (+1 more app)");
        assert_eq!(more_short(&items, 2, 3, 3, true), "Picked above: Discord · Below: Safari, TV (+1 more app)");
        assert_eq!(more_short(&items, 0, 4, 4, true), "Below: Safari, TV");
        assert_eq!(more_short(&items, 0, 2, 2, false), "Below: Safari, TV (+2 more apps)");
        assert_eq!(more_short(&items, 2, 6, 6, false), "Above: Discord");
        assert_eq!(more_short(&items, 2, 6, 6, true), "Picked above: Discord");
    }

    #[test]
    fn display_tiles_keep_picked_icons_before_the_count() {
        // Everything fits: no count.
        assert_eq!(map_slots(3, 1, 60.0, 14.0, 2.0), (3, false));
        // A 67.5 pt tile with two picks among four apps: both picks, then "+2".
        assert_eq!(map_slots(4, 2, 57.5, 14.0, 2.0), (2, true));
        // Room for the picks only: they stay, and the count goes to the tooltip.
        assert_eq!(map_slots(4, 2, 40.0, 14.0, 2.0), (2, false));
        // Nothing picked: one icon gives way to the count.
        assert_eq!(map_slots(5, 0, 40.0, 14.0, 2.0), (1, true));
        // At most six across, the rest counted.
        assert_eq!(map_slots(9, 0, 400.0, 16.0, 4.0), (6, true));
    }
}
