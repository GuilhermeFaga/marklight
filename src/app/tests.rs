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
    fn load(&self) -> AppState {
        init_with_paths(self.0.join("config.toml"), self.0.join("themes"))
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
    assert!(tab.edit.text.is_empty() && !tab.is_dirty());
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
    for _ in 0..9 {
        send(&mut s, NewNote);
    }
    let ids = s.config.open_tabs.clone();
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
    assert_eq!(f.load().active_tab.as_ref(), Some(&ids[3]));
}

#[test]
fn closing_prefers_right_then_left_then_empty_session() {
    let f = Fixture::new();
    let mut s = f.load();
    for _ in 0..3 {
        send(&mut s, NewNote);
    }
    let ids = s.config.open_tabs.clone();
    send(&mut s, SelectTabIndex(1));
    send(&mut s, CloseTab(ids[1].clone()));
    assert_eq!(s.active_tab.as_ref(), ids.last());
    send(&mut s, CloseActiveTab);
    assert_eq!(s.active_tab.as_ref(), ids.first());
    send(&mut s, CloseActiveTab);
    assert!(s.tabs.is_empty() && s.active_tab.is_none());
    assert_eq!(f.load().notes.len(), 3);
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
    assert_eq!(fs::read_to_string(&path).unwrap(), "");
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
    assert_eq!(s.status_message.unwrap().kind, StatusKind::Error);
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
    fs::write(new.join("other.md"), "").unwrap();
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
        .map(|t| (t.id.clone(), t.loaded, t.edit.text.clone()))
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
    assert!(s.tabs[0].loaded && !s.tabs[1].loaded);
    fs::remove_file(s.resolved_base_dir.join("b.md")).unwrap();
    send(&mut s, SelectTab("b.md".into()));
    assert_eq!(s.active_tab.as_deref(), Some("a.md"));
    assert!(s.tabs[0].loaded);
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
    assert!(s.tabs[0].loaded);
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
    assert!(s.tabs[0].loaded);
    assert_eq!(s.tabs[0].edit.text, "body of c.md");
    assert_eq!(s.status_message.as_ref().unwrap().kind, StatusKind::Error);
    assert_eq!(f.load().config.open_tabs, ["c.md"]);
}
