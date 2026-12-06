#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-T, EDT-WAVE-01 / EDT-WAVE-02: the per-track waveform service driven without a window (`mf-edittool waves`) against a synthetic clip whose tracks are built
  from KNOWN parameters (docs/phases/LIBRARY_EDITOR_UX.md section 13.4); the construction is the independent reference. One JSON line per check; exit 1 when a check fails.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$OutDir, [string]$Clip = '', [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
if (-not $Clip) { $Clip = Join-Path $Root 'perf-results/task017t/media/tl_waves300.mp4' }
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-edittool.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$clipEnd = 297.2
$bad = 0
function Add-MfCheck([string]$id, [bool]$pass, $detail) {
    $script:bad += [int](-not $pass)
    ([ordered]@{ check = $id; status = $(if ($pass) { 'PASS' } else { 'FAIL' }); detail = $detail } | ConvertTo-Json -Compress -Depth 6)
}
function Get-MfFfmpegCount { @(Get-Process -Name ffmpeg -ErrorAction SilentlyContinue).Count }
# runs the scenario as a child process and samples the work folder and the number of ffmpeg processes while it runs
function Invoke-MfWaves([string[]]$More) {
    $work = Join-Path $OutDir ('work-' + [guid]::NewGuid().ToString('N').Substring(0, 6))
    $so = Join-Path $OutDir ([guid]::NewGuid().ToString('N').Substring(0, 8) + '.json')
    $args = @('waves', '--ffmpeg-dir', $ff, '--input', $Clip, '--out-dir', $work, '--streams', '1,2,3', '--clip-end', $clipEnd) + $More
    $p = Start-Process -FilePath $exe -ArgumentList $args -RedirectStandardOutput $so -RedirectStandardError "$so.err" -NoNewWindow -PassThru
    $maxBytes = 0L; $maxProc = 0; $sw = [Diagnostics.Stopwatch]::StartNew()
    while (-not $p.HasExited) {
        if (Test-Path -LiteralPath $work) { $b = (Get-ChildItem -LiteralPath $work -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum; if ($b -gt $maxBytes) { $maxBytes = [long]$b } }
        $c = Get-MfFfmpegCount; if ($c -gt $maxProc) { $maxProc = $c }
        if ($sw.Elapsed.TotalSeconds -gt 400) { $p.Kill(); break }
        Start-Sleep -Milliseconds 20
    }
    $json = $null; try { $json = Get-Content -LiteralPath $so -Raw | ConvertFrom-Json } catch { }
    [pscustomobject]@{ json = $json; max_work_bytes = $maxBytes; max_ffmpeg = $maxProc; work = $work }
}
function Test-MfRuns($runs, [double[][]]$expect, [double]$tol) {
    # every expected silent run must be matched at both ends within tol, and no other run may exist
    $got = @($runs | ForEach-Object { , @([double]$_[0], [double]$_[1]) })
    $problems = @()
    foreach ($e in $expect) {
        $m = @($got | Where-Object { [math]::Abs($_[0] - $e[0]) -le $tol -and [math]::Abs($_[1] - $e[1]) -le $tol })
        if ($m.Count -ne 1) { $problems += "no silent run [$($e[0]),$($e[1])] ms" }
    }
    if ($got.Count -ne $expect.Count) { $problems += "expected $($expect.Count) silent runs, got $($got.Count): $(($got | ForEach-Object { '[' + $_[0] + ',' + $_[1] + ']' }) -join ' ')" }
    $problems
}
function Test-MfPeak($secs, [double]$want, [int[]]$loud) {
    $vals = @($loud | ForEach-Object { [int]$secs[$_] })
    $worst = ($vals | ForEach-Object { [math]::Abs($_ - $want) } | Measure-Object -Maximum).Maximum
    if ($worst -gt 1.0) { "peak off by $worst (want $want, got $($vals -join ','))" }
}
$r = Invoke-MfWaves @('--scenario', 'map')
$j = $r.json
if (-not $j) { Add-MfCheck 'EDT-WAVE-01' $false @{ problems = @('no result'); stderr = (Get-Content -LiteralPath ($r.work + '') -ErrorAction SilentlyContinue) } }
else {
    $t = $j.tracks; $endMs = $clipEnd * 1000
    $p0 = @(); $p1 = @(); $p2 = @()
    $p0 += Test-MfRuns $t[0].silent_runs @(, @(100000.0, 120000.0)) 60
    $p0 += Test-MfPeak $t[0].peak_per_second 8 @(10, 50, 90, 130, 250)
    if ($t[0].onset_ms -gt 60) { $p0 += "onset $($t[0].onset_ms)" }
    $p1 += Test-MfRuns $t[1].silent_runs @(, @(0.0, 7300.0)) 60
    if ([math]::Abs($t[1].onset_ms - 7300) -gt 40) { $p1 += "onset $($t[1].onset_ms) ms (want 7300 +-40)" }
    if ([math]::Abs($t[1].last_loud_ms - $endMs) -gt 60) { $p1 += "end of signal $($t[1].last_loud_ms) ms (want $endMs +-60)" }
    $p1 += Test-MfPeak $t[1].peak_per_second 4 @(20, 100, 200, 290)
    $p2 += Test-MfRuns $t[2].silent_runs @(@(0.0, 50000.0), @(55000.0, 200000.0), @(203000.0, $endMs)) 60
    $p2 += Test-MfPeak $t[2].peak_per_second 13 @(51, 53, 201)
    Add-MfCheck 'EDT-WAVE-01a track 1 (silence 100-120 s)' (@($p0 | Where-Object { $_ }).Count -eq 0) @{ problems = @($p0 | Where-Object { $_ }); silent_runs = $t[0].silent_runs; onset_ms = $t[0].onset_ms }
    Add-MfCheck 'EDT-WAVE-01b track 2 (real offset 7.3 s)' (@($p1 | Where-Object { $_ }).Count -eq 0) @{ problems = @($p1 | Where-Object { $_ }); silent_runs = $t[1].silent_runs; onset_ms = $t[1].onset_ms; last_loud_ms = $t[1].last_loud_ms }
    Add-MfCheck 'EDT-WAVE-01c track 3 (two bursts, silence between)' (@($p2 | Where-Object { $_ }).Count -eq 0) @{ problems = @($p2 | Where-Object { $_ }); silent_runs = $t[2].silent_runs }
    $pd = @()
    foreach ($x in $t) { if ($x.pending -ne 0) { $pd += "track $($x.track) pending $($x.pending)" } }
    if ($j.stats.jobs_failed -ne 0) { $pd += "jobs_failed $($j.stats.jobs_failed)" }
    if ($j.stats.memory_bytes -gt 0.25 * 1MB) { $pd += "memory $($j.stats.memory_bytes) B" }
    if ($j.first_visible_ms -gt 5000) { $pd += "first result after $($j.first_visible_ms) ms" }
    if ($j.elapsed_ms -gt 60000) { $pd += "complete after $($j.elapsed_ms) ms" }
    Add-MfCheck 'EDT-WAVE-01d completeness, memory, speed' ($pd.Count -eq 0) @{ problems = $pd; first_visible_ms = $j.first_visible_ms; elapsed_ms = $j.elapsed_ms; helper_ms = $j.stats.helper_ms; chunks = $j.stats.chunks_done; memory_bytes = $j.stats.memory_bytes; bucket_ms = $j.stats.bucket_ms }
    $pr = @(); if ($r.max_work_bytes -gt 8MB) { $pr += "work folder reached $($r.max_work_bytes) B" }; if ($r.max_ffmpeg -gt 1) { $pr += "$($r.max_ffmpeg) ffmpeg processes at once" }
    Add-MfCheck 'EDT-WAVE-02a bounded files and processes during analysis' ($pr.Count -eq 0) @{ problems = $pr; max_work_bytes = $r.max_work_bytes; max_ffmpeg_processes = $r.max_ffmpeg; samples_every_ms = 20 }
}
$h = (Invoke-MfWaves @('--scenario', 'hold')).json
Add-MfCheck 'EDT-WAVE-02b the player has priority (hold)' ([bool]$h.ok -and $h.after_release_ms -le 60000) @{ jobs_started_during_hold = $h.jobs_started_during_hold; chunks_during_hold = $h.chunks_during_hold; after_release_ms = $h.after_release_ms }
$before = Get-MfFfmpegCount
$c = Invoke-MfWaves @('--scenario', 'close', '--delay-ms', 400)
Start-Sleep -Milliseconds 300
$left = Get-MfFfmpegCount
Add-MfCheck 'EDT-WAVE-02c closing the clip mid-analysis frees everything' ([bool]$c.json.ok -and $c.json.drop_ms -le 1500 -and $left -le $before) @{ drop_ms = $c.json.drop_ms; files_left = $c.json.files_left_in_work_dir; ffmpeg_before = $before; ffmpeg_after = $left; chunks_before_drop = $c.json.stats_before_drop.chunks_done }
if ($bad) { exit 1 }
