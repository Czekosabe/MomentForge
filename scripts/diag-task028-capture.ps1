#requires -Version 7.0
<#
.SYNOPSIS
  Diagnostic series of Task 028 (L-205/L-206): runs `mf-cap-run record` against OUR OWN test window several times and prints one comparable row per run
  from the per-picture accounting (window log + worker trace + numbers read from the decoded file). A development tool: it measures, it does not judge.

.DESCRIPTION
  Pre-registered series (written down BEFORE the first run; nothing is repeated until a result looks good - every run is kept in the output folder):
    base-gdi-1080p60   GDI window 60 Hz  -> 1080p60 recording, 20 s, 5 runs
    base-d3d-1080p60   DXGI flip-model window 60 Hz (presentation evidence) -> 1080p60, 20 s, 5 runs
    ctl-*              controls: 1080p30 GDI x2, 720p60 GDI x2
    over-gdi-120       GDI window 120 Hz -> 1080p60 (the source is FASTER than the recording: dropping is intended selection), 2 runs
  Output folder is new for every call (refuses to reuse). Only the window of our own test process is captured (mf-cap-run starts it).
.EXAMPLE
  pwsh -File scripts/diag-task028-capture.ps1 -BinDir perf-results/task028/bin-base -Out perf-results/task028/diag/base1 -Series base-gdi-1080p60
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$Series,
    [int]$Seconds = 20,
    [int]$Runs = 0,
    # video bit rate (kb/s); the official 720p60/1080p30 scenarios use 12000, the others 8000
    [int]$Kbps = 8000,
    # position of the test window (a window that does not cover its monitor is composed by the compositor instead of scanned out directly)
    [int]$WinX = 0,
    [int]$WinY = 0,
    # controlled back-pressure (Task 028 round 2, L-215): start this stand-in (mf-slowpipe.exe) instead of ffmpeg for the encoder input, with a schedule of
    # pauses 'frameindex:milliseconds,...' during which it does not read its input (it forwards everything to the real ffmpeg)
    # run without the worker trace (instrumentation off): the per-picture accounting is then not available, the worker's own counters are
    [switch]$NoTrace,
    [string]$SlowProxy = '',
    [string]$StallSchedule = '',
    # picture pattern of the test window: '' (numbered) or 'local' (Task 028 round 3, L-220: the number only in cells the sparse fingerprint cannot see; use with -NoTrace)
    [string]$Pattern = '',
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
if (Test-Path -LiteralPath $Out) { throw "refusing to reuse $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$driver = Join-Path $bin 'mf-cap-run.exe'
foreach ($need in @($driver, (Join-Path $bin 'mf-rec-worker.exe'), (Join-Path $bin 'mf-capwin.exe'))) { if (-not (Test-Path -LiteralPath $need)) { throw "missing $need" } }
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$ffmpegForDriver = $ffmpeg
if ($SlowProxy) {
    if (-not (Test-Path -LiteralPath $SlowProxy)) { throw "missing $SlowProxy" }
    $ffmpegForDriver = (Resolve-Path -LiteralPath $SlowProxy).Path
    $env:MF_SLOWPIPE_REAL = $ffmpeg
    if ($StallSchedule) { $env:MF_SLOWPIPE_SCHEDULE = $StallSchedule }   # (or already set in the environment of the caller)
}
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path -LiteralPath $Out).Path

# series name -> list of (label, width, height, fps, hz, render)
$defs = @{
    'base-gdi-1080p60' = 1..5 | ForEach-Object { , @("gdi60-$_", 1920, 1080, 60, 60, 'gdi') }
    'base-d3d-1080p60' = 1..5 | ForEach-Object { , @("d3d60-$_", 1920, 1080, 60, 60, 'd3d') }
    'ctl'              = @(@('gdi30-1080-1', 1920, 1080, 30, 30, 'gdi'), @('gdi30-1080-2', 1920, 1080, 30, 30, 'gdi'), @('gdi60-720-1', 1280, 720, 60, 60, 'gdi'), @('gdi60-720-2', 1280, 720, 60, 60, 'gdi'))
    'over-gdi-120'     = 1..2 | ForEach-Object { , @("gdi120-$_", 1920, 1080, 60, 120, 'gdi') }
    'one-gdi-1080p60'  = @(, @('gdi60-1', 1920, 1080, 60, 60, 'gdi'))
    'one-d3d-1080p60'  = @(, @('d3d60-1', 1920, 1080, 60, 60, 'd3d'))
    'one-d3d-offset'   = @(, @('d3d60-off-1', 1920, 1080, 60, 60, 'd3d'))
    'off-d3d-1080p60'  = 1..3 | ForEach-Object { , @("d3d60-off-$_", 1920, 1080, 60, 60, 'd3d') }
    'off-gdi-1080p60'  = 1..3 | ForEach-Object { , @("gdi60-off-$_", 1920, 1080, 60, 60, 'gdi') }
    'r2-gdi-720p60'    = 1..6 | ForEach-Object { , @("g720-$_", 1280, 720, 60, 60, 'gdi') }
    'r2-d3d-720p60'    = 1..3 | ForEach-Object { , @("d720-$_", 1280, 720, 60, 60, 'd3d') }
    'r2-d3d-1080p60'   = 1..3 | ForEach-Object { , @("d1080-$_", 1920, 1080, 60, 60, 'd3d') }
    'r3-d3d-1080p60'   = 1..3 | ForEach-Object { , @("e1080-$_", 1920, 1080, 60, 60, 'd3d') }
    'r3-gdi-720p60'    = 1..3 | ForEach-Object { , @("e720-$_", 1280, 720, 60, 60, 'gdi') }
}
if (-not $defs.ContainsKey($Series)) { throw "unknown series $Series (known: $($defs.Keys -join ', '))" }
$list = @($defs[$Series])
if ($Runs -gt 0) { $list = @($list | Select-Object -First $Runs) }
$rows = New-Object System.Collections.Generic.List[object]
foreach ($d in $list) {
    $label, $w, $h, $fps, $hz, $render = $d
    $dir = Join-Path $Out $label
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $json = & $driver record --ffmpeg $ffmpegForDriver --ffprobe $ffprobe --out (Join-Path $dir 'rec') $(if (-not $NoTrace) { '--trace-dir'; (Join-Path $dir 'trace') }) --w $w --h $h --fps $fps --hz $hz --render $render $(if ($Pattern) { '--pattern'; $Pattern }) --win-x $WinX --win-y $WinY --seconds $Seconds --encoder nvenc --kbps $Kbps 2>&1 | Where-Object { $_ -is [string] -and $_.StartsWith('{') } | Select-Object -Last 1
    $code = $LASTEXITCODE
    $sw.Stop()
    if (-not $json) { $rows.Add([pscustomobject]@{ label = $label; exit = $code; error = 'no report' }); continue }
    Set-Content -LiteralPath (Join-Path $dir 'report.json') -Value $json -Encoding utf8
    $r = $json | ConvertFrom-Json
    $t = $r.trace
    if ($NoTrace) { $t = [pscustomobject]@{ stages = $null; fates = $null; loss = $null; encoder_input = $null; boundary_margin_ms = $null } }
    $rows.Add([pscustomobject]@{
            label = $label; exit = $code; wall_s = [math]::Round($sw.Elapsed.TotalSeconds, 1)
            frames = $r.file.frames; planned = $r.worker.frames_planned; dup_out = $r.worker.frames_duplicated; superseded = $r.worker.frames_superseded
            painted = $t.stages.painted; disp_ev = $t.stages.displayed_with_evidence; delivered = $t.stages.delivered_readable; extra_dlv = $t.stages.extra_deliveries
            no_disp = $t.fates.no_display_evidence; never = $t.fates.never_arrived; sup_slot = $t.fates.superseded_in_slot; lost_q = $t.fates.lost_in_queue; wr_nf = $t.fates.written_not_in_file
            e2e_pct = $t.loss.end_to_end_pct; after_dlv_pct = $t.loss.after_delivery_pct; rep_pct = $t.loss.repeat_pct; miss_run = $t.loss.longest_missing_run; rep_run = $t.loss.longest_repeat_run
            margin_med = $t.boundary_margin_ms.median; margin_p5 = $null
            copy_us_mean = [math]::Round($r.worker.feed_copy_us_sum / [math]::Max(1, $r.worker.feed_copies)); copy_us_max = $r.worker.feed_copy_us_max; high_water = $r.worker.queue_high_water; src_drop = $r.worker.feed_dropped_at_source; warm = $r.worker.warmup_discarded; pcr = $r.worker.pts_check
            wk_exit = $r.worker_exit; killed = $r.killed; stopped = $r.stopped; err = $r.worker_error
            stalls = $t.encoder_input.stalls.count; stall_max_ms = $t.encoder_input.stalls.longest_ms; ev_total = $t.encoder_input.evictions.total; ev_in = $t.encoder_input.evictions.inside_stalls; ev_out = $t.encoder_input.evictions.outside_stalls
        })
}
$rows | Format-Table -AutoSize | Out-String -Width 250 | Write-Host
if ($SlowProxy) { Remove-Item Env:MF_SLOWPIPE_REAL, Env:MF_SLOWPIPE_SCHEDULE -ErrorAction SilentlyContinue }
$rows | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Out 'summary.json') -Encoding utf8
