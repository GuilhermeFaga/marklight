using namespace System.Security.Cryptography.X509Certificates

param(
    [Parameter(Mandatory = $true)]
    [ValidateSet("Build", "Stage", "Sign", "Verify", "Package")]
    [string]$Action
)

$ErrorActionPreference = "Stop"

function Write-GitHubOutput {
    param(
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][string]$Value
    )
    Add-Content -Path $env:GITHUB_OUTPUT -Value "$Name=$Value"
}

function Get-MarklightVersion {
    $pattern = '^version\s*=\s*"([^"]+)"'
    $match = Select-String -Path "Cargo.toml" -Pattern $pattern |
        Select-Object -First 1
    if (-not $match) {
        throw "Could not read package version from Cargo.toml"
    }
    return $match.Matches[0].Groups[1].Value
}

function Find-SignTool {
    $candidates = @()
    $kits = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
    if (Test-Path $kits) {
        $pattern = Join-Path $kits "*\x64\signtool.exe"
        $found = @(Get-ChildItem $pattern -ErrorAction Ignore)
        $candidates += $found
        $legacy = Join-Path $kits "x64\signtool.exe"
        if (Test-Path $legacy) {
            $candidates += Get-Item $legacy
        }
    }
    if ($candidates.Count -eq 0) {
        $command = Get-Command "signtool.exe" -ErrorAction Ignore
        if ($command) {
            $candidates += Get-Item $command.Source
        }
    }
    if ($candidates.Count -eq 0) {
        throw "signtool.exe was not found on the runner"
    }
    $ranked = foreach ($candidate in $candidates) {
        $parent = Split-Path $candidate.DirectoryName -Parent
        $versionName = Split-Path $parent -Leaf
        try {
            $rank = [version]$versionName
        } catch {
            $rank = [version]"0.0"
        }
        [pscustomobject]@{ Rank = $rank; Path = $candidate.FullName }
    }
    $sorted = $ranked | Sort-Object Rank -Descending
    return ($sorted | Select-Object -First 1).Path
}

switch ($Action) {
    "Build" {
        $target = "x86_64-pc-windows-msvc"
        cargo fetch --locked --target $target
        if ($LASTEXITCODE -ne 0) {
            throw "cargo fetch failed with exit code $LASTEXITCODE"
        }

        # The pinned Rune rev omits Win32_System_Variant from its windows
        # crate features unless Rune's media feature is enabled. Enable the
        # feature in the fetched dependency manifest so jump_list's
        # PROPVARIANT/IPropertyStore APIs compile without touching Cargo.lock.
        $metaArgs = @(
            "metadata", "--locked", "--format-version", "1",
            "--filter-platform", $target
        )
        $metadataJson = & cargo @metaArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo metadata failed with exit code $LASTEXITCODE"
        }
        $metadata = $metadataJson | ConvertFrom-Json
        $runePackage = $metadata.packages |
            Where-Object { $_.name -eq "rune" } |
            Select-Object -First 1
        if (-not $runePackage) {
            throw "Could not find the rune dependency in cargo metadata"
        }
        $manifestPath = $runePackage.manifest_path
        $manifest = Get-Content -Raw -Path $manifestPath
        if (-not $manifest.Contains("Win32_System_Variant")) {
            $needle = @(
                '"Win32_UI_Shell_PropertiesSystem",',
                '"Win32_UI_WindowsAndMessaging"]'
            ) -join " "
            if (-not $manifest.Contains($needle)) {
                throw "Could not locate Rune windows dependency features"
            }
            $prefix = $needle.Substring(0, $needle.Length - 1)
            $replacement = $prefix + ', "Win32_System_Variant"]'
            $patched = $manifest.Replace($needle, $replacement)
            Set-Content -Path $manifestPath -Value $patched -NoNewline
            Write-Host "Patched Rune manifest with Win32_System_Variant"
        }

        cargo build --release --locked --target $target
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
        $exe = "target/$target/release/marklight.exe"
        if (-not (Test-Path $exe)) {
            throw "Expected executable not found at $exe"
        }
        $bytes = [System.IO.File]::ReadAllBytes($exe)
        if ($bytes.Length -lt 64 -or [BitConverter]::ToUInt16($bytes, 0) -ne 0x5A4D) {
            throw "Built executable is not a valid PE file: $exe"
        }
        $peOffset = [BitConverter]::ToInt32($bytes, 0x3C)
        $subsystem = [BitConverter]::ToUInt16($bytes, $peOffset + 24 + 68)
        if ($subsystem -ne 2) {
            throw "Expected Windows GUI subsystem (2) to avoid a console window, got subsystem $subsystem"
        }
        Write-Host "Built $exe ($($bytes.Length) bytes, PE subsystem: Windows GUI)"
        break
    }

    "Stage" {
        $version = Get-MarklightVersion
        $null = New-Item -ItemType Directory -Force -Path "dist"
        $built = "target/x86_64-pc-windows-msvc/release/marklight.exe"
        if (-not (Test-Path $built)) {
            throw "Expected executable not found at $built"
        }
        $staged = "dist/marklight-unsigned.exe"
        Copy-Item $built $staged -Force
        Write-GitHubOutput "version" $version

        $signtool = Find-SignTool
        Write-Host "Using signtool: $signtool"
        $signtoolDir = Split-Path $signtool -Parent
        Add-Content -Path $env:GITHUB_PATH -Value $signtoolDir
        break
    }

    "Sign" {
        $unsigned = "dist/marklight-unsigned.exe"
        $signedExe = "dist/marklight-signed.exe"
        Copy-Item $unsigned $signedExe -Force
        $base64 = $env:WINDOWS_SIGNING_PFX_BASE64
        $password = $env:WINDOWS_SIGNING_PFX_PASSWORD
        $hasBase64 = -not [string]::IsNullOrEmpty($base64)
        $hasPassword = -not [string]::IsNullOrEmpty($password)
        if (-not ($hasBase64 -and $hasPassword)) {
            if ($env:GITHUB_EVENT_NAME -eq "pull_request") {
                $message = @(
                    "Signing secrets are unavailable for this pull",
                    "request; producing an unsigned build artifact only."
                ) -join " "
                Write-Host "::warning::$message"
                Write-GitHubOutput "signed" "false"
                exit 0
            }
            $message = @(
                "Signing secrets WINDOWS_SIGNING_PFX_BASE64 and",
                "WINDOWS_SIGNING_PFX_PASSWORD must be configured."
            ) -join " "
            throw $message
        }

        $pfxPath = Join-Path $env:RUNNER_TEMP "marklight-signing.pfx"
        try {
            $pfxBytes = [Convert]::FromBase64String($base64)
            [System.IO.File]::WriteAllBytes($pfxPath, $pfxBytes)
            $timestamps = @(
                "https://timestamp.digicert.com",
                "http://timestamp.digicert.com",
                "https://timestamp.sectigo.com",
                "http://timestamp.sectigo.com"
            )
            $signed = $false
            foreach ($timestamp in $timestamps) {
                Copy-Item $unsigned $signedExe -Force
                $signArgs = @(
                    "sign", "/fd", "sha256",
                    "/f", $pfxPath,
                    "/p", $password,
                    "/tr", $timestamp,
                    "/td", "sha256",
                    $signedExe
                )
                & signtool.exe @signArgs
                if ($LASTEXITCODE -eq 0) {
                    Write-Host "Signed with timestamp $timestamp"
                    $signed = $true
                    break
                }
                $message = @(
                    "signtool sign failed with timestamp",
                    "$timestamp (exit code $LASTEXITCODE)"
                ) -join " "
                Write-Warning $message
            }
            if (-not $signed) {
                throw "signtool sign failed with all timestamp servers."
            }
        } finally {
            if (Test-Path $pfxPath) {
                Remove-Item -LiteralPath $pfxPath -Force
            }
        }
        Write-GitHubOutput "signed" "true"
        break
    }

    "Verify" {
        $exe = "dist/marklight-signed.exe"
        $certPath = "packaging/windows/marklight-codesign.cer"
        if (-not (Test-Path $certPath)) {
            throw "Public signing certificate not found at $certPath"
        }
        $resolvedCert = (Resolve-Path $certPath).Path
        $publicCert = [X509Certificate2]::new($resolvedCert)
        $expected = $publicCert.Thumbprint.ToUpperInvariant()
        # A self-signed build needs its public cert trusted on the runner.
        # Headless windows-latest blocks on the CurrentUser\Root confirmation
        # prompt, so import it into the elevated machine root store. A
        # CA-issued cert must validate through the public chain instead.
        if ($publicCert.Subject -eq $publicCert.Issuer) {
            $importArgs = @{
                FilePath = $certPath
                CertStoreLocation = "Cert:\LocalMachine\Root"
            }
            $null = Import-Certificate @importArgs
        }

        $signature = Get-AuthenticodeSignature -FilePath $exe
        Write-Host "Authenticode status: $($signature.Status)"
        if (-not $signature.SignerCertificate) {
            throw "Executable has no signer certificate."
        }
        $signer = $signature.SignerCertificate
        Write-Host "Signer subject: $($signer.Subject)"
        Write-Host "Signer thumbprint: $($signer.Thumbprint)"
        if ($signature.Status.ToString() -ne "Valid") {
            $status = $signature.Status
            $detail = $signature.StatusMessage
            throw "Authenticode verification failed: $status - $detail"
        }
        if ($signer.Thumbprint.ToUpperInvariant() -ne $expected) {
            $message = @(
                "Signer thumbprint $($signer.Thumbprint) does not",
                "match expected $expected"
            ) -join " "
            throw $message
        }
        if ($signer.Subject -ne $publicCert.Subject) {
            throw "Unexpected signer subject: $($signer.Subject)"
        }
        $stamper = $signature.TimeStamperCertificate
        if (-not $stamper) {
            throw "Executable is not timestamped."
        }
        Write-Host "Timestamp signer: $($stamper.Subject)"

        & signtool.exe verify /pa /v $exe
        if ($LASTEXITCODE -ne 0) {
            throw "signtool verify failed with exit code $LASTEXITCODE"
        }

        $summary = @(
            "## Windows x64 Authenticode verification",
            "",
            ("- Status: " + $signature.Status),
            ("- Signer: " + $signer.Subject),
            ("- Signer thumbprint: " + $signer.Thumbprint),
            ("- Timestamp signer: " + $stamper.Subject)
        ) -join "`n"
        Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $summary
        break
    }

    "Package" {
        $version = Get-MarklightVersion
        $signed = $env:SIGNED -eq "true"
        $source = "dist/marklight-signed.exe"
        if (-not (Test-Path $source)) {
            throw "Staged executable missing at $source"
        }
        $arch = "x86_64"
        if (-not $signed) {
            $arch = "x86_64-unsigned"
        }
        $assetName = "Marklight-$version-$arch.exe"
        $assetPath = Join-Path "dist" $assetName
        Copy-Item $source $assetPath -Force
        $fileHash = Get-FileHash -Path $assetPath -Algorithm SHA256
        $hash = $fileHash.Hash.ToLowerInvariant()
        $checksumPath = Join-Path "dist" "$assetName.sha256"
        $checksumLine = "$hash  $assetName`n"
        [System.IO.File]::WriteAllText($checksumPath, $checksumLine)
        $certSource = "packaging/windows/marklight-codesign.cer"
        Copy-Item $certSource "dist/marklight-codesign.cer" -Force
        $intermediates = @(
            "dist/marklight-unsigned.exe",
            "dist/marklight-signed.exe"
        )
        Remove-Item $intermediates -ErrorAction Ignore
        Write-GitHubOutput "asset" $assetName
        Write-GitHubOutput "sha256" $hash
        Write-Host "Packaged $assetName (SHA256 $hash, signed=$signed)"

        $summary = @(
            "## Windows x64 artifact",
            "",
            ("- Asset: " + $assetName),
            ("- SHA256: " + $hash),
            ("- Signed: " + $signed)
        ) -join "`n"
        Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $summary
        break
    }
}
