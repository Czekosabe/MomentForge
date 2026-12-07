#requires -Version 7.0
<#
.SYNOPSIS
  Task 019, E3: open time, first-frame time and seek latency of the real player on the authorised private copies R01-R05, one isolated library per copy, the frozen window in
  its own benchmark mode (`--bench full`, no audio, watcher off). A MEASUREMENT, not a gate: nothing is compared with a threshold and nothing is invented. What is reported
  (names as written by the application):
    player_open_ms              the decoder is open and the first frame is AVAILABLE (player thread)
    open_to_first_frame_ms      from the open request to the first frame actually UPLOADED by the UI, i.e. PRESENTED to the renderer
    seek_to_frame_ms (p50/p95)  a seek request until the frame at the new position is uploaded (the benchmark's own seek series)
  One run per material (cold start of the process, warm file cache after the library scan read the file). Copies are removed from the work folder after the run (path checked).
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Corpus, [Parameter(Mandatory)][string]$Work, [Parameter(Mandatory)][string]$Out, [string[]]$Names = @('R01', 'R02', 'R03', 'R04', 'R05'))
$ErrorActionPreference = 'Stop'
$Names = @($Names | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$run = Join-Path $Work ('openseek-' + (Get-Date -Format 'HHmmss')); New-Item -ItemType Directory -Force -Path $run | Out-Null
$rows = foreach ($n in $Names) {
    $d = Join-Path $run $n; $rec = Join-Path $d 'rec'; New-Item -ItemType Directory -Force -Path $rec | Out-Null
    Copy-Item -LiteralPath (Join-Path $Corpus "$n.mp4") -Destination (Join-Path $rec "$n.mp4")
    $o = Join-Path $d 'bench.json'
    $p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$(Join-Path $d 'data')`"", '--add-folder', "`"$rec`"", '--ffmpeg-dir', "`"$ff`"", '--no-audio', '--no-watch', '--bench', 'full', '--out', "`"$o`"", '--scroll-secs', '2', '--play-secs', '6', '--idle-secs', '1') -PassThru -WindowStyle Normal
    if (-not $p.WaitForExit(240000)) { $p.Kill($true); [pscustomobject]@{ material = $n; error = 'timeout 240 s' }; continue }
    if (-not (Test-Path -LiteralPath $o)) { [pscustomobject]@{ material = $n; error = "no result file, exit $($p.ExitCode)" }; continue }
    $j = Get-Content -LiteralPath $o -Raw | ConvertFrom-Json -Depth 30
    $steps = @($j.steps); if ($steps.Count -eq 0) { $steps = @($j.results) }
    $play = $steps | Where-Object { $_.step -eq 'playback_window' } | Select-Object -First 1
    $seek = $steps | Where-Object { $_.step -eq 'playback_seek_and_close' } | Select-Object -First 1
    [pscustomobject]@{ material = $n; exit = $p.ExitCode; player_open_ms = $play.player_open_ms; open_to_first_frame_ms = $play.open_to_first_frame_ms; presented = $play.presented; dropped_late = $play.dropped_late
        seek_to_frame_ms = $seek.seek_to_frame_ms; seeks_completed = $seek.seeks_completed; raw_keys = ($(if ($play) { $play.PSObject.Properties.Name -join ',' } else { 'no playback_window step' })) }
}
$rows | ForEach-Object { Write-Host (($_ | ConvertTo-Json -Depth 4 -Compress)) }
[pscustomobject]@{ task = 'task019'; id = 'E3-open-seek'; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; rows = @($rows) } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
$full = (Resolve-Path -LiteralPath $run).Path
if ($full.StartsWith((Resolve-Path -LiteralPath $Work).Path) -and (Split-Path -Leaf $full) -like 'openseek-*') { Remove-Item -LiteralPath $full -Recurse -Force }
