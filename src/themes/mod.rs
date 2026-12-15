mod builtins;
mod kit;
mod omarchy;
mod parser;

use crate::domain::{DEFAULT_THEME_ID, Rgb, ThemeColors, ThemeDefinition};
pub use builtins::builtins;
pub use kit::{build_kit, build_kit_for, build_markdown_style, rgb_to_color};
pub(crate) use omarchy::discover_omarchy;
pub use omarchy::{OmarchyPaths, OmarchyStyle, OmarchyTheme};
pub use parser::parse_base16_yaml;
use rune_kit::{Kit, MarkdownStyle};
use std::{fs, io, path::Path};

#[derive(Debug)]
pub struct ThemeDiscovery {
    pub themes: Vec<ThemeDefinition>,
    pub errors: Vec<String>,
}

pub fn discover_themes(themes_dir: &Path) -> ThemeDiscovery {
    let mut result = ThemeDiscovery {
        themes: builtins(),
        errors: vec![],
    };
    let entries = match fs::read_dir(themes_dir) {
        Ok(entries) => entries,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                result.errors.push(format!("{}: {e}", themes_dir.display()));
            }
            return result;
        }
    };
    let mut paths = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => {
                let path = entry.path();
                if matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("yaml" | "yml")
                ) && path.is_file()
                {
                    paths.push(path);
                }
            }
            Err(e) => result.errors.push(format!("{}: {e}", themes_dir.display())),
        }
    }
    paths.sort();
    for path in paths {
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            result
                .errors
                .push(format!("{}: invalid theme id", path.display()));
            continue;
        };
        match fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|yaml| parse_base16_yaml(id, &yaml))
        {
            Ok(theme) => {
                if let Some(existing) = result.themes.iter_mut().find(|t| t.id == id) {
                    *existing = theme;
                } else {
                    result.themes.push(theme);
                }
            }
            Err(e) => result.errors.push(format!("{}: {e}", path.display())),
        }
    }
    result
}

/// Requires a nonempty slice, as returned by discovery.
pub fn resolve_theme<'a>(themes: &'a [ThemeDefinition], id: &str) -> &'a ThemeDefinition {
    themes
        .iter()
        .find(|t| t.id == id)
        .or_else(|| themes.iter().find(|t| t.id == DEFAULT_THEME_ID))
        .unwrap_or_else(|| &themes[0])
}

fn luminance(rgb: Rgb) -> f64 {
    let [r, g, b] = rgb.map(|v| {
        let c = f64::from(v) / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn readable(color: Rgb, primary: Rgb, backgrounds: &[f64], minimum: f64) -> Rgb {
    let score = |c| {
        let l = luminance(c);
        backgrounds
            .iter()
            .map(|&bg| contrast(l, bg))
            .fold(f64::INFINITY, f64::min)
    };
    if score(color) >= minimum {
        return color;
    }
    let mut best = color;
    let mut best_score = score(color);
    for target in [primary, [255; 3], [0; 3]] {
        for step in 1..=100 {
            let candidate = std::array::from_fn(|i| {
                ((u16::from(color[i]) * (100 - step) + u16::from(target[i]) * step + 50) / 100)
                    as u8
            });
            let ratio = score(candidate);
            if ratio >= minimum {
                return candidate;
            }
            if ratio > best_score {
                best = candidate;
                best_score = ratio;
            }
        }
    }
    best
}

/// Build the cached palette, kit and Markdown style for a theme. When the
/// active theme is the Omarchy adapter, its shell/Hyprland style shapes the
/// border tokens and cached geometry.
pub fn build_theme(
    theme: &ThemeDefinition,
    omarchy: Option<&OmarchyTheme>,
) -> (ThemeColors, Kit, MarkdownStyle) {
    let colors = compute_colors_for(theme, omarchy);
    let style = omarchy
        .filter(|omarchy| omarchy.definition.id == theme.id)
        .map(|omarchy| &omarchy.style);
    let kit = build_kit_for(&colors, style);
    let markdown = build_markdown_style(&colors, &kit);
    (colors, kit, markdown)
}

pub fn compute_colors_for(theme: &ThemeDefinition, omarchy: Option<&OmarchyTheme>) -> ThemeColors {
    let mut colors = compute_colors(theme);
    if let Some(omarchy) = omarchy.filter(|omarchy| omarchy.definition.id == theme.id) {
        colors.border = omarchy.border;
        colors.border_strong = omarchy.border_strong;
        colors.hover_bg = omarchy.hover_bg;
        colors.strike = omarchy.border_strong;
        if contrast(
            luminance(colors.text_primary),
            luminance(omarchy.active_tab_bg),
        ) >= 4.5
        {
            colors.active_tab_bg = omarchy.active_tab_bg;
        }
    }
    colors
}

pub fn compute_colors(theme: &ThemeDefinition) -> ThemeColors {
    let p = theme.palette;
    let editor = luminance(p[0]);
    let sidebar = luminance(p[1]);
    let text = |i: usize| readable(p[i], p[5], &[editor], 4.5);
    // Some custom background pairs admit no shared 3:1 foreground.
    let mut text_muted = readable(p[4], p[5], &[editor, sidebar], 3.0);
    let mut sidebar_bg = p[1];
    if [editor, sidebar]
        .iter()
        .any(|&bg| contrast(luminance(text_muted), bg) < 3.0)
    {
        text_muted = readable(p[4], p[5], &[editor], 3.0);
        sidebar_bg = p[0];
    }
    ThemeColors {
        is_dark: editor < 0.5,
        editor_bg: p[0],
        sidebar_bg,
        tab_bar_bg: p[1],
        active_tab_bg: p[0],
        hover_bg: p[2],
        selection_bg: p[2],
        border: p[2],
        border_strong: p[3],
        text_muted,
        text_primary: text(5),
        text_strong: text(6),
        text_high: text(7),
        danger: text(8),
        list_marker: text(9),
        heading: text(10),
        code_fg: readable(p[11], p[5], &[sidebar], 4.5),
        code_bg: p[1],
        quote_rule: p[12],
        accent: text(13),
        italic_accent: text(14),
        archived_badge: text(15),
        strike: p[3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_palettes_and_widget_colors() {
        let expected = [
            (
                "catppuccin-mocha",
                [[0x1e, 0x1e, 0x2e], [0xcd, 0xd6, 0xf4], [0x89, 0xb4, 0xfa]],
            ),
            (
                "catppuccin-latte",
                [[0xef, 0xf1, 0xf5], [0x4c, 0x4f, 0x69], [0x1e, 0x66, 0xf5]],
            ),
            (
                "tokyo-night-dark",
                [[0x1a, 0x1b, 0x26], [0xa9, 0xb1, 0xd6], [0x2a, 0xc3, 0xde]],
            ),
            (
                "gruvbox-dark-medium",
                [[0x28, 0x28, 0x28], [0xd5, 0xc4, 0xa1], [0x83, 0xa5, 0x98]],
            ),
            (
                "nord",
                [[0x2e, 0x34, 0x40], [0xe5, 0xe9, 0xf0], [0x81, 0xa1, 0xc1]],
            ),
            (
                "dracula",
                [[0x28, 0x2a, 0x36], [0xf8, 0xf8, 0xf2], [0xbd, 0x93, 0xf9]],
            ),
            (
                "rose-pine",
                [[0x19, 0x17, 0x24], [0xe0, 0xde, 0xf4], [0xc4, 0xa7, 0xe7]],
            ),
            (
                "kanagawa",
                [[0x1f, 0x1f, 0x28], [0xdc, 0xd7, 0xba], [0x7e, 0x9c, 0xd8]],
            ),
        ];
        let themes = builtins();
        assert_eq!(themes.len(), expected.len());
        for (theme, (id, slots)) in themes.iter().zip(expected) {
            assert_eq!(theme.id, id);
            assert_eq!([0, 5, 13].map(|i| theme.palette[i]), slots);
            let colors = compute_colors(theme);
            assert_eq!(colors.is_dark, id != "catppuccin-latte");
            let kit = build_kit(&colors);
            assert_eq!(kit.c.page, rgb_to_color(slots[0]));
            assert_eq!(kit.c.text_accent, rgb_to_color(colors.accent));
            let _style = build_markdown_style(&colors, &kit);
        }
    }

    struct TaskDoc(MarkdownStyle);

    fn task_doc_view(doc: &TaskDoc, _cx: &mut rune::Cx<TaskDoc>) -> rune::El {
        rune_kit::Markdown::new("- [ ] open\n- [x] done").render(&doc.0)
    }

    #[test]
    fn checkbox_style_mutes_unchecked_and_keeps_checked_accent() {
        let theme = resolve_theme(&builtins(), "catppuccin-mocha").clone();
        let colors = compute_colors(&theme);
        let kit = build_kit(&colors);
        let style = build_markdown_style(&colors, &kit);
        let muted = crate::markdown::unchecked_checkbox_color(&colors);
        let accent = rgb_to_color(colors.accent);
        let checkbox = kit.metrics.checkbox.expect("checkbox colors");
        assert_eq!(checkbox.size, crate::markdown::TASK_CHECKBOX_SIZE);
        assert_eq!(checkbox.fill, accent);
        assert_eq!(checkbox.border, accent);
        assert_eq!(checkbox.mark, rgb_to_color(colors.editor_bg));
        assert_eq!(checkbox.unchecked_fill, Some(rune::Color::TRANSPARENT));
        assert_eq!(checkbox.unchecked_border, Some(muted));
        assert_eq!(muted, rgb_to_color(colors.text_muted).alpha(0.55));
        assert_ne!(muted, accent);

        let mut rt = rune::Runtime::new(
            TaskDoc(style),
            task_doc_view,
            (400.0, 200.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        let rows: Vec<_> = elements.iter().filter(|el| el.role == "checkbox").collect();
        assert_eq!(rows.len(), 2);
        for (row, checked) in [(&rows[0], false), (&rows[1], true)] {
            let control = elements
                .iter()
                .find(|el| el.path == format!("{}/control", row.path))
                .expect("checkbox control");
            assert_eq!(
                control.border_color,
                Some(if checked { accent } else { muted })
            );
            let fill = if checked {
                accent
            } else {
                rune::Color::TRANSPARENT
            };
            assert_eq!(control.fill, fill);
        }
    }

    #[test]
    fn contrast_on_rendered_surfaces() {
        let mut themes = builtins();
        let mut low = themes[0].clone();
        low.palette = [[118; 3]; 16];
        themes.push(low.clone());
        low.palette[0] = [80; 3];
        low.palette[1] = [170; 3];
        themes.push(low);
        for theme in themes {
            let c = compute_colors(&theme);
            let check = |fg, bg, min| {
                assert!(
                    contrast(luminance(fg), luminance(bg)) >= min,
                    "{} {fg:?} against {bg:?}",
                    theme.id
                )
            };
            for fg in [
                c.text_primary,
                c.text_strong,
                c.text_high,
                c.heading,
                c.accent,
                c.danger,
                c.italic_accent,
                c.list_marker,
                c.archived_badge,
            ] {
                check(fg, c.editor_bg, 4.5);
            }
            check(c.code_fg, c.code_bg, 4.5);
            check(c.text_muted, c.sidebar_bg, 3.);
            check(c.text_muted, c.editor_bg, 3.);
        }
    }

    fn flat() -> String {
        let mut yaml = String::from("scheme: 'A #1' # comment\nauthor: Jane Doe # author\n");
        for i in 0..16 {
            yaml.push_str(&format!("base0{i:x}: #aBcD0{i:x} # mixed case\n"));
        }
        yaml
    }

    #[test]
    fn flat_and_nested_formats_agree() {
        let legacy = parse_base16_yaml("test", &flat()).unwrap();
        assert_eq!(legacy.name, "A #1");
        assert_eq!(legacy.author, "Jane Doe");
        let mut yaml =
            String::from("system: \"base16\"\nname: \"A #1\"\nauthor: 'Jane Doe'\npalette:\n");
        for i in 0..16 {
            let value = if i % 2 == 0 {
                format!("'#abcd0{i:X}'")
            } else {
                format!("\"abcd0{i:X}\"")
            };
            yaml.push_str(&format!("  base0{i:X}: {value} # comment\n"));
            assert_eq!(legacy.palette[i], [171, 205, i as u8]);
        }
        assert_eq!(parse_base16_yaml("test", &yaml).unwrap(), legacy);
    }

    #[test]
    fn bad_slots_are_named() {
        for bad in ["abc", "00000z", "11223344", "'abcdef"] {
            let yaml = flat().replace("#aBcD00", bad);
            assert!(
                parse_base16_yaml("x", &yaml)
                    .unwrap_err()
                    .contains("base00")
            );
        }
        assert!(
            parse_base16_yaml("x", flat().split("base0f").next().unwrap())
                .unwrap_err()
                .contains("base0F")
        );
    }

    #[test]
    fn omarchy_palette_meets_contrast_contract() {
        let root = std::env::temp_dir().join(format!(
            "marklight-omarchy-contrast-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let theme_dir = root.join("state/omarchy/current/theme");
        fs::create_dir_all(&theme_dir).unwrap();
        fs::write(
            theme_dir.join("colors.toml"),
            r##"
mode = "dark"
accent = "#333333"
selection = "#1c1c1c"
muted = "#111111"
background = "#050505"
dark_background = "#080808"
foreground = "#444444"
dark_foreground = "#222222"
light_foreground = "#3a3a3a"
bright_foreground = "#4a4a4a"
red = "#220000"
yellow = "#222200"
green = "#002200"
cyan = "#002222"
blue = "#000022"
magenta = "#220022"
"##,
        )
        .unwrap();
        let paths = OmarchyPaths::new(
            root.join("config"),
            root.join("state"),
            root.join("omarchy"),
        );
        let theme = discover_omarchy(&paths).unwrap().unwrap();
        let c = compute_colors_for(&theme.definition, Some(&theme));
        fs::remove_dir_all(root).unwrap();
        let check = |fg, bg, min| {
            assert!(
                contrast(luminance(fg), luminance(bg)) >= min,
                "Omarchy {fg:?} against {bg:?}"
            )
        };
        for fg in [
            c.text_primary,
            c.text_strong,
            c.text_high,
            c.heading,
            c.accent,
            c.danger,
            c.italic_accent,
            c.list_marker,
            c.archived_badge,
        ] {
            check(fg, c.editor_bg, 4.5);
        }
        check(c.code_fg, c.code_bg, 4.5);
        check(c.text_muted, c.sidebar_bg, 3.);
        check(c.text_muted, c.editor_bg, 3.);
    }

    #[test]
    fn discovery_orders_overrides_and_isolates_errors() {
        let dir = std::env::temp_dir().join(format!(
            "marklight-themes-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        assert!(discover_themes(&dir).errors.is_empty());
        fs::create_dir(&dir).unwrap();
        for file in [
            "zulu.yaml",
            "catppuccin-mocha.yml",
            "alpha.yml",
            "ignored.txt",
        ] {
            fs::write(dir.join(file), flat()).unwrap();
        }
        fs::write(dir.join("nord.yaml"), "base00: bad").unwrap();
        let result = discover_themes(&dir);
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(result.errors.len(), 1);
        assert!(result.errors[0].contains("nord.yaml"));
        let themes = result.themes;
        assert_eq!(themes.len(), 10);
        assert_eq!(themes[0].name, "A #1");
        assert_eq!(themes[8].id, "alpha");
        assert_eq!(themes[9].id, "zulu");
        assert_eq!(resolve_theme(&themes, "nord").name, "Nord");
        assert_eq!(resolve_theme(&themes, "missing").id, DEFAULT_THEME_ID);
        assert_eq!(resolve_theme(&themes[8..], "missing").id, "alpha");
    }
}
