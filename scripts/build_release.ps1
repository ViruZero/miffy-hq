$ErrorActionPreference = "Stop"
$env:CARGO_BUILD_JOBS = "4"

Write-Host "1/3 Running unit tests..." -ForegroundColor Cyan
cargo test

Write-Host "2/3 Building optimized release binary..." -ForegroundColor Cyan
cargo build --release

Write-Host "3/3 Assembling Windows Installer package..." -ForegroundColor Cyan
$pkgRoot = Join-Path (Get-Location) "dist\Miffy-HQ-Installer"
$appDir  = Join-Path $pkgRoot "app"
if (Test-Path $pkgRoot) { Remove-Item -Recurse -Force $pkgRoot }
New-Item -ItemType Directory -Force (Join-Path $appDir "scripts") | Out-Null

Copy-Item "target\release\miffy-hq.exe" (Join-Path $appDir "miffy-hq.exe")
Copy-Item -Recurse "assets" (Join-Path $appDir "assets")
if (Test-Path "scripts\render_problem_diagram.py") {
    Copy-Item "scripts\render_problem_diagram.py" (Join-Path $appDir "scripts\render_problem_diagram.py")
}
Copy-Item "scripts\installer_template.ps1" (Join-Path $pkgRoot "Install-MiffyHQ.ps1")

@(
    "@echo off",
    "powershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0Install-MiffyHQ.ps1`"",
    "pause"
) | Set-Content -Encoding ASCII (Join-Path $pkgRoot "Install-or-Update.bat")

@(
    "Miffy HQ — Windows Installer & Updater",
    "======================================",
    "INSTALL / UPDATE:",
    "  1. Extract this entire ZIP folder first (do not run from inside the ZIP).",
    "  2. Double-click 'Install-or-Update.bat'.",
    "  3. Launch Miffy HQ from your Desktop or Start Menu shortcut.",
    "",
    "FUTURE UPDATES:",
    "  Re-running 'Install-or-Update.bat' with a newer ZIP updates only the app,",
    "  artwork, and scripts. Your profile, Groq API key, tasks, calendar, and",
    "  notebooks in %LOCALAPPDATA%\Miffy-HQ\data\ stay untouched.",
    "",
    "OPTIONAL (for Notebook Picture Problems & PDF import):",
    "  pip install pillow pypdf"
) | Set-Content -Encoding UTF8 (Join-Path $pkgRoot "README.txt")

$zip = Join-Path (Get-Location) "dist\Miffy-HQ-Windows-Installer.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$pkgRoot\*" -DestinationPath $zip

$sizeMb = [Math]::Round((Get-Item $zip).Length / 1MB, 1)
Write-Host ""
Write-Host "Installer ZIP ready ($sizeMb MB): $zip" -ForegroundColor Green
