param(
    [switch]$SelfSignedDev = $false,
    [switch]$SkipBuild = $false
)

$ErrorActionPreference = "Stop"
$env:PATH = "$env:USERPROFILE\.cargo\bin;" + $env:PATH

$Version = (Get-Content "VERSION" -Raw).Trim()
Write-Host "==> Packaging FerroPDF v$Version (win-x64)..." -ForegroundColor Cyan

if (-not $SkipBuild) {
    Write-Host "==> Building optimized --release binaries..." -ForegroundColor Cyan
    cargo build --release --workspace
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

# Optional Authenticode Signing
if ($env:FERROPDF_SIGN_PFX -and (Test-Path $env:FERROPDF_SIGN_PFX)) {
    Write-Host "==> Signing executables with PFX certificate..." -ForegroundColor Yellow
    $SignTool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue | Select-Object -Last 1 -ExpandProperty FullName
    if (-not $SignTool) {
        $SignTool = "signtool.exe"
    }
    $FilesToSign = @("$StageDir\ferropdf.exe", "$StageDir\ferropdf-cli.exe")
    if (Test-Path "$StageDir\pdfium.dll") {
        $FilesToSign += "$StageDir\pdfium.dll"
    }
    & $SignTool sign /fd SHA256 /tr "http://timestamp.digicert.com" /td SHA256 /f $env:FERROPDF_SIGN_PFX /p $env:FERROPDF_SIGN_PASSWORD @FilesToSign
} elseif ($SelfSignedDev) {
    Write-Host "==> Signing executables with local Self-Signed Developer Certificate..." -ForegroundColor Yellow
    $Cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Subject -eq "CN=FerroPDF Local Dev" } | Select-Object -First 1
    if (-not $Cert) {
        $Cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=FerroPDF Local Dev" -CertStoreLocation "Cert:\CurrentUser\My" -NotAfter (Get-Date).AddYears(3)
    }
    Set-AuthenticodeSignature -FilePath "$StageDir\ferropdf.exe" -Certificate $Cert -HashAlgorithm SHA256 | Out-Null
    Set-AuthenticodeSignature -FilePath "$StageDir\ferropdf-cli.exe" -Certificate $Cert -HashAlgorithm SHA256 | Out-Null
    if (Test-Path "$StageDir\pdfium.dll") {
        Set-AuthenticodeSignature -FilePath "$StageDir\pdfium.dll" -Certificate $Cert -HashAlgorithm SHA256 | Out-Null
    }
}

if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -Force

$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLower()
"$Hash  FerroPDF-v$Version-win-x64.zip" | Set-Content -Path $HashPath -Encoding ASCII

Write-Host "==> Release package ready:" -ForegroundColor Green
Write-Host "    Folder : $StageDir"
Write-Host "    Archive: $ZipPath"
Write-Host "    SHA256 : $Hash"
