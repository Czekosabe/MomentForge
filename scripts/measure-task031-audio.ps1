<#
.SYNOPSIS
  Official measurements of Task 031 (audio quality at placement events, L-240), frozen generation aud-g5. The set of Task 030 (aud-g4) is kept with its
  thresholds unchanged (Task 029 isolation, Task 030 sync and correction, faults, source security, bounded buffers, the long run) and the L-240
  scenarios are added (AUD-31-P). Only processes started by the
  driver itself are captured (our own test-tone generators through WASAPI process loopback, INCLUDE tree mode) plus fully SIMULATED sources
  (recording_core::audio_sim) - no microphone, no other input, no device loopback, no EXCLUDE mode, no other application, no change of any audio setting
  (order of Task 031, section 8, which keeps the scope of Tasks 029 and 030). Simulated sources are the controlled stand-in for an independent clock and for device faults: they are never presented
  as evidence of a real device's clock.

.DESCRIPTION
  Criteria - registered here and in the header of crates/audio-capture-win/src/bin/mf-audio-drive.rs BEFORE the first official run of aud-g5 (development
  series: perf-results/task031/dev, not official; the AUD-30-* criteria were registered before aud-g4 and are unchanged). They are not relaxed after an official result is seen. A criterion that cannot be evaluated is BLOCKED,
  never PASS. No run is repeated to reach a PASS: every official run is kept in the result file.

  AUD-30-R  regression - the Task 029 set with the Task 029 thresholds UNCHANGED (the file analysis now measures each channel on its own, L-237):
            abc x -ShortRuns (-ShortSeconds s); a-alone, b-alone, ab, child, late, stop-one, patterns (-MidSeconds s); neg-not-allowed, neg-wrong-created,
            neg-wrong-hash, neg-dead, neg-same-twice, neg-uncontrolled, exit-early, fault-disk (8 s); repeat (5 x 5 s); video-lost (-MidSeconds s);
            av at 1080p60 x -ShortRuns (-ShortSeconds s).
  AUD-30-O  L-238 on the real path: neg-orphan x 2 (-MidSeconds s): an orphaned foreign descendant of the source (our own test window) ends the source as an
            explicit loss, the loss persists after the descendant ends, the other track continues.
  AUD-30-S  simulated independent clock (720p30 window, real generator A on track 0, simulated source on track 1, -SimSeconds s; +-50 ppm: 2 x -SimSeconds
            so that the net-correction check discriminates): sim-drift at -250, -100, -50, 0, +50, +100, +250 ppm and the control sim-drift-nocorr at
            +250 ppm (thresholds: driver header; tightened after the independent review, before any official run).
  AUD-30-F  simulated faults (-FaultSeconds s each; overload 12 s): lost-device, lost-format, lost-capture, lost-activation, disc, badts, untimed, tserr,
            stall, overload, hang (a loss must persist in the decoded file: `fault-loss-persists`).
  AUD-30-B  bench-correction: CPU time of the correction and (Task 031) of placement with many events without and with smoothing (reported, no
            threshold).
  AUD-31-P  L-240 (Task 031, criteria in the driver header): at +2500 and -2500 ppm (overlaps and gaps; placement only; -SimSeconds s each) the
            first forms sim-place-smooth (default smoothing; every event window at 60 dB - expected to FAIL at -2500 because of the codec, kept) and
            its control sim-place-hard (no smoothing), and the NEW scenarios sim-place-smooth-kind / sim-place-hard-kind (each event window judged
            by the kind of its event: 45 dB near gaps, 60 dB near overlaps; registered after the first development series). These runs are sampled (CPU and
            memory of the worker: the cost of smoothing on the real path, reported). The aud-g4 control S-sim-drift-nocorr-250 is repeated unchanged
            (hard placement, --no-placement-smoothing); as in aud-g4 its verdict is kept, and it is a historical reference, not an L-240 criterion.
  AUD-30-L  the long run: ONE sim-drift run at +250 ppm, 1080p60, -LongSeconds s (280: the generators and the window start up to 20 s before the timeline
            and one continuous generator run is authorised for at most 300 s), with light resource sampling: all criteria of the scenario plus worker
            private-bytes slope <= 2 MiB/min on the steady part (from 30 s until 10 s before the end), worker handles at the end of the steady part
            <= value at 30 s + 5, worker threads <= value at 30 s + 2 (Task 029 thresholds).
  Reported without threshold (extracted into `observations`): the IAudioClock probe of every loopback track (L-230), the render-device clock of every
  generator against QPC (L-230), the level of the samples received by the capture, of each decoded channel and the generator's stream/session volume
  read-only (L-232), per-track drift (ppm) and time stamp jitter, correction counters, CPU and memory of the processes of the sampled run.
  Not measured: a microphone or any physical independent clock (NOT RUN: not authorised), games, other applications, device changes, runs > 300 s.
  Status per criterion: PASS / FAIL / BLOCKED / NOT RUN. The JSON result is never overwritten.
  Parts (the budget runner stops one command after 1200 s): 1 = R; 2 = O, S, F, B, P; 3 = L.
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
    [int]$SimSeconds = 30,
    [int]$FaultSeconds = 10,
    [ValidateSet('all', '1', '2', '3')][string]$Part = 'all',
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
$work = Join-Path $Repo ("perf-results/task031/out/$Generation-p$Part-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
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
    for ($k = 1; $k -le $ShortRuns; $k++) { Invoke-MfScenario "R-A-abc-$k" 'abc' @('--seconds', "$ShortSeconds") | Out-Null }
    foreach ($s in 'a-alone', 'b-alone', 'ab', 'child', 'late', 'stop-one', 'patterns') { Invoke-MfScenario "R-B-$s" $s @('--seconds', "$MidSeconds") | Out-Null }
    foreach ($s in 'neg-not-allowed', 'neg-wrong-created', 'neg-wrong-hash', 'neg-dead', 'neg-same-twice', 'neg-uncontrolled', 'exit-early', 'fault-disk') {
        Invoke-MfScenario "R-C-$s" $s @('--seconds', '8') | Out-Null
    }
    Invoke-MfScenario 'R-D-repeat' 'repeat' @('--seconds', '5') | Out-Null
    Invoke-MfScenario 'R-D-video-lost' 'video-lost' @('--seconds', "$MidSeconds") | Out-Null
    for ($k = 1; $k -le $ShortRuns; $k++) { Invoke-MfScenario "R-E-av1080p60-$k" 'av' @('--seconds', "$ShortSeconds", '--w', '1920', '--h', '1080', '--fps', '60') | Out-Null }
}
if ($Part -in 'all', '2') {
    for ($k = 1; $k -le 2; $k++) { Invoke-MfScenario "O-neg-orphan-$k" 'neg-orphan' @('--seconds', "$MidSeconds") | Out-Null }
    foreach ($ppm in -250, -100, -50, 0, 50, 100, 250) {
        # the net-correction check must be able to tell a correction from none: 50 ppm needs 60 s (driver header)
        $sec = if ([math]::Abs($ppm) -eq 50) { 2 * $SimSeconds } else { $SimSeconds }
        Invoke-MfScenario "S-sim-drift-$ppm" 'sim-drift' @('--seconds', "$sec", '--sim-ppm', "$ppm") | Out-Null
    }
    Invoke-MfScenario 'S-sim-drift-nocorr-250' 'sim-drift-nocorr' @('--seconds', "$SimSeconds", '--sim-ppm', '250') | Out-Null
    foreach ($f in 'lost-device', 'lost-format', 'lost-capture', 'lost-activation', 'disc', 'badts', 'untimed', 'tserr', 'stall', 'overload', 'hang') {
        $sec = if ($f -eq 'overload') { 12 } else { $FaultSeconds }
        Invoke-MfScenario "F-$f" 'sim-fault' @('--seconds', "$sec", '--sim-fault', $f) | Out-Null
    }
    Invoke-MfScenario 'B-bench-correction' 'bench-correction' @('--seconds', '1') | Out-Null
    foreach ($s in 'sim-place-smooth', 'sim-place-hard', 'sim-place-smooth-kind', 'sim-place-hard-kind') {
        foreach ($ppm in 2500, -2500) { Invoke-MfScenario "P-$s-$ppm" $s @('--seconds', "$SimSeconds", '--sim-ppm', "$ppm") -Sample | Out-Null }
    }
}
if ($Part -in 'all', '3') {
    $x = Invoke-MfScenario 'L-sim-drift-250-1080p60-long' 'sim-drift' @('--seconds', "$LongSeconds", '--w', '1920', '--h', '1080', '--fps', '60', '--sim-ppm', '250') -Sample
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

# reported: observations of L-230 / L-232 / drift per run (no threshold)
$observations = foreach ($r in $runs | Where-Object { $_.result -and $_.result.worker }) {
    $res = $r.result
    [pscustomobject]@{
        run = $r.id
        tracks = @($res.worker.tracks | ForEach-Object {
                [pscustomobject]@{ label = $_.label; drift_ppm = $_.drift_ppm; timestamp_rms_us = $_.timestamp_rms_us; clock = $_.clock; received = $_.received
                    correction = $_.correction; gap_events = $_.gap_events; overlap_events = $_.overlap_events; lost_reason = $_.lost_reason }
            })
        channels = @($res.PSObject.Properties | Where-Object { $_.Name -like 'track*_channel_dbfs' } | ForEach-Object { [pscustomobject]@{ name = $_.Name; value = $_.Value } })
        generators = @($res.generators | ForEach-Object { [pscustomobject]@{ role = $_.role; amp_db = $_.amp_db; stream_volume = $_.stream_volume
                    render_clock_vs_qpc_ppm = $_.render_clock_vs_qpc_ppm; render_clock_points = $_.render_clock_points; render_clock_span_s = $_.render_clock_span_s } })
        click_phase_ms = $res.click_phase_ms; sim_markers = $res.sim_markers; tracks_sync = $res.tracks_sync; bench = $res.bench
        placement = $res.placement; track1_absence_all_windows_reported = $res.track1_absence_all_windows_reported
        smoothing = @($res.worker.tracks | ForEach-Object { [pscustomobject]@{ label = $_.label; smoothing = $_.smoothing; logged_events = @($_.placement_events).Count } })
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
    task = '031'; generation = $Generation; part = $Part; bin = $bin; work = $work
    parameters = [pscustomobject]@{ short_s = $ShortSeconds; mid_s = $MidSeconds; long_s = $LongSeconds; short_runs = $ShortRuns; sim_s = $SimSeconds; fault_s = $FaultSeconds }
}
$doc | Add-Member -NotePropertyName summary -NotePropertyValue $summary
$doc | Add-Member -NotePropertyName verdicts -NotePropertyValue $verdicts.ToArray()
$doc | Add-Member -NotePropertyName resources -NotePropertyValue ([object[]]@($resources))
$doc | Add-Member -NotePropertyName observations -NotePropertyValue ([object[]]@($observations))
$doc | Add-Member -NotePropertyName runs -NotePropertyValue $runs.ToArray()
$tmp = "$Out.tmp"
$doc | ConvertTo-Json -Depth 40 | Set-Content -LiteralPath $tmp -Encoding utf8
Move-Item -LiteralPath $tmp -Destination $Out
Write-Host "summary: $($summary.pass) PASS, $($summary.fail) FAIL, $($summary.blocked) BLOCKED, $($summary.not_run) NOT RUN -> $Out"
if ($summary.fail -gt 0 -or $summary.blocked -gt 0 -or $summary.not_run -gt 0) { exit 1 }
exit 0
