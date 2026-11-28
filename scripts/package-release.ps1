param(
    [switch]$SelfSignedDev = $false,
    [switch]$TrustLocalCert = $false,
    [switch]$SkipBuild = $false
)

$ErrorActionPreference = "Stop"
$env:PATH = "$env:USERPROFILE\.cargo\bin;" + $env:PATH

$Version = (Get-Content "VERSION" -Raw).Trim()
Write-Host "==> Packaging FerroPDF v$Version (win-x64)..." -ForegroundColor Cyan

if (-not $SkipBuild) {
    Write-Host "==> Building optimized --release binaries (with stripped local paths)..." -ForegroundColor Cyan
    $RepoRoot = (Get-Location).Path
    $CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
    $RustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE ".rustup" }
    $Sep = [string][char]0x1F
    $Flags = @()
    if ($env:CARGO_ENCODED_RUSTFLAGS) {
        $Flags += $env:CARGO_ENCODED_RUSTFLAGS
    } elseif ($env:RUSTFLAGS) {
        $Flags += ($env:RUSTFLAGS -split '\s+' | Where-Object { $_ })
        Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
    }
    $Flags += "--remap-path-prefix=$RepoRoot=/src"
    $Flags += "--remap-path-prefix=$CargoHome=/cargo"
    $Flags += "--remap-path-prefix=$RustupHome=/rustup"
    $Flags += "--remap-path-prefix=$($env:USERPROFILE)=/user"
    $env:CARGO_ENCODED_RUSTFLAGS = $Flags -join $Sep
    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }
}

$StageDir = "dist\FerroPDF-v$Version-win-x64"
$ZipPath  = "dist\FerroPDF-v$Version-win-x64.zip"
$HashPath = "$ZipPath.sha256"

if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

Copy-Item "target\release\ferropdf.exe" "$StageDir\ferropdf.exe" -Force
Copy-Item "target\release\ferropdf-cli.exe" "$StageDir\ferropdf-cli.exe" -Force

if (Test-Path "assets\bin\pdfium.dll") {
    Copy-Item "assets\bin\pdfium.dll" "$StageDir\pdfium.dll" -Force
}

Copy-Item "README.md" "$StageDir\README.md" -Force
Copy-Item "LICENSE-MIT" "$StageDir\LICENSE-MIT" -Force
Copy-Item "LICENSE-APACHE" "$StageDir\LICENSE-APACHE" -Force
Copy-Item "CHANGELOG.md" "$StageDir\CHANGELOG.md" -Force
if (Test-Path "SECURITY.md") {
    Copy-Item "SECURITY.md" "$StageDir\SECURITY.md" -Force
}

# Bundle per-user zero-admin installer & uninstaller right inside the package
if (Test-Path "scripts\install-ferropdf.ps1") {
    Copy-Item "scripts\install-ferropdf.ps1" "$StageDir\install-ferropdf.ps1" -Force
    Copy-Item "scripts\uninstall-ferropdf.ps1" "$StageDir\uninstall-ferropdf.ps1" -Force
    "@echo off`r`npowershell -ExecutionPolicy Bypass -File `"%~dp0install-ferropdf.ps1`" -TrustCert`r`npause`r`n" |
        Set-Content -Path "$StageDir\Installa-FerroPDF.bat" -Encoding ASCII
    "@echo off`r`npowershell -ExecutionPolicy Bypass -File `"%~dp0uninstall-ferropdf.ps1`"`r`npause`r`n" |
        Set-Content -Path "$StageDir\Disinstalla-FerroPDF.bat" -Encoding ASCII
}

# Helper for Authenticode signing
$DevCert = $null
$SignTool = $null
if ($env:FERROPDF_SIGN_PFX -and (Test-Path $env:FERROPDF_SIGN_PFX)) {
    $SignTool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue | Select-Object -Last 1 -ExpandProperty FullName
    if (-not $SignTool) { $SignTool = "signtool.exe" }
} elseif ($SelfSignedDev) {
    $DevCert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Subject -eq "CN=FerroPDF Local Dev" } | Select-Object -First 1
    if (-not $DevCert) {
        $DevCert = New-SelfSignedCertificate `
            -Type CodeSigningCert `
            -Subject "CN=FerroPDF Local Dev" `
            -FriendlyName "FerroPDF Local Code Signing" `
            -KeyAlgorithm RSA `
            -KeyLength 3072 `
            -HashAlgorithm SHA256 `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -NotAfter (Get-Date).AddYears(5)
    }

    # Export public .cer (never private key) into package so Installa-FerroPDF.bat can trust it locally
    Export-Certificate -Cert $DevCert -FilePath "$StageDir\FerroPDF-Local-Dev.cer" -Force | Out-Null

    if ($TrustLocalCert) {
        Write-Host "==> Installing public certificate into CurrentUser Root & TrustedPublisher stores..." -ForegroundColor Yellow
        $AlreadyRoot = Get-ChildItem Cert:\CurrentUser\Root | Where-Object { $_.Thumbprint -eq $DevCert.Thumbprint }
        if (-not $AlreadyRoot) {
            Import-Certificate -FilePath "$StageDir\FerroPDF-Local-Dev.cer" -CertStoreLocation "Cert:\CurrentUser\Root" | Out-Null
        }
        $AlreadyPub = Get-ChildItem Cert:\CurrentUser\TrustedPublisher | Where-Object { $_.Thumbprint -eq $DevCert.Thumbprint }
        if (-not $AlreadyPub) {
            Import-Certificate -FilePath "$StageDir\FerroPDF-Local-Dev.cer" -CertStoreLocation "Cert:\CurrentUser\TrustedPublisher" | Out-Null
        }
    }
}

function Sign-Binary([string]$FilePath) {
    if (-not (Test-Path $FilePath)) { return }
    if ($SignTool) {
        & $SignTool sign /fd SHA256 /tr "http://timestamp.digicert.com" /td SHA256 /f $env:FERROPDF_SIGN_PFX /p $env:FERROPDF_SIGN_PASSWORD $FilePath
    } elseif ($DevCert) {
        Set-AuthenticodeSignature -FilePath $FilePath -Certificate $DevCert -HashAlgorithm SHA256 | Out-Null
    }
}

if ($SignTool -or $DevCert) {
    Write-Host "==> Signing release binaries..." -ForegroundColor Yellow
    Sign-Binary "$StageDir\ferropdf.exe"
    Sign-Binary "$StageDir\ferropdf-cli.exe"
    Sign-Binary "$StageDir\pdfium.dll"
}

if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -Force

$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLower()
"$Hash  FerroPDF-v$Version-win-x64.zip" | Set-Content -Path $HashPath -Encoding ASCII

# Optional: build single-file Inno Setup installer (.exe) if ISCC.exe is installed
$Iscc = (Get-Command "iscc.exe" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source)
if (-not $Iscc) {
    $Iscc = Get-ChildItem `
        "$env:LOCALAPPDATA\Programs\Inno Setup*\ISCC.exe", `
        "C:\Program Files (x86)\Inno Setup*\ISCC.exe", `
        "C:\Program Files\Inno Setup*\ISCC.exe" `
        -ErrorAction SilentlyContinue |
        Select-Object -Last 1 -ExpandProperty FullName
}
$SetupPath = $null
if ($Iscc -and (Test-Path "scripts\installer.iss")) {
    Write-Host "==> Building Windows Setup installer via Inno Setup ($Iscc)..." -ForegroundColor Cyan
    & $Iscc "/DAppVersion=$Version" "scripts\installer.iss"
    $CandidateSetup = "dist\FerroPDF-v$Version-win-x64-Setup.exe"
    if (Test-Path $CandidateSetup) {
        Sign-Binary $CandidateSetup
        $SetupHash = (Get-FileHash -Path $CandidateSetup -Algorithm SHA256).Hash.ToLower()
        "$SetupHash  FerroPDF-v$Version-win-x64-Setup.exe" | Set-Content -Path "$CandidateSetup.sha256" -Encoding ASCII
        $SetupPath = $CandidateSetup
    }
}

Write-Host "==> Release package ready:" -ForegroundColor Green
Write-Host "    Folder : $StageDir"
Write-Host "    Archive: $ZipPath"
Write-Host "    SHA256 : $Hash"
if ($SetupPath) {
    Write-Host "    Setup  : $SetupPath" -ForegroundColor Green
} else {
    Write-Host "    Installer (no-admin): $StageDir\Installa-FerroPDF.bat" -ForegroundColor Yellow
}
