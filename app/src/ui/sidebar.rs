//! Places (Record, Library), the newest takes, and the recordings folder.

use super::{LIBRARY, Look, RECORD, REVEAL, source_tile};
use crate::format;
use crate::library;
use crate::state::{Rec, RenameAt, Screen, State};
use rune::{LoopSpec, el, row};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarSection};

const RECENT: usize = 8;

pub fn view(s: &State, l: &Look) -> rune::El {
    let k = &l.k;
    let recording_dot = || {
        row().size(16.0, 16.0).center().child(
            el().size(8.0, 8.0).radius(4.0).fill(l.red).looping(LoopSpec::opacity(1.4, 0.0, 0.35, 1.0)),
        )
    };
    let mut record = SidebarRow::new("Record")
        .icon(&RECORD)
        .height(32.0)
        .selected(s.screen == Screen::Record)
        .on_select(|s: &mut State, _| s.open(Screen::Record));
    record = match &s.rec {
        Rec::Recording(_) | Rec::Starting(_) => record.trailing(recording_dot()),
        _ => record.detail("⌥⌘R"),
    };
    let count = s.library.len();
    let library_row = SidebarRow::new("Library")
        .icon(&LIBRARY)
        .height(32.0)
        .detail(if count > 0 { count.to_string() } else { String::new() })
        .selected(matches!(s.screen, Screen::Library))
        .on_select(|s: &mut State, _| s.open(Screen::Library));

    let rows = s.library.iter().take(RECENT).map(|r| {
        let (id, rename) = (r.id.clone(), r.id.clone());
        let selected = matches!(&s.screen, Screen::Detail(d) if *d == r.id);
        let mut row = SidebarRow::new(r.title.clone())
            .height(44.0)
            .avatar(source_tile(s, l, r, 20.0))
            .subtitle(format!("{} · {}", format::short_when(r.created, s.now), format::clock(r.seconds)))
            .selected(selected)
            .on_select(move |s: &mut State, _| s.open(Screen::Detail(id.clone())))
            .on_double_click(move |s: &mut State, _| s.start_rename(&rename, RenameAt::Sidebar));
        if s.renaming(&r.id, RenameAt::Sidebar) {
            row = row.renaming(
                &s.rename_edit,
                |s: &mut State| &mut s.rename_edit,
                |s: &mut State, _| s.commit_rename(),
                |s: &mut State, _| s.cancel_rename(),
            );
        }
        row.build(k).key(format!("recent-{}", r.id))
    });

    let mut sb = Sidebar::new()
        .label("Medio")
        .inset(0.0)
        .header_gap(2.0)
        .header_padding(0.0, 14.0)
        .row_gap(2.0)
        .header(record.build(k).key("nav-record"))
        .header(library_row.build(k).key("nav-library"));
    if count > 0 {
        sb = sb.section(SidebarSection::new("Recent").key("recent").rows(rows));
    }
    sb.footer(
        SidebarRow::new("Recordings Folder")
            .icon(&REVEAL)
            .height(32.0)
            .on_select(|_: &mut State, tx| {
                let dir = library::recordings_dir();
                let _ = std::fs::create_dir_all(&dir);
                let _ = tx.open_path(dir);
            })
            .build(k)
            .key("nav-folder"),
    )
    .build(k)
}
