<img src="assets/icon.svg" width="64" height="64" alt="">

# Marklight

Minimal, lightweight Markdown notepad built with Rust and [Rune](https://github.com/anomalyco/rune).

## Features

- Collapsible recent files sidebar sorted by modification time.
- Archive ("settled") flow backed by config metadata without moving files on disk.
- Switchable `Raw`, `Preview` (Obsidian-style live preview), and `Read` modes per tab.
- Base16 YAML themes (8 built-in schemes plus drop-in files in `~/.config/marklight/themes/`), with automatic Omarchy desktop theme adaptation.
- Configurable base folder (default `~/Documents/Marklight`).
- Multi-tab editing with middle-click close, double-click new note, and keyboard shortcuts.
- Transient blank drafts: new tabs stay in memory and out of the file list and saved session until you type non-whitespace text; clearing a saved note removes its file once autosaved, and existing empty files are hidden.

## Themes and Omarchy

Modern Omarchy stages its active theme at `$XDG_STATE_HOME/omarchy/current/theme` (default `~/.local/state/omarchy/current/theme`); classic/master Omarchy stages it at `$XDG_CONFIG_HOME/omarchy/current/theme` (default `~/.config/omarchy/current/theme`), used as a fallback when the state layout is absent. Both have `theme.name` beside the theme directory. Marklight reads these read-only on startup and on **Settings → Reload**; it never runs Omarchy or Hyprland commands and performs no filesystem I/O while rendering frames.

- **Detection and follow mode.** A fresh config (or legacy config still on the default `catppuccin-mocha`) follows the detected Omarchy theme automatically. Choosing any Base16 theme in Settings opts out and persists that explicit choice. The `Omarchy · <theme>` card stays in the list so selecting it switches back to following Omarchy.
- **Palette adaptation.** Marklight parses Omarchy's `colors.toml` (canonical semantic keys plus legacy `colorN`/short-name aliases) and maps backgrounds, foregrounds, muted text, selection, accent, ANSI colours, and derived foreground-over-background border steps onto the existing `ThemeColors` fields. The existing WCAG contrast remediation still applies.
- **Borders and geometry.** Optional `shell.toml` control/popup border tokens, the active border colour (from `colors.toml` or simple literal Lua values), and Hyprland geometry/toggles provide border colours/widths and rounding: modern layouts read `.lua` files (`hyprland.lua`, `~/.config/hypr/looknfeel.lua`, `$XDG_STATE_HOME/omarchy/toggles/hypr/*.lua`); classic/master layouts read simple literal `.conf` values (`default/hypr/looknfeel.conf`, theme `hyprland.conf`, `~/.config/hypr/looknfeel.conf`, `$XDG_STATE_HOME/omarchy/toggles/hypr/*.conf`). The cached `Kit` radii, checkbox metrics, Read-mode task checkboxes (20 pt, accent fill, muted outline), dividers, selected edges, panels/popups, and control radii follow that geometry; Base16 themes use the standard chrome tokens.
- **Fallback and limitations.** When neither Omarchy layout is present, Marklight silently falls back to Base16 themes. An unreadable or invalid `colors.toml` reports an error and keeps the previous valid theme (Base16 at startup, or the last valid Omarchy theme on reload). Only staged `colors.toml`/`shell.toml`, simple literal Hyprland geometry/colour values, and recognised border/rounding keys are read: unstaged `alacritty.toml`-only themes, arbitrary theme templates or Lua execution, live `hyprctl` state, Hyprland gaps, font scale, and Rune's fixed 1 pt task-checkbox outline width are not applied. Reload manually after changing the Omarchy theme or Hyprland look'n'feel outside Marklight.
- **Upstream reference.** Paths, palette keys, shell tokens, and Hyprland defaults were checked against [basecamp/omarchy](https://github.com/basecamp/omarchy) branch `quattro` at `d048f9567cf3c54252c4911d8d69ec46330092e4` and `master` at `f4378f0de5b44d331ee943746a97872b718a6c18`.

## Run

```bash
cargo run
```

## Build AppImage

```bash
./scripts/build-appimage.sh
```

Output: `dist/Marklight-0.2.0-x86_64.AppImage`.

## Shortcuts

- `Ctrl+N` new note, `Ctrl+W` close tab, `Ctrl+Tab` / `Ctrl+Shift+Tab` cycle tabs, `Ctrl+1..9` jump to tab.
- `Ctrl+B` toggle sidebar, `Ctrl+E` cycle mode (`Raw` / `Preview` / `Read`), `Ctrl+Shift+A` archive or restore active note.
- `Ctrl+S` save now (autosaves after 500 ms idle), `F2` rename note, `Ctrl+,` settings.
