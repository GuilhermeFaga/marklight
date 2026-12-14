use super::*;

fn field(c: &ThemeColors, edit: &rune::TextEdit, ui: UiStyle) -> El {
    text_input(edit, TextStyle::new(14., 400.))
        .autofocus()
        .single_line()
        .return_inserts_newline(false)
        .h(34.)
        .px(9.)
        .radius(ui.control_radius)
        .border(ui.control_border, ink(c.border_strong))
        .fill(ink(c.editor_bg))
        .color(ink(c.text_primary))
        .caret(ink(c.accent), ink(c.selection_bg))
}

fn heading(title: &str, c: &ThemeColors) -> El {
    label(title, c.text_strong).font(TextStyle::new(15., 600.))
}

fn with_error(panel: El, error: &Option<String>, c: &ThemeColors) -> El {
    if let Some(error) = error {
        panel.child(label(error, c.danger).wrap())
    } else {
        panel
    }
}

pub(super) fn overlay(s: &AppState) -> Option<El> {
    let c = &s.theme_colors;
    let ui = UiStyle::from_state(s);
    let panel = col()
        .role("dialog")
        .modal_tx(true, action(Command::CancelOverlay))
        .padding(22.)
        .gap(12.)
        .radius(ui.panel_radius)
        .border(ui.popup_border, ink(ui.panel_border_color))
        .fill(ink(c.sidebar_bg))
        .w_full()
        .shrink()
        .min_h(0.);
    let dialog = match &s.overlay {
        Overlay::None => return None,
        Overlay::Rename(m) => {
            let panel = panel
                .key("rename-dialog")
                .label("Rename note")
                .max_w(400.)
                .child(heading("Rename note", c))
                .child(
                    field(c, &m.input, ui)
                        .key("rename-input")
                        .label("Note name")
                        .w_full()
                        .on_edit_opt(|s: &mut AppState| s.rename_input_mut())
                        .on_submit(action(Command::CommitRename)),
                );
            with_error(panel, &m.error, c).child(
                row()
                    .justify_end()
                    .center_y()
                    .gap(8.)
                    .child(button(
                        c,
                        ui,
                        "btn-rename-cancel",
                        "Cancel",
                        Command::CancelOverlay,
                    ))
                    .child(primary(
                        c,
                        ui,
                        "btn-rename-confirm",
                        "Rename",
                        Command::CommitRename,
                    )),
            )
        }
        Overlay::Settings(m) => {
            let panel = panel
                .key("settings-dialog")
                .label("Settings")
                .max_w(550.)
                .scroll(ScrollSpec::default())
                .child(
                    row()
                        .center_y()
                        .child(heading("Settings", c).grow(1.))
                        .child(
                            button(c, ui, "btn-reload-themes", "Reload", Command::ReloadThemes)
                                .label("Reload themes")
                                .help("Reload themes and Omarchy state"),
                        )
                        .child(
                            button(c, ui, "btn-close-settings", "×", Command::CancelOverlay)
                                .label("Close settings"),
                        ),
                )
                .child(heading("Base folder", c))
                .child(
                    row()
                        .gap(6.)
                        .center_y()
                        .child(
                            field(c, &m.folder_input, ui)
                                .key("settings-folder-input")
                                .label("Base folder")
                                .grow(1.)
                                .shrink()
                                .min_w(0.)
                                .on_edit_opt(|s: &mut AppState| s.settings_folder_input_mut())
                                .on_submit(action(Command::ApplyBaseDirFromInput)),
                        )
                        .child(button(
                            c,
                            ui,
                            "btn-browse-folder",
                            "Browse...",
                            Command::PickBaseDirNative,
                        ))
                        .child(primary(
                            c,
                            ui,
                            "btn-apply-folder",
                            "Apply",
                            Command::ApplyBaseDirFromInput,
                        )),
                )
                .child(label(format!("Default: {DEFAULT_BASE_DIR}"), c.text_muted));
            let mut themes = col()
                .key("theme-list")
                .gap(5.)
                .scroll(ScrollSpec::default())
                .max_h(220.)
                .min_h(80.)
                .shrink();
            for t in &s.themes {
                let active = t.id == s.theme.id;
                let mut card = row()
                    .key(format!("theme-{}", t.id))
                    .cursor(Cursor::Pointer)
                    .h(36.)
                    .px(10.)
                    .center_y()
                    .gap(4.)
                    .radius(ui.card_radius)
                    .border(
                        ui.control_border,
                        ink(if active {
                            ui.selection_color(c)
                        } else {
                            c.border
                        }),
                    )
                    .hover_fill(ink(c.hover_bg))
                    .on_press(action(Command::SelectTheme(t.id.clone())));
                for index in [0, 5, 10, 13, 14] {
                    card = card.child(
                        el().size(14., 14.)
                            .radius(ui.control_radius.min(3.0))
                            .fill(ink(t.palette[index])),
                    );
                }
                card = card.child(
                    label(&t.name, c.text_primary)
                        .pl(6.)
                        .single_line()
                        .truncate_fade()
                        .shrink()
                        .grow(1.),
                );
                if active {
                    card = card.child(label("✓", c.accent));
                }
                themes = themes.child(card);
            }
            with_error(panel, &m.error, c)
                .child(
                    row()
                        .center_y()
                        .child(heading("Default mode", c).grow(1.))
                        .child(modes(c, ui, s.config.default_mode, true, false)),
                )
                .child(heading("Theme (Base16 / Omarchy)", c))
                .child(themes)
                .child(
                    label(
                        match &s.omarchy_theme {
                            Some(_) if s.active_omarchy().is_some() => {
                                "Following Omarchy. Choose another theme to opt out."
                            }
                            Some(_) => "Omarchy detected. Select it above to follow Omarchy.",
                            None => "Add Base16 YAML files to ~/.config/marklight/themes/",
                        },
                        c.text_muted,
                    )
                    .wrap(),
                )
        }
    };
    Some(
        col()
            .key("overlay-scrim")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .center()
            .padding(16.)
            .fill(rune::Color::BLACK.alpha(0.36))
            .child(dialog),
    )
}
