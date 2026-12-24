<img src="assets/icon.svg" width="64" height="64" alt="">

# Marklight (Blood)

Minimal, lightweight Markdown notepad rewritten in [Blood](https://github.com/anomalyco/blood) (`v0.0.21`) using `pkg/ui`, `pkg/md`, and `pkg/toml`.

## Features

- Collapsible recent files sidebar sorted by modification time.
- Archive ("settled") flow backed by config metadata without moving files on disk.
- Switchable `Raw`, `Preview` (Obsidian-style live preview), and `Read` modes per tab.
- Base16 YAML themes (8 built-in schemes plus drop-in files in `~/.config/marklight/themes/`), WCAG contrast remediation, and read-only Omarchy desktop theme adaptation (Quattro `.lua` and Classic `.conf`).
- Configurable base folder (default `~/Documents/Marklight`).
- Multi-tab editing with transient blank drafts, 500 ms idle autosave, atomic file writes, rename/collision validation, and keyboard shortcuts.
- Headless E2E test coverage across all modules (`131` tests, including `14` `pkg/ui` `FakeShell`/`Scene` tests).

## Requirements

- Blood toolchain `0.0.21` (`~/.blood/bin/blood`)
- Clang 16+ (`$BLOOD_CC` or `clang` on `PATH`)
- On Linux desktop hosts, opening a native GUI window via `pkg/ui` requires Wayland/XCB/xkbcommon/HarfBuzz development headers, `wgpu-native` v29, and a Vulkan driver. Without those headers, `marklight` still compiles and passes all headless tests (`ui.FakeShell`), while launching the GUI exits with code `2`.

## Build and test

```bash
blood pkg lock
blood check
blood test src/domain_tests.blood src/markdown_tests.blood src/storage_tests.blood src/themes_tests.blood src/app_tests.blood src/ui_tests.blood
blood build --release --opt 3 --lto thin -o marklight
./marklight --version
```

## Shortcuts

- `Ctrl+N` new note, `Ctrl+W` close tab, `Ctrl+Tab` / `Ctrl+Shift+Tab` cycle tabs, `Ctrl+1..9` jump to tab.
- `Ctrl+B` toggle sidebar, `Ctrl+E` cycle mode (`Raw` / `Preview` / `Read`), `Ctrl+Shift+A` archive or restore active note.
- `Ctrl+S` save now (autosaves after 500 ms idle), `F2` rename note, `Ctrl+,` settings, `Esc` dismiss overlay or toast.

## Benchmark vs Rust (`main` @ `20efae8`)

Measured on Linux x86_64 (4 cores, Ubuntu 24.04.5 LTS), `rustc 1.99.1` (`opt-level = 3`, `lto = "thin"`, `strip = "debuginfo"`) vs `blood 0.0.21` (`--release --opt 3 --lto thin`), 5 interleaved alternating runs per workload (`errors = 0` on every run):

| Metric / Workload | Rust (`main`) | Blood (`feat/blood-rewrite`) | Ratio (Rust / Blood) | Limiter |
|---|---:|---:|---:|---|
| Full app release binary | 64.8 MiB (67,934,016 B) | 2.46 MiB (2,574,720 B) | **26.4x smaller** | static deps (`rune`/`wgpu` vs `pkg/ui`) |
| Release build time | 172.0 s (cached deps) | 23.38 s cold / 0.78 s warm | **7.4x faster cold** | compiler + LTO |
| `md_live` (50 iters, 256 KiB doc) | 500.2 ms (432.6–525.1) | 1014.0 ms (992.7–1042.8) | 0.49x (Rust 2.03x) | 1-core CPU (99–100%), Blood RSS 12.1 vs 14.2 MB |
| `md_ops` (50 iters, 521 ops/iter) | 17036.5 ms (16551–18073) | 28139.4 ms (26985–28764) | 0.61x (Rust 1.65x) | 1-core CPU (99%) |
| `themes` (50 iters, 40 themes + Omarchy) | 38.3 ms (35.8–42.4) | 68.2 ms (64.8–72.9) | 0.56x (Rust 1.78x) | 1-core CPU (95–98%); 1.36 ms/startup |
| `storage` (5 iters, 500 notes + atomic writes) | 166.6 ms (139.9–200.5) | 188.6 ms (149.9–203.2) | 0.88x (overlap) | ext4 `fsync` + `rename` I/O wait (25–26% CPU) |
| `app_e2e` (5 iters, 500 commands + poll) | 1600.3 ms (1505.4–2062.4) | 1689.3 ms (1510.5–2936.9) | 0.95x (overlap) | ext4 `fsync` + temp workspace I/O (28–29% CPU) |

Checksums match bit-for-bit on `md_ops` (`000000000090b744`), `themes` (`000000000074c336`), `storage` (`00000000007bb588`), and `app_e2e` (`0000000000006365`). On `md_live`, every count except `line_fills` matches identically (`spans=33844`, `strikes=470`, `conceal=11746`, `replacements=6110`, `links=2350`, `images=940`); Blood records per-line fills (`7050`) while Rust records block-level ranges (`940`).

Reproduce with:

```bash
RUNS=5 bash bench/run_bench.sh
```

## Packaging notes

- Linux AppImage: `scripts/build-appimage.sh` builds the Blood release binary (`blood build --release --opt 3 --lto thin`) and packages it into `dist/Marklight-0.4.1-<arch>.AppImage`.
- Windows release workflow and signing: `.github/workflows/windows-release.yml`, `scripts/build-windows.ps1`, and `docs/windows-signing-and-av.md` still target the original Rust/Cargo release pipeline and were left untouched pending Windows Blood `0.x` CI adaptation.
