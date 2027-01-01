# Saves a picture of the Settings window, with its own empty data. Build it first: cargo build -p settings
param(
    [Parameter(Mandatory)][string]$Out,
    [string]$Page = 'Island',
    [string]$Palette = 'Graphite'
)
$ErrorActionPreference = 'Stop'
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
$program = Join-Path $PSScriptRoot '..\..\..\..\target\debug\rustedislet-settings.exe' | Resolve-Path

Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Drawing; using System.Runtime.InteropServices;
public class Shot {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string type, string name);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr dc, uint how);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Area area);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    struct Area { public int L, T, R, B; }
    public static bool Open() { return FindWindow("RustedIsletSettings", null) != IntPtr.Zero; }
    public static void Save(string file) {
        SetProcessDpiAwarenessContext((IntPtr)(-4));
        var window = FindWindow("RustedIsletSettings", null);
        Area a; GetWindowRect(window, out a);
        using (var picture = new Bitmap(a.R - a.L, a.B - a.T)) {
            using (var g = Graphics.FromImage(picture)) {
                var dc = g.GetHdc(); PrintWindow(window, dc, 2); g.ReleaseHdc(dc);
            }
            picture.Save(file);
        }
    }
}
'@

# A second one would only bring the owner's window to the front.
if ([Shot]::Open()) { throw 'A Settings window is open already. Ask the owner to close it.' }

$data = Join-Path ([IO.Path]::GetTempPath()) ('rustedislet-shot-' + [Guid]::NewGuid()) # its parent has no Islet folder to copy
[void](New-Item -ItemType Directory $data)
$before = $env:RUSTEDISLET_DATA
try {
    # Without a byte order mark or anything else the owner's file wouldn't have.
    [IO.File]::WriteAllText("$data\settings.json", (@{ SettingsPalette = $Palette } | ConvertTo-Json))
    $env:RUSTEDISLET_DATA = $data
    $started = Start-Process $program "--page `"$Page`"" -PassThru
    for ($i = 0; $i -lt 50 -and -not [Shot]::Open(); $i++) { Start-Sleep -Milliseconds 100 }
    if (-not [Shot]::Open()) { throw "The window didn't open." }
    Start-Sleep -Milliseconds 800
    [Shot]::Save($Out)
    "Saved $Out"
}
finally {
    $env:RUSTEDISLET_DATA = $before
    if ($started -and -not $started.HasExited) { $started.Kill(); $started.WaitForExit() }
    Remove-Item $data -Recurse -Force
}
