# Install Serin Player cleanly to %LOCALAPPDATA%\SerinPlayer with shortcuts
$ErrorActionPreference = "Stop"

$InstallDir = Join-Path $env:LOCALAPPDATA "SerinPlayer"
$ExeTarget = Join-Path $InstallDir "serin-player.exe"
$SourceExe = Join-Path $PSScriptRoot "..\serin-player.exe"
if (-not (Test-Path $SourceExe)) {
    $SourceExe = Join-Path $PSScriptRoot "serin-player.exe"
}
if (-not (Test-Path $SourceExe)) {
    Write-Host "serin-player.exe tidak ditemukan di sebelah installer." -ForegroundColor Red
    exit 1
}

# Stop old running instances first
Get-Process -Name "serin-player" -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -Path $SourceExe -Destination $ExeTarget -Force

# Copy helper scripts alongside exe
Get-ChildItem -Path $PSScriptRoot -Filter "*.ps1" | ForEach-Object {
    Copy-Item -Path $_.FullName -Destination (Join-Path $InstallDir $_.Name) -Force
}

# Create Desktop & Start Menu shortcuts
$WshShell = New-Object -ComObject WScript.Shell
$DesktopShortcut = $WshShell.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Desktop")) "Serin Player.lnk"))
$DesktopShortcut.TargetPath = $ExeTarget
$DesktopShortcut.WorkingDirectory = $InstallDir
$DesktopShortcut.Description = "Serin Media Player"
$DesktopShortcut.Save()

$StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$StartShortcut = $WshShell.CreateShortcut((Join-Path $StartMenuDir "Serin Player.lnk"))
$StartShortcut.TargetPath = $ExeTarget
$StartShortcut.WorkingDirectory = $InstallDir
$StartShortcut.Description = "Serin Media Player"
$StartShortcut.Save()

Write-Host "Serin Player berhasil dipasang di $InstallDir" -ForegroundColor Green
Write-Host "Shortcut dibuat di Desktop & Start Menu." -ForegroundColor Green
