//! Read-only Omarchy theme adapter: modern `$XDG_STATE_HOME/omarchy/current/theme`
//! with `.lua`/`shell.toml`, falling back to classic
//! `$XDG_CONFIG_HOME/omarchy/current/theme` with `.conf` files. No code is executed.

use crate::domain::{OMARCHY_THEME_ID, Rgb, ThemeDefinition};
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
};

const DEFAULT_NORMAL_BORDER_ALPHA: f32 = 0.4;
const DEFAULT_HOVER_FILL_ALPHA: f32 = 0.08;
const DEFAULT_SELECTED_FILL_ALPHA: f32 = 0.18;
const DEFAULT_CONTROL_BORDER_WIDTH: f32 = 1.0;
const DEFAULT_POPUP_BORDER_WIDTH: f32 = 2.0;
const MAX_CONF_EXPANSION_BYTES: usize = 512;
const MAX_CONF_EXPANSION_PASSES: usize = 4;

/// Filesystem roots used by the Omarchy adapter (injectable for isolated tests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OmarchyPaths {
    pub config_home: PathBuf,
    pub state_home: PathBuf,
    pub install_root: PathBuf,
}

impl OmarchyPaths {
    pub fn new(
        config_home: impl Into<PathBuf>,
        state_home: impl Into<PathBuf>,
        install_root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            config_home: config_home.into(),
            state_home: state_home.into(),
            install_root: install_root.into(),
        }
    }

    pub fn from_env() -> Self {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from("~"));
        Self {
            config_home: xdg_dir("XDG_CONFIG_HOME", &home, ".config"),
            state_home: xdg_dir("XDG_STATE_HOME", &home, ".local/state"),
            install_root: env::var_os("OMARCHY_PATH")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    let local = xdg_dir("XDG_DATA_HOME", &home, ".local/share").join("omarchy");
                    if local.is_dir() {
                        local
                    } else {
                        PathBuf::from("/usr/share/omarchy")
                    }
                }),
        }
    }

    pub fn current_theme_dir(&self) -> PathBuf {
        self.state_home.join("omarchy/current/theme")
    }

    pub fn classic_theme_dir(&self) -> PathBuf {
        self.config_home.join("omarchy/current/theme")
    }
}

fn xdg_dir(var: &str, home: &Path, fallback: &str) -> PathBuf {
    env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(fallback))
}

/// Geometry and border tokens derived from Omarchy's shell and Hyprland config.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OmarchyStyle {
    /// Hyprland `decoration.rounding` in logical pixels (default 0).
    pub rounding: f32,
    /// Hyprland `general.border_size` in logical pixels (default 2).
    pub window_border_width: f32,
    /// Omarchy shell `[controls] normal-border-width` (default 1).
    pub border_width: f32,
    /// Omarchy shell `[popups] border-width` (default 2).
    pub popup_border_width: f32,
    /// First colour of the active border (falls back to `accent`).
    pub active_border: Option<Rgb>,
}

impl Default for OmarchyStyle {
    fn default() -> Self {
        Self {
            rounding: 0.0,
            window_border_width: 2.0,
            border_width: DEFAULT_CONTROL_BORDER_WIDTH,
            popup_border_width: DEFAULT_POPUP_BORDER_WIDTH,
            active_border: None,
        }
    }
}

/// The active Omarchy theme after parsing its palette and optional style files.
#[derive(Clone, Debug)]
pub struct OmarchyTheme {
    pub definition: ThemeDefinition,
    pub style: OmarchyStyle,
    pub(super) border: Rgb,
    pub(super) border_strong: Rgb,
    pub(super) hover_bg: Rgb,
    pub(super) active_tab_bg: Rgb,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Quattro,
    Classic,
}

struct ThemeSource {
    dir: PathBuf,
    name_path: PathBuf,
    layout: Layout,
    colors: String,
}

/// Detect and parse the active Omarchy theme.
/// `Ok(None)` means no staged theme layout exists; `Err` reports an unreadable
/// or invalid staged theme.
pub fn discover_omarchy(paths: &OmarchyPaths) -> Result<Option<OmarchyTheme>, String> {
    let Some(source) = find_source(paths)? else {
        return Ok(None);
    };
    build_theme(paths, &source)
        .map(Some)
        .map_err(|error| format!("{}: {error}", source.dir.join("colors.toml").display()))
}

fn read_colors(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn read_name(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
}

fn find_source(paths: &OmarchyPaths) -> Result<Option<ThemeSource>, String> {
    let modern_dir = paths.current_theme_dir();
    let modern_name = paths.state_home.join("omarchy/current/theme.name");
    if let Some(source) = load_source(modern_dir, modern_name, Layout::Quattro)? {
        return Ok(Some(source));
    }
    let classic_current = paths.config_home.join("omarchy/current");
    let classic_dir = paths.classic_theme_dir();
    let classic_name = classic_current.join("theme.name");
    load_source(classic_dir, classic_name, Layout::Classic)
}

fn load_source(
    dir: PathBuf,
    name_path: PathBuf,
    layout: Layout,
) -> Result<Option<ThemeSource>, String> {
    Ok(
        read_colors(&dir.join("colors.toml"))?.map(|colors| ThemeSource {
            dir,
            name_path,
            layout,
            colors,
        }),
    )
}

fn build_theme(paths: &OmarchyPaths, source: &ThemeSource) -> Result<OmarchyTheme, String> {
    let table: toml::Table = toml::from_str(&source.colors).map_err(|e| e.to_string())?;
    let (mut palette, active_tab_background) = resolve_colors(&table)?;
    let active_border_color = gradient_key(&table, "active_border_color")?;
    let hypr_active = gradient_key(&table, "hyprland_active_border")?;
    let shell = read_shell_tokens(&source.dir.join("shell.toml"));
    let geometry = read_geometry(paths, &source.dir, source.layout);
    let (background, foreground, accent) = (palette[0], palette[5], palette[13]);
    let style = resolve_style(accent, &shell, active_border_color, hypr_active, &geometry);
    let border_strong = match shell.normal_border {
        Some(color) => mix(
            background,
            color,
            finite_or(shell.normal_border_alpha, DEFAULT_NORMAL_BORDER_ALPHA).clamp(0.0, 1.0),
        ),
        None => mix(background, foreground, DEFAULT_NORMAL_BORDER_ALPHA),
    };
    palette[3] = border_strong;
    // Omarchy's shell scales foreground over background at 4/8/12/18/40%;
    // 18% is the subtle divider and selected-surface step.
    let border = mix(background, foreground, 0.18);
    let hover_bg = mix(
        background,
        foreground,
        finite_or(shell.hover_fill_alpha, DEFAULT_HOVER_FILL_ALPHA).clamp(0.0, 1.0),
    );
    let active_tab_bg = active_tab_background.unwrap_or_else(|| {
        mix(
            background,
            foreground,
            finite_or(shell.selected_fill_alpha, DEFAULT_SELECTED_FILL_ALPHA).clamp(0.0, 1.0),
        )
    });
    let slug = read_name(&source.name_path).unwrap_or_else(|| "omarchy".to_owned());
    let name = if slug == "omarchy" {
        "Omarchy".to_owned()
    } else {
        format!("Omarchy · {}", title_case(&slug))
    };
    Ok(OmarchyTheme {
        definition: ThemeDefinition {
            id: OMARCHY_THEME_ID.to_owned(),
            name,
            author: "Omarchy".to_owned(),
            palette,
        },
        style,
        border,
        border_strong,
        hover_bg,
        active_tab_bg,
    })
}

fn title_case(slug: &str) -> String {
    slug.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn string_key<'a>(table: &'a toml::Table, key: &str) -> Result<Option<&'a str>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(toml::Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(format!("{key}: expected a string")),
    }
}

fn parsed_key<T>(
    table: &toml::Table,
    key: &str,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Result<Option<T>, String> {
    let Some(value) = string_key(table, key)? else {
        return Ok(None);
    };
    parse(value)
        .map(Some)
        .ok_or_else(|| format!("{key}: invalid color {value:?}"))
}

fn color_key(table: &toml::Table, key: &str) -> Result<Option<Rgb>, String> {
    parsed_key(table, key, parse_color)
}

fn color_alias(table: &toml::Table, keys: &[&str]) -> Result<Option<Rgb>, String> {
    for key in keys {
        if table.contains_key(*key) {
            return color_key(table, key);
        }
    }
    Ok(None)
}

fn gradient_key(table: &toml::Table, key: &str) -> Result<Option<Rgb>, String> {
    parsed_key(table, key, parse_gradient_first)
}

fn resolve_colors(table: &toml::Table) -> Result<([Rgb; 16], Option<Rgb>), String> {
    let background =
        color_alias(table, &["background", "bg", "color0"])?.ok_or("missing background")?;
    let foreground =
        color_alias(table, &["foreground", "fg", "color7"])?.ok_or("missing foreground")?;
    let blue = color_alias(table, &["blue", "color4"])?;
    let accent = match color_alias(table, &["accent"])? {
        Some(color) => color,
        None => blue.ok_or("missing accent")?,
    };
    let red = color_alias(table, &["red", "color1"])?.unwrap_or(foreground);
    let green = color_alias(table, &["green", "color2"])?.unwrap_or(foreground);
    let yellow = color_alias(table, &["yellow", "color3"])?.unwrap_or(foreground);
    let cyan = color_alias(table, &["cyan", "color6"])?.unwrap_or(foreground);
    let magenta = color_alias(table, &["magenta", "purple", "color5"])?.unwrap_or(foreground);
    let orange = color_alias(table, &["orange"])?.unwrap_or(yellow);
    let brown = color_alias(table, &["brown"])?.unwrap_or_else(|| mix(orange, [0; 3], 0.5));
    let dark_background = color_alias(table, &["dark_background", "dark_bg"])?
        .unwrap_or_else(|| mix(background, [0; 3], 0.25));
    let light_foreground =
        color_alias(table, &["light_foreground", "light_fg"])?.unwrap_or(foreground);
    let bright_foreground =
        color_alias(table, &["bright_foreground", "bright_fg", "color15"])?.unwrap_or(foreground);
    let muted = match color_alias(table, &["muted"])? {
        Some(color) => color,
        None => {
            color_alias(table, &["dark_foreground", "dark_fg", "color8"])?.unwrap_or(foreground)
        }
    };
    let selection = match color_alias(table, &["selection"])? {
        Some(color) => color,
        None => color_alias(table, &["selection_background", "color8"])?.unwrap_or(background),
    };
    Ok((
        [
            background,
            dark_background,
            selection,
            [0; 3],
            muted,
            foreground,
            light_foreground,
            bright_foreground,
            red,
            orange,
            yellow,
            green,
            cyan,
            accent,
            magenta,
            brown,
        ],
        color_key(table, "active_tab_background")?,
    ))
}

#[derive(Default)]
struct ShellTokens {
    normal_border: Option<Rgb>,
    normal_border_alpha: Option<f32>,
    border_width: Option<f32>,
    popup_border_width: Option<f32>,
    hover_fill_alpha: Option<f32>,
    selected_fill_alpha: Option<f32>,
    active_border: Option<Rgb>,
}

fn read_shell_tokens(path: &Path) -> ShellTokens {
    let mut tokens = ShellTokens::default();
    let Ok(text) = fs::read_to_string(path) else {
        return tokens;
    };
    let Ok(table) = toml::from_str::<toml::Table>(&text) else {
        return tokens;
    };
    if let Some(controls) = table.get("controls").and_then(toml::Value::as_table) {
        tokens.normal_border_alpha = controls.get("normal-border-alpha").and_then(number_value);
        tokens.border_width = controls.get("normal-border-width").and_then(number_value);
        tokens.hover_fill_alpha = controls
            .get("hover-cursor-fill-alpha")
            .and_then(number_value);
        tokens.selected_fill_alpha = controls.get("selected-fill-alpha").and_then(number_value);
        if let Some(value) = controls.get("normal-border").and_then(toml::Value::as_str) {
            tokens.normal_border = parse_gradient_first(value);
        }
    }
    if let Some(popups) = table.get("popups").and_then(toml::Value::as_table) {
        tokens.popup_border_width = popups.get("border-width").and_then(number_value);
    }
    if let Some(hyprland) = table.get("hyprland").and_then(toml::Value::as_table)
        && let Some(value) = hyprland.get("active-border").and_then(toml::Value::as_str)
    {
        tokens.active_border = parse_gradient_first(value);
    }
    tokens
}

fn number_value(value: &toml::Value) -> Option<f32> {
    let number = match value {
        toml::Value::Integer(value) => *value as f32,
        toml::Value::Float(value) => *value as f32,
        toml::Value::String(value) => value
            .split(|c: char| c.is_whitespace() || c == ',')
            .find(|part| !part.is_empty())?
            .trim_end_matches("px")
            .parse::<f32>()
            .ok()?,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

fn finite_or(value: Option<f32>, default: f32) -> f32 {
    value.filter(|value| value.is_finite()).unwrap_or(default)
}

#[derive(Default)]
struct HyprGeometry {
    rounding: Option<f32>,
    border_size: Option<f32>,
    active_border: Option<Rgb>,
}

fn read_geometry(paths: &OmarchyPaths, theme_dir: &Path, layout: Layout) -> HyprGeometry {
    let extension = match layout {
        Layout::Quattro => "lua",
        Layout::Classic => "conf",
    };
    let mut geometry = HyprGeometry::default();
    for path in [
        paths
            .install_root
            .join(format!("default/hypr/looknfeel.{extension}")),
        theme_dir.join(format!("hyprland.{extension}")),
        paths
            .config_home
            .join(format!("hypr/looknfeel.{extension}")),
    ] {
        apply_hypr_file(&path, layout, &mut geometry);
    }
    let toggles = paths.state_home.join("omarchy/toggles/hypr");
    if let Ok(entries) = fs::read_dir(&toggles) {
        let mut files: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some(extension))
            .collect();
        files.sort();
        for file in files {
            apply_hypr_file(&file, layout, &mut geometry);
        }
    }
    geometry
}

fn apply_hypr_file(path: &Path, layout: Layout, geometry: &mut HyprGeometry) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let separators = match layout {
        Layout::Quattro => ['{', '}', ','],
        Layout::Classic => ['{', '}', ';'],
    };
    let mut vars = BTreeMap::new();
    for line in text.lines() {
        let line = match layout {
            Layout::Quattro => line.split("--").next().unwrap_or(""),
            Layout::Classic => line.split('#').next().unwrap_or(""),
        };
        for statement in line.split(separators) {
            let Some((key, value)) = statement.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match layout {
                Layout::Classic => {
                    if let Some(name) = key.strip_prefix('$') {
                        let name = name.trim();
                        if !name.is_empty() {
                            let value = conf_expand(value, &vars);
                            vars.insert(name.to_owned(), value);
                        }
                        continue;
                    }
                }
                Layout::Quattro => {
                    if let Some(name) = key.strip_prefix("local ") {
                        let name = name.trim();
                        if !name.is_empty()
                            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        {
                            vars.insert(
                                name.to_owned(),
                                value.trim_matches(['"', '\'']).to_owned(),
                            );
                        }
                        continue;
                    }
                }
            }
            let value = match layout {
                Layout::Classic => conf_expand(value, &vars),
                Layout::Quattro => lua_expand(value, &vars),
            };
            match key {
                "rounding" => geometry.rounding = parse_finite_number(&value).or(geometry.rounding),
                "border_size" => {
                    geometry.border_size = parse_finite_number(&value).or(geometry.border_size)
                }
                "col.active_border" if layout == Layout::Classic => {
                    geometry.active_border =
                        parse_gradient_first(&value).or(geometry.active_border);
                }
                "active_border" if layout == Layout::Quattro => {
                    geometry.active_border =
                        parse_gradient_first(&value).or(geometry.active_border);
                }
                _ => {}
            }
        }
    }
}

fn lua_expand(value: &str, vars: &BTreeMap<String, String>) -> String {
    vars.get(value.trim())
        .cloned()
        .unwrap_or_else(|| value.to_owned())
}

fn parse_finite_number(value: &str) -> Option<f32> {
    let value = value
        .trim_end_matches(',')
        .split_whitespace()
        .next()?
        .parse::<f32>()
        .ok()?;
    value.is_finite().then_some(value)
}

fn conf_expand(value: &str, vars: &BTreeMap<String, String>) -> String {
    let mut current = value.to_owned();
    for _ in 0..MAX_CONF_EXPANSION_PASSES {
        let next = conf_expand_once(&current, vars);
        if next == current {
            return current;
        }
        if next.len() > MAX_CONF_EXPANSION_BYTES {
            return String::new();
        }
        current = next;
    }
    current
}

fn conf_expand_once(value: &str, vars: &BTreeMap<String, String>) -> String {
    let mut parts = value.split('$');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(part.len());
        match vars.get(&part[..end]) {
            Some(replacement) => out.push_str(replacement),
            None => {
                out.push('$');
                out.push_str(&part[..end]);
            }
        }
        out.push_str(&part[end..]);
    }
    out
}

fn resolve_style(
    accent: Rgb,
    shell: &ShellTokens,
    active_border_color: Option<Rgb>,
    hypr_active: Option<Rgb>,
    geometry: &HyprGeometry,
) -> OmarchyStyle {
    let defaults = OmarchyStyle::default();
    OmarchyStyle {
        rounding: finite_or(geometry.rounding, defaults.rounding).clamp(0.0, 64.0),
        window_border_width: finite_or(geometry.border_size, defaults.window_border_width)
            .clamp(0.0, 16.0),
        border_width: finite_or(shell.border_width, defaults.border_width).clamp(0.0, 4.0),
        popup_border_width: finite_or(shell.popup_border_width, defaults.popup_border_width)
            .clamp(0.0, 4.0),
        active_border: Some(
            geometry
                .active_border
                .or(active_border_color)
                .or(hypr_active)
                .or(shell.active_border)
                .unwrap_or(accent),
        ),
    }
}

fn parse_hex(hex: &str, skip_first_byte: bool) -> Option<Rgb> {
    let bytes = hex.as_bytes();
    if !matches!(bytes.len(), 6 | 8) || !bytes.iter().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut pairs = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .skip(usize::from(skip_first_byte));
    let component = |pair: &[u8; 2]| -> Option<u8> {
        let [high, low] = pair;
        Some((hex_nibble(*high)? << 4) | hex_nibble(*low)?)
    };
    Some([
        component(pairs.next()?)?,
        component(pairs.next()?)?,
        component(pairs.next()?)?,
    ])
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_color(value: &str) -> Option<Rgb> {
    let value = value.trim().trim_matches(['"', '\'']);
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        let bytes = hex.as_bytes();
        if !bytes.iter().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        return match bytes.len() {
            6 => parse_hex(hex, false),
            8 => parse_hex(hex, true),
            _ => None,
        };
    }
    let hex = value.strip_prefix('#').unwrap_or(value);
    if let Some(rgb) = parse_hex(hex, false) {
        return Some(rgb);
    }
    let lower = value.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?
        .trim();
    if !inner.contains(',') {
        return parse_hex(inner.strip_prefix('#').unwrap_or(inner), false);
    }
    let mut parts = inner.split(',');
    Some([
        parse_component(parts.next()?)?,
        parse_component(parts.next()?)?,
        parse_component(parts.next()?)?,
    ])
}

fn parse_component(value: &str) -> Option<u8> {
    let value = value.trim();
    let (amount, scale) = match value.strip_suffix('%') {
        Some(percent) => (percent.parse::<f32>().ok()?, 2.55),
        None => (value.parse::<f32>().ok()?, 1.0),
    };
    if !amount.is_finite() {
        return None;
    }
    Some((amount * scale).round().clamp(0.0, 255.0) as u8)
}

fn parse_gradient_first(value: &str) -> Option<Rgb> {
    parse_color(value).or_else(|| {
        value.split_whitespace().find_map(|token| {
            let token = token.trim_matches([',', '"', '\'']);
            if token.ends_with("deg") {
                return None;
            }
            parse_color(token)
        })
    })
}

fn mix(a: Rgb, b: Rgb, amount: f32) -> Rgb {
    let t = amount.clamp(0.0, 1.0);
    let channel = |from: u8, to: u8| {
        (f32::from(from) * (1.0 - t) + f32::from(to) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    let [ar, ag, ab] = a;
    let [br, bg, bb] = b;
    [channel(ar, br), channel(ag, bg), channel(ab, bb)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLORS: &str = r##"
accent = "#aabbcc"
background = "#101418"
foreground = "#eef2f5"
hyprland_active_border = "#ff66aa #00ccff 45deg"
active_tab_background = "#1a2028"
"##;

    fn temp_paths(tag: &str) -> (PathBuf, OmarchyPaths) {
        let root = std::env::temp_dir().join(format!(
            "marklight-omarchy-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let paths = OmarchyPaths::new(
            root.join("config"),
            root.join("state"),
            root.join("omarchy"),
        );
        (root, paths)
    }

    fn modern(tag: &str) -> (PathBuf, OmarchyPaths) {
        let (root, paths) = temp_paths(tag);
        fs::create_dir_all(paths.current_theme_dir()).unwrap();
        (root, paths)
    }

    #[test]
    fn parses_hex_rgb_gradients_and_arbitrary_unicode() {
        assert_eq!(parse_color("#1E1E2E"), Some([0x1e, 0x1e, 0x2e]));
        assert_eq!(parse_color("1e1e2eff"), Some([0x1e, 0x1e, 0x2e]));
        assert_eq!(parse_color("rgb(255, 128, 0)"), Some([255, 128, 0]));
        assert_eq!(parse_color("rgba(8a8588ee)"), Some([0x8a, 0x85, 0x88]));
        assert_eq!(parse_color("rgb(50%, 0%, 100%)"), Some([128, 0, 255]));
        assert_eq!(
            parse_gradient_first("rgba(8a8588ee) rgba(e2dddcee) 45deg"),
            Some([0x8a, 0x85, 0x88])
        );
        assert_eq!(parse_color("0xffa8b0c0"), Some([0xa8, 0xb0, 0xc0]));
        assert_eq!(
            parse_gradient_first("0xffa8b0c0 rgb(10,20,300,0.5) accent -12.5deg"),
            Some([0xa8, 0xb0, 0xc0])
        );
        for bad in [
            "not-a-color",
            "ééé",
            "🎨🎨",
            "rgb(é,0,0)",
            "rgb(inf,0,0)",
            "rgb(NaN,1,2)",
            "rgba(zzzzzzzz)",
        ] {
            assert_eq!(parse_color(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn discovers_modern_theme_shell_borders_and_lua_geometry() {
        let (root, paths) = modern("modern");
        let theme_dir = paths.current_theme_dir();
        fs::write(theme_dir.join("colors.toml"), COLORS).unwrap();
        fs::write(
            paths.state_home.join("omarchy/current/theme.name"),
            "tea-house\n",
        )
        .unwrap();
        fs::write(
            theme_dir.join("shell.toml"),
            r##"
[controls]
normal-border = "0xffffffff rgb(10,20,300,0.5) 45deg"
normal-border-alpha = 0.4
normal-border-width = 2
hover-cursor-fill-alpha = 0.1
selected-fill-alpha = 0.2

[popups]
border-width = 3

[hyprland]
active-border = "#112233"
"##,
        )
        .unwrap();
        fs::create_dir_all(paths.config_home.join("hypr")).unwrap();
        fs::write(
            paths.config_home.join("hypr/looknfeel.lua"),
            r#"-- rounding = 99
local label = "border_size = 77"
hl.config({ decoration = { rounding = 6 }, general = { border_size = 3 } })
"#,
        )
        .unwrap();

        let theme = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(theme.definition.id, OMARCHY_THEME_ID);
        assert_eq!(theme.definition.name, "Omarchy · Tea House");
        assert_eq!(theme.definition.palette[0], [0x10, 0x14, 0x18]);
        assert_eq!(theme.definition.palette[13], [0xaa, 0xbb, 0xcc]);
        assert_eq!(theme.style.rounding, 6.0);
        assert_eq!(theme.style.window_border_width, 3.0);
        assert_eq!(theme.style.border_width, 2.0);
        assert_eq!(theme.style.popup_border_width, 3.0);
        assert_eq!(theme.style.active_border, Some([0xff, 0x66, 0xaa]));
        assert_eq!(theme.border_strong, [112, 114, 116]);
        assert_eq!(theme.hover_bg, [38, 42, 46]);
        assert_eq!(theme.border, [56, 60, 64]);
        assert_eq!(theme.active_tab_bg, [0x1a, 0x20, 0x28]);

        let toggles = paths.state_home.join("omarchy/toggles/hypr");
        fs::create_dir_all(&toggles).unwrap();
        fs::write(
            toggles.join("corners-sharp.lua"),
            "hl.config({ decoration = { rounding = 0 } })\n",
        )
        .unwrap();
        let sharp = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(sharp.style.rounding, 0.0);
        assert_eq!(sharp.style.window_border_width, 3.0);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn discovers_classic_config_theme_conf_geometry_and_toggles() {
        let (root, paths) = temp_paths("classic");
        let theme_dir = paths.classic_theme_dir();
        fs::create_dir_all(&theme_dir).unwrap();
        fs::write(
            theme_dir.join("colors.toml"),
            r##"
accent = "#7aa2f7"
foreground = "#a9b1d6"
background = "#1a1b26"
selection_background = "#7aa2f7"
color1 = "#f7768e"
color2 = "#9ece6a"
color3 = "#e0af68"
color4 = "#7aa2f7"
color5 = "#ad8ee6"
color6 = "#449dab"
color8 = "#444b6a"
color15 = "#acb0d0"
"##,
        )
        .unwrap();
        fs::write(
            paths.config_home.join("omarchy/current/theme.name"),
            "tokyo-night\n",
        )
        .unwrap();
        fs::write(
            theme_dir.join("hyprland.conf"),
            "$activeBorderColor = rgb(7aa2f7)\ngeneral { col.active_border = $activeBorderColor }\n",
        )
        .unwrap();
        let default_conf = paths.install_root.join("default/hypr/looknfeel.conf");
        fs::create_dir_all(default_conf.parent().unwrap()).unwrap();
        fs::write(
            &default_conf,
            "$activeBorderColor = rgba(000000ff)\ngeneral {\n  border_size = 2\n  col.active_border = $activeBorderColor\n}\ndecoration { rounding = 3 }\n",
        )
        .unwrap();
        let user_conf = paths.config_home.join("hypr/looknfeel.conf");
        fs::create_dir_all(user_conf.parent().unwrap()).unwrap();
        fs::write(
            &user_conf,
            "# rounding = 99\ngeneral {\n  border_size = 4\n  col.active_border = rgb(112233)\n}\ndecoration { rounding = 10 }\n",
        )
        .unwrap();

        let theme = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(theme.definition.name, "Omarchy · Tokyo Night");
        let p = theme.definition.palette;
        assert_eq!(p[0], [0x1a, 0x1b, 0x26]);
        assert_eq!(p[2], [0x7a, 0xa2, 0xf7]);
        assert_eq!(p[4], [0x44, 0x4b, 0x6a]);
        assert_eq!(p[5], [0xa9, 0xb1, 0xd6]);
        assert_eq!(p[7], [0xac, 0xb0, 0xd0]);
        assert_eq!(p[8], [0xf7, 0x76, 0x8e]);
        assert_eq!(p[13], [0x7a, 0xa2, 0xf7]);
        assert_eq!(p[15], [112, 88, 52]);
        assert_eq!(theme.style.rounding, 10.0);
        assert_eq!(theme.style.window_border_width, 4.0);
        assert_eq!(theme.style.border_width, 1.0);
        assert_eq!(theme.style.popup_border_width, 2.0);
        assert_eq!(theme.style.active_border, Some([0x11, 0x22, 0x33]));

        let toggles = paths.state_home.join("omarchy/toggles/hypr");
        fs::create_dir_all(&toggles).unwrap();
        let toggle = toggles.join("corners-sharp.conf");
        fs::write(&toggle, "decoration { rounding = 0 }\n").unwrap();
        let sharp = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(sharp.style.rounding, 0.0);
        assert_eq!(sharp.style.window_border_width, 4.0);
        fs::remove_file(&toggle).unwrap();

        fs::write(
            &user_conf,
            "general { border_size = 999 }\ndecoration { rounding = -4 }\n",
        )
        .unwrap();
        let clamped = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(clamped.style.window_border_width, 16.0);
        assert_eq!(clamped.style.rounding, 0.0);
        assert_eq!(clamped.style.active_border, Some([0x7a, 0xa2, 0xf7]));

        fs::remove_file(&user_conf).unwrap();
        fs::remove_dir_all(&theme_dir).unwrap();
        let staged = paths.config_home.join("omarchy/themes/tokyo-night");
        fs::create_dir_all(&staged).unwrap();
        fs::write(
            staged.join("colors.toml"),
            "background = '#101418'\nforeground = '#eef2f5'\naccent = '#aabbcc'\n",
        )
        .unwrap();
        fs::write(
            staged.join("hyprland.conf"),
            "decoration { rounding = 6 }\n",
        )
        .unwrap();
        assert!(discover_omarchy(&paths).unwrap().is_none());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn layout_precedence_and_invalid_or_missing_colors() {
        let (root, paths) = temp_paths("precedence");
        assert!(discover_omarchy(&paths).unwrap().is_none());
        let state_dir = paths.current_theme_dir();
        fs::create_dir_all(&state_dir).unwrap();
        fs::write(
            state_dir.join("colors.toml"),
            "background = '#101418'\nforeground = '#eef2f5'\naccent = '#112233'\n",
        )
        .unwrap();
        fs::write(
            paths.state_home.join("omarchy/current/theme.name"),
            "modern\n",
        )
        .unwrap();
        let classic_dir = paths.classic_theme_dir();
        fs::create_dir_all(&classic_dir).unwrap();
        fs::write(
            classic_dir.join("colors.toml"),
            "background = '#202428'\nforeground = '#eef2f5'\naccent = '#aabbcc'\n",
        )
        .unwrap();
        fs::write(
            paths.config_home.join("omarchy/current/theme.name"),
            "classic\n",
        )
        .unwrap();

        let options = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(options.definition.name, "Omarchy · Modern");
        assert_eq!(options.definition.palette[13], [0x11, 0x22, 0x33]);

        fs::write(state_dir.join("colors.toml"), "not toml = [").unwrap();
        let error = discover_omarchy(&paths).unwrap_err();
        assert!(error.contains("colors.toml") && error.contains("state"));
        fs::remove_dir_all(&state_dir).unwrap();
        let classic = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(classic.definition.name, "Omarchy · Classic");
        assert_eq!(classic.definition.palette[13], [0xaa, 0xbb, 0xcc]);

        fs::write(
            classic_dir.join("colors.toml"),
            "background = '#101418'\nforeground = '#ffffff'\nred = 'oops'\n",
        )
        .unwrap();
        assert!(
            discover_omarchy(&paths)
                .unwrap_err()
                .contains("missing accent")
        );
        fs::write(
            classic_dir.join("colors.toml"),
            "background = '#101418'\nforeground = '#ffffff'\naccent = '#aabbcc'\nred = 'oops'\n",
        )
        .unwrap();
        assert!(discover_omarchy(&paths).unwrap_err().contains("red"));
        fs::remove_dir_all(root.join("config")).unwrap();
        assert!(discover_omarchy(&paths).unwrap().is_none());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn modern_active_border_from_colors_toml_and_lua_local() {
        let (root, paths) = modern("lumon");
        let theme_dir = paths.current_theme_dir();
        fs::write(
            theme_dir.join("colors.toml"),
            "accent = '#8bc9eb'\nbackground = '#16242d'\nforeground = '#d6e2ee'\nactive_border_color = '#f2fcff'\n",
        )
        .unwrap();
        let themed = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(themed.style.active_border, Some([0xf2, 0xfc, 0xff]));

        fs::write(
            theme_dir.join("colors.toml"),
            "accent = '#8bc9eb'\nbackground = '#16242d'\nforeground = '#d6e2ee'\n",
        )
        .unwrap();
        let accent = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(accent.style.active_border, Some([0x8b, 0xc9, 0xeb]));

        fs::write(
            theme_dir.join("hyprland.lua"),
            r#"
local active_border_color = "rgb(f2fcff)"
hl.config({
  general = { col = { active_border = active_border_color } },
})
"#,
        )
        .unwrap();
        let local = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(local.style.active_border, Some([0xf2, 0xfc, 0xff]));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn conf_expansion_is_exact_and_bounded() {
        let mut vars = BTreeMap::new();
        vars.insert("color".into(), "rgb(112233)".into());
        assert_eq!(
            conf_expand("$color $colorish", &vars),
            "rgb(112233) $colorish"
        );
        for index in 0..12 {
            let previous = if index == 0 {
                "$color".to_owned()
            } else {
                format!("$v{}", index - 1)
            };
            let expanded = conf_expand(&format!("{previous}{previous}"), &vars);
            assert!(expanded.len() <= MAX_CONF_EXPANSION_BYTES);
            vars.insert(format!("v{index}"), expanded);
        }
    }

    #[test]
    fn non_finite_shell_values_use_defaults_and_finite_geometry() {
        let (root, paths) = modern("finite");
        let theme_dir = paths.current_theme_dir();
        fs::write(
            theme_dir.join("colors.toml"),
            "background = '#101418'\nforeground = '#eef2f5'\naccent = '#aabbcc'\n",
        )
        .unwrap();
        fs::write(
            theme_dir.join("shell.toml"),
            "[controls]\nnormal-border-alpha = \"inf\"\nnormal-border-width = \"inf\"\nhover-cursor-fill-alpha = \"NaN\"\nselected-fill-alpha = \"inf\"\n[popups]\nborder-width = \"NaN\"\n",
        )
        .unwrap();
        fs::create_dir_all(paths.config_home.join("hypr")).unwrap();
        fs::write(
            paths.config_home.join("hypr/looknfeel.lua"),
            "hl.config({ decoration = { rounding = 1e999 }, general = { border_size = 1e999 } })\n",
        )
        .unwrap();
        let theme = discover_omarchy(&paths).unwrap().unwrap();
        assert_eq!(theme.style.rounding, 0.0);
        assert_eq!(theme.style.window_border_width, 2.0);
        assert_eq!(theme.style.border_width, 1.0);
        assert_eq!(theme.style.popup_border_width, 2.0);
        for value in [
            theme.style.rounding,
            theme.style.window_border_width,
            theme.style.border_width,
            theme.style.popup_border_width,
        ] {
            assert!(value.is_finite());
        }
        assert_eq!(
            theme.hover_bg,
            mix([0x10, 0x14, 0x18], [0xee, 0xf2, 0xf5], 0.08)
        );
        assert_eq!(
            theme.active_tab_bg,
            mix([0x10, 0x14, 0x18], [0xee, 0xf2, 0xf5], 0.18)
        );
        let _ = fs::remove_dir_all(root);
    }
}
