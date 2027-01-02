# Packs what `cargo build --release` made into RustedIslet-win-x64.zip, for a release.
param (
    [Parameter(Mandatory)][string]$Version,
    [string]$Out = "."
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$from = Join-Path ([IO.Path]::GetTempPath()) ("RustedIslet-pack-" + [Guid]::NewGuid())
[void](New-Item -ItemType Directory $from)
try {
    Copy-Item "$root\target\release\rustedislet.exe", "$root\target\release\rustedislet-settings.exe", "$root\target\release\rustedislet-player.exe" $from
    Copy-Item "$root\crates\island\assets\tray.ico" "$from\islet.ico"
    # The licences ask to go wherever the programs go.
    Copy-Item "$root\LICENSE" "$from\LICENSE.txt"
    Copy-Item "$root\LICENSES.txt" $from
    # Signed with the rest, so an old release can't be passed off as a new one.
    [IO.File]::WriteAllText("$from\version.txt", $Version)
    Compress-Archive "$from\*" (Join-Path $Out "RustedIslet-win-x64.zip") -Force
}
finally {
    Remove-Item $from -Recurse -Force
}
