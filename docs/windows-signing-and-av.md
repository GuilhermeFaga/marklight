# Windows signing, PE metadata, and antivirus false-positive runbook

This guide covers how Marklight's Windows x64 executable is built, signed with a CA-issued OV/EV code-signing certificate, and validated against Windows Defender SmartScreen and Trend Micro false positives. Release automation lives in [`.github/workflows/windows-release.yml`](../.github/workflows/windows-release.yml) and [`scripts/build-windows.ps1`](../scripts/build-windows.ps1).

## 1. PE metadata and build configuration

On Windows, `build.rs` uses `winresource` to embed release metadata directly into `marklight.exe`:

- **`VERSIONINFO`**: `ProductName = Marklight`, `FileDescription = Marklight Markdown Notepad`, `OriginalFilename = marklight.exe`, and the package version read from `Cargo.toml`.
- **Icon**: [`packaging/windows/marklight.ico`](../packaging/windows/marklight.ico) becomes the executable icon shown in Explorer, shortcuts, and the taskbar.
- **Application manifest**: [`packaging/windows/marklight.exe.manifest`](../packaging/windows/marklight.exe.manifest) declares `asInvoker` execution level, Windows 10/11 compatibility, PerMonitorV2 DPI awareness, and UTF-8 active code page.

The release profile in `Cargo.toml` uses `opt-level = 3`, `lto = "thin"`, and `strip = "debuginfo"`. This replaces the previous aggressive size-oriented profile (`opt-level = "z"`, `lto = "fat"`, `strip = true`, `panic = "abort"`). Compact, fully stripped binaries built with fat LTO and abort-on-panic resemble packed malware to heuristic scanners; the new profile keeps the binary reasonably small while producing more conventional code and metadata.

Windows CI builds with the **dynamic MSVC CRT by default**, which also reduces antivirus heuristic false positives. A dynamic CRT build requires the Microsoft Visual C++ Redistributable (`vcruntime140.dll`), which is already installed on most Windows 10/11 machines. If a static-CRT build is needed for testing, run the workflow manually (`workflow_dispatch`) with the `static_crt` boolean input enabled.

The executable is built for the Windows GUI subsystem (`windows_subsystem = "windows"`), and CI verifies that the PE subsystem is Windows GUI (2) so launching the app never opens a console window.

## 2. CA-issued OV/EV Authenticode signing

Signing is driven by the `WINDOWS_SIGNING_MODE` repository variable. It defaults to `auto` (use whichever signing method is configured), or can be set explicitly to one of:

| `WINDOWS_SIGNING_MODE` | Provider | GitHub secrets required |
| --- | --- | --- |
| `azure-key-vault` | OV/EV HSM-backed certificate in Azure Key Vault, signed with `AzureSignTool` | `AZURE_KEY_VAULT_URL`, `AZURE_KEY_VAULT_CERT_NAME`, `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET` |
| `sslcom-esigner` | Cloud OV/EV certificate via SSL.com eSigner (`CodeSignTool`) | `ESIGNER_USERNAME`, `ESIGNER_PASSWORD`, `ESIGNER_CREDENTIAL_ID`, `ESIGNER_TOTP_SECRET` |
| `custom` | Custom HSM, DigiCert KeyLocker, Sectigo, or another signing CLI | `WINDOWS_SIGNING_COMMAND` (must contain the `{FILE}` placeholder) |
| `pfx` | PFX file — legacy/internal or transitional self-signed certificate | `WINDOWS_SIGNING_PFX_BASE64`, `WINDOWS_SIGNING_PFX_PASSWORD` |

For `sslcom-esigner`, you can optionally set the `ESIGNER_CODESIGNTOOL_PATH` repository variable if `CodeSignTool` is installed outside `PATH`. For `custom`, the workflow replaces `{FILE}` in `WINDOWS_SIGNING_COMMAND` with the path to the staged executable; the command must sign that file in place using SHA-256 and an RFC 3161 timestamp. Keep all credentials in GitHub Actions repository secrets — never in the workflow file or logs.

### Verification guardrails

- **`WINDOWS_REQUIRE_CA_CERT`** (repository variable, or the `workflow_dispatch` boolean input `require_ca_cert`): when enabled, CI fails if the signer certificate is self-signed. Enable it for OV/EV releases.
- **`WINDOWS_SIGNING_CERT_THUMBPRINT`** and **`WINDOWS_SIGNING_CERT_SUBJECT`** (optional repository variables): pin the expected CA-issued certificate so a misconfigured or swapped signer fails verification.
- When the executable is signed by a public CA, CI validates the chain strictly against Windows' public trust store with `signtool verify /pa /v` and does **not** publish `marklight-codesign.cer` to the GitHub Release.
- For the legacy/transitional `pfx` self-signed mode, the committed public certificate at [`packaging/windows/marklight-codesign.cer`](../packaging/windows/marklight-codesign.cer) is included so users can manually trust the build. Verify the SHA-256 against the `.sha256` release asset before importing:

```powershell
Import-Certificate -FilePath .\marklight-codesign.cer -CertStoreLocation Cert:\CurrentUser\Root
Get-AuthenticodeSignature (Get-ChildItem .\Marklight-*-x86_64.exe | Select-Object -First 1).FullName
```

## 3. Why SmartScreen and Trend Micro alert

Fresh unsigned or unknown builds commonly trigger warnings even when benign:

- **Self-signed certificate or zero reputation.** A self-signed certificate shows **Unknown publisher** on SmartScreen. Even a CA-issued OV certificate starts with no download reputation; SmartScreen reputation accumulates as more users download and run the same signed binary. An **EV** certificate is recognized as a verified publisher immediately and avoids most unknown-publisher friction, whereas an **OV** certificate typically needs accumulated reputation before SmartScreen warnings subside.
- **Missing PE metadata.** Binaries without `VERSIONINFO` (product name, description, version), an icon, or an application manifest look like repackaged or malicious payloads to scanners.
- **Packing and static-CRT heuristics.** Aggressive optimization (`opt-level = "z"`, fat LTO, full stripping, `panic = "abort"`) and statically linked CRT code can resemble packer/loader patterns used by malware.
- **Mark of the Web (MOTW).** Files downloaded through a browser or similar channel receive a Zone.Identifier stream (MOTW). SmartScreen evaluates MOTW-marked files, and a brand-new binary has no established reputation, so the warning appears on first download.

## 4. Pre-release validation

After the Windows CI job completes:

1. Open the GitHub Actions run and inspect the job summary. It records the signed executable's **SHA-256** and a **VirusTotal URL** in the form `https://www.virustotal.com/gui/file/<sha256>`.
2. Download the signed `Marklight-<version>-x86_64.exe` from the workflow artifact (or release) and verify its checksum against the `.sha256` file.
3. Upload the signed `.exe` to VirusTotal and check the detections list. If Microsoft Defender, Trend Micro, or another vendor flags it, submit false-positive reports before publishing.
4. Optionally inspect the PE metadata and signature locally:

```powershell
(Get-Item .\Marklight-*-x86_64.exe).VersionInfo | Format-List ProductName, FileDescription, FileVersion, OriginalFilename
signtool verify /pa /v .\Marklight-*-x86_64.exe
```

## 5. Microsoft Defender / SmartScreen false-positive submission

1. Open the Microsoft defender file submission portal: <https://www.microsoft.com/en-us/wdsi/filesubmission>
2. Sign in if prompted and choose **Software developer** as the submission type.
3. Upload the signed `.exe` (or provide the GitHub Release download URL) and fill in:
   - Marklight version (from `Cargo.toml`).
   - The SHA-256 from the CI job summary.
   - The GitHub Release URL.
   - Signer subject and certificate thumbprint, if available.
4. Select the report type that matches the issue (false positive for a detection, or incorrect warning for SmartScreen) and submit. Keep the submission confirmation for follow-up.
5. For every future release with new detections, repeat the submission with the new SHA-256 and release URL.

## 6. Trend Micro false-positive submission

1. Go to <https://success.trendmicro.com/> and search for **False Positive** / **File Reclassification** to open the appropriate false-positive submission form. Alternatively, open a support case from the Trend Micro Apex Central or Worry-Free Business Security console if your organization uses one.
2. Provide:
   - The signed `.exe` (upload or link to the GitHub Release asset).
   - The exact **SHA-256** from the CI job summary.
   - The **exact detection name** reported by Trend Micro (copy it verbatim from the scan console or alert).
   - The signer subject and certificate thumbprint.
   - The GitHub Release URL and, if available, the VirusTotal report URL.
   - A short description explaining that Marklight is a Markdown notepad developed by the publisher and requesting reclassification as clean/trusted.
3. If the detection is reputation- or URL-based rather than file-based, include the GitHub Release URL and publisher details so the site/URL reputation can be reviewed too.

## 7. Release checklist

- [ ] Version bumped in `Cargo.toml`; the PE `VERSIONINFO` embedded by `build.rs` matches.
- [ ] Signing configured: `WINDOWS_SIGNING_MODE` set appropriately and the required CA secrets present; `WINDOWS_REQUIRE_CA_CERT` enabled for OV/EV releases.
- [ ] Optional pins `WINDOWS_SIGNING_CERT_THUMBPRINT` and `WINDOWS_SIGNING_CERT_SUBJECT` match the expected certificate.
- [ ] CI build produced a Windows GUI subsystem executable with icon, manifest, and version metadata; dynamic CRT used unless `static_crt` was intentionally requested.
- [ ] Signature verification passed (timestamp present, `signtool verify /pa /v` successful, thumbprint/subject matched); no `marklight-codesign.cer` is attached for public-CA builds.
- [ ] Job summary SHA-256 recorded; `.sha256` asset downloaded and checked against the signed `.exe`.
- [ ] Signed `.exe` uploaded to VirusTotal; detections reviewed against `https://www.virustotal.com/gui/file/<sha256>`.
- [ ] Microsoft (WDSI, **Software developer**) and Trend Micro false-positive submissions filed if SmartScreen or Trend Micro flags the build, each including SHA-256, version, detection name where applicable, signer thumbprint, and GitHub Release URL.
- [ ] GitHub Release publishes `Marklight-<version>-x86_64.exe` and `Marklight-<version>-x86_64.exe.sha256` (plus `marklight-codesign.cer` only for legacy/transitional self-signed builds).
