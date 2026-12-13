<img src="assets/icon.svg" width="64" height="64" alt="">

# Marklight

Minimal, lightweight Markdown notepad built with Rust and [Rune](https://github.com/anomalyco/rune).

## Features

- Collapsible recent files sidebar sorted by modification time.
- Archive ("settled") flow backed by config metadata without moving files on disk.
- Switchable `Raw`, `Preview` (Obsidian-style live preview), and `Read` modes per tab.
- Base16 YAML themes (8 built-in schemes plus drop-in files in `~/.config/marklight/themes/`).
- Configurable base folder (default `~/Documents/Marklight`).
- Multi-tab editing with middle-click close, double-click new note, and keyboard shortcuts.

## Run

```bash
cargo run
```

## Build AppImage

```bash
./scripts/build-appimage.sh
```

Output: `dist/Marklight-0.1.0-x86_64.AppImage`.

## Shortcuts

- `Ctrl+N` new note, `Ctrl+W` close tab, `Ctrl+Tab` / `Ctrl+Shift+Tab` cycle tabs, `Ctrl+1..9` jump to tab.
- `Ctrl+B` toggle sidebar, `Ctrl+E` cycle mode (`Raw` / `Preview` / `Read`), `Ctrl+Shift+A` archive or restore active note.
- `Ctrl+S` save now (autosaves after 500 ms idle), `F2` rename note, `Ctrl+,` settings.
