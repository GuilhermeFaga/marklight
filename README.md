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
- **Borders and geometry.** Optional `shell.toml` control/popup border tokens, the active border colour (from `colors.toml` or simple literal Lua values), and Hyprland geometry/toggles provide border colours/widths and rounding: modern layouts read `.lua` files (`hyprland.lua`, `~/.config/hypr/looknfeel.lua`, `$XDG_STATE_HOME/omarchy/toggles/hypr/*.lua`); classic/master layouts read simple literal `.conf` values (`default/hypr/looknfeel.conf`, theme `hyprland.conf`, `~/.config/hypr/looknfeel.conf`, `$XDG_STATE_HOME/omarchy/toggles/hypr/*.conf`). The cached `Kit` radii, checkbox metrics, Read-mode task checkboxes (20 pt, accent fill, faded muted outline for unchecked), dividers, selected edges, panels/popups, and control radii follow that geometry; Base16 themes use the standard chrome tokens.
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

Output: `dist/Marklight-0.4.1-x86_64.AppImage`.

## Build Windows x64

Windows builds run in GitHub Actions on `windows-latest` (`.github/workflows/windows-release.yml`). Pull requests and manual dispatches build, Authenticode-sign, and verify `marklight.exe`, then upload the `marklight-windows-x64` artifact (executable and `.sha256` checksum; legacy self-signed builds also include the public certificate). Fork pull requests build unsigned because repository secrets are not exposed to them. Pushing a `v*` tag publishes `Marklight-<version>-x86_64.exe` and its `.sha256` checksum; `marklight-codesign.cer` is published only for legacy self-signed builds, never for public-CA signatures.

`build.rs` embeds Windows PE metadata through `winresource`: `VERSIONINFO` (`ProductName = Marklight`, `FileDescription = Marklight Markdown Notepad`, `OriginalFilename = marklight.exe`, version from `Cargo.toml`), `packaging/windows/marklight.ico`, and `packaging/windows/marklight.exe.manifest` (`asInvoker`, Windows 10/11 compatibility, PerMonitorV2 DPI, UTF-8). The release profile uses `opt-level = 3`, `lto = "thin"`, and `strip = "debuginfo"` to avoid heuristic false positives from aggressive size optimization.

The executable is built for the Windows GUI subsystem, so launching it does not open a console window; CI verifies the PE subsystem is Windows GUI (2). CI builds with the dynamic MSVC CRT by default to further reduce antivirus heuristic false positives; this relies on the Microsoft Visual C++ Redistributable (`vcruntime140.dll`), already present on most Windows 10/11 machines. For testing a standalone static-CRT build, run the workflow manually (`workflow_dispatch`) with the `static_crt` boolean input enabled. It still loads Windows system DLLs dynamically through Rune. On Windows, `~` expands from `%USERPROFILE%` when `HOME` is unset, so configuration lives in `%USERPROFILE%\.config\marklight\` and the default notes folder is `%USERPROFILE%\Documents\Marklight`.

### Code signing and trusting the Windows build

The workflow signs the executable with Authenticode (`signtool`, SHA-256, RFC 3161 timestamp) through `scripts/build-windows.ps1`. The signing provider is selected by the `WINDOWS_SIGNING_MODE` repository variable (default `auto`; explicit modes are `azure-key-vault`, `sslcom-esigner`, `custom`, and `pfx`):

- **`azure-key-vault`**: HSM-backed OV/EV certificate signed with `AzureSignTool`; secrets `AZURE_KEY_VAULT_URL`, `AZURE_KEY_VAULT_CERT_NAME`, `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`.
- **`sslcom-esigner`**: cloud OV/EV certificate via SSL.com eSigner (`CodeSignTool`); secrets `ESIGNER_USERNAME`, `ESIGNER_PASSWORD`, `ESIGNER_CREDENTIAL_ID`, `ESIGNER_TOTP_SECRET`.
- **`custom`**: custom HSM, DigiCert KeyLocker, or Sectigo command in `WINDOWS_SIGNING_COMMAND` using the `{FILE}` placeholder.
- **`pfx`**: legacy/internal or transitional self-signed certificate; secrets `WINDOWS_SIGNING_PFX_BASE64` and `WINDOWS_SIGNING_PFX_PASSWORD`.

Set `WINDOWS_REQUIRE_CA_CERT` (repository variable or `workflow_dispatch` input `require_ca_cert`) to fail CI if the signer is self-signed, and optionally pin the expected certificate with `WINDOWS_SIGNING_CERT_THUMBPRINT` and `WINDOWS_SIGNING_CERT_SUBJECT`. With a CA-issued certificate, CI validates strictly against Windows' public trust store (`signtool verify /pa /v`) and does not publish `marklight-codesign.cer` to the GitHub Release.

The legacy self-signed PFX flow still uses the committed certificate at [`packaging/windows/marklight-codesign.cer`](packaging/windows/marklight-codesign.cer) (`CN=Marklight`). Such builds show **Unknown publisher** on SmartScreen even though the signature verifies. To trust one locally, import the public certificate into your user's Trusted Root store and check the signature:

```powershell
Import-Certificate -FilePath .\marklight-codesign.cer -CertStoreLocation Cert:\CurrentUser\Root
Get-AuthenticodeSignature (Get-ChildItem .\Marklight-*-x86_64.exe | Select-Object -First 1).FullName
```

Only trust the certificate if you downloaded it from this repository or its releases and the executable's SHA-256 matches the `.sha256` release asset. See [`docs/windows-signing-and-av.md`](docs/windows-signing-and-av.md) for the full signing setup, SmartScreen/Trend Micro false-positive submission runbook, and release checklist.

## Shortcuts

- `Ctrl+N` new note, `Ctrl+W` close tab, `Ctrl+Tab` / `Ctrl+Shift+Tab` cycle tabs, `Ctrl+1..9` jump to tab.
- `Ctrl+B` toggle sidebar, `Ctrl+E` cycle mode (`Raw` / `Preview` / `Read`), `Ctrl+Shift+A` archive or restore active note.
- `Ctrl+S` save now (autosaves after 500 ms idle), `F2` rename note, `Ctrl+,` settings.
