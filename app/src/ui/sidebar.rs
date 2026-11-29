//! Places (Record, Library), the newest takes, and the recordings folder.

use super::library::{show_folder, take_menu};
use super::{LIBRARY, Look, RECORD, REVEAL, source_tile};
use crate::format;
use crate::library::Recording;
use crate::state::{Rec, RenameAt, Screen, State};
use rune::{el, row};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarSection};

/// The newest few from the last week: a way back to what was just made, not a second Library.
const RECENT: usize = 5;
const RECENT_DAYS: i64 = 7;

/// The takes the sidebar lists under Recent: today's and the six calendar days before it, the
/// same dates the Library's headings use, newest first.
pub fn recent(s: &State) -> Vec<&Recording> {
    let today = format::local(s.now).day_number;
    s.library.iter().filter(|r| today - format::local(r.created).day_number < RECENT_DAYS).take(RECENT).collect()
}

/// The selected row, marked at its leading edge, just inside where its ring is drawn: 2 × 14 pt,
/// centred on its height. Its fill alone, barely off the sidebar's in Dark, doesn't show which row it is at a
/// glance.
fn marked(row: rune::El, h: f32, l: &Look) -> rune::El {
    row.child(el().key("selected-mark").absolute(2.0, ((h - 14.0) / 2.0).round()).size(2.0, 14.0).radius(1.0).fill(l.mark).a11y_hidden())
}

pub fn view(s: &State, l: &Look) -> rune::El {
    let k = &l.k;
    let recording_dot = || row().size(16.0, 16.0).center().child(l.pulse(el().size(8.0, 8.0).radius(4.0).fill(l.red), 1.4, 0.0, 0.35));
    let mut record = SidebarRow::new("Record")
        .icon(&RECORD)
        .height(32.0)
        .selected(s.screen == Screen::Record)
        .on_select(|s: &mut State, _| s.open(Screen::Record));
    if let Rec::Recording(_) | Rec::Starting(_) = &s.rec {
        record = record.trailing(recording_dot());
    }
    // No count till the launch's read of the Library is in: the takes read so far aren't it.
    let count = if s.reading.is_some() { 0 } else { s.library.len() };
    let mut library_row = SidebarRow::new("Library")
        .icon(&LIBRARY)
        .height(32.0)
        .detail(if count > 0 { count.to_string() } else { String::new() })
        .selected(matches!(s.screen, Screen::Library))
        .on_select(|s: &mut State, _| s.open(Screen::Library));
    // A folder's look going on with its toast closed turns here, from any other page, as the
    // Library's own line says it there: the look goes on, and what it finds goes in the Library.
    let looking = s.looking_unseen().filter(|_| s.screen != Screen::Library);
    if looking.is_some() {
        library_row = library_row.trailing(super::spinner(12.0, k.c.icon_muted).a11y_hidden());
    }

    // Today and the six calendar days before it, the same dates the Library's headings use.
    let recent = recent(s);
    let any_recent = !recent.is_empty();
    let rows = recent.into_iter().map(|r| {
        let (id, rename, menu) = (r.id.clone(), r.id.clone(), r.id.clone());
        let selected = matches!(&s.screen, Screen::Detail(d) if *d == r.id);
        // A title Medio made holds the source and the time: the row splits them, the source as
        // its title and the day and time under it, rather than cut the date off and say it twice.
        let when = format::short_when(r.created, s.now);
        let (title, when) = if super::library::auto_titled(r) {
            let time = format::time_of_day(r.created);
            (r.source.clone(), if when == time { when } else { format!("{when}, {time}") })
        } else {
            (r.title.clone(), when)
        };
        // A take whose file is away says so as its Library row does: its tile dimmed, and its
        // status after its name and day. One kept in a temporary folder plays, and one that may
        // not play may yet: they're only said.
        let away = r.gone.map(|g| format!(", {}", g.short().to_lowercase())).unwrap_or_default();
        let staged = if r.gone.is_none() && crate::library::meant_path(&r.path).is_some() { ", in a temporary folder" } else { "" };
        let doubt = if r.gone.is_none() && s.doubtful.contains(&r.id) { ", may not play" } else { "" };
        let said = format!("{title}, {when}{away}{staged}{doubt}");
        let mut row = SidebarRow::new(title)
            .height(44.0)
            .avatar(source_tile(s, l, r, 20.0).opacity(if r.gone.is_some() { 0.5 } else { 1.0 }))
            // When on the left, how long on the right, as Voice Memos lists them.
            .subtitle(when)
            .detail(format::clock(r.seconds))
            .selected(selected)
            // Arrowed to, or Return on the row, focus stays in the list as in Finder's sidebar:
            // the page opens beside it. A click goes on to the page's Play, as from the Library.
            .on_select(move |s: &mut State, tx| {
                if tx.by_keys() && tx.focused().is_some_and(|k| k.starts_with("recent-") || k.starts_with("nav-")) {
                    s.open(Screen::Detail(id.clone()));
                } else {
                    s.open_take(&id, tx);
                }
            })
            .on_double_click(move |s: &mut State, _| s.start_rename(&rename, RenameAt::Sidebar));
        if s.renaming(&r.id, RenameAt::Sidebar) {
            row = row.renaming(
                &s.rename_edit,
                |s: &mut State| &mut s.rename_edit,
                |s: &mut State, tx| s.end_rename(tx, true),
                |s: &mut State, tx| s.end_rename(tx, false),
            );
        }
        // The length as words: "42:18" alone reads as a time of day. Selected, it keeps its fill
        // under the pointer, as a Mac sidebar's row does, so its smaller words keep their contrast.
        // Arrowed to, its ring is drawn inside it, as the Library's rows draw theirs: a list's
        // rows draw none of their own.
        let row = row.build(k).focus_ring(2.0, -2.0, l.ring);
        let row = if selected { marked(row.hover(rune::Color::TRANSPARENT), 44.0, l) } else { row };
        row.key(format!("recent-{}", r.id))
            .label(said)
            .description(format::spoken(r.seconds))
            .on_secondary_press(move |s: &mut State, at, tx| take_menu(s, &menu, RenameAt::Sidebar, at, tx))
    });

    // Record and Library as the recent takes are: the ring inside the row when arrowed to, and
    // selected, the fill kept under the pointer, so the count beside it keeps its contrast.
    let place = |row: rune::El, selected: bool| {
        let row = row.focus_ring(2.0, -2.0, l.ring);
        if selected { marked(row.hover(rune::Color::TRANSPARENT), 32.0, l) } else { row }
    };
    // Record, Library and the recent takes are one list, as Finder's sidebar is: one Tab stop
    // landing on the page that's open, Up and Down moving through them and opening each. The
    // folder row stays apart, under it: it opens Finder, which an arrow key mustn't.
    let mut sb = Sidebar::new()
        .label("Recordings")
        .inset(0.0)
        .row_gap(2.0)
        .child(place(record.build(k), s.screen == Screen::Record).key("nav-record").help(match s.hotkey() {
            // One line, in the words of the caption under the Record button.
            Some(keys) => format!("Record (⌘1), or {keys} from any app"),
            None => "Record (⌘1)".to_owned(),
        }))
        .child({
            let row = place(library_row.build(k), s.screen == Screen::Library).key("nav-library");
            match looking {
                Some(said) => {
                    row.description(if count > 0 { format!("{count}, {said}") } else { said.clone() }).help(format!("{said}… (⌘2)"))
                }
                None => row.help("Play, find and rename your recordings (⌘2)"),
            }
        });
    if any_recent {
        // The places and the takes keep the 14 pt they had as header and list.
        sb = sb.child(el().key("places-end").h(10.0).a11y_hidden()).section(SidebarSection::new("Recent").key("recent").rows(rows));
    }
    // A hairline keeps the recent takes, which scroll, apart from the folder, which doesn't. Its
    // ring is drawn inside it, as the rows above draw theirs.
    sb.footer(
        rune::col().w_full().pt(6.0).border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_weak).child(
            SidebarRow::new("Recordings Folder")
                .icon(&REVEAL)
                .height(32.0)
                .on_select(move |s: &mut State, tx| show_folder(s, tx, "nav-folder"))
                .build(k)
                .focus_ring(2.0, -2.0, l.ring)
                .press_on_return()
                .key("nav-folder"),
        ),
    )
    .build(k)
}
