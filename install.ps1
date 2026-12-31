# Installs or updates Rusted Islet for you alone, without administrator rights:
#   irm https://raw.githubusercontent.com/Prathambist/RustedIslet/main/install.ps1 | iex
param (
    [switch]$NoStartup,
    [switch]$Yes
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$DownloadUrl = "https://github.com/Prathambist/RustedIslet/releases/latest/download/RustedIslet-win-x64.zip"
# Anything not signed with this key is refused. The updater has the same one (crates/settings/src/update.rs).
$ReleaseKey = "<RSAKeyValue><Modulus>pNGdcQG3b4/+tGyz8nOOuKAg5bt235ti/0gbMawJifyY9cAMgk66W4/OnbUbXT9wc/2Gj7i+l9L1stssQHLdjWrfTC+H9luGw8QBkjTUkbbbs4WwixZi3Uihdi4F9RYk3I4pexhGh4m7drgZgP6COcrnPca66cc4HPbGigoNKCUHl7cdoDg+cy0oZyWV1ikJeBI1fqmA13de0rxS2kp8EkQw7SM/LSuJE1qXVy9M0aO5z3quChpasZurkoDM/tPThDJlZtQAVtXuUP4uqXMOu4kJa9KAdxvcNu1B+hEpuSYLDYN3/7d8pKA3Ux/hsIwP9y0CqHMOGpahGoehvvJqPEGgJm9NjqqvWi8d21j0ARqnUhQ+53OAgqxOdmrXmCCel7u5/Hf90vSAVDSGzhovoKnZRlcbHkHZVs6Nb6ql1CyU2Rux9ZOWHvi1lmE+zGJPr8dm9T1NzECIe7pp2lCOeePwWglghT0pwl1qZvd7HAf6eDA6x02DsRqmHxLyAuhJ</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>"

$InstallDir = Join-Path $env:LOCALAPPDATA "RustedIslet"
$Shortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Rusted Islet.lnk"
$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$Names = "rustedislet", "rustedislet-settings", "rustedislet-player"
$Files = "rustedislet.exe", "rustedislet-settings.exe", "rustedislet-player.exe", "islet.ico"

function Install-RustedIslet {
    Write-Host ""
    Write-Host "  Rusted Islet" -ForegroundColor White
    Write-Host "  This will:" -ForegroundColor Gray
    if (Get-Process $Names -ErrorAction SilentlyContinue) { Write-Host "    - close the island that's running now" }
    Write-Host "    - download the latest release from GitHub and check its signature"
    Write-Host "    - put it in $InstallDir"
    Write-Host "    - add it to the Start menu"
    if (-not $NoStartup) { Write-Host "    - start it when you sign in (you can turn that off in its settings)" }
    Write-Host ""
    if (-not $Yes -and (Read-Host "  Continue? [Y/n]") -notmatch '^\s*(y|yes)?\s*$') {
        Write-Host "  Nothing was changed."
        return
    }

    $work = Join-Path ([IO.Path]::GetTempPath()) ("RustedIslet-" + [Guid]::NewGuid())
    [void](New-Item -ItemType Directory $work)
    try {
        $zip = Join-Path $work "release.zip"
        try {
            Invoke-WebRequest $DownloadUrl -OutFile $zip -UseBasicParsing
            Invoke-WebRequest "$DownloadUrl.sig" -OutFile "$zip.sig" -UseBasicParsing
        }
        catch {
            throw "It couldn't be downloaded. Check your connection, and that there is a release: $_"
        }
        Write-Host "  Downloaded."

        $good = $false
        try {
            $rsa = New-Object Security.Cryptography.RSACryptoServiceProvider
            $rsa.FromXmlString($ReleaseKey)
            $signature = [Convert]::FromBase64String([IO.File]::ReadAllText("$zip.sig").Trim())
            $good = $rsa.VerifyData([IO.File]::ReadAllBytes($zip), "SHA256", $signature)
        }
        catch { }
        if (-not $good) { throw "This download isn't signed with the release key, so it wasn't installed." }
        Write-Host "  Its signature is right."

        $new = Join-Path $work "files"
        Expand-Archive $zip $new
        foreach ($file in $Files) {
            if (-not (Test-Path (Join-Path $new $file))) { throw "The release has no $file." }
        }

        # A player from another folder, such as a build of your own, is left alone.
        $running = Get-Process $Names -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -ne "rustedislet-player" -or ($_.Path -and (Split-Path $_.Path) -eq $InstallDir) }
        if ($running) {
            $running | Stop-Process -Force
            $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
        }
        [void](New-Item -ItemType Directory $InstallDir -Force)
        foreach ($file in $Files) { Copy-Item (Join-Path $new $file) $InstallDir -Force }
    }
    finally {
        Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
    }

    $program = Join-Path $InstallDir "rustedislet.exe"
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut)
    $link.TargetPath = $program
    $link.WorkingDirectory = $InstallDir
    $link.IconLocation = Join-Path $InstallDir "islet.ico"
    $link.Description = "A Dynamic Island for Windows"
    $link.Save()
    # The same entry its own menu and settings switch on and off.
    if (-not $NoStartup) { Set-ItemProperty $RunKey "RustedIslet" "`"$program`"" }

    Start-Process $program -WorkingDirectory $InstallDir
    Write-Host "  Installed. The island is on your screen." -ForegroundColor Green
    Write-Host "  Right-click it, or its icon beside the clock, for Settings."
    Write-Host ""
}

try { Install-RustedIslet }
catch { Write-Host "  $($_.Exception.Message)" -ForegroundColor Red }
