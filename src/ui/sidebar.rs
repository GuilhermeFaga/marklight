use super::icons::{Icon, icon_button};
use super::*;

pub(super) fn view(s: &AppState) -> El {
    let c = &s.theme_colors;
    let ui = UiStyle::from_state(s);
    let header = row()
        .h(44.0)
        .px(12.0)
        .center_y()
        .gap(4.0)
        .child(
            label("Marklight", c.text_strong)
                .font(TextStyle::new(15.0, 650.0))
                .grow(1.0),
        )
        .child(
            icon_button(
                c,
                ui,
                "btn-new-note",
                Icon::Plus,
                "New note",
                Command::NewNote,
            )
            .help("New note (Ctrl+N)"),
        );
    let archived = s.notes.iter().filter(|n| n.archived).count();
    let mut filters = row().px(8.0).gap(4.0);
    for (filter, key, title, count) in [
        (
            SidebarFilter::Active,
            "filter-active",
            "Active",
            s.notes.len() - archived,
        ),
        (
            SidebarFilter::Archived,
            "filter-archived",
            "Archived",
            archived,
        ),
    ] {
        let mut item = button(
            c,
            ui,
            key,
            &format!("{title} ({count})"),
            Command::SetSidebarFilter(filter),
        )
        .grow(1.0);
        if s.filter == filter {
            item = item.fill(ink(c.selection_bg));
        }
        filters = filters.child(item);
    }
    let notes = s.visible_notes();
    let mut list = col()
        .key("note-list")
        .padding(8.0)
        .gap(2.0)
        .scroll(ScrollSpec::default())
        .grow(1.0)
        .shrink()
        .min_h(0.0);
    if notes.is_empty() {
        list = list.child(
            label(
                if s.filter == SidebarFilter::Active {
                    "No notes yet"
                } else {
                    "No archived notes"
                },
                c.text_muted,
            )
            .padding(10.0),
        );
    }
    for note in notes {
        let id = &note.id;
        let mut item = row()
            .center_y()
            .h(34.0)
            .pl(10.0)
            .pr(3.0)
            .radius(ui.control_radius)
            .hover_fill(ink(c.hover_bg));
        if s.active_tab.as_ref() == Some(id) {
            item = item.fill(ink(c.hover_bg)).border_sides(
                [0., 0., 0., ui.selection_border],
                ink(ui.selection_color(c)),
            );
        }
        let mut open = row()
            .key(format!("note-{id}"))
            .cursor(Cursor::Pointer)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h_full()
            .center_y()
            .gap(4.0)
            .on_press(action(Command::OpenNote(id.clone())))
            .child(
                label(note.display_title(), c.text_primary)
                    .single_line()
                    .truncate_fade()
                    .shrink()
                    .min_w(0.0),
            );
        if s.tabs.iter().any(|t| t.id == *id && t.is_dirty()) {
            open = open.child(label("•", c.accent));
        }
        item = item.child(open);
        if note.archived {
            item = item.child(button(
                c,
                ui,
                format!("note-restore-{id}"),
                "Restore",
                Command::RestoreNote(id.clone()),
            ));
        } else {
            item = item
                .child(
                    icon_button(
                        c,
                        ui,
                        format!("note-rename-{id}"),
                        Icon::Pencil,
                        "Rename",
                        Command::StartRename(id.clone()),
                    )
                    .help("Rename"),
                )
                .child(
                    icon_button(
                        c,
                        ui,
                        format!("note-archive-{id}"),
                        Icon::Archive,
                        "Archive",
                        Command::ArchiveNote(id.clone()),
                    )
                    .help("Archive"),
                );
        }
        list = list.child(item);
    }
    let footer = row()
        .key("btn-settings")
        .cursor(Cursor::Pointer)
        .h(44.0)
        .center_y()
        .px(14.0)
        .gap(8.0)
        .border_sides([ui.control_border, 0., 0., 0.], ink(c.border))
        .hover_fill(ink(c.hover_bg))
        .on_press(action(Command::OpenSettings))
        .child(label("Settings", c.text_primary).grow(1.0))
        .child(
            el().size(8., 8.)
                .radius(ui.control_radius.min(4.0))
                .fill(ink(c.accent)),
        )
        .child(
            label(&s.theme.name, c.text_muted)
                .single_line()
                .truncate_fade()
                .shrink(),
        );
    col()
        .key("sidebar-content")
        .w(240.0)
        .h_full()
        .fill(ink(c.sidebar_bg))
        .border_sides([0., ui.control_border, 0., 0.], ink(c.border))
        .child(header)
        .child(filters)
        .child(list)
        .child(footer)
}
