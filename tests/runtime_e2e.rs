use marklight::{
    app,
    domain::{AppConfig, AppState, Command, ViewMode},
    storage, ui,
};
use rune::{
    ClipboardContent, ClipboardImage, Cursor, ElementInfo, Env, Key, KeyEvent, Mods, PointerButton,
    Runtime,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime},
};

type Rt = Runtime<AppState>;
const MARKDOWN: &str = "# Title\n\n**Bold** and *italic* and `code` and [link](https://example.com)\n- item\n- [x] done\n> quote";

struct Sandbox(PathBuf);
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn launch_sized(size: (f32, f32)) -> (Sandbox, Rt) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "marklight-ui-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    let sandbox = Sandbox(root.clone());
    let base = root.join("notes");
    let themes = root.join("themes");
    let config = root.join("config.toml");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&themes).unwrap();
    let old = base.join("Alpha.md");
    fs::write(&old, "original").unwrap();
    fs::File::options()
        .write(true)
        .open(old)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    fs::write(base.join("Bravo.md"), MARKDOWN).unwrap();
    let mut yaml = String::from("scheme: Aurora\nauthor: Test\nbase00: '123456'\n");
    for i in 1..16 {
        yaml.push_str(&format!("base0{i:X}: 'eeeeee'\n"));
    }
    fs::write(themes.join("aurora.yaml"), yaml).unwrap();
    storage::save_config(
        &config,
        &AppConfig {
            base_dir: base.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(storage::load_config(&config).unwrap().base_dir, base);
    let omarchy = marklight::themes::OmarchyPaths::new(
        root.join("config"),
        root.join("state"),
        root.join("install"),
    );
    let state = app::init_with_paths_and_omarchy(config, themes, omarchy);
    let mut rt = Runtime::new(state, ui::render_app, size, Env::new(true, 1.));
    rt.on_key = Some(ui::handle_key);
    rt.poll = Some(app::poll);
    rt.frame(0.);
    (sandbox, rt)
}

fn launch() -> (Sandbox, Rt) {
    launch_sized((1400., 1000.))
}

fn press(rt: &mut Rt, key: Key, shift: bool) {
    let ctrl = matches!(key, Key::Command(_) | Key::Tab);
    rt.key(KeyEvent {
        key,
        mods: Mods {
            ctrl,
            cmd: ctrl,
            shift,
            ..Default::default()
        },
    });
    rt.frame(0.01);
}
fn ctrl(rt: &mut Rt, c: char) {
    press(rt, Key::Command(c), false);
}
fn replace(rt: &mut Rt, key: &str, value: &str) {
    rt.click(key);
    ctrl(rt, 'a');
    rt.paste(value);
    rt.frame(0.01);
}
#[track_caller]
fn active(rt: &Rt, id: &str) {
    assert_eq!(rt.state.active_tab.as_deref(), Some(id));
}
#[track_caller]
fn visible(rt: &Rt, key: &str) {
    assert!(rt.find(key).is_some(), "missing {key}");
}
fn persisted(rt: &Rt) -> AppConfig {
    storage::load_config(&rt.state.config_path).unwrap()
}

fn rect_of(rt: &Rt, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|el| el.path.ends_with(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
        .rect
}

#[test]
fn sidebar_orders_recent_notes_and_persists_collapse() {
    let (_dir, mut rt) = launch();
    assert!(rt.find("note-Bravo.md").unwrap().1 < rt.find("note-Alpha.md").unwrap().1);
    rt.click("note-Bravo.md");
    let open_sidebar = rect_of(&rt, "sidebar-pane");
    let open_main = rect_of(&rt, "main-pane");
    let open_editor = rect_of(&rt, "editor-preview-Bravo.md");
    assert!((open_sidebar[2] - 240.0).abs() < 1.0);

    rt.click("btn-toggle-sidebar");
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    let closed_sidebar = rect_of(&rt, "sidebar-pane");
    let closed_main = rect_of(&rt, "main-pane");
    let closed_editor = rect_of(&rt, "editor-preview-Bravo.md");
    assert!(
        closed_sidebar[2] < 1.0,
        "sidebar should collapse to 0 width"
    );
    assert!(
        (closed_main[2] - open_main[2] - 240.0).abs() < 2.0,
        "main pane should expand by sidebar width"
    );
    assert!(
        (closed_editor[2] - open_editor[2] - 240.0).abs() < 2.0,
        "editor should expand responsively when sidebar collapses"
    );
    for key in ["note-Bravo.md", "note-Alpha.md", "btn-settings"] {
        assert!(
            rt.try_click(key).is_err(),
            "{key} must not be clickable while sidebar is collapsed"
        );
    }
    visible(&rt, "btn-toggle-sidebar");
    assert!(
        rt.find("btn-settings-top").is_none(),
        "settings only lives in the sidebar footer"
    );
    assert!(persisted(&rt).sidebar_collapsed);

    ctrl(&mut rt, 'b');
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!((rect_of(&rt, "sidebar-pane")[2] - 240.0).abs() < 1.0);
    rt.try_click("note-Alpha.md")
        .expect("note clickable after expanding sidebar");
    assert!(!persisted(&rt).sidebar_collapsed);
}

#[test]
fn tabs_reuse_switch_and_close_only_the_target() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    rt.click("note-Bravo.md");
    active(&rt, "Bravo.md");
    rt.click("note-Alpha.md");
    active(&rt, "Alpha.md");
    assert_eq!(rt.state.tabs.len(), 2);
    rt.click("tab-Bravo.md");
    active(&rt, "Bravo.md");
    rt.click("tab-new");
    active(&rt, "Untitled.md");
    rt.click("tab-Bravo.md");
    let (x, y) = rt.find("tab-Alpha.md").unwrap();
    rt.button_down(x, y, PointerButton::Middle);
    rt.button_up(x, y, PointerButton::Middle);
    rt.frame(0.01);
    active(&rt, "Bravo.md");
    assert!(rt.find("tab-Alpha.md").is_none());
    assert_eq!(rt.state.tabs.len(), 2);
    rt.click("tab-close-Untitled.md");
    active(&rt, "Bravo.md");
    assert_eq!(rt.state.tabs.len(), 1);
}

#[test]
fn new_button_and_empty_strip_double_click_create_distinct_notes() {
    let (_dir, mut rt) = launch();
    rt.click("tab-new");
    active(&rt, "Untitled.md");
    assert!(rt.find("note-Untitled.md").is_none());
    rt.click("tab-bar-empty");
    assert_eq!(rt.state.tabs.len(), 1);
    rt.click("tab-bar-empty");
    active(&rt, "Untitled 2.md");
    assert_eq!(rt.state.tabs.len(), 2);
    for name in ["Untitled.md", "Untitled 2.md"] {
        assert!(!rt.state.resolved_base_dir.join(name).exists());
    }
    assert!(persisted(&rt).open_tabs.is_empty());
    assert_eq!(persisted(&rt).active_tab, None);
}

#[test]
fn blank_draft_typing_creates_note_and_clearing_removes_it() {
    let (_dir, mut rt) = launch();
    let base = rt.state.resolved_base_dir.clone();
    rt.click("tab-new");
    active(&rt, "Untitled.md");
    assert!(!base.join("Untitled.md").exists());
    assert!(rt.find("note-Untitled.md").is_none());
    assert!(persisted(&rt).open_tabs.is_empty());
    assert_eq!(persisted(&rt).active_tab, None);

    replace(&mut rt, "editor-preview-Untitled.md", "hello");
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    assert!(!base.join("Untitled.md").exists());
    for _ in 0..12 {
        rt.frame(0.05);
    }
    assert_eq!(
        fs::read_to_string(base.join("Untitled.md")).unwrap(),
        "hello"
    );
    visible(&rt, "note-Untitled.md");
    let config = persisted(&rt);
    assert_eq!(config.open_tabs, ["Untitled.md"]);
    assert_eq!(config.active_tab.as_deref(), Some("Untitled.md"));

    replace(&mut rt, "editor-preview-Untitled.md", "   ");
    for _ in 0..12 {
        rt.frame(0.05);
    }
    assert!(!base.join("Untitled.md").exists());
    assert!(rt.find("note-Untitled.md").is_none());
    active(&rt, "Untitled.md");
    assert!(rt.state.active_tab_ref().unwrap().is_draft());
    let config = persisted(&rt);
    assert!(config.open_tabs.is_empty());
    assert_eq!(config.active_tab, None);

    replace(&mut rt, "editor-preview-Untitled.md", "back");
    for _ in 0..12 {
        rt.frame(0.05);
    }
    assert_eq!(
        fs::read_to_string(base.join("Untitled.md")).unwrap(),
        "back"
    );
    visible(&rt, "note-Untitled.md");
    assert_eq!(persisted(&rt).active_tab.as_deref(), Some("Untitled.md"));
}

#[test]
fn shortcuts_navigate_cycle_modes_and_save_immediately() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    rt.click("note-Bravo.md");
    ctrl(&mut rt, 'n');
    active(&rt, "Untitled.md");
    ctrl(&mut rt, '1');
    active(&rt, "Alpha.md");
    press(&mut rt, Key::Tab, false);
    active(&rt, "Bravo.md");
    press(&mut rt, Key::Tab, true);
    active(&rt, "Alpha.md");
    ctrl(&mut rt, '9');
    active(&rt, "Untitled.md");
    ctrl(&mut rt, 'w');
    assert!(rt.find("tab-Untitled.md").is_none());
    ctrl(&mut rt, '1');
    rt.click("mode-raw");
    for mode in [ViewMode::Preview, ViewMode::Read, ViewMode::Raw] {
        ctrl(&mut rt, 'e');
        assert_eq!(rt.state.active_tab_ref().unwrap().mode, mode);
    }
    replace(&mut rt, "editor-raw-Alpha.md", "saved now");
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    ctrl(&mut rt, 's');
    assert_eq!(
        fs::read_to_string(rt.state.resolved_base_dir.join("Alpha.md")).unwrap(),
        "saved now"
    );
    assert!(!rt.state.active_tab_ref().unwrap().is_dirty());
}

#[test]
fn modal_shortcuts_do_not_modify_background_tabs() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    ctrl(&mut rt, ',');
    visible(&rt, "settings-folder-input");
    ctrl(&mut rt, 'n');
    assert_eq!(rt.state.tabs.len(), 1);
    press(&mut rt, Key::Escape, false);
    assert!(rt.find("settings-dialog").is_none());
    press(&mut rt, Key::Function(2), false);
    visible(&rt, "rename-input");
    ctrl(&mut rt, 'w');
    active(&rt, "Alpha.md");
    press(&mut rt, Key::Escape, false);
    assert!(rt.find("rename-dialog").is_none());
}

#[test]
fn markdown_switches_between_preview_raw_and_read() {
    let (_dir, mut rt) = launch();
    rt.click("note-Bravo.md");
    visible(&rt, "editor-preview-Bravo.md");
    rt.click("mode-raw");
    visible(&rt, "editor-raw-Bravo.md");
    assert!(rt.find("editor-preview-Bravo.md").is_none());
    rt.click("mode-read");
    visible(&rt, "read-view");
    assert!(rt.find("editor-raw-Bravo.md").is_none());
    rt.click("mode-preview");
    visible(&rt, "editor-preview-Bravo.md");
}

#[test]
fn archive_flushes_then_enforces_read_only_until_restored() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    replace(&mut rt, "editor-preview-Alpha.md", "settled text");
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    rt.click("btn-archive-active");
    assert_eq!(
        fs::read_to_string(rt.state.resolved_base_dir.join("Alpha.md")).unwrap(),
        "settled text"
    );
    assert!(rt.state.tabs.is_empty());
    assert!(rt.find("note-Alpha.md").is_none());
    rt.click("filter-archived");
    rt.click("note-Alpha.md");
    visible(&rt, "btn-restore-banner");
    for key in ["mode-raw", "mode-preview"] {
        rt.click(key);
        assert_eq!(rt.state.active_tab_ref().unwrap().mode, ViewMode::Read);
        visible(&rt, "read-view");
    }
    rt.click("btn-restore-banner");
    rt.click("filter-active");
    visible(&rt, "note-Alpha.md");
    replace(&mut rt, "editor-preview-Alpha.md", "editable again");
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
}

#[test]
fn select_all_is_distinct_from_archive_and_restore() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    rt.click("editor-preview-Alpha.md");
    ctrl(&mut rt, 'a');
    active(&rt, "Alpha.md");
    visible(&rt, "note-Alpha.md");
    press(&mut rt, Key::Command('a'), true);
    assert!(rt.state.tabs.is_empty());
    rt.click("filter-archived");
    rt.click("note-Alpha.md");
    press(&mut rt, Key::Command('a'), true);
    visible(&rt, "editor-preview-Alpha.md");
    assert!(persisted(&rt).archived_files.is_empty());
}

#[test]
fn settings_apply_builtin_and_drop_in_palettes() {
    let (_dir, mut rt) = launch();
    rt.click("btn-settings");
    for key in ["theme-catppuccin-mocha", "theme-nord", "theme-aurora"] {
        visible(&rt, key);
    }
    rt.click("theme-catppuccin-latte");
    assert!(!rt.state.theme_colors.is_dark);
    assert_eq!(persisted(&rt).theme, "catppuccin-latte");
    let (x, y) = rt.find("theme-list").unwrap();
    let dy = 0.0f32 - 300.0f32;
    rt.wheel(x, y, dy);
    rt.frame(0.05);
    rt.click("theme-aurora");
    assert_eq!(rt.state.theme_colors.editor_bg, [0x12, 0x34, 0x56]);
    assert_eq!(persisted(&rt).theme, "aurora");
}

#[test]
fn changing_folder_flushes_old_tabs_and_rescans_without_moving_files() {
    let (dir, mut rt) = launch();
    let old = rt.state.resolved_base_dir.clone();
    let next = dir.0.join("other");
    fs::create_dir(&next).unwrap();
    fs::write(next.join("Another.md"), "new folder").unwrap();
    rt.click("note-Bravo.md");
    rt.click("note-Alpha.md");
    replace(&mut rt, "editor-preview-Alpha.md", "before switching");
    rt.click("btn-settings");
    replace(&mut rt, "settings-folder-input", next.to_str().unwrap());
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    rt.click("btn-apply-folder");
    assert_eq!(persisted(&rt).base_dir, next);
    assert!(rt.state.tabs.is_empty());
    visible(&rt, "note-Another.md");
    assert!(rt.find("note-Alpha.md").is_none());
    assert_eq!(
        fs::read_to_string(old.join("Alpha.md")).unwrap(),
        "before switching"
    );
    assert!(old.join("Bravo.md").exists());
    assert!(!next.join("Alpha.md").exists());
}

#[test]
fn autosave_waits_half_a_second_after_edit() {
    let (_dir, mut rt) = launch();
    let path = rt.state.resolved_base_dir.join("Alpha.md");
    rt.click("note-Alpha.md");
    replace(&mut rt, "editor-preview-Alpha.md", "autosaved");
    for _ in 0..9 {
        rt.frame(0.05);
    }
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    for _ in 0..2 {
        rt.frame(0.05);
    }
    assert!(!rt.state.active_tab_ref().unwrap().is_dirty());
    assert_eq!(fs::read_to_string(path).unwrap(), "autosaved");
}

#[test]
fn rename_updates_file_tab_and_sidebar() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    press(&mut rt, Key::Function(2), false);
    replace(&mut rt, "rename-input", "Renamed");
    rt.click("btn-rename-confirm");
    active(&rt, "Renamed.md");
    visible(&rt, "tab-Renamed.md");
    visible(&rt, "note-Renamed.md");
    assert!(rt.find("note-Alpha.md").is_none());
    let base = &rt.state.resolved_base_dir;
    assert!(!base.join("Alpha.md").exists());
    assert_eq!(
        fs::read_to_string(base.join("Renamed.md")).unwrap(),
        "original"
    );
}

#[test]
fn shutdown_hooks_flush_dirty_and_defer_on_conflict() {
    let (_dir, mut rt) = launch();
    let path = rt.state.resolved_base_dir.join("Alpha.md");
    rt.click("note-Alpha.md");
    replace(&mut rt, "editor-preview-Alpha.md", "saved on close");
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");

    let mut close_resp = rune::CloseResponse::Defer;
    rt.update(|s, tx| close_resp = app::on_close_request(s, tx));
    assert_eq!(close_resp, rune::CloseResponse::Close);
    assert!(!rt.state.active_tab_ref().unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "saved on close");

    replace(&mut rt, "editor-preview-Alpha.md", "local unsaved edit");
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    fs::write(&path, "external change on disk").unwrap();

    let mut quit_resp = rune::QuitResponse::Quit;
    rt.update(|s, tx| quit_resp = app::on_quit_request(s, tx));
    assert_eq!(quit_resp, rune::QuitResponse::Defer);
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "external change on disk"
    );
    assert!(
        rt.state
            .status_message
            .as_ref()
            .is_some_and(|m| m.kind == marklight::domain::StatusKind::Error)
    );
}

#[test]
fn live_preview_caret_navigation_reveals_and_conceals_syntax() {
    let (_dir, mut rt) = launch();
    rt.click("note-Bravo.md");
    let displayed = |rt: &Rt| {
        rt.elements()
            .into_iter()
            .find(|el| el.path.ends_with("editor-preview-Bravo.md"))
            .expect("editor-preview-Bravo.md mounted")
            .text
            .unwrap_or_default()
    };

    let at_end = displayed(&rt);
    assert!(
        at_end.starts_with("Title\n"),
        "expected concealed heading prefix at end of doc, got: {at_end:?}"
    );
    assert!(!at_end.contains("**Bold**"));

    rt.click("editor-preview-Bravo.md");
    for _ in 0..8 {
        press(&mut rt, Key::Up, false);
    }
    assert_eq!(rt.state.active_tab_ref().unwrap().active_lines(), 0..=0);
    let at_heading = displayed(&rt);
    assert!(
        at_heading.starts_with("# Title\n"),
        "expected revealed '# Title' on active line 0, got: {at_heading:?}"
    );

    press(&mut rt, Key::Down, false);
    press(&mut rt, Key::Down, false);
    assert_eq!(rt.state.active_tab_ref().unwrap().active_lines(), 2..=2);
    let at_bold = displayed(&rt);
    assert!(
        at_bold.starts_with("Title\n"),
        "expected '# ' concealed again after moving off line 0, got: {at_bold:?}"
    );
    assert!(
        at_bold.contains("**Bold**"),
        "expected '**Bold**' revealed on active line 2, got: {at_bold:?}"
    );
}

#[test]
fn settings_dialog_fits_and_clicks_at_min_window_size() {
    let (_dir, mut rt) = launch_sized((640., 420.));
    rt.click("btn-settings");
    visible(&rt, "settings-dialog");
    rt.try_click("settings-folder-input")
        .expect("folder input clickable at 640x420");
    let (bx, by) = rt
        .find("btn-browse-folder")
        .expect("browse button visible at 640x420");
    assert!((0.0..=640.0).contains(&bx) && (0.0..=420.0).contains(&by));
    rt.try_click("default-mode-raw")
        .expect("default mode raw clickable at 640x420");
    assert_eq!(rt.state.config.default_mode, ViewMode::Raw);
    rt.try_click("default-mode-read")
        .expect("default mode read clickable at 640x420");
    assert_eq!(rt.state.config.default_mode, ViewMode::Read);
    rt.try_click("default-mode-preview")
        .expect("default mode preview clickable at 640x420");
    assert_eq!(rt.state.config.default_mode, ViewMode::Preview);
    rt.try_click("theme-catppuccin-latte")
        .expect("top theme card clickable at 640x420");
    assert_eq!(rt.state.theme.id, "catppuccin-latte");

    let (tx, ty) = rt.find("theme-list").expect("theme list visible");
    for _ in 0..8 {
        rt.wheel(tx, ty, -80.);
        rt.frame(0.02);
    }
    rt.try_click("theme-aurora")
        .expect("scrolled bottom theme card clickable at 640x420");
    assert_eq!(rt.state.theme.id, "aurora");

    let (dx, dy) = rt.find("settings-dialog").expect("settings dialog visible");
    for _ in 0..6 {
        rt.wheel(dx, dy, 80.);
        rt.frame(0.02);
    }
    rt.try_click("btn-apply-folder")
        .expect("apply button clickable at 640x420");
    assert!(rt.find("settings-dialog").is_none());

    rt.click("btn-settings");
    visible(&rt, "settings-dialog");
    rt.try_click("btn-close-settings")
        .expect("close button clickable at 640x420");
    assert!(rt.find("settings-dialog").is_none());
}

#[test]
fn status_toast_allows_clicking_ui_outside_toast() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    replace(&mut rt, "editor-preview-Alpha.md", "trigger toast");
    ctrl(&mut rt, 's');
    visible(&rt, "status-toast");

    rt.click("note-Bravo.md");
    active(&rt, "Bravo.md");
    rt.click("tab-Alpha.md");
    active(&rt, "Alpha.md");
}

#[test]
fn preview_checkbox_click_toggles_markdown_and_autosaves() {
    let (_dir, mut rt) = launch();
    let path = rt.state.resolved_base_dir.join("Bravo.md");
    rt.click("note-Bravo.md");
    let task_start = MARKDOWN.find("- [x] done").unwrap();
    let line = rt
        .text_line("editor-preview-Bravo.md", task_start)
        .expect("task line rect");
    let (x, y) = (line.rect[0] + 6.0, line.rect[1] + line.rect[3] * 0.5);

    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);

    let tab = rt.state.active_tab_ref().unwrap();
    assert!(
        tab.edit.text.contains("- [ ] done"),
        "expected unchecked task in markdown, got: {:?}",
        tab.edit.text
    );
    assert!(tab.is_dirty());
    let displayed = rt
        .elements()
        .into_iter()
        .find(|el| el.path.ends_with("editor-preview-Bravo.md"))
        .unwrap()
        .text
        .unwrap_or_default();
    assert!(
        displayed.contains("☐ done"),
        "checkbox click should stay in Live Preview without revealing raw marker, got: {displayed:?}"
    );

    for _ in 0..12 {
        rt.frame(0.05);
    }
    assert!(!rt.state.active_tab_ref().unwrap().is_dirty());
    assert!(fs::read_to_string(&path).unwrap().contains("- [ ] done"));

    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .active_tab_ref()
            .unwrap()
            .edit
            .text
            .contains("- [x] done")
    );
}

#[test]
fn read_mode_checkbox_toggles_active_note_and_blocks_archived_note() {
    let (_dir, mut rt) = launch();
    rt.click("note-Bravo.md");
    rt.click("mode-read");
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    visible(&rt, "read-view");

    let checkboxes = rt
        .elements()
        .into_iter()
        .filter(|el| el.role == "checkbox" && el.path.contains("read-view"))
        .collect::<Vec<_>>();
    assert_eq!(checkboxes.len(), 1, "expected 1 task checkbox in Read view");
    let r = checkboxes[0].rect;
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);

    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .active_tab_ref()
            .unwrap()
            .edit
            .text
            .contains("- [ ] done")
    );
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());

    rt.click("btn-archive-active");
    rt.click("filter-archived");
    rt.click("note-Bravo.md");
    assert!(rt.state.active_tab_ref().unwrap().archived);

    let archived_box = rt
        .elements()
        .into_iter()
        .find(|el| el.role == "checkbox")
        .expect("checkbox rendered in archived Read view");
    let ar = archived_box.rect;
    let (ax, ay) = (ar[0] + ar[2] * 0.5, ar[1] + ar[3] * 0.5);
    rt.pointer_move(ax, ay);
    rt.pointer_down(ax, ay);
    rt.pointer_up(ax, ay);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .active_tab_ref()
            .unwrap()
            .edit
            .text
            .contains("- [ ] done"),
    );
    assert!(!rt.state.active_tab_ref().unwrap().is_dirty());
}

/// The mounted element authored with `key`, from a `Runtime::elements()` snapshot.
#[track_caller]
fn keyed<'a>(elements: &'a [ElementInfo], key: &str) -> &'a ElementInfo {
    elements
        .iter()
        .find(|el| el.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
}

/// The largest ready image drawn under the element `parent`.
#[track_caller]
fn image_under<'a>(elements: &'a [ElementInfo], parent: &ElementInfo) -> Option<&'a ElementInfo> {
    let prefix = format!("{}/", parent.path);
    elements
        .iter()
        .filter(|el| el.role == "image" && el.path.starts_with(&prefix))
        .max_by(|a, b| (a.rect[2] * a.rect[3]).total_cmp(&(b.rect[2] * b.rect[3])))
}

#[test]
fn hover_cursor_shows_pointer_on_checkboxes_and_controls() {
    let (_dir, mut rt) = launch();
    rt.click("note-Bravo.md");

    let task_start = MARKDOWN.find("- [x] done").unwrap();
    let line = rt
        .text_line("editor-preview-Bravo.md", task_start)
        .expect("task line rect");
    let (x, y) = (line.rect[0] + 6.0, line.rect[1] + line.rect[3] * 0.5);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.cursor(),
        Cursor::Pointer,
        "hovering the checkbox glyph in Preview must show the hand cursor"
    );

    let title = rt
        .text_line("editor-preview-Bravo.md", 0)
        .expect("title line rect");
    rt.pointer_move(title.rect[0] + 40.0, title.rect[1] + title.rect[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.cursor(),
        Cursor::Text,
        "hovering normal editor prose must keep the I-beam cursor"
    );

    for key in ["btn-toggle-sidebar", "tab-Bravo.md", "note-Alpha.md"] {
        let (hx, hy) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_move(hx, hy);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.cursor(),
            Cursor::Pointer,
            "hovering {key} must show the hand cursor"
        );
    }

    let (lx, ly) = rt
        .find("link:https://example.com")
        .expect("Preview links must be registered as Rune links");
    rt.pointer_move(lx, ly);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.cursor(),
        Cursor::Pointer,
        "hovering a link in Preview must show the hand cursor"
    );
}

#[test]
fn pasting_image_saves_attachment_and_renders_inline_preview_and_read() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    rt.click("editor-preview-Alpha.md");
    let rgba = vec![200u8; 8 * 6 * 4];
    let png = ClipboardImage::from_rgba(8, 6, &rgba).unwrap();
    rt.paste_content(ClipboardContent::new("").with_image(png));
    rt.frame(1.0 / 60.0);

    let text = rt.state.active_tab_ref().unwrap().edit.text.clone();
    assert!(
        text.contains("![](attachments/pasted-image-"),
        "pasted image must insert a markdown embed, got: {text:?}"
    );
    assert!(
        text.contains(".png)"),
        "pasted image embed must point at the saved PNG, got: {text:?}"
    );

    let attachments = rt.state.resolved_base_dir.join("attachments");
    let names = fs::read_dir(&attachments)
        .expect("attachments directory created")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 1, "expected one saved attachment: {names:?}");
    let name = &names[0];
    assert!(
        name.starts_with("pasted-image-") && name.ends_with(".png"),
        "unexpected attachment name: {name:?}"
    );
    let saved = attachments.join(name);
    assert_eq!(
        &fs::read(&saved).unwrap()[..8],
        b"\x89PNG\r\n\x1a\n",
        "saved attachment must be the pasted PNG"
    );

    // `render_app` already requested and retained the `Image` handle on frame 1 so the background
    // decoder stays alive and finishes without manual warming. Wait on that retained handle, then
    // trigger the same rebuild the production waker performs once decode completes.
    let canonical = fs::canonicalize(&saved).expect("canonical saved PNG");
    let retained = rt
        .state
        .retained_images
        .lock()
        .unwrap()
        .get(&canonical)
        .cloned()
        .expect("render_app must retain the requested Image handle across frames");
    assert_eq!(retained.wait().ok(), Some([8, 6]), "pasted PNG must decode");
    assert!(
        retained.is_ready(),
        "retained handle must be ready after wait"
    );
    rt.update(|_, _| {});
    rt.frame(1.0 / 60.0);

    let elements = rt.elements();
    let container = keyed(&elements, "inline-img-0");
    let preview_image = image_under(&elements, container).unwrap_or_else(|| {
        panic!(
            "inline-img-0 must mount a ready image widget, children: {:?}",
            elements
                .iter()
                .filter(|el| el.path.starts_with(&format!("{}/", container.path)))
                .map(|el| el.path.clone())
                .collect::<Vec<_>>()
        )
    });
    assert!(
        preview_image.rect[2] > 0.0 && preview_image.rect[3] > 0.0,
        "Preview inline image must have a drawn size, got {:?}",
        preview_image.rect
    );

    rt.click("mode-read");
    rt.frame(1.0 / 60.0);
    let elements = rt.elements();
    let read = keyed(&elements, "read-view");
    let read_image = image_under(&elements, read)
        .expect("Read mode must render the pasted image as a role=image widget");
    assert!(
        read_image.rect[2] > 0.0 && read_image.rect[3] > 0.0,
        "Read mode image must have a drawn size, got {:?}",
        read_image.rect
    );
}

#[test]
fn leaving_preview_or_switching_notes_releases_retained_image_handles() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    rt.click("editor-preview-Alpha.md");
    let rgba = vec![200u8; 8 * 6 * 4];
    let png = ClipboardImage::from_rgba(8, 6, &rgba).unwrap();
    rt.paste_content(ClipboardContent::new("").with_image(png));
    rt.frame(1.0 / 60.0);

    let text = rt.state.active_tab_ref().unwrap().edit.text.clone();
    assert!(
        text.contains("![](attachments/pasted-image-"),
        "pasted image must insert a markdown embed, got: {text:?}"
    );
    let attachments = rt.state.resolved_base_dir.join("attachments");
    let name = fs::read_dir(&attachments)
        .expect("attachments directory created")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .next()
        .expect("expected one saved attachment");
    assert!(
        name.starts_with("pasted-image-") && name.ends_with(".png"),
        "unexpected attachment name: {name:?}"
    );
    let saved = fs::canonicalize(attachments.join(&name)).expect("canonical PNG");
    assert!(
        rt.state
            .retained_images
            .lock()
            .unwrap()
            .contains_key(&saved),
        "Preview must retain the handle it renders"
    );

    // Read parses `image_sources` from the note, so the handle stays resident.
    ctrl(&mut rt, 'e');
    assert_eq!(rt.state.active_tab_ref().unwrap().mode, ViewMode::Read);
    assert!(
        rt.state
            .retained_images
            .lock()
            .unwrap()
            .contains_key(&saved),
        "Read must keep the handle for an image it renders"
    );

    // Raw draws no images at all: the decoded bitmap must be released.
    ctrl(&mut rt, 'e');
    assert_eq!(rt.state.active_tab_ref().unwrap().mode, ViewMode::Raw);
    assert!(
        rt.state.retained_images.lock().unwrap().is_empty(),
        "Raw mode must release retained image handles"
    );

    rt.click("mode-preview");
    assert!(
        rt.state
            .retained_images
            .lock()
            .unwrap()
            .contains_key(&saved),
        "returning to Preview must retain the handle again"
    );

    // Another note's Preview resolves nothing, so the previous note's handle is dropped.
    rt.click("note-Bravo.md");
    active(&rt, "Bravo.md");
    assert!(
        rt.state.retained_images.lock().unwrap().is_empty(),
        "switching notes must release the previous note's image handles"
    );
}

#[test]
fn pasting_and_dropping_files_attaches_images_and_docs_and_respects_archive() {
    let (dir, mut rt) = launch();
    let external = dir.0.join("external");
    fs::create_dir(&external).unwrap();
    let photo = external.join("sample photo.png");
    let rgba = vec![200u8; 8 * 6 * 4];
    let png = ClipboardImage::from_rgba(8, 6, &rgba).unwrap();
    fs::write(&photo, png.png()).unwrap();
    let report = external.join("report.txt");
    fs::write(&report, "quarterly report\n").unwrap();

    rt.click("note-Alpha.md");
    rt.click("editor-preview-Alpha.md");
    rt.paste_content(ClipboardContent::new("").with_files(vec![photo.clone()]));
    rt.frame(1.0 / 60.0);

    let (dx, dy) = rt.find("tab-bar-empty").expect("empty tab bar strip");
    rt.drop_files(vec![report.clone()], Some((dx, dy)));
    rt.frame(1.0 / 60.0);

    let text = rt.state.active_tab_ref().unwrap().edit.text.clone();
    assert!(
        text.contains("![sample photo](<attachments/sample photo.png>)"),
        "pasted image file must insert an alt-text embed with an angle-bracket destination, got: {text:?}"
    );
    assert!(
        text.contains("[report.txt](attachments/report.txt)"),
        "dropped document must insert a plain markdown link, got: {text:?}"
    );

    let attachments = rt.state.resolved_base_dir.join("attachments");
    for name in ["sample photo.png", "report.txt"] {
        assert!(
            attachments.join(name).is_file(),
            "attachment {name} must be copied under attachments/"
        );
    }
    assert_eq!(
        fs::read(attachments.join("sample photo.png")).unwrap(),
        fs::read(&photo).unwrap(),
        "image attachment must be copied byte for byte"
    );
    assert_eq!(
        fs::read_to_string(attachments.join("report.txt")).unwrap(),
        "quarterly report\n",
        "document attachment must keep its content"
    );

    rt.click("btn-archive-active");
    assert!(rt.state.tabs.is_empty(), "archiving closes the tab");
    rt.click("filter-archived");
    rt.click("note-Alpha.md");
    let archived = rt.state.active_tab_ref().unwrap();
    assert!(archived.archived, "note must reopen as archived");
    assert_eq!(archived.mode, ViewMode::Read);
    let before_text = archived.edit.text.clone();
    let before_files = fs::read_dir(&attachments)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect::<Vec<_>>();

    let extra_rgba = vec![9u8; 2 * 2 * 4];
    let extra = ClipboardImage::from_rgba(2, 2, &extra_rgba).unwrap();
    rt.paste_content(ClipboardContent::new("").with_image(extra));
    rt.frame(1.0 / 60.0);
    // A platform paste can also land as the command itself; the archived-note guard must hold.
    rt.update(|s, tx| {
        s.dispatch(
            Command::PasteImage {
                png: png.png().to_vec(),
            },
            tx,
        )
    });
    rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.state.active_tab_ref().unwrap().edit.text,
        before_text,
        "pasting into an archived note must not edit it"
    );
    let after_files = fs::read_dir(&attachments)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect::<Vec<_>>();
    assert_eq!(
        after_files, before_files,
        "pasting into an archived note must not create orphan attachments"
    );
}

fn active_text(rt: &Rt) -> String {
    rt.state.active_tab_ref().unwrap().edit.text.clone()
}

fn active_selection(rt: &Rt) -> (usize, usize) {
    rt.state.active_tab_ref().unwrap().edit.range()
}

fn set_caret(rt: &mut Rt, byte: usize) {
    rt.update(|s, _| {
        s.active_edit_mut().expect("active edit").set_caret(byte);
    });
    rt.frame(0.01);
}

#[test]
fn checklist_enter_continues_in_preview_and_raw_with_undo_redo_and_autosave() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    visible(&rt, "editor-preview-Alpha.md");

    // Preview: a checked task continues with the same bullet and a fresh unchecked box.
    let edited = "- [x] café 🚀";
    replace(&mut rt, "editor-preview-Alpha.md", edited);
    rt.click("editor-preview-Alpha.md");
    set_caret(&mut rt, edited.len());
    press(&mut rt, Key::Enter, false);
    let expected = "- [x] café 🚀\n- [ ] ";
    assert_eq!(active_text(&rt), expected);
    assert_eq!(active_selection(&rt), (expected.len(), expected.len()));
    assert!(rt.state.active_tab_ref().unwrap().is_dirty());
    assert_eq!(rt.state.active_tab_ref().unwrap().active_lines(), 1..=1);

    // One undo/redo step carries the caret with the continuation.
    press(&mut rt, Key::Command('z'), false);
    assert_eq!(active_text(&rt), edited);
    assert_eq!(active_selection(&rt), (edited.len(), edited.len()));
    press(&mut rt, Key::Command('z'), true);
    assert_eq!(active_text(&rt), expected);
    assert_eq!(active_selection(&rt), (expected.len(), expected.len()));

    // The edit schedules the normal debounced autosave.
    for _ in 0..12 {
        rt.frame(0.05);
    }
    assert!(!rt.state.active_tab_ref().unwrap().is_dirty());
    assert_eq!(
        fs::read_to_string(rt.state.resolved_base_dir.join("Alpha.md")).unwrap(),
        expected
    );

    // Preview: splitting at the caret moves the tail to a fresh task line.
    replace(&mut rt, "editor-preview-Alpha.md", "- [ ] olá mundo");
    rt.click("editor-preview-Alpha.md");
    set_caret(&mut rt, "- [ ] olá ".len());
    press(&mut rt, Key::Enter, false);
    let expected = "- [ ] olá \n- [ ] mundo";
    assert_eq!(active_text(&rt), expected);
    let tail = expected.find("mundo").unwrap();
    assert_eq!(active_selection(&rt), (tail, tail));

    // A selection inside the task is replaced; undo restores both text and selection.
    replace(&mut rt, "editor-preview-Alpha.md", "- [ ] olá mundo");
    rt.click("editor-preview-Alpha.md");
    let selected = "- [ ] olá ".len();
    rt.update(|s, _| {
        s.active_edit_mut()
            .unwrap()
            .set_selection(selected, selected + "mundo".len());
    });
    rt.frame(0.01);
    press(&mut rt, Key::Enter, false);
    assert_eq!(active_text(&rt), "- [ ] olá \n- [ ] ");
    assert_eq!(active_selection(&rt), (18, 18));
    press(&mut rt, Key::Command('z'), false);
    assert_eq!(active_text(&rt), "- [ ] olá mundo");
    assert_eq!(active_selection(&rt), (selected, selected + "mundo".len()));

    // Enter on an empty task leaves the checklist and keeps surrounding lines intact.
    replace(&mut rt, "editor-preview-Alpha.md", "top\n  - [ ] \nbottom");
    rt.click("editor-preview-Alpha.md");
    set_caret(&mut rt, "top\n  - [ ] ".len());
    press(&mut rt, Key::Enter, false);
    assert_eq!(active_text(&rt), "top\n\nbottom");
    assert_eq!(active_selection(&rt), ("top\n".len(), "top\n".len()));

    // Raw mode routes the same hook, preserving indentation and replacing the box state.
    rt.click("mode-raw");
    replace(&mut rt, "editor-raw-Alpha.md", "  * [X] item");
    rt.click("editor-raw-Alpha.md");
    set_caret(&mut rt, "  * [X] item".len());
    press(&mut rt, Key::Enter, false);
    let expected = "  * [X] item\n  * [ ] ";
    assert_eq!(active_text(&rt), expected);
    assert_eq!(active_selection(&rt), (expected.len(), expected.len()));

    replace(&mut rt, "editor-raw-Alpha.md", "- [~] café fim");
    rt.click("editor-raw-Alpha.md");
    set_caret(&mut rt, "- [~] café ".len());
    press(&mut rt, Key::Enter, false);
    let expected = "- [~] café \n- [ ] fim";
    assert_eq!(active_text(&rt), expected);
    let tail = expected.find("fim").unwrap();
    assert_eq!(active_selection(&rt), (tail, tail));

    // Plain Enter on non-tasks and inside fenced code keeps its normal newline behavior.
    replace(&mut rt, "editor-raw-Alpha.md", "plain");
    rt.click("editor-raw-Alpha.md");
    set_caret(&mut rt, 5);
    press(&mut rt, Key::Enter, false);
    assert_eq!(active_text(&rt), "plain\n");

    // Modified Enter stays the editor's own newline, not checklist continuation.
    replace(&mut rt, "editor-raw-Alpha.md", "- [ ] x");
    rt.click("editor-raw-Alpha.md");
    set_caret(&mut rt, 7);
    press(&mut rt, Key::Enter, true);
    assert_eq!(active_text(&rt), "- [ ] x\n");

    let fenced = "```\n- [ ] code\n```";
    replace(&mut rt, "editor-raw-Alpha.md", fenced);
    rt.click("editor-raw-Alpha.md");
    set_caret(&mut rt, "```\n- [ ] code".len());
    press(&mut rt, Key::Enter, false);
    assert_eq!(active_text(&rt), "```\n- [ ] code\n\n```");
}

#[test]
fn checklist_enter_respects_ime_overlays_read_and_archive() {
    let (_dir, mut rt) = launch();
    rt.click("note-Alpha.md");
    let task = "- [ ] task";
    replace(&mut rt, "editor-preview-Alpha.md", task);
    rt.click("editor-preview-Alpha.md");
    set_caret(&mut rt, task.len());

    // IME composition owns Enter; it must not continue the checklist.
    rt.ime(rune::Ime::Preedit("かな".into(), Some((0, 6)), Vec::new()));
    rt.frame(0.01);
    press(&mut rt, Key::Enter, false);
    assert_eq!(active_text(&rt), task);
    rt.ime(rune::Ime::Preedit(String::new(), None, Vec::new()));
    rt.frame(0.01);

    // Rename overlay owns Enter while open; the background task is untouched.
    press(&mut rt, Key::Function(2), false);
    visible(&rt, "rename-input");
    press(&mut rt, Key::Enter, false);
    assert!(rt.find("rename-dialog").is_none());
    assert_eq!(active_text(&rt), task);

    // Read has no editable input to route Enter into the checklist.
    rt.click("mode-read");
    press(&mut rt, Key::Enter, false);
    assert_eq!(active_text(&rt), task);

    // Archived notes reopen read-only; Enter leaves the saved task unchanged.
    rt.click("mode-preview");
    rt.click("btn-archive-active");
    rt.click("filter-archived");
    rt.click("note-Alpha.md");
    assert!(rt.state.active_tab_ref().unwrap().archived);
    press(&mut rt, Key::Enter, false);
    assert_eq!(active_text(&rt), task);
}
