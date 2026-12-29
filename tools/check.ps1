# Run while rustedislet.exe is open. Fails over 15 MB of private memory or if graphics files are loaded.
$p = Get-Process rustedislet -ErrorAction Stop | Select-Object -First 1
$mb = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)
$graphics = @($p.Modules.ModuleName | Where-Object { $_ -match '^(d3d|dxgi|d2d1|dxcore|nv|ig)' })
"Private memory: $mb MB (limit 15)"
"Graphics files: $(if ($graphics) { $graphics -join ', ' } else { 'none' })"
if ($mb -ge 15 -or $graphics) { 'FAILED'; exit 1 }
'PASSED'
