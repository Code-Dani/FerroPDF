param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Programs\FerroPDF"),
    [switch]$NoDesktopShortcut = $false,
    [switch]$TrustCert = $false
)

$ErrorActionPreference = "Stop"
$SourceDir = Split-Path -Parent $MyInvocation.MyCommand.Path

if (-not (Test-Path (Join-Path $SourceDir "ferropdf.exe"))) {
    throw "ferropdf.exe non trovato in $SourceDir. Esegui questo script dalla cartella estratta di FerroPDF."
}

$Version = (Get-Item (Join-Path $SourceDir "ferropdf.exe")).VersionInfo.ProductVersion
if (-not $Version) { $Version = "1.3.0" }
$DisplayVersion = ($Version -replace '\.0$', '')

Write-Host "==> Installazione FerroPDF v$DisplayVersion in $InstallDir ..." -ForegroundColor Cyan
Stop-Process -Name "ferropdf" -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 250
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$FilesToCopy = @(
    "ferropdf.exe",
    "ferropdf-cli.exe",
    "pdfium.dll",
    "README.md",
    "CHANGELOG.md",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "SECURITY.md",
    "uninstall-ferropdf.ps1",
    "Disinstalla-FerroPDF.bat",
    "FerroPDF-Local-Dev.cer"
)

foreach ($f in $FilesToCopy) {
    $src = Join-Path $SourceDir $f
    if (Test-Path $src) {
        Copy-Item $src (Join-Path $InstallDir $f) -Force
    }
}

$ExePath = Join-Path $InstallDir "ferropdf.exe"
$UninstallScript = Join-Path $InstallDir "uninstall-ferropdf.ps1"

# Create Start Menu & Desktop shortcuts
$WshShell = New-Object -ComObject WScript.Shell
$StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\FerroPDF"
New-Item -ItemType Directory -Force -Path $StartMenuDir | Out-Null

$StartShortcut = $WshShell.CreateShortcut((Join-Path $StartMenuDir "FerroPDF.lnk"))
$StartShortcut.TargetPath = $ExePath
$StartShortcut.WorkingDirectory = $InstallDir
$StartShortcut.IconLocation = "$ExePath,0"
$StartShortcut.Description = "FerroPDF — Editor e Lettore PDF Open-Source in Rust"
$StartShortcut.Save()

if (-not $NoDesktopShortcut) {
    $DesktopDir = [Environment]::GetFolderPath("Desktop")
    $DesktopShortcut = $WshShell.CreateShortcut((Join-Path $DesktopDir "FerroPDF.lnk"))
    $DesktopShortcut.TargetPath = $ExePath
    $DesktopShortcut.WorkingDirectory = $InstallDir
    $DesktopShortcut.IconLocation = "$ExePath,0"
    $DesktopShortcut.Description = "FerroPDF — Editor e Lettore PDF Open-Source in Rust"
    $DesktopShortcut.Save()
}

# Register per-user .pdf file association (zero admin required)
$ProgKey = "HKCU:\Software\Classes\FerroPDF.PDF"
New-Item -Path "$ProgKey\DefaultIcon" -Force | Out-Null
New-Item -Path "$ProgKey\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path $ProgKey -Name "(Default)" -Value "FerroPDF Document"
Set-ItemProperty -Path "$ProgKey\DefaultIcon" -Name "(Default)" -Value "`"$ExePath`",0"
Set-ItemProperty -Path "$ProgKey\shell\open\command" -Name "(Default)" -Value "`"$ExePath`" `"%1`""

New-Item -Path "HKCU:\Software\Classes\.pdf\OpenWithProgids" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\Classes\.pdf\OpenWithProgids" -Name "FerroPDF.PDF" -Value ""

New-Item -Path "HKCU:\Software\FerroPDF\Capabilities\FileAssociations" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\FerroPDF\Capabilities" -Name "ApplicationName" -Value "FerroPDF"
Set-ItemProperty -Path "HKCU:\Software\FerroPDF\Capabilities" -Name "ApplicationDescription" -Value "Lettore ed editor PDF nativo offline"
Set-ItemProperty -Path "HKCU:\Software\FerroPDF\Capabilities\FileAssociations" -Name ".pdf" -Value "FerroPDF.PDF"

New-Item -Path "HKCU:\Software\RegisteredApplications" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\RegisteredApplications" -Name "FerroPDF" -Value "Software\FerroPDF\Capabilities"

# Register in Windows Settings -> Installed Apps (Add/Remove Programs, per-user)
$UninstallReg = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\FerroPDF"
New-Item -Path $UninstallReg -Force | Out-Null
Set-ItemProperty -Path $UninstallReg -Name "DisplayName" -Value "FerroPDF"
Set-ItemProperty -Path $UninstallReg -Name "DisplayVersion" -Value $DisplayVersion
Set-ItemProperty -Path $UninstallReg -Name "Publisher" -Value "FerroPDF Open-Source Project"
Set-ItemProperty -Path $UninstallReg -Name "DisplayIcon" -Value "`"$ExePath`",0"
Set-ItemProperty -Path $UninstallReg -Name "InstallLocation" -Value $InstallDir
Set-ItemProperty -Path $UninstallReg -Name "UninstallString" -Value "powershell.exe -ExecutionPolicy Bypass -File `"$UninstallScript`""
Set-ItemProperty -Path $UninstallReg -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallReg -Name "NoRepair" -Value 1 -Type DWord

# Optional: trust local self-signed dev certificate (prompts Windows confirmation only if not already trusted)
$CerFile = Join-Path $InstallDir "FerroPDF-Local-Dev.cer"
if ($TrustCert -and (Test-Path $CerFile)) {
    $CertObj = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($CerFile)
    $AlreadyRoot = Get-ChildItem Cert:\CurrentUser\Root | Where-Object { $_.Thumbprint -eq $CertObj.Thumbprint }
    $AlreadyPub = Get-ChildItem Cert:\CurrentUser\TrustedPublisher | Where-Object { $_.Thumbprint -eq $CertObj.Thumbprint }
    if (-not $AlreadyRoot) {
        Write-Host "==> Installazione certificato pubblico locale nell'archivio utente..." -ForegroundColor Yellow
        Import-Certificate -FilePath $CerFile -CertStoreLocation "Cert:\CurrentUser\Root" | Out-Null
    }
    if (-not $AlreadyPub) {
        Import-Certificate -FilePath $CerFile -CertStoreLocation "Cert:\CurrentUser\TrustedPublisher" | Out-Null
    }
}

Write-Host ""
Write-Host "==> FerroPDF v$DisplayVersion installato con successo!" -ForegroundColor Green
Write-Host "    Percorso : $InstallDir"
Write-Host "    Avvio    : Menu Start -> FerroPDF (o collegamento Desktop)"
Write-Host "    Rimozione: Impostazioni -> App installate -> FerroPDF"
