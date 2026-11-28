param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Programs\FerroPDF")
)

$ErrorActionPreference = "SilentlyContinue"
Write-Host "==> Disinstallazione FerroPDF..." -ForegroundColor Yellow

Stop-Process -Name "ferropdf" -Force -ErrorAction SilentlyContinue

$StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\FerroPDF"
if (Test-Path $StartMenuDir) { Remove-Item -Recurse -Force $StartMenuDir }

$DesktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "FerroPDF.lnk"
if (Test-Path $DesktopLink) { Remove-Item -Force $DesktopLink }

Remove-Item -Path "HKCU:\Software\Classes\FerroPDF.PDF" -Recurse -Force
Remove-ItemProperty -Path "HKCU:\Software\Classes\.pdf\OpenWithProgids" -Name "FerroPDF.PDF" -Force
Remove-Item -Path "HKCU:\Software\FerroPDF" -Recurse -Force
Remove-ItemProperty -Path "HKCU:\Software\RegisteredApplications" -Name "FerroPDF" -Force
Remove-Item -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\FerroPDF" -Recurse -Force

if (Test-Path $InstallDir) {
    Start-Sleep -Milliseconds 300
    Remove-Item -Recurse -Force $InstallDir
}

Write-Host "==> FerroPDF disinstallato correttamente." -ForegroundColor Green
