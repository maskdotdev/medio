//! Medio's window: a sidebar of places and recent takes beside one page.

mod detail;
mod icons;
mod library;
mod record;
pub(crate) mod sidebar;
mod wave;

use crate::state::{LookWay, Notice, NoticeAction, Rec, Screen, Shown, State};
use rune::{Color, Cx, El, Image, Spring, TextStyle, col, el, oklch, row, text};
use rune_kit::shell::{PaneMotion, SidebarToggle, SplitView, Toolbar};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

pub use detail::{NUDGE, SKIP};
pub use record::{area_drawn, audio_label, chips_least};
pub use library::{both_folders, open_dir};
pub use icons::*;

/// An opaque colour from 8-bit sRGB.
/// An in-place rename shows its field, as Finder's and Photos' do: where Return and Escape
/// apply, and that the title is text to edit now.
pub trait EditingField {
    fn editing_field(self, l: &Look) -> Self;
}

impl EditingField for El {
    fn editing_field(self, l: &Look) -> El {
        self.radius(6.0).fill(l.accent_soft).border(1.0, l.accent_line)
    }
}

pub fn srgb(r: u8, g: u8, b: u8) -> Color {
    let lin = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    Color { r: lin(r), g: lin(g), b: lin(b), a: 1.0 }
}

/// Kit tokens plus Medio's own colours.
pub struct Look {
    pub k: Kit,
    /// Record red: only for recording, live levels and destructive actions.
    pub red: Color,
    pub red_soft: Color,
    pub red_line: Color,
    /// Record red for small text such as "REC" or a folder's error: 4.5:1 or better on every
    /// surface it sits on, the Settings group's included, where the vivid red isn't.
    pub red_text: Color,
    /// The Mac's accent: selection and focus.
    pub accent: Color,
    pub accent_soft: Color,
    pub accent_line: Color,
    pub card: Color,
    pub card_line: Color,
    pub well: Color,
    pub wave_rest: Color,
    /// The meters' empty-track edge: 3:1 on the page in both themes.
    pub meter_edge: Color,
    pub wave_played: Color,
    /// The keyboard focus ring, 3:1 on every surface: see [`ring`].
    pub ring: Color,
    /// A text field's edge at rest, where its fill alone matches what's around it, as Search's
    /// does the toolbar's: 3.8:1 there in Dark, 3.3:1 in Light. Focus draws its ring past it.
    pub field_edge: Color,
    /// Reduce Motion is on: nothing loops.
    pub calm: bool,
    pub dark: bool,
    /// The kit with a raised selected segment, which in dark mode otherwise matches its track.
    pub seg: Kit,
    /// The kit with a toast surface that stands off the page in dark mode.
    pub float: Kit,
    /// The kit whose off switch has a track you can see on a white popover (3:1 outline).
    pub switch: Kit,
    /// The kit for buttons on the page's own background, where in dark mode a neutral button's
    /// fill is the page's colour: there it takes white 7%. Pair with [`Look::on_page`].
    pub page: Kit,
    /// The kit for the sidebar, whose selected row's fill shows which page is open as Finder's
    /// does: white 9% in Dark, where the kit's 3% is barely off the sidebar's, so its smaller
    /// words keep 4.7:1. Light keeps the kit's.
    pub side: Kit,
}

/// The folder alert's button, naming the folder it fixes.
pub fn choose_folder(kind: crate::prefs::Kind) -> &'static str {
    if kind == crate::prefs::Kind::Audio { "Choose Audio Folder…" } else { "Choose Screen Folder…" }
}

/// The keyboard focus ring: the accent, opaque, darkened (light) or lightened (dark) in linear
/// light until it reaches 3:1 against every surface it's drawn on, a raised dark button
/// included. The system's own ring is a translucent tint that gives about 2:1.
pub fn ring(dark: bool, accent: Color) -> Color {
    let c = Color { a: 1.0, ..accent };
    let lum = c.luminance().max(1e-6);
    if dark {
        // 3:1 over #3d3e42, the lightest surface a ring sits on in dark mode.
        let least = 0.26;
        let t = ((least - lum) / (1.0 - lum)).max(0.0);
        Color { r: c.r + (1.0 - c.r) * t, g: c.g + (1.0 - c.g) * t, b: c.b + (1.0 - c.b) * t, a: 1.0 }
    } else {
        // 4:1 over white.
        let most = 1.05 / 4.0 - 0.05;
        let f = (most / lum).min(1.0);
        Color { r: c.r * f, g: c.g * f, b: c.b * f, a: 1.0 }
    }
}

/// The colour, darkened in linear light until white text on it reaches 4.5:1 even under the
/// push button's top sheen, which lifts it by about a third: the Mac's own blue gives 4.0 in
/// light mode and 3.7 in dark.
pub fn under_white(c: Color) -> Color {
    let most = 1.05 / 6.4 - 0.05;
    let f = (most / c.luminance().max(1e-6)).min(1.0);
    Color { r: c.r * f, g: c.g * f, b: c.b * f, a: c.a }
}

impl Look {
    pub fn new(dark: bool, accent: Color, calm: bool) -> Look {
        let mut k = Kit::neutral(dark);
        // Secondary text reaches 4.5:1 on every surface it sits on, hovered and selected rows
        // included (light: 4.6:1 on the selected sidebar row's #D5D7D9).
        if dark {
            k.c.text_faint = srgb(0x8e, 0x91, 0x98);
        } else {
            k.c.text_muted = srgb(0x55, 0x58, 0x5f);
            k.c.text_faint = srgb(0x59, 0x5c, 0x63);
            k.c.icon_faint = srgb(0x79, 0x7d, 0x85);
        }
        let red = if dark { oklch(0.665, 0.205, 26.0) } else { oklch(0.6, 0.215, 27.0) };
        let mut seg = k.clone();
        let mut float = k.clone();
        let mut switch = k.clone();
        let mut page = k.clone();
        let mut side = k.clone();
        // The selected segment's edge carries its state at 3:1 or more (against its own fill in
        // Dark, the track in Light), so the choice reads without the fill's slight lift.
        seg.c.border_strong = if dark { srgb(0x82, 0x88, 0x91) } else { srgb(0x66, 0x70, 0x7a) };
        if dark {
            side.c.pressed = Color::WHITE.alpha(0.09);
            page.c.bg_button_neutral = srgb(0x2c, 0x2d, 0x30);
            seg.c.bg_base = srgb(0x34, 0x35, 0x3b);
            float.c.layer_01 = srgb(0x2a, 0x2b, 0x30);
            // A floating card's buttons stand up from it, as the page's do from the page.
            float.c.bg_button_neutral = srgb(0x3d, 0x3e, 0x42);
            // Dark pages need a firmer dim to show that a dialog holds the window.
            float.c.scrim = srgb(0x00, 0x00, 0x00).alpha(0.45);
        } else {
            switch.c.layer_04 = srgb(0xd3, 0xd5, 0xda);
            switch.metrics.switch_look = Some(rune_kit::SwitchLook {
                track_border: 1.0,
                track_border_off: srgb(0x8e, 0x91, 0x98),
                track_border_on: switch.c.bg_accent,
                ..rune_kit::SwitchLook::kit(&switch)
            });
        }
        Look {
            red,
            red_soft: red.alpha(if dark { 0.14 } else { 0.09 }),
            red_line: red.alpha(if dark { 0.5 } else { 0.42 }),
            red_text: if dark { srgb(0xff, 0x69, 0x61) } else { srgb(0xb7, 0x21, 0x25) },
            accent,
            accent_soft: accent.alpha(if dark { 0.16 } else { 0.1 }),
            accent_line: accent.alpha(if dark { 0.6 } else { 0.5 }),
            card: if dark { k.c.layer_01 } else { oklch(0.985, 0.002, 270.0) },
            card_line: k.c.border_weak,
            well: if dark { oklch(0.17, 0.004, 270.0) } else { oklch(0.965, 0.003, 270.0) },
            // The unplayed waveform is a control's track: at least 3:1.
            wave_rest: if dark { srgb(0x75, 0x79, 0x81) } else { srgb(0x76, 0x7b, 0x85) },
            meter_edge: if dark { srgb(0x66, 0x69, 0x70) } else { srgb(0x8f, 0x92, 0x99) },
            wave_played: k.c.text_base,
            ring: ring(dark, accent),
            field_edge: if dark { srgb(0x74, 0x77, 0x80) } else { srgb(0x8a, 0x8f, 0x97) },
            calm,
            dark,
            seg,
            float,
            switch,
            page,
            side,
            k,
        }
    }

    /// A neutral button built with [`Look::page`], given the edge it needs on the page in dark
    /// mode (white 12%), as the buttons on cards have from the card.
    pub fn on_page(&self, button: El) -> El {
        if self.dark { button.border(1.0, srgb(0x3a, 0x3b, 0x3f)) } else { button }
    }

    pub fn tnum(&self, size: f32, weight: f32) -> TextStyle {
        TextStyle::new(size, weight).features("'tnum' 1")
    }

    pub fn card(&self) -> El {
        col().w_full().radius(self.k.radius.lg).fill(self.card).border(1.0, self.card_line)
    }

    /// A looping opacity pulse, or nothing under Reduce Motion.
    pub fn pulse(&self, e: El, period: f64, delay: f64, low: f32) -> El {
        if self.calm { e } else { e.looping(rune::LoopSpec::opacity(period, delay, low, 1.0)) }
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

/// The tile for a recording: its app's icon, or a neutral screen, Mac, microphone or movie glyph.
pub fn source_tile(s: &State, l: &Look, r: &crate::library::Recording, size: f32) -> El {
    match r.apps.first() {
        Some(p) => app_icon(s, l, Some(p), &r.source, size),
        None => row()
            .size(size, size)
            .radius(size * 0.24)
            .center()
            .fill(l.k.c.layer_03)
            .child(rune::icon(if r.is_video() { &MOVIE } else if r.mic { &MIC } else { &DISPLAY }, size * 0.55).color(l.k.c.icon_muted)),
    }
}

/// A folder's look going on with its toast out of sight, from a page other than the Library
/// with the sidebar hidden: the line the sidebar's Library row turns in place of, in the
/// toolbar, so the look never seems to have stopped. The words give way to the spinner.
///
/// `cap` is the most it may take, where something is centred beside it (Record's type switch,
/// or a take's title): its words are cut to it and their tooltip has them whole, and with less
/// than 96 pt, too little for words that read, the spinner says it alone, its tooltip the words.
fn looking_status(s: &State, l: &Look, cap: Option<f32>) -> Option<El> {
    let k = &l.k;
    let words = s.looking_unseen().filter(|_| !s.sidebar.is_open() && s.screen != Screen::Library)?;
    let words = format!("{words}…");
    let status = row()
        .key("toolbar-looking")
        .gap(8.0)
        .px(8.0)
        .center_y()
        .shrink()
        .min_w(16.0)
        .role("status")
        .label(words.clone())
        .live_region(rune::LiveRegion::Polite)
        .child(spinner(16.0, k.c.icon_muted).a11y_hidden());
    let says = |words: String| text(words.clone()).font(k.ty.small).color(k.c.text_muted).truncate().shrink().min_w(0.0).help_when_truncated(words).a11y_hidden();
    Some(match cap {
        Some(cap) if cap < 96.0 => status.help(words),
        Some(cap) => status.max_w(cap).child(says(words)),
        None => status.child(says(words)),
    })
}

/// While a take runs and another page shows: its time and a Stop button, in the toolbar.
/// Narrow, the word goes and the dot says it: the time and Stop keep their room.
fn recording_status(s: &State, l: &Look, narrow: bool) -> Option<El> {
    let k = &l.k;
    if !s.busy() || s.screen == Screen::Record {
        return None;
    }
    let live = s.is_recording();
    // A warning the Record page shows above its scope is marked here too, so it isn't missed
    // from another page: an amber sign in place of the dot, and the words in its description.
    let warning = match &s.rec {
        Rec::Recording(r) if r.signal != crate::state::Signal::Waiting => record::live_note(r).filter(|(_, _, warn)| *warn).map(|(note, _, _)| note),
        _ => None,
    };
    // One state at a time: the red dot, the time and Stop only while it's recording; starting and
    // saving turn, and say which.
    let dot = match (live, &warning) {
        (false, _) => spinner(12.0, k.c.icon_muted).a11y_hidden(),
        (true, Some(_)) => rune::icon(&WARNING, 12.0).color(l.k.c.warning.icon),
        (true, None) => l.pulse(el().size(7.0, 7.0).radius(3.5).fill(l.red), 1.4, 0.0, 0.55),
    };
    let said = match &s.rec {
        Rec::Stopping(_) => "Saving recording…",
        _ if !live => "Starting recording…",
        _ => "Recording",
    };
    let state = if narrow { said.replace(" recording", "") } else { said.to_owned() };
    let time = live.then(|| text("").font(l.tnum(12.0, 500.0)).color(k.c.text_base).live_text(&s.scope.timer).min_w(56.0).a11y_hidden());
    // The time is a way back to the Record page; Stop sits concentric in the capsule's end.
    let back = row()
        .key("live-open")
        .gap(7.0)
        .center_y()
        .h_full()
        .pl(10.0)
        .radius(14.0)
        .role("button")
        .label(if live { "Show the recording" } else { "Show recording status" })
        .description(match (&s.rec, &warning) {
            (Rec::Recording(r), Some(note)) => format!("Recording, {}. {note}", crate::format::spoken(r.seconds)),
            (Rec::Recording(r), None) => format!("Recording, {}", crate::format::spoken(r.seconds)),
            _ => said.to_owned(),
        })
        .help(match &warning {
            Some(note) => format!("{note} (⌘1 shows the recording)"),
            None if live => "Show the recording (⌘1)".to_owned(),
            None => format!("{said} (⌘1 shows its status)"),
        })
        .focusable(true)
        .keyboard_focus_only()
        .press_on_return()
        .hover_fill(if live { l.red_soft } else { k.c.hover })
        .on_press_tx(|s: &mut State, tx| {
            s.open(Screen::Record);
            tx.focus_when_shown("record-button", tx.by_keys());
        })
        .child(dot)
        // Narrow, the dot says "Recording" and the time keeps the room; the other states keep their word.
        .children((!(narrow && live)).then(|| text(state).font(if live { k.ty.small_medium } else { k.ty.small }).color(if live { k.c.text_strong } else { k.c.text_base }).a11y_hidden()))
        .children(time)
        .pr(if live { 2.0 } else { 6.0 });
    Some(
        row()
            .key("live-status")
            .center_y()
            .role("status")
            // A polite region: a warning starting or ending is spoken once, wherever focus is.
            .label(match &warning {
                Some(note) if live => format!("Recording. {note}"),
                _ => said.to_owned(),
            })
            .child(
                row()
                    .gap(4.0)
                    .center_y()
                    .pr(4.0)
                    .h(28.0)
                    .radius(14.0)
                    .fill(if live { l.red_soft } else { k.c.layer_02 })
                    .child(back)
                    .children(live.then(|| {
                        Button::new("Stop")
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Small)
                            .help(s.hotkey().map_or("Stop recording".to_owned(), |keys| format!("Stop recording ({keys})")))
                            // The button goes with the take: toggle_record keeps focus in the list.
                            .on_press_tx(|s: &mut State, tx| s.toggle_record(tx))
                            .build(k)
                            .press_on_return()
                            .key("live-stop")
                            .radius(10.0)
                    })),
            ),
    )
}

/// Spokes in the Mac's activity indicator.
const SPOKES: usize = 12;

/// How bright a spoke is `steps` behind the lit one: the trail fades to a quarter.
fn spoke_level(steps: usize) -> f32 {
    1.0 - steps as f32 * (0.72 / (SPOKES - 1) as f32)
}

/// Move Again while its move is on its way: "Moving…", turning, in its button's place, at its
/// size, once the move has taken 0.4 s: one that answers at once, a rename on the same disk,
/// never flickers it in. `since`: how long the move has taken. It keeps focus (only marked
/// unavailable, as VoiceOver says), and pressing it does nothing until the move answers.
pub fn moving(k: &Kit, size: ControlSize, glyph: bool, since: f64) -> El {
    move_label(Button::new("Moving…"), k, size, glyph, Some(since), false)
        .help("Medio is moving the recording into its folder")
        .build(k)
        .focusable(true)
        .aria_disabled(true)
        // Pending, it takes Return and Space as a press that does nothing: neither reaches the
        // page behind it (Return there is Rename, Space plays).
        .on_key_any(|ev, _| !ev.mods.cmd && (ev.key == rune::Key::Enter || matches!(&ev.key, rune::Key::Text(t) if t == " ")))
}

/// Move Again, a Neutral button `size` big, to be pressed: with the card's folder where `glyph`.
/// `back`: it was Moving… till its move answered just now (`State::move_just_answered`).
pub fn move_again(k: &Kit, size: ControlSize, glyph: bool, back: bool) -> Button {
    move_label(Button::new("Move Again"), k, size, glyph, None, back).help("Move the recording into its folder")
}

/// Move Again's room on the card just after its take moved from there: "Moved", with a check
/// where its folder was, at its width, muted on no fill (`State::moved_held`). Not a button: a
/// second click on the spot lands on nothing, and it's hidden from VoiceOver, as the "Moved"
/// toast and focus on Play already say it. As it goes, it fades in 0.12 s and its room folds in
/// [`CLOSES`](crate::state::CLOSES), and what's to its right slides over.
pub fn moved(k: &Kit, size: ControlSize) -> El {
    let px = if size == ControlSize::Small { 12.0 } else { 16.0 };
    // Ghost, which sets its words as Move Again's are, so it's as wide; muted, as what was done.
    let (words, glyph) = (k.c.text_muted, k.c.icon_muted);
    Button::new("Moved")
        .variant(ButtonVariant::Ghost)
        .control_size(size)
        .label_with(move |font, _| {
            let done = row().justify_center().center_y().gap(6.0).child(rune::icon(&CHECK, px).color(glyph)).child(text("Moved").font(font).color(words));
            row().min_w(move_label_width(font, true)).justify_center().center_y().child(done)
        })
        .build(k)
        // It keeps Move Again's key, so the hover that was Move Again's under a resting pointer
        // is its now: no overlay for it, or for a press, as it isn't a button. Its fill, clear
        // as it is at rest, still follows the hover, so Rune keeps the hover's track and lets
        // it go with the pointer, and no stale hover is left on it.
        .hover(rune::Color::TRANSPARENT)
        .press(rune::Color::TRANSPARENT)
        .hover_fill(rune::Color::TRANSPARENT)
        .inert()
        .a11y_hidden()
        // Faded in 0.12 s, ahead of the fold, as the Library's strips are: the fold's clip never
        // cuts through "Moved" while it's still drawn plain.
        .transition(rune::Transition::opacity().hold_layout())
        .transition_motion(rune::tok::motion::SETTLE, rune::Curve::tween(0.12, rune::Easing::EASE_OUT))
}

/// How wide Move Again's and Moving…'s insides are, in `font`: the wider of the two, so the one
/// that takes the other's place as the move starts and ends is as wide, and nothing beside it
/// moves. `glyph`: with the card's folder, which Moving…'s spinner stands in for.
pub fn move_label_width(font: rune::TextStyle, glyph: bool) -> f32 {
    let spun = if font.size < 13.0 { 12.0 } else { 16.0 } + 6.0;
    let words = |s: &str| rune::text::measure(s, &[], font, None).0;
    (words("Move Again") + if glyph { spun } else { 0.0 }).max(spun + words("Moving…"))
}

/// `e`, landing what changes in it at once in a commit that animates for a toast that came by
/// itself (`State::toast_came`): the toast moves, and the room its page makes for it, as a click
/// would have them, but a line, row or panel the same news changed doesn't draw its old words
/// fading out under its new ones fading in. It says the new, as the engine's news always has.
pub fn lands(s: &State, e: El) -> El {
    if s.toast_came { e.instant_changes() } else { e }
}

/// How long a move takes before Moving… starts to take Move Again's place.
pub const MOVING_SHOWS: f64 = 0.4;
/// Move Again giving way to Moving… once a move has taken 0.4 s: one out, then the other in, so
/// the two words never draw over each other.
const GIVES_WAY: &[rune::Beat] = &[rune::Beat::new(0.0), rune::Beat::new(0.4), rune::Beat::new(0.5).opacity(0.0)];
const TAKES_OVER: &[rune::Beat] = &[rune::Beat::new(0.0).opacity(0.0), rune::Beat::new(0.5).opacity(0.0), rune::Beat::new(0.6)];
/// When the hand-over has ended, from the move's start: TAKES_OVER's last beat, and a frame or
/// two's grace for a button built just after the press.
const HANDED: f64 = 0.7;

/// `b`'s insides as Move Again (its folder first, where `glyph`) or Moving… (its spinner first),
/// on the middle of the width both take ([`move_label_width`]). Pending (`Some`, with how long the
/// move has taken), Move Again stays drawn, whole, for 0.4 s, then gives way to Moving…: both
/// start as the move does, in a room whose changes land at once rather than fading.
/// One first built after the hand-over would have ended (a toast raised, or a page opened, as
/// the move goes) says Moving… at once, Move Again kept unseen for the height and width. A move
/// that answers with the button still there hands back the same way (`back`): Moving… out where
/// it stands, then Move Again in.
fn move_label(b: Button, k: &Kit, size: ControlSize, glyph: bool, pending: Option<f64>, back: bool) -> Button {
    let px = if size == ControlSize::Small { 12.0 } else { 16.0 };
    let muted = k.c.icon_muted;
    b.variant(ButtonVariant::Neutral).control_size(size).label_with(move |font, ink| {
        // The folder in the ink, as the kit draws a button's icon.
        let folder = glyph.then(|| rune::icon(&MOVE_IN, px).color(ink));
        let again = row().justify_center().center_y().gap(6.0).children(folder).child(text("Move Again").font(font).color(ink));
        // Keyed as one, so the room a move leaves is the room Move Again comes back into.
        let room = row().key("moving").min_w(move_label_width(font, glyph)).justify_center().center_y();
        let ease = |t| rune::Curve::tween(t, rune::Easing::EASE_OUT);
        // Keyed apart from the Move Again Moving… holds, so it's new as the move answers, and comes
        // in once Moving… has gone. A move that answered before Moving… was drawn swaps it for the
        // one it held, whole, at once, as nothing changes; built otherwise, it shows as its button
        // does.
        let Some(since) = pending else {
            let again = again.key("back");
            return match back {
                // Its own, in a card or page landing the rest of what the answer changed (`lands`).
                true => room.animated_changes().child(again.transition(rune::Transition::opacity()).transition_motion(ease(0.12), ease(0.08)).enter_delay(0.08)),
                false => room.instant_changes().child(again),
            };
        };
        let moving = row()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .justify_center()
            .center_y()
            .gap(6.0)
            .child(spinner(px, muted))
            .child(text("Moving…").font(font).color(ink))
            .key("spun");
        // Keyed, so the one still drawn when the hand-over has ended keeps its spinner turning
        // as it drops the beats it rests on. As the move answers, both go in the time Move Again
        // waits to come back.
        let gone = |e: El| e.transition(rune::Transition::opacity()).transition_motion(rune::tok::motion::SETTLE, ease(0.08));
        let (again, moving) = (gone(again), gone(moving));
        let (again, moving) = match since < HANDED {
            true => (again.sequence(rune::Sequence::new(GIVES_WAY)), moving.sequence(rune::Sequence::new(TAKES_OVER))),
            false => (again.opacity(0.0), moving),
        };
        room.transition(rune::Transition::none()).instant_changes().child(again.key("again")).child(moving)
    })
}

/// Files a button acts on, each named in full, for VoiceOver: "Shows “A”, “B” and “C” in
/// Finder…". One alone, "Shows “A” in Finder…", its own words for it. Files in more than one
/// folder each say which, as the words over them do: "Shows “A” in ~/Music/Medio and “B” in
/// ~/Movies/Medio, in Finder…".
pub(crate) fn every_file(files: &[std::path::PathBuf], verb: &str, rest: &str) -> String {
    let folders = files.iter().map(|p| p.parent()).collect::<std::collections::HashSet<_>>().len() > 1;
    let names: Vec<String> = files.iter().map(|p| {
        let name = format!("“{}”", crate::format::one_line(&p.file_name().unwrap_or_default().to_string_lossy()));
        match p.parent() {
            Some(dir) if folders => format!("{name} in {}", crate::format::tilde(dir)),
            _ => name,
        }
    }).collect();
    let all = match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    };
    let rest = if files.len() == 1 { rest.replace("their", "its") } else { rest.to_owned() };
    match folders {
        true => format!("{verb} {all}, {rest}"),
        false => format!("{verb} {all} {rest}"),
    }
}

/// What Show in Finder's tooltip says of `files`: the one by name, or several with their names
/// under it (`list`), one to a line.
pub(crate) fn reveal_help(files: &[std::path::PathBuf], list: Option<&str>) -> String {
    match (files, list) {
        ([one], _) => format!("Show “{}” in Finder", crate::format::one_line(&one.file_name().unwrap_or_default().to_string_lossy())),
        (_, Some(list)) => format!("Show the files in Finder, selected\n{list}"),
        (_, None) => "Show the files in Finder, selected".to_owned(),
    }
}

/// Shows `files` in Finder, every one selected: a window for each folder they're in, as
/// NSWorkspace does with several at once. One by one, each would take the last one's place, and
/// a folder of them would end with only its last selected. Each file's URL is made from its path,
/// with no look at the disk on the UI thread. A demo's files aren't there: it asks for each, as
/// one alone is asked for, which a headless run only records.
pub fn reveal_all(s: &State, tx: &mut rune::Tx, files: &[std::path::PathBuf]) {
    #[cfg(target_os = "macos")]
    if let (false, 2.., Some(paths)) = (s.demo, files.len(), files.iter().map(|f| f.to_str()).collect::<Option<Vec<&str>>>()) {
        use objc2::{class, msg_send, runtime::AnyObject};
        use objc2_foundation::{NSArray, NSString, NSURL};
        let urls: Vec<_> = paths.into_iter().map(|p| NSURL::fileURLWithPath_isDirectory(&NSString::from_str(p), false)).collect();
        let urls = NSArray::from_retained_slice(&urls);
        let workspace: *mut AnyObject = unsafe { msg_send![class!(NSWorkspace), sharedWorkspace] };
        let _: () = unsafe { msg_send![workspace, activateFileViewerSelectingURLs: &*urls] };
        return;
    }
    for f in files {
        let _ = tx.reveal_path(f);
    }
}

/// The Mac's activity indicator, as NSProgressIndicator's spinning style draws it: twelve
/// round-ended spokes, the brightest stepping clockwise once around a second with the rest
/// trailing. Every one on screen shares the wall clock, so they turn together; under Reduce
/// Motion each holds one pose.
pub fn spinner(size: f32, ink: Color) -> El {
    static STOPS: std::sync::OnceLock<&'static [(f32, f32)]> = std::sync::OnceLock::new();
    // A spoke holds each level for a twelfth of the loop, then steps: a tick, not a fade.
    let stops = *STOPS.get_or_init(|| {
        let n = SPOKES as f32;
        let steps: Vec<(f32, f32)> = (0..SPOKES).flat_map(|i| [(i as f32 / n, spoke_level(i)), ((i + 1) as f32 / n - 0.0005, spoke_level(i))]).collect();
        Box::leak(steps.into_boxed_slice())
    });
    let (w, len) = ((size * 0.125).max(1.4), size * 0.29);
    let mid = size / 2.0 - len / 2.0;
    let mut e = el().role("progressbar").label("Working").size(size, size).pixel_snap(false);
    for j in 0..SPOKES {
        let at = j as f32 / SPOKES as f32;
        let turn = at * std::f32::consts::TAU;
        let (x, y) = (size / 2.0 + mid * turn.sin(), size / 2.0 - mid * turn.cos());
        let still = spoke_level((SPOKES - j) % SPOKES);
        let spoke = el().absolute(x - w / 2.0, y - len / 2.0).size(w, len).radius(w / 2.0).fill(ink).rotate(turn).a11y_hidden();
        e = e.child(spoke.cycle(rune::Cycle { period: 1.0, phase: at, stops, still, fps: 24.0 }));
    }
    e
}

/// Where a notice sits: centred on the page, along its bottom edge, or over the Record page's
/// scope (never its button).
pub enum NoticeAt {
    Bottom { center: f32 },
    Top { center: f32, top: f32 },
}

pub const NOTICE_W: f32 = 360.0;
/// A toast's width where its buttons, with Details, don't fit one row at `NOTICE_W`.
const NOTICE_WIDE: f32 = 384.0;
/// The most a toast widens to keep its buttons on one row: three of them, as a folder's look
/// kept out both ways has (Open System Settings, Show in Finder, Try Again). Past it they wrap.
/// It fits the page beside the widest sidebar at the smallest window.
const NOTICE_WIDEST: f32 = 448.0;

/// How wide every page's column runs: Record's cards, the Library's rows and a recording's page
/// share one edge, so moving between them changes what's in the frame, not the frame.
pub const COLUMN: f32 = 880.0;

/// `words` broken as CSS's `text-wrap: balance` breaks them: at the narrowest width that keeps
/// the lines `width` gives, so a two-line note doesn't end on a word or two under a full line.
/// Two sentences that each fit a line take a line each, rather than a clause split for a few
/// points of balance. In words of more than one sentence, a name in quotes that fits a line isn't
/// split, even where keeping it whole costs them a line, as each sentence then starts one; in one
/// sentence it costs none, as a first line short of the rest reads worse than a name across two.
/// In three lines or more, a first sentence that fits a line takes one, the rest balanced under
/// it. The breaks are written in, for a text whose box this can't narrow (the kit's toast); any
/// that wouldn't come out the same as the layout's own are left to it.
pub fn balanced(words: &str, style: TextStyle, width: f32) -> String {
    let height = |w: Option<f32>| rune::text::measure(words, &[], style, w).1;
    let wide = |line: &str| rune::text::measure(line, &[], style, None).0;
    let one = height(None);
    let tall = height(Some(width));
    if words.contains('\n') || tall <= one + 0.5 {
        return words.to_owned();
    }
    // Where filling the lines word by word would break a name in quotes that fits a line, words
    // of more than one sentence take the lines they fill with it whole: one more, and every break
    // below keeps to it.
    let sentences = [". ", "? ", "! "].iter().any(|end| words.contains(end));
    let kept = filled(words, style, width, true);
    let tall = match sentences && kept.lines().count() > filled(words, style, width, false).lines().count() {
        true => tall.max(rune::text::measure(&kept, &[], style, Some(width)).1),
        false => tall,
    };
    // Two lines that are whole sentences, each fitting: broken between them, where the shorter is
    // at least half the longer, so neither is left a stub; of more than one such break, the most
    // even.
    if tall <= 2.0 * one + 0.5 {
        let ends: Vec<usize> = words.match_indices(". ").chain(words.match_indices("? ")).chain(words.match_indices("! ")).map(|(i, _)| i + 1).collect();
        let even = ends.iter().filter_map(|&end| {
            let (first, second) = (&words[..end], words[end..].trim_start());
            let (a, b) = (wide(first), wide(second));
            let broken = format!("{first}\n{second}");
            (a <= width && b <= width && a.min(b) * 2.0 >= a.max(b) && (rune::text::measure(&broken, &[], style, Some(width)).1 - tall).abs() <= 0.5).then_some((a.max(b), broken))
        });
        if let Some((_, broken)) = even.min_by(|x, y| x.0.total_cmp(&y.0)) {
            return broken;
        }
    }
    // Three lines or more: a sentence starts a line, so no line ends on the first word of the
    // next ("…open. Open / one…"), where that adds no line. Of the sentence ends in turn, the
    // first that does: the words before it balanced above, those after it below. A first
    // sentence that fits a line takes it; one that doesn't takes two ("…recording, / and the
    // file may not play."), and a long name after it then breaks once, not twice.
    if tall > 2.0 * one + 0.5 {
        let mut ends: Vec<usize> = words.match_indices(". ").chain(words.match_indices("? ")).chain(words.match_indices("! ")).map(|(i, _)| i + 1).collect();
        ends.sort_unstable();
        for end in ends {
            let broken = format!("{}\n{}", balanced(&words[..end], style, width), balanced(words[end..].trim_start(), style, width));
            if rune::text::measure(&broken, &[], style, Some(width)).1 <= tall + 0.5 {
                return broken;
            }
        }
    }
    let (mut lo, mut hi) = (width / 2.0, width);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.0;
        if height(Some(mid)) <= tall + 0.5 { hi = mid } else { lo = mid }
    }
    // A " · " between two words keeps them on one line: no line ends or starts with the dot. So
    // does a sentence's first word and the next, so no line ends on it ("…from it. Medio / tries…")
    // where the first sentence was too long for a line of its own; a name in quotes after it is
    // held whole below instead.
    let ends = |word: &str| word.trim_end_matches(['”', ')']).ends_with(['.', '?', '!']);
    let mut tokens: Vec<String> = Vec::new();
    let mut glued = false;
    for word in words.split(' ') {
        let opens = tokens.last().is_some_and(|last| ends(last));
        match tokens.last_mut() {
            Some(last) if word == "·" => { last.push_str(" ·"); glued = true; }
            Some(last) if glued && !word.starts_with('“') => { last.push(' '); last.push_str(word); glued = ends(word); }
            _ => { tokens.push(word.to_owned()); glued = opens; }
        }
    }
    // A name in quotes is one, while it fits a line: from the word that opens it to the one that
    // closes it. One longer than a line breaks as words do.
    let mut held: Vec<String> = Vec::new();
    let mut open: Option<Vec<String>> = None;
    for token in tokens {
        match open.as_mut() {
            Some(name) => {
                let closes = token.contains('”');
                name.push(token);
                if closes {
                    let name = open.take().unwrap_or_default();
                    let whole = name.join(" ");
                    if wide(&whole) <= width { held.push(whole) } else { held.extend(name) }
                }
            }
            None if token.starts_with('“') && !token.contains('”') => open = Some(vec![token]),
            None => held.push(token),
        }
    }
    held.extend(open.unwrap_or_default());
    let tokens = held;
    let group = |most: f32| {
        let fits = |line: &str| rune::text::measure(line, &[], style, None).0 <= most;
        let mut lines: Vec<String> = Vec::new();
        for word in &tokens {
            match lines.last_mut() {
                Some(line) if fits(&format!("{line} {word}")) => { line.push(' '); line.push_str(word); }
                _ => lines.push(word.to_owned()),
            }
        }
        lines.join("\n")
    };
    // Each line is measured whole, which can come out a fraction over the width it wrapped in,
    // and breaks only at spaces where the layout may break after a "/" too: where that makes a
    // line more, it's grouped again a little wider, up to `width`, before the words are left to
    // the layout's own breaks.
    let keeps = |broken: &str| (rune::text::measure(broken, &[], style, Some(width)).1 - tall).abs() <= 0.5;
    for slack in [0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0] {
        let broken = group((hi + slack).min(width));
        if keeps(&broken) {
            return broken;
        }
    }
    // A name kept whole can want more than that: the narrowest width that keeps the lines.
    let lines = group(width).lines().count();
    let (mut lo, mut most) = (hi, width);
    for _ in 0..12 {
        let mid = (lo + most) / 2.0;
        if group(mid).lines().count() <= lines { most = mid } else { lo = mid }
    }
    for slack in [0.0, 0.5, 1.0, 2.0, 4.0] {
        let broken = group((most + slack).min(width));
        if keeps(&broken) {
            return broken;
        }
    }
    words.to_owned()
}

/// `words` filled into lines of `width` a word at a time, as the layout wraps them; `whole`: a
/// name in quotes that fits a line is put on one whole, as one word.
fn filled(words: &str, style: TextStyle, width: f32, whole: bool) -> String {
    let wide = |line: &str| rune::text::measure(line, &[], style, None).0;
    let mut tokens: Vec<String> = Vec::new();
    let mut name: Vec<&str> = Vec::new();
    for word in words.split(' ') {
        if name.is_empty() && !(whole && word.starts_with('“') && !word.contains('”')) {
            tokens.push(word.to_owned());
            continue;
        }
        name.push(word);
        if word.contains('”') {
            let joined = name.join(" ");
            match wide(&joined) <= width {
                true => tokens.push(joined),
                false => tokens.extend(name.iter().map(|w| w.to_string())),
            }
            name.clear();
        }
    }
    tokens.extend(name.iter().map(|w| w.to_string()));
    let mut lines: Vec<String> = Vec::new();
    for token in tokens {
        match lines.last_mut() {
            Some(line) if wide(&format!("{line} {token}")) <= width => { line.push(' '); line.push_str(&token); }
            _ => lines.push(token),
        }
    }
    lines.join("\n")
}

/// The index's Retry. While the write it starts is out it reads "Retrying…", inert but still
/// focusable, so focus stays on it, its label a little faded, as a disabled control's is, but
/// kept readable, as it's what says the write is out; it keeps the room "Retrying…" needs either way, so
/// nothing beside it moves, as Copy Details keeps the room "Copied" needs. `said`: its answer
/// is announced (the toast's Retry passes false, as the toast's own words say it).
pub fn retry(s: &State, k: &Kit, variant: ButtonVariant, size: ControlSize, said: bool) -> El {
    let pending = s.retrying.is_some();
    let shown = |on: bool| if on { 1.0 } else { 0.0 };
    let b = Button::new("Retry").variant(variant).control_size(size).help(if pending { "Writing the Library again…" } else { "Write the Library again" }).label_with(move |style, color| {
        el().child(text("Retrying…").font(style).color(color.alpha(0.72)).opacity(shown(pending)))
            .child(row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).justify_center().center_y().child(text("Retry").font(style).color(color).opacity(shown(!pending))))
    });
    if pending { b.build(k).label("Retrying…").aria_disabled(true) } else { b.on_press(move |s: &mut State| s.retry_index(said)).build(k).label("Retry") }
}

/// A toast's words opened or closed from one line: its buttons move between its title's line and
/// a row of their own, so the one focused (Details, as a rule) is focused again where it lands,
/// with its ring if it had it, rather than focus falling back to the page, onto Stop Recording.
/// On the words' own scroll room, which goes as they close, to Details, which closed them.
pub fn keep_notice_focus(tx: &mut rune::Tx) {
    if tx.focus_within("notice") && let Some(key) = tx.focused().map(str::to_owned) {
        let ring = tx.focus_visible();
        tx.focus_when_shown(if key == "description-room" { "notice-details".to_owned() } else { key }, ring);
    }
}

/// How wide a notice's words wrap in a toast `w` wide: its 12 pt padding each side, the icon and
/// its gap, and the close box and its gap (the quit's notice has none).
fn notice_measure(n: &Notice, w: f32) -> f32 {
    w - 24.0 - 28.0 - if n.action == Some(NoticeAction::CancelQuit) { 0.0 } else { 32.0 }
}

/// How tall a notice's words stand in its toast, `w` wide, balanced as they're shown.
fn notice_words(n: &Notice, l: &Look, w: f32) -> f32 {
    let ui = l.float.ty.ui;
    rune::text::measure(&balanced(&n.detail, ui, notice_measure(n, w)), &[], ui, Some(notice_measure(n, w))).1
}

/// How wide a notice's toast is: `NOTICE_W`, or `NOTICE_WIDE` where its buttons and Details
/// wouldn't fit one row in that (Open System Settings, Try Again and Details), so Details never
/// stands alone under them; where they don't in that either, as wide as they take, up to
/// `NOTICE_WIDEST`, so no button stands alone under the rest. Worked out from their labels,
/// and with Details wherever the toast may show it, so it's as wide in every form and never
/// changes as its words open.
fn notice_w(s: &State, n: &Notice, l: &Look) -> f32 {
    let widths = button_widths(s, n, l, !n.named);
    // Their row, 8 pt apart, and the toast's padding and the icon's column (`button_rows`).
    let row = widths.iter().sum::<f32>() + 8.0 * widths.len().saturating_sub(1) as f32 + 24.0 + 28.0;
    match (button_rows(&widths, NOTICE_W), button_rows(&widths, NOTICE_WIDE)) {
        (1, _) => NOTICE_W,
        (_, 1) => NOTICE_WIDE,
        _ => ((row / 8.0).ceil() * 8.0).min(NOTICE_WIDEST),
    }
}

/// How wide a notice's buttons are, worked out from their labels, in the order [`notices`] lays
/// them out; with Details last, where `details`.
fn button_widths(s: &State, n: &Notice, l: &Look, details: bool) -> Vec<f32> {
    let k = &l.float;
    let pad = k.metrics.button.unwrap_or_else(|| rune_kit::ButtonMetrics::kit(k)).get(ControlSize::Regular).padding_x;
    let w = |label: &str| rune::text::measure(label, &[], k.ty.ui_medium, None).0.ceil() + 2.0 * pad;
    // Move Again as wide as Moving…, which takes its place as it goes.
    let again = move_label_width(k.ty.ui_medium, false).ceil() + 2.0 * pad;
    notice_buttons(s, n).iter().map(|&(key, label)| if key == "notice-move" { again } else { w(label) }).chain(details.then(|| w(DETAILS))).collect()
}

/// Where buttons this wide wrap in a toast `w` wide, the narrowest their row can be and still
/// take as few rows, each as many buttons as the next or one fewer: so the last row isn't one
/// button under the rest (Details, under Open System Settings, Show in Finder and Try Again), nor
/// the first one over them. None where they take one row, or no width splits them so.
fn balanced_buttons(widths: &[f32], w: f32) -> Option<f32> {
    let rows = button_rows(widths, w);
    if rows < 2 {
        return None;
    }
    // Each run of them side by side is a width a row could be.
    let mut runs: Vec<f32> = (0..widths.len()).flat_map(|i| (i + 1..=widths.len()).map(move |j| widths[i..j].iter().sum::<f32>() + 8.0 * (j - i - 1) as f32)).collect();
    runs.sort_by(f32::total_cmp);
    runs.into_iter().filter(|&run| run <= w - 24.0 - 28.0).find(|&run| {
        let counts = button_runs(widths, run + 24.0 + 28.0);
        counts.len() == rows && counts.iter().max().zip(counts.iter().min()).is_some_and(|(most, least)| most - least <= 1)
    })
}

/// How a toast is laid out: in full; bare, its title and buttons, its words in its tooltip; or
/// in one line, its buttons beside its title, where even bare it would cover what it shouldn't.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Full,
    Bare,
    Line,
}

/// Whether a take's file isn't where the Library has it: its toast offers Locate…, not a Show in
/// Finder that can only fail. One Medio can't read is still in its place, which Finder shows.
pub(crate) fn away(s: &State, id: &str) -> bool {
    s.library.iter().any(|r| r.id == id && r.gone.is_some_and(|g| !g.there()))
}

/// Whether take `id`'s file is in its place but macOS doesn't let Medio open it there: its
/// toast's second button opens Files & Folders, as its page's first does, not Finder.
fn blocked(s: &State, id: &str) -> bool {
    s.library.iter().any(|r| r.id == id && r.gone == Some(crate::library::Gone::Blocked))
}

/// Whether any of the files a launch's word on its takes names is a take's that macOS keeps
/// Medio out of: its toast's first button opens Files & Folders, as one take's does.
fn files_blocked(s: &State, files: &[std::path::PathBuf]) -> bool {
    s.library.iter().any(|r| files.contains(&r.path) && r.gone == Some(crate::library::Gone::Blocked))
}

/// The keys of a notice's buttons and their labels, as [`notices`] builds them: Retry by the
/// wider of its two.
pub(crate) fn notice_buttons(s: &State, n: &Notice) -> Vec<(&'static str, &'static str)> {
    if page_has(s, n) {
        return Vec::new();
    }
    const REVEAL: (&str, &str) = ("notice-reveal", "Show in Finder");
    const RESCAN: (&str, &str) = ("notice-rescan", "Try Again");
    const RETRY: (&str, &str) = ("notice-retry", "Retrying…");
    match &n.action {
        Some(NoticeAction::Take(id)) if away(s, id) => vec![("notice-open", "Open"), ("notice-locate", "Locate…")],
        Some(NoticeAction::Take(id)) if blocked(s, id) => vec![("notice-open", "Open"), ("notice-privacy", "Open System Settings")],
        Some(NoticeAction::Take(_)) => vec![("notice-open", "Open"), REVEAL],
        Some(NoticeAction::CancelQuit) => vec![("notice-cancel", "Cancel Quit")],
        Some(NoticeAction::Undo(_)) => vec![("notice-undo", "Undo")],
        Some(NoticeAction::Retry) if s.unindexed_reveal().is_some() => vec![RETRY, REVEAL],
        Some(NoticeAction::Retry) => vec![RETRY],
        Some(NoticeAction::Folder(kind)) => vec![("notice-folder", choose_folder(*kind))],
        Some(NoticeAction::Rescan(_, LookWay::Privacy)) => vec![("notice-privacy", "Open System Settings"), RESCAN],
        Some(NoticeAction::Rescan(_, LookWay::Reveal(_))) => vec![REVEAL, RESCAN],
        Some(NoticeAction::Rescan(_, LookWay::Both(_))) => vec![("notice-privacy", "Open System Settings"), REVEAL, RESCAN],
        Some(NoticeAction::Rescan(_, LookWay::Again)) => vec![RESCAN],
        Some(NoticeAction::Unsaved(Some(_))) => vec![("notice-quit", "Quit Anyway"), REVEAL],
        Some(NoticeAction::Unsaved(None)) => vec![("notice-quit", "Quit Anyway")],
        Some(NoticeAction::Relocate(_)) => vec![("notice-another", "Choose Another…")],
        Some(NoticeAction::Review(_)) => vec![("notice-review", "Review File…")],
        Some(NoticeAction::Recovered(files)) if files_blocked(s, files) => vec![("notice-privacy", "Open System Settings"), REVEAL],
        Some(NoticeAction::Reveal(_) | NoticeAction::Recovered(_)) => vec![REVEAL],
        Some(NoticeAction::MoveOut(_)) => vec![("notice-move", "Move Again"), REVEAL],
        None => Vec::new(),
    }
}

/// Whether a notice's words are open, its Details pressed: it shows them in full, wherever.
pub fn details_open(s: &State, n: &Notice) -> bool {
    s.notice_open.as_deref() == Some(n.title.as_str())
}

/// What an Undo waiting on an earlier put-back says beside it, where the take's name won't fit.
const UNDO_WAITS: &str = "Ready after the last Undo";

/// A toast's Details: the one word open or closed, so it's as wide either way and stays under the
/// pointer, held pressed while its words are open, as a toggle is.
const DETAILS: &str = "Details";

/// How many rows buttons this wide take in a toast `w` wide, 8 pt apart, wrapping past the icon's
/// column.
fn button_rows(widths: &[f32], w: f32) -> usize {
    button_runs(widths, w).len()
}

/// How many buttons each of those rows has.
fn button_runs(widths: &[f32], w: f32) -> Vec<usize> {
    let room = w - 24.0 - 28.0;
    let (mut runs, mut x) = (Vec::new(), 0.0);
    for &w in widths {
        match runs.last_mut() {
            Some(run) if x + 8.0 + w <= room => {
                *run += 1;
                x += 8.0 + w;
            }
            _ => {
                runs.push(1);
                x = w;
            }
        }
    }
    runs
}

/// A notice's height in full and bare, and in one line where its buttons fit beside its title.
/// Worked out rather than read from the toast as built, so the form chosen by them never moves
/// them. The buttons' sizes are read, as they're the same in every form; before they're
/// measured, their labels' widths and the kit's padding stand in. Bare or in one line, a toast
/// has Details too, which shows its words: one with no buttons of its own has only Details then.
/// `open`: as it is with its words opened with Details, the same in all three.
fn notice_heights(s: &State, n: &Notice, l: &Look, cx: &Cx<State>, open: bool) -> (f32, f32, Option<f32>) {
    let k = &l.float;
    let w = notice_w(s, n, l);
    let keys = notice_buttons(s, n);
    let sizes: Vec<[f32; 2]> = keys.iter().map(|(key, _)| cx.layout_with(key, |r| [r[2], r[3]]).unwrap_or([96.0, 24.0])).collect();
    // As tall as its buttons, Details among them, which are the kit's regular size.
    let tall = sizes.iter().map(|b| b[1]).reduce(f32::max).unwrap_or(24.0);
    let pad = k.metrics.button.unwrap_or_else(|| rune_kit::ButtonMetrics::kit(k)).get(ControlSize::Regular).padding_x;
    let details_w = rune::text::measure(DETAILS, &[], k.ty.ui_medium, None).0.ceil() + 2.0 * pad;
    // One that only names its take has no Details: the name follows its title.
    let details = (!n.named).then_some(details_w);
    let buttons = |details: Option<f32>| {
        let rows = button_rows(&sizes.iter().map(|b| b[0]).chain(details).collect::<Vec<_>>(), w);
        if rows == 0 { 0.0 } else { 12.0 + rows as f32 * tall + (rows - 1) as f32 * 8.0 }
    };
    let words = 24.0 + 20.0 + 4.0 + notice_words(n, l, w);
    if open {
        let full = words + buttons(details);
        return (full, full, None);
    }
    let full = words + buttons(None);
    let bare = 24.0 + 20.0 + buttons(details);
    // Beside the title: the icon and its gap, the close box and its gap, 12 pt before the
    // buttons and 8 between them, Details last; or a name, in at least the room Details takes.
    let title = rune::text::measure(&n.title, &[], TextStyle { line_height: 20.0, ..k.ty.ui_medium }, None).0;
    let wide = title + 12.0 + sizes.iter().map(|b| b[0]).sum::<f32>() + details_w + 8.0 * keys.len() as f32;
    let fits = wide <= notice_measure(n, w);
    // An Undo waiting on an earlier put-back keeps its row, to say so beside the button: one
    // line has no room for it.
    let waits = matches!(n.action, Some(NoticeAction::Undo(_))) && s.restoring.is_some();
    (full, bare, (fits && !waits).then(|| 24.0 + tall.max(20.0)))
}

/// A toast's height in full, in the least it takes without going to one line (the same when it
/// can't go bare), and bare with its words opened, for a take's page to make room for.
pub fn toast_heights(s: &State, n: &Notice, l: &Look, cx: &Cx<State>) -> (f32, f32, f32) {
    let (full, bare, _) = notice_heights(s, n, l, cx, false);
    (full, bare, notice_heights(s, n, l, cx, true).0)
}

/// How long what a toast changing form in place leaves fades out, its frame holding meanwhile.
/// The toast on Record's page at rest fades out over it too, before its room springs back.
pub(crate) const SWAP_OUT: f32 = 0.08;
/// When what it gains starts to fade in: once its frame, which springs over 0.28 s after
/// `SWAP_OUT`, is within its 12 pt padding of its new size, so nothing it holds is cut.
const SWAP_IN: f32 = SWAP_OUT + 0.2;
/// How long a toast coming to Record's page at rest waits to fade in: the room it takes there
/// springs first, and by then the card over it has risen clear of its frame.
const ROOM_FIRST: f32 = 0.12;

/// The toast: the kit's, made here so its buttons can carry tooltips and Retry its pending
/// state, and so it can take a smaller [`Form`] where in full it would cover what it shouldn't.
/// Short of full it has Details, and `open`, its words show all the same, its buttons where
/// they were; `cut`, in that many points, scrolling.
#[allow(clippy::too_many_arguments)]
fn notices(s: &State, l: &Look, at: NoticeAt, n: &Notice, shown: Shown, form: Form, open: bool, cut: Option<f32>) -> El {
    let open = open && form != Form::Full;
    let bare = form != Form::Full && !open;
    let line = form == Form::Line && !open;
    let k = &l.float;
    let c = &k.c;
    let w = notice_w(s, n, l);
    // Changing its form in place, as its page changes or its words open, it swaps whole rather
    // than crossfading in place: what goes fades out over `SWAP_OUT` where it stands, as the
    // frame holds; then the frame springs to its new size, and what comes fades in once the frame
    // is within its padding of it (`SWAP_IN`). Its glyph, title and close box stay. What it holds
    // is clipped to its frame, so neither version ever draws past it, but inside its edge and
    // shadow, which the clip would cut away with them (`notice-body`). A new notice in its place
    // takes it at once, its frame springing straight to its size, but for what it says: its
    // glyph, title, words and buttons come in as the last one's are out, so the two notices are
    // never drawn over each other, and its edge changes on the frame's spring. All are keyed by
    // its title (`head:`, `icon:`, `said:`), so they go and come together; one that says
    // something new under the same title changes its words in place. Reduce Motion
    // lands the frame, and changes the lot at once. Onto Record's page or off it, it's a new toast
    // where it stands, which fades in whole, nothing in it held back.
    // Its words for its take's own page and for others (`Notice::follow`) are two versions too.
    // Where its new form is as tall, nothing waits on the frame: what comes fades in as soon as
    // what goes is out.
    let here = n.paged_words.as_ref().is_some_and(|p| matches!(&s.screen, Screen::Detail(d) if *d == p.id));
    let shape = (form as u8) << 4 | (open as u8) << 3 | (page_has(s, n) as u8) << 2 | (cut.is_some() as u8) << 1 | here as u8;
    let has_details = form != Form::Full && !n.named;
    let regular = k.metrics.button.unwrap_or_else(|| rune_kit::ButtonMetrics::kit(k)).get(ControlSize::Regular).height;
    let widths = button_widths(s, n, l, has_details);
    // Its height in this form, worked out as `notice_heights` has it.
    let tall = {
        let rows = button_rows(&widths, w);
        let buttons = if rows == 0 { 0.0 } else { 12.0 + rows as f32 * regular + (rows - 1) as f32 * 8.0 };
        match () {
            _ if line => 24.0 + if widths.is_empty() { 20.0 } else { regular.max(20.0) },
            _ if bare => 24.0 + 20.0 + buttons,
            _ => 24.0 + 20.0 + 4.0 + cut.filter(|_| open).unwrap_or_else(|| notice_words(n, l, w)) + buttons,
        }
    };
    // Its buttons' row, keyed by which they are.
    let names: Vec<&str> = notice_buttons(s, n).iter().map(|(key, _)| key.trim_start_matches("notice-")).chain(has_details.then_some("details")).collect();
    let row_key = format!("actions-{}", names.join("-"));
    // The view may be built more than once a frame: what it swaps from is as the last frame had it,
    // and a new toast's first frame, built again in another form, is still its first.
    // A new row of buttons waits to fade in with the rest of what it gains: until it does, it's
    // kept from VoiceOver and input, which would offer or press buttons not yet seen. Focus handed
    // to one lands as it shows (`State::focus_toast`).
    // On Record's page at rest it waits for its room to spring before it fades in (`ROOM_FIRST`).
    let rests = s.screen == Screen::Record && s.scope.under_toast.get();
    let first = if l.calm || s.clock < s.entered_record + 0.5 { 0.0 } else { ROOM_FIRST };
    let (swapping, moves, hidden) = {
        let mut last = s.scope.toast_shape.borrow_mut();
        let record = s.screen == Screen::Record;
        let new = (f64::NEG_INFINITY, tall, s.clock);
        let (since, from, born) = match last.as_ref() {
            Some(t) if t.record != record => new,
            Some(t) if t.title == n.title && t.shape == shape => (t.since, t.from, t.born),
            Some(t) if t.title == n.title && t.born == s.clock => (f64::NEG_INFINITY, tall, t.born),
            Some(t) if t.title == n.title => (s.clock, if t.since == s.clock { t.from } else { t.tall }, t.born),
            Some(_) => (s.clock, tall, f64::NEG_INFINITY),
            None => new,
        };
        let (swapping, moves) = (since == s.clock && !l.calm, (from - tall).abs() > 2.0);
        let wait = f64::from(if moves { SWAP_IN } else { SWAP_OUT });
        let (before, ready) = match last.as_ref() {
            Some(t) if swapping && t.since == s.clock => (t.before.clone(), s.clock + wait),
            Some(t) if swapping => (t.keys.clone(), s.clock + wait),
            None if swapping => (String::new(), s.clock + wait),
            Some(t) if t.since == since => (t.before.clone(), t.ready),
            _ => (String::new(), f64::NEG_INFINITY),
        };
        // A new one waiting for its room is unseen whole, its buttons with it: kept from input
        // until it fades in, as a new row of them is. One that takes its place meanwhile waits
        // as long, the toast it's in not yet shown.
        let shows = match last.as_ref() {
            _ if born == s.clock => if rests { s.clock + f64::from(first) } else { f64::NEG_INFINITY },
            Some(t) => t.shows,
            None => f64::NEG_INFINITY,
        };
        let hidden = s.clock < ready && row_key != before || s.clock < shows;
        let keys = row_key.clone();
        *last = Some(crate::state::ToastShape { title: n.title.clone(), shape, since, tall, from, record, born, keys, before, ready, shows, hidden });
        (swapping, moves, hidden)
    };
    let swap = |e: El| {
        if l.calm {
            return e.transition(rune::Transition::none());
        }
        let enter: rune::Anim = if swapping { rune::Curve::tween(0.12, rune::Easing::EASE_OUT).into() } else { rune::tok::motion::SETTLE.into() };
        let e = e.transition(rune::Transition::opacity()).transition_motion(enter, rune::Curve::tween(SWAP_OUT, rune::Easing::EASE_OUT));
        if swapping { e.enter_delay(if moves { SWAP_IN } else { SWAP_OUT }) } else { e }
    };
    // Whichever it is, closing it or acting on it closes that one only; closing the quit's
    // notice cancels the quit, so it never goes on with no way left to stop it. The index's
    // alert leaves its toast only: its strip in the Library stays until a write lands.
    let quit = n.action == Some(NoticeAction::CancelQuit);
    // Its words, if they're open, close with it, so the next it shows isn't open from the start.
    let close = move |s: &mut State| {
        s.notice_open = None;
        match shown {
            Shown::Alert => s.dismiss_alert(),
            Shown::Index => s.index_toast_hidden = true,
            Shown::Passing if quit => s.cancel_quit(),
            Shown::Passing => s.notice = None,
        }
    };
    let lead = match (&n.action, n.error) {
        // A failure looks like one: amber, as the Library's alert and Detail's notes are.
        (_, true) => rune::icon(&WARNING, 16.0).color(c.warning.icon),
        // Removed from the Library, nothing went to the Trash: the toolbar's minus, not its can.
        (Some(NoticeAction::Undo(removed)), _) => rune::icon(if *removed { &REMOVE } else { &TRASH }, 16.0).color(c.icon_base),
        // Still saving, putting back, looking, moving or renaming: it turns, rather than ticking
        // off what isn't done.
        (Some(NoticeAction::CancelQuit), _) => spinner(16.0, c.icon_muted),
        // A question waiting for the user's word: not done, nor failed.
        (Some(NoticeAction::Review(_)), _) => rune::icon(&QUESTION, 16.0).color(c.icon_base),
        (None, _) if [crate::state::PUTTING_BACK, crate::state::STILL_MOVING, crate::state::RENAMING, crate::state::STILL_RENAMING, crate::state::CHECKING_FILE].contains(&n.title.as_str()) || n.looking.is_some() => spinner(16.0, c.icon_muted),
        _ => rune::icon(&rune_kit::glyphs::CHECK, 16.0).color(c.icon_base),
    };
    // The first is the default (neutral), the rest ghost, in the toast's regular size.
    let button = |label: &str, primary: bool| Button::new(label.to_owned()).variant(if primary { ButtonVariant::Neutral } else { ButtonVariant::Ghost }).control_size(ControlSize::Regular);
    let actions: Vec<El> = match n.action.clone().filter(|_| !page_has(s, n)) {
        Some(NoticeAction::Take(id)) => {
            let (a, b) = (id.clone(), id);
            let open = button("Open", true).on_press_tx(move |s: &mut State, tx| { close(s); s.open_take(&a, tx); }).build(k).key("notice-open");
            let second = if away(s, &b) {
                button("Locate…", false).help("Choose where its file is now").on_press_tx(move |s: &mut State, tx| { close(s); s.locate(&b, tx); }).build(k).key("notice-locate")
            } else if blocked(s, &b) {
                button("Open System Settings", false).help("Open Privacy & Security › Files & Folders").on_press_tx(|_: &mut State, tx| { let _ = tx.open_url(crate::state::FILES_SETTINGS_URL); }).build(k).key("notice-privacy")
            } else {
                // The launch's word on one it couldn't open stays up as its Get Info is seen to,
                // until a check finds it opens (`Notice::remedy`) or it's dismissed.
                let remedy = n.remedy;
                button("Show in Finder", false)
                    .help(if remedy { "Show the file in Finder, for its Get Info" } else { "Show the recording in Finder" })
                    .on_press_tx(move |s: &mut State, tx| {
                        if !remedy {
                            s.close_toast(shown, tx);
                        }
                        s.reveal_take(&b, tx);
                    })
                    .build(k)
                    .key("notice-reveal")
            };
            vec![open, second]
        }
        Some(NoticeAction::CancelQuit) => vec![button("Cancel Quit", true).on_press_tx(move |s: &mut State, tx| s.close_toast(shown, tx)).build(k).key("notice-cancel")],
        // Ready once an earlier Undo's file is back: one put back at a time.
        Some(NoticeAction::Undo(_)) => {
            let waiting = s.restoring.as_ref().map(|t| format!("Ready when “{}” is back", t.take.title));
            let undo = button("Undo", true).disabled(waiting.is_some());
            let undo = match waiting { Some(w) => undo.help(w), None => undo };
            vec![undo.on_press_tx(|s: &mut State, tx| s.undo_trash(tx)).build(k).key("notice-undo")]
        }
        // Show in Finder names what it shows, the one take or the folder, as the strip's does.
        Some(NoticeAction::Retry) => std::iter::once(retry(s, k, ButtonVariant::Neutral, ControlSize::Regular, false).key("notice-retry"))
            .chain(s.unindexed_reveal().map(|(shown, help)| {
                button("Show in Finder", false)
                    .help(shown)
                    .on_press_tx(|s: &mut State, tx| s.reveal_unindexed(tx))
                    .build(k)
                    .key("notice-reveal")
                    .description(help)
            }))
            .collect(),
        Some(NoticeAction::Folder(kind)) => {
            let why = n.detail.clone();
            vec![button(choose_folder(kind), true).on_press(move |_: &mut State| crate::open_settings_at(kind, why.clone())).build(k).key("notice-folder")]
        }
        // Kept out by macOS's privacy settings: their pane first. By a file's own permissions:
        // those files in Finder, for their Get Info, after it where both did. Either way the
        // toast stays for the way back.
        Some(NoticeAction::Rescan(dir, way)) => {
            let again = button("Try Again", !way.out()).help("Look in the folder again").on_press_tx(move |s: &mut State, tx| { s.close_toast(shown, tx); s.rescan(dir.clone()); }).build(k).key("notice-rescan");
            let privacy = |lead: bool| button("Open System Settings", lead).help("Open Privacy & Security › Files & Folders").on_press_tx(|_: &mut State, tx| { let _ = tx.open_url(crate::state::FILES_SETTINGS_URL); }).build(k).key("notice-privacy");
            let reveal = |files: Vec<std::path::PathBuf>, lead: bool| {
                // Their names under it, one to a line, as the toast's tooltip has them: in reach
                // from the keyboard, where the toast's own tooltip isn't.
                let help = match (files.len(), &n.list) {
                    (1, _) => "Show the file in Finder, for its Get Info".to_owned(),
                    (_, Some(list)) => format!("Show the files in Finder, selected, for their Get Info\n{list}"),
                    (_, None) => "Show the files in Finder, selected, for their Get Info".to_owned(),
                };
                // For VoiceOver, every one in full, however many: the tooltip names the first few.
                let description = every_file(&files, "Shows", "in Finder, selected, for their Get Info");
                button("Show in Finder", lead).help(help).on_press_tx(move |s: &mut State, tx| reveal_all(s, tx, &files)).build(k).key("notice-reveal").description(description)
            };
            let firsts = match way {
                LookWay::Privacy => vec![privacy(true)],
                LookWay::Reveal(files) => vec![reveal(files, true)],
                LookWay::Both(files) => vec![privacy(true), reveal(files, false)],
                LookWay::Again => Vec::new(),
            };
            firsts.into_iter().chain(std::iter::once(again)).collect()
        }
        Some(NoticeAction::Unsaved(folder)) => std::iter::once(button("Quit Anyway", true).on_press_tx(move |s: &mut State, tx| { s.notice_open = None; s.quit_unsaved(tx); }).build(k).key("notice-quit"))
            .chain(folder.map(|dir| {
                let help = format!("Open {}", crate::format::tilde(&dir));
                button("Show in Finder", false).help(help.clone()).on_press_tx(move |_: &mut State, tx| { let _ = tx.open_path(&dir); }).build(k).key("notice-reveal").description(help)
            }))
            .collect(),
        Some(NoticeAction::Relocate(id)) => vec![button("Choose Another…", true).help("Choose the recording’s file again").on_press_tx(move |s: &mut State, tx| { close(s); s.locate_again(&id, tx); }).build(k).key("notice-another")],
        Some(NoticeAction::Review(id)) => vec![button("Review File…", true).help("Choose whether to use the file for the recording").on_press(move |s: &mut State| { close(s); s.review(&id); }).build(k).key("notice-review")],
        Some(NoticeAction::Reveal(at)) => vec![button("Show in Finder", true).help(format!("Show “{}” in Finder", crate::format::one_line(&at.file_name().unwrap_or_default().to_string_lossy()))).on_press_tx(move |s: &mut State, tx| { s.close_toast(shown, tx); let _ = tx.reveal_path(&at); }).build(k).key("notice-reveal")],
        // Every file shown, selected, in its own folder, so a take in Movies isn't lost behind one
        // in Music; the word on them stays up, as no Library row may find them later.
        Some(NoticeAction::Recovered(files)) => {
            // Their names under it, as for a folder look's files, and as the Library's strip has.
            let help = reveal_help(&files, n.list.as_deref());
            let description = every_file(&files, "Shows", "in Finder, selected");
            // Any that macOS keeps Medio out of: its pane first, as for one take.
            let shut = files_blocked(s, &files);
            let privacy = shut.then(|| button("Open System Settings", true).help("Open Privacy & Security › Files & Folders").on_press_tx(|_: &mut State, tx| { let _ = tx.open_url(crate::state::FILES_SETTINGS_URL); }).build(k).key("notice-privacy"));
            let reveal = button("Show in Finder", !shut).help(help).on_press_tx(move |s: &mut State, tx| reveal_all(s, tx, &files)).build(k).key("notice-reveal").description(description);
            privacy.into_iter().chain(std::iter::once(reveal)).collect()
        }
        // Show in Finder leaves it up: the move is still to do once the file's been seen.
        Some(NoticeAction::MoveOut(id)) => {
            let a = id.clone();
            // It stays up as the move goes, saying "Moving…" in Move Again's place, until what
            // the move found takes its place.
            let again = match s.is_moving(&a) {
                true => moving(k, ControlSize::Regular, false, s.moving_for(&a)).key("notice-move"),
                false => move_again(k, ControlSize::Regular, false, false).on_press(move |s: &mut State| s.move_out(&a)).build(k).key("notice-move"),
            };
            let reveal = button("Show in Finder", false).help("Show the recording in its temporary folder").on_press_tx(move |s: &mut State, tx| s.reveal_take(&id, tx)).build(k).key("notice-reveal");
            vec![again, reveal]
        }
        None => Vec::new(),
    };
    // Bare or in one line, Details shows the words the toast leaves out, in full; open, it hides
    // them again, as Esc does. Last, after what the toast offers to do. Its word stays and it's
    // held pressed while they're open (expanded, to VoiceOver), so it doesn't move.
    let title = n.title.clone();
    let details = has_details.then(|| {
        let details = button(DETAILS, false)
            .expanded(open)
            .help(if open { "Hide what happened (Esc)" } else { "Show what happened" })
            .on_press_tx(move |s: &mut State, tx| {
                s.toggle_notice_details(&title);
                keep_notice_focus(tx);
                // On a take's page the page makes room at once, and where even its least picture
                // leaves the transport under the words, it scrolls up just far enough to show it.
                // With File Info opened under it, on to the first row of facts, as File Info's own
                // press shows it, so none is left cut at the words' edge.
                if s.notice_open.is_some() && let Screen::Detail(id) = &s.screen {
                    tx.instant();
                    tx.scroll_into_view(if s.library.iter().any(|r| &r.id == id && r.gone.is_some()) { "detail-away" } else { "player-reveal" });
                    if s.facts_open {
                        tx.scroll_into_view("facts-first");
                    }
                }
            })
            .build(k)
            .key("notice-details");
        // Held open in dark, the pressed fill is a shade under a plain button's, so it reads as
        // less of a button rather than as on: it takes 12% white, the weight light's ink has.
        if open && l.dark { details.fill(k.alpha(srgb(0xff, 0xff, 0xff), 0.12)) } else { details }
    });
    // Each presses on Return as well as Space, as an alert's buttons do: Return on one is never
    // the page's Rename. Its tooltip sits above the toast's buttons, as the toast's own does:
    // under them is a running take's timer.
    // One that comes or goes as the buttons for another notice take their place does so at once,
    // as their row springs to its place, so the two sets are never drawn over each other.
    let actions: Vec<El> = actions.into_iter().chain(details).map(|b| b.press_on_return().help_above().transition(rune::Transition::none())).collect();
    // An Undo waiting on an earlier put-back says so beside it, not only in its tooltip: on its
    // row, in what the buttons leave of it. By the take it waits for where its name fits whole,
    // else as the Undo before; never a name cut short. Not in one line, beside the title.
    // VoiceOver hears it from the button.
    let pad = k.metrics.button.unwrap_or_else(|| rune_kit::ButtonMetrics::kit(k)).get(ControlSize::Regular).padding_x;
    let label_w = |label: &str| rune::text::measure(label, &[], k.ty.ui_medium, None).0.ceil() + 2.0 * pad + 8.0;
    let left = w - 24.0 - 28.0 - label_w("Undo") - if has_details { label_w(DETAILS) } else { 0.0 };
    let waiting = match (&n.action, &s.restoring) {
        (Some(NoticeAction::Undo(_)), Some(t)) if !line => {
            let named = format!("Ready when “{}” is back", crate::format::one_line(&t.take.title));
            let fits = |said: &str| rune::text::measure(said, &[], k.ty.ui, None).0 <= left;
            let said = if fits(&named) { Some(named) } else { fits(UNDO_WAITS).then(|| UNDO_WAITS.to_owned()) };
            said.map(|said| row().key("undo-waiting").transition(rune::Transition::none()).h(24.0).max_w(left).min_w(0.0).center_y().a11y_hidden().child(text(said).font(k.ty.ui).color(c.text_muted).truncate()))
        }
        _ => None,
    };
    // Wrapped, they're balanced across their rows; not with an Undo's word beside it.
    let balance = if waiting.is_some() { None } else { balanced_buttons(&widths, w) };
    let actions: Vec<El> = actions.into_iter().chain(waiting).collect();
    // The title in 20 pt lines; the words under it balanced, so no line ends on a lone word.
    // VoiceOver hears both from the toast, so they're left out of its tree here; all but the
    // words' scroll room, a Tab stop, which says them again as focus lands on it. A new notice's
    // title, and its glyph, come in with its words, as the last one's go (`swap`): keyed by it.
    let content = col()
        .key("content")
        .grow(1.0)
        .shrink()
        .gap(4.0)
        .instant_changes()
        .child(swap(col().key(format!("head:{}", n.title)).w_full().child(if bare && n.named {
            // Short of full, one that only names its take names it after its title, as far as
            // it goes: in full in the tooltip, and to VoiceOver.
            row()
                .key("title")
                .w_full()
                .gap(4.0)
                .child(text(format!("{}:", n.title)).font(TextStyle { line_height: 20.0, ..k.ty.ui_medium }).color(c.text_base))
                .child(text(n.detail.clone()).key("name").font(TextStyle { line_height: 20.0, ..k.ty.ui }).color(c.text_muted).shrink().min_w(0.0).truncate())
                .a11y_hidden()
        } else {
            // Cut short, it's whole in its tooltip, with the words a bare toast keeps there.
            let whole = if bare { format!("{}\n{}", n.title, n.detail) } else { n.title.clone() };
            text(n.title.clone()).key("title").font(TextStyle { line_height: 20.0, ..k.ty.ui_medium }).color(c.text_base).truncate().help_when_truncated(whole).a11y_hidden()
        })).animated_changes())
        .children((!bare).then(|| {
            let words = text(balanced(&n.detail, k.ty.ui, notice_measure(n, w))).key("description").font(k.ty.ui).color(c.text_muted).wrap().w_full().a11y_hidden();
            // Opened over a running take with too little room under the scope, they're cut to
            // it and scroll, their edge faded, so the toast never stands on the readout. Tab
            // stops on them, before the buttons, and the arrow keys and Space scroll them, as
            // on any scroll view with focus. VoiceOver, following focus there, hears the toast's
            // title and its words whole, and that it's a scroll area.
            let words = match cut.filter(|_| open) {
                Some(cut) => col()
                    .key("description-room")
                    .label(n.title.clone())
                    .description(n.spoken.clone().unwrap_or_else(|| n.detail.clone()))
                    .w_full()
                    .h(cut)
                    .radius(4.0)
                    .focusable(true)
                    .keyboard_focus_only()
                    .focus_ring(2.0, 2.0, l.ring)
                    .scroll(rune::ScrollSpec::default())
                    .scroll_edge_fade(14.0)
                    .child(words),
                None => words,
            };
            swap(col().key(format!("{}:{}", if here { "said-here" } else { "said" }, n.title)).w_full().child(words)).animated_changes()
        }));
    let content = if !bare && open && cut.is_some() { content } else { content.a11y_hidden() };
    // The quit's notice has one way out, Cancel Quit (Esc too), as a Mac progress alert has one
    // Stop: a close box would be read "Close" and do the same. A button as the kit's are: Space
    // and Return press it, and a click doesn't leave a ring on it.
    // Closed with the keyboard in it, focus goes back where it came from, with its ring: a Locate
    // refusal's Locate, the Copy of "Copied"; else the page's first control, never the window's
    // (`State::close_toast`, which Esc uses too).
    let close_box = (!quit).then(|| {
        k.interactive(
            row()
                .key("close")
                .role("button")
                .label("Close")
                .size(20.0, 20.0)
                .center()
                .radius(4.0)
                .focusable(true)
                .keyboard_focus_only()
                .press_on_return()
                .focus_ring(2.0, 2.0, l.ring)
                .child(rune::icon(k.glyph.close, 16.0).color(c.icon_muted)),
        )
        .on_press_tx(move |s: &mut State, tx| s.close_toast(shown, tx))
    });
    // The close box keeps its corner in every form, centred on the title's line, but comes last
    // to Tab, after the buttons, so the first key on reaching the toast acts on it rather than
    // dismissing it: its place in the top row is held, and it's pinned there.
    // In one line the buttons stand between the title and the close box, centred on its line:
    // their place is held too, and they're pinned there. Otherwise they're in a row under the
    // words. Either way they're the toast's own row, keyed by which they are, so as its words
    // open or close they stay where they stand, under the pointer, as the toast grows or shrinks
    // around them. A row of other buttons takes their place as a new form does (`swap`).
    let line_h = if line && !actions.is_empty() { regular.max(20.0) } else { 20.0 };
    let gutter = if close_box.is_some() { 20.0 + 12.0 } else { 0.0 };
    let close_room = close_box.is_some().then(|| el().key("close-room").size(20.0, 20.0).a11y_hidden());
    let close_box = close_box.map(|b| b.pin(None, Some(12.0 + ((line_h - 20.0) / 2.0).round()), Some(12.0), None));
    let room = (line && !actions.is_empty()).then(|| el().key("actions-room").w(widths.iter().sum::<f32>() + 8.0 * widths.len().saturating_sub(1) as f32).h(regular).a11y_hidden());
    let top = row().key("top").w_full().gap(12.0);
    let top = if line { top.center_y() } else { top.items_start() };
    let top = top
        .child(swap(el().key(format!("icon:{}", n.title)).size(16.0, 20.0).center().child(lead).a11y_hidden()))
        .child(content)
        .children(room)
        .children(close_room);
    // What macOS said rests behind the words, as a tooltip: a button for it would make the toast
    // taller than the room it has over the scope. The Library's alert strip has Copy Details.
    // Bare, the words themselves are there too, first.
    // Where its words name a file's folder only, the whole path is there as well, before what
    // macOS said, as Copy Details has them: on one line, any line breaks in a folder's name shown
    // as ␊, cut in its middle to the toast's width. VoiceOver hears it whole.
    // The files a look asks to be checked, by name, last: one to a line.
    let lines = [
        bare.then(|| n.detail.clone()),
        n.place.as_deref().map(|p| crate::format::shown(p, 44)),
        n.system.as_ref().map(|system| format!("macOS reported: {system}")),
        n.list.clone(),
    ];
    let lines: Vec<String> = lines.into_iter().flatten().collect();
    let help = (!lines.is_empty()).then(|| lines.join("\n"));
    // VoiceOver reads the words as written, not as they're broken for the eye, bare or not.
    let toast = col().key("notice").role("status").label(n.title.clone()).description(n.spoken.clone().unwrap_or_else(|| n.detail.clone())).w(w).radius(8.0).fill(c.layer_01);
    // It springs as the toast does, so it stays where it stands as the toast changes form.
    let hold = rune::AnimExt::delay(Spring::new(0.28, 0.0), SWAP_OUT);
    // What the toast holds, clipped to its frame as that springs, so the toast's own edge and
    // shadow draw whole outside it.
    let body = col().key("notice-body").w_full().padding(12.0).gap(12.0).radius(8.0).clip_rounded(8.0);
    let body = if swapping && moves { body.frame_motion(hold) } else { body };
    let row_of = |actions: Vec<El>| {
        let r = swap(row().key(row_key.clone()).gap(8.0).flex_wrap().children(actions));
        let r = if hidden { r.a11y_hidden().inert() } else { r };
        let r = if swapping && moves { r.frame_motion(hold) } else { r };
        if line {
            return r.pin(None, Some(12.0 + ((line_h - regular) / 2.0).round()), Some(12.0 + gutter), None);
        }
        // Opened from one line, they keep its trailing end, short of the close box, rather than
        // move to the leading one.
        let r = if open && form == Form::Line { r.self_end().mr(gutter) } else { r.pl(16.0 + 12.0) };
        // A point over what they take, so the row's own rounding never wraps one more.
        match balance {
            Some(most) => r.max_w(16.0 + 12.0 + most + 1.0),
            None => r,
        }
    };
    let body = body.child(top).children((!actions.is_empty()).then(|| row_of(actions))).children(close_box);
    let toast = k.elevate(toast, &k.elevation.floating).child(body);
    // Above the toast, over the page or the scope: under it is a running take's timer.
    let toast = match help {
        Some(help) => toast.help(help).help_above(),
        None => toast,
    };
    // A failure's edge is amber. Any other's is the same edge, unseen, so where one notice takes
    // another's place, the edge changes on the toast's spring as the words swap, not at once.
    let toast = toast.border(1.0, if n.error { c.warning.border } else { c.warning.border.alpha(0.0) });
    // On Record it's in the page, elsewhere over it. Between a take's page and the Library, the
    // same toast springs from where it was to its place on the new page, its words at their
    // size. Record's stands over its button, which the toast on any other page covers the place
    // of: there it fades in and out where it is, from a few points below, and so does the one
    // that takes its place as Record is left. Leaving Record with a toast up, one fades as the
    // other comes; opening it, the one over the page left goes at once (`entered_record`), so it's
    // never over the button as that comes in. None ever moves across the button.
    let toast = if s.screen == Screen::Record || s.clock < s.left_record + 0.5 {
        toast.transition(rune::Transition::opacity().combined(rune::Transition::offset(0.0, 8.0))).motion(Spring::new(0.28, 0.0))
    } else {
        toast.transition(rune::Transition::move_edge(rune::Edge::Bottom)).motion(Spring::new(0.28, 0.0)).matched(format!("toast-{}", n.title)).matched_crop()
    };
    let toast = if swapping && moves { toast.frame_motion(hold) } else { toast };
    // On Record's page at rest it takes the band's and the readout's place: they fade, the card
    // over it springs clear, and only then does it fade in, so no part of the card or the readout
    // shows through its words. It goes the other way round: it fades out over `SWAP_OUT`, then
    // the room springs back (`State::room_back`). One that comes with Record's page, as that
    // opens, fades in with the page, as nothing springs under it then; so does any under Reduce
    // Motion, where the room changes at once.
    let order = |e: El| e.transition_motion(rune::tok::motion::SETTLE, rune::Curve::tween(SWAP_OUT, rune::Easing::EASE_OUT)).enter_delay(first);
    let toast = if rests { order(toast) } else { toast };
    let region = col().key("toast-region").role("region").label("Notifications").live_region(rune::LiveRegion::Polite).w(w);
    // Record left in the moment its empty region is still held, this one takes that one's place:
    // it lands where it is, and only its toast fades in. One that changes in place there, even
    // that soon, springs as it would later.
    let region = if swapping && moves {
        region.frame_motion(hold)
    } else if s.clock < s.entered_record + 0.5 && !swapping {
        region.frame_motion(rune::Anim::INSTANT)
    } else {
        region
    };
    let region = if rests { order(region) } else { region };
    let region = match at {
        NoticeAt::Bottom { center } => region.pin(Some(center - w / 2.0), None, None, Some(28.0)),
        NoticeAt::Top { center, top } => region.pin(Some(center - w / 2.0), Some(top), None, None),
    };
    region.child(toast)
}

/// The least field a running take's scope keeps under a toast where its own least leaves too
/// little: room still for its levels, or a picture to know the take by. Its words opened with
/// Details may take it lower (`busy_strip`).
const STRIP_LEAST: f32 = 64.0;

/// Where not even that is left beside the toast (the shortest window with the widest sidebar,
/// whose dock stacks the timer over the levels), the field keeps this much: a band of the live
/// levels or picture, still moving, rather than a toast over all of them. Under this the toast
/// hangs over the scope.
const STRIP_THIN: f32 = 36.0;

/// Where a toast stands while a take runs (`busy_strip`).
struct Strip {
    /// Its form.
    form: Form,
    /// The most the scope's field can be beside it: 0 folds the scope to its head and REC.
    field: f32,
    /// Whether the scope gave way for its words opened with Details too.
    roomy: bool,
    /// How tall those words may stand, scrolling, where they're cut to the room: whole lines and
    /// half the next, under the edge's fade, so it shows there's more.
    cut: Option<f32>,
    /// Whether they stand over the scope's head, as even two lines of them don't fit under it.
    over: bool,
}

/// While a take runs, a toast stands under the scope, between it and the readout, rather than
/// over the live picture or levels: the scope gives way for it, down to its least, or where
/// nothing fits that, to `STRIP_LEAST`, then `STRIP_THIN`, then to its head and REC alone, in
/// the first form that leaves it that: in full, bare, then in one line. Its words opened with
/// Details, the scope gives way for them as well, past `STRIP_LEAST` and down to its head (the
/// user asked to read them, and it springs back when they close), so they cover neither the
/// live picture nor the readout. Where even that leaves too little, the words are cut to the
/// room and scroll, the toast's buttons under them where they were; and where not even two
/// lines fit, they stand over the scope's head and REC, the one thing they cover. A toast never
/// stands on the levels or the timer.
fn busy_strip(s: &State, n: &Notice, l: &Look, cx: &Cx<State>, middle: f32) -> Strip {
    let (full, bare, line) = notice_heights(s, n, l, cx, false);
    // The middle's 6 pt padding, the scope's head and its 8 pt foot, 10 pt each side of the
    // toast, less the dock's 4 pt padding over the readout.
    let field = |h: f32| middle - 6.0 - record::SCOPE_HEAD - 8.0 - 10.0 - h - 10.0 + 4.0;
    // Folded to its head, the scope has no foot: the room a toast has under it then, and over
    // the head, which then draws nothing, from the middle's top to 10 pt over the readout: as
    // far from the source card's foot as from the readout.
    let folded = middle - 6.0 - record::SCOPE_HEAD - 10.0 - 10.0 + 4.0;
    let over = middle - 10.0 + 4.0;
    let forms = [(Form::Full, Some(full)), (Form::Bare, Some(bare)), (Form::Line, line)];
    let open = [crate::state::SCOPE_H, STRIP_LEAST, STRIP_THIN].into_iter().find_map(|least| forms.iter().find_map(|&(form, h)| h.map(|h| (form, field(h))).filter(|&(_, f)| f >= least)));
    // Else folded, in the first form that fits there; in the least there is where none does.
    let least = if line.is_some() { Form::Line } else { Form::Bare };
    let (form, most) = open.unwrap_or_else(|| (forms.iter().find(|&&(_, h)| h.is_some_and(|h| h <= folded)).map_or(least, |&(form, _)| form), 0.0));
    let strip = Strip { form, field: most, roomy: false, cut: None, over: false };
    if form == Form::Full || !details_open(s, n) {
        return strip;
    }
    let opened = notice_heights(s, n, l, cx, true).0;
    let words = notice_words(n, l, notice_w(s, n, l));
    // The words cut to `room`, none where they fit it whole: to whole lines and half the next,
    // two and a half at least. Over the head, where two and a half don't fit either, one and a
    // half: the toast never reaches the readout.
    let step = l.float.ty.ui.line_height;
    let least = 2.5 * step;
    let cut = |room: f32, least: f32| (opened > room).then(|| ((((words - (opened - room)) - step / 2.0) / step).floor() * step + step / 2.0).max(least));
    match field(opened) {
        f if f >= 0.0 => Strip { field: f.min(most), roomy: true, ..strip },
        _ if opened - words + least <= folded => Strip { field: 0.0, roomy: true, cut: cut(folded, least), ..strip },
        _ => Strip { field: 0.0, roomy: true, cut: cut(over, if opened - words + least <= over { least } else { 1.5 * step }), over: true, ..strip },
    }
}

/// Whether the page in sight already says what notice `n` says, with its own buttons, so its
/// toast stays away. On Record, the take's card says it saved, that the Library left it out
/// (with its own Retry), or in full, that it's kept in a temporary folder and why (with its own
/// Move Again and Show in Finder). On a take's page, its note says it's kept there, with Move
/// Again, beside the toolbar's Show in Finder, and where Move Again found its file gone, that it's
/// gone, with the way to it. The same for the launch's word on one listed take
/// kept there whose file may not play: its note and card say that too. Elsewhere, or under the
/// slim card, which has neither button, the toast says it, and so it does, with its own buttons,
/// for a file Move Again found gone under a short window's card, which has their glyphs alone, or
/// one macOS keeps Medio out of, which no card has the way into. So does a failed Move Again's
/// for its first 10 s (`Notice::answers`), wherever it was pressed, and for as long as its words
/// are open with Details after.
pub fn page_says(s: &State, n: &Notice, compact: bool) -> bool {
    !answering(s, n) && says(s, n, compact)
}

/// Whether notice `n` answers a press, and shows for it, whatever the page says (`page_says`):
/// for its while, and for as long as its words are open with Details, since they're being read.
fn answering(s: &State, n: &Notice) -> bool {
    n.answers.is_some_and(|until| s.clock < until || s.notice_open.as_deref() == Some(n.title.as_str()))
}

/// Whether the page in sight has notice `n`'s buttons as its own, as its toast shows for a press
/// all the same: the toast then says what happened in words alone, its close box with them, not
/// with a second Move Again and Show in Finder beside the page's. So does the launch's word on
/// one take it can't open yet (`Notice::remedy`), on that take's page, whose panel says why with
/// the way in: no second Open System Settings or Show in Finder, and no Open for the page in sight.
/// Off it, it has them again.
pub(crate) fn page_has(s: &State, n: &Notice) -> bool {
    let way_in = n.remedy && matches!((&n.action, &s.screen), (Some(NoticeAction::Take(id)), Screen::Detail(d)) if id == d);
    way_in || answering(s, n) && says(s, n, s.scope.compact.get())
}

/// [`page_says`], short of a notice that shows all the same.
fn says(s: &State, n: &Notice, compact: bool) -> bool {
    let card = s.screen == Screen::Record && !s.scope.yields.get();
    let staged = |id: &str| s.library.iter().any(|r| r.id == id && r.gone.is_none() && crate::library::meant_path(&r.path).is_some());
    // The take a launch's Recovered names alone, listed, whose file may not play.
    let doubtful = |files: &[std::path::PathBuf]| match files {
        [file] => s.library.iter().find(|r| &r.path == file && s.doubtful.contains(&r.id)).map(|r| r.id.clone()),
        _ => None,
    };
    let here = |id: &str| matches!(&s.screen, Screen::Detail(d) if d == id);
    match &n.action {
        // A chosen file's check, on its take's page: its panel says it.
        None if n.title == crate::state::CHECKING_FILE => s.checking_said().is_some_and(|c| here(&c.id)),
        Some(NoticeAction::MoveOut(id)) if here(id) => staged(id),
        // Move Again found the file gone: its page says so, with Locate… or Show in Finder.
        Some(NoticeAction::Take(id)) if here(id) && n.title == crate::state::UNMOVED => true,
        Some(NoticeAction::Recovered(files)) if let Some(id) = doubtful(files) && here(&id) => staged(&id),
        _ if !card => false,
        // A take macOS keeps Medio out of: the card says so, but has no way into Files & Folders,
        // so the toast keeps its Open System Settings, as anywhere but the take's page.
        Some(NoticeAction::Take(id)) if blocked(s, id) => false,
        // Move Again found the file gone: the full card says so, with Locate… or Show in Finder in
        // words, as the toast has them. A short window's card has their glyphs alone, and the slim
        // one may have neither, so there the toast says it, with its own.
        Some(NoticeAction::Take(id)) if n.title == crate::state::UNMOVED => !compact && s.last_take.as_ref() == Some(id),
        Some(NoticeAction::Take(id)) => s.last_take.as_ref() == Some(id),
        Some(NoticeAction::Retry) => !s.busy() && s.last_take.as_deref().is_some_and(|id| s.unindexed(id)),
        Some(NoticeAction::MoveOut(id)) => record::card_moves(s, compact, id),
        Some(NoticeAction::Recovered(files)) => doubtful(files).is_some_and(|id| record::card_moves(s, compact, &id)),
        _ => false,
    }
}

/// The toast for the notice shown, placed: on Record between the source card and the button, in
/// the form that fits there; on a take's page centred under the player, or the panel in its place;
/// elsewhere centred at the window's foot. None where there's none, or the Library shows it in its
/// page. Its words opened with Details, it grows up from where it stood, so Details stays under
/// the pointer.
fn place_toast(s: &State, l: &Look, cx: &Cx<State>, shown: Option<(&Notice, Shown)>) -> Option<El> {
    *s.scope.toggle_toast.borrow_mut() = None;
    s.scope.toast.set(None);
    // Whether Record's band stands in the middle: only while a take is under way.
    let band = record::band_shows(s);
    // The Library shows a standing alert in the page, above its rows.
    let in_page = s.screen == Screen::Library && shown.is_some_and(|(_, w)| w != Shown::Passing);
    let Some((n, which)) = shown.filter(|_| !in_page) else {
        *s.scope.toast_shape.borrow_mut() = None;
        return None;
    };
    // On a take's page it's centred under the player (the page's column, not the pane, past
    // 880 pt), or the panel in its place where the take's file is away; elsewhere on the page.
    let detail = matches!(s.screen, Screen::Detail(_));
    let mid = |r: [f32; 4]| (r[0] + r[2] / 2.0).round();
    let player = if detail { cx.layout_with("player", mid).or_else(|| cx.layout_with("detail-away", mid)) } else { None };
    let center = player.or_else(|| cx.layout_with("page", mid)).unwrap_or(400.0);
    let open = details_open(s, n);
    // Shown short of full, it has Details, and Esc closes the words it opens.
    let place = |at: NoticeAt, form: Form, cut: Option<f32>| {
        if form != Form::Full && !n.named {
            *s.scope.toggle_toast.borrow_mut() = Some(n.title.clone());
        }
        let at = if s.screen == Screen::Record { record_at(cx, at) } else { at };
        s.scope.toast.set(Some(which));
        Some(notices(s, l, at, n, which, form, open, cut))
    };
    // On Record it takes the first form that leaves 8 pt clear of the button: in full, bare,
    // then in one line. At rest it's centred in the room between the card over the band (the
    // source card's foot, or the last take's) and the button, where the band and the readout
    // were; while a take runs, at the middle's foot, under ● REC. Where none fits (Apps at the
    // smallest window), it rises over the card's foot rather than the button. A take's page
    // decided for itself, as its picture gives way to the toast.
    let span = cx.layout_with("record-middle", |r| r[1].round()).zip(cx.layout_with("record-button", |r| r[1].round()));
    let Some((mid, button)) = span.filter(|_| s.screen == Screen::Record) else {
        return place(NoticeAt::Bottom { center }, if detail && s.scope.bare_toast.get() { Form::Bare } else { Form::Full }, None);
    };
    let (full, bare, line) = notice_heights(s, n, l, cx, false);
    let opened = notice_heights(s, n, l, cx, true).0;
    let busy = s.busy();
    // Where the card over it ends once the middle has the least height its slot asks
    // (`toast_slot`): worked out from the middle's foot, which is the dock's top and doesn't
    // move, rather than read from a card that may still be giving way, as the view isn't
    // asked again once it has. The source card ends 10 pt over the middle, at its
    // column's foot padding; a take's card 12 pt over the band's slot, 6 over the foot. Apps
    // mode's compact dock has no band, but the slot stands in its place all the same.
    let [alone, under_take] = s.scope.toast_slot.get();
    let foot = cx.layout_with("record-middle", |r| (r[1] + r[3]).round()).unwrap_or(mid);
    let card = if s.last_take.is_some() { cx.layout_with("last-take", |r| (r[1] + r[3]).round()) } else { None };
    let card = match card {
        Some(take) if band || under_take > 0.0 => take.min(foot - 6.0 - 12.0 - under_take),
        Some(take) => take,
        None => (mid - 10.0).min(foot - alone - 10.0),
    };
    let height = |form: Form| match form {
        Form::Full => full,
        Form::Bare => bare,
        Form::Line => line.unwrap_or(bare),
    };
    // Opened, the toast keeps the foot it had closed and grows up: over the card at rest, and
    // while a take runs no higher than under ● REC; never over the button.
    let rec = mid + 6.0 + record::SCOPE_HEAD + 4.0;
    let page = cx.layout_with("page", |r| r[1] + 12.0).unwrap_or(0.0);
    let grown = |form: Form, top: f32| if open && form != Form::Full { (top + height(form) - opened).max(if busy { rec } else { page }).min(button - 8.0 - opened) } else { top };
    // While a take runs, under the scope that gave way for it, centred between it and the
    // readout. Where the scope gave way for the opened words too, they're centred there as well,
    // which keeps the foot where it was once the scope has sprung; cut to the room, they take
    // what it leaves.
    let strip = if busy { cx.layout_with("record-middle", |r| r[3]).map(|m| busy_strip(s, n, l, cx, m)) } else { None };
    if let Some(Strip { form, roomy, cut, over, .. }) = strip {
        let scope_foot = mid + 6.0 + record::live_scope_h(s);
        let centred = |h: f32| scope_foot + ((foot + 4.0 - scope_foot - h) / 2.0).round();
        let opened = cut.map_or(opened, |c| opened - (notice_words(n, l, notice_w(s, n, l)) - c));
        let top = match () {
            // Over the head, centred in that room, so the card over it and the readout under it
            // are as far from it.
            _ if over => mid + ((foot - 6.0 - mid - opened).max(0.0) / 2.0).round(),
            _ if open && roomy && form != Form::Full => centred(opened),
            _ => grown(form, centred(height(form))),
        };
        return place(NoticeAt::Top { center, top }, form, cut);
    }
    let fits = |h: f32| if busy { rec + h <= foot - 6.0 } else { h + 16.0 <= button - card };
    let form = match line {
        _ if fits(full) => Form::Full,
        _ if fits(bare) => Form::Bare,
        Some(_) => Form::Line,
        None => Form::Bare,
    };
    let h = height(form);
    let top = match busy {
        _ if !fits(h) => button - 8.0 - h,
        true => foot - 6.0 - h,
        false => card + ((button - card - h) / 2.0).round(),
    };
    place(NoticeAt::Top { center, top: grown(form, top) }, form, None)
}

/// On Record a toast stands in the page, between the source card and the Record button, so Tab
/// and VoiceOver reach it there, where it shows: placed from the page's corner.
fn record_at(cx: &Cx<State>, at: NoticeAt) -> NoticeAt {
    match (at, cx.layout_with("page", |r| [r[0], r[1]])) {
        (NoticeAt::Top { center, top }, Some([x, y])) => NoticeAt::Top { center: center - x, top: top - y },
        (NoticeAt::Bottom { center }, Some([x, _])) => NoticeAt::Bottom { center: center - x },
        (at, _) => at,
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let l = Look::new(dark, cx.accent(), cx.is_reduced_motion());
    let k = &l.k;
    cx.focus_ring(2.0, 2.0, l.ring);
    let mut layer = Vec::new();
    // Short windows get a compact Record dock, so the source list keeps room for two rows.
    let page_h = cx.layout_with("page", |r| r[3]);
    let mut compact = page_h.is_some_and(|h| h < 540.0);
    // A narrow page (the widest sidebar in the narrowest window) drops what can't fit whole.
    let narrow = cx.layout_with("page", |r| r[2] < 560.0).unwrap_or(false);

    // Whether a take saved now, at the list's top, would be in sight.
    if s.screen == Screen::Library {
        let top = cx.layout_with("library", |r| r[1]).unwrap_or(0.0);
        s.list_scrolled.set(cx.window_layout_with("takes", move |r| r[1] + 40.0 < top).unwrap_or(false));
        // The rows' facts column, which a row with a pill fits its source into or leaves it out of.
        s.facts_w.set(s.visible().next().and_then(|r| cx.layout_with(&format!("take-facts-{}", r.id), |r| r[2].round())).unwrap_or(0.0));
        // A notice there floats over the page's foot; the list's scroll ends above it, so no row
        // runs under it. Before it's measured, a guess of its usual two lines and a button.
        let foot = cx.layout_with("page", |r| (r[1] + r[3]).round());
        let notice = cx.layout_with("toast-region", |r| r[1].round());
        let room = foot.zip(notice).map_or(140.0, |(foot, top)| (foot - top + 12.0).max(0.0));
        s.toast_room.set(if s.notice.is_some() { room } else { 0.0 });
    }
    // On a take's page, any toast gets room at the page's foot, past its own 32 pt: a movie's
    // picture gives way, and the rest scrolls clear above it. A standing alert or a pending quit
    // stays until it's dealt with, and even a passing one must never cover Play.
    if matches!(s.screen, Screen::Detail(_)) {
        let foot = cx.layout_with("page", |r| (r[1] + r[3]).round());
        let notice = cx.layout_with("toast-region", |r| r[1].round());
        let room = foot.zip(notice).map_or(132.0, |(foot, top)| (foot - top + 12.0 - 32.0).max(0.0));
        s.toast_room.set(if s.notices_shown().any(|(n, _)| !page_says(s, n, compact)) { room } else { 0.0 });
    }

    // The scope grows into the Record page's spare height instead of leaving bands around it:
    // set once the toast is known, which a running take's scope gives room under it.
    let mut scope_fit = None;
    if s.screen == Screen::Record {
        if let Some(w) = cx.layout_with("scope", |r| r[2]) {
            s.scope.width.set(w);
        }
        let middle = cx.layout_with("record-middle", |r| r[3]);
        scope_fit = Some(middle.map_or(crate::state::SCOPE_H, |m| record::scope_height(m)));
        s.scope.narrow.set(narrow);
        s.scope.roomy.set(cx.layout_with("page", |r| r[2] >= record::PEAKS_FROM).unwrap_or(true));
        // The readout's width is its column's in either form, and the timer's its own text's. At
        // rest there's no readout to measure: the dock's column, and the timer as a take starts,
        // so the first view of a take already knows its form.
        let readout = cx.layout_with("readout", |r| r[2]).zip(cx.layout_with("timer", |r| r[2])).or_else(|| {
            let column = cx.layout_with("record-dock", |r| (r[2] - 56.0).min(COLUMN))?;
            Some((column, rune::text::measure(&crate::format::timer(0.0), &[], l.tnum(record::timer_size(s.scope.compact.get()), 300.0), None).0))
        });
        // The card's 14 pt padding each side, and the 16 pt gap after the switch.
        let (card, mode) = (cx.layout_with("source", |r| r[2]), cx.layout_with("mode", |r| r[2]));
        s.scope.beside_mode.set(card.zip(mode).map_or(f32::MAX, |(c, m)| c - 28.0 - m - 16.0));
        s.scope.card.set(card.unwrap_or(0.0));
        s.scope.display_name.set(cx.layout_with("display-measure", |r| r[2]).unwrap_or(0.0));
        s.scope.short.set(cx.layout_with("page", |r| r[3] < 600.0).unwrap_or(false));
        // Kept while the card is small, so switching back to an Entire source draws at once.
        if let Some(room) = cx.layout_with("source-room", |r| [r[2], r[3]]) {
            s.scope.room.set(room);
        }
        let chips = cx.layout_with("chips-room", |r| [r[2], r[3]]);
        if let Some(room) = chips {
            s.scope.chips.set(room);
        }
        // Apps mode at rest: the column's height comes from the card, never from what's in it.
        // Less the notes that go with the chips, it's the room the chips and the picks under them
        // share. The chips' cut and what's left both come from it, so neither moves the other.
        // The notes are measured from the chips' foot to the last one's, so a grid squeezed past
        // its cut doesn't make them read shorter than they are.
        let body = cx.layout_with("apps-body", |r| r[3]);
        let lead = cx.layout_with("apps-lead", |r| r[3]);
        let foot = cx.layout_with("chips-room", |r| r[1] + r[3]);
        let last = ["apps-note", "windows-left-out", "windows-note", "windows-away"].into_iter().filter_map(|k| cx.layout_with(k, |r| r[1] + r[3])).reduce(f32::max);
        let notes = match foot {
            Some(foot) => last.map_or(0.0, |l| (l - foot).max(0.0)),
            None => lead.unwrap_or(0.0),
        };
        // Measured, it's never 0: that means not yet measured, and a whole grid. Squeezed to
        // nothing, the chips get their one row.
        s.scope.apps.set(body.filter(|_| lead.is_some()).map_or(0.0, |b| (b - notes).max(1.0)));
        // The form the measures were taken in, before this view picks its own.
        let measured_compact = s.scope.compact.get();
        compact = record::apps_compact(s, compact, page_h);
        // Whether the readout stacks, for the form this view shows: the timer measured in the
        // other form is scaled to this one's type, so a first view that turns compact doesn't
        // stack on the roomy timer's width, then unstack a view later, with the scope's height
        // read from the one between.
        let timer = |t: f32| t * record::timer_size(compact) / record::timer_size(measured_compact);
        s.scope.stacked.set(readout.is_some_and(|(w, t)| record::readout_stacks(s, w, timer(t))));
        // The slim Last Take card stands aside when keeping it would push the card's notes (a
        // left-out warning and its buttons) out of the card. Judged on the room with no card,
        // so its coming and going never changes the answer, and a Stop knows from its first view.
        // Only the compact form's measures count: the full card a roomy form shows can squeeze
        // the chips past their least, and says nothing of the room the slim one leaves.
        let take = cx.layout_with("last-take", |r| r[3]);
        if let Some(h) = take.filter(|_| measured_compact) {
            s.scope.take_cost.set(h + 12.0);
        }
        if let Some(free) = body.filter(|_| lead.is_some() && measured_compact).map(|b| b - notes + s.scope.given.get()) {
            s.scope.bare.set(Some(free + if take.is_some() { s.scope.take_cost.get() } else { 0.0 }));
        }
        let slim = record::slim_take(s, compact);
        let yields = slim && s.scope.take_squeezed(record::chips_least(s));
        s.scope.yields.set(yields);
        // The card coming or going moves the chips' room by its height. Said now, the view that
        // brings or hides it cuts the chips for the room it leaves, not the room it measured.
        if let Some(bare) = s.scope.bare.get().filter(|_| slim && measured_compact && body.is_some() && take.is_some() == yields) {
            s.scope.apps.set((bare - if yields { 0.0 } else { s.scope.take_cost.get() }).max(1.0));
        }
        // How far the chips are scrolled, in points, so the line under a cut grid counts what's
        // out of sight from where the rows are, a scroll's end between two rows included.
        let top = cx.window_layout_with("chips-room", |r| r[1]);
        let y = top.and_then(|top| cx.window_layout_with("chips-grid", move |r| (top - r[1]).max(0.0))).unwrap_or(0.0);
        s.scope.scroll_y.set(y);
        s.scope.scrolled.set(((y - 0.5) / record::CHIP_PITCH).ceil().max(0.0) as usize);
    }
    // Centred on the page. On Record a notice never covers the button. One the page already says
    // stays away (`page_says`).
    let shown = s.notices_shown().find(|(n, _)| !page_says(s, n, compact));
    // While a take runs, the scope gives a toast room under it (`busy_strip`).
    if let Some(fit) = scope_fit {
        let strip = match shown {
            Some((n, _)) if s.busy() => cx.layout_with("record-middle", |r| r[3]).map(|m| busy_strip(s, n, &l, cx, m)),
            _ => None,
        };
        s.scope.set_height(strip.as_ref().map_or(fit, |strip| fit.min(strip.field).floor()));
        s.scope.covered.set(strip.is_some_and(|strip| strip.over));
    } else {
        s.scope.covered.set(false);
    }
    // At rest on Record a notice stands in for the scope's band and the readout, which read
    // nothing then: both step aside, so no "Ready" sits beside a failure and nothing peeks
    // around the notice's edges. While a take runs they stay, and the notice hangs over the scope.
    s.scope.under_toast.set(s.screen == Screen::Record && !s.busy() && shown.is_some());
    // There it has room for its words: what's under the middle (the dock's padding, the readout,
    // its gap) is the same at any height, so the least middle, or the least slot under a take,
    // that leaves the room is worked out once, and doesn't move as the room it makes is measured.
    // The source card above gives the points up.
    let under = cx.layout_with("record-middle", |r| r[1] + r[3]).zip(cx.layout_with("record-button", |r| r[1])).map(|(foot, button)| button - foot);
    let slot = match (shown, under) {
        (Some((n, _)), Some(under)) if s.scope.under_toast.get() => {
            // Closed: opened, its words rise over the card rather than move it.
            let need = notice_heights(s, n, &l, cx, false).0.ceil() + 16.0;
            // No take: from the source card's foot, 10 pt over the middle. A take: from its foot,
            // over the middle's 12 pt gap; under the slot, the middle's 6 pt padding. At rest
            // there's no band, so nothing follows the card but the slot, and there's no gap until
            // there is one: a toast that needs more room than the padding leaves gets its slot,
            // if an empty one.
            let band = record::band_shows(s);
            let take = match need - 12.0 - 6.0 - under {
                h if !band && need - 6.0 - under > 0.0 => h.max(f32::MIN_POSITIVE),
                h => h.max(0.0),
            };
            [(need - 10.0 - under).max(0.0), take]
        }
        _ => [0.0; 2],
    };
    // Where the room under Apps mode's whole grid of chips would show nothing with the middle at
    // its least (a map that can't name every display, too little for the picks), the middle
    // takes that room too: the card ends under its last line, and the notice is centred in what
    // it leaves, rather than 8 pt under an empty strip of card. Worked out from the middle's
    // height and the room under the chips together, which the card giving way doesn't change, so
    // the answer holds once it has.
    let [alone, under_take] = slot;
    let take = s.last_take.as_deref().filter(|_| !s.scope.yields.get()).is_some_and(|id| s.library.iter().any(|r| r.id == id));
    let given = match cx.layout_with("record-middle", |r| r[3]) {
        Some(middle) if alone > 0.0 && !take => record::given(s, middle, alone),
        _ => 0.0,
    };
    // One that has left Record's page at rest keeps its room while it fades: what its going
    // changes there, the room and what the page shows in it, comes once it has (`State::room_back`).
    let fading = s.screen == Screen::Record && shown.is_none() && s.clock < s.room_back + SWAP_OUT as f64;
    if !fading {
        s.scope.given.set(given);
    }
    // Where the slot asks more of the middle than it was measured at, the source card gives the
    // points up, and the chips' room measured above loses them: said now, so the view that
    // grows the middle cuts the chips for the room they'll have, not the room they had. Apps
    // mode's middle at rest holds only the slot, under the take's card where there is one.
    if s.screen == Screen::Record && s.mode == crate::state::Mode::Apps && !s.busy() && s.scope.apps.get() > 0.0 {
        let least = match cx.layout_with("last-take", |r| r[3]).filter(|_| take) {
            Some(card) if under_take > 0.0 => Some(6.0 + card + 12.0 + under_take + 6.0),
            Some(_) => None,
            None => Some(alone + given),
        };
        if let Some(grows) = least.zip(cx.layout_with("record-middle", |r| r[3])).map(|(least, middle)| least - middle).filter(|&g| g > 0.5) {
            s.scope.apps.set((s.scope.apps.get() - grows).max(1.0));
        }
    }
    if !fading {
        s.scope.toast_slot.set([alone + given, under_take]);
    }
    // On a take's page, once its title reaches the toolbar's edge (File Info opened on a short
    // window, or a scroll), the toolbar takes it over, as Music and Finder do, so the page still
    // says which take it is. It goes over whole, in one step: the page's at full ink until its
    // letters' tops, 4 pt into its line, are through the scroll's 16 pt fade under the toolbar,
    // the toolbar's at full ink from then, so the name reads once and at full strength wherever
    // the scroll stops, and is never cut by the edge. Back down, the page takes it back once
    // they're 2 pt clear of the edge, so a trackpad at rest on the line flicks nothing. Spoken
    // once: the page's own title stays its heading, its ink gone, not it.
    let top = cx.layout_with("page", |r| r[1]).unwrap_or(0.0);
    let over = if matches!(s.screen, Screen::Detail(_)) { cx.window_layout_with("detail-title", move |t| (top + 16.0 - t[1] - 4.0).round()) } else { None };
    let out_of_sight = over.is_some_and(|o| if s.title_handed.get() { o > 14.0 } else { o >= 16.0 });
    s.title_handed.set(out_of_sight);
    // Centred on the toolbar, it keeps 12 pt clear of Library and a take's pill at the leading end
    // and the tools at the trailing one, the same each side; with less than 96 pt for it, it
    // stays away rather than show a word or two.
    let mid = cx.layout_with("toolbar", |r| r[0] + r[2] / 2.0);
    // Measured as if a folder's look said beside the leads were down to its spinner, as it goes
    // to give the title room: so where the title goes doesn't turn on the width the look is
    // left, nor the look's width on where the title goes.
    let look = cx.layout_with("toolbar-looking", |r| (r[0], r[2]));
    let lead_r = cx.layout_with("toolbar-leads", |r| r[0] + r[2]).map(|x| x - look.map_or(0.0, |(_, w)| (w - 32.0).max(0.0)));
    let trail_l = cx.layout_with("toolbar-trailing", |r| r[0]);
    let room = mid.map(|m| 2.0 * (m - lead_r.unwrap_or(m) - 12.0).min(trail_l.unwrap_or(m) - 12.0 - m)).unwrap_or(0.0).floor();
    // Where the centre can't hold 96 pt (a take's pill beside Library while recording), it leads
    // instead, 12 pt after the pill (its fill overhangs its box), in what's left 12 pt short of the tools.
    let aside = lead_r.zip(trail_l).map_or(0.0, |(lead, trail)| (trail - lead - 24.0).floor());
    // Where the toolbar can't show it, the page keeps it.
    let handed = out_of_sight && (room >= 96.0 || aside >= 96.0);
    let (title, trailing, body) = match &s.screen {
        Screen::Record => ("Record".to_owned(), record::toolbar(s, &l, &mut layer), record::view(s, &l, compact, narrow, place_toast(s, &l, cx, shown))),
        Screen::Library => ("Library".to_owned(), library::toolbar(s, &l, narrow), library::view(s, &l, narrow, cx)),
        Screen::Detail(_) => match s.recording() {
            Some(r) => (String::new(), detail::toolbar(s, r, &l), detail::view(s, r, &l, handed, cx)),
            None => ("Library".to_owned(), library::toolbar(s, &l, narrow), library::view(s, &l, narrow, cx)),
        },
    };
    let crowded = s.screen == Screen::Record && {
        let (switch, quality) = (cx.layout_with("kind", |r| r[2]).unwrap_or(0.0), cx.layout_with("quality-trigger", |r| r[2]).unwrap_or(0.0));
        cx.layout_with("toolbar", |r| r[2]).is_some_and(|w| w < switch + 2.0 * quality + 48.0)
    };
    // Wide, the toolbar's ends keep to the page's column, as its content does: the tools stay
    // over what they act on rather than out at the window's edges. Measured from the slots'
    // own edges, which the padding doesn't move.
    let column = if matches!(s.screen, Screen::Detail(_)) { detail::WIDE } else { COLUMN };
    let guide = cx.layout_with("page", move |r| (r[0] + (r[2] - column) / 2.0, r[0] + (r[2] + column) / 2.0));
    let lead_pad = guide.zip(cx.layout_with("toolbar-leading", |r| r[0])).map_or(0.0, |((left, _), x)| (left - x).max(0.0).round());
    let trail_pad = guide.zip(cx.layout_with("toolbar-trailing", |r| r[0] + r[2])).map_or(0.0, |((_, right), x)| (x - right).max(0.0).round());
    let mut leads = Vec::new();
    // Cut short, its tooltip has it in full, as the page's heading has.
    let title_w = cx.layout_with("toolbar-title", |b| b[2]);
    let toolbar_title = |r: &crate::library::Recording, max: f32| {
        let t = text(r.title.clone()).key("toolbar-title").font(k.ty.ui_medium).color(k.c.text_base).truncate().max_w(max).a11y_hidden();
        let cut = title_w.is_some_and(|w| rune::text::measure(&r.title, &[], k.ty.ui_medium, None).0 > w + 0.5);
        if cut { t.help(r.title.clone()) } else { t }
    };
    let scrolled_title = s.recording().filter(|_| out_of_sight && room >= 96.0).map(|r| toolbar_title(r, room));
    let leading_title = s.recording().filter(|_| out_of_sight && room < 96.0 && aside >= 96.0).map(|r| toolbar_title(r, aside).shrink().min_w(0.0).ml(12.0));
    // The look keeps 12 pt clear of Record's centred switch, and of a take's title in the
    // toolbar, which takes what it needs first: the look is still said by its spinner.
    let wants = s.recording().map(|r| rune::text::measure(&r.title, &[], k.ty.ui_medium, None).0);
    let look_cap = look.and_then(|(x, _)| match s.screen {
        Screen::Record if !(narrow || crowded) => cx.layout_with("kind", move |r| r[0] - 12.0 - x),
        _ if scrolled_title.is_some() => mid.zip(wants).map(|(m, w)| m - w.min(room) / 2.0 - 12.0 - x),
        _ if leading_title.is_some() => trail_l.zip(wants).map(|(t, w)| t - 12.0 - w.min(aside) - 12.0 - x),
        _ => None,
    });
    // The page's name is its top heading, for VoiceOver's rotor; Record's is its landmark's name,
    // since the type switch holds the toolbar's centre there.
    let mut toolbar = match s.screen {
        // Where the centred switch would come within 12 pt of Quality (a narrow page, or a long
        // label like "ProRes 422 HQ"), it leads instead.
        Screen::Record if narrow || crowded => {
            leads.push(record::kind_switch(s, &l));
            Toolbar::new()
        }
        Screen::Record => Toolbar::new().center(record::kind_switch(s, &l)),
        _ if title.is_empty() => match scrolled_title {
            Some(t) => Toolbar::new().center(t),
            None => Toolbar::new(),
        },
        _ => Toolbar::new().center(text(title.clone()).key("title").font(k.ty.ui_medium).color(k.c.text_base).truncate().role("heading").level(1)),
    }
    .trailing(lands(s, row()).key("toolbar-trailing").center_y().pr(trail_pad).child(trailing));
    // Off Record, the toast floats over the page, which makes no room for it that moves: what
    // its news changes there lands whole (`lands`), a row's words or a take's panel, as on
    // Record its card does.
    let body = if s.screen == Screen::Record { body } else { lands(s, body) };
    // The kit's pane is the main landmark; the page inside it is a named region, not a second one.
    let body = body.role("region").label(if title.is_empty() { s.recording().map(|r| r.title.clone()).unwrap_or_default() } else { title });
    if matches!(s.screen, Screen::Detail(_)) && s.recording().is_some() {
        leads.push(
            Button::new("Library")
                .variant(ButtonVariant::Ghost)
                .icon(&CHEVRON_LEFT)
                .help("Back to Library (⌘[)")
                .on_press_tx(|s: &mut State, tx| s.back_to_library(tx))
                .build(k)
                .press_on_return()
                .key("detail-back-library")
                .label("Back to Library"),
        );
    }
    // Leading, clear of the centred title and the trailing controls at every width.
    leads.extend(recording_status(s, &l, narrow));
    leads.extend(looking_status(s, &l, look_cap));
    toolbar = toolbar.leading(lands(s, row()).key("toolbar-leading").center_y().shrink().min_w(0.0).pl(lead_pad).child({
        // Beside a title, the leads keep their width and the title gives way.
        let leads = row().key("toolbar-leads").gap(4.0).center_y().children(leads);
        if leading_title.is_some() { leads } else { leads.shrink().min_w(0.0) }
    }).children(leading_title));

    let split = SplitView::new(body.key("page"))
        .sidebar(&s.sidebar, |s: &mut State| &mut s.sidebar, lands(s, sidebar::view(s, &l)))
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        .sidebar_padding(18.0, 10.0)
        .sidebar_toggle(SidebarToggle::new().size(ControlSize::Large).past_lights(16.0).edge(18.0).gap(4.0).in_header().shortcut("⌃⌘S").labels("Show Sidebar", "Hide Sidebar"))
        .pane_motion(PaneMotion::new().spring(Spring::new(0.3, 0.0)).scale_with_width(480.0, 0.15, 0.3).fade_tail(0.15))
        .reduced_motion(cx.is_reduced_motion())
        .build(k);

    // The Library shows a standing alert in the page, above its rows; Record's toast went into
    // its page, built before it.
    if s.screen != Screen::Record && let Some(toast) = place_toast(s, &l, cx, shown) {
        layer.push(toast);
    } else if s.screen == Screen::Record && s.clock < s.entered_record + 0.5 {
        // Just come to Record, the region over the page left stays a moment, empty, with its
        // changes instant: the toast in it goes in the frame Record's button starts to come in,
        // rather than fading over it, and the one in Record's page fades in above the button.
        layer.push(col().key("toast-region").instant_changes().a11y_hidden());
    }
    // Asked to quit mid-take: Return is Stop and Quit, Esc is Cancel (main.rs's on_key), and
    // Cancel puts focus back where it was.
    if s.quit_ask && s.is_recording() {
        alert(s, &l, "quit", "Stop recording and quit?", "Medio saves what’s recorded so far, then quits.", |s, tx| s.cancel_quit_ask(true, tx), &mut layer, |k| vec![
            Button::new("Cancel").on_press_tx(|s: &mut State, tx| s.cancel_quit_ask(false, tx)).help("Keep recording (Esc)").build(k).key("quit-cancel"),
            Button::new("Stop and Quit").variant(ButtonVariant::Submit).on_press_tx(|s: &mut State, tx| s.confirm_quit(tx)).help("Save the recording, then quit (Return)").build(k).key("quit-confirm").autofocus(),
        ]);
    } else if let Some(ask) = &s.use_ask {
        // Locate's file proves nothing, so it's used only on the user's word: Choose Another… is
        // the default (Return), Cancel (Esc) uses nothing, and Use This File stands apart at the
        // leading edge, as a Mac alert's third button does.
        alert(s, &l, "use", &ask.title, &ask.detail, |s, tx| s.cancel_use(true, tx), &mut layer, |k| vec![
            Button::new("Use This File").on_press_tx(|s: &mut State, tx| s.answer_use(true, tx)).help("Link this file to the recording").build(k).key("use-this"),
            el().grow(1.0).a11y_hidden(),
            Button::new("Cancel").on_press_tx(|s: &mut State, tx| s.cancel_use(false, tx)).help("Close without using a file (Esc)").build(k).key("use-cancel"),
            Button::new("Choose Another…").variant(ButtonVariant::Submit).on_press_tx(|s: &mut State, tx| s.answer_use(false, tx)).help("Choose the recording’s file again (Return)").build(k).key("use-another").autofocus(),
        ]);
    }
    rune_kit::root(split, layer)
}

/// How wide an alert's words wrap: its 380 pt panel less 16 pt padding each side, the 48 pt icon
/// and the 14 pt gap beside it.
const ALERT_WORDS: f32 = 380.0 - 32.0 - 48.0 - 14.0;

/// An alert in the window, as a Mac alert asks: the app's icon beside the question and what it
/// means, no close box, the default button in the accent and focused, over a scrim that keeps
/// the page from being used. Built here rather than as a kit Dialog, so VoiceOver hears an alert.
/// `key` names its parts (`{key}-dialog`, `{key}-scrim`, `{key}-layer`); `esc` is its Cancel.
fn alert(s: &State, l: &Look, key: &str, title: &str, detail: &str, esc: fn(&mut State, &mut rune::Tx), layer: &mut Vec<El>, buttons: impl FnOnce(&Kit) -> Vec<El>) {
    let mut k = l.float.clone();
    k.c.bg_icon_button_contrast = under_white(l.accent);
    k.c.submit_fg = srgb(0xff, 0xff, 0xff);
    let k = &k;
    let mark = match s.own_icon.as_ref().filter(|i| i.is_ready() && i.error().is_none()) {
        Some(img) => el().size(48.0, 48.0).pixels(img.pixels()),
        None => el().size(48.0, 48.0),
    };
    let heading = TextStyle { size: 15.0, tracking: -0.13, ..k.ty.ui_medium }.lh(20.0);
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        // A question that names two files breaks between them rather than inside a name: lines
        // balanced to the words' width, the panel's 380 less its padding, the icon and the gap.
        .child(text(balanced(title, heading, ALERT_WORDS)).font(heading).color(k.c.text_base).wrap().w_full())
        .child(text(detail.to_owned()).font(k.ty.ui.lh(20.0)).color(k.c.text_muted).wrap().w_full());
    let buttons = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .px(16.0)
        .pb(16.0)
        // With no close box the alert leaves Esc to its controls: Esc is Cancel.
        .on_key(move |s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
            let is_esc = ev.key == rune::Key::Escape;
            if is_esc {
                esc(s, tx);
            }
            is_esc
        })
        .children(buttons(k));
    let panel = col()
        .key(format!("{key}-dialog"))
        .role("alertdialog")
        .label(title.to_owned())
        .description(detail.to_owned())
        .w_full()
        .max_w(380.0)
        .shrink()
        .min_h(0.0)
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .child(row().key("header").w_full().padding(16.0).gap(14.0).items_start().child(mark.a11y_hidden()).child(words))
        .child(buttons)
        .token_motion(k.motion.overlay);
    let panel = k.elevate(panel, &k.elevation.overlay).modal_trap();
    layer.push(el().key(format!("{key}-scrim")).absolute(0.0, 0.0).w_full().h_full().fill(k.c.scrim).token_motion(k.motion.overlay).a11y_hidden());
    layer.push(col().key(format!("{key}-layer")).absolute(0.0, 0.0).w_full().h_full().padding(16.0).center().child(panel));
}
