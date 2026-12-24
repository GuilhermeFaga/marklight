<h1 align="center">
  <img src="assets/marklight.svg" width="262" alt="Marklight">
</h1>

<p align="center">
  A lightweight Markdown notepad for Linux on Wayland. Written in <a href="https://github.com/anomalyco/blood">Blood</a>.
</p>
<p align="center">
  <a href="https://github.com/GuilhermeFaga/marklight/releases/latest"><strong>Download for Linux</strong></a> ·
  <a href="#themes-and-omarchy">Themes</a> ·
  <a href="#blood-vs-rust">Blood vs. Rust</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

![Marklight in Preview with the Perseids theme. The active line shows its Markdown while the rest of the note stays formatted.](assets/preview.png)

## Writing in Marklight

Notes are plain `.md` files in `~/Documents/Marklight` by default. Marklight saves changes atomically after 500 ms of inactivity. Empty drafts stay off disk, and archiving a note never moves the file.

Press `Ctrl+E` to switch modes in the current tab. **Preview** reveals Markdown on the line you're editing. **Raw** shows all the syntax. **Read** locks the text. Click a checkbox to toggle it, or press `Enter` while editing a checklist to start the next item.

<details>
<summary><strong>Compare Raw and Read side by side</strong></summary>

<p>
  <img src="assets/raw.png" width="49%" alt="Raw: Markdown source in Tokyo Night Dark">
  <img src="assets/read.png" width="49%" alt="Read: the same note in Catppuccin Latte, with the sidebar hidden">
</p>

Compare all six heading levels, inline styles, links and block quotes. The same note also shows list markers, checkboxes, a divider and fenced code. Tables and image references stay visible as Markdown.

</details>

<details>
<summary><strong>Keyboard shortcuts</strong></summary>

| Action | Shortcut |
| --- | --- |
| New note / close tab | `Ctrl+N` / `Ctrl+W` |
| Save now / rename | `Ctrl+S` / `F2` |
| Next / previous tab | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Jump to a tab | `Ctrl+1` through `Ctrl+9` |
| Cycle Raw, Preview and Read | `Ctrl+E` |
| Toggle sidebar | `Ctrl+B` |
| Archive or restore | `Ctrl+Shift+A` |
| Open settings / dismiss a dialog or message | `Ctrl+,` / `Esc` |

</details>

## Themes and Omarchy

![One Marklight window cut diagonally across five Omarchy palettes: Jade Horse, Nord, Rosé Pine, Gruvbox and Ethereal, from left to right.](assets/omarchy.png)

**Follow your desktop.** Select [Omarchy](https://omarchy.org/) in Settings (`Ctrl+,`). Marklight reads the palette and Hyprland styling on Quattro and Classic without changing your desktop config. Use **Reload themes** after switching desktop themes, or select another palette to opt out.

**Customize the full palette.** Choose one of eight built-in themes or edit all 16 Base16 colors, from the sidebar and editor backgrounds to headings, code and checkboxes. Marklight adjusts low-contrast text for readability.

To try the theme in the first screenshot, save [perseids.yaml](assets/perseids.yaml) in `~/.config/marklight/themes/`, then choose **Reload themes → Perseids**.
<details>
<summary><strong>See the theme picker with Omarchy selected</strong></summary>

<p align="center">
  <img src="assets/settings.png" width="560" alt="Settings with all eight built-in palettes and Omarchy · Jade Horse selected">
</p>

You can also change the notes folder and default editing mode here.

</details>

## Blood vs. Rust

With a 256 KiB note in Preview, the Blood version opened its window in **121 ms** and used **12.53 MiB** of private memory. The [Rust version](https://github.com/GuilhermeFaga/marklight/tree/rust) took **2.13 s** and used **106.28 MiB**.

[![Desktop benchmark: Blood reduced binary size by 94.8%, idle private memory by 87%, idle threads by 91.7%, startup time by 94.3%, Preview private memory by 88.2% and Preview CPU by 96.6%.](assets/desktop.svg)](docs/benchmarks.md)

These results compare two versions of Marklight, not the languages in isolation. The desktop test measured three launches per profile on Hyprland at 1.8× scale, sampling memory and CPU after six seconds. **Rust was faster** in the separate headless Markdown and theme tests. [Full results and methodology →](docs/benchmarks.md)

## Build from source

For a prebuilt x86-64 AppImage or standalone binary, see [Releases](https://github.com/GuilhermeFaga/marklight/releases/latest). Make the download executable with `chmod +x` before running it.

To build locally, install [Blood 0.0.21](https://github.com/anomalyco/blood) and Clang 16+ (`clang` on `PATH` or set `BLOOD_CC`). From the repository root:

```sh
blood pkg lock
blood check
blood test src/*_tests.blood
blood build --release --opt 3 --lto thin -o marklight
./marklight
```

Marklight draws visible lines on the CPU using [Wayland shared memory and FreeType](native/wl_shm_host.c). The GUI loads `libwayland-client.so.0`, `libxkbcommon.so.0` and `libfreetype.so.6` at runtime. No Vulkan driver or desktop development headers are required. Without a Wayland display, the GUI exits with code `2`; `./marklight --version` and the tests still work.

Run [`scripts/build-appimage.sh`](scripts/build-appimage.sh) to package the Linux build in `dist/`. The [Windows signing workflow](docs/windows-signing-and-av.md) still targets Rust, not the Blood build.
