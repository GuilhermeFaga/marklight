mod editor;
mod icons;
mod settings;
mod sidebar;
mod style;
mod tab_bar;

use crate::{domain::*, themes::rgb_to_color as ink};
use rune::{Cursor, El, Key, ScrollSpec, TextStyle, Tx, col, el, row, text, text_input};
use style::UiStyle;

pub fn render_app(state: &AppState, _cx: &mut rune::Cx<AppState>) -> El {
    let c = &state.theme_colors;
    let kit = &state.kit;
    let ui = UiStyle::from_state(state);
    let spring = kit.motion.control;
    let collapsed = state.config.sidebar_collapsed;
    // Keep both panes mounted so Rune animates their own bounds across toggles.
    let mut sidebar_slot = el()
        .key("sidebar-pane")
        .role("region")
        .label("Sidebar")
        .w(if collapsed { 0.0 } else { 240.0 })
        .h_full()
        .clip_soft(0.0)
        .motion(spring)
        .child(
            sidebar::view(state)
                .pin(None, Some(0.0), Some(0.0), Some(0.0))
                .motion(spring)
                .opacity(if collapsed { 0.0 } else { 1.0 })
                .opacity_motion(rune::Curve::tween(0.16, rune::Easing::EASE_IN_OUT)),
        );
    if collapsed {
        sidebar_slot = sidebar_slot.a11y_hidden().inert();
    }
    let mut root = row()
        .key("app-shell")
        .w_full()
        .h_full()
        .fill(ink(c.editor_bg))
        .child(sidebar_slot)
        .child(
            col()
                .key("main-pane")
                .on_paste_content(|s: &mut AppState, content, tx| {
                    let _ = editor::paste_media(s, content, tx);
                })
                .on_drop_files(|s: &mut AppState, files, tx| {
                    if !files.is_empty() {
                        s.dispatch(Command::PasteFiles(files.to_vec()), tx);
                    }
                })
                .role("main")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h_full()
                .motion(spring)
                .child(tab_bar::view(state))
                .child(editor::view(state, kit, &state.markdown_style)),
        );
    if let Some(msg) = &state.status_message {
        root = root.child(editor::toast(c, ui, msg));
    }
    if let Some(dialog) = settings::overlay(state) {
        root = root.child(dialog);
    }
    root
}

fn action(cmd: Command) -> impl Fn(&mut AppState, &mut Tx) {
    move |s, tx| s.dispatch(cmd.clone(), tx)
}

fn label(value: impl Into<String>, color: Rgb) -> El {
    text(value.into())
        .font(TextStyle::new(13.0, 450.0))
        .color(ink(color))
}

fn button_base(
    c: &ThemeColors,
    ui: UiStyle,
    key: impl Into<String>,
    label_text: impl Into<String>,
    cmd: Command,
) -> El {
    let base = el()
        .key(key.into())
        .cursor(Cursor::Pointer)
        .label(label_text.into())
        .h(28.0)
        .min_w(28.0)
        .px(7.0)
        .center()
        .radius(ui.control_radius)
        .hover_fill(ink(c.hover_bg))
        .press_fill(ink(c.selection_bg))
        .on_press(action(cmd));
    if ui.button_border > 0.0 {
        base.border(ui.button_border, ink(c.border))
    } else {
        base
    }
}

fn button(c: &ThemeColors, ui: UiStyle, key: impl Into<String>, title: &str, cmd: Command) -> El {
    button_base(c, ui, key, title, cmd).child(label(title, c.text_primary))
}

fn primary(
    c: &ThemeColors,
    ui: UiStyle,
    key: &'static str,
    title: &'static str,
    cmd: Command,
) -> El {
    let base = el()
        .key(key)
        .cursor(Cursor::Pointer)
        .label(title)
        .h(32.0)
        .px(14.0)
        .center()
        .radius(ui.card_radius)
        .fill(ink(c.accent))
        .hover_brightness(1.08)
        .on_press(action(cmd));
    let base = if ui.button_border > 0.0 {
        base.border(ui.button_border, ink(c.border))
    } else {
        base
    };
    base.child(label(title, c.editor_bg))
}

fn modes(c: &ThemeColors, ui: UiStyle, selected: ViewMode, defaults: bool, archived: bool) -> El {
    let mut group = row()
        .padding(2.0)
        .radius(ui.group_radius)
        .fill(ink(c.sidebar_bg))
        .border(ui.control_border, ink(c.border));
    for mode in ViewMode::ALL {
        let key = format!(
            "{}mode-{}",
            if defaults { "default-" } else { "" },
            mode.label().to_lowercase()
        );
        let cmd = if defaults {
            Command::SetDefaultMode(mode)
        } else {
            Command::SetMode(mode)
        };
        let mut item = button(c, ui, key, mode.label(), cmd).h(24.0);
        if selected == mode {
            item = item.fill(ink(c.selection_bg));
        }
        if archived && mode != ViewMode::Read {
            item = item.disabled(true).cursor(Cursor::NotAllowed).opacity(0.45);
        }
        group = group.child(item);
    }
    group
}

pub fn handle_key(state: &mut AppState, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    use Command::*;
    let cmd = match ev.key {
        Key::Escape if !matches!(state.overlay, Overlay::None) => CancelOverlay,
        Key::Enter if matches!(state.overlay, Overlay::Rename(_)) => CommitRename,
        Key::Command(',') if matches!(state.overlay, Overlay::Settings(_)) => CancelOverlay,
        Key::Command('n') => NewNote,
        Key::Command('w') => CloseActiveTab,
        Key::Command('s') => SaveActiveNow,
        Key::Command('b') => ToggleSidebar,
        Key::Command('e') => CycleMode,
        Key::Command(',') => ToggleSettings,
        Key::Command('a') if ev.mods.shift => ToggleArchiveActive,
        Key::Tab if ev.mods.ctrl || ev.mods.cmd => {
            if ev.mods.shift {
                PrevTab
            } else {
                NextTab
            }
        }
        Key::Command(d @ '1'..='8') => SelectTabIndex(d as usize - '1' as usize),
        Key::Command('9') => SelectTabIndex(usize::MAX),
        Key::Function(2) => StartRenameActive,
        Key::Escape if state.status_message.is_some() => DismissStatus,
        _ => return false,
    };
    if matches!(state.overlay, Overlay::None) || matches!(cmd, CancelOverlay | CommitRename) {
        state.dispatch(cmd, tx);
    }
    true
}
