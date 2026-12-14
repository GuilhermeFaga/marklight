use std::path::{Path, PathBuf};

use crate::{
    domain::*,
    storage::{self, StorageResult},
    themes,
};
use rune::TextEdit;

#[cfg(test)]
mod tests;

pub fn initial_state() -> AppState {
    init_with_paths(
        storage::default_config_path(),
        storage::default_themes_dir(),
    )
}

fn discover(
    dir: &Path,
    config: &AppConfig,
    omarchy_paths: &themes::OmarchyPaths,
    previous_omarchy: Option<&themes::OmarchyTheme>,
    errors: &mut Vec<String>,
) -> (
    Vec<ThemeDefinition>,
    ThemeDefinition,
    Option<themes::OmarchyTheme>,
) {
    let discovery = themes::discover_themes(dir);
    errors.extend(discovery.errors);
    let mut themes = discovery.themes;
    let follow = config.follows_omarchy();
    let collision = themes.iter().any(|theme| theme.id == OMARCHY_THEME_ID);
    let mut omarchy_theme = None;
    if !collision {
        match themes::discover_omarchy(omarchy_paths) {
            Ok(found) => omarchy_theme = found,
            Err(error) => {
                if follow {
                    errors.push(error);
                    omarchy_theme = previous_omarchy.cloned();
                }
            }
        }
        if let Some(omarchy) = &omarchy_theme {
            themes.push(omarchy.definition.clone());
        }
    }
    let desired = if !collision && follow && omarchy_theme.is_some() {
        OMARCHY_THEME_ID.to_owned()
    } else if !collision && follow && config.theme == OMARCHY_THEME_ID {
        DEFAULT_THEME_ID.to_owned()
    } else {
        config.theme.clone()
    };
    let theme = themes::resolve_theme(&themes, &desired).clone();
    if theme.id != desired && desired != OMARCHY_THEME_ID {
        errors.push(format!("Theme {desired} not found; using {}", theme.name));
    }
    (themes, theme, omarchy_theme)
}

pub fn init_with_paths(config_path: PathBuf, themes_dir: PathBuf) -> AppState {
    init_with_paths_and_omarchy(config_path, themes_dir, themes::OmarchyPaths::from_env())
}

pub fn init_with_paths_and_omarchy(
    config_path: PathBuf,
    themes_dir: PathBuf,
    omarchy_paths: themes::OmarchyPaths,
) -> AppState {
    let mut errors = Vec::new();
    let mut unrelated_error = false;
    let config = storage::load_config(&config_path).unwrap_or_else(|e| {
        errors.push(e.to_string());
        unrelated_error = true;
        AppConfig::default()
    });
    let resolved_base_dir = storage::expand_tilde(&config.base_dir);
    let notes = storage::ensure_base_dir(&resolved_base_dir)
        .and_then(|_| storage::scan_notes(&resolved_base_dir, &config.archived_files))
        .unwrap_or_else(|e| {
            errors.push(e.to_string());
            unrelated_error = true;
            Vec::new()
        });
    let (themes, theme, omarchy_theme) =
        discover(&themes_dir, &config, &omarchy_paths, None, &mut errors);
    let (theme_colors, kit, markdown_style) = themes::build_theme(&theme, omarchy_theme.as_ref());
    let mut state = AppState {
        config_path,
        themes_dir,
        config,
        resolved_base_dir,
        notes,
        tabs: Vec::new(),
        active_tab: None,
        filter: SidebarFilter::Active,
        themes,
        theme,
        omarchy_theme,
        omarchy_paths,
        theme_colors,
        kit,
        markdown_style,
        overlay: Overlay::None,
        status_message: None,
        images: rune::ImageCache::new(std::sync::Arc::new(|| {})),
        retained_images: std::sync::Mutex::new(std::collections::HashMap::new()),
        clock_secs: 0.0,
    };
    for id in std::mem::take(&mut state.config.open_tabs) {
        if state.notes.iter().any(|note| note.id == id) {
            let _ = state.load_tab(&id);
        }
    }
    let preferred = state
        .config
        .active_tab
        .take()
        .filter(|id| state.index(id).is_some());
    state.active_tab = None;
    let mut candidates = Vec::with_capacity(state.tabs.len());
    if let Some(pref) = preferred {
        candidates.push(pref);
    }
    for tab in &state.tabs {
        if candidates.first() != Some(&tab.id) {
            candidates.push(tab.id.clone());
        }
    }
    for id in candidates {
        match state.ensure_tab_loaded(&id) {
            Ok(()) => {
                state.active_tab = Some(id);
                break;
            }
            Err(err) => {
                if let Some(idx) = state.index(&id) {
                    state.tabs.remove(idx);
                }
                errors.push(err.to_string());
                unrelated_error = true;
            }
        }
    }
    state.sync_session();
    if unrelated_error {
        state.set_error(errors.join("; "));
    } else if !errors.is_empty() {
        state.set_theme_error(errors.join("; "));
    }
    state
}

pub fn setup(state: &mut AppState, waker: rune::Waker) {
    state.images = rune::ImageCache::new(waker);
    state
        .retained_images
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

pub fn poll(state: &mut AppState, clock_secs: f64, _tx: &mut rune::Tx) -> bool {
    state.clock_secs = clock_secs;
    let expired = state
        .status_message
        .as_ref()
        .and_then(|s| s.expires_at)
        .is_some_and(|t| clock_secs >= t);
    if expired {
        state.status_message = None;
    }
    match state.flush_matching(|tab| {
        tab.dirty_since
            .is_some_and(|since| clock_secs - since >= AUTOSAVE_DEBOUNCE_SECS)
    }) {
        Ok(saved) => expired || saved,
        Err(e) => {
            state.set_error(e.to_string());
            true
        }
    }
}

pub fn on_close_request(state: &mut AppState, _tx: &mut rune::Tx) -> rune::CloseResponse {
    match state.flush_all_dirty() {
        Ok(()) => rune::CloseResponse::Close,
        Err(err) => {
            state.set_error(format!("Unsaved changes could not be saved: {err}"));
            rune::CloseResponse::Defer
        }
    }
}

pub fn on_quit_request(state: &mut AppState, _tx: &mut rune::Tx) -> rune::QuitResponse {
    match state.flush_all_dirty() {
        Ok(()) => rune::QuitResponse::Quit,
        Err(err) => {
            state.set_error(format!("Unsaved changes could not be saved: {err}"));
            rune::QuitResponse::Defer
        }
    }
}

impl AppState {
    pub fn dispatch(&mut self, cmd: Command, tx: &mut rune::Tx) {
        let rename = matches!(cmd, Command::CommitRename);
        let folder = matches!(
            cmd,
            Command::ApplyBaseDir(_) | Command::ApplyBaseDirFromInput
        );
        if let Err(e) = self.execute(cmd, tx) {
            let message = e.to_string();
            match &mut self.overlay {
                Overlay::Rename(m) if rename => m.error = Some(message.clone()),
                Overlay::Settings(m) if folder => m.error = Some(message.clone()),
                _ => {}
            }
            self.set_error(message);
        }
    }

    fn execute(&mut self, cmd: Command, tx: &mut rune::Tx) -> StorageResult<()> {
        use Command::*;
        match cmd {
            ToggleSidebar => {
                self.config.sidebar_collapsed ^= true;
                self.persist()?;
            }
            SetSidebarFilter(f) => self.filter = f,
            OpenNote(id) => {
                self.load_tab(&id)?;
                self.select(id)?;
            }
            NewNote => {
                let reserved: Vec<NoteId> = self.tabs.iter().map(|tab| tab.id.clone()).collect();
                let id = storage::next_untitled_id(&self.resolved_base_dir, &reserved)?;
                self.config.archived_files.remove(&self.key(&id));
                self.tabs
                    .push(TabState::draft(id.clone(), self.config.default_mode));
                self.filter = SidebarFilter::Active;
                self.select(id)?;
            }
            SelectTab(id) => self.select(id)?,
            SelectTabIndex(idx) => {
                let tab = if idx == usize::MAX {
                    self.tabs.last()
                } else {
                    self.tabs.get(idx)
                };
                if let Some(tab) = tab {
                    self.select(tab.id.clone())?;
                }
            }
            NextTab | PrevTab => {
                if let Some(i) = self.active_tab.as_deref().and_then(|id| self.index(id)) {
                    let n = self.tabs.len();
                    let next = if cmd == NextTab {
                        (i + 1) % n
                    } else {
                        (i + n - 1) % n
                    };
                    self.select(self.tabs[next].id.clone())?;
                }
            }
            CloseTab(id) => self.close(&id)?,
            CloseActiveTab => {
                if let Some(id) = self.active_tab.clone() {
                    self.close(&id)?;
                }
            }
            SetMode(_) | CycleMode => {
                if let Some(tab) = self.active_tab_mut() {
                    let mode = if let SetMode(mode) = cmd {
                        mode
                    } else {
                        tab.mode.next()
                    };
                    if tab.archived && mode != ViewMode::Read {
                        self.info("Restore archived note to edit");
                    } else {
                        tab.mode = mode;
                    }
                }
            }
            ArchiveNote(id) => self.set_archived(&id, true)?,
            RestoreNote(id) => self.set_archived(&id, false)?,
            ToggleArchiveActive => {
                if let Some(tab) = self.active_tab_ref() {
                    self.set_archived(&tab.id.clone(), !tab.archived)?;
                }
            }
            StartRename(id) => self.start_rename(id),
            StartRenameActive => {
                if let Some(id) = self.active_tab.clone() {
                    self.start_rename(id);
                }
            }
            CommitRename => self.commit_rename()?,
            CancelOverlay => self.overlay = Overlay::None,
            SaveActiveNow => {
                if let Some(id) = self.active_tab.clone() {
                    self.save_tab_by_id(&id)?;
                    self.info("Saved");
                }
            }
            MarkActiveEdited => {
                let now = self.clock_secs;
                if let Some(tab) = self.active_tab_mut().filter(|t| !t.archived) {
                    tab.revision += 1;
                    tab.dirty_since = Some(now);
                }
            }
            ToggleTaskCheckbox {
                marker_offset,
                checked,
            } => {
                let now = self.clock_secs;
                let Some(tab) = self.active_tab_mut() else {
                    return Ok(());
                };
                if tab.archived {
                    self.info("Restore archived note to edit");
                    return Ok(());
                }
                if crate::markdown::toggle_task_checkbox(&mut tab.edit.text, marker_offset, checked)
                {
                    tab.edit.sync_invariants();
                    tab.revision += 1;
                    tab.dirty_since = Some(now);
                }
            }
            OpenLink(url) => {
                if url.starts_with("https://") || url.starts_with("http://") {
                    match std::process::Command::new("xdg-open").arg(&url).spawn() {
                        Ok(mut child) => {
                            std::thread::spawn(move || {
                                let _ = child.wait();
                            });
                        }
                        Err(err) => self.set_error(format!("Could not open link: {err}")),
                    }
                } else {
                    self.info(format!("Unsupported link: {url}"));
                }
            }
            PasteImage { png } => {
                if self.paste_target().is_none() {
                    return Ok(());
                }
                let rel = storage::save_pasted_image(&self.resolved_base_dir, &png)?;
                let dest = storage::format_markdown_destination(&rel);
                if self.insert_markdown_at_caret(&format!("![]({dest})")) {
                    self.info("Pasted image");
                }
            }
            PasteFiles(paths) => {
                if paths.is_empty() || self.paste_target().is_none() {
                    return Ok(());
                }
                let mut snippets = Vec::new();
                let mut first_err = None;
                for path in paths {
                    match storage::import_attachment_file(&self.resolved_base_dir, &path) {
                        Ok((rel, is_image)) => {
                            let dest = storage::format_markdown_destination(&rel);
                            let path = Path::new(&rel);
                            let label = if is_image {
                                path.file_stem()
                            } else {
                                path.file_name()
                            };
                            let label = label
                                .unwrap_or_default()
                                .to_string_lossy()
                                .replace('[', "\\[")
                                .replace(']', "\\]");
                            let prefix = if is_image { "!" } else { "" };
                            snippets.push(format!("{prefix}[{label}]({dest})"));
                        }
                        Err(err) => {
                            first_err.get_or_insert(err);
                        }
                    }
                }
                let count = snippets.len();
                if count == 0 {
                    return first_err.map_or(Ok(()), Err);
                }
                if self.insert_markdown_at_caret(&snippets.join("\n")) {
                    match first_err {
                        Some(err) => self.set_error(err.to_string()),
                        None if count == 1 => self.info("Attached 1 file"),
                        None => self.info(format!("Attached {count} files")),
                    }
                }
            }
            ToggleSettings if matches!(self.overlay, Overlay::Settings(_)) => {
                self.overlay = Overlay::None
            }
            ToggleSettings | OpenSettings => {
                self.overlay = Overlay::Settings(SettingsModal {
                    folder_input: TextEdit::new(
                        self.config.base_dir.to_string_lossy().into_owned(),
                    ),
                    error: None,
                })
            }
            SelectTheme(id) => {
                let has_omarchy_dropin = self.omarchy_theme.is_none()
                    && self.themes.iter().any(|theme| theme.id == OMARCHY_THEME_ID);
                let select_dropin = id != OMARCHY_THEME_ID || has_omarchy_dropin;
                if select_dropin {
                    if let Some(theme) = self.themes.iter().find(|t| t.id == id).cloned() {
                        self.theme = theme;
                        self.config.follow_omarchy = Some(false);
                        self.config.theme = id;
                        self.clear_theme_error();
                        self.refresh_palette();
                        self.persist()?;
                    } else {
                        self.set_theme_error(format!("Theme {id} not found"));
                    }
                } else {
                    let mut config = self.config.clone();
                    config.theme = OMARCHY_THEME_ID.to_owned();
                    config.follow_omarchy = Some(true);
                    let mut errors = Vec::new();
                    let (themes, theme, omarchy_theme) = discover(
                        &self.themes_dir,
                        &config,
                        &self.omarchy_paths,
                        self.omarchy_theme.as_ref(),
                        &mut errors,
                    );
                    if let Some(omarchy_theme) = omarchy_theme {
                        self.themes = themes;
                        self.theme = theme;
                        self.omarchy_theme = Some(omarchy_theme);
                        self.config.follow_omarchy = Some(true);
                        self.config.theme = OMARCHY_THEME_ID.to_owned();
                        self.refresh_palette();
                        if !errors.is_empty() {
                            self.set_theme_error(errors.join("; "));
                        } else {
                            self.clear_theme_error();
                        }
                        self.persist()?;
                    } else {
                        let message = if errors.is_empty() {
                            "Omarchy theme not found".to_owned()
                        } else {
                            errors.join("; ")
                        };
                        self.set_theme_error(message);
                    }
                }
            }
            SetDefaultMode(mode) => {
                self.config.default_mode = mode;
                self.persist()?;
            }
            ApplyBaseDir(path) => self.apply_folder(path)?,
            ApplyBaseDirFromInput => {
                if let Overlay::Settings(m) = &self.overlay {
                    self.apply_folder(PathBuf::from(m.folder_input.text.trim()))?;
                }
            }
            PickBaseDirNative => tx.open_folder(
                rune::FileDialogOptions::default(),
                |s: &mut AppState, result, tx| match result {
                    Ok(Some(path)) => s.dispatch(ApplyBaseDir(path), tx),
                    Ok(None) => {}
                    Err(err) => s.set_error(format!("Folder dialog unavailable: {err}")),
                },
            ),
            ReloadNotes => self.reload()?,
            ReloadThemes => self.reload_themes(),
            DismissStatus => self.status_message = None,
        }
        Ok(())
    }

    fn set_error(&mut self, text: String) {
        self.status_message = Some(StatusMessage {
            kind: StatusKind::Error,
            text,
            expires_at: None,
        });
    }

    fn set_theme_error(&mut self, text: String) {
        self.status_message = Some(StatusMessage {
            kind: StatusKind::ThemeError,
            text,
            expires_at: None,
        });
    }

    fn clear_theme_error(&mut self) {
        if self
            .status_message
            .as_ref()
            .is_some_and(|message| message.kind == StatusKind::ThemeError)
        {
            self.status_message = None;
        }
    }

    pub fn resolve_image_with_path(&self, src: &str) -> Option<(PathBuf, rune::Image)> {
        let path = storage::resolve_media_path(&self.resolved_base_dir, src)?;
        if let Some(existing) = self
            .retained_images
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&path)
            .cloned()
        {
            return Some((path, existing));
        }
        let img = self.images.file(&path, 640.0, 2.0);
        let mut retained = self
            .retained_images
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let entry = retained.entry(path.clone()).or_insert(img).clone();
        Some((path, entry))
    }

    pub fn resolve_image(&self, src: &str) -> Option<rune::Image> {
        self.resolve_image_with_path(src).map(|(_, img)| img)
    }

    /// Drop every retained handle whose file is not in `keep`, releasing the decoder's buffer.
    pub fn retain_only_images(&self, keep: &std::collections::HashSet<PathBuf>) {
        self.retained_images
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|path, _| keep.contains(path));
    }

    pub fn clear_retained_images(&self) {
        self.retained_images
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn paste_target(&mut self) -> Option<&mut TabState> {
        match self.active_tab_ref() {
            None => self.info("Open a note first"),
            Some(tab) if tab.archived => self.info("Restore archived note to edit"),
            Some(_) => return self.active_tab_mut(),
        }
        None
    }

    fn insert_markdown_at_caret(&mut self, snippet: &str) -> bool {
        let now = self.clock_secs;
        let Some(tab) = self.paste_target() else {
            return false;
        };
        let (start, end) = tab.edit.range();
        let text = &mut tab.edit.text;
        let start = text.floor_char_boundary(start);
        let end = text.floor_char_boundary(end);
        text.replace_range(start..end, snippet);
        let pos = start + snippet.len();
        tab.edit.set_selection(pos, pos);
        tab.edit.sync_invariants();
        tab.revision += 1;
        tab.dirty_since = Some(now);
        true
    }

    fn info(&mut self, text: impl Into<String>) {
        self.status_message = Some(StatusMessage {
            kind: StatusKind::Info,
            text: text.into(),
            expires_at: Some(self.clock_secs + 3.0),
        });
    }

    fn sync_session(&mut self) {
        self.config.open_tabs = self
            .tabs
            .iter()
            .filter(|tab| tab.persists_in_session())
            .map(|tab| tab.id.clone())
            .collect();
        self.config.active_tab = self.active_tab.as_ref().and_then(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == *id && tab.persists_in_session())
                .map(|_| id.clone())
        });
    }

    fn persist(&mut self) -> StorageResult<()> {
        self.sync_session();
        storage::save_config(&self.config_path, &self.config)
    }

    fn rescan(&mut self) -> StorageResult<()> {
        self.notes = storage::scan_notes(&self.resolved_base_dir, &self.config.archived_files)?;
        Ok(())
    }

    fn key(&self, id: &str) -> PathBuf {
        storage::normalize_note_path(&self.resolved_base_dir, id)
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn load_tab(&mut self, id: &str) -> StorageResult<()> {
        if self.index(id).is_none() {
            let disk = storage::stat_note(&self.resolved_base_dir, id)?;
            let archived = self.config.archived_files.contains(&self.key(id));
            self.tabs.push(TabState::unloaded(
                id.into(),
                self.config.default_mode,
                disk,
                archived,
            ));
        }
        Ok(())
    }

    /// Read `id`'s bytes into its tab if they were released while it was inactive.
    fn ensure_tab_loaded(&mut self, id: &str) -> StorageResult<()> {
        let Some(i) = self.index(id) else {
            return Ok(());
        };
        if self.tabs[i].is_loaded() {
            return Ok(());
        }
        let (text, disk) = storage::load_note(&self.resolved_base_dir, id)?;
        let tab = &mut self.tabs[i];
        tab.edit = TextEdit::new(text);
        tab.backing = TabBacking::Loaded(disk);
        Ok(())
    }

    fn select(&mut self, id: NoteId) -> StorageResult<()> {
        if self.index(&id).is_none() {
            return Ok(());
        }
        // Read the new tab first so a failure leaves the current one untouched.
        self.ensure_tab_loaded(&id)?;
        if let Some(prev_id) = self.active_tab.clone()
            && prev_id != id
            && let Some(prev) = self.tabs.iter_mut().find(|t| t.id == prev_id)
            && !prev.is_dirty()
            && (!prev.edit.has_history() || prev.edit.text.len() > 8192)
        {
            prev.unload();
        }
        self.active_tab = Some(id);
        self.persist()
    }

    fn close(&mut self, id: &str) -> StorageResult<()> {
        if let Some(i) = self.index(id) {
            self.remove_tab(i)?;
            self.persist()?;
        }
        Ok(())
    }

    fn remove_tab(&mut self, i: usize) -> StorageResult<()> {
        let id = self.tabs[i].id.clone();
        self.save_tab_by_id(&id)?;
        self.tabs.remove(i);
        if self.active_tab.as_ref() == Some(&id) {
            self.active_tab = None;
            let mut next_idx = i;
            while !self.tabs.is_empty() {
                let idx = next_idx.min(self.tabs.len() - 1);
                let next_id = self.tabs[idx].id.clone();
                match self.ensure_tab_loaded(&next_id) {
                    Ok(()) => {
                        self.active_tab = Some(next_id);
                        break;
                    }
                    Err(err) => {
                        self.tabs.remove(idx);
                        self.set_error(err.to_string());
                        next_idx = idx;
                    }
                }
            }
        }
        if self.active_tab.is_none() {
            self.clear_retained_images();
        }
        Ok(())
    }

    fn set_archived(&mut self, id: &str, archived: bool) -> StorageResult<()> {
        let key = self.key(id);
        let action = if archived {
            let archived_note = if let Some(i) = self.index(id) {
                self.save_tab_by_id(id)?;
                let keep = self.tabs[i].persists_in_session();
                self.remove_tab(i)?;
                keep
            } else {
                self.notes.iter().any(|note| note.id == id)
            };
            if archived_note {
                self.config.archived_files.insert(key);
                "Archived"
            } else {
                "Discarded blank draft"
            }
        } else {
            self.config.archived_files.remove(&key);
            if let Some(i) = self.index(id) {
                self.tabs[i].archived = false;
                self.tabs[i].mode = self.config.default_mode;
            }
            "Restored"
        };
        self.persist()?;
        self.rescan()?;
        self.info(format!("{action} {}", strip_md_extension(id)));
        Ok(())
    }

    fn start_rename(&mut self, target: NoteId) {
        let stem = strip_md_extension(&target);
        let mut input = TextEdit::new(stem.to_owned());
        input.set_selection(0, stem.len());
        self.overlay = Overlay::Rename(RenameModal {
            target,
            input,
            error: None,
        });
    }

    fn commit_rename(&mut self) -> StorageResult<()> {
        let Overlay::Rename(m) = &self.overlay else {
            return Ok(());
        };
        let (target, name) = (m.target.clone(), m.input.text.clone());
        self.save_tab_by_id(&target)?;
        let id = storage::validate_note_name(&name)?;
        if id != target && self.tabs.iter().any(|tab| tab.id == id) {
            return Err(storage::StorageError::AlreadyExists(id));
        }
        let (id, old, new) = if self
            .tabs
            .iter()
            .any(|tab| tab.id == target && tab.is_draft())
        {
            if id != target && std::fs::symlink_metadata(self.resolved_base_dir.join(&id)).is_ok() {
                return Err(storage::StorageError::AlreadyExists(id));
            }
            let new = self.key(&id);
            (id, self.key(&target), new)
        } else {
            storage::rename_note(&self.resolved_base_dir, &target, &name)?
        };
        if let Some(i) = self.index(&target) {
            self.tabs[i].id = id.clone();
        }
        if self.active_tab.as_ref() == Some(&target) {
            self.active_tab = Some(id);
        }
        if self.config.archived_files.remove(&old) {
            self.config.archived_files.insert(new);
        }
        self.overlay = Overlay::None;
        self.persist()?;
        self.rescan()
    }

    fn apply_folder(&mut self, path: PathBuf) -> StorageResult<()> {
        self.flush_matching(|_| true)?;
        let dir = storage::expand_tilde(&path);
        storage::ensure_base_dir(&dir)?;
        let notes = storage::scan_notes(&dir, &self.config.archived_files)?;
        self.config.base_dir = path;
        self.resolved_base_dir = dir;
        self.notes = notes;
        self.tabs.clear();
        self.active_tab = None;
        self.clear_retained_images();
        self.overlay = Overlay::None;
        self.persist()
    }

    fn refresh_palette(&mut self) {
        let (theme_colors, kit, markdown_style) = {
            let omarchy = self
                .omarchy_theme
                .as_ref()
                .filter(|omarchy| omarchy.definition.id == self.theme.id);
            themes::build_theme(&self.theme, omarchy)
        };
        self.theme_colors = theme_colors;
        self.kit = kit;
        self.markdown_style = markdown_style;
    }

    fn reload(&mut self) -> StorageResult<()> {
        self.reload_themes();
        self.rescan()?;
        if let Some(i) = self.active_tab.as_deref().and_then(|id| self.index(id)) {
            let tab = &mut self.tabs[i];
            if !tab.is_dirty()
                && let TabBacking::Loaded(_) = tab.backing
            {
                let (text, disk) = storage::load_note(&self.resolved_base_dir, &tab.id)?;
                if text != tab.edit.text {
                    tab.edit = TextEdit::new(text);
                    tab.revision += 1;
                    tab.saved_revision = tab.revision;
                }
                tab.backing = TabBacking::Loaded(disk);
            }
        }
        Ok(())
    }

    fn reload_themes(&mut self) {
        let mut errors = Vec::new();
        let (themes, theme, omarchy_theme) = discover(
            &self.themes_dir,
            &self.config,
            &self.omarchy_paths,
            self.omarchy_theme.as_ref(),
            &mut errors,
        );
        self.themes = themes;
        self.theme = theme;
        self.omarchy_theme = omarchy_theme;
        self.refresh_palette();
        if !errors.is_empty() {
            self.set_theme_error(errors.join("; "));
        } else {
            self.clear_theme_error();
        }
    }

    fn flush_matching(&mut self, include: impl Fn(&TabState) -> bool) -> StorageResult<bool> {
        let base_dir = self.resolved_base_dir.clone();
        let mut saved = false;
        let mut session_changed = false;
        let mut error = None;
        for tab in &mut self.tabs {
            if !tab.is_dirty() || !include(tab) {
                continue;
            }
            tab.dirty_since = None;
            let id = tab.id.clone();
            let blank = tab.is_blank();
            let outcome = match tab.backing {
                TabBacking::Draft => {
                    if blank {
                        Ok((false, false))
                    } else {
                        let text = tab.edit.text.clone();
                        storage::create_note_exclusive(&base_dir, &id, &text).map(|stamp| {
                            tab.backing = TabBacking::Loaded(stamp);
                            (true, true)
                        })
                    }
                }
                TabBacking::Loaded(stamp) => {
                    if blank {
                        storage::delete_note(&base_dir, &id, stamp).map(|()| {
                            tab.backing = TabBacking::Draft;
                            (true, true)
                        })
                    } else {
                        let text = tab.edit.text.clone();
                        storage::save_note(&base_dir, &id, &text, Some(stamp)).map(|stamp| {
                            tab.backing = TabBacking::Loaded(stamp);
                            (true, false)
                        })
                    }
                }
                TabBacking::Unloaded(_) => Ok((false, false)),
            };
            match outcome {
                Ok((wrote, changed_session)) => {
                    tab.saved_revision = tab.revision;
                    saved |= wrote;
                    session_changed |= changed_session;
                }
                Err(e) => {
                    error.get_or_insert(e);
                }
            }
        }
        if session_changed {
            self.persist()?;
        }
        if saved {
            self.rescan()?;
        }
        match error {
            Some(e) => Err(e),
            None => Ok(saved),
        }
    }

    fn save_tab_by_id(&mut self, id: &str) -> StorageResult<()> {
        self.flush_matching(|tab| tab.id == id).map(|_| ())
    }

    pub fn flush_all_dirty(&mut self) -> Result<(), String> {
        self.flush_matching(|_| true)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn active_omarchy(&self) -> Option<&themes::OmarchyTheme> {
        self.omarchy_theme
            .as_ref()
            .filter(|omarchy| omarchy.definition.id == self.theme.id)
    }

    pub fn active_omarchy_style(&self) -> Option<&themes::OmarchyStyle> {
        self.active_omarchy().map(|omarchy| &omarchy.style)
    }

    pub fn active_tab_ref(&self) -> Option<&TabState> {
        let id = self.active_tab.as_deref()?;
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut TabState> {
        let id = self.active_tab.as_deref()?;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn active_edit_mut(&mut self) -> Option<&mut rune::TextEdit> {
        self.active_tab_mut().map(|t| &mut t.edit)
    }

    pub fn rename_input_mut(&mut self) -> Option<&mut rune::TextEdit> {
        match &mut self.overlay {
            Overlay::Rename(modal) => Some(&mut modal.input),
            _ => None,
        }
    }

    pub fn settings_folder_input_mut(&mut self) -> Option<&mut rune::TextEdit> {
        match &mut self.overlay {
            Overlay::Settings(modal) => Some(&mut modal.folder_input),
            _ => None,
        }
    }

    pub fn visible_notes(&self) -> Vec<&NoteEntry> {
        self.notes
            .iter()
            .filter(|n| n.archived == (self.filter == SidebarFilter::Archived))
            .collect()
    }
}
