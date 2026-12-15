use super::*;
use crate::domain::AppConfig;
use std::{
    env,
    path::PathBuf,
    time::{Duration, UNIX_EPOCH},
};

struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = env::temp_dir().join(format!(
                "marklight-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn pasted_images_are_exclusive_and_validated() {
    let dir = Dir::new();
    for bad in [&b""[..], b"not png"] {
        assert!(save_pasted_image(&dir.0, bad).is_err());
    }
    assert!(!dir.0.join("attachments").exists());
    let first = b"\x89PNG\r\n\x1a\nfirst";
    let second = b"\x89PNG\r\n\x1a\nsecond";
    let a = save_pasted_image(&dir.0, first.as_slice()).unwrap();
    let b = save_pasted_image(&dir.0, second.as_slice()).unwrap();
    assert!(a.starts_with("attachments/pasted-image-") && a.ends_with(".png"));
    assert_ne!(a, b);
    assert_eq!(fs::read(dir.0.join(a)).unwrap(), first);
    assert_eq!(fs::read(dir.0.join(b)).unwrap(), second);
}

#[test]
fn imports_copy_external_files_without_overwriting_and_reuse_local_files() {
    let dir = Dir::new();
    let base = dir.0.join("notes");
    fs::create_dir(&base).unwrap();
    let local = base.join("local.JPG");
    fs::write(&local, "original").unwrap();
    assert_eq!(
        import_attachment_file(&base, &local).unwrap(),
        ("local.JPG".into(), true)
    );
    assert!(!base.join("attachments").exists());
    assert!(import_attachment_file(&base, &dir.0).is_err());
    assert!(import_attachment_file(&base, &base.join("missing")).is_err());
    for (name, target, image) in [
        ("photo.png", "photo.png", true),
        ("photo.png", "photo-2.png", true),
        (".café.pdf", "café.pdf", false),
        ("doc.txt", "doc.txt", false),
    ] {
        let src = dir.0.join(name);
        fs::write(&src, target).unwrap();
        let result = import_attachment_file(&base, &src).unwrap();
        assert_eq!(result, (format!("attachments/{target}"), image));
        assert_eq!(fs::read_to_string(base.join(result.0)).unwrap(), target);
    }
    assert_eq!(
        fs::read_to_string(base.join("attachments/photo.png")).unwrap(),
        "photo.png"
    );
}

#[test]
fn media_resolution_decodes_local_files_and_confines_relative_paths() {
    let dir = Dir::new();
    let base = dir.0.join("notes");
    fs::create_dir_all(base.join("attachments")).unwrap();
    for (name, raw) in [
        ("photo.png", "attachments/photo.png"),
        ("my pic.png", "attachments/my%20pic.png?q#f"),
        ("my pic.png", " <attachments/my pic.png> "),
        ("é.png", "attachments/%C3%A9.png"),
    ] {
        let file = base.join("attachments").join(name);
        fs::write(&file, "data").unwrap();
        assert_eq!(
            resolve_media_path(&base, raw),
            Some(file.canonicalize().unwrap())
        );
    }
    let outside = dir.0.join("outside");
    fs::write(&outside, "data").unwrap();
    assert_eq!(
        resolve_media_path(&base, &format!("file://{}", outside.display())),
        Some(outside.clone())
    );
    assert_eq!(
        resolve_media_path(&base, outside.to_str().unwrap()),
        Some(outside.clone())
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside, base.join("escape")).unwrap();
    for raw in [
        "",
        "HTTPS://example.org",
        "data:image/png",
        "mailto:x",
        "missing",
        "attachments",
        "../outside",
        "%2e%2e/outside",
        "escape",
    ] {
        assert_eq!(resolve_media_path(&base, raw), None, "{raw}");
    }
}

#[test]
fn markdown_destinations_normalize_and_escape() {
    assert_eq!(format_markdown_destination("a.png"), "a.png");
    assert_eq!(
        format_markdown_destination(r"dir\my pic.png"),
        "<dir/my pic.png>"
    );
    assert_eq!(format_markdown_destination("a(1).png"), "<a(1).png>");
    assert_eq!(format_markdown_destination("a<b>"), r"<a\<b\>>");
}

#[test]
fn config_defaults_roundtrip_and_parse_errors() {
    let dir = Dir::new();
    let path = dir.0.join("nested/config.toml");
    assert_eq!(load_config(&path).unwrap(), AppConfig::default());
    let config = AppConfig {
        base_dir: dir.0.clone(),
        archived_files: [dir.0.join("é.md")].into(),
        open_tabs: vec!["notes.md".into()],
        active_tab: Some("notes.md".into()),
        ..Default::default()
    };
    save_config(&path, &config).unwrap();
    assert_eq!(load_config(&path).unwrap(), config);
    save_config(&path, &AppConfig::default()).unwrap();
    assert_eq!(load_config(&path).unwrap(), AppConfig::default());
    fs::write(&path, "theme = [").unwrap();
    assert!(matches!(
        load_config(&path),
        Err(StorageError::ConfigParse(_))
    ));
}

#[test]
fn home_lookup_prefers_home_and_falls_back_to_userprofile() {
    use super::config::home_dir_from;
    use std::ffi::OsString;

    let lookup = |home: Option<&'static str>, profile: Option<&'static str>| {
        move |name: &str| match name {
            "HOME" => home.map(OsString::from),
            "USERPROFILE" => profile.map(OsString::from),
            _ => None,
        }
    };
    assert_eq!(
        home_dir_from(lookup(Some("/home/alice"), Some(r"C:\Users\alice"))),
        Some(OsString::from("/home/alice"))
    );
    assert_eq!(
        home_dir_from(lookup(None, Some(r"C:\Users\alice"))),
        Some(OsString::from(r"C:\Users\alice"))
    );
    assert_eq!(
        home_dir_from(lookup(Some(""), Some(r"C:\Users\alice"))),
        Some(OsString::from(r"C:\Users\alice"))
    );
    assert_eq!(home_dir_from(lookup(None, None)), None);
}

#[test]
fn tilde_only_expands_a_home_component() {
    use super::config::expand_tilde_in;
    use std::ffi::OsString;

    let home = OsString::from(if cfg!(windows) {
        r"C:\Users\alice"
    } else {
        "/home/alice"
    });
    assert_eq!(
        expand_tilde_in(Path::new("~"), Some(home.as_os_str())),
        PathBuf::from(&home)
    );
    assert_eq!(
        expand_tilde_in(Path::new("~/Notes"), Some(home.as_os_str())),
        PathBuf::from(&home).join("Notes")
    );
    assert_eq!(
        expand_tilde_in(Path::new("~other"), Some(home.as_os_str())),
        Path::new("~other")
    );
    assert_eq!(expand_tilde_in(Path::new("~"), None), Path::new("~"));
    assert_eq!(expand_tilde(Path::new("~other")), Path::new("~other"));

    let effective_home = ["HOME", "USERPROFILE"]
        .into_iter()
        .find_map(|name| env::var_os(name).filter(|value| !value.is_empty()));
    if let Some(home) = effective_home {
        assert_eq!(
            expand_tilde(Path::new("~/Notes")),
            PathBuf::from(home).join("Notes")
        );
    } else {
        assert_eq!(expand_tilde(Path::new("~")), Path::new("~"));
    }
}

#[test]
fn missing_base_can_be_created_but_files_are_not_folders() {
    let dir = Dir::new();
    let base = dir.0.join("missing/notes");
    assert!(matches!(
        validate_base_dir(&base),
        Err(StorageError::InvalidBaseDir(_))
    ));
    assert_eq!(
        normalize_note_path(&base.join("../notes"), "a.md"),
        base.join("a.md")
    );
    ensure_base_dir(&base).unwrap();
    validate_base_dir(&base).unwrap();
    let file = base.join("file");
    fs::write(&file, "").unwrap();
    assert!(matches!(
        ensure_base_dir(&file),
        Err(StorageError::InvalidBaseDir(_))
    ));
}

#[test]
fn flat_scan_orders_ties_and_matches_absolute_archives() {
    let dir = Dir::new();
    let base = &dir.0;
    fs::create_dir(base.join("folder.md")).unwrap();
    for name in [
        "a.md",
        "A.MD",
        "B.md",
        "z.md",
        "folder.md/nested.md",
        ".hidden.md",
        ".marklight.0.tmp",
        "draft.md.tmp",
        "abc🙂",
    ] {
        let seconds = if name == "z.md" { 200 } else { 100 };
        fs::write(base.join(name), "body").unwrap();
        fs::File::options()
            .write(true)
            .open(base.join(name))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(base.join("a.md"), base.join("link.md")).unwrap();
    let archived = [base.canonicalize().unwrap().join("a.md")].into();
    let notes = scan_notes(&base.join("folder.md/.."), &archived).unwrap();
    assert_eq!(
        notes
            .iter()
            .map(|n| (n.id.as_str(), n.archived))
            .collect::<Vec<_>>(),
        [
            ("z.md", false),
            ("A.MD", false),
            ("a.md", true),
            ("B.md", false)
        ]
    );
}

#[test]
fn untitled_ids_reserve_existing_files_and_open_drafts_and_create_exclusively() {
    let dir = Dir::new();
    let base = &dir.0;
    fs::write(base.join("Untitled.md"), "original").unwrap();
    let reserved = ["Untitled 2.md".to_owned()];
    let id = next_untitled_id(base, &reserved).unwrap();
    assert_eq!(id, "Untitled 3.md");
    assert!(!base.join(&id).exists());
    let stamp = create_note_exclusive(base, &id, "hello").unwrap();
    assert_eq!(load_note(base, &id).unwrap(), ("hello".into(), stamp));
    assert!(matches!(
        create_note_exclusive(base, &id, "replace"),
        Err(StorageError::AlreadyExists(existing)) if existing == id
    ));
    assert_eq!(fs::read_to_string(base.join(&id)).unwrap(), "hello");
    assert_eq!(
        fs::read_to_string(base.join("Untitled.md")).unwrap(),
        "original"
    );
    assert_eq!(next_untitled_id(base, &[]).unwrap(), "Untitled 2.md");
    assert_eq!(fs::read_dir(base).unwrap().count(), 2);
}

#[test]
fn delete_note_requires_the_expected_fingerprint() {
    let dir = Dir::new();
    let base = &dir.0;
    let stamp = create_note_exclusive(base, "note.md", "keep").unwrap();
    let path = base.join("note.md");
    fs::write(&path, "external").unwrap();
    assert!(matches!(
        delete_note(base, "note.md", stamp),
        Err(StorageError::ExternalConflict { id }) if id == "note.md"
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), "external");
    let current = stat_note(base, "note.md").unwrap();
    delete_note(base, "note.md", current).unwrap();
    assert!(!path.exists());
}

#[test]
fn names_preserve_unicode_and_reject_unsafe_components() {
    for name in [
        "", "  ", ".md", " .secret", "a/b", "a\\b", "a..b", "a\nb", "\0",
    ] {
        assert!(
            matches!(validate_note_name(name), Err(StorageError::InvalidName(_))),
            "{name:?}"
        );
    }
    assert_eq!(validate_note_name(" Café 🙂 ").unwrap(), "Café 🙂.md");
    assert_eq!(validate_note_name(" Title.Md ").unwrap(), "Title.Md");
}

#[test]
fn save_replaces_file_and_refuses_stale_edits() {
    let dir = Dir::new();
    let base = &dir.0;
    let id = "note.md";
    create_note_exclusive(base, id, "").unwrap();
    let path = base.join(id);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let stamp = stat_note(base, id).unwrap();
    let original = fs::File::open(&path).unwrap();
    let saved = save_note(base, id, "hello", Some(stamp)).unwrap();
    assert_eq!(original.metadata().unwrap().len(), 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(load_note(base, id).unwrap(), ("hello".into(), saved));
    fs::write(&path, "other").unwrap();
    fs::File::open(&path)
        .unwrap()
        .set_modified(UNIX_EPOCH)
        .unwrap();
    assert!(
        matches!(save_note(base,id,"overwrite",Some(saved)), Err(StorageError::ExternalConflict{id: conflict}) if conflict == id)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "other");
    save_note(base, id, "forced", None).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "forced");
    assert_eq!(fs::read_dir(base).unwrap().count(), 1);
}

#[test]
fn rename_returns_archive_keys_and_preserves_collisions() {
    let dir = Dir::new();
    let base = &dir.0;
    fs::write(base.join("a.md"), "a").unwrap();
    fs::write(base.join("b.md"), "b").unwrap();
    assert!(
        matches!(rename_note(base,"a.md","b"), Err(StorageError::AlreadyExists(id)) if id == "b.md")
    );
    assert_eq!(fs::read_to_string(base.join("b.md")).unwrap(), "b");
    let (id, old, new) = rename_note(base, "a.md", " c ").unwrap();
    assert_eq!(id, "c.md");
    assert_eq!(old, base.canonicalize().unwrap().join("a.md"));
    assert!(!old.exists());
    assert_eq!(new, base.canonicalize().unwrap().join("c.md"));
    assert_eq!(fs::read_to_string(&new).unwrap(), "a");
    assert_eq!(rename_note(base, &id, "c").unwrap(), (id, new.clone(), new));
}

#[test]
fn scan_hides_blank_and_whitespace_only_notes() {
    let dir = Dir::new();
    let base = &dir.0;
    for (name, content) in [
        ("empty.md", ""),
        ("spaces.md", " \n\t\r "),
        ("content.md", "hello"),
    ] {
        fs::write(base.join(name), content).unwrap();
    }
    let archived = [
        base.canonicalize().unwrap().join("empty.md"),
        base.canonicalize().unwrap().join("spaces.md"),
    ]
    .into();
    let notes = scan_notes(base, &archived).unwrap();
    assert_eq!(
        notes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["content.md"]
    );
    assert!(!notes[0].archived);
}
