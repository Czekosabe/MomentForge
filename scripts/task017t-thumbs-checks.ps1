#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-T, EDT-THUMB-01 / EDT-THUMB-02: the timeline thumbnail service driven without a window (`mf-edittool thumbs`) against the registered criteria
  (docs/phases/LIBRARY_EDITOR_UX.md section 13.3). Synthetic clip tl_color300.mp4: colour coded by time (R = 25.5 * (t mod 10), G = 255 * floor(t/10) / 30), key frame every second.
  One JSON line per check; the exit code is 1 when a check fails.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$OutDir, [string]$Clip = '', [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
if (-not $Clip) { $Clip = Join-Path $Root 'perf-results/task017t/media/tl_color300.mp4' }
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-edittool.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$bad = 0
function Get-MfThumbs([string[]]$More) {
    $work = Join-Path $OutDir ('work-' + [guid]::NewGuid().ToString('N').Substring(0, 6))
    $o = & $exe thumbs --ffmpeg-dir $ff --input $Clip --out-dir $work --clip-end 300 @More 2>$null | Out-String
    [pscustomobject]@{ json = ($o | ConvertFrom-Json); work = $work }
}
function Add-MfCheck([string]$id, [bool]$pass, $detail) {
    $script:bad += [int](-not $pass)
    ([ordered]@{ check = $id; status = $(if ($pass) { 'PASS' } else { 'FAIL' }); detail = $detail } | ConvertTo-Json -Compress -Depth 6)
}
function Get-MfFfmpegCount { @(Get-Process -Name ffmpeg -ErrorAction SilentlyContinue).Count }
$before = Get-MfFfmpegCount
# EDT-THUMB-01
foreach ($v in @(@(0, 60), @(100, 20), @(250, 50))) {
    $r = Get-MfThumbs @('--scenario', 'map', '--view-start', $v[0], '--view-span', $v[1], '--width-px', 1200)
    $j = $r.json; $problems = @()
    if (-not $j.ok -or @($j.tiles).Count -ne $j.wanted) { $problems += "tiles $(@($j.tiles).Count) of $($j.wanted)" }
    if ($j.stats.jobs_failed -ne 0) { $problems += "jobs_failed $($j.stats.jobs_failed)" }
    $worstR = 0.0; $worstG = 0.0
    foreach ($t in @($j.tiles)) {
        $key = [math]::Floor($t.time_s)
        $eR = 25.5 * ($key % 10); $eG = 255 * [math]::Floor($t.time_s / 10) / 30
        $dR = [math]::Abs($t.r - $eR); $dG = [math]::Abs($t.g - $eG)
        if ($dR -gt $worstR) { $worstR = $dR }; if ($dG -gt $worstG) { $worstG = $dG }
    }
    if ($worstR -gt 30) { $problems += "R off by $worstR" }; if ($worstG -gt 10) { $problems += "G off by $worstG" }
    if ($j.elapsed_ms -gt 10000) { $problems += "complete view took $($j.elapsed_ms) ms" }
    Add-MfCheck "EDT-THUMB-01 view $($v[0])+$($v[1]) s" ($problems.Count -eq 0) @{ problems = $problems; step_ms = $j.step_ms; tiles = @($j.tiles).Count; worst_R_error = [math]::Round($worstR, 1); worst_G_error = [math]::Round($worstG, 1); elapsed_ms = $j.elapsed_ms; helper_ms = $j.stats.helper_ms; jobs = $j.stats.jobs_started }
}
# EDT-THUMB-02
# the zoom scenario is repeated: the race fixed after the first dev runs (a finished run removing wishes of another step) was intermittent
$zp = @(); $zruns = @()
for ($i = 0; $i -lt 3; $i++) {
    $z = (Get-MfThumbs @('--scenario', 'zoom', '--width-px', 1200)).json
    if (-not $z.ok) { $zp += "run $($i + 1) not ok" }; if (-not $z.within_budget) { $zp += "run $($i + 1) over budget" }; if ($z.evicted -le 0) { $zp += "run $($i + 1) no eviction happened" }
    if ($z.stats.jobs_failed -ne 0) { $zp += "run $($i + 1) jobs_failed $($z.stats.jobs_failed)" }; if (@($z.views | Where-Object { -not $_.complete }).Count) { $zp += "run $($i + 1) an incomplete view" }
    $zruns += @{ ok = $z.ok; max_cache_bytes = $z.max_cache_bytes; evicted = $z.evicted; elapsed_ms = $z.elapsed_ms; helper_ms = $z.stats.helper_ms; jobs = $z.stats.jobs_started }
}
Add-MfCheck 'EDT-THUMB-02a zoom + scroll with a 24-tile cache (3 runs)' ($zp.Count -eq 0) @{ problems = $zp; budget_bytes = $z.budget_bytes; views = @($z.views).Count; runs = $zruns }
$cancelled = 0; $slow = 0; $reps = @()
for ($i = 0; $i -lt 5; $i++) {
    $c = (Get-MfThumbs @('--scenario', 'cancel', '--delay-ms', 60)).json
    if ($c.stats.jobs_cancelled -ge 1) { $cancelled++ }
    if (-not $c.ok -or $c.new_range_ms -gt 5000) { $slow++ }
    $reps += @{ cancelled = $c.stats.jobs_cancelled; new_range_ms = $c.new_range_ms; far_tiles = $c.far_tiles_delivered }
}
Add-MfCheck 'EDT-THUMB-02b cancel a superseded request (5 repetitions)' ($cancelled -ge 3 -and $slow -eq 0) @{ repetitions_with_a_cancelled_job = $cancelled; slow_or_failed = $slow; runs = $reps }
$h = (Get-MfThumbs @('--scenario', 'hold')).json
Add-MfCheck 'EDT-THUMB-02c the player has priority (hold)' ([bool]$h.ok -and $h.after_release_ms -le 10000) @{ jobs_started_during_hold = $h.jobs_started_during_hold; tiles_during_hold = $h.tiles_during_hold; after_release_ms = $h.after_release_ms }
$cl = Get-MfThumbs @('--scenario', 'close', '--delay-ms', 120)
Start-Sleep -Milliseconds 300
$left = Get-MfFfmpegCount
Add-MfCheck 'EDT-THUMB-02d closing the clip frees everything' ([bool]$cl.json.ok -and $cl.json.drop_ms -le 1500 -and $left -le $before) @{ drop_ms = $cl.json.drop_ms; files_left = $cl.json.files_left_in_work_dir; ffmpeg_processes_before = $before; ffmpeg_processes_after = $left }
if ($bad) { exit 1 }
