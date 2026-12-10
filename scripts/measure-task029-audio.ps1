#requires -Version 7.0
<#
.SYNOPSIS
  Official measurements of Task 029 (Phase 06-C, independent process audio capture): our own test-tone generators (mf-audiogen) are captured through WASAPI
  process loopback in INCLUDE_TARGET_PROCESS_TREE mode, one track per source, by the recording worker (mf-audio-worker -> recording-core -> FFmpeg -> MP4);
  every scenario is judged by the driver (mf-audio-drive) on the DECODED FILE alone and on the worker's accounting. Run it from a FROZEN binary directory
  (scripts/freeze-measurement.ps1, generation aud-gN). Only processes started by the driver itself are ever captured: no microphone, no device loopback,
  no EXCLUDE mode, no other application, no change of any audio setting (order of Task 029, section 3).

.DESCRIPTION
  Criteria - registered here and in the header of crates/audio-capture-win/src/bin/mf-audio-drive.rs BEFORE the first official run (the development series
  that led to them are in perf-results/task029/dev and are not official). They are not relaxed after an official result is seen. A criterion that cannot be
  evaluated is BLOCKED, never PASS. No run is repeated to reach a PASS: every official run is kept in the result file.

  Per scenario (driver, RESULT json; every check of the scenario must PASS, see the driver header for the thresholds):
    levels relative to the track: expected role present (p90 >= -60 dBFS and >= noise + 40 dB), foreign role absent (<= reference - 60 dB, <= -90 dBFS on a
    track without an expected role); track length == video length within 50 ms; clicks of two tracks: |median| <= 20 ms, drift <= 5 ms; A/V: |median| <= 20 ms,
    max <= 40 ms, drift <= 5 ms ("drift" = median of the last third of the offsets minus the median of the first third; for A/V the MEANS of the thirds,
    judged only with >= 120 pairs - the long run - because a flash is resolved to whole video frames); continuity (gap + overlap
    <= 0.5 % of a track, time stamp errors + packets without data <= 1 %), coverage of continuous tones >= 99 %, >= 50 % usable windows for the absence
    check, marker identity (clicks and flashes skip the QPC seconds divisible by 5: no marker on a skipped second, at most one missing); worker finalised, every track accounted, no overflow, no detached thread, the expected number of audio streams, no process left.
  AUD-29-A  abc: generators A and B recorded on two tracks, C (decoy: same executable, started by the driver, NOT a source) running: -ShortRuns independent runs of
            -ShortSeconds s; each run judged on its own.
  AUD-29-B  one run each of -MidSeconds s: a-alone, b-alone, ab, child (A with an authorised child K: K must be on A's track), late (B starts 3 s after the
            recording), stop-one (B ends in the middle: explicit loss, track continues as counted silence, recording continues), patterns (gated tone and a
            paused stream: silence and the return of the signal).
  AUD-29-C  refusals and faults, one run each: neg-not-allowed, neg-wrong-created, neg-wrong-hash, neg-dead, neg-same-twice, neg-uncontrolled (each: the worker
            refuses with the expected reason and creates no file), exit-early (the source exits before the recording starts), fault-disk (the audio write fails:
            an explicit fault, no hang).
  AUD-29-D  repeat: 5 recordings of 5 s, each a new worker: every one PASS, no process left.
            video-lost (-MidSeconds s, 720p30): the test window is closed in the middle of the recording: the audio tracks end at exactly the length of the
            video (the frames written beyond it are cut back and counted), every track accounted, finalised, no process left.
  AUD-29-E  av at 1080p60 (our own D3D test window flashing on whole QPC seconds, A and B clicking on the same seconds; two audio tracks): -ShortRuns runs of
            -ShortSeconds s.
  AUD-29-L  the long run: ONE av run at 1080p60 of -LongSeconds s (280: the generators and the window are started up to 20 s before the timeline and
            one continuous generator run is authorised for at most 300 s, so a 300 s RECORDING is not possible within the authorisation), with light resource sampling (Get-Process of the known processes about once a second): all criteria of the scenario plus worker
            private-bytes slope <= 2 MiB/min on the steady part (from 30 s until 10 s before the end), worker handles at the end of the steady part <= value at
            30 s + 5, worker threads at the end of the steady part <= value at 30 s + 2.
  Reported without threshold: CPU seconds and percent of one core of the worker, of the encoder helper and (separately, NOT part of the recorder) of the
  generators and of the test window; private bytes peak, working set peak, handles, threads; per-track drift (ppm) and timestamp jitter; capture lag
  (time stamp -> GetBuffer); click phases on the QPC clock; render latency of the generators.
  Not measured: games, other applications, the microphone, Bluetooth/USB device changes, a change of the default device, runs longer than 300 s.
  Status per criterion: PASS / FAIL / BLOCKED / NOT RUN. The JSON result is never overwritten.
  Parts (the budget runner stops one command after 1200 s): 1 = A, B, C, D, E; 2 = L.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Generation,
    [Parameter(Mandatory)][string]$Out,
    [int]$ShortSeconds = 30,
    [int]$MidSeconds = 20,
    [int]$LongSeconds = 280,
    [int]$ShortRuns = 3,
    [ValidateSet('all', '1', '2')][string]$Part = 'all',
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
foreach ($need in 'mf-audio-drive.exe', 'mf-audio-worker.exe', 'mf-audiogen.exe', 'mf-capwin.exe') {
    if (-not (Test-Path -LiteralPath (Join-Path $bin $need))) { throw "missing $need in $bin" }
}
$driver = Join-Path $bin 'mf-audio-drive.exe'
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task029/out/$Generation-p$Part-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$verdicts = [System.Collections.ArrayList]::new()
$runs = [System.Collections.ArrayList]::new()
function Add-MfVerdict([string]$Id, [string]$Status, [string]$Detail) { [void]$verdicts.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }) }
# PowerShell compares $null -le 0.5 as TRUE: every upper limit goes through this helper, so a missing value can never pass a limit
function Test-MfLe($Value, [double]$Limit) { return ($null -ne $Value) -and ([double]$Value -le $Limit) }

function Get-MfSample([double]$T) {
    $names = 'mf-audio-worker', 'mf-audiogen', 'mf-capwin', 'ffmpeg'
    foreach ($p in @(Get-Process -Name $names -ErrorAction SilentlyContinue)) {
        $path = try { $p.Path } catch { $null }
        if (-not $path) { continue }
        $mine = $path.StartsWith($bin, [StringComparison]::OrdinalIgnoreCase) -or $path.StartsWith($ff.DirectoryName, [StringComparison]::OrdinalIgnoreCase)
        if (-not $mine) { continue }
        [pscustomobject]@{
            t = [math]::Round($T, 2); name = $p.ProcessName; pid = $p.Id
            cpu_s = $(try { [math]::Round($p.TotalProcessorTime.TotalSeconds, 3) } catch { $null })
            private_mib = [math]::Round($p.PrivateMemorySize64 / 1MB, 3); ws_mib = [math]::Round($p.WorkingSet64 / 1MB, 3)
            handles = $p.HandleCount; threads = $p.Threads.Count
        }
    }
}

function Invoke-MfScenario([string]$Id, [string]$Scenario, [string[]]$Extra, [switch]$Sample) {
    $sdir = Join-Path $work $Id
    $argList = @($Scenario, '--ffmpeg', $ffmpeg, '--ffprobe', $ffprobe, '--out', $sdir) + $Extra
    $stdout = Join-Path $work "$Id.stdout.txt"; $stderr = Join-Path $work "$Id.stderr.txt"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $driver -ArgumentList $argList -NoNewWindow -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $samples = [System.Collections.ArrayList]::new()
    while (-not $proc.HasExited) {
        if ($Sample) { foreach ($s in @(Get-MfSample $sw.Elapsed.TotalSeconds)) { [void]$samples.Add($s) } }
        Start-Sleep -Milliseconds $(if ($Sample) { 1000 } else { 200 })
        if ($sw.Elapsed.TotalSeconds -gt 1100) { $proc.Kill($true); break }
    }
    $proc.WaitForExit()
    $wall = [math]::Round($sw.Elapsed.TotalSeconds, 1)
    $line = Get-Content -LiteralPath $stdout -ErrorAction SilentlyContinue | Where-Object { $_.StartsWith('RESULT ') } | Select-Object -Last 1
    $r = if ($line) { try { $line.Substring(7) | ConvertFrom-Json -Depth 30 } catch { $null } } else { $null }
    $sampleArr = $samples.ToArray()
    [void]$runs.Add([pscustomobject]@{ id = $Id; scenario = $Scenario; exit = $proc.ExitCode; wall_s = $wall; result = $r; samples = $sampleArr })
    if (-not $r) { Add-MfVerdict $Id 'BLOCKED' "no RESULT from the driver (exit $($proc.ExitCode))"; return $null }
    $failed = @($r.checks | Where-Object { $_.status -ne 'PASS' } | ForEach-Object { "$($_.check): $($_.detail)" })
    $status = switch ($r.verdict) { 'PASS' { 'PASS' } 'FAIL' { 'FAIL' } default { 'NOT RUN' } }
    $detail = if ($failed.Count) { $failed -join '; ' } elseif ($r.error) { [string]$r.error } else { "$(@($r.checks).Count) checks; $wall s" }
    Add-MfVerdict $Id $status $detail
    Write-Host ("{0,-22} {1,-7} {2}" -f $Id, $status, $detail)
    return [pscustomobject]@{ result = $r; samples = $sampleArr }
}

function Get-MfSlope($Pts, [string]$Field) {
    $p = @($Pts | Where-Object { $null -ne $_.$Field })
    if ($p.Count -lt 5) { return $null }
    $n = $p.Count; $sx = ($p | Measure-Object t -Sum).Sum; $sy = ($p | Measure-Object $Field -Sum).Sum
    $sxx = 0.0; $sxy = 0.0
    foreach ($q in $p) { $sxx += $q.t * $q.t; $sxy += $q.t * $q.$Field }
    $den = $n * $sxx - $sx * $sx
    if ($den -eq 0) { return $null }
    return ($n * $sxy - $sx * $sy) / $den * 60.0
}

if ($Part -in 'all', '1') {
    for ($k = 1; $k -le $ShortRuns; $k++) { Invoke-MfScenario "A-abc-$k" 'abc' @('--seconds', "$ShortSeconds") | Out-Null }
    foreach ($s in 'a-alone', 'b-alone', 'ab', 'child', 'late', 'stop-one', 'patterns') { Invoke-MfScenario "B-$s" $s @('--seconds', "$MidSeconds") | Out-Null }
    foreach ($s in 'neg-not-allowed', 'neg-wrong-created', 'neg-wrong-hash', 'neg-dead', 'neg-same-twice', 'neg-uncontrolled', 'exit-early', 'fault-disk') {
        Invoke-MfScenario "C-$s" $s @('--seconds', '8') | Out-Null
    }
    Invoke-MfScenario 'D-repeat' 'repeat' @('--seconds', '5') | Out-Null
    Invoke-MfScenario 'D-video-lost' 'video-lost' @('--seconds', "$MidSeconds") | Out-Null
    for ($k = 1; $k -le $ShortRuns; $k++) { Invoke-MfScenario "E-av1080p60-$k" 'av' @('--seconds', "$ShortSeconds", '--w', '1920', '--h', '1080', '--fps', '60') | Out-Null }
}
if ($Part -in 'all', '2') {
    $x = Invoke-MfScenario 'L-av1080p60-long' 'av' @('--seconds', "$LongSeconds", '--w', '1920', '--h', '1080', '--fps', '60') -Sample
    $w = @($x.samples | Where-Object name -eq 'mf-audio-worker')
    if ($w.Count -lt 30) {
        foreach ($c in 'L-worker-private-slope', 'L-worker-handles', 'L-worker-threads') { Add-MfVerdict $c 'BLOCKED' "only $($w.Count) worker samples" }
    } else {
        $t0 = ($w | Measure-Object t -Minimum).Minimum; $t1 = ($w | Measure-Object t -Maximum).Maximum
        $steady = @($w | Where-Object { $_.t -ge $t0 + 30 -and $_.t -le $t1 - 10 })
    }
    if ($w.Count -ge 30 -and $steady.Count -lt 20) {
        foreach ($c in 'L-worker-private-slope', 'L-worker-handles', 'L-worker-threads') { Add-MfVerdict $c 'BLOCKED' "only $($steady.Count) samples in the steady part" }
    } elseif ($w.Count -ge 30) {
        $slope = Get-MfSlope $steady 'private_mib'
        Add-MfVerdict 'L-worker-private-slope' $(if (Test-MfLe $slope 2.0) { 'PASS' } elseif ($null -eq $slope) { 'BLOCKED' } else { 'FAIL' }) ("{0:N3} MiB/min over {1} samples" -f $slope, $steady.Count)
        $first = $steady | Select-Object -First 1; $last = $steady | Select-Object -Last 1
        Add-MfVerdict 'L-worker-handles' $(if (Test-MfLe $last.handles ($first.handles + 5)) { 'PASS' } else { 'FAIL' }) "$($first.handles) at 30 s -> $($last.handles) at the end of the steady part"
        Add-MfVerdict 'L-worker-threads' $(if (Test-MfLe $last.threads ($first.threads + 2)) { 'PASS' } else { 'FAIL' }) "$($first.threads) at 30 s -> $($last.threads)"
    }
}

# reported: resources per process kind of the sampled run(s)
$resources = foreach ($r in $runs | Where-Object { $_.samples.Count -gt 0 }) {
    foreach ($g in $r.samples | Group-Object name, pid) {
        $s = @($g.Group); $a = $s[0]; $z = $s[-1]
        $span = $z.t - $a.t
        [pscustomobject]@{
            run = $r.id; name = $a.name; pid = $a.pid; samples = $s.Count; span_s = $span
            cpu_s = $(if ($null -ne $z.cpu_s -and $null -ne $a.cpu_s) { [math]::Round($z.cpu_s - $a.cpu_s, 3) } else { $null })
            cpu_pct_one_core = $(if ($span -gt 0 -and $null -ne $z.cpu_s) { [math]::Round(($z.cpu_s - $a.cpu_s) / $span * 100, 2) } else { $null })
            private_peak_mib = ($s | Measure-Object private_mib -Maximum).Maximum; ws_peak_mib = ($s | Measure-Object ws_mib -Maximum).Maximum
            handles_max = ($s | Measure-Object handles -Maximum).Maximum; threads_max = ($s | Measure-Object threads -Maximum).Maximum
        }
    }
}
$summary = [pscustomobject]@{
    pass = @($verdicts | Where-Object status -eq 'PASS').Count; fail = @($verdicts | Where-Object status -eq 'FAIL').Count
    blocked = @($verdicts | Where-Object status -eq 'BLOCKED').Count; not_run = @($verdicts | Where-Object status -eq 'NOT RUN').Count
}
$doc = [pscustomobject]@{
    task = '029'; generation = $Generation; part = $Part; bin = $bin; work = $work
    parameters = [pscustomobject]@{ short_s = $ShortSeconds; mid_s = $MidSeconds; long_s = $LongSeconds; short_runs = $ShortRuns }
}
$doc | Add-Member -NotePropertyName summary -NotePropertyValue $summary
$doc | Add-Member -NotePropertyName verdicts -NotePropertyValue $verdicts.ToArray()
$doc | Add-Member -NotePropertyName resources -NotePropertyValue ([object[]]@($resources))
$doc | Add-Member -NotePropertyName runs -NotePropertyValue $runs.ToArray()
$tmp = "$Out.tmp"
$doc | ConvertTo-Json -Depth 40 | Set-Content -LiteralPath $tmp -Encoding utf8
Move-Item -LiteralPath $tmp -Destination $Out
Write-Host "summary: $($summary.pass) PASS, $($summary.fail) FAIL, $($summary.blocked) BLOCKED, $($summary.not_run) NOT RUN -> $Out"
if ($summary.fail -gt 0 -or $summary.blocked -gt 0 -or $summary.not_run -gt 0) { exit 1 }
exit 0
