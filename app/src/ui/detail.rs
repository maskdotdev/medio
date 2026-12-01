//! One take: its picture or waveform to scrub, transport, the file's facts and actions.

use super::wave::Wave;
use super::{EditingField, BACK, COPY, FORWARD, Look, MOVIE, PAUSE, PENCIL, PLAY, REMOVE, REVEAL, SCISSORS, SHRINK, SPEED, TRASH};
use crate::format;
use crate::library::{Gone, Recording};
use crate::state::{RenameAt, State};
use rune::{Align, Cx, Drag, DragItem, El, Phase, PopupItem, PopupMenu, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, TextInput};
use std::sync::Arc;

/// A sound's waveform: this tall, or under a toast as tall as the page leaves, down to
/// `WAVE_MIN`, so the transport stays clear of the toast.
const WAVE_H: f32 = 150.0;
const WAVE_MIN: f32 = 72.0;
/// Everything on a sound's page but its waveform, under a toast: the scroll's end 20 pt over the
/// toast, padding 18, header 48, gap 18, the player's padding 26 + 18, times 16, transport 52,
/// gaps 2 × 10, and 12 pt clear of the toast.
const AUDIO_ROOM: f32 = 20.0 + 18.0 + 48.0 + 18.0 + 26.0 + 18.0 + 16.0 + 52.0 + 20.0 + 12.0;
/// The movie strip's waveform, under the picture.
const STRIP_H: f32 = 44.0;
/// A screen recording's picture: as tall as the page allows once the header and transport
/// fit (`PICTURE_ROOM`), within these bounds. The minimum still leaves the transport on screen
/// in the smallest window; under a note it's `PICTURE_MIN_OPEN`, and under a toast
/// `PICTURE_LEAST`, so the transport stays 12 pt clear of it.
const PICTURE_MIN: f32 = 150.0;
const PICTURE_LEAST: f32 = 96.0;
const PICTURE_MAX: f32 = 900.0;
/// Everything on a movie's page but its picture: padding 18 + 32 (under a toast, the scroll's
/// end 20 pt over it and 12 pt clear of it), header 48, gap 18, the player's padding 20 + 18 and
/// the gap under the picture 6, strip 44, times 16, transport 52, gaps 3 × 10, and a little air.
const PICTURE_ROOM: f32 = 304.0;
/// The facts card (two rows of four, or four of two on a narrow page) and the gap above it.
/// When the picture can still be at least `PICTURE_FIT` tall with the facts on screen, it makes
/// room for them; otherwise the facts fold behind File Info, at the transport's leading end.
const FACTS_ROOM: f32 = 146.0;
const FACTS_ROOM_NARROW: f32 = 256.0;
const PICTURE_FIT: f32 = 200.0;
/// Folded and opened, the first row of facts comes into view with the title still in it: the
/// picture gives way (down to this, or to `PICTURE_LEAST` under a toast) and the strip 12 pt.
const PICTURE_MIN_OPEN: f32 = 120.0;
const STRIP_H_OPEN: f32 = 32.0;
/// What opening adds under the player: the facts card's 18 pt gap, its 16 pt padding, a 41 pt
/// row of facts and a 12 pt margin under it, and the 16 pt the scroll keeps what it brings into
/// view clear of its foot's fade, less the page's 32 pt foot margin and the air `PICTURE_ROOM`
/// has, which the row takes instead. So the row shows without the page moving.
const OPENED_ROOM: f32 = 18.0 + 16.0 + 41.0 + 12.0 + 16.0 - 34.0;
/// What opening reveals: the facts card's padding, its first row and 12 pt under it.
const FIRST: f32 = 16.0 + 41.0 + 12.0;
/// A take's page is as wide as the window leaves, to this: wider than the Library's column, as
/// a picture and a waveform to trim want the room a reading column doesn't.
pub const WIDE: f32 = 1320.0;
/// Where the window is wide, a movie's facts go beside the player in a column this wide, so the
/// picture keeps the height they'd take under it: when that shows it bigger, at least
/// `SIDE_LEAST` tall, with the player at least `SIDE_INNER` wide inside, as trimming's row of
/// buttons wants. Nothing goes under it then, so it's as tall as the page leaves.
const SIDE_W: f32 = 240.0;
const SIDE_GAP: f32 = 18.0;
const SIDE_LEAST: f32 = 300.0;
const SIDE_INNER: f32 = 480.0;
/// What trimming adds under the transport: its row of buttons, 24 pt, and the gap over it.
const TRIM_ROOM: f32 = 24.0 + 10.0;
/// What trimming's second row adds, where its buttons don't fit one: Cancel, Replace and Save
/// under the rest, 24 pt and 8 over them. The picture gives it.
const TRIM_SPLIT_ROOM: f32 = 24.0 + 8.0;
/// The least the status between trimming's buttons has in one row, before they take two.
const TRIM_STATUS_LEAST: f32 = 160.0;
/// Trim's frame and handles, as QuickTime Player's.
const TRIM_YELLOW: (u8, u8, u8) = (0xf6, 0xc3, 0x1c);
/// A handle's width, inside the frame at each end.
const HANDLE: f32 = 10.0;
/// The skip buttons jump this far; ←/→ on the scrubber, 5 s.
pub const SKIP: f64 = 15.0;
pub const NUDGE: f64 = 5.0;

/// The way back sits leading; the take's own actions trail, as in Preview or Photos. Each acts
/// on the take's own file only, looked at as it's pressed. One whose file is away keeps Copy and
/// Show in Finder in place, dimmed, and offers to leave the Library in Move to Trash's place. One
/// Medio can't read is still in its place: Show in Finder shows it there, for its Get Info.
pub fn toolbar(s: &State, r: &Recording, l: &Look) -> El {
    let k = &l.k;
    let away = r.gone.is_some();
    let there = r.gone.is_some_and(Gone::there);
    let (trim, copy, reveal, trash) = (r.id.clone(), r.id.clone(), r.id.clone(), r.id.clone());
    let tool = |glyph: &'static rune::Icon, label: &str, help: &str| {
        IconButton::new(glyph).variant(IconButtonVariant::GhostMuted).label(label.to_owned()).help(help.to_owned())
    };
    let gone = if away { tool(&REMOVE, "Remove from Library", "Remove it from the Library; nothing on disk changes (⌘⌫)") } else { tool(&TRASH, "Move to Trash", "Move to Trash (⌘⌫); ⌘Z puts it back") };
    let tools = row().key("detail-tools").gap(4.0).center_y().role("toolbar").label("Recording");
    // Trimming, the page is the trim, as Photos' Edit is: Cancel and Save end it, and the take's
    // tools step aside till they do. Trim comes back focused if it was.
    if s.trimming(&r.id).is_some() {
        return tools;
    }
    // Trim says its name, as Photos' Edit does: it's what a take's page is most often for after
    // playing it, and a pair of scissors alone reads as Cut. The rest stay icons, as Finder's.
    let trim_button = Button::new("Trim")
        .icon(&SCISSORS)
        .variant(ButtonVariant::Neutral)
        .help(if away { "Its file isn’t here to trim" } else { "Trim its ends, or cut parts out (⌘T)" })
        .disabled(away || !s.can_trim(&r.id))
        .on_press_tx(move |s: &mut State, tx| s.start_trim(&trim, tx))
        .build(&l.page);
    tools
        .child(l.on_page(trim_button).press_on_return().key("detail-trim").mr(6.0))
        .child(
            tool(&COPY, "Copy File", if there { "Medio can’t read its file to copy it" } else if away { "Its file isn’t here to copy" } else { "Copy the file, to paste into Finder, Mail or Messages (⌘C)" })
                .disabled(away)
                .on_press_tx(move |s: &mut State, tx| s.copy_take(&copy, tx))
                .build(k)
                .press_on_return()
                .key("detail-copy"),
        )
        .child(
            tool(&REVEAL, "Show in Finder", if away && !there { "Its file isn’t here to show" } else { "Show the file in its folder (⇧⌘R)" })
                .disabled(away && !there)
                .on_press_tx(move |s: &mut State, tx| s.reveal_take(&reveal, tx))
                .build(k)
                .press_on_return()
                .key("detail-reveal"),
        )
        .child({
            let b = gone.on_press(move |s: &mut State| s.trash(&trash)).build(k).press_on_return().key("detail-trash");
            // Red is for recording and for what deletes: hover says which this is.
            if away { b } else { b.hover_fill(l.red_soft) }
        })
}

const TITLE: rune::TextStyle = rune::TextStyle::new(21.0, 650.0);
/// A plain kit field insets its text by the kit's field padding (`FieldMetrics::padding_x`,
/// not public); the title field is pulled back by it so the text doesn't move as editing starts.
const FIELD_INSET: f32 = 8.0;

/// The take's title, with a pencil that edits it in place (as does double-click or Return).
/// `handed`: scrolled up under the toolbar, which has taken it over: its letters go clear where
/// they are, so the name reads once, but it stays the page's heading for VoiceOver. Its pencil
/// goes with it, out of the Tab order too until it's scrolled back: Return and File › Rename
/// still rename.
fn title(s: &State, r: &Recording, l: &Look, handed: bool, cut: bool) -> El {
    let k = &l.k;
    if s.renaming(&r.id, RenameAt::Title) {
        return TextInput::new(&s.rename_edit)
            .plain()
            .text_style(TITLE)
            .height(28.0)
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
            .key("detail-title-edit")
            .w_full()
            .ml(-FIELD_INSET)
            .editing_field(l);
    }
    let (id, pencil) = (r.id.clone(), r.id.clone());
    row()
        .key("detail-title-row")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .child({
            // Clear ink, not a clear element: one drawn at no opacity is no longer read out.
            let title = text(r.title.clone())
                .key("detail-title")
                .font(TITLE)
                .color(if handed { k.c.text_strong.alpha(0.0) } else { k.c.text_strong })
                .role("heading")
                .level(1)
                .truncate()
                .shrink()
                .min_w(0.0)
                .on_double_press_tx(move |s: &mut State, tx| s.rename_title(&id, tx));
            match (handed, cut) {
                (true, _) => title,
                (false, true) => title.help(format!("{}\nDouble-click to rename", r.title)),
                (false, false) => title.help("Double-click to rename"),
            }
        })
        .child(
            IconButton::new(&PENCIL)
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .label("Rename")
                .help("Rename this recording (Return)")
                .on_press_tx(move |s: &mut State, tx| s.rename_title(&pencil, tx))
                .build(k)
                .key("detail-rename")
                .opacity(if handed { 0.0 } else { 1.0 }),
        )
}

fn fact(l: &Look, key: &str, label: &str, value: String) -> El {
    let k = &l.k;
    col()
        .key(format!("fact-{key}"))
        .min_w(0.0)
        .gap(3.0)
        .role("group")
        .label(format!("{label}: {}", format::said(&value)))
        .child(text(label.to_owned()).font(k.ty.text_xsmall).color(k.c.text_faint).a11y_hidden())
        .child(text(value).font(k.ty.ui_medium).color(k.c.text_base).truncate().a11y_hidden())
}

/// The file's facts: how it was encoded, how long and big it is, and where it lives.
fn facts(r: &Recording, l: &Look, cols: usize) -> El {
    // A take kept in its stage: "Temporary folder", which fits every column, and the folder it's
    // in said in its help and to VoiceOver. The stage's own name is never shown.
    let staged = crate::library::meant_path(&r.path).map(|meant| meant.parent().map(format::tilde).unwrap_or_default());
    let mut cells: Vec<El> = Vec::new();
    match &r.video {
        Some(v) => {
            cells.push(fact(l, "format", "Format", v.codec.label().to_owned()));
            cells.push(fact(l, "size-px", "Resolution", format!("{} × {}", v.width, v.height)));
            // Frames the encoder dropped say why the movie skips, where its rate is: a line of
            // their own in amber, which wraps rather than clipping in a narrow column.
            let dropped = dropped_note(r);
            let mut fps = fact(l, "fps", "Frame rate", format!("{} fps", v.fps));
            if let Some(dropped) = dropped {
                fps = fps
                    .label(format!("Frame rate: {} fps, {dropped}", v.fps))
                    .child(text(dropped).key("fact-dropped").font(l.k.ty.text_xsmall).color(l.k.c.warning.fg).wrap().a11y_hidden());
            }
            cells.push(fps);
            let sound = if !v.sound {
                "None".to_owned()
            } else if r.no_sound() {
                // Offered, but none kept: that is the movie's sound, not the format it was set to.
                "No sound samples saved".to_owned()
            } else if r.format == medio_tap::Format::Wav {
                format!("PCM · {}", medio_tap::khz(r.sample_rate))
            } else {
                format!("AAC · {}", medio_tap::khz(r.sample_rate))
            };
            // Sound the encoder skipped is a gap anyone hears: said under the format, as dropped
            // frames are under the rate.
            let mut cell = fact(l, "sound", "Sound", sound.clone());
            if let Some(note) = sound_note(r) {
                let said = if r.no_sound() && r.sound_turned_away() { format!("Sound: no sound samples saved. {note}") } else { format!("Sound: {}, skipped in places during recording", format::said(&sound)) };
                cell = cell.label(said).child(text(note).key("fact-gaps").font(l.k.ty.text_xsmall).color(l.k.c.warning.fg).wrap().a11y_hidden());
            }
            cells.push(cell);
            cells.push(fact(l, "length", "Length", format::clock(r.seconds)));
        }
        None => {
            let a = r.audio_settings();
            cells.push(fact(l, "format", "Format", r.format_line()));
            cells.push(fact(l, "rate", "Sample rate", medio_tap::khz(r.sample_rate)));
            cells.push(fact(l, "channels", "Channels", a.channels.label().to_owned()));
            cells.push(fact(l, "length", "Length", format::clock(r.seconds)));
            // Fills the second row: four facts each, like a movie's.
            let file = r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            cells.push(fact(l, "file", "File", file.clone()).help(file));
        }
    }
    cells.push(fact(l, "bytes", "Size", format::bytes(r.bytes)));
    cells.push(fact(l, "made", "Recorded", format::full_date(r.created)));
    // Where its file was, for one that isn't there now: one Medio can't read still is.
    let label = if r.gone.is_some_and(|g| !g.there()) { "Last location" } else { "Location" };
    cells.push(match staged {
        Some(dir) => fact(l, "where", label, "Temporary folder".to_owned())
            .label(format!("{label}: temporary folder in {dir}"))
            .help(format!("In a temporary folder in {dir}, until Medio moves it out")),
        None => fact(l, "where", label, crate::library::folder_words(&r.path)).help(r.path.to_string_lossy().into_owned()),
    });
    // Eight facts: four across, or two when the page is narrow, so the rows always fill.
    let grid = el().w_full().equal_columns(cols).gaps(14.0, 16.0);
    l.card().key("facts").padding(16.0).child(grid.children(cells))
}

/// The amber line under a movie's Frame rate: the frames the encoder dropped.
fn dropped_note(r: &Recording) -> Option<String> {
    match r.video.as_ref()?.dropped {
        0 => None,
        1 => Some("1 frame dropped".to_owned()),
        n => Some(format!("{n} frames dropped")),
    }
}

/// The amber line under a movie's Sound: the way to keep it next time, when the encoder turned
/// it all away, or that it skips.
fn sound_note(r: &Recording) -> Option<&'static str> {
    r.video.as_ref()?;
    if r.no_sound() && r.sound_turned_away() {
        Some("The encoder couldn’t keep up. Try a lower frame rate or quality.")
    } else if r.sound_gaps() {
        Some("Skipped in places during recording")
    } else {
        None
    }
}

/// A take Medio found didn't play when it checked, moved out of its stage since (its note there
/// says so with where it is): its page's note, and the Library pill's help. Only what the check
/// knows: not why, as a take Stop saved may not play either.
pub const DOUBTFUL: &str = "Medio couldn’t confirm this recording plays. Its file may be incomplete.";

/// The notes above the player, keyed, in their words: a take that heard nothing, or kept no
/// sound; one stopped early; one that may not play.
fn notes_of(r: &Recording, doubtful: bool, why: Option<&str>) -> Vec<(&'static str, String)> {
    let mut notes = Vec::new();
    if r.silent || r.no_sound() {
        let words = match (r.no_sound(), r.sound_turned_away()) {
            (true, true) => "No sound was saved. Next time, try a lower frame rate or quality.",
            (true, false) => "No sound reached this recording. Nothing played, or Medio can’t hear the Mac yet.",
            (false, true) => "The sound that was saved is silent, and some couldn’t be saved. Next time, try a lower frame rate or quality.",
            (false, false) => "Medio heard only silence in this recording.",
        };
        notes.push(("silent", words.to_owned()));
    }
    if let Some(why) = &r.stopped {
        notes.push(("stopped", format!("Stopped early: {}", format::kept(why, r.seconds))));
    }
    match staged_words(r, doubtful, why) {
        Some(words) => notes.push(("staged", words)),
        None if doubtful && r.gone.is_none() => notes.push(("doubtful", DOUBTFUL.to_owned())),
        None => {}
    }
    notes
}

/// For a take kept in its stage, and there: why, where it's known (`State::unmoved`), and that
/// it plays from a temporary folder, or, where it didn't play when this launch checked it
/// (`doubtful`), that it may not. Its note has Move Again, in place of the toast that said so
/// first, which stays away on its page (`page_says`).
pub fn staged_words(r: &Recording, doubtful: bool, why: Option<&str>) -> Option<String> {
    let meant = crate::library::meant_path(&r.path).filter(|_| r.gone.is_none())?;
    let dir = meant.parent().map(format::tilde).unwrap_or_default();
    Some(match (why, doubtful) {
        (Some(why), true) => format!("{why} Its file may not play. It’s in a temporary folder there."),
        (Some(why), false) => format!("{why} It plays from a temporary folder there."),
        (None, true) => format!("Medio couldn’t move this recording into {dir}, and its file may not play. It’s in a temporary folder there."),
        (None, false) => format!("Medio couldn’t move this recording into {dir}. It plays from a temporary folder there."),
    })
}

/// How tall the notes stand on a page `width` wide, each with the page's 18 pt gap after it:
/// worked out from their words rather than read back, so the page decides the same whether
/// they're shown or have given way. Padding 10 each way and a 1 pt border; across, 14 pt
/// each side, the icon and its 10 pt gap.
/// A note with Move Again gives its words the button and its 10 pt gap, and stands at least the
/// button's 24 pt.
fn notes_room(notes: &[(&'static str, String)], l: &Look, width: f32) -> f32 {
    let measure = (width - 2.0 - 28.0 - 16.0 - 10.0).max(1.0);
    let button = super::move_label_width(l.k.ty.ui_medium, false) + 24.0 + 10.0;
    notes.iter().map(|(key, words)| {
        let (measure, least) = if *key == "staged" { ((measure - button).max(1.0), 24.0) } else { (measure, 16.0) };
        22.0 + rune::text::measure(words, &[], l.k.ty.ui, Some(measure)).1.max(least) + 18.0
    }).sum()
}

fn note(l: &Look, key: &'static str, words: String, action: Option<El>) -> El {
    let k = &l.k;
    row()
        .key(key)
        .w_full()
        .gap(10.0)
        .px(14.0)
        .py(10.0)
        .center_y()
        .radius(k.radius.lg)
        .fill(k.c.warning.bg)
        .border(1.0, k.c.warning.border)
        .role("note")
        .child(icon(&super::WARNING, 16.0).color(k.c.warning.icon))
        .child(text(words).font(k.ty.ui).color(k.c.text_base).wrap().grow(1.0).min_w(0.0))
        .children(action)
}

/// In the player's place, for a take whose file isn't where it was saved: what's wrong, in
/// words, and the two ways on, as a Mac app's "content unavailable" view has them. Locate
/// leads, as finding the file keeps the take; leaving the Library touches nothing on disk.
/// Where the file is in its place but Medio can't read it, what lets it leads instead: Show in
/// Finder, for its Get Info, or Privacy & Security, where macOS keeps Medio out. Where its disk
/// isn't responding, Check Again, then Use Copy where a folder the launch read holds a copy of it,
/// named by its folder: the copy checked as the take's before it plays from there. Locate stays
/// in the File menu and the take's menus.
/// A file chosen for it that's taking a while to check says so in place of its words, which keep
/// their room, so nothing moves; Check Again that found its disk still not responding says so
/// in its words.
fn away(s: &State, r: &Recording, g: Gone, l: &Look) -> El {
    let k = &l.k;
    let checking = s.locating.iter().any(|c| c.id == r.id && c.said);
    let page_words = match g {
        Gone::Quiet if s.still_quiet.as_deref() == Some(r.id.as_str()) => format!("{} Medio will check this recording when the disk responds.", crate::library::still_quiet(&r.path)),
        _ => g.page_words(&r.path),
    };
    let words = text(super::balanced(&page_words, k.ty.ui, 440.0)).key("detail-away-words").font(k.ty.ui).color(k.c.text_muted).align(Align::Center).wrap().w_full();
    let words = match checking {
        false => words,
        true => {
            let status = row()
                .key("detail-checking")
                .gap(8.0)
                .center()
                .role("status")
                .label(crate::state::CHECKING_FILE)
                .live_region(rune::LiveRegion::Polite)
                .child(super::spinner(16.0, k.c.icon_muted).a11y_hidden())
                .child(text(crate::state::CHECKING_FILE).font(k.ty.ui).color(k.c.text_muted).a11y_hidden())
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
            col().w_full().child(words.opacity(0.0).a11y_hidden()).child(status)
        }
    };
    let (locate, remove) = (r.id.clone(), r.id.clone());
    let lead = |label: &str, help: &str| Button::new(label.to_owned()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).help(help.to_owned());
    let lead = match g {
        Gone::Unread => lead("Show in Finder", "Show its file in Finder, to open its Get Info (Space)").on_press_tx(move |s: &mut State, tx| s.reveal_take(&locate, tx)).build(k).key("detail-show"),
        Gone::Blocked => lead("Open System Settings", "Open Privacy & Security › Files & Folders (Space)")
            .on_press_tx(|_: &mut State, tx| {
                let _ = tx.open_url(crate::state::FILES_SETTINGS_URL);
            })
            .build(k)
            .key("detail-privacy"),
        Gone::Quiet => lead("Check Again", "Check whether its disk responds now (Space)").on_press_tx(move |s: &mut State, tx| s.check_again(&locate, tx)).build(k).key("detail-check"),
        _ => lead("Locate Recording…", "Choose where its file is now (Space)").on_press_tx(move |s: &mut State, tx| s.locate(&locate, tx)).build(k).key("detail-locate"),
    };
    let copy = s.copy_of(&r.id).filter(|_| g == Gone::Quiet).map(|c| {
        let id = r.id.clone();
        let dir = c.path.parent().unwrap_or(&c.path);
        let name = dir.file_name().map(|n| crate::format::unbroken(&crate::format::middle(&crate::format::one_line(&n.to_string_lossy()), 20))).unwrap_or_default();
        let label = if name.trim().is_empty() { "Use Copy".to_owned() } else { format!("Use Copy in “{name}”") };
        Button::new(label)
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Regular)
            .help(format!("Play it from the copy in {}, once Medio checks it’s this recording", crate::format::tilde(dir)))
            .on_press_tx(move |s: &mut State, tx| s.use_copy(&id, tx))
            .build(k)
            .key("detail-use-copy")
            .press_on_return()
    });
    l.card()
        .key("detail-away")
        .w_full()
        .px(24.0)
        .pt(28.0)
        .pb(24.0)
        .gap(16.0)
        .items_center()
        .role("group")
        .label(g.short())
        .child(icon(&super::WARNING, 28.0).color(k.c.warning.icon).a11y_hidden())
        .child(
            col()
                .w_full()
                .max_w(440.0)
                .gap(4.0)
                .items_center()
                .child(text(g.short()).key("detail-away-title").font(k.ty.body_medium).color(k.c.text_strong).align(Align::Center).role("heading").level(2))
                .child(words),
        )
        .child(
            // Three where a copy is offered, which wrap to a second line before they'd run out of
            // the card in a narrow window.
            row()
                .w_full()
                .flex_wrap()
                .justify_center()
                .gap(8.0)
                .center_y()
                // Return presses a focused button, as in a Mac window, never the page's Rename.
                .child(lead.press_on_return())
                .children(copy)
                .child(
                    Button::new("Remove from Library")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Regular)
                        .help("Remove it from the Library; nothing on disk changes (⌘⌫)")
                        .on_press(move |s: &mut State| s.trash(&remove))
                        .build(k)
                        .key("detail-remove")
                        .press_on_return(),
                ),
        )
}

/// File Info: the facts folded behind it, at the transport's leading end, its chevron in line
/// with the scrubber's edge. Opened, the page scrolls just far enough to show the first row of
/// facts; closed, back to its top.
fn facts_toggle(s: &State, l: &Look) -> El {
    let k = &l.k;
    let open = s.facts_open;
    row()
        .key("facts-toggle")
        .pin(Some(-8.0), Some(12.0), None, None)
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(k.radius.md)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .focusable(true)
        .keyboard_focus_only()
        .press_on_return()
        .role("button")
        .label("File Info")
        .expanded(open)
        .help(if open { "Hide the file’s format, size and location" } else { "Show the file’s format, size and location" })
        .on_press_tx(|s: &mut State, tx| {
            s.facts_open = !s.facts_open;
            // The picture gives way at once, so the reveal measures the page as it lands rather
            // than mid-spring, when the facts still sit lower and it overshoots; closing is as
            // quick, and goes back to the top, so the round trip leaves the page as it was.
            tx.instant();
            if s.facts_open {
                tx.scroll_into_view("facts-first");
            } else {
                tx.scroll_to_y("detail-scroll", 0.0);
            }
        })
        .child(icon(if open { k.glyph.chevron_down } else { &super::CHEVRON_RIGHT }, 12.0).color(k.c.icon_muted))
        .child(text("File Info").font(k.ty.ui_medium).color(k.c.text_base).a11y_hidden())
}

/// How much taller those amber lines make their row of facts, in a card `width` wide with
/// `cols` columns: they wrap in a narrow column, so they're measured, not guessed.
fn notes_extra(r: &Recording, l: &Look, cols: usize, width: f32) -> f32 {
    let column = ((width - 32.0 - 16.0 * (cols - 1) as f32) / cols as f32).max(1.0);
    let notes = [dropped_note(r), sound_note(r).map(str::to_owned)];
    notes.into_iter().flatten().map(|n| 3.0 + rune::text::measure(&n, &[], l.k.ty.text_xsmall, Some(column)).1).fold(0.0, f32::max)
}

/// Space or Return activates, as on any button.
fn round_button(l: &Look, key: &str, size: f32, label: &str, help: &str, f: impl Fn(&mut State) + 'static) -> El {
    let k = &l.k;
    el().key(key.to_owned())
        .size(size, size)
        .radius(size / 2.0)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .press_scale(0.94)
        .role("button")
        .label(label.to_owned())
        .help(help.to_owned())
        .focusable(true)
        .keyboard_focus_only()
        .press_on_return()
        .on_press(move |s: &mut State| f(s))
}

fn skip(l: &Look, glyph: &'static rune::Icon, key: &str, label: &str, help: &str, f: impl Fn(&mut State) + 'static) -> El {
    let k = &l.k;
    round_button(l, key, 44.0, label, help, f)
        .child(icon(glyph, 30.0).color(k.c.icon_muted).absolute(7.0, 7.0))
        .child(
            text("15")
                .font(rune::TextStyle::new(9.5, 700.0).features("'tnum' 1"))
                .color(k.c.text_muted)
                .align(Align::Center)
                .w(44.0)
                .absolute(0.0, 15.5)
                .a11y_hidden(),
        )
}

/// The picture of a screen recording, or its placeholder before the first frame.
fn picture(s: &State, r: &Recording, l: &Look, tall: f32) -> El {
    let k = &l.k;
    let v = r.video.as_ref().expect("a screen recording");
    let ratio = if v.height > 0 { v.width as f32 / v.height as f32 } else { 16.0 / 10.0 };
    // As tall as the page leaves room for, so the transport stays on screen under it.
    let frame = el()
        .key("detail-movie")
        .w_full()
        .max_w(tall * ratio)
        .aspect_ratio(ratio)
        .radius(k.radius.md)
        .clip_rounded(k.radius.md)
        .fill(rune::Color::BLACK);
    let framed = |e: El| row().key("detail-movie-row").w_full().justify_center().child(e);
    framed(match s.playback.as_ref().filter(|p| p.id == r.id) {
        Some(p) if !s.demo => frame.video(&p.player, rune::SurfaceFit::Fit).role("image").label(format!("{} picture", r.title)),
        _ => frame.role("image").label(format!("{} picture, {} by {}", r.title, v.width, v.height)).child(
            col()
                .a11y_hidden()
                .w_full()
                .h_full()
                .center()
                .gap(8.0)
                .child(icon(&MOVIE, 34.0).color(rune::Color::WHITE.alpha(0.5)))
                .child(text(format!("{} × {}", v.width, v.height)).font(l.tnum(12.0, 500.0)).color(rune::Color::WHITE.alpha(0.55))),
        ),
    })
}

pub fn view(s: &State, r: &Recording, l: &Look, handed: bool, cx: &mut Cx<State>) -> El {
    let k = &l.k;
    let playing = s.playing(&r.id);
    let time = match s.scrub {
        Some(f) => r.seconds * f as f64,
        None => s.play_time(&r.id).min(r.seconds),
    };
    let fraction = if r.seconds > 0.0 { (time / r.seconds) as f32 } else { 0.0 };
    let gone = r.gone;

    let width = cx.layout_with("detail-header", |h| h[2]).unwrap_or(super::COLUMN);
    let cols = if cx.layout_with("page", |p| p[2] < 680.0).unwrap_or(false) { 2 } else { 4 };
    // A movie's picture and its facts share the page; when both can't show, the facts fold.
    // Folded and open, the picture and strip give a little so the first facts show beside the title.
    // How much the amber lines under Frame rate and Sound add to their row of facts: the first,
    // four across, or the second, two across.
    let doubtful = s.doubtful.contains(&r.id);
    let why = s.unmoved_why(&r.id);
    let notes = notes_of(r, doubtful, why);
    let notes_h = notes_room(&notes, l, width);
    let extra = notes_extra(r, l, cols, width);
    let first_extra = if cols == 4 { extra } else { 0.0 };
    // A toast at the page's foot. The scroll ends at its top, so nothing runs under it or beside
    // it, and what the page holds makes room above it: a movie's picture, or a sound's waveform,
    // gives way so the transport stays 12 pt clear. Its room as last laid out, and its height in
    // full and bare, worked out (the same where it can't go bare).
    let toast = s.toast_room.get();
    let page_h = cx.layout_with("page", |p| p[3]);
    let shown = s.notices_shown().find(|(n, _)| !super::page_says(s, n, false)).filter(|_| toast > 0.0 && gone.is_none() && page_h.is_some());
    let (full, bare_h, opened) = shown.map_or((toast, toast, toast), |(n, _)| super::toast_heights(s, n, l, cx));
    // What the picture or the waveform has under a toast `t` tall, with the notes or without.
    let trim = s.trimming(&r.id);
    let trim_room = if trim.is_some() { TRIM_ROOM } else { 0.0 };
    let left = |t: f32, notes: f32| page_h.map_or(f32::MAX, |p| p - t - notes - trim_room - if r.is_video() { PICTURE_ROOM } else { AUDIO_ROOM });
    let least = if r.is_video() { PICTURE_LEAST } else { WAVE_MIN };
    // The first that leaves the picture or waveform its least: the toast in full, then bare (its
    // words in its tooltip and behind Details), then each with the notes giving way to badges in
    // the header. Past all that, the page scrolls above the toast.
    let (bare, quiet) = match shown {
        None => (false, false),
        Some(_) => [(false, false), (true, false), (false, true), (true, true)]
            .into_iter()
            .find(|&(b, q)| left(if b { bare_h } else { full }, if q { 0.0 } else { notes_h }) >= least)
            .unwrap_or((true, true)),
    };
    s.scope.bare_toast.set(bare);
    // What the page makes room for: the toast in the form it takes, bare with its words opened
    // where Details has opened them. Its form is chosen closed, so opening them doesn't change it.
    let open = shown.is_some_and(|(n, _)| super::details_open(s, n));
    let toast_h = if shown.is_some() { if bare { if open { opened } else { bare_h } } else { full } } else { toast };
    let quiet = quiet && notes_h > 0.0;
    let notes_h = if quiet { 0.0 } else { notes_h };

    let drag = r.id.clone();
    let header = row()
        .key("detail-header")
        .w_full()
        .gap(14.0)
        .center_y()
        .child(
            // A movie shows its first frame, as its Library row does. Only the take's own file is
            // dragged: one moved or replaced since isn't.
            super::library::tile(s, l, r, 48.0)
                .key("detail-tile")
                .opacity(if gone.is_some() { 0.5 } else { 1.0 })
                .role("img")
                .label(if gone.is_some() { r.source.clone() } else { format!("{}, drag to share the file", r.source) })
                .cursor(if gone.is_some() { rune::Cursor::Default } else { rune::Cursor::Grab })
                .help(match gone {
                    Some(g) if g.there() => "Medio can’t read its file to drag it",
                    Some(_) => "Its file isn’t here to drag",
                    None => "Drag the file into Finder, Mail or Messages",
                })
                .drag_out(move |s: &State| s.take_file(&drag).map(|path| DragItem::new().file(path))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                // Cut short by its column (as it was drawn last), its tooltip has it in full.
                .child(title(s, r, l, handed, cx.layout_with("detail-title", |t| t[2]).is_some_and(|w| rune::text::measure(&r.title, &[], TITLE, None).0 > w + 0.5)))
                // When, how long and how big are in the facts below; the header says where from,
                // and what the file lacks, as its Library row and card do, unless a note above
                // the player says it in words. Notes that gave way to a toast leave a badge here.
                .child(
                    row()
                        .gap(6.0)
                        .min_w(0.0)
                        .center_y()
                        .child(text(r.source.clone()).font(k.ty.small).color(k.c.text_muted).shrink().min_w(0.0).truncate())
                        .children(r.sound_badge().filter(|_| quiet || !(r.silent || r.no_sound())).map(|(badge, why)| badge_of(l, "detail-badge", badge, why.to_owned())))
                        .children(r.stopped.as_ref().filter(|_| quiet).map(|why| badge_of(l, "detail-stopped", "Stopped early", format!("Stopped early: {}", format::kept(why, r.seconds)))))
                        // Given way, Move Again is in the File menu and the take’s menu. One that
                        // may not play says that first, as its Library row does.
                        .children(notes_of(r, doubtful, why).into_iter().filter(|_| quiet).find_map(|(key, words)| match key {
                            "staged" if doubtful => Some(badge_of(l, "detail-staged", "May not play", words)),
                            "staged" => Some(badge_of(l, "detail-staged", "Temporary folder", words)),
                            "doubtful" => Some(badge_of(l, "detail-doubtful", "May not play", words)),
                            _ => None,
                        })),
                ),
        );

    let mut page = col().key("detail-page").w_full().max_w(WIDE).gap(18.0).child(header);
    for (key, words) in notes.into_iter().filter(|_| !quiet) {
        let action = (key == "staged").then(|| if s.is_moving(&r.id) { super::moving(&l.k, ControlSize::Regular, false, s.moving_for(&r.id)).key("detail-move") } else { move_again(r, l, s.move_just_answered(&r.id)) });
        page = page.child(note(l, key, words, action));
    }
    // The scroll ends at a toast's top; under its last child, the page's 32 pt foot margin, or
    // 12 pt over the toast. A spacer, since the scroll's extent ends at its last child.
    let end = if toast > 0.0 { 12.0 } else { 32.0 };
    // What a toast's opened Details scrolls into sight: the player, and where the header can't
    // show whole above it (clear of the 16 pt fade under the toolbar), on to the header's foot,
    // as File Info does, with the page's end let out to reach it. The page names the take in one
    // place: its heading, whole, or the toolbar. Measured from the page's own spacing and the
    // scroll's height, so it's the same at any scroll; and from the player's top, which stays
    // put as the picture gives way to the toast or takes the header's room back, so the reveal
    // lands where it settles.
    let player_at = cx.layout_with("player", |r| [r[1], r[1] + r[3]]);
    let reach = if open && gone.is_none() {
        player_at.zip(cx.layout_with("detail-header", |r| [r[1], r[1] + r[3]])).zip(cx.layout_with("detail-scroll", |r| r[3])).and_then(|(([top, foot], [head, header_foot]), view)| {
            (foot - head + 16.0 > view && foot - header_foot < view).then(|| (view - (top - header_foot)).round())
        })
    } else {
        None
    };
    let end = end + player_at.zip(cx.layout_with("detail-end", |r| r[1])).map_or(0.0, |([top, foot], end_top)| (reach.map_or(foot, |reach| top + reach) - end_top - end).max(0.0).round());
    let scroll = |page: El| {
        let scroll = col()
            .key("detail-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            // Scrolled, the picture and the facts fade at the toolbar and at the scroll's foot
            // rather than end in a cut, as the Library's rows do. Under the toolbar only once the
            // title has gone up to it: until then the title's letters would fade at their tops
            // on the way, and the fade comes in the same step the title goes over.
            .scroll_fade(if s.title_handed.get() { rune::ScrollFade::strength(16.0) } else { rune::ScrollFade::strength(16.0).end_only() })
            // What focus brings into view stops clear of those fades, so a control Tabbed to
            // shows whole rather than half under the toolbar's or the foot's.
            .scroll_margin(16.0)
            .items_center()
            .px(28.0)
            .pt(18.0)
            .child(page)
            .child(el().key("detail-end").w_full().h(end).a11y_hidden());
        col().key("detail").w_full().h_full().min_h(0.0).child(scroll).children((toast > 0.0).then(|| el().key("detail-foot").w_full().h(toast + 20.0).a11y_hidden()))
    };
    // Over a toast, the facts show at least their padding and their first row, labels and values,
    // clear of the 16 pt fade at the scroll's foot, or start at that foot, rather than show a
    // sliver of a card, or labels over cut values, at the toast's edge, on a take's page as on
    // one whose file is away: worked out from what's above them, which the facts' margin doesn't
    // move, so it's the same at any scroll.
    let first = FIRST - 12.0 + first_extra + 16.0;
    let sliver = |above: &'static str, cx: &mut Cx<State>| {
        if toast > 0.0 {
            cx.layout_with(above, |r| r[1] + r[3]).zip(cx.layout_with("detail-header", |r| r[1])).zip(cx.layout_with("detail-scroll", |r| r[3])).map_or(0.0, |((foot, head), view)| {
                let shown = (view - 18.0 - (foot - head) - 18.0).round();
                if shown > 0.0 && shown < first { shown } else { 0.0 }
            })
        } else {
            0.0
        }
    };
    if let Some(g) = gone {
        // Nothing to play: what's wrong and the ways on, then the facts, whole.
        let gap = sliver("detail-away", cx);
        return scroll(page.child(away(s, r, g, l)).child(facts(r, l, cols).mt(gap)));
    }

    // Where opened Details scroll the header away, the picture, or the waveform, takes back its
    // room and the gap under it, so the transport stays as clear of the words as it was of the
    // closed toast rather than leave a gap where the header was. Not with File Info open: its
    // first row of facts has that room.
    let back = if reach.is_some() && !s.facts_open { cx.layout_with("detail-header", |r| r[3]).map_or(0.0, |h| h + 18.0) } else { 0.0 };
    let (tall, folded, side) = if let Some(v) = &r.video {
        // A toast at the page's foot takes its share too.
        let room = PICTURE_ROOM + notes_h + toast_h + trim_room;
        let facts_room = extra + if cols == 2 { FACTS_ROOM_NARROW } else { FACTS_ROOM };
        let open = s.facts_open;
        // Under a note the folded picture gives a little more, and under a toast more again, so
        // the transport stays in sight, and clear of the toast.
        let least = if toast > 0.0 { PICTURE_LEAST } else if notes_h > 0.0 { PICTURE_MIN_OPEN } else { PICTURE_MIN };
        let (tall, folded) = page_h
            .map(|p| {
                let fit = p - room - facts_room;
                if fit >= PICTURE_FIT {
                    (fit.min(PICTURE_MAX).round(), false)
                } else if open {
                    ((p - room + (STRIP_H - STRIP_H_OPEN) - OPENED_ROOM - first_extra).clamp(least.min(PICTURE_MIN_OPEN), PICTURE_MAX).round(), true)
                } else {
                    ((p - room + back).clamp(least, PICTURE_MAX).round(), true)
                }
            })
            .unwrap_or((PICTURE_MIN, true));
        // Wide, the facts go beside the player where the picture shows bigger so: a tall
        // recording, or a short window, whose picture the height under it holds back. Measured
        // from the column and the page, which this choice doesn't change, so it never flips.
        let ratio = if v.height > 0 { v.width as f32 / v.height as f32 } else { 16.0 / 10.0 };
        let shown = |tall: f32, inner: f32| {
            let w = inner.min(tall * ratio).max(0.0);
            w * w / ratio
        };
        let beside = page_h.map(|p| (p - room).min(PICTURE_MAX).round()).filter(|&t| {
            let inner = width - SIDE_W - SIDE_GAP - 40.0;
            t >= SIDE_LEAST && inner >= SIDE_INNER && shown(t, inner) > 1.1 * shown(tall, width - 40.0)
        });
        match beside {
            Some(t) => (t, false, true),
            None => (tall, folded, false),
        }
    } else {
        (0.0, false, false)
    };
    // Said for the keyboard: focus handed back to File Info goes there only while it shows.
    s.facts_folded.set(folded);
    let levels: Arc<[f32]> = r.levels().into();
    // Trimming's buttons in two rows where they don't fit one across the player: chosen from the
    // player's width, once the facts have chosen their place, and never choosing it, so it never
    // flips. The picture, or the waveform under a toast, gives the second row its room.
    let inner = width - 40.0 - if side { SIDE_W + SIDE_GAP } else { 0.0 };
    let (tools_w, actions_w) = trim_row_widths(r, l);
    let split = trim.is_some() && inner < tools_w + TRIM_STATUS_LEAST + actions_w;
    // What the status between them has, to say as much as fits.
    let status_w = inner - tools_w - if split { 0.0 } else { actions_w };
    let tall = if split { (tall - TRIM_SPLIT_ROOM).max(PICTURE_LEAST.min(tall)) } else { tall };
    let (h, sound) = match (&r.video, page_h) {
        (Some(v), _) => (if folded && s.facts_open { STRIP_H_OPEN } else { STRIP_H }, v.sound),
        (None, Some(p)) if toast > 0.0 => {
            let split_room = if split { TRIM_SPLIT_ROOM } else { 0.0 };
            ((p - toast_h - notes_h - trim_room - split_room - AUDIO_ROOM + back).clamp(WAVE_MIN, WAVE_H).floor(), true)
        }
        (None, _) => (WAVE_H, true),
    };
    let wave = if sound {
        Wave::new(levels, l.wave_rest).played(fraction, l.wave_played, Some(k.c.text_strong)).build().w_full().h_full().a11y_hidden()
    } else {
        // A picture-only take: a plain track with the playhead.
        el().w_full().h_full().child(el().w_full().h(4.0).radius(2.0).fill(l.wave_rest).absolute(0.0, h / 2.0 - 2.0)).child(
            el().w_full().h(4.0).absolute(0.0, h / 2.0 - 2.0).child(el().h_full().w_frac(fraction).radius(2.0).fill(l.wave_played)),
        )
    };
    let bar_w = cx.layout_with("detail-wave", |r| r[2]).unwrap_or((width - 40.0 - if side { SIDE_W + SIDE_GAP } else { 0.0 }).max(1.0));
    let scrubber = match trim {
        Some(t) => trim_bar(r, l, t, wave, [bar_w, h], time),
        None => scrubber(r, wave, h, time),
    };
    let times = row()
        .key("detail-times")
        .w_full()
        .justify_between()
        .a11y_hidden()
        .child(text(format::clock(time)).font(l.tnum(12.0, 500.0)).color(k.c.text_muted))
        .child(match trim {
            // Trimming, how long it was and how long it will be.
            Some(t) if t.edit.changed() => text(format!("{} → {}", format::clock(r.seconds), format::clock(t.edit.kept()))).font(l.tnum(12.0, 600.0)).color(k.c.text_base).align(Align::End),
            Some(_) => text(format::clock(r.seconds)).font(l.tnum(12.0, 500.0)).color(k.c.text_faint).align(Align::End),
            None => text(format!("−{}", format::clock((r.seconds - time).max(0.0)))).font(l.tnum(12.0, 500.0)).color(k.c.text_faint).align(Align::End),
        });

    let (back, play, fwd) = (r.id.clone(), r.id.clone(), r.id.clone());
    let play_label = if playing { format!("Pause {}", r.title) } else { format!("Play {}", r.title) };
    // One Medio found didn't play when it checked says it tries, as its note says it may not.
    let play_help = match (playing, s.doubtful.contains(&r.id)) {
        (true, _) => "Pause (Space)",
        (false, true) => "Try playing it (Space): its file may not play",
        (false, false) => "Play (Space)",
    };
    let play_button = round_button(l, "detail-play", 52.0, &play_label, play_help, move |s| s.toggle_play(&play))
        .fill(k.c.text_strong)
        .hover_fill(k.c.text_base)
        .child(
            row().size(52.0, 52.0).center().child(if playing { icon(&PAUSE, 20.0).color(k.c.page) } else { icon(&PLAY, 20.0).color(k.c.page) }),
        );
    // File Info, where the facts fold, sits at the transport's leading end: inside the player, so
    // it's never below a toast, and after the transport in Tab order. Not while trimming, which
    // closes it: the row under the transport is the trim's.
    let transport = row()
        .key("transport")
        .w_full()
        .center()
        .gap(22.0)
        .child(skip(l, &BACK, "detail-back", "Back 15 seconds", "Back 15 seconds (⇧←)", move |s| s.skip(&back, -SKIP)))
        .child(play_button)
        .child(skip(l, &FORWARD, "detail-forward", "Forward 15 seconds", "Forward 15 seconds (⇧→)", move |s| s.skip(&fwd, SKIP)))
        .children((folded && trim.is_none()).then(|| facts_toggle(s, l)));

    let mut player = l.card().key("player").px(20.0).pt(if r.is_video() { 20.0 } else { 26.0 }).pb(18.0).gap(10.0);
    if r.is_video() {
        player = player.child(picture(s, r, l, tall).mb(6.0));
    }
    let player = player.child(scrubber).child(times).child(transport).children(trim.map(|t| trim_actions(s, r, l, t, split, status_w)));
    let reveal = match reach {
        Some(reach) => el().pin(Some(0.0), Some(reach - 1.0), None, None),
        None => el().pin(Some(0.0), None, None, Some(0.0)),
    };
    let reveal = reveal.key("player-reveal").size(1.0, 1.0).inert().a11y_hidden();

    let player = col().child(player).child(reveal);
    if side {
        // The facts one to a row, beside the player and level with its top.
        return scroll(page.child(row().key("detail-side").w_full().gap(SIDE_GAP).items_start().child(player.grow(1.0).min_w(0.0)).child(facts(r, l, 1).w(SIDE_W).min_w(SIDE_W))));
    }
    page = page.child(player.w_full());
    if !folded {
        let gap = sliver("player", cx);
        page = page.child(facts(r, l, cols).mt(gap));
    } else if s.facts_open {
        // What opening reveals, from the card's top: its padding, the first row of facts (taller
        // by an amber line under it, four across) and 12 pt under it.
        // Where that would leave a sliver of the header under the toolbar (a short window, with a
        // toast's room taken), it goes on to the header's foot: the page shows all of the header
        // or none of it, and the toolbar names the take.
        let base = FIRST + first_extra;
        let past = cx.layout_with("facts-first", |r| r[1]).zip(cx.layout_with("detail-scroll", |r| [r[1], r[1] + r[3]])).zip(cx.layout_with("detail-header", |r| r[1] + r[3])).map_or(0.0, |((top, [view_top, view_foot]), header_foot)| {
            // Brought into view 16 pt clear of the fade at the scroll's foot.
            let need = top + base + 16.0 - view_foot;
            let header = header_foot - view_top;
            if need > 0.5 && need < header { header - need } else { 0.0 }
        });
        let first = el().key("facts-first").pin(Some(0.0), Some(0.0), None, None).size(1.0, base + past).inert().a11y_hidden();
        page = page.child(col().w_full().child(facts(r, l, cols)).child(first));
    }
    scroll(page)
}

/// The scrubber: drag to play from anywhere, ← and → for 5 s.
fn scrubber(r: &Recording, wave: El, h: f32, time: f64) -> El {
    let (id, step_id) = (r.id.clone(), r.id.clone());
    el().key("detail-wave")
        .w_full()
        .h(h)
        .cursor(rune::Cursor::Pointer)
        .role("slider")
        .label("Playback position")
        .a11y_value(format!("{} of {}", format::spoken(time), format::spoken(r.seconds)))
        .range_value(time, 0.0, r.seconds.max(0.001))
        .help("Drag to scrub; ← and → move 5 seconds")
        .on_step(move |s: &mut State, by: i32, _| s.skip(&step_id, by as f64 * NUDGE))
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
        .child(wave)
}

/// Trimming, the scrubber is the trim bar, `w` × `h`: a yellow frame around what's kept, with a
/// handle at each end to drag; what's left out at either end, and each part cut, dimmed under
/// it; each part at another speed tinted, with its speed. A drag across it chooses a part, which
/// ⌫ cuts out or Speed plays faster or slower; a click moves the playhead.
fn trim_bar(r: &Recording, l: &Look, t: &crate::trim::Trim, wave: El, [w, h]: [f32; 2], time: f64) -> El {
    let k = &l.k;
    let length = t.edit.length.max(0.001);
    let px = |t: f64| ((t / length).clamp(0.0, 1.0) as f32 * w).round();
    let (sx, ex) = (px(t.edit.start), px(t.edit.end));
    let (yr, yg, yb) = TRIM_YELLOW;
    let yellow = super::srgb(yr, yg, yb);
    let shade = l.card.alpha(0.74);
    let band = |x: f32, bw: f32| el().pin(Some(x), Some(0.0), None, None).size(bw.max(0.0), h).fill(shade).inert();
    let saving = t.saving.is_some();
    let cursor = match (saving, t.marking.is_some()) {
        (true, _) => rune::Cursor::Default,
        (false, true) => rune::Cursor::Crosshair,
        (false, false) => rune::Cursor::Pointer,
    };
    let mut bar = el()
        .key("detail-wave")
        .w_full()
        .h(h)
        .cursor(cursor)
        .role("slider")
        .label("Trim")
        .a11y_value(format!(
            "Keeps {} to {}, {} of {}{}{}; playhead at {}",
            format::spoken(t.edit.start),
            format::spoken(t.edit.end),
            format::spoken(t.edit.kept()),
            format::spoken(r.seconds),
            match t.edit.cuts_shown().count() {
                0 => String::new(),
                1 => ", 1 part cut".to_owned(),
                n => format!(", {n} parts cut"),
            },
            match t.edit.speeds_shown().count() {
                0 => String::new(),
                1 => ", 1 part at another speed".to_owned(),
                n => format!(", {n} parts at other speeds"),
            },
            format::spoken(time),
        ))
        .range_value(time, 0.0, r.seconds.max(0.001))
        .help("Drag the yellow ends, or press I and O at the playhead. To choose a part, drag across it, or press X and click where it starts and where it ends (or press Return at the playhead for each). Then press ⌫ to cut it out, or choose a speed for it.")
        .child(wave)
        .child(band(0.0, sx))
        .child(band(ex, w - ex));
    if !saving {
        let (id, step_id) = (r.id.clone(), r.id.clone());
        bar = bar
            .on_step(move |s: &mut State, by: i32, _| s.skip(&step_id, by as f64 * NUDGE))
            .on_drag(move |s: &mut State, d: &mut Drag, _| s.trim_drag(&id, None, d.phase, [d.x, d.start_x, d.dx, d.w], d.cancelled()));
        // Marking, where a click would mark follows the pointer.
        if t.marking.is_some() {
            let (over_id, left_id) = (r.id.clone(), r.id.clone());
            bar = bar
                .on_pointer_move_local(move |s: &mut State, p, _| s.trim_over(&over_id, Some([p.x, p.w])))
                .on_hover_change(move |s: &mut State, inside, _| if !inside { s.trim_over(&left_id, None) });
        }
    }
    // Each part at another speed: tinted, an edge along its top, its speed in it where there's
    // room. Under the cuts, which dim what of it is cut.
    let tint = k.c.info.icon;
    for p in t.edit.speeds_shown() {
        let (ax, bx) = (px(p.start), px(p.end));
        let pw = (bx - ax).max(2.0);
        let said = speed_label(p.rate);
        bar = bar.child(
            el().pin(Some(ax), Some(0.0), None, None)
                .size(pw, h)
                .fill(tint.alpha(0.16))
                .inert()
                .child(el().pin(Some(0.0), Some(0.0), Some(0.0), None).h(2.0).fill(tint.alpha(0.9)))
                .children((pw >= 30.0).then(|| {
                    text(said).font(l.tnum(10.0, 600.0)).color(k.c.info.fg).px(4.0).py(0.5).radius(3.0).fill(k.c.info.bg).pin(Some(4.0), Some(5.0), None, None)
                })),
        );
    }
    // Each part cut: dimmed, its edges marked, the scissors in it where there's room.
    for (a, b) in t.edit.cuts_shown() {
        let (ax, bx) = (px(a), px(b));
        let cw = (bx - ax).max(2.0);
        bar = bar.child(
            el().pin(Some(ax), Some(0.0), None, None)
                .size(cw, h)
                .fill(shade)
                .inert()
                .child(el().pin(Some(0.0), Some(0.0), None, None).size(1.5, h).fill(yellow.alpha(0.9)))
                .child(el().pin(None, Some(0.0), Some(0.0), None).size(1.5, h).fill(yellow.alpha(0.9)))
                .children((cw >= 18.0).then(|| row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().child(icon(&SCISSORS, 12.0).color(k.c.text_muted)))),
        );
    }
    // The part chosen, to cut or give a speed.
    if let Some((a, b)) = t.chosen {
        let (ax, bx) = (px(a), px(b));
        bar = bar.child(el().pin(Some(ax), Some(0.0), None, None).size((bx - ax).max(1.0), h).fill(yellow.alpha(0.22)).border(1.0, yellow.alpha(0.85)).radius(3.0).inert());
    }
    // The frame, and the playhead in it.
    bar = bar
        .child(el().pin(Some(sx), Some(0.0), None, None).size((ex - sx).max(HANDLE * 2.0), h).border(2.0, yellow).radius(5.0).inert())
        .child(el().pin(Some((px(time) - 1.0).clamp(0.0, (w - 2.0).max(0.0))), Some(0.0), None, None).size(2.0, h).radius(1.0).fill(k.c.text_strong).inert());
    // Marking: where the part starts, once marked, a flag at its top, over the playhead a click
    // brings there, and the part as far as the pointer; before that, where a click would mark.
    let mark = |x: f32, alpha: f32| {
        let x = x.clamp(1.0, (w - 1.0).max(1.0));
        el().pin(Some(x - 4.0), Some(0.0), None, None)
            .size(8.0, h)
            .inert()
            .child(el().pin(Some(3.0), Some(0.0), None, None).size(2.0, h).radius(1.0).fill(yellow.alpha(alpha)))
            .child(el().pin(Some(0.0), Some(0.0), None, None).size(8.0, 6.0).radius(2.0).fill(yellow.alpha(alpha)))
    };
    match (t.marking, t.over) {
        (Some(Some(a)), over) => {
            if let Some(o) = over {
                let (ax, bx) = (px(a.min(o)), px(a.max(o)));
                bar = bar.child(el().pin(Some(ax), Some(0.0), None, None).size((bx - ax).max(1.0), h).fill(yellow.alpha(0.14)).border(1.0, yellow.alpha(0.5)).radius(3.0).inert());
            }
            bar = bar.child(mark(px(a), 1.0));
        }
        (Some(None), Some(o)) => bar = bar.child(mark(px(o), 0.6)),
        _ => {}
    }
    // The handles, over all of it, each moving its end as far as it's dragged.
    let handle = |start: bool| {
        let x = if start { sx } else { (ex - HANDLE).max(sx + HANDLE) };
        let id = r.id.clone();
        let knob = el().pin(Some(0.0), Some(0.0), None, None)
            .size(HANDLE, h)
            .radius(4.0)
            .fill(yellow)
            .child(row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().child(el().size(2.0, (h * 0.36).clamp(8.0, 22.0)).radius(1.0).fill(rune::Color::BLACK.alpha(0.45))));
        let grip = el().key(if start { "trim-start" } else { "trim-end" })
            .pin(Some(x), Some(0.0), None, None)
            .size(HANDLE, h)
            .a11y_hidden()
            .child(knob);
        match saving {
            true => grip.inert(),
            false => grip
                .cursor(rune::Cursor::ResizeEw)
                .on_drag(move |s: &mut State, d: &mut Drag, _| s.trim_drag(&id, Some(start), d.phase, [d.x, d.start_x, d.dx, w], d.cancelled())),
        }
    };
    bar.child(handle(true)).child(handle(false))
}

/// "2×", "0.5×": a speed as the bar and its menu say it.
pub fn speed_label(rate: f64) -> String {
    if rate.fract() == 0.0 { format!("{}×", rate as i64) } else { format!("{rate}×") }
}

/// How wide trimming's buttons are at their widest, each group with its gaps to the status
/// between them: Cut, Speed and Size before it, and Cancel, Replace and Save as New Take after.
/// Measured, so it's known before the row is laid out. Size always says just that, so the row
/// fits in one line in the window Medio opens at, with the status saying what's chosen.
fn trim_row_widths(r: &Recording, l: &Look) -> (f32, f32) {
    let k = &l.k;
    let m = k.metrics.button.unwrap_or_else(|| rune_kit::ButtonMetrics::kit(k)).get(ControlSize::Regular);
    let wide = |label: &str| rune::text::measure(label, &[], k.ty.ui_medium, None).0.ceil();
    let button = |label: &str, icon: bool| 2.0 * m.padding_x + if icon { m.icon + 6.0 } else { 0.0 } + wide(label);
    let mut tools = vec![button("Cut…", true), button("Speed", true)];
    if r.is_video() || !r.sound_shrinks().is_empty() {
        tools.push(button("Size", true));
    }
    let actions = [button("Cancel", false), button("Replace", false), button("Save as New Take", false)];
    let row = |all: &[f32]| all.iter().sum::<f32>() + 8.0 * all.len() as f32;
    (row(&tools), row(&actions))
}

/// What trimming says before anything's chosen, as much of it as fits in `room`.
fn trim_hint(l: &Look, room: f32) -> &'static str {
    const SAID: [&str; 3] = ["Drag an end, or press X to mark a part", "Drag an end, or X to mark a part", "Press X to mark a part"];
    SAID.into_iter().find(|said| rune::text::measure(said, &[], l.k.ty.small, None).0 <= room).unwrap_or(SAID[2])
}

/// Trimming, under the transport: Cut and Speed for the part chosen, Size for a movie or a sound,
/// what to do, and Cancel, Replace and Save as New Take, the default, as Return presses it. Saving, how
/// far it is. `split`: the last three in a row of their own, trailing, under the rest. `room`: the
/// status's width, for its hint.
fn trim_actions(s: &State, r: &Recording, l: &Look, t: &crate::trim::Trim, split: bool, room: f32) -> El {
    let k = &l.k;
    let changed = t.edit.changed();
    let saving = t.saving;
    let button = |label: &str, variant: ButtonVariant, help: &str| Button::new(label.to_owned()).variant(variant).control_size(ControlSize::Regular).help(help.to_owned());
    let status = match (saving, t.chosen) {
        (None, _) if t.marking.is_some() => {
            let said = match t.marking {
                Some(Some(a)) => format!("From {} · click where it ends", format::clock(a)),
                _ => "Click where the part starts".to_owned(),
            };
            row().min_w(0.0).shrink().role("status").child(text(said).font(l.tnum(12.0, 500.0)).color(k.c.text_base).truncate())
        }
        (Some((done, replace)), _) => row()
            .gap(6.0)
            .center_y()
            .min_w(0.0)
            .shrink()
            .role("status")
            .label(format!("Saving the trimmed take, {}%", (done * 100.0).round()))
            .child(super::spinner(14.0, k.c.icon_muted).a11y_hidden())
            .child(
                text(format!("{} {}%", if replace { "Replacing…" } else { "Saving…" }, (done * 100.0).round()))
                    .font(l.tnum(12.0, 500.0))
                    .color(k.c.text_muted)
                    .truncate()
                    .a11y_hidden(),
            ),
        (None, Some((a, b))) => {
            let said = match t.edit.rate_of(a, b).filter(|&r| r != 1.0) {
                Some(r) => format!("{} chosen · plays at {}", format::clock(b - a), speed_label(r)),
                None => format!("{} chosen · ⌫ cuts it", format::clock(b - a)),
            };
            row().min_w(0.0).shrink().child(text(said).font(l.tnum(12.0, 500.0)).color(k.c.text_muted).truncate())
        }
        // At another speed somewhere, it says how long the take will play; made smaller, what
        // it's made.
        (None, None) if t.edit.encodes() => {
            let mut said = Vec::new();
            if t.edit.retimed() {
                said.push(format!("Plays in {}", format::clock(t.edit.kept())));
            }
            if !t.edit.shrink.is_none() {
                said.push(shrunk(s, r, t));
            }
            let said = said.join(" · ");
            row().min_w(0.0).shrink().role("status").help(said.clone()).child(text(said).font(l.tnum(12.0, 500.0)).color(k.c.text_muted).truncate())
        }
        (None, None) => row().min_w(0.0).shrink().child(text(trim_hint(l, room)).font(k.ty.small).color(k.c.text_faint).truncate()),
    };
    let busy = saving.is_some();
    let tools = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child({
            // With a part chosen, Cut cuts it; without, it marks one, and marking, stops.
            let (label, help) = match (t.chosen, t.marking) {
                (Some(_), _) => ("Cut", "Cut out the part chosen (⌫)"),
                (None, Some(_)) => ("Cut…", "Stop marking (Esc)"),
                (None, None) => ("Cut…", "Mark a part to cut: click where it starts and where it ends (X)"),
            };
            button(label, ButtonVariant::Neutral, help)
                .icon(&SCISSORS)
                .state(if t.marking.is_some() { rune_kit::State::Pressed } else { rune_kit::State::Rest })
                .disabled(busy)
                .on_press(|s: &mut State| {
                    if !s.trim_cut() {
                        s.trim_toggle_marking();
                    }
                })
                .build(k)
                .press_on_return()
                .key("trim-cut")
        })
        .child(speed_button(l, t))
        .children(size_button(s, r, l, t).or_else(|| sound_size_button(r, l, t)))
        .child(status.grow(1.0));
    let actions = [
        button("Cancel", ButtonVariant::Ghost, "Leave it as it was (Esc)").disabled(busy).on_press_tx(|s: &mut State, tx| s.cancel_trim(tx)).build(k).press_on_return().key("trim-cancel"),
        button("Replace", ButtonVariant::Neutral, "Save the trimmed take in this one’s place: this one goes to the Trash, and ⌘Z brings it back")
            .disabled(busy || !changed)
            .on_press(|s: &mut State| s.save_trim(true))
            .build(k)
            .press_on_return()
            .key("trim-replace"),
        button("Save as New Take", ButtonVariant::Submit, "Save the trimmed take as a new one, beside this one (Return)")
            .disabled(busy || !changed)
            .on_press(|s: &mut State| s.save_trim(false))
            .build(k)
            .press_on_return()
            .key("trim-save"),
    ];
    if split {
        col().key("trim-actions").w_full().gap(8.0).child(tools).child(row().w_full().gap(8.0).center_y().justify_end().children(actions))
    } else {
        tools.key("trim-actions").children(actions)
    }
}

/// Speed, beside Cut: a menu of speeds for the part chosen, or for the whole take where none is,
/// the one it plays at now checked. Its label says that speed, where it isn't as recorded.
fn speed_button(l: &Look, t: &crate::trim::Trim) -> El {
    let k = &l.k;
    let (a, b) = t.chosen.unwrap_or((t.edit.start, t.edit.end));
    let now = t.edit.rate_of(a, b);
    let menu = PopupMenu::new().items(crate::trim::SPEEDS.iter().map(|&r| {
        let said = if r == 1.0 { "1× (as recorded)".to_owned() } else { speed_label(r) };
        PopupItem::new(r.to_string(), said).checked(now == Some(r))
    }));
    let label = match now {
        Some(r) if r != 1.0 => speed_label(r),
        _ => "Speed".to_owned(),
    };
    let help = match t.chosen {
        Some(_) => "Play the part chosen faster or slower ([ and ])",
        None => "Play the whole take faster or slower, or choose a part of it first ([ and ])",
    };
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .help(help.to_owned())
        .icon(&SPEED)
        .disabled(t.saving.is_some() || t.marking.is_some())
        .on_press_tx(move |_: &mut State, tx| {
            tx.popup_menu(menu.clone(), "trim-speed", |s: &mut State, picked, _| {
                if let Some(rate) = picked.and_then(|p| p.parse::<f64>().ok()) {
                    s.trim_speed(rate);
                }
            });
        })
        .build(k)
        .press_on_return()
        .key("trim-speed")
}

/// What Size chose and what it makes, in the status beside it, since Size itself only says
/// "Size": "720p · Low · up to 22 MB", "Low Quality · H.264 · up to …" where the codec changes,
/// or made to fit under a size, what Medio chose, "Under 25 MB · 1306 × 720 · 30 fps". A
/// sound's, "AAC 256 kbps · about 7.1 MB".
fn shrunk(s: &State, r: &Recording, t: &crate::trim::Trim) -> String {
    let shrink = t.edit.shrink;
    let chosen = size_label(shrink);
    if !r.is_video() {
        return format!("{chosen} · about {}", format::bytes(r.sound_bytes(shrink, t.edit.kept()) as u64));
    }
    let Some(plan) = s.trim_plan(r, &t.edit) else {
        return match shrink.under {
            Some(b) => format!("Too long to fit under {}", format::estimate(b)),
            None => String::new(),
        };
    };
    match shrink.under {
        Some(_) => format!("{chosen} · {} × {} · {} fps", plan.width, plan.height, plan.fps),
        None => {
            let codec = r.video.as_ref().filter(|v| v.codec != plan.codec).map_or_else(String::new, |_| format!("{} · ", plan.codec.label()));
            // The sound kept as it is: PCM beside ProRes, else AAC as Medio records it.
            let sound = match r.video.as_ref() {
                Some(v) if !v.sound => 0.0,
                _ if r.format == medio_tap::Format::Wav => r.sample_rate * 24.0 * 2.0,
                _ => 256_000.0,
            };
            match plan.bytes(t.edit.kept(), sound) {
                Some(b) => format!("{chosen} · {codec}up to {}", format::estimate(b as u64)),
                None => format!("{chosen} · {codec}{} × {}", plan.width, plan.height),
            }
        }
    }
}

/// What Size has chosen, as the status beside it says: "720p · Low", "Low Quality" or "Under 25
/// MB"; for a sound, "AAC 256 kbps", "Lossless" or "Lossless 48 kHz", as File Info has it.
fn size_label(shrink: medio_screen::Shrink) -> String {
    use medio_screen::Sound;
    let khz = |rate: u32| medio_tap::khz(rate as f64);
    match (shrink.sound, shrink.rate) {
        (Some(Sound::Aac(kbps)), _) => return format!("AAC {kbps} kbps"),
        (Some(Sound::Lossless), Some(rate)) => return format!("Lossless {}", khz(rate)),
        (Some(Sound::Lossless), None) => return "Lossless".to_owned(),
        (None, Some(rate)) => return khz(rate),
        (None, None) => {}
    }
    match (shrink.under, shrink.height, shrink.quality) {
        (Some(b), _, _) => format!("Under {}", format::estimate(b)),
        (None, Some(h), Some(q)) => format!("{h}p · {}", q.label()),
        (None, Some(h), None) => format!("{h}p"),
        (None, None, Some(q)) => format!("{} Quality", q.label()),
        (None, None, None) => "Full Size".to_owned(),
    }
}

/// Size, beside Speed, for a movie: its picture made smaller in one of three ways, each checked
/// where it's chosen. A smaller resolution, its shape kept; less detail; or a file to fit under a
/// size, which Medio fits by choosing both, and which a take too long for it, or already under
/// it, can't be given. The status beside it says what's chosen ([`shrunk`]).
fn size_button(s: &State, r: &Recording, l: &Look, t: &crate::trim::Trim) -> Option<El> {
    use medio_screen::{Quality, Shrink};
    let k = &l.k;
    let v = r.video.as_ref()?;
    let shrink = t.edit.shrink;
    let quality = s.prefs.video.quality;
    let kept = t.edit.kept();
    let size_at = |height: Option<u32>| r.plan(Shrink { height, ..Shrink::default() }, quality, kept).map(|p| (p.width, p.height));
    let mut menu = PopupMenu::new().item(
        PopupItem::new("size:full", format!("Full Size · {} × {}", v.width, v.height)).checked(shrink.height.is_none() && shrink.under.is_none()),
    );
    for h in Shrink::HEIGHTS.into_iter().filter(|&h| h < v.height) {
        let Some((w, h)) = size_at(Some(h)) else { continue };
        menu = menu.item(PopupItem::new(format!("size:{h}"), format!("{h}p · {w} × {h}")).checked(shrink.height == Some(h)));
    }
    let named = |q: Quality| size_label(Shrink { quality: Some(q), ..Shrink::default() });
    menu = menu
        .separator()
        .item(PopupItem::new("quality:as", "Quality as Recorded").checked(shrink.quality.is_none() && shrink.under.is_none()))
        .items(Shrink::QUALITIES.map(|q| PopupItem::new(format!("quality:{}", q.label()), named(q)).checked(shrink.quality == Some(q))))
        .separator();
    // What the parts kept take now, near enough: the take's rate for as long as they play.
    let now = if r.seconds > 0.0 { r.bytes as f64 / r.seconds * kept } else { 0.0 };
    for b in Shrink::UNDER {
        let fits = r.plan(Shrink { under: Some(b), ..Shrink::default() }, quality, kept).is_some();
        let title = match (fits, now > b as f64) {
            (false, _) => format!("Fit Under {} · too long", format::estimate(b)),
            (true, false) => format!("Fit Under {} · already under", format::estimate(b)),
            (true, true) => format!("Fit Under {}", format::estimate(b)),
        };
        menu = menu.item(PopupItem::new(format!("under:{b}"), title).checked(shrink.under == Some(b)).enabled(fits && (now > b as f64 || shrink.under == Some(b))));
    }
    let button = Button::new("Size")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .help("Make the saved take smaller: a smaller picture, less detail, or a file that fits under a size".to_owned())
        .icon(&SHRINK)
        .disabled(t.saving.is_some() || t.marking.is_some())
        .on_press_tx(move |_: &mut State, tx| {
            tx.popup_menu(menu.clone(), "trim-size", move |s: &mut State, picked, _| {
                let Some((kind, value)) = picked.and_then(|p| p.split_once(':')) else { return };
                let mut next = s.trim.as_ref().map(|t| t.edit.shrink).unwrap_or_default();
                match kind {
                    "size" => (next.height, next.under) = (value.parse().ok(), None),
                    "quality" => (next.quality, next.under) = (Quality::ALL.into_iter().find(|q| q.label() == value), None),
                    "under" => next = Shrink { under: value.parse().ok(), ..Shrink::default() },
                    _ => return,
                }
                s.trim_shrink(next);
            });
        })
        .build(k)
        .press_on_return()
        .key("trim-size");
    Some(button)
}

/// Size, beside Speed, for a sound: written again as Apple Lossless, every sample kept in less
/// room, or as AAC, far smaller, each with about the room the parts kept would take, and the
/// way it is now first, to weigh them by. Only what's smaller than it is is offered
/// ([`Recording::sound_shrinks`]): none at all for AAC at 128 kbps, which has no Size. As a
/// movie's, the status beside it says what's chosen.
fn sound_size_button(r: &Recording, l: &Look, t: &crate::trim::Trim) -> Option<El> {
    use medio_screen::{Shrink, Sound};
    let offered = r.sound_shrinks();
    if offered.is_empty() {
        return None;
    }
    let k = &l.k;
    let shrink = t.edit.shrink;
    let kept = t.edit.kept();
    let about = |s: Shrink| format::bytes(r.sound_bytes(s, kept) as u64);
    let own = format!("{} · {}", r.format_line(), medio_tap::khz(r.sample_rate));
    let mut menu = PopupMenu::new().item(PopupItem::new("as", format!("As Recorded · {own} · {}", about(Shrink::default()))).checked(shrink.is_none()));
    // As recorded, Apple Lossless and AAC, each apart, as a movie's sizes and qualities are.
    let mut group = 0;
    for (i, &each) in offered.iter().enumerate() {
        let (now, what) = match (each.sound, each.rate) {
            (Some(Sound::Lossless), Some(rate)) => (1, format!("Apple Lossless · {}", medio_tap::khz(rate as f64))),
            // From 32-bit float, at 24 bits, as Lossless records: all that can be heard.
            (Some(Sound::Lossless), None) if r.audio_settings().depth == medio_tap::Depth::Float32 => (1, "Apple Lossless · 24-bit".to_owned()),
            (Some(Sound::Lossless), None) => (1, "Apple Lossless · the same sound".to_owned()),
            (Some(Sound::Aac(kbps)), _) => (2, format!("AAC · {kbps} kbps")),
            (None, _) => continue,
        };
        if now != group {
            (menu, group) = (menu.separator(), now);
        }
        menu = menu.item(PopupItem::new(i.to_string(), format!("{what} · about {}", about(each))).checked(shrink == each));
    }
    let button = Button::new("Size")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .help("Make the saved take smaller: Apple Lossless keeps every sample, and AAC takes far less room".to_owned())
        .icon(&SHRINK)
        .disabled(t.saving.is_some() || t.marking.is_some())
        .on_press_tx(move |_: &mut State, tx| {
            let offered = offered.clone();
            tx.popup_menu(menu.clone(), "trim-size", move |s: &mut State, picked, _| {
                let next = match picked {
                    Some("as") => Shrink::default(),
                    Some(i) => match i.parse::<usize>().ok().and_then(|i| offered.get(i)) {
                        Some(&each) => each,
                        None => return,
                    },
                    None => return,
                };
                s.trim_shrink(next);
            });
        })
        .build(k)
        .press_on_return()
        .key("trim-size");
    Some(button)
}

/// Move Again, in the staged note: the take moved out to the folder it was saved to. Return
/// presses it, as Space does: it's never taken for the page's Rename. `back`: as the kit's
/// [`super::move_again`] has it.
fn move_again(r: &Recording, l: &Look, back: bool) -> El {
    let id = r.id.clone();
    super::move_again(&l.k, ControlSize::Regular, false, back)
        .on_press(move |s: &mut State| s.move_out(&id))
        .build(&l.k)
        .press_on_return()
        .key("detail-move")
}

/// A capsule in the header's line: what the file lacks, or a note that gave way to a toast.
/// VoiceOver hears its name, then its tooltip's why, once. It overhangs the line a little each
/// way, so the header keeps its height.
fn badge_of(l: &Look, key: &'static str, badge: &'static str, why: String) -> El {
    let k = &l.k;
    text(badge).key(key).font(k.ty.text_xsmall).color(k.c.warning.fg).px(5.0).py(1.0).mt(-1.5).mb(-1.5).radius(4.0).fill(k.c.warning.bg).label(badge).help(why)
}
