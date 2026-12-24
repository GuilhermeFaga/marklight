//! Standalone deterministic benchmark binary for the Marklight Rust reference.
//!
//! Usage: marklight_bench <workload> <fixtures_dir> [iters]
//! Workloads: md_live | md_ops | themes | storage | app_e2e | all
//!
//! Depends only on the `marklight` library crate and the already-present `rune`
//! dependency (no extra crates). Every result is consumed via `black_box` and a
//! wrapping integer checksum so LLVM cannot dead-code eliminate the work.

use std::{
    fs,
    hint::black_box,
    path::{Path, PathBuf},
    time::Instant,
};

use marklight::{
    app,
    domain::{AppConfig, AppState, Command, DEFAULT_THEME_ID, Rgb, ThemeColors, ThemeDefinition, ViewMode},
    markdown, storage, themes,
};
use marklight::themes::OmarchyPaths;

const QUERY_FILE: &str = "doc_256k_queries.txt";
const DOC_FILE: &str = "doc_256k.md";

fn err_exit(msg: &str) -> ! {
    eprintln!("marklight_bench error: {msg}");
    std::process::exit(2);
}

fn channel_sum(c: Rgb) -> u64 {
    u64::from(c[0]) + u64::from(c[1]) + u64::from(c[2])
}

fn color_set_sum(c: &ThemeColors) -> u64 {
    channel_sum(c.text_primary)
        + channel_sum(c.accent)
        + channel_sum(c.text_muted)
        + channel_sum(c.border)
}

fn base_colors() -> ThemeColors {
    let builtins = themes::builtins();
    let theme: &ThemeDefinition = themes::resolve_theme(&builtins, DEFAULT_THEME_ID);
    themes::compute_colors(theme)
}

fn emit(
    workload: &str,
    iters: u64,
    elapsed_ms: f64,
    ops: u64,
    checksum: u64,
    errors: u64,
) {
    let secs = if elapsed_ms > 0.0 {
        elapsed_ms / 1000.0
    } else {
        f64::EPSILON
    };
    let ops_per_sec = ops as f64 / secs;
    println!(
        "BENCH workload={workload} iters={iters} elapsed_ms={elapsed_ms:.3} ops_per_sec={ops_per_sec:.1} checksum={checksum:016x} errors={errors}"
    );
}

// -------------------------------------------------------------------- md_live
fn run_md_live(fixtures: &Path, iters: u64) -> (f64, u64, u64, u64) {
    let doc = fs::read_to_string(fixtures.join(DOC_FILE)).unwrap_or_else(|e| err_exit(&e.to_string()));
    let colors = base_colors();
    let line_count = doc.lines().count().max(1);
    let last_line = line_count - 1;
    let mid_line = last_line / 2;

    let start = Instant::now();
    let (mut spans, mut strikes, mut conceal, mut replacements) = (0u64, 0u64, 0u64, 0u64);
    let (mut line_fills, mut links, mut images) = (0u64, 0u64, 0u64);

    for _ in 0..iters {
        let live_end = markdown::compute_live_decorations(&doc, last_line..=last_line, &colors);
        let live_mid = markdown::compute_live_decorations(&doc, mid_line..=mid_line, &colors);
        let raw = markdown::compute_raw_spans(&doc, &colors);

        black_box(&live_end);
        black_box(&live_mid);
        black_box(&raw);

        spans = spans.wrapping_add(
            (live_end.spans.len() + live_mid.spans.len() + raw.len()) as u64,
        );
        strikes =
            strikes.wrapping_add((live_end.strikes.len() + live_mid.strikes.len()) as u64);
        conceal = conceal.wrapping_add((live_end.conceal.len() + live_mid.conceal.len()) as u64);
        replacements = replacements
            .wrapping_add((live_end.replacements.len() + live_mid.replacements.len()) as u64);
        line_fills =
            line_fills.wrapping_add((live_end.line_fills.len() + live_mid.line_fills.len()) as u64);
        links = links.wrapping_add((live_end.links.len() + live_mid.links.len()) as u64);
        images = images.wrapping_add((live_end.images.len() + live_mid.images.len()) as u64);
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

    let checksum = spans
        .wrapping_mul(1)
        .wrapping_add(strikes.wrapping_mul(3))
        .wrapping_add(conceal.wrapping_mul(5))
        .wrapping_add(replacements.wrapping_mul(7))
        .wrapping_add(line_fills.wrapping_mul(11))
        .wrapping_add(links.wrapping_mul(13))
        .wrapping_add(images.wrapping_mul(17));
    let checksum = black_box(checksum);
    (elapsed_ms, iters * 3, checksum, 0)
}

// --------------------------------------------------------------------- md_ops
struct Queries {
    offsets: Vec<usize>,
    ranges: Vec<(usize, usize)>,
    toggles: Vec<usize>,
}

fn load_queries(fixtures: &Path) -> Queries {
    let text = fs::read_to_string(fixtures.join(QUERY_FILE))
        .unwrap_or_else(|e| err_exit(&e.to_string()));
    let mut q = Queries {
        offsets: Vec::new(),
        ranges: Vec::new(),
        toggles: Vec::new(),
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            ["offset", v] => q.offsets.push(v.parse().unwrap_or_else(|_| err_exit("bad offset"))),
            ["range", a, b] => q.ranges.push((
                a.parse().unwrap_or_else(|_| err_exit("bad range start")),
                b.parse().unwrap_or_else(|_| err_exit("bad range end")),
            )),
            ["toggle", v] => q.toggles.push(v.parse().unwrap_or_else(|_| err_exit("bad toggle"))),
            _ => err_exit("bad query line"),
        }
    }
    if q.offsets.len() != 200 || q.ranges.len() != 100 || q.toggles.len() != 20 {
        err_exit(&format!(
            "unexpected query counts: offsets={} ranges={} toggles={}",
            q.offsets.len(),
            q.ranges.len(),
            q.toggles.len()
        ));
    }
    q
}

fn run_md_ops(fixtures: &Path, iters: u64) -> (f64, u64, u64, u64) {
    let doc = fs::read_to_string(fixtures.join(DOC_FILE)).unwrap_or_else(|e| err_exit(&e.to_string()));
    let q = load_queries(fixtures);

    let start = Instant::now();
    let (mut task_found, mut link_found, mut enter_found, mut insert_bytes) = (0u64, 0u64, 0u64, 0u64);
    let (mut toggle_true, mut image_count, mut image_src_bytes) = (0u64, 0u64, 0u64);

    for _ in 0..iters {
        let mut work = doc.clone();
        for &off in &q.offsets {
            if let Some((marker, checked)) = markdown::task_checkbox_at_byte(&work, off) {
                black_box((marker, checked));
                task_found = task_found.wrapping_add(1);
            }
            if let Some(url) = markdown::link_at_byte(&work, off) {
                black_box(url.len());
                link_found = link_found.wrapping_add(1);
            }
        }
        for &(s, e) in &q.ranges {
            if let Some(enter) = markdown::task_enter(&work, s, e) {
                black_box(&enter);
                enter_found = enter_found.wrapping_add(1);
                insert_bytes = insert_bytes.wrapping_add(enter.insert.len() as u64);
            }
        }
        let imgs = markdown::image_sources(&work);
        image_count = image_count.wrapping_add(imgs.len() as u64);
        image_src_bytes = image_src_bytes
            .wrapping_add(imgs.iter().map(|s| s.len() as u64).sum::<u64>());
        black_box(&imgs);

        for &off in &q.toggles {
            if markdown::toggle_task_checkbox(&mut work, off, true) {
                toggle_true = toggle_true.wrapping_add(1);
            }
        }
        black_box(&work);
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

    let checksum = task_found
        .wrapping_mul(1)
        .wrapping_add(link_found.wrapping_mul(3))
        .wrapping_add(enter_found.wrapping_mul(5))
        .wrapping_add(insert_bytes.wrapping_mul(7))
        .wrapping_add(toggle_true.wrapping_mul(11))
        .wrapping_add(image_count.wrapping_mul(13))
        .wrapping_add(image_src_bytes.wrapping_mul(17));
    let checksum = black_box(checksum);
    (elapsed_ms, iters * 521, checksum, 0)
}

// --------------------------------------------------------------------- themes
struct ThemesScratch {
    root: PathBuf,
    config_path: PathBuf,
}

impl Drop for ThemesScratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn themes_scratch() -> ThemesScratch {
    let root = std::env::temp_dir().join(format!(
        "marklight-bench-themes-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    let notes = root.join("notes");
    fs::create_dir_all(&notes).unwrap_or_else(|e| err_exit(&e.to_string()));
    let config_path = root.join("config.toml");
    let cfg = AppConfig {
        base_dir: notes,
        theme: DEFAULT_THEME_ID.to_owned(),
        follow_omarchy: Some(true),
        ..Default::default()
    };
    storage::save_config(&config_path, &cfg).unwrap_or_else(|e| err_exit(&e.to_string()));
    ThemesScratch { root, config_path }
}

fn run_themes(fixtures: &Path, iters: u64) -> (f64, u64, u64, u64) {
    let themes_dir = fixtures.join("themes_dir");
    let omarchy_root = fixtures.join("omarchy_root");
    let paths = OmarchyPaths::new(
        omarchy_root.join("config"),
        omarchy_root.join("state"),
        omarchy_root.join("install"),
    );
    let scratch = themes_scratch();

    let start = Instant::now();
    let (mut rgb_total, mut theme_total, mut error_total) = (0u64, 0u64, 0u64);
    let (mut rounding_total, mut border_strong_total, mut omarchy_found) = (0u64, 0u64, 0u64);
    let mut ops = 0u64;

    for _ in 0..iters {
        let discovery = themes::discover_themes(&themes_dir);
        let count = discovery.themes.len() as u64;
        theme_total = theme_total.wrapping_add(count);
        error_total = error_total.wrapping_add(discovery.errors.len() as u64);
        ops = ops.wrapping_add(count + 3);

        let mut iter_rgb = 0u64;
        for theme in &discovery.themes {
            let colors = themes::compute_colors(theme);
            black_box(&colors);
            iter_rgb = iter_rgb.wrapping_add(color_set_sum(&colors));
        }
        rgb_total = rgb_total.wrapping_add(iter_rgb);
        black_box(&discovery);

        // `discover_omarchy` is crate-private; the public AppState initializer runs
        // the exact same discovery against the injected OmarchyPaths.
        let state = app::init_with_paths_and_omarchy(
            scratch.config_path.clone(),
            themes_dir.clone(),
            paths.clone(),
        );
        if let Some(omarchy) = &state.omarchy_theme {
            let colors = themes::compute_colors_for(&omarchy.definition, Some(omarchy));
            black_box(&colors);
            rgb_total = rgb_total.wrapping_add(color_set_sum(&colors));
            border_strong_total =
                border_strong_total.wrapping_add(channel_sum(colors.border_strong));
            let rounding = omarchy.style.rounding;
            let rounding_milli = (f64::from(rounding) * 1000.0).round().max(0.0) as u64;
            rounding_total = rounding_total.wrapping_add(rounding_milli);
            omarchy_found = omarchy_found.wrapping_add(1);
            black_box(omarchy.style);
        }
        black_box(&state);
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

    let checksum = rgb_total
        .wrapping_mul(1)
        .wrapping_add(theme_total.wrapping_mul(3))
        .wrapping_add(error_total.wrapping_mul(5))
        .wrapping_add(rounding_total.wrapping_mul(7))
        .wrapping_add(border_strong_total.wrapping_mul(11))
        .wrapping_add(omarchy_found.wrapping_mul(13));
    let checksum = black_box(checksum);
    (elapsed_ms, ops, checksum, 0)
}

// -------------------------------------------------------------------- storage
fn run_storage(fixtures: &Path, iters: u64) -> (f64, u64, u64, u64) {
    let workspace = fixtures.join("notes_workspace");
    let config_path = workspace.join("config.toml");
    let config = storage::load_config(&config_path).unwrap_or_else(|e| err_exit(&e.to_string()));
    let scratch_root = std::env::temp_dir().join(format!(
        "marklight-bench-storage-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&scratch_root);

    let start = Instant::now();
    let (mut notes_total, mut archived_total) = (0u64, 0u64);
    let (mut bytes_loaded_total, mut saved_total) = (0u64, 0u64);
    let (mut config_ok_total, mut validate_ok_total, mut untitled_bytes_total) = (0u64, 0u64, 0u64);
    let mut errors = 0u64;

    for iter in 0..iters {
        let scratch = scratch_root.join(format!("iter-{iter}"));
        if let Err(e) = fs::create_dir_all(&scratch) {
            eprintln!("storage scratch error: {e}");
            errors += 1;
            continue;
        }

        let notes = match storage::scan_notes(&workspace, &config.archived_files) {
            Ok(notes) => notes,
            Err(e) => {
                eprintln!("scan_notes error: {e}");
                errors += 1;
                continue;
            }
        };
        notes_total = notes_total.wrapping_add(notes.len() as u64);
        archived_total = archived_total
            .wrapping_add(notes.iter().filter(|n| n.archived).count() as u64);

        let mut loaded: Vec<(String, String)> = Vec::with_capacity(50);
        for note in notes.iter().take(50) {
            match storage::load_note(&workspace, &note.id) {
                Ok((content, stamp)) => {
                    black_box(&stamp);
                    bytes_loaded_total = bytes_loaded_total.wrapping_add(content.len() as u64);
                    loaded.push((note.id.clone(), content));
                }
                Err(e) => {
                    eprintln!("load_note error: {e}");
                    errors += 1;
                }
            }
        }

        for (index, (id, content)) in loaded.iter().take(20).enumerate() {
            let first = storage::save_note(&scratch, id, content, None);
            if let Ok(stamp) = first {
                saved_total = saved_total.wrapping_add(1);
                let second_content = format!("{content}\n<!-- bench {iter}-{index} -->\n");
                match storage::save_note(&scratch, id, &second_content, Some(stamp)) {
                    Ok(_) => saved_total = saved_total.wrapping_add(1),
                    Err(e) => {
                        eprintln!("save_note second error: {e}");
                        errors += 1;
                    }
                }
            } else if let Err(e) = first {
                eprintln!("save_note error: {e}");
                errors += 1;
            }
        }

        // load_config + save_config roundtrip.
        let roundtrip_path = scratch.join("config.toml");
        match storage::load_config(&config_path)
            .and_then(|cfg| storage::save_config(&roundtrip_path, &cfg).map(|()| cfg))
            .and_then(|cfg| storage::load_config(&roundtrip_path).map(|back| (cfg, back)))
        {
            Ok((cfg, back)) => {
                if cfg == back {
                    config_ok_total = config_ok_total.wrapping_add(1);
                } else {
                    errors += 1;
                }
            }
            Err(e) => {
                eprintln!("config roundtrip error: {e}");
                errors += 1;
            }
        }

        for k in 0..200u64 {
            let name = format!("bench-{k}");
            if let Ok(id) = storage::validate_note_name(&name) {
                black_box(id.len());
                validate_ok_total = validate_ok_total.wrapping_add(1);
            }
            let reserved: Vec<String> = if k % 2 == 0 {
                Vec::new()
            } else {
                vec!["Untitled.md".to_owned()]
            };
            if let Ok(id) = storage::next_untitled_id(&scratch, &reserved) {
                untitled_bytes_total = untitled_bytes_total.wrapping_add(id.len() as u64);
            } else {
                errors += 1;
            }
        }
    }

    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    let _ = fs::remove_dir_all(&scratch_root);

    let checksum = notes_total
        .wrapping_mul(1)
        .wrapping_add(archived_total.wrapping_mul(3))
        .wrapping_add(bytes_loaded_total.wrapping_mul(7))
        .wrapping_add(saved_total.wrapping_mul(11))
        .wrapping_add(config_ok_total.wrapping_mul(13))
        .wrapping_add(validate_ok_total.wrapping_mul(17))
        .wrapping_add(untitled_bytes_total.wrapping_mul(19));
    let checksum = black_box(checksum);
    (elapsed_ms, iters * 494, checksum, errors)
}

// ------------------------------------------------------------------- app_e2e
fn copy_file_preserving_mtime(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst)?;
    let modified = fs::metadata(src)?.modified()?;
    let file = fs::File::options().write(true).open(dst)?;
    file.set_modified(modified)?;
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    let mut entries: Vec<_> = fs::read_dir(src)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if path.is_file() {
            copy_file_preserving_mtime(&path, &target)?;
        }
    }
    Ok(())
}

const E2E_THEME_IDS: [&str; 5] = ["omarchy", "dropin-01", "dropin-16", "catppuccin-mocha", "nord"];

fn first_task_marker(state: &AppState) -> usize {
    state
        .active_tab_ref()
        .and_then(|tab| tab.edit.text.find("- [").map(|i| i + 2))
        .unwrap_or(0)
}

fn append_active(state: &mut AppState, text: &str) -> bool {
    let Some(tab) = state.active_tab_mut() else {
        return false;
    };
    if tab.archived {
        return false;
    }
    tab.edit.text.push_str(text);
    tab.edit.sync_invariants();
    true
}

fn run_app_e2e(fixtures: &Path, iters: u64) -> (f64, u64, u64, u64) {
    let src_notes = fixtures.join("notes_workspace");
    let src_themes = fixtures.join("themes_dir");
    let src_omarchy = fixtures.join("omarchy_root");

    let start = Instant::now();
    let (mut notes_total, mut tabs_total) = (0u64, 0u64);
    let (mut archived_total, mut theme_checksum_total) = (0u64, 0u64);
    let mut errors = 0u64;

    for iter in 0..iters {
        let root = std::env::temp_dir().join(format!(
            "marklight-bench-app-{}-{iter}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let temp_notes = root.join("notes");
        let temp_themes = root.join("themes");
        let temp_omarchy = root.join("omarchy");
        fs::create_dir_all(&temp_notes).unwrap_or_else(|e| err_exit(&e.to_string()));

        // Copy the deterministic 50-note subset note-001.md .. note-050.md.
        for i in 1..=50 {
            let id = format!("note-{i:03}.md");
            copy_file_preserving_mtime(&src_notes.join(&id), &temp_notes.join(&id))
                .unwrap_or_else(|e| err_exit(&e.to_string()));
        }
        copy_dir_recursive(&src_themes, &temp_themes).unwrap_or_else(|e| err_exit(&e.to_string()));
        copy_dir_recursive(&src_omarchy, &temp_omarchy).unwrap_or_else(|e| err_exit(&e.to_string()));

        let open_tabs: Vec<String> = (1..=5).map(|i| format!("note-{i:03}.md")).collect();
        let mut archived = std::collections::BTreeSet::new();
        for i in 46..=50 {
            let id = format!("note-{i:03}.md");
            archived.insert(storage::normalize_note_path(&temp_notes, &id));
        }
        let cfg = AppConfig {
            base_dir: temp_notes.clone(),
            theme: DEFAULT_THEME_ID.to_owned(),
            follow_omarchy: Some(true),
            sidebar_collapsed: false,
            default_mode: ViewMode::Preview,
            open_tabs,
            active_tab: Some("note-001.md".to_owned()),
            archived_files: archived,
        };
        let config_path = root.join("config.toml");
        storage::save_config(&config_path, &cfg).unwrap_or_else(|e| err_exit(&e.to_string()));
        let paths = OmarchyPaths::new(
            temp_omarchy.join("config"),
            temp_omarchy.join("state"),
            temp_omarchy.join("install"),
        );
        let mut state = app::init_with_paths_and_omarchy(
            config_path,
            temp_themes,
            paths,
        );

        let mut tick: u64 = 0;
        for step in 0..500u64 {
            let slot = step % 25;
            let mut tx = rune::Tx::default();
            match slot {
                0 => state.dispatch(Command::NewNote, &mut tx),
                1 => {
                    if append_active(&mut state, &format!("- [ ] bench item {step}\n")) {
                        state.dispatch(Command::MarkActiveEdited, &mut tx);
                    }
                }
                2 => state.dispatch(Command::SetMode(ViewMode::Raw), &mut tx),
                3 => state.dispatch(Command::SetMode(ViewMode::Preview), &mut tx),
                4 => state.dispatch(Command::SetMode(ViewMode::Read), &mut tx),
                5 => state.dispatch(Command::CycleMode, &mut tx),
                6 => {
                    let marker = first_task_marker(&state);
                    state.dispatch(
                        Command::ToggleTaskCheckbox {
                            marker_offset: marker,
                            checked: step % 2 == 0,
                        },
                        &mut tx,
                    );
                }
                7 => state.dispatch(Command::SelectTab("note-001.md".to_owned()), &mut tx),
                8 => state.dispatch(Command::SelectTab("note-002.md".to_owned()), &mut tx),
                9 => state.dispatch(Command::ToggleSidebar, &mut tx),
                10 => {
                    let id = E2E_THEME_IDS[((step / 25) % 5) as usize];
                    state.dispatch(Command::SelectTheme(id.to_owned()), &mut tx);
                }
                11 => state.dispatch(Command::SaveActiveNow, &mut tx),
                12 => {
                    if step % 50 < 25 {
                        // Archive path (first half of each 50-step window).
                        state.dispatch(Command::ArchiveNote("note-044.md".to_owned()), &mut tx);
                    } else {
                        state.dispatch(Command::RestoreNote("note-044.md".to_owned()), &mut tx);
                    }
                }
                13 => state.dispatch(Command::RestoreNote("note-045.md".to_owned()), &mut tx),
                14 => {
                    state.dispatch(Command::StartRename("note-043.md".to_owned()), &mut tx);
                    if let Some(input) = state.rename_input_mut() {
                        input.text = "bench-renamed-043.md".to_owned();
                        input.sync_invariants();
                    }
                    state.dispatch(Command::CommitRename, &mut tx);
                }
                15 => {
                    let marker = first_task_marker(&state);
                    state.dispatch(
                        Command::ToggleTaskCheckbox {
                            marker_offset: marker,
                            checked: true,
                        },
                        &mut tx,
                    );
                }
                16 => state.dispatch(Command::SelectTabIndex(1), &mut tx),
                17 => state.dispatch(Command::NextTab, &mut tx),
                18 => state.dispatch(Command::PrevTab, &mut tx),
                19 => state.dispatch(Command::SetMode(ViewMode::Preview), &mut tx),
                20 => state.dispatch(Command::SelectTab("note-003.md".to_owned()), &mut tx),
                21 => {
                    if append_active(&mut state, &format!("- [x] done item {step}\n")) {
                        state.dispatch(Command::MarkActiveEdited, &mut tx);
                    }
                }
                22 => state.dispatch(Command::SaveActiveNow, &mut tx),
                23 => state.dispatch(Command::NewNote, &mut tx),
                24 => {
                    if append_active(&mut state, &format!("continuation {step}\n")) {
                        state.dispatch(Command::MarkActiveEdited, &mut tx);
                    }
                }
                _ => unreachable!(),
            }
            tick += 1;
            let clock = tick as f64 / 10.0;
            let _ = app::poll(&mut state, clock, &mut tx);
            black_box(&state.tabs);
        }
        if let Err(e) = state.flush_all_dirty() {
            eprintln!("flush_all_dirty error: {e}");
            errors += 1;
        }

        notes_total = notes_total.wrapping_add(state.notes.len() as u64);
        tabs_total = tabs_total.wrapping_add(state.tabs.len() as u64);
        archived_total = archived_total.wrapping_add(state.config.archived_files.len() as u64);
        let theme_id = state.theme.id.as_bytes();
        let theme_bytes: u64 = theme_id.iter().map(|b| u64::from(*b)).sum();
        theme_checksum_total = theme_checksum_total
            .wrapping_add(theme_bytes)
            .wrapping_add(theme_id.len() as u64);
        black_box(&state.theme_colors);
        black_box(&state.theme.name);

        let _ = fs::remove_dir_all(&root);
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

    let checksum = notes_total
        .wrapping_mul(1)
        .wrapping_add(tabs_total.wrapping_mul(3))
        .wrapping_add(archived_total.wrapping_mul(7))
        .wrapping_add(theme_checksum_total.wrapping_mul(11));
    let checksum = black_box(checksum);
    (elapsed_ms, iters * 500, checksum, errors)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        err_exit("usage: marklight_bench <workload> <fixtures_dir> [iters]");
    }
    let workload = args[1].as_str();
    let fixtures = PathBuf::from(&args[2]);
    if !fixtures.is_dir() {
        err_exit("fixtures_dir is not a directory");
    }
    let parse_iters = |default: u64| -> u64 {
        args.get(3)
            .map(|v| v.parse::<u64>().unwrap_or_else(|_| err_exit("bad iters")))
            .unwrap_or(default)
    };

    let run_one = |name: &str, default_iters: u64| {
        let iters = parse_iters(default_iters);
        if iters == 0 {
            err_exit("iters must be >= 1");
        }
        let (elapsed_ms, ops, checksum, errors) = match name {
            "md_live" => run_md_live(&fixtures, iters),
            "md_ops" => run_md_ops(&fixtures, iters),
            "themes" => run_themes(&fixtures, iters),
            "storage" => run_storage(&fixtures, iters),
            "app_e2e" => run_app_e2e(&fixtures, iters),
            _ => err_exit("unknown workload"),
        };
        emit(name, iters, elapsed_ms, ops, checksum, errors);
    };

    match workload {
        "all" => {
            let iters_arg = args.get(3).map(|_| ());
            let _ = iters_arg;
            // Each workload uses its own default iteration count under `all`,
            // unless an explicit iters value was supplied (then it applies to all).
            let explicit = args.get(3).and_then(|v| v.parse::<u64>().ok());
            for (name, default_iters) in [
                ("md_live", 50u64),
                ("md_ops", 50),
                ("themes", 50),
                ("storage", 5),
                ("app_e2e", 5),
            ] {
                let iters = explicit.unwrap_or(default_iters);
                if iters == 0 {
                    err_exit("iters must be >= 1");
                }
                let (elapsed_ms, ops, checksum, errors) = match name {
                    "md_live" => run_md_live(&fixtures, iters),
                    "md_ops" => run_md_ops(&fixtures, iters),
                    "themes" => run_themes(&fixtures, iters),
                    "storage" => run_storage(&fixtures, iters),
                    "app_e2e" => run_app_e2e(&fixtures, iters),
                    _ => unreachable!(),
                };
                emit(name, iters, elapsed_ms, ops, checksum, errors);
            }
        }
        "md_live" | "md_ops" | "themes" | "storage" | "app_e2e" => {
            let default_iters = match workload {
                "storage" | "app_e2e" => 5,
                _ => 50,
            };
            run_one(workload, default_iters);
        }
        _ => err_exit("unknown workload"),
    }
}
