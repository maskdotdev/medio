//! Every take, newest first, grouped by day like Voice Memos.

use super::wave::Wave;
use super::{AGAIN, EditingField, DISPLAY, Look, MOVIE, PAUSE, PLAY, RECORD, LOCK, REVEAL, SEARCH, WAVE, source_tile};
use crate::format;
use crate::library::{Gone, Recording};
use crate::prefs::Kind;
use crate::state::{Filter, Mode, Notice, NoticeAction, Rec, RenameAt, Screen, State};
use rune::{Align, DragItem, El, PopupItem, PopupMenu, ScrollSpec, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, SegmentedControl, TextInput};
use std::sync::Arc;

pub fn toolbar(s: &State, l: &Look, narrow: bool) -> El {
    let k = &l.k;
    // There as the launch's read of the Library goes on too, before any row is in, so ⌘F has
    // somewhere to go and what's typed is kept: the rows are searched as they come.
    let search = s.searchable().then(|| {
        let field = TextInput::new(&s.search)
            .placeholder("Search")
            .label("Search recordings")
            .leading_icon(&SEARCH)
            .leading_icon_size(14.0)
            .width(Some(if narrow { 150.0 } else { 190.0 }))
            .on_edit(|s: &mut State| &mut s.search)
            .on_key(|s: &mut State, ev, tx| {
                // Escape clears the search, then hands focus back to the list.
                if ev.key != rune::Key::Escape {
                    return false;
                }
                if s.search.text.is_empty() {
                    tx.focus("takes", false);
                } else {
                    s.search = rune::TextEdit::new("");
                }
                true
            });
        // The clear button only once there's something to clear. Its edge shows at rest, so it
        // reads as a field, not the toolbar's label.
        if s.search.text.is_empty() { field } else { field.clear_button() }.build(k).border(1.0, l.field_edge).key("library-search")
    });
    row()
        .gap(10.0)
        .center_y()
        .children(search)
        .child(
            IconButton::new(&REVEAL)
                .variant(IconButtonVariant::GhostMuted)
                .label("Show recordings folder")
                .help(if both_folders(s) { "Show the Audio or Screen Recordings folder in Finder" } else { "Show the recordings folder in Finder" })
                .on_press_tx(move |s: &mut State, tx| show_folder(s, tx, "library-folder"))
                .build(k)
                .press_on_return()
                .key("library-folder"),
        )
}

/// Whether sound and screen takes are saved to folders of their own, as Settings has them,
/// whatever the Library lists now.
pub fn both_folders(s: &State) -> bool {
    s.prefs.folder(Kind::Audio) != s.prefs.folder(Kind::Screen)
}

/// Opens the recordings folder, or asks which, the kind being recorded first, where sound and
/// screen takes go to folders of their own: as Settings has them, never as the Library's takes
/// happen to be, so a take it can't list is found where it was saved.
pub fn show_folder(s: &State, tx: &mut Tx, anchor: &str) {
    if !both_folders(s) {
        return open_dir(tx, s.prefs.folder(Kind::Audio));
    }
    let audio = PopupItem::new("audio", "Audio Recordings").symbol("waveform");
    let screen = PopupItem::new("screen", "Screen Recordings").symbol("display");
    let menu = match s.prefs.kind {
        Kind::Audio => PopupMenu::new().item(audio).item(screen),
        Kind::Screen => PopupMenu::new().item(screen).item(audio),
    };
    tx.popup_menu(menu, anchor, |s: &mut State, picked, tx| match picked {
        Some("audio") => open_dir(tx, s.prefs.folder(Kind::Audio)),
        Some("screen") => open_dir(tx, s.prefs.folder(Kind::Screen)),
        _ => {}
    });
}

pub fn open_dir(tx: &mut Tx, dir: std::path::PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = tx.open_path(dir);
}

fn count(n: usize) -> String {
    if n == 1 { "1 recording".into() } else { format!("{n} recordings") }
}

/// "Today", "Yesterday", then the date.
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

/// A take's context menu: what its row and Detail page offer, in Finder's order.
/// `from` is where the menu opened: Rename edits the title there, never in a list it didn't come from.
pub fn take_menu(s: &mut State, id: &str, from: RenameAt, at: impl Into<rune::PopupAnchor>, tx: &mut Tx) {
    let Some(r) = s.library.iter().find(|r| r.id == id) else { return };
    let playing = s.playing(id);
    // A take whose file is away offers to find it, and to leave the list, in place of what acts
    // on the file: those stay in the menu, dimmed, so it keeps its shape.
    let away = r.gone.is_some();
    // A file Medio can't read where it was saved is still there to show: Finder has its own access.
    let there = r.gone.is_some_and(Gone::there);
    let menu = PopupMenu::new().item(PopupItem::new("open", "Open").symbol("arrow.up.forward.app"));
    // One macOS keeps Medio out of offers the way to let it in, which neither Locate nor
    // Show in Finder is.
    let blocked = r.gone == Some(Gone::Blocked);
    let menu = if away {
        let menu = menu.item(PopupItem::new("locate", "Locate Recording…").symbol("magnifyingglass"));
        if blocked { menu.item(PopupItem::new("privacy", "Open System Settings").symbol("lock")) } else { menu }
    } else {
        menu.item(PopupItem::new("play", match (playing, r.is_video()) {
            (true, _) => "Pause",
            (false, true) => "Watch",
            (false, false) => "Play",
        }).symbol(if playing { "pause" } else { "play" }))
    };
    let menu = menu
        .item(PopupItem::new("rename", "Rename").symbol("pencil").enabled(!s.is_moving(id) && !s.is_renaming(id)))
        .separator()
        .item(PopupItem::new("reveal", "Show in Finder").symbol("folder").enabled(!away || there));
    // Kept in a temporary folder, the way into the folder it was saved to: as its toast and page
    // have it, after Show in Finder, which shows where it is now.
    let staged = !away && crate::library::meant_path(&r.path).is_some();
    // While it moves, nothing else acts on its file: its move says "Moving…", dimmed, and Rename
    // and Move to Trash wait for it. While its file is renamed, so do all three.
    let (moving, renaming) = (s.is_moving(id), s.is_renaming(id));
    let menu = match (staged, moving) {
        (true, true) => menu.item(PopupItem::new("move", "Moving…").symbol("folder.badge.plus").enabled(false)),
        (true, false) => menu.item(PopupItem::new("move", "Move Again").symbol("folder.badge.plus").enabled(!renaming)),
        (false, _) => menu,
    };
    // Its path, wherever Show in Finder can show it: as Finder's Copy as Pathname, for a terminal
    // or another app's Open.
    let menu = menu
        .item(PopupItem::new("copy", "Copy").symbol("doc.on.doc").enabled(!away))
        .item(PopupItem::new("copy-path", "Copy Path").symbol("doc.on.clipboard").enabled((!away || there) && !moving && !renaming))
        .separator()
        .item(if away { PopupItem::new("trash", "Remove from Library").symbol("minus.circle") } else { PopupItem::new("trash", "Move to Trash").symbol("trash").enabled(!moving && !renaming) });
    let id = r.id.clone();
    tx.popup_menu(menu, at, move |s: &mut State, picked, tx| match picked {
        Some("open") => s.open_take(&id, tx),
        Some("play") => s.play_from_list(&id, tx),
        Some("locate") => s.locate_in_menu(&id, from, tx),
        Some("privacy") => {
            let _ = tx.open_url(crate::state::FILES_SETTINGS_URL);
        }
        // In place, where the menu opened: the Library row or the sidebar's recent row.
        Some("rename") if from == RenameAt::Title => s.rename_title(&id, tx),
        Some("rename") => s.start_rename(&id, from),
        Some("reveal") => s.reveal_take(&id, tx),
        Some("move") => s.move_out(&id),
        Some("copy") => s.copy_take(&id, tx),
        Some("copy-path") => s.copy_path(&id, tx),
        Some("trash") => s.trash(&id),
        _ => {}
    });
}

/// The time and source; for a title Medio made (which holds both), how it was captured.
fn meta(r: &Recording) -> String {
    if !auto_titled(r) {
        return format!("{} · {}", format::time_of_day(r.created), r.source);
    }
    match &r.video {
        Some(v) => format!("{} × {} · {} fps", v.width, v.height, v.fps),
        None => format!("{} · {}", r.audio_settings().channels.label(), medio_tap::khz(r.sample_rate)),
    }
}

/// A row's height, and its height where its pills take a line of their own ([`stacked`]).
const ROW_H: f32 = 60.0;
const TALL_ROW_H: f32 = 84.0;

/// The words of a row's pills, in the order they show.
fn pill_words(s: &State, r: &Recording) -> Vec<String> {
    let staged = doubt_pill(s, r).map(|(label, _)| label.to_owned());
    [r.gone.map(|g| g.short().to_owned()), staged, r.sound_badge().map(|(b, _)| b.to_owned()), r.stopped.as_ref().map(|_| "Stopped early".to_owned())].into_iter().flatten().collect()
}

/// How wide `t` draws in `style`, whole.
fn wide(t: &str, style: rune::TextStyle) -> f32 {
    rune::text::measure(t, &[], style, None).0.ceil()
}

/// Whether a row's pills go on a line of their own, below its time: where they don't all fit
/// whole beside it, as with two beside the widest sidebar. No pill is ever cut short.
fn stacked(s: &State, l: &Look, r: &Recording) -> bool {
    let pills = pill_words(s, r);
    let room = s.facts_w.get();
    let time = format::time_of_day(r.created);
    let needs = wide(&time, l.tnum(11.0, 400.0)) + pills.iter().map(|p| 6.0 + wide(p, l.k.ty.text_xsmall) + 10.0).sum::<f32>();
    !pills.is_empty() && room > 0.0 && needs > room
}

/// A row's facts line, before its pills where they share it. Beside a pill, the time keeps its
/// place and the pill its own; the source after the time shows whole or not at all, never cut
/// mid-word. The row's label says it either way.
fn facts(s: &State, l: &Look, r: &Recording, stacked: bool) -> El {
    let font = l.tnum(11.0, 400.0);
    let words = meta(r);
    let pills = if stacked { Vec::new() } else { pill_words(s, r) };
    if pills.is_empty() && !stacked {
        return text(words).font(font).color(l.k.c.text_muted).truncate().a11y_hidden();
    }
    let room = s.facts_w.get() - pills.iter().map(|p| wide(p, l.k.ty.text_xsmall) + 10.0 + 6.0).sum::<f32>();
    let shown = if wide(&words, font) <= room { words } else { words.split(" · ").next().unwrap_or_default().to_owned() };
    text(shown).font(font).color(l.k.c.text_muted).nowrap().a11y_hidden()
}

/// A row's pills, each a warning in the row's own words, said by its label, not read again.
fn pills(s: &State, l: &Look, r: &Recording) -> Vec<El> {
    let k = &l.k;
    let pill = |words: &str| text(words.to_owned()).font(k.ty.text_xsmall).color(k.c.warning.fg).px(5.0).py(1.0).radius(4.0).fill(k.c.warning.bg).nowrap().a11y_hidden();
    // Why it can't play, first: what else it says is about a file not here.
    let away = r.gone.map(|g| pill(g.short()).help(g.words(&r.path)).key(format!("take-away-{}", r.id)));
    // Kept in a temporary folder, where it plays: its tile stays lit, and the pill says where it
    // is, why in its help, in the words of its page's note. One that may not play says that
    // first, wherever it is.
    let staged = doubt_pill(s, r).map(|(label, words)| pill(label).help(words).key(format!("take-staged-{}", r.id)));
    let sound = r.sound_badge().map(|(badge, why)| pill(badge).help(why));
    let stopped = r.stopped.as_ref().map(|why| pill("Stopped early").help(format!("Stopped early: {}", format::kept(why, r.seconds))).key(format!("take-stopped-{}", r.id)));
    [away, staged, sound, stopped].into_iter().flatten().collect()
}

/// The title Medio gave it, "Entire Mac, Nov 24 at 22:16", not one the user typed.
pub fn auto_titled(r: &Recording) -> bool {
    r.title.starts_with(&r.source) && r.title.contains(&format::time_of_day(r.created))
}

/// A row's pill for where its file is or how it plays, and its help: "Temporary folder" for a
/// take kept in its stage, where it plays, in the words of its page's note; "May not play" for
/// one Medio found didn't when it checked (`State::doubtful`), in its stage or moved out since.
fn doubt_pill(s: &State, r: &Recording) -> Option<(&'static str, String)> {
    let doubtful = s.doubtful.contains(&r.id) && r.gone.is_none();
    match (super::detail::staged_words(r, doubtful, s.unmoved_why(&r.id)), doubtful) {
        (Some(words), true) => Some(("May not play", words)),
        (Some(words), false) => Some(("Temporary folder", words)),
        (None, true) => Some(("May not play", super::detail::DOUBTFUL.to_owned())),
        (None, false) => None,
    }
}

/// What VoiceOver reads for a row: never the time or the source twice. A title Medio gave holds both.
fn spoken(r: &Recording, doubtful: bool) -> String {
    let when = if auto_titled(r) { String::new() } else { format!(", {}, {}", format::time_of_day(r.created), r.source) };
    let stopped = if r.stopped.is_some() { ", stopped early" } else { "" };
    let away = r.gone.map(|g| format!(", {}", g.short().to_lowercase())).unwrap_or_default();
    let staged = if r.gone.is_none() && crate::library::meant_path(&r.path).is_some() { ", in a temporary folder" } else { "" };
    let doubt = if doubtful && r.gone.is_none() { ", may not play" } else { "" };
    let sound = if r.no_sound() {
        ", no sound saved"
    } else if r.sound_gaps() {
        ", sound skipped in places"
    } else if r.silent {
        ", silent"
    } else {
        ""
    };
    format!("{}{when}, {}, {}{away}{staged}{doubt}{stopped}{sound}", r.title, format::spoken(r.seconds), r.kind_label())
}

/// A take's tile: a movie's first frame, else its app's icon or a source glyph.
pub fn tile(s: &State, l: &Look, r: &Recording, size: f32) -> El {
    let Some(v) = r.video else { return source_tile(s, l, r, size) };
    let k = &l.k;
    let frame = s.thumbs.get(&r.id).and_then(|t| t.frame(0)).filter(|f| f.is_ready() && f.error().is_none());
    let ratio = if v.height > 0 { (v.width as f32 / v.height as f32).max(1.0) } else { 1.6 };
    // Until its first frame decodes, the movie glyph, never an empty frame.
    let Some(f) = frame else { return source_tile(s, l, r, size) };
    let picture = el().w(size).h((size / ratio).round()).radius(4.0).clip_rounded(4.0).border(1.0, k.c.border_weak).pixels(f.pixels());
    row().size(size, size).center().child(picture)
}

/// The take's waveform, the soundtrack's for a movie with sound.
fn preview(s: &State, l: &Look, r: &Recording) -> El {
    let key = format!("take-wave-{}", r.id);
    let progress = match &s.playback {
        Some(p) if p.id == r.id && r.seconds > 0.0 => Some((s.play_time(&r.id) / r.seconds) as f32),
        _ => None,
    };
    let wave = |h: f32| {
        let levels: Arc<[f32]> = r.levels().into();
        let mut wave = Wave::new(levels, l.wave_rest).pitch(2.5, 1.5);
        if let Some(f) = progress {
            wave = wave.played(f, l.wave_played, None);
        }
        el().grow(1.0).min_w(0.0).h(h).clip_rounded(0.0).child(wave.build().w_full().h_full())
    };
    // In a narrow window the waveform gives up its width before the title does.
    let slot = row().key(key).w(WAVE_W).shrink().min_w(0.0).center_y().a11y_hidden();
    match r.video {
        Some(v) if !v.sound => slot.child(
            row().grow(1.0).h(26.0).center_y().child(el().w_full().h(1.0).fill(l.card_line)),
        ),
        _ => slot.child(wave(26.0)),
    }
}

fn take(s: &State, l: &Look, r: &Recording, index: usize, total: usize, narrow: bool) -> El {
    let k = &l.k;
    let playing = s.playing(&r.id);
    let (open, play, drag, space, menu, menu_key) =
        (r.id.clone(), r.id.clone(), r.id.clone(), r.id.clone(), r.id.clone(), r.id.clone());
    let away = r.gone;
    // One Medio found didn't play when it checked still offers to: it may yet, and its pill says
    // it may not. Space and Play say they try.
    let doubtful = s.doubtful.contains(&r.id) && away.is_none();
    let row_key = format!("take-{}", r.id);
    let fresh = s.fresh.as_ref().is_some_and(|(id, _)| *id == r.id);
    let selected = s.selected.as_deref() == Some(r.id.as_str());
    let title: El = if s.renaming(&r.id, RenameAt::Row) {
        TextInput::new(&s.rename_edit)
            .plain()
            .text_style(k.ty.ui_medium)
            .height(20.0)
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
            .key(format!("take-title-edit-{}", r.id))
            .w_full()
            .ml(-8.0)
            .editing_field(l)
    } else {
        text(r.title.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate().a11y_hidden()
    };
    // Where its pills can't all sit whole beside its time, they take a line of their own.
    let stacked = stacked(s, l, r);
    // A list item that opens on press; Play is its own button beside, not one nested inside.
    row()
        .key(row_key.clone())
        .w_full()
        .h(if stacked { TALL_ROW_H } else { ROW_H })
        .px(12.0)
        .gap(14.0)
        .center_y()
        .radius(l.k.radius.md)
        .fill(if fresh || selected { l.accent_soft } else { rune::Color::TRANSPARENT })
        .focus_selected(selected)
        .token_motion(k.motion.control)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .role("listitem")
        .label(spoken(r, s.doubtful.contains(&r.id)))
        .description(match (away, r.is_video()) {
            (Some(Gone::Unread), _) => "Return opens, Space shows its file in Finder, ⌘⌫ removes it from the Library",
            (Some(Gone::Blocked), _) => "Return opens, Space opens System Settings, ⌘⌫ removes it from the Library",
            (Some(Gone::Quiet), _) => "Return opens, Space checks its disk again, ⌘⌫ removes it from the Library",
            (Some(_), _) => "Return opens, Space finds its file, ⌘⌫ removes it from the Library",
            (None, true) if doubtful => "Return opens, Space tries watching it, ⌘⌫ moves it to the Trash",
            (None, false) if doubtful => "Return opens, Space tries playing it, ⌘⌫ moves it to the Trash",
            (None, true) => "Return opens, Space watches, ⌘⌫ moves it to the Trash",
            (None, false) => "Return opens, Space plays, ⌘⌫ moves it to the Trash",
        })
        .position_in_set(index + 1, total)
        .focusable(true)
        .keyboard_focus_only()
        // A list's rows draw no ring of their own, as their selection shows focus in AppKit. Here
        // the arrows move focus without selecting, so it's drawn: inside the row's edge, where the
        // list's clip and the next row never cut it.
        .focus_ring(2.0, -2.0, l.ring)
        .press_on_return()
        .on_key(move |s: &mut State, ev, tx| match &ev.key {
            rune::Key::Text(t) if t == " " && !ev.mods.cmd && away.is_some() => {
                s.press_away_lead(&space, tx);
                true
            }
            rune::Key::Text(t) if t == " " && !ev.mods.cmd => {
                s.play_from_list(&space, tx);
                true
            }
            rune::Key::Escape if s.selected.as_deref() == Some(space.as_str()) => {
                s.selected = None;
                true
            }
            rune::Key::ContextMenu => {
                take_menu(s, &menu_key, RenameAt::Row, row_key.as_str(), tx);
                true
            }
            // Finder's keys for the focused row: ⌘⌫ trashes, ⌘C copies, ⌥⌘C copies its path, ⇧⌘R
            // shows the file.
            rune::Key::Backspace | rune::Key::Delete if ev.mods.cmd => {
                s.trash(&space);
                true
            }
            _ if ev.is_command('c') && !ev.mods.shift && !ev.mods.alt => {
                s.copy_take(&space, tx);
                true
            }
            // Copy Path is off, as Show in Finder is, for a file that isn't in its place.
            _ if ev.is_command('c') && !ev.mods.shift && ev.mods.alt => {
                if !away.is_some_and(|g| !g.there()) {
                    s.copy_path(&space, tx);
                }
                true
            }
            // Show in Finder is off for a file that isn't in its place, on the row's menu and the
            // take's page: the key does no more, as ⌘C does no more than Copy.
            _ if ev.is_command('r') && ev.mods.shift => {
                if !away.is_some_and(|g| !g.there()) {
                    s.reveal_take(&space, tx);
                }
                true
            }
            _ => false,
        })
        .on_press_tx(move |s: &mut State, tx| s.open_take(&open, tx))
        .on_secondary_press(move |s: &mut State, at, tx| take_menu(s, &menu, RenameAt::Row, at, tx))
        // Only the take's own file is dragged: one moved or replaced since isn't.
        .drag_out(move |s: &State| s.take_file(&drag).map(|path| DragItem::new().file(path)))
        .child(tile(s, l, r, 34.0).opacity(if away.is_some() { 0.5 } else { 1.0 }).a11y_hidden())
        .child(
            col()
                .key(format!("take-facts-{}", r.id))
                .grow(1.0)
                .min_w(TITLE_MIN)
                .gap(3.0)
                .child(title)
                .child(
                    // As tall with a pill as without, so every row's title sits on one line.
                    row()
                        .gap(6.0)
                        .center_y()
                        .min_w(0.0)
                        .min_h(20.0)
                        .child(facts(s, l, r, stacked))
                        .children(if stacked { Vec::new() } else { pills(s, l, r) }),
                )
                .children(stacked.then(|| row().key(format!("take-pills-{}", r.id)).gap(6.0).center_y().min_w(0.0).h(20.0).mt(1.0).children(pills(s, l, r)))),
        )
        .children((!narrow).then(|| preview(s, l, r)))
        .child(
            col()
                .w(136.0)
                .items_end()
                .gap(3.0)
                .a11y_hidden()
                .child(text(format::clock(r.seconds)).font(l.tnum(13.0, 500.0)).color(k.c.text_base).align(Align::End))
                .child(text(format!("{} · {}", r.kind_label(), format::bytes(r.bytes))).font(l.tnum(11.0, 400.0)).color(k.c.text_muted).align(Align::End).truncate()),
        )
        .children(away.map(|g| {
            // In Play's place and Play's size, so the columns stay where they are, its page's first
            // button: the way to find its file, or, where it is, to let Medio read it. Space on the
            // row presses it too.
            let id = r.id.clone();
            let (glyph, label, help, what) = match g {
                Gone::Unread => (&REVEAL, format!("Show {} in Finder", r.title), "Show its file in Finder, to open its Get Info (Space)", "show"),
                Gone::Blocked => (&LOCK, "Open System Settings".to_owned(), "Open Privacy & Security › Files & Folders (Space)", "privacy"),
                Gone::Quiet => (&AGAIN, format!("Check {} again", r.title), "Check whether its disk responds now (Space)", "check"),
                _ => (&SEARCH, format!("Locate {}", r.title), "Choose where its file is now (Space)", "locate"),
            };
            IconButton::new(glyph)
                .variant(IconButtonVariant::GhostMuted)
                .label(label)
                .help(help)
                .on_press_tx(move |s: &mut State, tx| s.press_away_lead(&id, tx))
                .build(k)
                .key(format!("take-{what}-{}", r.id))
                .tab_index(-1)
        }))
        .children(away.is_none().then(|| {
            // A movie plays on its page, where the picture is.
            IconButton::new(if playing { &PAUSE } else { &PLAY })
                .variant(IconButtonVariant::GhostMuted)
                .label(match (playing, r.is_video()) {
                    (true, _) => format!("Pause {}", r.title),
                    (false, true) => format!("Watch {}", r.title),
                    (false, false) => format!("Play {}", r.title),
                })
                .help(match (playing, r.is_video()) {
                    (true, _) => "Pause (Space)",
                    (false, true) if doubtful => "Try watching it on its page (Space): its file may not play",
                    (false, false) if doubtful => "Try playing it (Space): its file may not play",
                    (false, true) => "Watch on its page (Space)",
                    (false, false) => "Play (Space)",
                })
                .on_press_tx(move |s: &mut State, tx| s.play_from_list(&play, tx))
                .build(k)
                .key(format!("take-play-{}", r.id))
                // Space on the row plays it: Tab leaves the list in one press, not one per take.
                // VoiceOver still reaches the button.
                .tab_index(-1)
        }))
}

const EMPTY_LINE: &str = "Record what your Mac plays, or your screen with its sound. Your recordings appear here.";

fn empty(s: &State, l: &Look, cx: &rune::Cx<State>) -> El {
    let k = &l.k;
    let (glyph, start) = match s.prefs.kind {
        Kind::Audio => (&RECORD, "Record Entire Mac"),
        Kind::Screen => (&MOVIE, "Record Screen"),
    };
    // The first take is under way: say so, and offer the way to it, never a second Start
    // that would stop it.
    let (title, line) = match &s.rec {
        Rec::Idle => ("No recordings yet", EMPTY_LINE),
        Rec::Stopping(_) => ("Saving your first recording…", "It appears here in a moment."),
        _ => ("Your first recording is in progress", "It appears here when you stop it."),
    };
    let actions = if s.busy() {
        row().gap(10.0).center_y().mt(8.0).child(
            l.on_page(
                Button::new("Show Recording")
                    .variant(ButtonVariant::Neutral)
                    .control_size(ControlSize::Large)
                    .help("Go to the Record page (⌘1)")
                    .on_press_tx(|s: &mut State, tx| {
                        s.open(Screen::Record);
                        tx.focus_when_shown("record-button", tx.by_keys());
                    })
                    .build(&l.page)
                    .press_on_return()
                    .key("library-show-recording"),
            ),
        )
    } else {
        row()
            .gap(10.0)
            .center_y()
            .mt(8.0)
            .child(
                // Starts at once: no stop at the Record page to find the button again.
                Button::new(start)
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Large)
                    .icon(&RECORD)
                    .help(if s.quitting { crate::ui::record::QUIT_HOLD.to_owned() } else { s.hotkey().map_or(format!("{start} now"), |keys| format!("{start} now ({keys})")) })
                    .disabled(s.quitting)
                    .on_press_tx(|s: &mut State, tx| {
                        // Start only: a take that began meanwhile is never stopped from here.
                        if !matches!(s.rec, Rec::Idle) {
                            return;
                        }
                        s.set_mode(Mode::EntireMac);
                        s.open(Screen::Record);
                        s.toggle_record(tx);
                        // Focus goes with it, to what stops it: not left to fall to the sidebar.
                        tx.focus_when_shown("record-button", tx.by_keys() || tx.focus_visible());
                    })
                    .build(k)
                    .press_on_return()
                    .key("library-new"),
            )
            .child(
                l.on_page(
                    Button::new("Choose Apps…")
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Large)
                        .help("Choose what to record on the Record page (⌘1)")
                        .on_press_tx(|s: &mut State, tx| {
                            s.set_mode(Mode::Apps);
                            s.open(Screen::Record);
                            // Focus goes with it, to the first app to choose.
                            tx.focus_when_shown(s.first_choice(), tx.by_keys() || tx.focus_visible());
                        })
                        .build(&l.page)
                        .press_on_return()
                        .key("library-pick"),
                ),
            )
    };
    col()
        .key("library-empty")
        .w_full()
        .center()
        .gap(10.0)
        .child(row().size(56.0, 56.0).radius(16.0).center().fill(k.c.layer_03).child(icon(glyph, 26.0).color(k.c.icon_muted)).a11y_hidden())
        // The toolbar's "Library" is the page's h1; this is the section under it.
        .child(text(title).font(rune::TextStyle::new(17.0, 600.0)).color(k.c.text_strong).mt(6.0).role("heading").level(2))
        .child(text(line).font(k.ty.body).color(k.c.text_muted).align(Align::Center).max_w(340.0).wrap())
        .child(actions)
        // Going, it fades and folds, so the page above settles rather than jumps.
        .children(looking(s, l, cx, true).map(|e| leaving(col().key("library-looking-slot").items_center().clip_rounded(0.0)).child(e.max_w(EMPTY_LOOKING).mt(8.0))))
}

/// The list's width at most: the page column and the 12 pt each row insets its content by.
const LIST_W: f32 = super::COLUMN + 24.0;

pub fn view(s: &State, l: &Look, narrow: bool, cx: &rune::Cx<State>) -> El {
    // The page in a column of its own, inside the one the window keeps as its page: a page change
    // takes it away whole, so a strip that goes with it fades with the rest, and collapses only
    // when it's dismissed.
    col().key("library-view").w_full().h_full().min_h(0.0).child(page(s, l, narrow, cx))
}

fn page(s: &State, l: &Look, narrow: bool, cx: &rune::Cx<State>) -> El {
    // The launch's read of the Library unanswered: nothing in it isn't known yet, so it says it's
    // loading, once that's taken a while, and never "No recordings yet" over a full one. So with
    // a search typed as a folder it showed the Library without is still read: it may hold a match.
    let pending = s.matches_pending();
    let typed = !s.search.text.trim().is_empty();
    if s.library.is_empty() && (s.reading.is_some() || typed && pending.is_some()) {
        return col()
            .key("library-page")
            .w_full()
            .h_full()
            .items_center()
            .children(alerts(s, l, narrow, cx).map(|alert| leaving(col().key("library-alerts").w_full().items_center().px(16.0).pt(10.0).pb(12.0).clip_rounded(0.0)).child(alert)))
            .child(col().w_full().grow(1.0).min_h(0.0).center().children(loading(s, l, false)).children(pending.map(|what| still_matching(s, l, what))));
    }
    if s.library.is_empty() {
        // A first take that failed says why above the empty state, as it would above the rows,
        // and goes as it does there: it fades, then the empty state rises into its room.
        return col()
            .key("library-page")
            .w_full()
            .h_full()
            .items_center()
            .children(alerts(s, l, narrow, cx).map(|alert| leaving(col().key("library-alerts").w_full().items_center().px(16.0).pt(10.0).pb(12.0).clip_rounded(0.0)).child(alert)))
            .child(empty(s, l, cx).grow(1.0).min_h(0.0));
    }
    let k = &l.k;
    let shown: Vec<&Recording> = s.visible().collect();
    // A row's hover fill runs 12 pt past the column, as Finder's selection does, so its
    // content lines up with the other pages' cards.
    let mut list = col().key("takes").w_full().max_w(LIST_W).gap(2.0).role("list").label("Recordings").focus_group();
    let mut heading: Option<String> = None;
    let total = shown.len();
    for (i, r) in shown.iter().copied().enumerate() {
        let h = day_heading(r.created, s.now);
        if heading.as_ref() != Some(&h) {
            let first = heading.is_none();
            list = list.child(
                text(h.clone())
                    .key(format!("day-{h}"))
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted)
                    .role("heading")
                    .level(2)
                    .px(12.0)
                    .mt(if first { 0.0 } else { 14.0 })
                    .mb(4.0),
            );
            heading = Some(h);
        }
        list = list.child(take(s, l, r, i, total, narrow));
    }
    // None of the takes read so far matching isn't none at all: the rest may, once the launch's
    // read is in, or the folder it showed the Library without is, so nothing says there are
    // none, or offers the way back, till then.
    if shown.is_empty() && s.reading.is_none() && pending.is_none() {
        list = list.child(no_match(s, l));
    }
    // A search typed as the read goes on, with none of what it's read matching yet, has no row
    // to keep in place: the read is said as the empty page says it, in the middle of the list's
    // room, not in the count's place over an empty page. The first to match brings it back there,
    // over its row. So is the folder still read, for what the search looks for.
    let waiting = (shown.is_empty() && (s.reading.is_some() || pending.is_some()))
        .then(|| col().key("library-waiting").w_full().grow(1.0).min_h(0.0).center().children(loading(s, l, false)).children(pending.map(|what| still_matching(s, l, what))));
    // While it waits, the scope bar is there only for its filter. With none to show, the page is
    // as it was with no rows read, the read's word in its middle, so rows read that don't match
    // never move it. Nor does a toast, with no rows to keep from under it.
    let kinds = s.library.iter().any(|r| r.is_video()) && s.library.iter().any(|r| !r.is_video());
    let bar = waiting.is_none() || kinds;
    let alert = alerts(s, l, narrow, cx);
    let scroller = col().key("library").w_full().min_h(0.0);
    // With nothing to scroll, it holds what's over the rows, and the read's word the room under.
    let scroller = match waiting {
        Some(_) => scroller,
        None => scroller
            .grow(1.0)
            .scroll(ScrollSpec::default())
            // A row Back, a save or the keys bring into sight stops clear of the page's edge, and
            // at the foot clear of the fade, so a focused row's ring is never dimmed.
            .scroll_margin(LIST_FADE)
            // Rows running on past either edge fade out rather than end in a cut: 16 pt under the
            // toolbar, as a take's page does, and the foot's 24.
            .scroll_fade(rune::ScrollFade::strength(16.0).with_end(rune::ScrollFade::strength(LIST_FADE))),
    };
    let scroller = scroller
        .items_center()
        .px(16.0)
        // The same with strips above or none, so the list doesn't jump as the last one goes.
        .pt(if bar || alert.is_some() { 10.0 } else { 0.0 })
        .children(bar.then(|| scope_bar(s, l, narrow)))
        // Going, it fades and folds, so the rows under it rise rather than jump. The folder still
        // read is said once: in the page's middle, where a search waits for it.
        .children(looking(s, l, cx, false).filter(|_| pending.is_none() || s.looking_unseen().is_some()).map(|e| leaving(col().key("library-looking-slot").w_full().max_w(LIST_W).clip_rounded(0.0)).child(e.w_full().px(12.0).pb(10.0))))
        .child(list)
        // Room under the last row: a spacer, since the scroll's extent ends at its last child.
        .children(waiting.is_none().then(|| el().key("list-end").w_full().h(24.0).a11y_hidden()));
    // A standing alert sits above the scroll, in sight however far the list has gone. A notice
    // along the foot takes the room it floats in from the scroll, which ends at its top: no row
    // runs under it, and one the keys reach stops above the fade over it, as anywhere.
    let toast = if waiting.is_none() { (s.toast_room.get() - 12.0).max(0.0) } else { 0.0 };
    col()
        .key("library-page")
        .w_full()
        .h_full()
        .min_h(0.0)
        .items_center()
        .children(alert.map(|alert| leaving(col().key("library-alerts").w_full().items_center().px(16.0).pt(10.0).pb(2.0).clip_rounded(0.0)).child(alert)))
        .child(scroller)
        .children(waiting)
        .children((toast > 0.0).then(|| el().key("library-toast-room").w_full().h(toast).a11y_hidden()))
}

/// How far the list's foot fades, and so how far from it a row brought into sight stops.
const LIST_FADE: f32 = 24.0;

/// The launch's read of the Library going on past 0.6 s (`State::loading_library`): a line of
/// its own in the empty page's middle, or, `small`, in the count's place over the rows a take
/// saved meanwhile has put there, so they never move for it; with none of them shown, in the
/// middle of the list's room (`page`). With a search in its field, that
/// it searches as the rest comes in: what it's found so far is under it, and no "No recordings
/// match" till it's done. Cut at its end, it never wraps in a narrow window.
fn loading(s: &State, l: &Look, small: bool) -> Option<El> {
    let k = &l.k;
    let words = if s.search.text.trim().is_empty() { "Loading Library…" } else { "Searching as the Library loads…" };
    let (glyph, font) = if small { (12.0, l.tnum(11.0, 400.0)) } else { (16.0, k.ty.ui) };
    s.loading_library().then(|| {
        row()
            .key("library-loading")
            .min_h(if small { 0.0 } else { 20.0 })
            .min_w(0.0)
            .shrink()
            .gap(if small { 6.0 } else { 8.0 })
            .center_y()
            .role("status")
            .label(words)
            .live_region(rune::LiveRegion::Polite)
            .child(super::spinner(glyph, k.c.icon_muted).a11y_hidden())
            .child(text(words).font(font).color(k.c.text_muted).truncate().shrink().min_w(0.0).a11y_hidden())
    })
}

/// How wide the empty page's line about a look or a read going on may run, its spinner with it:
/// in two lines, two long folder names fit whole.
const EMPTY_LOOKING: f32 = 440.0;

/// A folder's look going on with its toast out of sight, closed or behind a newer one: a line
/// of its own over the rows, or under the empty page's buttons, until what it found is said.
/// Closing the toast never stopped the look, so the page doesn't look as if it had. Else, in the
/// same place, the folders the launch is still reading, until they are (`State::still_reading`):
/// their takes are listed as the index has them till then, and what else they hold isn't yet.
/// Under the empty page's buttons (`wraps`) it may take two lines, its spinner by the first;
/// over the rows, one. Folder names too long for that are cut, one in its middle, or counted:
/// "Still checking two folders for recordings…", its tooltip and VoiceOver saying them whole.
fn looking(s: &State, l: &Look, cx: &rune::Cx<State>, wraps: bool) -> Option<El> {
    let k = &l.k;
    let font = k.ty.small;
    let whole = format!("{}…", s.looking_unseen().or_else(|| s.still_reading())?);
    let room = match wraps {
        true => EMPTY_LOOKING,
        false => cx.layout_with("library-looking-slot", |t| t[2]).map_or(f32::INFINITY, |w| w - 24.0),
    } - 16.0 - 8.0;
    let words = match s.looking_unseen() {
        Some(_) => whole.clone(),
        None => fit_folders(&s.unread(), " for recordings", font, room, wraps),
    };
    Some(spinning("library-looking", whole, words, font, room, wraps, l))
}

/// A line saying a look or a read goes on, its 16 pt spinner before it, `words` in `room`: in
/// two lines at most where it `wraps`, centred, the spinner by the first. Where `words` are
/// cut, or don't fit, its tooltip has them `whole`, as VoiceOver always hears them.
fn spinning(key: &str, whole: String, words: String, font: rune::TextStyle, room: f32, wraps: bool, l: &Look) -> El {
    let k = &l.k;
    let cut = words != whole || !fits(&words, font, room, wraps);
    let two = wraps && rune::text::measure(&words, &[], font, Some(room)).1 > line_tall(font) + 0.5;
    let line = text(words).font(font).color(k.c.text_muted).shrink().min_w(0.0).a11y_hidden();
    let line = if wraps { line.max_lines(2).align(Align::Center) } else { line.truncate() };
    // By the first line, its middle: the spinner is 16 pt, a line of small type less.
    let r = row().key(key).min_h(20.0).min_w(0.0).gap(8.0);
    let r = if two { r.items_start() } else { r.center_y() };
    let r = if cut { r.help(whole.clone()) } else { r };
    r.role("status")
        .label(whole)
        .live_region(rune::LiveRegion::Polite)
        .child(super::spinner(16.0, k.c.icon_muted).a11y_hidden().mt(if two { ((line_tall(font) - 16.0) / 2.0).max(0.0) } else { 0.0 }))
        .child(line)
}

/// What a search waits for as a folder the launch showed the Library without is still read,
/// none of what's read so far matching (`State::matches_pending`): said in the middle of the
/// list's room as the launch's read is (`loading`), its 16 pt spinner and its words, "Still
/// checking “Studio Share” for matches…", in place of "No recordings match" and its Clear
/// Search, which would ask to clear a search that may yet be right. The search, and focus in its
/// field, stay as they are; once the folder's read, what it found, or the word that nothing
/// matches, takes its place.
fn still_matching(s: &State, l: &Look, what: &str) -> El {
    let font = l.k.ty.ui;
    let (names, tail, room) = (s.unread(), format!(" for {what}"), EMPTY_LOOKING - 16.0 - 8.0);
    let whole = fit_folders(&names, &tail, font, f32::INFINITY, false);
    let words = fit_folders(&names, &tail, font, room, true);
    spinning("library-still-matching", whole, words, font, room, true, l).max_w(EMPTY_LOOKING).shrink()
}

/// "Still checking “Studio Share” for recordings…", with `tail` after the names, fit to `room`
/// (in two lines where it `wraps`): the names whole where they fit, one cut in its middle as
/// Finder cuts a long name where it doesn't, two or more counted.
fn fit_folders(names: &[String], tail: &str, font: rune::TextStyle, room: f32, wraps: bool) -> String {
    let counted = format!("Still checking {} folders{tail}…", format::spelled(names.len()));
    let whole = match names {
        [one] => format!("Still checking “{one}”{tail}…"),
        [one, two] => format!("Still checking “{one}” and “{two}”{tail}…"),
        _ => counted.clone(),
    };
    if fits(&whole, font, room, wraps) {
        return whole;
    }
    match names {
        [one] => (8..one.chars().count()).rev().map(|most| format!("Still checking “{}”{tail}…", format::middle(one, most))).find(|w| fits(w, font, room, wraps)).unwrap_or(whole),
        _ => counted,
    }
}

/// Whether `words` fit `room` in `font`: on a line, or in two where they wrap.
fn fits(words: &str, font: rune::TextStyle, room: f32, wraps: bool) -> bool {
    match wraps {
        true => rune::text::measure(words, &[], font, Some(room)).1 <= 2.0 * line_tall(font) + 0.5,
        false => rune::text::measure(words, &[], font, None).0 <= room + 0.5,
    }
}

/// How tall a line of `font` draws.
fn line_tall(font: rune::TextStyle) -> f32 {
    rune::text::measure("A", &[], font, None).1
}

/// The failures that stay until they're seen, in the page above the list (a toast that never
/// leaves would sit on the rows): the standing alert, the recovery a newer one took the place
/// of (its files aren't listed, and this is the way to them), then the index's.
fn alerts(s: &State, l: &Look, narrow: bool, cx: &rune::Cx<State>) -> Option<El> {
    // Each strip in a slot keyed by what it says, not by where it stands: the recovery that
    // moves up as the alert over it goes is the same slot moving, not a new strip beside the
    // ghost of the old. Its strip changes keys in it at once, whole; only the slot fades and
    // collapses, and Retry's and Copy Details' words still cross-fade.
    let slot = |n: &Notice, at: &str| {
        let id = if at == "index" { "index".to_owned() } else { n.title.clone() };
        leaving(el().key(format!("strip-{id}")).w_full().clip_rounded(l.k.radius.lg)).child(strip(s, l, n, at, narrow, cx).transition(rune::Transition::none()).instant_changes())
    };
    let strips: Vec<El> = [
        s.alert.as_ref().map(|n| slot(n, "alert")),
        s.alert_behind.as_ref().map(|n| slot(n, "behind")),
        s.index_alert.as_ref().map(|n| slot(n, "index")),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!strips.is_empty()).then(|| col().w_full().max_w(LIST_W).px(12.0).gap(8.0).children(strips))
}

/// `e` as one of the page's strips, or all of them: one that goes collapses as it fades, clipped,
/// so what's under it rises with its foot and no words draw over others as it leaves. It fades
/// first, in 0.12 s, ahead of its fold: its clip never cuts through words still drawn whole.
fn leaving(e: El) -> El {
    e.transition(rune::Transition::opacity().hold_layout()).transition_motion(rune::tok::motion::SETTLE, rune::Curve::tween(0.12, rune::Easing::EASE_OUT))
}

/// One failure's strip, its keys under `at`. The index's has no Dismiss: only a write that lands
/// closes it, as the Library on disk is behind until then. Narrow, its buttons take a row of
/// their own under the words, lined up with them.
fn strip(s: &State, l: &Look, n: &Notice, at: &str, narrow: bool, cx: &rune::Cx<State>) -> El {
    let k = &l.k;
    let key = |what: &str| format!("{at}-{what}");
    let neutral = |label: &str| Button::new(label.to_owned()).variant(ButtonVariant::Neutral).control_size(ControlSize::Small);
    // Each presses on Return as well as Space, as a toast's and an alert's buttons do: Return on
    // one is never the Library's Rename.
    let actions = match &n.action {
        Some(NoticeAction::Take(id)) => {
            let (open, reveal) = (id.clone(), id.clone());
            // Away, there's no file to show: Locate…, as the toast has.
            let first = if super::away(s, id) {
                neutral("Locate…").help("Choose where its file is now").on_press_tx(move |s: &mut State, tx| s.locate_from_alert(&reveal, tx)).build(k).press_on_return().key(key("locate"))
            } else {
                neutral("Show in Finder").on_press_tx(move |s: &mut State, tx| s.reveal_take(&reveal, tx)).build(k).press_on_return().key(key("reveal"))
            };
            Some(row().gap(6.0).center_y().child(first).child(neutral("Open").on_press_tx(move |s: &mut State, tx| s.open_take(&open, tx)).build(k).press_on_return().key(key("open"))))
        }
        Some(NoticeAction::Retry) => {
            Some(
                row()
                    .gap(6.0)
                    .center_y()
                    .children(s.unindexed_reveal().map(|(shown, help)| {
                        neutral("Show in Finder")
                            .help(shown)
                            .on_press_tx(|s: &mut State, tx| s.reveal_unindexed(tx))
                            .build(k).press_on_return()
                            .key(key("reveal"))
                            .description(help)
                    }))
                    // Its words cross-fade to "Retrying…" in a strip whose other changes land.
                    .child(super::retry(s, k, ButtonVariant::Neutral, ControlSize::Small, true).press_on_return().key(key("retry")).animated_changes()),
            )
        }
        Some(NoticeAction::Folder(kind)) => {
            let (kind, why) = (*kind, n.detail.clone());
            Some(row().child(neutral(super::choose_folder(kind)).on_press(move |_: &mut State| crate::open_settings_at(kind, why.clone())).build(k).press_on_return().key(key("folder")).description("Opens Settings at that folder’s Change… button")))
        }
        // Every file, selected, in its own folder; the strip stays until it's dismissed.
        Some(NoticeAction::Recovered(files)) => {
            let files = files.clone();
            // Their names under it, one to a line, as the toast's tooltip has them: the strip's
            // words count them and name their folder.
            let help = super::reveal_help(&files, n.list.as_deref());
            let description = super::every_file(&files, "Shows", "in Finder, selected");
            Some(row().child(neutral("Show in Finder").help(help).on_press_tx(move |s: &mut State, tx| super::reveal_all(s, tx, &files)).build(k).press_on_return().key(key("reveal")).description(description)))
        }
        Some(NoticeAction::Unsaved(folder)) => {
            let reveal = folder.clone().map(|dir| {
                let help = format!("Open {}", crate::format::tilde(&dir));
                neutral("Show in Finder").help(help.clone()).on_press_tx(move |_: &mut State, tx| { let _ = tx.open_path(&dir); }).build(k).press_on_return().key(key("reveal")).description(help)
            });
            Some(row().gap(6.0).center_y().children(reveal).child(neutral("Quit Anyway").on_press_tx(|s: &mut State, tx| s.quit_unsaved(tx)).build(k).press_on_return().key(key("quit"))))
        }
        _ => None,
    };
    // What macOS said, for a bug report or a search: its words in the tooltip, copied on a press.
    // The button says "Copied" a moment after, in the room "Copy Details" keeps, so nothing moves.
    let copied = s.details_copied.as_ref().is_some_and(|(a, _)| a == at);
    let copy = n.system.clone().zip(n.details()).map(|(system, details)| {
        let what = at.to_owned();
        neutral("Copy Details")
            .label_with(move |style, color| {
                let shown = |on: bool| if on { 1.0 } else { 0.0 };
                el().child(text("Copy Details").font(style).color(color).opacity(shown(!copied)))
                    .child(row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).justify_center().center_y().child(text("Copied").font(style).color(color).opacity(shown(copied))))
            })
            .help(format!("Copy this error and what macOS reported: {system}"))
            .on_press_tx(move |s: &mut State, tx| {
                tx.copy(details.clone());
                s.details_copied = Some((what.clone(), s.clock + 1.5));
                tx.announce("Details copied", rune::LiveRegion::Polite);
            })
            .build(k).press_on_return()
            .key(key("copy"))
            .label("Copy Details")
            .animated_changes()
    });
    let buttons = (actions.is_some() || copy.is_some()).then(|| row().gap(6.0).center_y().children(actions).children(copy));
    // Inset as the filter and summary line are, so its edge lines up with theirs.
    let behind = at == "behind";
    let dismiss = (at == "alert" || behind).then(|| {
        IconButton::new(&super::CLOSE)
            .variant(IconButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .label("Dismiss")
            // An error is an alert; word of what went well (a recovery that plays) is a notice.
            .help(if n.error { "Dismiss this alert" } else { "Dismiss this notice" })
            .on_press_tx(move |s: &mut State, tx| if behind { s.dismiss_behind(tx) } else { s.dismiss_strip(tx) })
            .build(k).press_on_return()
            .key(key("dismiss"))
    });
    // Its words broken as a toast's are, at the width they had, so a sentence isn't left a word
    // or two under a full line. On a 14 pt line, as macOS sets 11 pt text that wraps.
    let body = rune::TextStyle { line_height: 14.0, ..k.ty.small };
    let detail = cx.layout_with(&key("words"), |r| r[2]).map_or_else(|| n.detail.clone(), |w| super::balanced(&n.detail, body, w));
    let words = col()
        .key(key("words"))
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(n.title.clone()).font(k.ty.ui_medium).color(k.c.text_strong).wrap().a11y_hidden())
        .child(text(detail).font(body).color(k.c.text_base).wrap().a11y_hidden());
    // Narrow, the buttons go under the words, and the icon and Dismiss stand by the title, as a
    // toast's do; wide, the buttons beside them, all on the middle of the words. A failure is
    // amber, as its toast is; what isn't one (recordings recovered that all play, but aren't
    // listed) has the toast's tick, on the page's own card fill, and is a status, not an alert.
    let lead = match n.error {
        true => icon(&super::WARNING, 16.0).color(k.c.warning.icon),
        false => icon(&rune_kit::glyphs::CHECK, 16.0).color(k.c.icon_base),
    };
    let top = row().w_full().gap(10.0);
    let top = if narrow { top.items_start().child(el().size(16.0, 20.0).center().child(lead)) } else { top.center_y().child(lead) }.child(words);
    let (fill, edge) = if n.error { (k.c.warning.bg, k.c.warning.border) } else { (k.c.layer_01, k.c.border_weak) };
    let strip = col()
        .key(format!("library-{at}"))
        .w_full()
        .gap(8.0)
        .pl(14.0)
        .pr(8.0)
        .py(10.0)
        .radius(k.radius.lg)
        .fill(fill)
        .border(1.0, edge)
        // The recovery under a newer alert was said as it came: it's kept, not news again.
        .role(if behind { "group" } else if n.error { "alert" } else { "status" })
        // One sentence with a pause after the title; the buttons are reached by moving on.
        .label(format!("{}. {}", n.title, n.spoken.as_deref().unwrap_or(&n.detail)));
    if narrow {
        // Under the words, from their edge: the icon's 16 pt and its 10 pt gap. Dismiss keeps its
        // corner on the title's line, but comes last to Tab, after the buttons, as a toast's
        // close box does: its room in the top row is held, and it's pinned there, past the
        // strip's 10 pt padding.
        let room = dismiss.is_some().then(|| el().key(key("dismiss-room")).size(20.0, 20.0).a11y_hidden());
        strip.child(top.children(room)).children(buttons.map(|b| b.pl(26.0))).children(dismiss.map(|d| d.pin(None, Some(10.0), Some(8.0), None)))
    } else {
        strip.child(top.children(buttons).children(dismiss))
    }
}

/// All, Audio or Screen, when the Library holds both kinds; then what's listed, and its size.
fn scope_bar(s: &State, l: &Look, narrow: bool) -> El {
    let k = &l.k;
    let (audio, screen) = s.library.iter().fold((0, 0), |(a, v), r| if r.is_video() { (a, v + 1) } else { (a + 1, v) });
    // Counts only once the launch's read is in: the takes read so far aren't the Library's.
    let counted = |what: &str, n: usize| if s.reading.is_some() { what.to_owned() } else { format!("{what} ({n})") };
    let seg = (audio > 0 && screen > 0).then(|| {
        let current = match s.filter {
            Filter::All => 0,
            Filter::Audio => 1,
            Filter::Screen => 2,
        };
        SegmentedControl::new(&["All", "Audio", "Screen"], Some(current))
            .icon(1, &WAVE)
            .icon(2, &DISPLAY)
            .help(0, counted("Every recording", s.library.len()))
            .help(1, counted("Audio recordings", audio))
            .help(2, counted("Screen recordings", screen))
            .label("Show")
            .fit()
            .on_pick(|s: &mut State, i, _| {
                s.filter = [Filter::All, Filter::Audio, Filter::Screen][i];
            })
            .build(&l.seg)
            .key("library-filter")
    });
    let shown: Vec<&Recording> = s.visible().collect();
    let seconds: f64 = shown.iter().map(|r| r.seconds).sum();
    let bytes: u64 = shown.iter().map(|r| r.bytes).sum();
    // A search, or the kind filter, as a folder the launch showed the Library without is still
    // read: what it's found so far, as the rest may hold more, not a share of what's read.
    let typed = !s.search.text.trim().is_empty();
    let what = match (s.searching(), s.deferred.is_empty()) {
        (true, false) if typed && shown.len() == 1 => "1 match so far".to_owned(),
        (true, false) if typed => format!("{} matches so far", shown.len()),
        (true, false) => format!("{} so far", count(shown.len())),
        (true, true) => format!("{} of {}", shown.len(), s.library.len()),
        (false, _) => count(s.library.len()),
    };
    let summary = match (shown.is_empty(), narrow) {
        (true, _) => what,
        (false, true) => format!("{what} · {}", format::bytes(bytes)),
        (false, false) => format!("{what} · {} · {}", format::length(seconds), format::bytes(bytes)),
    };
    // The takes read so far aren't the Library's count, or a search's: none is given till the
    // launch's read is in. Past 0.6 s its place says the read is still going (`loading`).
    // Nor, as a folder's still read, is "0 matches so far": the page's middle says what's left.
    let summary = (s.reading.is_none() && (s.deferred.is_empty() || !shown.is_empty())).then_some(summary);
    row()
        .key("library-scope")
        .w_full()
        .max_w(LIST_W)
        .min_h(28.0)
        .px(12.0)
        .pb(10.0)
        .gap(12.0)
        .center_y()
        .children(seg)
        .child(el().grow(1.0))
        .children(loading(s, l, true).filter(|_| !shown.is_empty()))
        // Announced on every filter change: read with pauses, not as "dot".
        .children(summary.map(|summary| text(summary.clone()).font(l.tnum(11.0, 400.0)).color(k.c.text_muted).truncate().label(format::said(&summary)).live_region(rune::LiveRegion::Polite)))
}

/// Nothing under the scope and search: say so, and offer the way back.
fn no_match(s: &State, l: &Look) -> El {
    let k = &l.k;
    let query = s.search.text.trim();
    let what = match s.filter {
        Filter::All => "recordings",
        Filter::Audio => "audio recordings",
        Filter::Screen => "screen recordings",
    };
    // The search is named, not echoed: it's in its field in sight, whole, and a pasted name or
    // a long phrase would run on past the page or over lines. VoiceOver hears it, cut in its
    // middle where it's long, as a long name is: the field reads it whole.
    let line = if query.is_empty() { format!("No {what} yet") } else { format!("No {what} match this search") };
    let heard = if query.is_empty() { line.clone() } else { format!("No {what} match “{}”", format::middle(query, 60)) };
    // Matches under another filter: say where they are, on a line of their own, and go there
    // with the search kept.
    let elsewhere = if query.is_empty() || s.filter == Filter::All { 0 } else { s.visible_in(Filter::All).count() };
    let other = match (elsewhere, s.filter) {
        (0, _) => None,
        (1, Filter::Screen) => Some("One audio recording does.".to_owned()),
        (n, Filter::Screen) => Some(format!("{} audio recordings do.", format::spelled_first(n))),
        (1, _) => Some("One screen recording does.".to_owned()),
        (n, _) => Some(format!("{} screen recordings do.", format::spelled_first(n))),
    };
    // Each says what it changes: Clear Search keeps the scope, like Esc in the field; only
    // Show All widens it.
    #[derive(Clone, Copy)]
    enum Way {
        ShowAll,
        ClearSearch,
        AllMatches,
    }
    let (button, way) = match (query.is_empty(), elsewhere) {
        (true, _) => ("Show All", Way::ShowAll),
        (false, 0) => ("Clear Search", Way::ClearSearch),
        (false, _) => ("Show All Matches", Way::AllMatches),
    };
    col()
        .key("library-no-match")
        .w_full()
        .items_center()
        .gap(10.0)
        .pt(48.0)
        .child(icon(&SEARCH, 22.0).color(k.c.icon_muted))
        .child(
            col()
                .items_center()
                .gap(3.0)
                .role("status")
                .label(match &other {
                    Some(o) => format!("{heard}. {o}"),
                    None => format!("{heard}."),
                })
                .child(text(line).font(k.ty.body_medium).color(k.c.text_strong).align(Align::Center).wrap().max_w(420.0).a11y_hidden())
                .children(other.map(|o| text(o).font(k.ty.small).color(k.c.text_muted).align(Align::Center).a11y_hidden())),
        )
        .child(
            l.on_page(
                Button::new(button)
                    .variant(ButtonVariant::Neutral)
                    .on_press_tx(move |s: &mut State, tx| match way {
                        // Focus goes on to the first take it brings into sight, the next Space plays
                        // it: left to fall back, it would land on the filter just left behind.
                        Way::ShowAll | Way::AllMatches => {
                            s.filter = Filter::All;
                            let first = s.visible().next().map_or_else(|| "segment0".to_owned(), |r| format!("take-{}", r.id));
                            tx.focus(first, tx.focus_visible());
                        }
                        Way::ClearSearch => {
                            s.search = rune::TextEdit::new("");
                            tx.focus("library-search", true);
                        }
                    })
                    .build(&l.page)
                    .key("library-clear"),
            ),
        )
}
