# Uninstall Serin Player cleanly (optional: -RemoveHistory)
param(
    [switch]$RemoveHistory
)
$ErrorActionPreference = "SilentlyContinue"

Get-Process -Name "serin-player" | Stop-Process -Force
Start-Sleep -Milliseconds 300

$InstallDir = Join-Path $env:LOCALAPPDATA "SerinPlayer"
if (Test-Path $InstallDir) {
    Remove-Item $InstallDir -Recurse -Force
    Write-Host "Folder aplikasi dihapus: $InstallDir" -ForegroundColor Green
}

$DesktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "Serin Player.lnk"
if (Test-Path $DesktopLink) { Remove-Item $DesktopLink -Force }

$StartLink = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Serin Player.lnk"
if (Test-Path $StartLink) { Remove-Item $StartLink -Force }

if ($RemoveHistory) {
    $ConfigDir = Join-Path $env:APPDATA "serin-player"
    if (Test-Path $ConfigDir) {
        Remove-Item $ConfigDir -Recurse -Force
        Write-Host "Riwayat & pengaturan dihapus: $ConfigDir" -ForegroundColor Yellow
    }
}

Write-Host "Serin Player berhasil di-uninstall." -ForegroundColor Green
