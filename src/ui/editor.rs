use super::*;
use crate::markdown;
use rune_kit::{Kit, Markdown, MarkdownStyle};

pub(super) fn paste_media(s: &mut AppState, content: &rune::ClipboardContent, tx: &mut Tx) -> bool {
    if !content.files().is_empty() {
        s.dispatch(Command::PasteFiles(content.files().to_vec()), tx);
        return true;
    }
    if let Some(image) = content.image() {
        s.dispatch(
            Command::PasteImage {
                png: image.png().to_vec(),
            },
            tx,
        );
        return true;
    }
    false
}

fn enter_task(s: &mut AppState, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if ev.key != Key::Enter || ev.mods != rune::Mods::NONE || !matches!(s.overlay, Overlay::None) {
        return false;
    }
    let plan = {
        let Some(tab) = s.active_tab_ref() else {
            return false;
        };
        if tab.archived
            || !matches!(tab.mode, ViewMode::Raw | ViewMode::Preview)
            || tab.edit.preedit().is_some()
        {
            return false;
        }
        let (start, end) = tab.edit.range();
        match markdown::task_enter(&tab.edit.text, start, end) {
            Some(plan) => plan,
            None => return false,
        }
    };
    let Some(tab) = s.active_tab_mut() else {
        return false;
    };
    tab.edit.undo_group(|edit| {
        edit.set_selection(plan.range.start, plan.range.end);
        edit.insert_user(&plan.insert);
        edit.set_selection(plan.caret, plan.caret);
    });
    s.dispatch(Command::MarkActiveEdited, tx);
    true
}

fn inline_image(s: &AppState, idx: usize, embed: markdown::ImageEmbed, ui: UiStyle) -> El {
    let c = &s.theme_colors;
    match s.resolve_image(&embed.src) {
        Some(img) if img.is_ready() && img.error().is_none() => {
            let [w, h] = img
                .intrinsic_size()
                .or_else(|| img.size().map(|[w, h]| [w as f32, h as f32]))
                .unwrap_or([320., 200.]);
            let scale = (640. / w).min(380. / h).min(1.);
            col()
                .key(format!("inline-img-{idx}"))
                .w_full()
                .py(6.)
                .child(
                    el().role("image")
                        .label(if embed.alt.is_empty() {
                            embed.src
                        } else {
                            embed.alt
                        })
                        .size(w * scale, h * scale)
                        .pixels(img.pixels())
                        .radius(ui.card_radius)
                        .border(ui.control_border, ink(c.border)),
                )
        }
        Some(img) if img.error().is_none() => row()
            .key(format!("inline-img-loading-{idx}"))
            .h(36.)
            .px(10.)
            .center()
            .radius(ui.card_radius)
            .fill(ink(c.sidebar_bg))
            .child(label("Loading image...", c.text_muted)),
        Some(_) => {
            let src = embed.src;
            row()
                .key(format!("inline-img-missing-{idx}"))
                .px(10.)
                .py(5.)
                .radius(ui.panel_radius)
                .fill(ink(c.sidebar_bg))
                .child(
                    label(
                        format!("Unsupported or unreadable image: {src}"),
                        c.text_muted,
                    )
                    .wrap(),
                )
        }
        None => {
            let src = embed.src;
            let message = if src.starts_with("http://") || src.starts_with("https://") {
                format!("Remote image: {src}")
            } else {
                format!("Image not found: {src}")
            };
            row()
                .key(format!("inline-img-missing-{idx}"))
                .px(10.)
                .py(5.)
                .radius(ui.panel_radius)
                .fill(ink(c.sidebar_bg))
                .child(label(message, c.text_muted).wrap())
        }
    }
}

pub(super) fn view(s: &AppState, kit: &Kit, style: &MarkdownStyle) -> El {
    let c = &s.theme_colors;
    let ui = UiStyle::from_state(s);
    let mut canvas = col().w_full().grow(1.).shrink().min_h(0.);
    let Some(tab) = s.active_tab_ref() else {
        s.clear_retained_images();
        return canvas
            .center()
            .gap(12.)
            .child(label("No note open", c.text_strong).font(TextStyle::new(21., 600.)))
            .child(primary(
                c,
                ui,
                "btn-empty-new",
                "New note",
                Command::NewNote,
            ))
            .child(label("Ctrl+N  New note     Ctrl+,  Settings", c.text_muted));
    };
    if tab.archived {
        canvas = canvas.child(
            row()
                .h(38.)
                .center()
                .gap(12.)
                .fill(ink(c.archived_badge).alpha(0.09))
                .child(label("Archived (settled) — Read-only", c.archived_badge))
                .child(button(
                    c,
                    ui,
                    "btn-restore-banner",
                    "Restore",
                    Command::RestoreNote(tab.id.clone()),
                )),
        );
    }
    let mode = if tab.archived {
        ViewMode::Read
    } else {
        tab.mode
    };
    let body = match mode {
        ViewMode::Read => {
            let content = if tab.edit.text.is_empty() {
                s.clear_retained_images();
                label("This note is empty.", c.text_muted)
            } else {
                let mut images = std::collections::HashMap::new();
                let mut kept = std::collections::HashSet::new();
                for src in markdown::image_sources(&tab.edit.text) {
                    if images.contains_key(&src) {
                        continue;
                    }
                    if let Some((path, img)) = s.resolve_image_with_path(&src) {
                        kept.insert(path);
                        images.insert(src, img);
                    }
                }
                s.retain_only_images(&kept);
                let mut md = Markdown::new(&tab.edit.text)
                    .images(move |src| images.get(src).cloned())
                    .style(style.clone())
                    .selectable(true)
                    .wrap_anywhere(true)
                    .on_link_tx(|s: &mut AppState, url, tx| {
                        s.dispatch(Command::OpenLink(url.to_owned()), tx);
                    });
                if tab.archived {
                    md = md.tasks_read_only();
                } else {
                    md = md.on_task_tx(|s: &mut AppState, _, marker_offset, checked, tx| {
                        s.dispatch(
                            Command::ToggleTaskCheckbox {
                                marker_offset,
                                checked,
                            },
                            tx,
                        );
                    });
                }
                md.build(kit)
            };
            content.key("read-view")
        }
        ViewMode::Raw | ViewMode::Preview => {
            let mut mapped_links: Vec<rune::Link> = Vec::new();
            let mut input = if mode == ViewMode::Raw {
                s.clear_retained_images();
                text_input(&tab.edit, TextStyle::new(14., 400.).mono().lh(22.4))
                    .key(format!("editor-raw-{}", tab.id))
                    .placeholder("Write Markdown...", ink(c.text_muted))
                    .spans(markdown::compute_raw_spans(&tab.edit.text, c))
            } else {
                let mut live =
                    markdown::compute_live_decorations(&tab.edit.text, tab.active_lines(), c);
                if tab.edit.preedit().is_some() {
                    // Only an active IME composition needs the adjusted map; keep it exact.
                    let mut preview_edit = tab.edit.clone();
                    preview_edit.set_concealed(live.conceal.clone());
                    preview_edit.set_replacements(live.replacements.clone());
                    let dmap = preview_edit.display_map_cow();
                    live.links.retain_mut(|link| {
                        let start = dmap.model_to_display(link.start as usize);
                        let end = dmap.model_to_display_end(link.end as usize);
                        if start >= end {
                            return false;
                        }
                        link.start = start as u32;
                        link.end = end as u32;
                        true
                    });
                } else {
                    markdown::map_links_to_display(
                        &mut live.links,
                        &live.conceal,
                        &live.replacements,
                        tab.edit.text.len(),
                    );
                }
                let mut kept = std::collections::HashSet::new();
                for embed in &live.images {
                    if let Some((path, _)) = s.resolve_image_with_path(&embed.src) {
                        kept.insert(path);
                    }
                }
                s.retain_only_images(&kept);
                mapped_links = live.links;
                let mut input = text_input(&tab.edit, TextStyle::new(15.5, 400.).lh(25.575))
                    .key(format!("editor-preview-{}", tab.id))
                    .placeholder("Start writing...", ink(c.text_muted))
                    .spans(live.spans)
                    .strikes(live.strikes)
                    .conceal(live.conceal)
                    .replace_ranges(live.replacements)
                    .line_fills(live.line_fills);
                for (idx, embed) in live.images.into_iter().enumerate() {
                    input = input.line_widget_auto(embed.line_end, inline_image(s, idx, embed, ui));
                }
                input.on_input_press(|s: &mut AppState, press: &rune::InputPress, tx: &mut Tx| {
                    let Some(tab) = s.active_tab_ref() else {
                        return false;
                    };
                    let Some(byte) = press.glyph_offset() else {
                        return false;
                    };
                    let mods = press.mods();
                    if (mods.ctrl || mods.cmd) && !mods.shift && !mods.alt {
                        if let Some(url) = markdown::link_at_byte(&tab.edit.text, byte) {
                            s.dispatch(Command::OpenLink(url), tx);
                            return true;
                        }
                        return false;
                    }
                    if press.clicks() == 1
                        && !mods.shift
                        && !mods.ctrl
                        && !mods.cmd
                        && !mods.alt
                        && let Some((marker_offset, checked)) =
                            markdown::task_checkbox_at_byte(&tab.edit.text, byte)
                    {
                        s.dispatch(
                            Command::ToggleTaskCheckbox {
                                marker_offset,
                                checked,
                            },
                            tx,
                        );
                        return true;
                    }
                    false
                })
            };
            input = input
                .label(format!("Markdown editor: {}", tab.display_title()))
                .autofocus()
                .w_full()
                .min_h(180.)
                .wrap_anywhere()
                .return_inserts_newline(true)
                .color(ink(c.text_primary))
                .caret(ink(c.accent), ink(c.selection_bg))
                .on_input_paste(paste_media)
                .on_edit_opt(|s: &mut AppState| s.active_edit_mut())
                .on_input_key(enter_task)
                .on_input_change(action(Command::MarkActiveEdited));
            if mode == ViewMode::Preview {
                input = input
                    .link_cursor(Cursor::Pointer)
                    .on_link(|_: &mut AppState, _, _| {});
                for link in mapped_links {
                    input = input.link(link);
                }
            }
            input
        }
    };
    let column = col()
        .key(format!("editor-col-{}", tab.id))
        .w_full()
        .px(36.)
        .py(28.);
    canvas.child(
        col()
            .key(format!("canvas-{}-{}", tab.id, mode.label()))
            .w_full()
            .scroll(ScrollSpec::default())
            .grow(1.)
            .shrink()
            .min_h(0.)
            .child(column.child(body)),
    )
}

pub(super) fn toast(c: &ThemeColors, ui: UiStyle, msg: &StatusMessage) -> El {
    let accent = if msg.kind != StatusKind::Info {
        c.danger
    } else {
        c.accent
    };
    col()
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .justify_end()
        .padding(18.)
        .child(
            row().w_full().justify_end().child(
                el().key("status-toast")
                    .cursor(Cursor::Pointer)
                    .max_w(420.)
                    .padding(12.)
                    .radius(ui.group_radius)
                    .fill(ink(c.sidebar_bg))
                    .border(ui.control_border, ink(accent))
                    .on_press(action(Command::DismissStatus))
                    .child(label(&msg.text, c.text_primary).wrap()),
            ),
        )
}
