#requires -Version 7.0
# Diagnostic (Task 017): prints the top-level accessibility nodes (type, name, rectangle) of the program's OWN window on a synthetic one-clip library; nothing is clicked.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$run = Join-Path $Root ("perf-results/task017/ui-dump-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$clips = Join-Path $run 'clips'; $data = Join-Path $run 'data'
New-Item -ItemType Directory -Path $clips, $data | Out-Null
Copy-Item -LiteralPath (Join-Path $Root 'perf-results/task016/media/reg720_scene.mp4') -Destination $clips
$p = Start-Process -FilePath (Join-Path $bin 'mf-library.exe') -ArgumentList @('--data-dir', $data, '--add-folder', $clips, '--ffmpeg-dir', $ffBin) -PassThru
try {
    Start-Sleep -Seconds 6
    $win = Get-MfUiRoot $p.Id
    foreach ($e in (Get-MfUiAll $win)) {
        try { $r = $e.Current.BoundingRectangle; '{0,-10} | {1,-40} | {2:N0},{3:N0} {4:N0}x{5:N0}' -f $e.Current.ControlType.ProgrammaticName.Replace('ControlType.', ''), $e.Current.Name, $r.X, $r.Y, $r.Width, $r.Height } catch { continue }
    }
} finally { if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() } }
