use super::*;

pub(super) fn view(s: &AppState) -> El {
    let c = &s.theme_colors;
    let (arrow, toggle_label) = if s.config.sidebar_collapsed {
        ("»", "Expand sidebar")
    } else {
        ("«", "Collapse sidebar")
    };
    let mut bar = row()
        .w_full()
        .h(40.)
        .center_y()
        .px(6.)
        .gap(4.)
        .fill(ink(c.tab_bar_bg))
        .border_sides([0., 0., 1., 0.], ink(c.border))
        .child(
            button(c, "btn-toggle-sidebar", arrow, Command::ToggleSidebar)
                .label(toggle_label)
                .help("Toggle sidebar (Ctrl+B)"),
        );
    let mut strip = row()
        .key("tab-strip")
        .h_full()
        .scroll_x()
        .scroll_x_wheel(true)
        .shrink()
        .min_w(0.);
    for tab in &s.tabs {
        let id = &tab.id;
        let mut item = row()
            .key(format!("tab-{id}"))
            .cursor(Cursor::Pointer)
            .h_full()
            .center_y()
            .pl(12.)
            .gap(6.)
            .hover_fill(ink(c.hover_bg))
            .on_press(action(Command::SelectTab(id.clone())))
            .on_middle_press(action(Command::CloseTab(id.clone())));
        if s.active_tab.as_ref() == Some(id) {
            item = item
                .fill(ink(c.active_tab_bg))
                .border_sides([0., 0., 2., 0.], ink(c.accent));
        }
        item = item.child(
            label(tab.display_title(), c.text_primary)
                .max_w(155.)
                .single_line()
                .truncate_fade(),
        );
        if tab.is_dirty() {
            item = item.child(label("•", c.accent));
        }
        if tab.archived {
            item = item.child(
                label("Archived", c.archived_badge)
                    .font(TextStyle::new(11., 500.))
                    .px(5.)
                    .py(2.)
                    .radius(6.)
                    .fill(ink(c.archived_badge).alpha(0.12)),
            );
        }
        strip = strip.child(
            item.child(
                button(
                    c,
                    format!("tab-close-{id}"),
                    "×",
                    Command::CloseTab(id.clone()),
                )
                .label("Close tab"),
            ),
        );
    }
    bar = bar
        .child(strip)
        .child(button(c, "tab-new", "+", Command::NewNote).label("New tab"))
        .child(
            el().key("tab-bar-empty")
                .h_full()
                .grow(1.)
                .on_double_press(action(Command::NewNote)),
        );
    if let Some(tab) = s.active_tab_ref() {
        bar = bar
            .child(modes(c, tab.mode, false, tab.archived))
            .child(button(
                c,
                "btn-archive-active",
                if tab.archived { "Restore" } else { "Archive" },
                Command::ToggleArchiveActive,
            ));
    }
    if s.config.sidebar_collapsed {
        bar = bar.child(button(
            c,
            "btn-settings-top",
            "Settings",
            Command::OpenSettings,
        ));
    }
    bar
}
