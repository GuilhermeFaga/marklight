use super::*;
use Command::*;
use std::{
    collections::HashSet,
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "marklight-app-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let config = AppConfig {
            base_dir: path.join("notes"),
            ..Default::default()
        };
        storage::save_config(&path.join("config.toml"), &config).unwrap();
        Self(path)
    }
    fn omarchy_paths(&self) -> crate::themes::OmarchyPaths {
        crate::themes::OmarchyPaths::new(
            self.0.join("xdg-config"),
            self.0.join("xdg-state"),
            self.0.join("omarchy-install"),
        )
    }
    fn write_omarchy_colors(&self, colors: &str) -> crate::themes::OmarchyPaths {
        let paths = self.omarchy_paths();
        let theme = paths.current_theme_dir();
        fs::create_dir_all(&theme).unwrap();
        fs::write(theme.join("colors.toml"), colors).unwrap();
        fs::write(
            paths.state_home.join("omarchy/current/theme.name"),
            "tea-house\n",
        )
        .unwrap();
        paths
    }
    fn write_classic_omarchy_colors(&self, colors: &str) -> crate::themes::OmarchyPaths {
        let paths = self.omarchy_paths();
        let current = paths.config_home.join("omarchy/current");
        let theme = paths.classic_theme_dir();
        fs::create_dir_all(&theme).unwrap();
        fs::write(theme.join("colors.toml"), colors).unwrap();
        fs::write(current.join("theme.name"), "tea-house\n").unwrap();
        paths
    }
    fn write_dropin_theme(&self, id: &str, name: &str, background: &str) {
        let dir = self.0.join("themes");
        fs::create_dir_all(&dir).unwrap();
        let mut yaml = format!("scheme: {name}\nauthor: Test\nbase00: '{background}'\n");
        for i in 1..16 {
            yaml.push_str(&format!("base0{i:X}: 'eeeeee'\n"));
        }
        fs::write(dir.join(format!("{id}.yaml")), yaml).unwrap();
    }
    fn load(&self) -> AppState {
        init_with_paths_and_omarchy(
            self.0.join("config.toml"),
            self.0.join("themes"),
            self.omarchy_paths(),
        )
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn send(s: &mut AppState, c: Command) {
    s.dispatch(c, &mut rune::Tx::default());
}
fn edit(s: &mut AppState, text: &str) {
    *s.active_edit_mut().unwrap() = TextEdit::new(text.to_owned());
    send(s, MarkActiveEdited);
}

// One black pixel, grayscale PNG.
const PNG: &[u8; 67] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0:~\x9bU\
    \0\0\0\nIDATx\x9cc`\0\0\0\x02\0\x01H\xaf\xa4q\0\0\0\0IEND\xaeB`\x82";

const OMARCHY_COLORS: &str = r##"
mode = "dark"
accent = "#aabbcc"
selection = "#223344"
muted = "#667788"
background = "#101418"
dark_background = "#0c0f12"
darker_background = "#080a0c"
lighter_background = "#181d22"
foreground = "#eef2f5"
dark_foreground = "#778899"
light_foreground = "#dde3e8"
bright_foreground = "#ffffff"
red = "#ff0000"
yellow = "#ffff00"
green = "#00ff00"
cyan = "#00ffff"
blue = "#aabbcc"
magenta = "#ff00ff"
orange = "#ff8800"
brown = "#884400"
"##;

#[test]
fn pasted_image_replaces_selection_and_resolves_from_the_workspace() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    edit(&mut s, "éold!");
    send(&mut s, SaveActiveNow);
    s.active_edit_mut().unwrap().set_selection(5, 2);
    send(&mut s, PasteImage { png: PNG.to_vec() });
    let tab = s.active_tab_ref().unwrap();
    let rel = tab
        .edit
        .text
        .strip_prefix("é![](")
        .unwrap()
        .strip_suffix(")!")
        .unwrap();
    assert!(rel.starts_with("attachments/pasted-image-") && rel.ends_with(".png"));
    assert_eq!(fs::read(s.resolved_base_dir.join(rel)).unwrap(), PNG);
    let caret = tab.edit.text.len() - 1;
    assert_eq!(tab.edit.range(), (caret, caret));
    assert!(tab.is_dirty());
    assert_eq!(tab.dirty_since, Some(s.clock_secs));
    assert_eq!(s.status_message.as_ref().unwrap().text, "Pasted image");
    assert!(s.resolve_image(rel).is_some());
    assert!(s.resolve_image("attachments/missing.png").is_none());
    assert!(s.resolve_image("https://example.org/photo.png").is_none());
}

#[test]
fn media_paste_requires_an_editable_note_before_writing_files() {
    let f = Fixture::new();
    let mut s = f.load();
    let file = f.0.join("photo.png");
    fs::write(&file, PNG).unwrap();
    for archived in [false, true] {
        if archived {
            send(&mut s, NewNote);
            edit(&mut s, "task");
            send(&mut s, SaveActiveNow);
            let id = s.active_tab.clone().unwrap();
            send(&mut s, ToggleArchiveActive);
            send(&mut s, OpenNote(id));
        }
        for cmd in [
            PasteImage { png: PNG.to_vec() },
            PasteFiles(vec![file.clone()]),
        ] {
            send(&mut s, cmd);
            assert!(!s.resolved_base_dir.join("attachments").exists());
            assert_eq!(
                s.status_message.as_ref().unwrap().text,
                if archived {
                    "Restore archived note to edit"
                } else {
                    "Open a note first"
                }
            );
        }
    }
    let tab = s.active_tab_ref().unwrap();
    assert_eq!(tab.edit.text, "task");
    assert!(!tab.is_dirty());
}

#[test]
fn pasted_files_use_image_alt_text_and_link_filenames_in_input_order() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let paths = ["photo.png", "notes.pdf", "my notes.pdf"].map(|name| f.0.join(name));
    fs::write(&paths[0], PNG).unwrap();
    for path in &paths[1..] {
        fs::write(path, b"document").unwrap();
    }
    send(&mut s, PasteFiles(paths.into()));
    let tab = s.active_tab_ref().unwrap();
    assert_eq!(
        tab.edit.text,
        "![photo](attachments/photo.png)\n[notes.pdf](attachments/notes.pdf)\n[my notes.pdf](<attachments/my notes.pdf>)"
    );
    assert!(tab.is_dirty());
    assert_eq!(s.status_message.unwrap().text, "Attached 3 files");
    assert_eq!(
        fs::read(s.resolved_base_dir.join("attachments/photo.png")).unwrap(),
        PNG
    );
    assert_eq!(
        fs::read(s.resolved_base_dir.join("attachments/notes.pdf")).unwrap(),
        b"document"
    );
}

#[test]
fn failed_import_preserves_selection_until_a_file_succeeds() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    edit(&mut s, "replace");
    s.active_edit_mut().unwrap().set_selection(0, 7);
    let missing = f.0.join("missing");
    send(&mut s, PasteFiles(vec![missing.clone()]));
    assert_eq!(s.status_message.take().unwrap().kind, StatusKind::Error);
    assert_eq!(s.active_tab_ref().unwrap().edit.text, "replace");
    let file = f.0.join("a.txt");
    fs::write(&file, "ok").unwrap();
    send(&mut s, PasteFiles(vec![missing, file]));
    assert_eq!(
        s.active_tab_ref().unwrap().edit.text,
        "[a.txt](attachments/a.txt)"
    );
    assert_eq!(s.status_message.unwrap().kind, StatusKind::Error);
}

#[test]
fn restores_existing_tabs_once_in_order_with_active_fallback() {
    let f = Fixture::new();
    let mut s = f.load();
    assert!(s.resolved_base_dir.is_dir());
    for id in ["a.md", "b.md", "c.md"] {
        fs::write(s.resolved_base_dir.join(id), id).unwrap();
    }
    s.config.open_tabs = ["b.md", "missing.md", "a.md", "b.md"]
        .map(String::from)
        .into();
    s.config.active_tab = Some("missing.md".into());
    s.config
        .archived_files
        .insert(s.resolved_base_dir.canonicalize().unwrap().join("b.md"));
    storage::save_config(&s.config_path, &s.config).unwrap();
    let s = f.load();
    assert_eq!(s.notes.len(), 3);
    assert_eq!(s.config.open_tabs, ["b.md", "a.md"]);
    assert_eq!(s.active_tab.as_deref(), Some("b.md"));
    assert_eq!(s.tabs[0].mode, ViewMode::Read);
    assert!(s.tabs[0].archived);
}

#[test]
fn navigation_wraps_and_reopening_selects_without_duplication() {
    let f = Fixture::new();
    let mut s = f.load();
    let mut ids = Vec::new();
    for _ in 0..9 {
        send(&mut s, NewNote);
        ids.push(s.active_tab.clone().unwrap());
    }
    send(&mut s, NextTab);
    assert_eq!(s.active_tab.as_ref(), ids.first());
    send(&mut s, PrevTab);
    assert_eq!(s.active_tab.as_ref(), ids.last());
    for i in 0..8 {
        send(&mut s, SelectTabIndex(i));
        assert_eq!(s.active_tab.as_ref(), ids.get(i));
    }
    send(&mut s, SelectTabIndex(usize::MAX));
    assert_eq!(s.active_tab.as_ref(), ids.last());
    send(&mut s, OpenNote(ids[2].clone()));
    assert_eq!(s.tabs.len(), 9);
    assert_eq!(s.active_tab.as_ref(), Some(&ids[2]));
    send(&mut s, SelectTab(ids[3].clone()));
    let reloaded = f.load();
    assert!(reloaded.tabs.is_empty() && reloaded.active_tab.is_none());
}

#[test]
fn closing_prefers_right_then_left_then_empty_session() {
    let f = Fixture::new();
    let mut s = f.load();
    let mut ids = Vec::new();
    for _ in 0..3 {
        send(&mut s, NewNote);
        ids.push(s.active_tab.clone().unwrap());
    }
    send(&mut s, SelectTabIndex(1));
    send(&mut s, CloseTab(ids[1].clone()));
    assert_eq!(s.active_tab.as_ref(), ids.last());
    send(&mut s, CloseActiveTab);
    assert_eq!(s.active_tab.as_ref(), ids.first());
    send(&mut s, CloseActiveTab);
    assert!(s.tabs.is_empty() && s.active_tab.is_none());
    let reloaded = f.load();
    assert!(reloaded.tabs.is_empty() && reloaded.notes.is_empty());
    assert_eq!(fs::read_dir(&s.resolved_base_dir).unwrap().count(), 0);
}

#[test]
fn autosave_debounces_from_last_edit_and_refreshes_stamp() {
    let f = Fixture::new();
    let mut s = f.load();
    let tx = &mut rune::Tx::default();
    send(&mut s, NewNote);
    let path = s.resolved_base_dir.join(&s.tabs[0].id);
    edit(&mut s, "draft");
    assert!(!poll(&mut s, 0.25, tx));
    edit(&mut s, "final");
    assert!(!poll(&mut s, 0.74, tx));
    assert!(!path.exists());
    assert!(poll(&mut s, 0.75, tx));
    assert_eq!(fs::read_to_string(&path).unwrap(), "final");
    assert!(!s.tabs[0].is_dirty());
    assert_eq!(s.tabs[0].dirty_since, None);
    edit(&mut s, "again");
    send(&mut s, SaveActiveNow);
    assert_eq!(fs::read_to_string(path).unwrap(), "again");
    assert!(poll(&mut s, 3.75, tx));
    assert!(s.status_message.is_none());
}

#[test]
fn conflicts_stop_retries_and_block_destructive_commands() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    edit(&mut s, "initial");
    send(&mut s, SaveActiveNow);
    let root = s.resolved_base_dir.clone();
    let path = root.join(&s.tabs[0].id);
    edit(&mut s, "local");
    fs::write(&path, "external").unwrap();
    let tx = &mut rune::Tx::default();
    assert!(poll(&mut s, 1.0, tx));
    assert_eq!(s.status_message.as_ref().unwrap().kind, StatusKind::Error);
    assert!(!poll(&mut s, 2.0, tx));
    for cmd in [
        ReloadNotes,
        SaveActiveNow,
        CloseActiveTab,
        ToggleArchiveActive,
        ApplyBaseDir(f.0.join("other")),
    ] {
        send(&mut s, cmd);
        let t = s.active_tab_ref().unwrap();
        assert!(t.is_dirty() && !t.archived);
        assert_eq!(t.edit.text, "local");
        assert_eq!(s.resolved_base_dir, root);
        assert_eq!(fs::read_to_string(&path).unwrap(), "external");
    }
}

#[test]
fn archive_flushes_and_locks_note_until_restored() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let id = s.tabs[0].id.clone();
    edit(&mut s, "settled");
    send(&mut s, ArchiveNote(id.clone()));
    assert!(s.tabs.is_empty() && s.visible_notes().is_empty());
    let mut s = f.load();
    send(&mut s, SetSidebarFilter(SidebarFilter::Archived));
    assert_eq!(s.visible_notes()[0].id, id);
    send(&mut s, OpenNote(id));
    assert_eq!(s.tabs[0].edit.text, "settled");
    for cmd in [
        SetMode(ViewMode::Raw),
        SetMode(ViewMode::Preview),
        CycleMode,
    ] {
        send(&mut s, cmd);
        assert_eq!(s.tabs[0].mode, ViewMode::Read);
    }
    send(&mut s, ToggleArchiveActive);
    assert!(!s.tabs[0].archived);
    assert_eq!(s.tabs[0].mode, s.config.default_mode);
    assert_eq!(f.load().visible_notes().len(), 1);
}

#[test]
fn rename_keeps_modal_on_collision_then_migrates_archived_session() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let id = s.tabs[0].id.clone();
    edit(&mut s, "kept");
    send(&mut s, ToggleArchiveActive);
    send(&mut s, OpenNote(id.clone()));
    fs::write(s.resolved_base_dir.join("taken.md"), "").unwrap();
    send(&mut s, StartRenameActive);
    let input = s.rename_input_mut().unwrap();
    assert_eq!(input.range(), (0, input.text.len()));
    *input = TextEdit::new("taken".to_owned());
    send(&mut s, CommitRename);
    assert!(matches!(&s.overlay,Overlay::Rename(m) if m.error.is_some()));
    *s.rename_input_mut().unwrap() = TextEdit::new("done".to_owned());
    send(&mut s, CommitRename);
    assert!(!s.resolved_base_dir.join(id).exists());
    assert_eq!(s.active_tab_ref().unwrap().id, "done.md");
    let s = f.load();
    assert_eq!(s.config.archived_files.len(), 1);
    assert!(s.active_tab_ref().unwrap().archived);
}

#[test]
fn omarchy_default_follows_and_explicit_theme_opts_out_until_selected_back() {
    let f = Fixture::new();
    let paths = f.write_omarchy_colors(OMARCHY_COLORS);
    fs::create_dir_all(paths.config_home.join("hypr")).unwrap();
    fs::write(
        paths.config_home.join("hypr/looknfeel.lua"),
        "hl.config({ decoration = { rounding = 6 } })\n",
    )
    .unwrap();

    let mut s = f.load();
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);
    assert_eq!(s.theme_colors.editor_bg, [0x10, 0x14, 0x18]);
    assert_eq!(s.theme_colors.accent, [0xaa, 0xbb, 0xcc]);
    assert_eq!(s.kit.radius.sm, 4.0);
    assert_eq!(s.active_omarchy_style().unwrap().rounding, 6.0);
    assert!(s.config.follows_omarchy());

    send(&mut s, SelectTheme("nord".into()));
    assert_eq!(s.theme.id, "nord");
    assert_eq!(s.theme_colors.editor_bg, [0x2e, 0x34, 0x40]);
    assert_eq!(s.config.follow_omarchy, Some(false));
    assert_eq!(f.load().theme.id, "nord");

    send(&mut s, SelectTheme(OMARCHY_THEME_ID.into()));
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);
    assert_eq!(s.theme_colors.editor_bg, [0x10, 0x14, 0x18]);
    assert_eq!(s.theme_colors.accent, [0xaa, 0xbb, 0xcc]);
    assert_eq!(s.config.follow_omarchy, Some(true));
    assert_eq!(f.load().theme.id, OMARCHY_THEME_ID);
}

#[test]
fn legacy_configs_follow_omarchy_only_for_default_theme() {
    let f = Fixture::new();
    f.write_omarchy_colors(OMARCHY_COLORS);
    let config_path = f.0.join("config.toml");
    let base = f.0.join("notes");
    let base_toml = format!("{:?}", base.to_string_lossy().as_ref());
    fs::write(&config_path, format!("base_dir = {base_toml}\n")).unwrap();
    let mut s = f.load();
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);
    assert_eq!(s.config.follow_omarchy, None);
    assert!(s.status_message.is_none());

    fs::write(
        &config_path,
        format!("base_dir = {base_toml}\ntheme = \"nord\"\n"),
    )
    .unwrap();
    s = f.load();
    assert_eq!(s.theme.id, "nord");
    assert_eq!(s.config.follow_omarchy, None);
    assert!(s.status_message.is_none());
}

#[test]
fn missing_or_invalid_omarchy_preserves_base16_fallback() {
    let f = Fixture::new();
    let s = f.load();
    assert_eq!(s.theme.id, DEFAULT_THEME_ID);
    assert!(s.status_message.is_none());

    let paths = f.omarchy_paths();
    let theme_dir = paths.current_theme_dir();
    fs::create_dir_all(&theme_dir).unwrap();
    fs::write(
        theme_dir.join("colors.toml"),
        "background = '#101418'\nforeground = '#ffffff'\nred = 'oops'\n",
    )
    .unwrap();
    let mut s = f.load();
    assert_eq!(s.theme.id, DEFAULT_THEME_ID);
    assert_eq!(s.theme_colors.editor_bg, [0x1e, 0x1e, 0x2e]);
    assert_eq!(
        s.status_message.as_ref().unwrap().kind,
        StatusKind::ThemeError
    );
    assert!(
        s.status_message
            .as_ref()
            .unwrap()
            .text
            .contains("missing accent")
    );

    fs::write(theme_dir.join("colors.toml"), OMARCHY_COLORS).unwrap();
    send(&mut s, ReloadThemes);
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);
    assert!(s.status_message.is_none());

    let mut config = storage::load_config(&s.config_path).unwrap();
    config.theme = "nord".into();
    config.follow_omarchy = Some(false);
    storage::save_config(&s.config_path, &config).unwrap();
    let s = f.load();
    assert_eq!(s.theme.id, "nord");
    assert!(s.status_message.is_none());
}

#[test]
fn settings_offers_omarchy_switch_away_and_back_and_reloads() {
    let f = Fixture::new();
    let paths = f.write_omarchy_colors(OMARCHY_COLORS);
    let looknfeel = paths.config_home.join("hypr/looknfeel.lua");
    fs::create_dir_all(looknfeel.parent().unwrap()).unwrap();
    fs::write(&looknfeel, "hl.config({ decoration = { rounding = 6 } })\n").unwrap();
    let state = f.load();
    let mut rt = rune::Runtime::new(
        state,
        crate::ui::render_app,
        (1000., 800.),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    rt.click("btn-settings");
    assert!(rt.find("theme-omarchy").is_some());
    rt.try_click("theme-catppuccin-latte")
        .expect("top theme card clickable");
    assert_eq!(rt.state.theme.id, "catppuccin-latte");
    assert_eq!(rt.state.config.follow_omarchy, Some(false));
    assert_eq!(
        storage::load_config(&rt.state.config_path)
            .unwrap()
            .follow_omarchy,
        Some(false)
    );

    let (x, y) = rt.find("theme-list").unwrap();
    for _ in 0..8 {
        rt.wheel(x, y, -80.);
        rt.frame(0.02);
    }
    rt.try_click("theme-omarchy")
        .expect("omarchy theme card clickable");
    assert_eq!(rt.state.theme.id, OMARCHY_THEME_ID);
    assert_eq!(rt.state.config.follow_omarchy, Some(true));
    assert_eq!(rt.state.kit.radius.sm, 4.0);

    fs::write(&looknfeel, "hl.config({ decoration = { rounding = 0 } })\n").unwrap();
    fs::write(
        paths.current_theme_dir().join("colors.toml"),
        OMARCHY_COLORS.replace("#101418", "#202830"),
    )
    .unwrap();
    rt.try_click("btn-reload-themes")
        .expect("reload themes clickable");
    assert_eq!(rt.state.theme_colors.editor_bg, [0x20, 0x28, 0x30]);
    assert_eq!(rt.state.kit.radius.sm, 0.0);
    assert!(rt.state.status_message.is_none());
}

#[test]
fn classic_omarchy_config_layout_follows_theme_and_conf_geometry() {
    let f = Fixture::new();
    let paths = f.write_classic_omarchy_colors(OMARCHY_COLORS);
    let looknfeel = paths.config_home.join("hypr/looknfeel.conf");
    fs::create_dir_all(looknfeel.parent().unwrap()).unwrap();
    fs::write(
        &looknfeel,
        "general {\n  border_size = 5\n  col.active_border = rgb(112233)\n}\ndecoration {\n  rounding = 6\n}\n",
    )
    .unwrap();

    let mut s = f.load();
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);
    assert_eq!(s.theme_colors.editor_bg, [0x10, 0x14, 0x18]);
    assert_eq!(s.theme_colors.accent, [0xaa, 0xbb, 0xcc]);
    let style = s.active_omarchy_style().unwrap();
    assert_eq!(style.rounding, 6.0);
    assert_eq!(style.window_border_width, 5.0);
    assert_eq!(style.border_width, 1.0);
    assert_eq!(style.popup_border_width, 2.0);
    assert_eq!(style.active_border, Some([0x11, 0x22, 0x33]));
    assert_eq!(s.kit.radius.sm, 4.0);
    assert!(s.active_omarchy().is_some());

    fs::write(&looknfeel, "decoration {\n  rounding = 0\n}\n").unwrap();
    send(&mut s, ReloadThemes);
    assert_eq!(s.kit.radius.sm, 0.0);
    assert_eq!(s.active_omarchy_style().unwrap().window_border_width, 2.0);
    assert_eq!(
        s.active_omarchy_style().unwrap().active_border,
        Some([0xaa, 0xbb, 0xcc])
    );
    assert!(s.status_message.is_none());
}

#[test]
fn invalid_omarchy_reload_keeps_previous_valid_theme_and_explicit_preference() {
    let f = Fixture::new();
    let paths = f.write_omarchy_colors(OMARCHY_COLORS);
    let looknfeel = paths.config_home.join("hypr/looknfeel.lua");
    fs::create_dir_all(looknfeel.parent().unwrap()).unwrap();
    fs::write(&looknfeel, "hl.config({ decoration = { rounding = 6 } })\n").unwrap();
    let mut s = f.load();
    let colors = s.theme_colors;
    let kit = s.kit.radius;
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);

    fs::write(
        paths.current_theme_dir().join("colors.toml"),
        "background = '#101418'\nforeground = '#ffffff'\nred = 'oops'\n",
    )
    .unwrap();
    send(&mut s, ReloadThemes);
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);
    assert_eq!(s.theme_colors, colors);
    assert_eq!(s.kit.radius, kit);
    assert_eq!(s.active_omarchy_style().unwrap().rounding, 6.0);
    let status = s.status_message.as_ref().unwrap();
    assert_eq!(status.kind, StatusKind::ThemeError);
    assert!(status.text.contains("missing accent"));

    fs::write(
        paths.current_theme_dir().join("colors.toml"),
        OMARCHY_COLORS.replace("#101418", "#202830"),
    )
    .unwrap();
    send(&mut s, ReloadThemes);
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);
    assert_eq!(s.theme_colors.editor_bg, [0x20, 0x28, 0x30]);
    assert!(s.status_message.is_none());

    fs::write(
        paths.current_theme_dir().join("colors.toml"),
        "background = '#101418'\nforeground = '#ffffff'\nred = 'oops'\n",
    )
    .unwrap();
    send(&mut s, ReloadThemes);
    assert_eq!(
        s.status_message.as_ref().unwrap().kind,
        StatusKind::ThemeError
    );

    send(&mut s, SelectTheme("nord".into()));
    send(&mut s, ReloadThemes);
    assert_eq!(s.theme.id, "nord");
    assert_eq!(s.theme_colors.editor_bg, [0x2e, 0x34, 0x40]);
    assert_eq!(s.config.follow_omarchy, Some(false));
    assert_eq!(s.config.theme, "nord");
    assert!(s.status_message.is_none());
}

#[test]
fn theme_reload_preserves_unrelated_errors_and_note_content() {
    let f = Fixture::new();
    let paths = f.write_omarchy_colors(OMARCHY_COLORS);
    let mut s = f.load();
    send(&mut s, NewNote);
    edit(&mut s, "original");
    send(&mut s, SaveActiveNow);
    let id = s.active_tab.clone().unwrap();
    let note_path = s.resolved_base_dir.join(&id);
    send(&mut s, PasteFiles(vec![f.0.join("missing")]));
    let status = s.status_message.clone().unwrap();
    assert_eq!(status.kind, StatusKind::Error);
    assert!(!s.active_tab_ref().unwrap().is_dirty());

    fs::write(&note_path, "changed on disk").unwrap();
    fs::write(
        paths.current_theme_dir().join("colors.toml"),
        OMARCHY_COLORS.replace("#101418", "#202830"),
    )
    .unwrap();
    send(&mut s, ReloadThemes);
    assert_eq!(s.theme_colors.editor_bg, [0x20, 0x28, 0x30]);
    assert_eq!(s.status_message.as_ref(), Some(&status));
    assert_eq!(s.active_tab_ref().unwrap().edit.text, "original");

    send(&mut s, ReloadNotes);
    assert_eq!(s.active_tab_ref().unwrap().edit.text, "changed on disk");
}

#[test]
fn omarchy_dropin_collision_wins_over_adapter() {
    let f = Fixture::new();
    f.write_omarchy_colors(OMARCHY_COLORS);
    f.write_dropin_theme("omarchy", "Drop In", "123456");

    let mut s = f.load();
    assert_eq!(s.theme.id, DEFAULT_THEME_ID);
    assert!(s.omarchy_theme.is_none());
    assert!(s.active_omarchy().is_none());
    let dropin = s
        .themes
        .iter()
        .find(|theme| theme.id == OMARCHY_THEME_ID)
        .unwrap();
    assert_eq!(dropin.name, "Drop In");

    send(&mut s, SelectTheme(OMARCHY_THEME_ID.into()));
    assert_eq!(s.theme.id, OMARCHY_THEME_ID);
    assert_eq!(s.theme.name, "Drop In");
    assert_eq!(s.theme_colors.editor_bg, [0x12, 0x34, 0x56]);
    assert_eq!(s.config.follow_omarchy, Some(false));
    assert_eq!(s.config.theme, OMARCHY_THEME_ID);
    assert!(s.active_omarchy().is_none());
    assert_eq!(f.load().theme.name, "Drop In");
}

#[test]
fn theme_selection_persists_and_missing_selection_preserves_colors() {
    let f = Fixture::new();
    let mut s = f.load();
    let before = s.theme_colors;
    let id = s
        .themes
        .iter()
        .find(|t| themes::compute_colors(t) != before)
        .unwrap()
        .id
        .clone();
    send(&mut s, SelectTheme(id.clone()));
    assert_ne!(s.theme_colors, before);
    send(&mut s, SelectTheme("not-a-theme".into()));
    assert_eq!(s.theme.id, id);
    assert_eq!(s.theme_colors, f.load().theme_colors);
    assert_eq!(s.status_message.unwrap().kind, StatusKind::ThemeError);
}

#[test]
fn folder_change_flushes_old_session_without_moving_files() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let old = s.resolved_base_dir.join(&s.tabs[0].id);
    edit(&mut s, "stay here");
    let new = f.0.join("new");
    fs::create_dir(&new).unwrap();
    fs::write(new.join("other.md"), "other").unwrap();
    send(&mut s, OpenSettings);
    *s.settings_folder_input_mut().unwrap() = TextEdit::new(format!(" {} ", old.display()));
    send(&mut s, ApplyBaseDirFromInput);
    assert!(matches!(&s.overlay,Overlay::Settings(m) if m.error.is_some()));
    assert_eq!(s.tabs.len(), 1);
    edit(&mut s, "updated");
    send(&mut s, ApplyBaseDir(new.clone()));
    assert_eq!(fs::read_to_string(old).unwrap(), "updated");
    assert!(s.tabs.is_empty() && s.active_tab.is_none());
    assert_eq!(s.notes.len(), 1);
    assert_eq!(s.notes[0].id, "other.md");
    assert_eq!(f.load().resolved_base_dir, new);
}

fn residency(s: &AppState) -> Vec<(String, bool, String)> {
    s.tabs
        .iter()
        .map(|t| (t.id.clone(), t.is_loaded(), t.edit.text.clone()))
        .collect()
}

#[test]
fn session_restore_keeps_only_the_active_buffer_and_selection_swaps_residency() {
    let f = Fixture::new();
    let mut s = f.load();
    for id in ["a.md", "b.md", "c.md"] {
        fs::write(s.resolved_base_dir.join(id), format!("body of {id}")).unwrap();
    }
    s.config.open_tabs = ["a.md", "b.md", "c.md"].map(String::from).into();
    s.config.active_tab = Some("b.md".into());
    storage::save_config(&s.config_path, &s.config).unwrap();

    let mut s = f.load();
    assert_eq!(s.active_tab.as_deref(), Some("b.md"));
    assert_eq!(
        residency(&s),
        [
            ("a.md".into(), false, String::new()),
            ("b.md".into(), true, "body of b.md".into()),
            ("c.md".into(), false, String::new()),
        ]
    );

    send(&mut s, SelectTab("a.md".into()));
    assert_eq!(
        residency(&s),
        [
            ("a.md".into(), true, "body of a.md".into()),
            ("b.md".into(), false, String::new()),
            ("c.md".into(), false, String::new()),
        ]
    );

    // A dirty buffer never leaves memory, so switching tabs cannot drop unpublished edits.
    edit(&mut s, "unsaved draft");
    send(&mut s, SelectTab("c.md".into()));
    assert_eq!(
        residency(&s),
        [
            ("a.md".into(), true, "unsaved draft".into()),
            ("b.md".into(), false, String::new()),
            ("c.md".into(), true, "body of c.md".into()),
        ]
    );
}

#[test]
fn selecting_a_tab_whose_file_vanished_keeps_the_current_buffer() {
    let f = Fixture::new();
    let mut s = f.load();
    for id in ["a.md", "b.md"] {
        fs::write(s.resolved_base_dir.join(id), format!("body of {id}")).unwrap();
    }
    s.config.open_tabs = ["a.md", "b.md"].map(String::from).into();
    s.config.active_tab = Some("a.md".into());
    storage::save_config(&s.config_path, &s.config).unwrap();
    let mut s = f.load();
    assert!(s.tabs[0].is_loaded() && !s.tabs[1].is_loaded());
    fs::remove_file(s.resolved_base_dir.join("b.md")).unwrap();
    send(&mut s, SelectTab("b.md".into()));
    assert_eq!(s.active_tab.as_deref(), Some("a.md"));
    assert!(s.tabs[0].is_loaded());
    assert_eq!(s.tabs[0].edit.text, "body of a.md");
    assert_eq!(s.status_message.unwrap().kind, StatusKind::Error);
}

#[test]
fn retained_images_drop_when_they_leave_the_keep_set() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    send(&mut s, PasteImage { png: PNG.to_vec() });
    let text = s.active_tab_ref().unwrap().edit.text.clone();
    let rel = text
        .strip_prefix("![](")
        .unwrap()
        .strip_suffix(')')
        .unwrap();
    let (path, _) = s.resolve_image_with_path(rel).unwrap();
    assert_eq!(
        path,
        fs::canonicalize(s.resolved_base_dir.join(rel)).unwrap()
    );
    assert_eq!(s.retained_images.lock().unwrap().len(), 1);

    let keep: HashSet<PathBuf> = [path.clone()].into();
    s.retain_only_images(&keep);
    assert!(s.retained_images.lock().unwrap().contains_key(&path));

    s.retain_only_images(&HashSet::new());
    assert!(s.retained_images.lock().unwrap().is_empty());
    assert!(s.resolve_image(rel).is_some());
    s.clear_retained_images();
    assert!(s.retained_images.lock().unwrap().is_empty());
}

#[test]
fn startup_drops_unreadable_active_tab_and_falls_back_to_next_valid_tab() {
    let f = Fixture::new();
    let mut s = f.load();
    let bad = s.resolved_base_dir.join("bad.md");
    fs::write(&bad, [0xff, 0xfe, 0xfd]).unwrap();
    fs::write(s.resolved_base_dir.join("good.md"), "ok").unwrap();
    s.config.open_tabs = ["bad.md", "good.md"].map(String::from).into();
    s.config.active_tab = Some("bad.md".into());
    storage::save_config(&s.config_path, &s.config).unwrap();

    let s = f.load();
    assert_eq!(s.active_tab.as_deref(), Some("good.md"));
    assert_eq!(s.tabs.len(), 1);
    assert!(s.tabs[0].is_loaded());
    assert_eq!(s.tabs[0].edit.text, "ok");
    assert_eq!(s.status_message.as_ref().unwrap().kind, StatusKind::Error);
    assert_eq!(fs::read(&bad).unwrap(), [0xff, 0xfe, 0xfd]);
}

#[test]
fn closing_active_tab_skips_vanished_neighbor_and_persists() {
    let f = Fixture::new();
    let mut s = f.load();
    for id in ["a.md", "b.md", "c.md"] {
        fs::write(s.resolved_base_dir.join(id), format!("body of {id}")).unwrap();
    }
    s.config.open_tabs = ["a.md", "b.md", "c.md"].map(String::from).into();
    s.config.active_tab = Some("a.md".into());
    storage::save_config(&s.config_path, &s.config).unwrap();

    let mut s = f.load();
    fs::remove_file(s.resolved_base_dir.join("b.md")).unwrap();
    send(&mut s, CloseActiveTab);
    assert_eq!(s.active_tab.as_deref(), Some("c.md"));
    assert_eq!(s.tabs.len(), 1);
    assert!(s.tabs[0].is_loaded());
    assert_eq!(s.tabs[0].edit.text, "body of c.md");
    assert_eq!(s.status_message.as_ref().unwrap().kind, StatusKind::Error);
    assert_eq!(f.load().config.open_tabs, ["c.md"]);
}

#[test]
fn new_draft_stays_transient_until_first_nonblank_text() {
    let f = Fixture::new();
    let mut s = f.load();
    fs::write(s.resolved_base_dir.join("Untitled.md"), "existing").unwrap();
    send(&mut s, ReloadNotes);
    send(&mut s, NewNote);
    let first = s.active_tab.clone().unwrap();
    assert_eq!(first, "Untitled 2.md");
    send(&mut s, NewNote);
    let second = s.active_tab.clone().unwrap();
    assert_eq!(second, "Untitled 3.md");
    for id in [&first, &second] {
        assert!(!s.resolved_base_dir.join(id).exists());
    }
    assert_eq!(s.tabs.len(), 2);
    assert_eq!(
        s.notes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["Untitled.md"]
    );
    assert_eq!(persisted_tabs(&s), (Vec::new(), None));

    edit(&mut s, " \n\t");
    let tx = &mut rune::Tx::default();
    poll(&mut s, 1.0, tx);
    assert!(!s.resolved_base_dir.join(&second).exists());
    assert!(s.status_message.is_none());

    edit(&mut s, "hello");
    poll(&mut s, 1.5, tx);
    let path = s.resolved_base_dir.join(&second);
    assert_eq!(fs::read_to_string(&path).unwrap(), "hello");
    assert!(!s.tabs[1].is_dirty());
    assert!(s.tabs[1].disk_stamp().is_some());
    assert!(s.notes.iter().any(|n| n.id == second));
    assert_eq!(
        persisted_tabs(&s),
        (vec![second.clone()], Some(second.clone()))
    );
    assert!(!poll(&mut s, 2.25, tx));
}

#[test]
fn blank_draft_close_and_reload_leave_no_artifact() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let id = s.active_tab.clone().unwrap();
    edit(&mut s, "   ");
    let tx = &mut rune::Tx::default();
    send(&mut s, ReloadThemes);
    send(&mut s, ReloadNotes);
    assert!(s.status_message.is_none());
    send(&mut s, SaveActiveNow);
    assert!(
        s.status_message
            .as_ref()
            .is_some_and(|m| m.kind == StatusKind::Info)
    );
    send(&mut s, CloseActiveTab);
    assert!(s.tabs.is_empty() && s.active_tab.is_none());
    assert!(!s.resolved_base_dir.join(&id).exists());
    assert_eq!(f.load().tabs.len(), 0);
    assert_eq!(fs::read_dir(&s.resolved_base_dir).unwrap().count(), 0);
    let quit = on_quit_request(&mut s, tx);
    assert_eq!(quit, rune::QuitResponse::Quit);
}

#[test]
fn clearing_saved_note_deletes_file_and_keeps_blank_draft() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let id = s.active_tab.clone().unwrap();
    edit(&mut s, "saved");
    send(&mut s, SaveActiveNow);
    let path = s.resolved_base_dir.join(&id);
    assert!(path.is_file());

    edit(&mut s, "  \n");
    let tx = &mut rune::Tx::default();
    assert!(poll(&mut s, 0.5, tx));
    assert!(!path.exists());
    assert_eq!(s.active_tab.as_deref(), Some(id.as_str()));
    assert!(s.tabs[0].is_draft());
    assert!(!s.tabs[0].is_dirty());
    assert!(s.notes.is_empty() && s.visible_notes().is_empty());
    assert_eq!(persisted_tabs(&s), (Vec::new(), None));

    fs::write(&path, "external").unwrap();
    edit(&mut s, "local again");
    poll(&mut s, 1.0, tx);
    assert_eq!(s.status_message.as_ref().unwrap().kind, StatusKind::Error);
    assert_eq!(fs::read_to_string(&path).unwrap(), "external");
    assert_eq!(s.tabs[0].edit.text, "local again");
    assert!(s.tabs[0].is_dirty());
}

#[test]
fn clearing_saved_note_conflict_blocks_delete() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let id = s.active_tab.clone().unwrap();
    edit(&mut s, "saved");
    send(&mut s, SaveActiveNow);
    let path = s.resolved_base_dir.join(&id);

    edit(&mut s, "");
    fs::write(&path, "external!").unwrap();
    let tx = &mut rune::Tx::default();
    assert!(poll(&mut s, 1.0, tx));
    assert_eq!(s.status_message.as_ref().unwrap().kind, StatusKind::Error);
    assert_eq!(fs::read_to_string(&path).unwrap(), "external!");
    assert_eq!(s.tabs.len(), 1);
    assert!(s.tabs[0].disk_stamp().is_some());
    send(&mut s, SaveActiveNow);
    send(&mut s, CloseActiveTab);
    assert_eq!(s.tabs.len(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), "external!");
}

fn persisted_tabs(s: &AppState) -> (Vec<String>, Option<String>) {
    match storage::load_config(&s.config_path) {
        Ok(config) => (config.open_tabs, config.active_tab),
        Err(_) => panic!("config did not load"),
    }
}

#[test]
fn existing_blank_files_are_hidden_from_notes_and_session_restore() {
    let f = Fixture::new();
    let mut s = f.load();
    let base = s.resolved_base_dir.clone();
    for (name, content) in [
        ("empty.md", ""),
        ("spaces.md", " \n\t"),
        ("empty-archive.md", ""),
        ("full.md", "content"),
    ] {
        fs::write(base.join(name), content).unwrap();
    }
    s.config.open_tabs = ["empty.md", "spaces.md", "full.md"]
        .map(String::from)
        .into();
    s.config.active_tab = Some("empty.md".into());
    s.config
        .archived_files
        .insert(base.canonicalize().unwrap().join("empty-archive.md"));
    storage::save_config(&s.config_path, &s.config).unwrap();

    let mut s = f.load();
    assert_eq!(s.notes.len(), 1);
    assert_eq!(s.notes[0].id, "full.md");
    assert_eq!(s.tabs.len(), 1);
    assert_eq!(s.tabs[0].id, "full.md");
    assert_eq!(s.active_tab.as_deref(), Some("full.md"));
    assert_eq!(s.tabs[0].edit.text, "content");
    assert!(s.status_message.is_none());
    send(&mut s, SetSidebarFilter(SidebarFilter::Archived));
    assert!(s.visible_notes().is_empty());
    send(&mut s, SetSidebarFilter(SidebarFilter::Active));
    assert_eq!(s.visible_notes().len(), 1);
    assert_eq!(f.load().tabs.len(), 1);
}

#[test]
fn archiving_blank_draft_discards_it_without_archiving() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let id = s.active_tab.clone().unwrap();
    edit(&mut s, "  ");
    send(&mut s, ToggleArchiveActive);
    assert!(s.tabs.is_empty() && s.active_tab.is_none());
    assert!(!s.resolved_base_dir.join(&id).exists());
    assert!(s.config.archived_files.is_empty());
    send(&mut s, SetSidebarFilter(SidebarFilter::Archived));
    assert!(s.visible_notes().is_empty());
    let reloaded = f.load();
    assert!(reloaded.config.archived_files.is_empty());
    assert!(reloaded.notes.is_empty() && reloaded.tabs.is_empty());
}

#[test]
fn rename_blank_draft_stays_virtual_until_text() {
    let f = Fixture::new();
    let mut s = f.load();
    send(&mut s, NewNote);
    let draft = s.active_tab.clone().unwrap();
    fs::write(s.resolved_base_dir.join("taken.md"), "").unwrap();
    send(&mut s, StartRenameActive);
    *s.rename_input_mut().unwrap() = TextEdit::new("taken".to_owned());
    send(&mut s, CommitRename);
    assert!(matches!(&s.overlay, Overlay::Rename(m) if m.error.is_some()));
    assert_eq!(s.active_tab.as_deref(), Some(draft.as_str()));
    assert_eq!(
        fs::read_to_string(s.resolved_base_dir.join("taken.md")).unwrap(),
        ""
    );

    *s.rename_input_mut().unwrap() = TextEdit::new("renamed".to_owned());
    send(&mut s, CommitRename);
    assert_eq!(s.active_tab.as_deref(), Some("renamed.md"));
    assert!(s.active_tab_ref().unwrap().is_draft());
    assert!(s.notes.is_empty());
    assert!(!s.resolved_base_dir.join("renamed.md").exists());
    assert!(!s.resolved_base_dir.join(&draft).exists());

    edit(&mut s, "content");
    send(&mut s, SaveActiveNow);
    assert_eq!(
        fs::read_to_string(s.resolved_base_dir.join("renamed.md")).unwrap(),
        "content"
    );
    assert_eq!(s.visible_notes().len(), 1);
}

#[test]
fn renaming_saved_note_onto_open_draft_is_rejected() {
    let f = Fixture::new();
    let mut s = f.load();
    fs::write(s.resolved_base_dir.join("Alpha.md"), "alpha").unwrap();
    send(&mut s, ReloadNotes);
    send(&mut s, NewNote);
    let draft = s.active_tab.clone().unwrap();
    send(&mut s, OpenNote("Alpha.md".into()));
    assert_eq!(s.active_tab.as_deref(), Some("Alpha.md"));

    send(&mut s, StartRenameActive);
    *s.rename_input_mut().unwrap() = TextEdit::new(strip_md_extension(&draft).to_owned());
    send(&mut s, CommitRename);
    assert!(matches!(&s.overlay, Overlay::Rename(m) if m.error.is_some()));
    assert_eq!(s.active_tab.as_deref(), Some("Alpha.md"));
    assert_eq!(s.tabs.iter().filter(|tab| tab.id == "Alpha.md").count(), 1);
    assert_eq!(s.tabs.iter().filter(|tab| tab.id == draft).count(), 1);
    assert_eq!(
        fs::read_to_string(s.resolved_base_dir.join("Alpha.md")).unwrap(),
        "alpha"
    );

    *s.rename_input_mut().unwrap() = TextEdit::new("Beta".to_owned());
    send(&mut s, CommitRename);
    assert_eq!(s.active_tab.as_deref(), Some("Beta.md"));
    assert!(s.resolved_base_dir.join("Beta.md").is_file());
    assert!(!s.resolved_base_dir.join("Alpha.md").exists());
    assert_eq!(s.tabs.len(), 2);
    assert!(!s.resolved_base_dir.join(&draft).exists());
}

#[test]
fn blank_draft_quit_and_folder_switch_discard_cleanly() {
    let f = Fixture::new();
    let mut s = f.load();
    let tx = &mut rune::Tx::default();
    send(&mut s, NewNote);
    let id = s.active_tab.clone().unwrap();
    edit(&mut s, " \n");
    assert_eq!(on_quit_request(&mut s, tx), rune::QuitResponse::Quit);
    assert!(s.status_message.is_none());
    assert!(!s.resolved_base_dir.join(&id).exists());

    let next = f.0.join("next");
    fs::create_dir(&next).unwrap();
    fs::write(next.join("kept.md"), "kept").unwrap();
    send(&mut s, ApplyBaseDir(next.clone()));
    assert!(s.tabs.is_empty() && s.active_tab.is_none());
    assert!(!next.join(&id).exists());
    assert_eq!(s.notes.len(), 1);

    send(&mut s, NewNote);
    let draft = s.active_tab.clone().unwrap();
    send(&mut s, ApplyBaseDir(f.0.join("notes")));
    assert!(s.tabs.is_empty() && s.active_tab.is_none());
    assert!(!next.join(&draft).exists());
    assert_eq!(fs::read_dir(&next).unwrap().count(), 1);
}
