$ErrorActionPreference = "Stop"
$srcApp = Join-Path $PSScriptRoot "app"
$installDir = Join-Path $env:LOCALAPPDATA "Miffy-HQ"
$isUpdate = Test-Path (Join-Path $installDir "miffy-hq.exe")

Write-Host ""
if ($isUpdate) {
    Write-Host "Updating Miffy HQ in $installDir (keeping your data/ folder safe)..." -ForegroundColor Cyan
} else {
    Write-Host "Installing Miffy HQ to $installDir..." -ForegroundColor Cyan
}

# Close Miffy HQ if currently running
$running = Get-Process -Name "miffy-hq" -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "Closing running Miffy HQ instance..." -ForegroundColor Yellow
    $running | Stop-Process -Force
    Start-Sleep -Milliseconds 600
}

New-Item -ItemType Directory -Force $installDir | Out-Null
New-Item -ItemType Directory -Force (Join-Path $installDir "scripts") | Out-Null

# Replace app binary, assets, and scripts ONLY — never touch data/
Copy-Item -Force (Join-Path $srcApp "miffy-hq.exe") (Join-Path $installDir "miffy-hq.exe")

$destAssets = Join-Path $installDir "assets"
if (Test-Path $destAssets) { Remove-Item -Recurse -Force $destAssets }
Copy-Item -Recurse -Force (Join-Path $srcApp "assets") $destAssets

Copy-Item -Recurse -Force (Join-Path $srcApp "scripts\*") (Join-Path $installDir "scripts")

# Create Desktop and Start Menu shortcuts with WorkingDirectory set to $installDir
$exePath = Join-Path $installDir "miffy-hq.exe"
$iconPath = Join-Path $installDir "assets\app_icon.ico"
$wsh = New-Object -ComObject WScript.Shell

$shortcutPaths = @(
    (Join-Path ([Environment]::GetFolderPath("Desktop")) "Miffy HQ.lnk"),
    (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Miffy HQ.lnk")
)

foreach ($lnkPath in $shortcutPaths) {
    $sc = $wsh.CreateShortcut($lnkPath)
    $sc.TargetPath = $exePath
    $sc.WorkingDirectory = $installDir
    if (Test-Path $iconPath) { $sc.IconLocation = "$iconPath,0" }
    $sc.Description = "Miffy HQ - Cozy AI Workspace"
    $sc.Save()
}

# Optional check for Python + Pillow (used only for Notebook picture problem diagrams)
$hasPillow = $false
try {
    & python -c "import PIL" 2>$null
    if ($LASTEXITCODE -eq 0) { $hasPillow = $true }
} catch {}

Write-Host ""
Write-Host "Done! Miffy HQ is installed at: $installDir" -ForegroundColor Green
Write-Host "Shortcuts added to Desktop and Start Menu." -ForegroundColor Green
if (-not $hasPillow) {
    Write-Host "Note: Install Python + Pillow (pip install pillow) on this PC if you want Notebook Picture Problem diagrams." -ForegroundColor Yellow
}

$launch = Read-Host "Launch Miffy HQ now? (Y/n)"
if ($launch -eq "" -or $launch -match "^[Yy]") {
    Start-Process -FilePath $exePath -WorkingDirectory $installDir
}
