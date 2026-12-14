use std::{
    collections::{BTreeSet, HashMap},
    ops::RangeInclusive,
    path::PathBuf,
    sync::Mutex,
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

pub type NoteId = String;
pub type Rgb = [u8; 3];

pub const DEFAULT_BASE_DIR: &str = "~/Documents/Marklight";
pub const DEFAULT_THEME_ID: &str = "catppuccin-mocha";
pub const OMARCHY_THEME_ID: &str = "omarchy";
pub const AUTOSAVE_DEBOUNCE_SECS: f64 = 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    Raw,
    #[default]
    Preview,
    Read,
}

impl ViewMode {
    pub const ALL: [ViewMode; 3] = [ViewMode::Raw, ViewMode::Preview, ViewMode::Read];

    pub fn next(self) -> Self {
        match self {
            ViewMode::Raw => ViewMode::Preview,
            ViewMode::Preview => ViewMode::Read,
            ViewMode::Read => ViewMode::Raw,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Raw => "Raw",
            ViewMode::Preview => "Preview",
            ViewMode::Read => "Read",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SidebarFilter {
    #[default]
    Active,
    Archived,
}

fn default_base_dir() -> PathBuf {
    PathBuf::from(DEFAULT_BASE_DIR)
}

fn default_theme_id() -> String {
    DEFAULT_THEME_ID.to_string()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_base_dir")]
    pub base_dir: PathBuf,
    #[serde(default = "default_theme_id")]
    pub theme: String,
    /// `None` is a legacy config: follow Omarchy only when the theme is the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_omarchy: Option<bool>,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub default_mode: ViewMode,
    #[serde(default)]
    pub open_tabs: Vec<NoteId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab: Option<NoteId>,
    #[serde(default)]
    pub archived_files: BTreeSet<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            base_dir: default_base_dir(),
            theme: default_theme_id(),
            follow_omarchy: Some(true),
            sidebar_collapsed: false,
            default_mode: ViewMode::Preview,
            open_tabs: Vec::new(),
            active_tab: None,
            archived_files: BTreeSet::new(),
        }
    }
}

impl AppConfig {
    /// Whether the active desktop Omarchy theme should provide the palette.
    pub fn follows_omarchy(&self) -> bool {
        self.follow_omarchy
            .unwrap_or(self.theme == DEFAULT_THEME_ID)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEntry {
    pub id: NoteId,
    pub modified: SystemTime,
    pub archived: bool,
}

impl NoteEntry {
    pub fn display_title(&self) -> &str {
        strip_md_extension(&self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskStamp {
    pub modified: SystemTime,
    pub len: u64,
}

pub fn is_blank_content(content: &str) -> bool {
    content.trim().is_empty()
}

/// Whether a tab is backed by a file on disk, and whether its buffer is resident.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabBacking {
    /// Saved note whose bytes are loaded into `edit`.
    Loaded(DiskStamp),
    /// Saved note whose bytes remain on disk until the tab is selected.
    Unloaded(DiskStamp),
    /// Transient in-memory draft with no file on disk.
    Draft,
}

#[derive(Clone, Debug)]
pub struct TabState {
    pub id: NoteId,
    pub edit: rune::TextEdit,
    pub mode: ViewMode,
    pub revision: u64,
    pub saved_revision: u64,
    pub backing: TabBacking,
    pub dirty_since: Option<f64>,
    pub archived: bool,
}

impl TabState {
    pub fn new(
        id: NoteId,
        content: String,
        mode: ViewMode,
        disk: DiskStamp,
        archived: bool,
    ) -> Self {
        Self {
            id,
            edit: rune::TextEdit::new(content),
            mode: if archived { ViewMode::Read } else { mode },
            revision: 0,
            saved_revision: 0,
            backing: TabBacking::Loaded(disk),
            dirty_since: None,
            archived,
        }
    }

    /// A tab whose buffer is still on disk; [`AppState`] loads it when it becomes active.
    pub fn unloaded(id: NoteId, mode: ViewMode, disk: DiskStamp, archived: bool) -> Self {
        Self {
            id,
            edit: rune::TextEdit::new(String::new()),
            mode: if archived { ViewMode::Read } else { mode },
            revision: 0,
            saved_revision: 0,
            backing: TabBacking::Unloaded(disk),
            dirty_since: None,
            archived,
        }
    }

    /// A blank draft that exists only in memory until its first non-blank save.
    pub fn draft(id: NoteId, mode: ViewMode) -> Self {
        Self {
            id,
            edit: rune::TextEdit::new(String::new()),
            mode,
            revision: 0,
            saved_revision: 0,
            backing: TabBacking::Draft,
            dirty_since: None,
            archived: false,
        }
    }

    /// Release the buffer, keeping the note's identity, mode and disk fingerprint.
    pub fn unload(&mut self) {
        if let TabBacking::Loaded(stamp) = self.backing
            && !self.is_blank()
        {
            self.edit = rune::TextEdit::new(String::new());
            self.backing = TabBacking::Unloaded(stamp);
        }
    }

    pub fn is_loaded(&self) -> bool {
        !matches!(self.backing, TabBacking::Unloaded(_))
    }

    pub fn is_draft(&self) -> bool {
        matches!(self.backing, TabBacking::Draft)
    }

    pub fn disk_stamp(&self) -> Option<DiskStamp> {
        match self.backing {
            TabBacking::Loaded(stamp) | TabBacking::Unloaded(stamp) => Some(stamp),
            TabBacking::Draft => None,
        }
    }

    /// A loaded buffer whose text has no non-whitespace content.
    pub fn is_blank(&self) -> bool {
        self.is_loaded() && is_blank_content(&self.edit.text)
    }

    /// Blank buffers and file-less drafts are absent from the persisted session.
    pub fn persists_in_session(&self) -> bool {
        self.disk_stamp().is_some() && !self.is_blank()
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    pub fn display_title(&self) -> &str {
        strip_md_extension(&self.id)
    }

    pub fn active_lines(&self) -> RangeInclusive<usize> {
        let (start, end) = self.edit.range();
        let start_line = self.edit.line_of_byte(start);
        let end_line = self.edit.line_of_byte(end);
        if start_line <= end_line {
            start_line..=end_line
        } else {
            end_line..=start_line
        }
    }
}

pub fn strip_md_extension(name: &str) -> &str {
    if name.len() > 3 && name[name.len() - 3..].eq_ignore_ascii_case(".md") {
        &name[..name.len() - 3]
    } else {
        name
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeDefinition {
    pub id: String,
    pub name: String,
    pub author: String,
    pub palette: [Rgb; 16],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThemeColors {
    pub is_dark: bool,
    pub editor_bg: Rgb,
    pub sidebar_bg: Rgb,
    pub tab_bar_bg: Rgb,
    pub active_tab_bg: Rgb,
    pub hover_bg: Rgb,
    pub selection_bg: Rgb,
    pub border: Rgb,
    pub border_strong: Rgb,
    pub text_muted: Rgb,
    pub text_primary: Rgb,
    pub text_strong: Rgb,
    pub text_high: Rgb,
    pub danger: Rgb,
    pub list_marker: Rgb,
    pub heading: Rgb,
    pub code_fg: Rgb,
    pub code_bg: Rgb,
    pub quote_rule: Rgb,
    pub accent: Rgb,
    pub italic_accent: Rgb,
    pub archived_badge: Rgb,
    pub strike: Rgb,
}

#[derive(Clone, Debug)]
pub struct RenameModal {
    pub target: NoteId,
    pub input: rune::TextEdit,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SettingsModal {
    pub folder_input: rune::TextEdit,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub enum Overlay {
    #[default]
    None,
    Settings(SettingsModal),
    Rename(RenameModal),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Error,
    ThemeError,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatusMessage {
    pub kind: StatusKind,
    pub text: String,
    pub expires_at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    ToggleSidebar,
    SetSidebarFilter(SidebarFilter),
    OpenNote(NoteId),
    NewNote,
    SelectTab(NoteId),
    SelectTabIndex(usize),
    NextTab,
    PrevTab,
    CloseTab(NoteId),
    CloseActiveTab,
    SetMode(ViewMode),
    CycleMode,
    ArchiveNote(NoteId),
    RestoreNote(NoteId),
    ToggleArchiveActive,
    StartRename(NoteId),
    StartRenameActive,
    CommitRename,
    CancelOverlay,
    SaveActiveNow,
    MarkActiveEdited,
    ToggleTaskCheckbox { marker_offset: usize, checked: bool },
    OpenLink(String),
    PasteImage { png: Vec<u8> },
    PasteFiles(Vec<PathBuf>),
    OpenSettings,
    ToggleSettings,
    SelectTheme(String),
    SetDefaultMode(ViewMode),
    ApplyBaseDir(PathBuf),
    ApplyBaseDirFromInput,
    PickBaseDirNative,
    ReloadNotes,
    ReloadThemes,
    DismissStatus,
}

pub struct AppState {
    pub config_path: PathBuf,
    pub themes_dir: PathBuf,
    pub config: AppConfig,
    pub resolved_base_dir: PathBuf,
    pub notes: Vec<NoteEntry>,
    pub tabs: Vec<TabState>,
    pub active_tab: Option<NoteId>,
    pub filter: SidebarFilter,
    pub themes: Vec<ThemeDefinition>,
    pub theme: ThemeDefinition,
    pub omarchy_theme: Option<crate::themes::OmarchyTheme>,
    pub omarchy_paths: crate::themes::OmarchyPaths,
    pub theme_colors: ThemeColors,
    pub kit: rune_kit::Kit,
    pub markdown_style: rune_kit::MarkdownStyle,
    pub overlay: Overlay,
    pub status_message: Option<StatusMessage>,
    pub images: rune::ImageCache,
    pub retained_images: Mutex<HashMap<PathBuf, rune::Image>>,
    pub clock_secs: f64,
}
