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

function Get-SigningMissingEnv {
    param(
        [Parameter(Mandatory = $true)][string]$SigningMode
    )
    $required = switch ($SigningMode) {
        "azure-key-vault" {
            @(
                "AZURE_KEY_VAULT_URL", "AZURE_KEY_VAULT_CERT_NAME",
                "AZURE_TENANT_ID", "AZURE_CLIENT_ID", "AZURE_CLIENT_SECRET"
            )
        }
        "sslcom-esigner" {
            @(
                "ESIGNER_USERNAME", "ESIGNER_PASSWORD",
                "ESIGNER_CREDENTIAL_ID", "ESIGNER_TOTP_SECRET"
            )
        }
        "custom" {
            @("WINDOWS_SIGNING_COMMAND")
        }
        "pfx" {
            @("WINDOWS_SIGNING_PFX_BASE64", "WINDOWS_SIGNING_PFX_PASSWORD")
        }
        default {
            @()
        }
    }
    return @($required | Where-Object {
        [string]::IsNullOrWhiteSpace([Environment]::GetEnvironmentVariable($_))
    })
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
        $resolvedExe = (Resolve-Path $exe).Path
        $versionInfo = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($resolvedExe)
        if ($versionInfo.ProductName -cne "Marklight") {
            $actualProductName = if ($null -eq $versionInfo.ProductName) {
                "<missing>"
            } else {
                $versionInfo.ProductName
            }
            throw "Expected PE ProductName 'Marklight', got '$actualProductName' in $exe"
        }
        if ([string]::IsNullOrWhiteSpace($versionInfo.FileVersion)) {
            throw "Expected a non-empty PE FileVersion in $exe"
        }
        Write-Host "Verified PE metadata: ProductName=$($versionInfo.ProductName), FileVersion=$($versionInfo.FileVersion)"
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
        if (-not (Test-Path $unsigned)) {
            throw "Staged unsigned executable not found at $unsigned"
        }
        Copy-Item $unsigned $signedExe -Force

        $timestamps = @(
            "https://timestamp.digicert.com",
            "http://timestamp.digicert.com",
            "https://timestamp.sectigo.com",
            "http://timestamp.sectigo.com"
        )

        $mode = $env:WINDOWS_SIGNING_MODE
        if ([string]::IsNullOrWhiteSpace($mode)) {
            $mode = "auto"
        }
        $mode = $mode.Trim().ToLowerInvariant()
        $allowedModes = @(
            "auto", "azure-key-vault", "sslcom-esigner", "custom", "pfx"
        )
        if ($allowedModes -notcontains $mode) {
            throw "Unsupported WINDOWS_SIGNING_MODE '$mode'. Supported modes: $($allowedModes -join ', ')."
        }

        $supportedModesMessage = @(
            "Supported signing modes:",
            "auto,",
            "azure-key-vault (AZURE_KEY_VAULT_URL + AZURE_KEY_VAULT_CERT_NAME),",
            "sslcom-esigner (ESIGNER_USERNAME + ESIGNER_PASSWORD +",
            "ESIGNER_CREDENTIAL_ID + ESIGNER_TOTP_SECRET),",
            "custom (WINDOWS_SIGNING_COMMAND),",
            "pfx (WINDOWS_SIGNING_PFX_BASE64 + WINDOWS_SIGNING_PFX_PASSWORD)."
        ) -join " "

        $resolvedMode = $null
        $missingEnv = @()
        if ($mode -eq "auto") {
            # Detection priority: CA/HSM-backed modes before the legacy PFX.
            foreach ($candidate in @("azure-key-vault", "sslcom-esigner", "custom", "pfx")) {
                $candidateMissing = @(Get-SigningMissingEnv -SigningMode $candidate)
                if ($candidateMissing.Count -eq 0) {
                    $resolvedMode = $candidate
                    break
                }
            }
        } else {
            $missingEnv = @(Get-SigningMissingEnv -SigningMode $mode)
            if ($missingEnv.Count -eq 0) {
                $resolvedMode = $mode
            }
        }

        if (-not $resolvedMode) {
            if ($env:GITHUB_EVENT_NAME -eq "pull_request") {
                $message = @(
                    "Signing credentials are unavailable for this pull",
                    "request; producing an unsigned build artifact only."
                ) -join " "
                Write-Host "::warning::$message"
                Write-GitHubOutput "signed" "false"
                Write-GitHubOutput "signing_mode" "none"
                exit 0
            }
            if ($mode -ne "auto" -and $missingEnv.Count -gt 0) {
                throw "Signing mode '$mode' is missing required configuration: $($missingEnv -join ', '). $supportedModesMessage"
            }
            throw "No Windows signing credentials are configured (WINDOWS_SIGNING_MODE=$mode). $supportedModesMessage"
        }

        Write-Host "Signing with mode: $resolvedMode"
        $signed = $false

        switch ($resolvedMode) {
            "azure-key-vault" {
                $azureTool = Get-Command "AzureSignTool.exe" -ErrorAction Ignore
                if (-not $azureTool) {
                    $azureTool = Get-Command "AzureSignTool" -ErrorAction Ignore
                }
                if (-not $azureTool) {
                    Write-Host "AzureSignTool not found; installing via dotnet tool..."
                    $dotnet = Get-Command "dotnet" -ErrorAction Ignore
                    if (-not $dotnet) {
                        throw "dotnet is required to install AzureSignTool"
                    }
                    & dotnet tool install --global AzureSignTool
                    if ($LASTEXITCODE -ne 0) {
                        throw "dotnet tool install --global AzureSignTool failed with exit code $LASTEXITCODE"
                    }
                    $dotnetTools = Join-Path $env:USERPROFILE ".dotnet\tools"
                    if ((Test-Path $dotnetTools) -and ($env:PATH -notlike "*$dotnetTools*")) {
                        Add-Content -Path $env:GITHUB_PATH -Value $dotnetTools
                        $env:PATH = "$dotnetTools;$env:PATH"
                    }
                    $azureTool = Get-Command "AzureSignTool.exe" -ErrorAction Ignore
                    if (-not $azureTool) {
                        $azureTool = Get-Command "AzureSignTool" -ErrorAction Ignore
                    }
                    if (-not $azureTool) {
                        throw "AzureSignTool was not found after installation"
                    }
                }
                $azureArgs = @(
                    "sign",
                    "-kvu", $env:AZURE_KEY_VAULT_URL,
                    "-kvc", $env:AZURE_KEY_VAULT_CERT_NAME,
                    "-fd", "sha256",
                    "-td", "sha256"
                )
                $servicePrincipalValues = @(
                    $env:AZURE_TENANT_ID,
                    $env:AZURE_CLIENT_ID,
                    $env:AZURE_CLIENT_SECRET
                )
                $servicePrincipalCount = @(
                    $servicePrincipalValues |
                        Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
                ).Count
                if ($servicePrincipalCount -eq 3) {
                    $azureArgs += @(
                        "-kvt", $env:AZURE_TENANT_ID,
                        "-kvi", $env:AZURE_CLIENT_ID,
                        "-kvs", $env:AZURE_CLIENT_SECRET
                    )
                } else {
                    Write-Host "Azure service principal credentials not fully set; using Azure default credential (managed identity)"
                }
                foreach ($timestamp in $timestamps) {
                    Copy-Item $unsigned $signedExe -Force
                    $signArgs = $azureArgs + @("-tr", $timestamp, $signedExe)
                    & $azureTool.Source @signArgs
                    if ($LASTEXITCODE -eq 0) {
                        Write-Host "Signed with Azure Key Vault using timestamp $timestamp"
                        $signed = $true
                        break
                    }
                    $message = @(
                        "AzureSignTool sign failed with timestamp",
                        "$timestamp (exit code $LASTEXITCODE)"
                    ) -join " "
                    Write-Warning $message
                }
            }
            "sslcom-esigner" {
                $esignerPath = $env:ESIGNER_CODESIGNTOOL_PATH
                if (-not [string]::IsNullOrWhiteSpace($esignerPath)) {
                    if (-not (Test-Path $esignerPath)) {
                        throw "ESIGNER_CODESIGNTOOL_PATH does not exist: $esignerPath"
                    }
                    $toolCommand = (Resolve-Path $esignerPath).Path
                } else {
                    $found = Get-Command "CodeSignTool.bat" -ErrorAction Ignore
                    if (-not $found) {
                        $found = Get-Command "CodeSignTool" -ErrorAction Ignore
                    }
                    if (-not $found) {
                        throw "CodeSignTool was not found; set ESIGNER_CODESIGNTOOL_PATH or add CodeSignTool to PATH"
                    }
                    $toolCommand = $found.Source
                }
                $outputDir = Join-Path $env:RUNNER_TEMP "marklight-esigner-output"
                if (Test-Path $outputDir) {
                    Remove-Item -Recurse -Force $outputDir
                }
                $null = New-Item -ItemType Directory -Force -Path $outputDir
                try {
                    $inputPath = (Resolve-Path $unsigned).Path
                    $esignerArgs = @(
                        "sign",
                        "-username=$($env:ESIGNER_USERNAME)",
                        "-password=$($env:ESIGNER_PASSWORD)",
                        "-credential_id=$($env:ESIGNER_CREDENTIAL_ID)",
                        "-totp_secret=$($env:ESIGNER_TOTP_SECRET)",
                        "-input_file_path=$inputPath",
                        "-output_dir_path=$outputDir"
                    )
                    & $toolCommand @esignerArgs
                    if ($LASTEXITCODE -ne 0) {
                        throw "CodeSignTool sign failed with exit code $LASTEXITCODE"
                    }
                    $esignerOutput = Join-Path $outputDir (Split-Path $unsigned -Leaf)
                    if (-not (Test-Path $esignerOutput)) {
                        throw "CodeSignTool did not produce expected signed file at $esignerOutput"
                    }
                    Copy-Item $esignerOutput $signedExe -Force
                    Write-Host "Signed with SSL.com eSigner"
                    $signed = $true
                } finally {
                    if (Test-Path $outputDir) {
                        Remove-Item -Recurse -Force $outputDir
                    }
                }
            }
            "custom" {
                if (-not $env:WINDOWS_SIGNING_COMMAND.Contains("{FILE}")) {
                    throw "WINDOWS_SIGNING_COMMAND must include the {FILE} placeholder."
                }
                $quotedPath = '"' + (Resolve-Path $signedExe).Path + '"'
                $commandText = $env:WINDOWS_SIGNING_COMMAND.Replace("{FILE}", $quotedPath)
                Write-Host "Running custom Windows signing command"
                $wrappedCommand = @(
                    $commandText,
                    'if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { exit $LASTEXITCODE }'
                ) -join "`n"
                & pwsh -NoProfile -Command $wrappedCommand
                if ($LASTEXITCODE -ne 0) {
                    throw "Custom signing command failed with exit code $LASTEXITCODE"
                }
                $signed = $true
            }
            "pfx" {
                $base64 = $env:WINDOWS_SIGNING_PFX_BASE64
                $password = $env:WINDOWS_SIGNING_PFX_PASSWORD
                $pfxPath = Join-Path $env:RUNNER_TEMP "marklight-signing.pfx"
                try {
                    $pfxBytes = [Convert]::FromBase64String($base64)
                    [System.IO.File]::WriteAllBytes($pfxPath, $pfxBytes)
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
                } finally {
                    if (Test-Path $pfxPath) {
                        Remove-Item -LiteralPath $pfxPath -Force
                    }
                }
            }
        }

        if (-not $signed) {
            throw "Signing failed in mode '$resolvedMode'."
        }
        Write-GitHubOutput "signed" "true"
        Write-GitHubOutput "signing_mode" $resolvedMode
        break
    }

    "Verify" {
        $exe = "dist/marklight-signed.exe"
        if (-not (Test-Path $exe)) {
            throw "Signed executable not found at $exe"
        }
        $signature = Get-AuthenticodeSignature -FilePath $exe
        if (-not $signature.SignerCertificate) {
            throw "Executable has no signer certificate."
        }
        $signer = $signature.SignerCertificate
        $isSelfSigned = ($signer.Subject -eq $signer.Issuer)
        $caIssued = -not $isSelfSigned
        if ($isSelfSigned -and ($env:WINDOWS_REQUIRE_CA_CERT -eq "true")) {
            throw "Refusing a self-signed signing certificate because WINDOWS_REQUIRE_CA_CERT=true; configure a CA-issued OV/EV code-signing certificate."
        }

        if ($isSelfSigned) {
            $certPath = "packaging/windows/marklight-codesign.cer"
            if (-not (Test-Path $certPath)) {
                throw "Public signing certificate not found at $certPath"
            }
            $resolvedCert = (Resolve-Path $certPath).Path
            $publicCert = [X509Certificate2]::new($resolvedCert)
            $expected = $publicCert.Thumbprint.ToUpperInvariant()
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
            # A self-signed build needs its public cert trusted on the runner.
            # Headless windows-latest blocks on the CurrentUser\Root confirmation
            # prompt, so import it into the elevated machine root store. A
            # CA-issued cert must validate through the public chain instead.
            $importArgs = @{
                FilePath = $certPath
                CertStoreLocation = "Cert:\LocalMachine\Root"
            }
            $null = Import-Certificate @importArgs

            $signature = Get-AuthenticodeSignature -FilePath $exe
            if (-not $signature.SignerCertificate) {
                throw "Executable has no signer certificate after trust import."
            }
            $signer = $signature.SignerCertificate
        } else {
            Write-Host "CA-issued certificate detected; validating against the public trust store without importing local roots"
            if ($signature.Status.ToString() -ne "Valid") {
                $status = $signature.Status
                $detail = $signature.StatusMessage
                throw "Authenticode verification failed: $status - $detail"
            }
            $expectedThumbprint = $env:WINDOWS_SIGNING_CERT_THUMBPRINT
            if (-not [string]::IsNullOrWhiteSpace($expectedThumbprint)) {
                $normalizedExpected = ($expectedThumbprint -replace '[\s:]', '').ToUpperInvariant()
                $normalizedActual = ($signer.Thumbprint -replace '[\s:]', '').ToUpperInvariant()
                if ($normalizedActual -ne $normalizedExpected) {
                    throw "Signer thumbprint $($signer.Thumbprint) does not match expected $expectedThumbprint"
                }
            }
            $expectedSubject = $env:WINDOWS_SIGNING_CERT_SUBJECT
            if (-not [string]::IsNullOrWhiteSpace($expectedSubject)) {
                if ($signer.Subject -ne $expectedSubject) {
                    throw "Unexpected signer subject: $($signer.Subject) (expected $expectedSubject)"
                }
            }
        }

        Write-Host "Authenticode status: $($signature.Status)"
        Write-Host "Signer subject: $($signer.Subject)"
        Write-Host "Signer issuer: $($signer.Issuer)"
        Write-Host "Signer thumbprint: $($signer.Thumbprint)"
        if ($signature.Status.ToString() -ne "Valid") {
            $status = $signature.Status
            $detail = $signature.StatusMessage
            throw "Authenticode verification failed: $status - $detail"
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

        $caIssuedValue = if ($caIssued) { "true" } else { "false" }
        Write-GitHubOutput "ca_issued" $caIssuedValue

        $trustLabel = if ($caIssued) {
            "CA-issued (public trust)"
        } else {
            "Self-signed"
        }
        $summary = @(
            "## Windows x64 Authenticode verification",
            "",
            ("- Status: " + $signature.Status),
            ("- Trust: " + $trustLabel),
            ("- Signer subject: " + $signer.Subject),
            ("- Signer issuer: " + $signer.Issuer),
            ("- Signer thumbprint: " + $signer.Thumbprint),
            ("- Timestamp signer: " + $stamper.Subject)
        ) -join "`n"
        Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $summary
        break
    }

    "Package" {
        $version = Get-MarklightVersion
        $signed = $env:SIGNED -eq "true"
        $caIssued = $env:CA_ISSUED -eq "true"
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
        if ($signed -and (-not $caIssued) -and (Test-Path $certSource)) {
            Copy-Item $certSource "dist/marklight-codesign.cer" -Force
        }
        $intermediates = @(
            "dist/marklight-unsigned.exe",
            "dist/marklight-signed.exe"
        )
        Remove-Item $intermediates -ErrorAction Ignore
        Write-GitHubOutput "asset" $assetName
        Write-GitHubOutput "sha256" $hash
        Write-Host "Packaged $assetName (SHA256 $hash, signed=$signed, ca_issued=$caIssued)"

        $summaryLines = @(
            "## Windows x64 artifact",
            "",
            "- Asset: $assetName",
            "- SHA256: $hash",
            "- Signed: $signed",
            "- CA-issued: $caIssued"
        )
        if ($signed) {
            $trustLabel = if ($caIssued) {
                "CA-issued (public trust)"
            } else {
                "Self-signed"
            }
            $summaryLines += "- Trust: $trustLabel"
            $artifactSignature = Get-AuthenticodeSignature -FilePath $assetPath
            if ($artifactSignature.SignerCertificate) {
                $artifactSigner = $artifactSignature.SignerCertificate
                $summaryLines += "- Signer subject: $($artifactSigner.Subject)"
                $summaryLines += "- Signer issuer: $($artifactSigner.Issuer)"
                $summaryLines += "- Signer thumbprint: $($artifactSigner.Thumbprint)"
            }
        }
        $summaryLines += @(
            "",
            "### Antivirus / False Positive Submission Summary",
            "",
            "- VirusTotal: https://www.virustotal.com/gui/file/$hash",
            "- Microsoft Defender/SmartScreen submission: https://www.microsoft.com/en-us/wdsi/filesubmission",
            "- Trend Micro submission: https://success.trendmicro.com/"
        )
        $summary = $summaryLines -join "`n"
        Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $summary
        break
    }
}
