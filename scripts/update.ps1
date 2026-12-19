# Auto-update Serin Player from GitHub Releases (NaelWasTaken/serin-player)
$ErrorActionPreference = "Stop"

$Repo = "NaelWasTaken/serin-player"
$InstallDir = Join-Path $env:LOCALAPPDATA "SerinPlayer"
$TempDir = Join-Path $env:TEMP "serin-player-update"
$ZipPath = Join-Path $TempDir "serin-player-windows-x64.zip"

Write-Host "Mengecek rilis terbaru $Repo ..." -ForegroundColor Cyan
$Latest = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ "User-Agent" = "SerinPlayerUpdater" }
$Tag = $Latest.tag_name
$Asset = $Latest.assets | Where-Object { $_.name -eq "serin-player-windows-x64.zip" } | Select-Object -First 1

if (-not $Asset) {
    Write-Host "Asset serin-player-windows-x64.zip belum ditemukan pada rilis $Tag." -ForegroundColor Yellow
    exit 1
}

Write-Host "Mengunduh versi terbaru: $Tag ..." -ForegroundColor Cyan
if (Test-Path $TempDir) { Remove-Item $TempDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null
Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $ZipPath -UseBasicParsing

Write-Host "Menutup Serin Player lama & memasang $Tag ..." -ForegroundColor Cyan
Get-Process -Name "serin-player" -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 400

Expand-Archive -Path $ZipPath -DestinationPath (Join-Path $TempDir "extracted") -Force
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -Path (Join-Path $TempDir "extracted\*") -Destination $InstallDir -Recurse -Force

# Update Desktop & Start Menu shortcuts if missing
$ExeTarget = Join-Path $InstallDir "serin-player.exe"
$WshShell = New-Object -ComObject WScript.Shell
$DesktopShortcut = $WshShell.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Desktop")) "Serin Player.lnk"))
$DesktopShortcut.TargetPath = $ExeTarget
$DesktopShortcut.WorkingDirectory = $InstallDir
$DesktopShortcut.Save()

$StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$StartShortcut = $WshShell.CreateShortcut((Join-Path $StartMenuDir "Serin Player.lnk"))
$StartShortcut.TargetPath = $ExeTarget
$StartShortcut.WorkingDirectory = $InstallDir
$StartShortcut.Save()

Remove-Item $TempDir -Recurse -Force
Write-Host "Berhasil diperbarui ke $Tag! Menjalankan Serin Player..." -ForegroundColor Green
Start-Process -FilePath $ExeTarget
