# Removes Rusted Islet:
#   irm https://raw.githubusercontent.com/Prathambist/RustedIslet/main/uninstall.ps1 | iex
param ([switch]$Yes)

$ErrorActionPreference = 'Stop'

$InstallDir = Join-Path $env:LOCALAPPDATA "RustedIslet"
$Shortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Rusted Islet.lnk"
$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
# Only what the installer and updater put there.
$Files = "rustedislet.exe", "rustedislet-settings.exe", "rustedislet-player.exe", "islet.ico"
$Files += $Files | ForEach-Object { "$_.old" }
$Files += "failed.txt"

function Uninstall-RustedIslet {
    Write-Host ""
    Write-Host "  This removes Rusted Islet from $InstallDir, the Start menu and sign-in."
    Write-Host "  Your settings stay in $(Join-Path $env:APPDATA 'RustedIslet')."
    if (-not $Yes -and (Read-Host "  Continue? [y/N]") -notmatch '^\s*(y|yes)\s*$') {
        Write-Host "  Nothing was changed."
        return
    }

    $running = Get-Process "rustedislet", "rustedislet-settings", "rustedislet-player" -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and (Split-Path $_.Path) -eq $InstallDir }
    if ($running) {
        $running | Stop-Process -Force
        $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
    }
    foreach ($file in $Files) {
        $path = Join-Path $InstallDir $file
        if (Test-Path $path) { Remove-Item $path -Force }
    }
    if ((Test-Path $InstallDir) -and -not (Get-ChildItem $InstallDir -Force)) { Remove-Item $InstallDir }
    if (Test-Path $Shortcut) { Remove-Item $Shortcut -Force }
    $program = Join-Path $InstallDir "rustedislet.exe"
    if ((Get-ItemProperty $RunKey).RustedIslet -eq "`"$program`"") { Remove-ItemProperty $RunKey "RustedIslet" }
    Write-Host "  Removed." -ForegroundColor Green
    Write-Host ""
}

try { Uninstall-RustedIslet }
catch { Write-Host "  $($_.Exception.Message)" -ForegroundColor Red }
