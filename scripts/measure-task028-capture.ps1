#requires -Version 7.0
<#
.SYNOPSIS
  Official measurements of Task 028 (capture performance and 1080p60 stabilisation): our own animated test windows (mf-capwin, GDI and DXGI flip-model) ->
  Windows.Graphics.Capture (CreateForWindow) -> recording core -> NVENC through the pinned FFmpeg helper -> MP4, verified by decoding the file again and by the
  per-picture accounting of the trace (window log + worker trace + numbers read from the decoded file). Run it from a FROZEN binary directory
  (scripts/freeze-measurement.ps1, generation cap-gN). Only windows of OUR test processes are ever captured.

.DESCRIPTION
  ROUND 3 (generation cap-g5; Task 028 "Final Correctness & Acceptance Verification"): the criteria of cap-g4 are UNCHANGED, including the limit of +1.0
    percentage point of the paired GDI regression and every other limit; nothing is relaxed. What is new:
    r3 L-220: the recorder no longer discards a delivery because a SPARSE fingerprint equals the previous one: equal fingerprints are only a pre-filter and the
        contents are compared exactly. CAP-28-I runs a test window whose picture number lives only in small cells between the rows that the sparse fingerprint
        reads (`--pattern local`), recorded as 1080p60 D3D for -ShortSeconds s, -ShortRuns times; every run is judged on the DECODED FILE alone (the numbers are read
        from the cells after lossy coding): exit 0, finalized, complete, UserRequest, frames == planned == in the file == 60 * seconds, h264 1920x1080, presentation-
        time spacing within 1 ms of 1/60, duration within 50 ms, MomentForge metadata probe Complete, 0 unreadable pictures, 0 pictures backwards, accounting
        identity and delivery identity as in CAP-28-A, repeated outputs <= 0.5 %, pictures of the covered span absent from the file <= 0.5 %, longest run of repeated
        outputs <= 2 and of skipped picture numbers <= 2, arming <= 3000 ms, no process left running; reported: exact comparisons, fingerprint collisions (pictures
        the sparse fingerprint could not tell apart), time spent comparing and copying. The picture numbers of the trace are not available for this pattern: the
        trace is off in CAP-28-I (the per-picture accounting of the other scenarios is unchanged).
    r3 CAP-28-D: 720p60 on the GDI window is run as SIX pairs (three per order: before-first on odd repetitions, after-first on even ones); every pair is judged on
        its own with the limits above; the verdict details give the three stages separately (source -> capture callback, capture callback -> file, source -> file).
    r3 parts: 1 = A, B, G, D (720p30, 1080p30); 2 = D (720p60 GDI x6 pairs, 720p60 D3D x1 pair), H; 3 = E, F, C; 4 = CAP-28-I.
  ROUND 2 (generation cap-g4; the criteria below are UNCHANGED from cap-g3 except where marked "r2"): the method changed, not the limits.
    r2 sampling: the external resource sampler of cap-g3 (process list through CIM, per-process GPU performance counters) ran next to EVERY recording and was
        suspected of disturbing it (L-215). Every run now has a sampling mode: 'off' = nothing outside the recording except the in-process probe of the worker
        (CPU time of the worker and of the encoder helper, system idle, every 10 ms, written into the trace) - used for all loss/latency runs; 'light' = known
        process ids read with Get-Process about once a second, a process list only every 5 s, no counters - the long run (memory slope) and the start/stop series;
        'full' = the sampler of cap-g3 including the GPU engine and memory counters - only the CAP-28-G resource pair (reported; its after-run is judged like any
        other 1080p60 D3D run). The two kinds of result are reported separately and are never summed.
    r2 parts (each <= 1200 s): 1 = CAP-28-A, B, G, D (720p30, 1080p30); 2 = CAP-28-D (720p60 GDI x3 pairs, 720p60 D3D x1 pair), CAP-28-H; 3 = CAP-28-E, F, C.
  Criteria - registered here BEFORE the first official run (the development series that led to them are in perf-results/task028/diag and are not official).
  They are not relaxed after an official result is seen. A criterion that cannot be evaluated is BLOCKED, never PASS. No run is repeated to reach a PASS: every
  official run is kept in the result file.

  Definitions (per run, from the per-picture accounting; "window picture" = a picture the test window painted inside the span of the recording):
    recorder loss   = window pictures the capture DELIVERED (readable) that are not in the file and were not an intended selection (a picture is "intended
                      selection" only when the source is faster than the output rate: not applicable to 60 Hz sources recorded at 60 fps)
                      -> trace.loss.after_delivery_pct
    end-to-end loss = window pictures absent from the file for ANY reason (source, compositor/capture, recorder) -> trace.loss.end_to_end_pct
    repeat          = output frames that repeat the previous picture (CFR fill) -> trace.loss.repeat_pct
    unexplained     = pictures that are in none of the explained categories (trace.fates.other, lost in the queue, written but not in the file)

  CAP-28-A  1080p60, DXGI flip-model window 60 Hz (the representative source: a game also presents through D3D), -ShortRuns independent runs of -ShortSeconds s
            (new processes every run). EACH run, no averaging:
              driver exit 0, worker exit 0, finalized, complete, stop reason UserRequest; frames written == planned == in the file == 60 * seconds;
              file: h264 1920x1080, presentation-time spacing within 1 ms of 1/60, duration within 50 ms, MomentForge metadata probe Complete;
              0 foreign (unreadable) pictures, 0 pictures backwards, 0 numbers beyond what the window painted;
              accounting: written - repeated == offered - dropped in the queue; delivery identity: delivered by the capture callback == recorder side (accepted +
              superseded + identical merged + discarded while arming + pending at the end + refused) + source side (hand-off channel full or copy failed + wrong size +
              while lost) + 0..7 pictures in flight at the end (r2: the bound of the hand-off 2 + copy-thread output 3 + one in the copy + one in the callback); trace buffer without overflow; at least half of the output frames are different window pictures;
              recorder loss <= 0.5 %; end-to-end loss <= 0.5 %; repeats <= 0.5 %; longest run of missing window pictures <= 2 and of repeated outputs <= 2;
              unexplained pictures == 0; pictures dropped in the queue == 0; arming <= 3000 ms; video-encode engine of the encoder > 0 at least once
              (r2: judged only in the 'full'-sampled resource run CAP-28-G/after, BLOCKED if the counter is unavailable; N/A in the unsampled runs); no process of the pipeline left running.
  CAP-28-B  the same for GDI window 60 Hz as the SECOND controlled source, -ShortRuns runs, EXCEPT that the end-to-end loss and the repeats are REPORTED, not
            judged: a GDI window gives no objective evidence that a picture was presented, and in development (after the display state of the machine changed
            between two series of the same day) 25-30 % of its pictures never reached the capture callback with identical binaries while the recorder lost
            none after delivery (cause open: source or compositor; see KNOWN_ISSUES). The recorder criteria (loss after delivery, unexplained, content, file,
            accounting, exit) ARE judged.
  CAP-28-C  the long run: ONE run of -LongSeconds s (300) of 1080p60 D3D: all criteria of CAP-28-A plus worker private-bytes slope <= 2 MiB/min and encoder
            slope <= 5 MiB/min on the steady part (from 30 s until 10 s before the end), worker handles at the end of the steady part <= baseline + 5, queue high water <= 4 (stricter than the driver's capacity of 8).
  CAP-28-D  regression, PAIRED in the same session (alternating before/after, the "before" is -BaselineBinDir = the recorder of the development baseline with
            the Task 027 slot policy, same driver and window): 720p30, 1080p30 and 720p60 (GDI window) for -ShortSeconds s each. For every format: the new run
            satisfies the functional criteria of CAP-28-B (recorder loss <= 0.5 %), AND end-to-end loss(new) <= end-to-end loss(before) + 1.0 percentage point,
            AND repeats(new) <= repeats(before) + 1.0 percentage point. (Absolute Task 027 limits are reported, not judged: the GDI source delivers differently
            from hour to hour, so only a paired comparison attributes a difference to the change.)
  CAP-28-E  start/stop series: -Cycles sessions of 3 s of 1080p60 (one new worker process per session): every cycle finalized, complete, 180 frames, 0 foreign,
            0 backwards; supervisor handles end <= baseline + 5; private bytes growth after the baseline <= 10 MiB; no pipeline process left running.
  CAP-28-D r2: 720p30 and 1080p30 (GDI) x1 pair each; 720p60 GDI x3 pairs and 720p60 D3D x1 pair (the order inside a pair alternates); every pair judged on its own.
  CAP-28-G  resource comparison with the SAME ('full') sampler: one 1080p60 D3D run of the new recorder and one of the "before" recorder (-BaselineBinDir; order
            alternates within the 720p60 repetitions only: the single pairs run before-first, G after-first); judged only as "the pipeline CPU (worker + encoder, percent of one core) of the new run is at most 5 points above the before-run";
            memory, GPU and copy cost are reported. The new run is also judged as a CAP-28-A run (loss etc.).
  CAP-28-H  r2, controlled back-pressure with a stand-in for the encoder helper that stops reading on a schedule (mf-slowpipe; test tool, never in the product):
            H1 720p60 D3D 45 s, stalls of 0.3 s at frame 300, 1.9 s at 900, 5 s at 1500: exit 0, finalized, complete, UserRequest, frames == planned == in the file;
            accounting identity; at least the 3 scheduled stalls (>= 100 ms) seen at the encoder input, the longest within 4.9-5.6 s (a further slow write during the catch-up burst is reported, not an error); EVERY eviction of the bounded queue lies inside a stall or within 1.5 s after
            it (the catch-up writes of the repeats); evictions == pictures lost in the queue == dropped in the queue (nothing unexplained); evictions inside the
            stalls >= 80 % of the prediction sum(rate * stall - queue capacity - 1); queue high water <= capacity; no leftover process.
            H2 a stall of 12 s (shorter than the watchdog of 15 s) at frame 900 of a 20 s recording (the stop request that ends the 20 s timeline arrives inside it): finalized, complete, UserRequest,
            frames == planned == in the file, wall time <= 20 s + 12 s + 15 s.
            H3 a stall that does not end (40 s) at frame 600 of a 20 s recording: the recording ends as an explicit Fault (stop reason Fault, the fault says the helper
            stopped consuming frames), within 20 s + 15 s + 10 s of wall time, no leftover process, no hang.
  CAP-28-F  source safety (unchanged rules, re-run because the capture code changed): nine tampered targets refused with the expected reason and nothing created;
            a second window of ours placed ON TOP of the recorded one: 0 foreign pictures and full length; window closed -> SourceGone with a clean prefix;
            orderly stop -> complete with frames == planned; a stop 300 ms after the start (during arming/alignment; L-212): either a recording whose length
            equals what the clock produced (complete, frames == planned == in the file) or an explicit non-complete result; never a complete result without
            frames; no leftover process.
  Reported without threshold (L-206/L-209): cumulative CPU seconds of the worker, of the encoder and (separately, NOT part of the pipeline) of the test window;
  percent of one core over the recording; private bytes peak and steady median, working set, handles, threads; GPU engines of the worker and of the encoder as the
  MEAN over all samples of the run and the maximum, per engine type (types are not added); GPU dedicated memory peak; GPU->CPU copy cost; queue high water; disk
  throughput; latencies as median/p95/p99/max from the trace (window paint end -> capture callback, callback -> copy done, copy -> slot close, queue wait,
  hand-over to the encoder input; "hand-over to the encoder input" is NOT encoding and NOT durability; glass-to-file latency is NOT MEASURED).
  Not measured: the effect on the frame rate of a game, real games, audio, HDR/1440p/4K, other GPU vendors.
  Status per criterion: PASS / FAIL / BLOCKED (N/A = reported only). The JSON result is never overwritten.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$BaselineBinDir,
    [Parameter(Mandatory)][string]$Generation,
    [Parameter(Mandatory)][string]$Out,
    [int]$ShortSeconds = 30,
    [int]$LongSeconds = 300,
    [int]$ShortRuns = 3,
    [int]$Cycles = 10,
    # the budget runner stops one command after 1200 s: the official run is made in two parts with the SAME criteria (r2: three parts, see the header)
    [ValidateSet('all', '1', '2', '3', '4')][string]$Part = 'all',
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
function Get-MfBins([string]$Dir) {
    $b = (Resolve-Path -LiteralPath $Dir).Path
    foreach ($need in 'mf-cap-run.exe', 'mf-rec-worker.exe', 'mf-capwin.exe') { if (-not (Test-Path -LiteralPath (Join-Path $b $need))) { throw "missing $need in $b" } }
    $b
}
$bin = Get-MfBins $BinDir
if ($Part -in 'all', '2' -and -not (Test-Path -LiteralPath (Join-Path $bin 'mf-slowpipe.exe'))) { throw "missing mf-slowpipe.exe in $bin (needed by CAP-28-H)" }
$binBase = Get-MfBins $BaselineBinDir
$driver = Join-Path $bin 'mf-cap-run.exe'
$driverBase = Join-Path $binBase 'mf-cap-run.exe'
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task028/out/$Generation-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$verdicts = New-Object System.Collections.Generic.List[object]
function Add-MfVerdict([string]$Id, [string]$Status, [string]$Detail) { $verdicts.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }) }
function Add-MfCheck([string]$Id, [bool]$Ok, [string]$Detail) { Add-MfVerdict $Id $(if ($Ok) { 'PASS' } else { 'FAIL' }) $Detail }

# PowerShell compares $null -le 0.5 as TRUE: every upper limit goes through this helper, so a missing value can never pass a limit
function Test-MfLe($Value, [double]$Limit) { return ($null -ne $Value) -and ([double]$Value -le $Limit) }
function Get-MfSlopeMiBPerMin($Samples, [string]$Field, [double]$FromSeconds) {
    $pts = @($Samples | Where-Object { $_.t -ge $FromSeconds -and $null -ne $_.$Field })
    if ($pts.Count -lt 5) { return $null }
    $n = $pts.Count; $sx = ($pts | Measure-Object t -Sum).Sum; $sy = ($pts | Measure-Object $Field -Sum).Sum
    $sxx = 0.0; $sxy = 0.0
    foreach ($q in $pts) { $sxx += $q.t * $q.t; $sxy += $q.t * $q.$Field }
    $den = $n * $sxx - $sx * $sx
    if ([math]::Abs($den) -lt 1e-9) { return 0.0 }
    return [math]::Round((($n * $sxy - $sx * $sy) / $den) * 60.0 / 1MB, 3)
}

# Size of a file that another process holds open (a directory listing shows a stale size for a file that is still being written).
function Get-MfOpenFileSize([string]$Path) {
    try { $fs = [IO.File]::Open($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete); try { return [int64]$fs.Length } finally { $fs.Dispose() } } catch { return 0L }
}

# GPU engines of ONE process (peak per engine type AND the running sum for the mean over the whole run) and its dedicated GPU memory, from the Windows counters.
function Get-MfGpuOf([int]$ProcessId, [hashtable]$Engines, [hashtable]$Acc, [ref]$MemPeak, [ref]$EncodePeak) {
    try {
        $ce = Get-Counter -Counter "\GPU Engine(pid_$($ProcessId)_*)\Utilization Percentage" -ErrorAction Stop
        $perType = @{}
        foreach ($cs in $ce.CounterSamples) { if ($cs.InstanceName -match 'engtype_(\w+)') { $perType[$Matches[1]] = [double]$perType[$Matches[1]] + $cs.CookedValue } }
        foreach ($k in $perType.Keys) {
            $Engines[$k] = [math]::Max([double]$Engines[$k], $perType[$k])
            $Acc["$k|sum"] = [double]$Acc["$k|sum"] + $perType[$k]; $Acc["$k|n"] = [int]$Acc["$k|n"] + 1
        }
        $EncodePeak.Value = [math]::Max($EncodePeak.Value, [double]$perType['VideoEncode'])
    } catch { }
    try {
        $cm = Get-Counter -Counter "\GPU Process Memory(pid_$($ProcessId)_*)\Dedicated Usage" -ErrorAction Stop
        $MemPeak.Value = [math]::Max($MemPeak.Value, [double](($cm.CounterSamples | Measure-Object CookedValue -Sum).Sum))
    } catch { }
}
function Get-MfMeans([hashtable]$Acc) {
    $o = [ordered]@{}
    foreach ($k in @($Acc.Keys | Where-Object { $_ -like '*|sum' })) { $t = $k.Substring(0, $k.Length - 4); $o[$t] = [math]::Round($Acc[$k] / [math]::Max(1, $Acc["$t|n"]), 2) }
    $o
}

# A process counts as alive only when it has not exited (an exited process whose handle another process still holds is still returned by Get-Process).
function Test-MfAlive([int]$ProcessId) { $q = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue; return [bool]($q -and -not $q.HasExited) }

# Processes of the pipeline (worker, test window, encoder helper) that were started after $Since and are still running (found by name, so it works without sampler).
function Get-MfLeftCount([datetime]$Since) {
    $n = 0
    foreach ($q in @(Get-Process -Name 'mf-rec-worker', 'mf-capwin', 'ffmpeg', 'mf-slowpipe' -ErrorAction SilentlyContinue)) {
        try { if (-not $q.HasExited -and $q.StartTime -ge $Since) { $n++ } } catch { }
    }
    $n
}

# Runs the driver. $Sampling: 'off' = nothing but waiting for the driver (the in-process probe of the worker measures what it can); 'light' = Get-Process of the
# known pipeline processes about once a second and a process list every 5 s; 'full' = the sampler of cap-g3 (process list every tick, GPU counters, file sizes).
function Invoke-MfCap([string]$Label, [string[]]$DriverArgs, [string]$DriverExe = $driver, [string]$Sampling = 'off') {
    $so = Join-Path $work "$Label.out.json"
    $startedAt = Get-Date
    $dp = Start-Process -FilePath $DriverExe -ArgumentList $DriverArgs -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $roles = @{ fixture = @{}; worker = @{}; encoder = @{} }
    $peak = @{ worker = @{ priv = 0L; ws = 0L; handles = 0; threads = 0 }; encoder = @{ priv = 0L; ws = 0L; handles = 0; threads = 0 }; fixture = @{ priv = 0L; ws = 0L; handles = 0; threads = 0 } }
    $gpu = @{ worker = @{}; encoder = @{} }; $gpuAcc = @{ worker = @{}; encoder = @{} }; $gpuMem = @{ worker = 0.0; encoder = 0.0 }; $encodePeak = 0.0; $gpuAvail = $false
    $series = New-Object System.Collections.Generic.List[object]
    $outIdx = [array]::IndexOf($DriverArgs, '--out'); $outDir = if ($outIdx -ge 0) { $DriverArgs[$outIdx + 1].Trim([char]34) } else { $null }
    $fileMax = @{}
    $sw = [Diagnostics.Stopwatch]::StartNew(); $tick = 0
    $fix = @(); $wrk = @(); $enc = @()
    while ($Sampling -ne 'off' -and -not $dp.HasExited) {
        if ($Sampling -eq 'full' -or $tick % 5 -eq 0 -or $wrk.Count -eq 0) {
            $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name -ErrorAction SilentlyContinue)
            $kids = @($all | Where-Object { $_.ParentProcessId -eq $dp.Id })
            $fix = @($kids | Where-Object { $_.Name -eq 'mf-capwin.exe' })
            $wrk = @($kids | Where-Object { $_.Name -eq 'mf-rec-worker.exe' })
            $enc = @($all | Where-Object { ($_.Name -eq 'ffmpeg.exe' -or $_.Name -eq 'mf-slowpipe.exe') -and $wrk.ProcessId -contains $_.ParentProcessId })
        }
        foreach ($pair in @(@('fixture', $fix), @('worker', $wrk), @('encoder', $enc))) {
            $role = $pair[0]
            foreach ($pr in $pair[1]) {
                $gp = Get-Process -Id $pr.ProcessId -ErrorAction SilentlyContinue
                if (-not $gp) { continue }
                # cumulative CPU time: the last value seen before a process ended (up to ~1.5 s early); the sum over the processes of a role
                $roles[$role][[int]$pr.ProcessId] = $gp.TotalProcessorTime.TotalSeconds
                $pk = $peak[$role]
                $pk.priv = [math]::Max($pk.priv, $gp.PrivateMemorySize64); $pk.ws = [math]::Max($pk.ws, $gp.WorkingSet64)
                $pk.handles = [math]::Max($pk.handles, $gp.HandleCount); $pk.threads = [math]::Max($pk.threads, $gp.Threads.Count)
                if ($role -eq 'worker' -or $role -eq 'encoder') { $series.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; role = $role; priv = $gp.PrivateMemorySize64; handles = $gp.HandleCount; threads = $gp.Threads.Count }) }
            }
        }
        $dq = Get-Process -Id $dp.Id -ErrorAction SilentlyContinue
        if ($dq) { $series.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; role = 'driver'; priv = $dq.PrivateMemorySize64; handles = $dq.HandleCount; threads = $dq.Threads.Count }) }
        if ($Sampling -eq 'full') {
            if ($tick % 2 -eq 0) {
                $encDummy = 0.0
                foreach ($pr in $wrk) { $mp = [ref]$gpuMem.worker; $e0 = [ref]$encDummy; Get-MfGpuOf ([int]$pr.ProcessId) $gpu.worker $gpuAcc.worker $mp $e0; $gpuMem.worker = $mp.Value }
                foreach ($pr in $enc) { $mp = [ref]$gpuMem.encoder; $e1 = [ref]$encodePeak; Get-MfGpuOf ([int]$pr.ProcessId) $gpu.encoder $gpuAcc.encoder $mp $e1; $gpuMem.encoder = $mp.Value; $encodePeak = $e1.Value; $gpuAvail = $gpuAvail -or ($gpu.encoder.Count -gt 0) }
            }
            if ($outDir) { foreach ($f in @(Get-ChildItem -LiteralPath $outDir -Recurse -File -ErrorAction SilentlyContinue)) { $fileMax[$f.FullName] = [math]::Max([int64]$fileMax[$f.FullName], (Get-MfOpenFileSize $f.FullName)) } }
        }
        $tick++
        Start-Sleep -Milliseconds $(if ($Sampling -eq 'full') { 700 } else { 1000 })
    }
    $dp.WaitForExit()
    $wall = $sw.Elapsed.TotalSeconds
    $dirPeak = 0L
    if ($outDir) { foreach ($f in @(Get-ChildItem -LiteralPath $outDir -Recurse -File -ErrorAction SilentlyContinue)) { $fileMax[$f.FullName] = [math]::Max([int64]$fileMax[$f.FullName], (Get-MfOpenFileSize $f.FullName)) } }
    foreach ($v in $fileMax.Values) { $dirPeak += [int64]$v }
    $left = Get-MfLeftCount $startedAt.AddSeconds(-1)
    $json = $null
    $line = @(Get-Content -LiteralPath $so -ErrorAction SilentlyContinue | Where-Object { $_ -like '{*' } | Select-Object -Last 1)
    if ($line.Count -gt 0) { try { $json = $line[0] | ConvertFrom-Json } catch { $json = $null } }
    $cpu = @{}
    foreach ($role in $roles.Keys) { $cpu[$role] = [math]::Round((($roles[$role].Values | Measure-Object -Sum).Sum), 2) }
    $recWall = if ($json -and $json.worker -and $json.worker.wall_ms) { [double]$json.worker.wall_ms / 1000.0 } else { $wall }
    $sampled = ($Sampling -ne 'off')
    $pct = { param($s) if ($sampled -and $recWall -gt 0) { [math]::Round(100.0 * $s / $recWall, 1) } else { $null } }
    $med = { param($role) $v = @($series | Where-Object { $_.role -eq $role -and $_.t -ge 10 } | ForEach-Object { [double]$_.priv } | Sort-Object); if ($v.Count) { [math]::Round($v[[int]($v.Count / 2)] / 1MB, 1) } else { $null } }
    [pscustomobject]@{
        label = $Label; sampling = $Sampling; exit = $dp.ExitCode; wall_s = [math]::Round($wall, 2); recording_wall_s = [math]::Round($recWall, 2); json = $json
        cpu_seconds_cumulative = @{ worker = $cpu.worker; encoder = $cpu.encoder; window_NOT_PIPELINE = $cpu.fixture }
        worker_cpu_percent_of_one_core = (& $pct $cpu.worker); encoder_cpu_percent_of_one_core = (& $pct $cpu.encoder)
        pipeline_cpu_percent_of_one_core = (& $pct ($cpu.worker + $cpu.encoder)); window_cpu_percent_of_one_core_NOT_PIPELINE = (& $pct $cpu.fixture)
        peak = @{ worker_priv_mib = [math]::Round($peak.worker.priv / 1MB, 1); worker_priv_steady_median_mib = (& $med 'worker'); worker_ws_mib = [math]::Round($peak.worker.ws / 1MB, 1); worker_handles = $peak.worker.handles; worker_threads = $peak.worker.threads
                  encoder_priv_mib = [math]::Round($peak.encoder.priv / 1MB, 1); encoder_priv_steady_median_mib = (& $med 'encoder'); encoder_ws_mib = [math]::Round($peak.encoder.ws / 1MB, 1); encoder_handles = $peak.encoder.handles
                  window_priv_mib_NOT_PIPELINE = [math]::Round($peak.fixture.priv / 1MB, 1) }
        gpu_worker_engines_max_percent = $gpu.worker; gpu_worker_engines_mean_percent = (Get-MfMeans $gpuAcc.worker)
        gpu_encoder_engines_max_percent = $gpu.encoder; gpu_encoder_engines_mean_percent = (Get-MfMeans $gpuAcc.encoder)
        gpu_worker_dedicated_memory_peak_mib = [math]::Round($gpuMem.worker / 1MB, 1); gpu_encoder_dedicated_memory_peak_mib = [math]::Round($gpuMem.encoder / 1MB, 1)
        gpu_available = $gpuAvail; gpu_videoencode_max_percent = [math]::Round($encodePeak, 1)
        disk_written_mib = [math]::Round($dirPeak / 1MB, 1); disk_write_mib_per_s_mean = if ($dirPeak -gt 0 -and $wall -gt 0) { [math]::Round(($dirPeak / 1MB) / $wall, 2) } else { $null }
        pipeline_processes_left_running = $left; series = $series
    }
}

function Get-MfDriverArgs([string]$OutDir, [string]$TraceDir, [string[]]$More) {
    @('record', '--ffmpeg', "`"$ffmpeg`"", '--ffprobe', "`"$ffprobe`"", '--out', "`"$OutDir`"", '--trace-dir', "`"$TraceDir`"") + $More
}
function Format-MfLat($l) { if ($l) { "median $($l.median) / p95 $($l.p95) / p99 $($l.p99) / max $($l.max) ms (n=$($l.n))" } else { 'not available' } }

# ------------------------------------------------------------------ evaluation of one real recording
# Mode 'full': the end-to-end loss and the repeats are judged (a source with objective delivery); 'recorder': they are reported only.
function Test-Mf28Run([string]$Id, $r, [int]$Fps, [int]$Seconds, [int]$ExpW, [int]$ExpH, [string]$Mode, [bool]$Judge = $true) {
    $n0 = $verdicts.Count
    Test-Mf28RunCore $Id $r $Fps $Seconds $ExpW $ExpH $Mode
    # a run of the "before" recorder is REPORTED with the same evaluator but never judged (its verdicts must not decide the result of the script)
    if (-not $Judge) { for ($i = $n0; $i -lt $verdicts.Count; $i++) { $verdicts[$i].detail = "[reported only; evaluator said $($verdicts[$i].status)] " + $verdicts[$i].detail; $verdicts[$i].status = 'N/A' } }
}
function Test-Mf28RunCore([string]$Id, $r, [int]$Fps, [int]$Seconds, [int]$ExpW, [int]$ExpH, [string]$Mode) {
    $j = $r.json
    if (-not $j -or -not $j.worker -or -not $j.file -or -not $j.trace) { Add-MfVerdict "$Id/result" 'FAIL' "the driver produced no complete result (exit $($r.exit))"; return }
    $w = $j.worker; $f = $j.file; $t = $j.trace; $exp = $Fps * $Seconds
    Add-MfCheck "$Id/exit" ($r.exit -eq 0 -and $j.worker_exit -eq 0 -and $w.finalized -and $w.complete -and $w.stop_reason -eq 'UserRequest') "driver $($r.exit), worker $($j.worker_exit), finalized=$($w.finalized), complete=$($w.complete), stop=$($w.stop_reason), fault=$($w.fault)"
    Add-MfCheck "$Id/frames" ($w.frames_written -eq $exp -and $w.frames_planned -eq $exp -and $f.frames -eq $exp) "written $($w.frames_written), planned $($w.frames_planned), in the file $($f.frames), expected $exp"
    Add-MfCheck "$Id/file" ($f.codec -eq 'h264' -and $f.width -eq $ExpW -and $f.height -eq $ExpH -and (Test-MfLe $f.pts_max_deviation_ms 1.0) -and [math]::Abs($f.duration_s - $Seconds) -le 0.05) "codec $($f.codec), $($f.width)x$($f.height), pts spacing deviation max $($f.pts_max_deviation_ms) ms, duration $($f.duration_s) s (CFR timeline)"
    $mp = $f.media_core_probe
    Add-MfCheck "$Id/media-core" ($mp.ok -and $mp.state -eq 'Complete' -and $mp.codec -eq 'h264' -and $mp.w -eq $ExpW -and $mp.h -eq $ExpH -and [math]::Abs($mp.duration_ms - $Seconds * 1000) -le 50) "metadata probe of MomentForge: ok=$($mp.ok) state=$($mp.state) $($mp.codec) $($mp.w)x$($mp.h) $($mp.duration_ms) ms"
    Add-MfCheck "$Id/content" ($f.unreadable_pictures -eq 0 -and $f.backwards -eq 0 -and $f.ids_beyond_window -eq 0) "foreign pictures $($f.unreadable_pictures), backwards $($f.backwards), numbers beyond the window $($f.ids_beyond_window)"
    Add-MfCheck "$Id/accounting" (($w.frames_written - $w.frames_duplicated) -eq ($w.frames_offered - $w.frames_dropped_in_queue)) "written $($w.frames_written) - repeated $($w.frames_duplicated) = offered $($w.frames_offered) - dropped in the queue $($w.frames_dropped_in_queue)"
    $sum = $w.frames_offered + $w.frames_superseded + $w.frames_identical_merged + $w.warmup_discarded + $w.frames_pending_at_end + $w.frames_refused
    $srcSide = $w.feed_dropped_at_source + $w.feed_wrong_size + $w.feed_discarded_while_lost
    $inflight = $w.feed_delivered - $sum - $srcSide
    Add-MfCheck "$Id/delivery-identity" ($inflight -ge 0 -and $inflight -le 7) "delivered by the capture callback $($w.feed_delivered) = recorder side $sum (accepted $($w.frames_offered) + superseded $($w.frames_superseded) + identical merged $($w.frames_identical_merged) + discarded while arming $($w.warmup_discarded) + pending at the end $($w.frames_pending_at_end) + refused $($w.frames_refused)) + source side $srcSide (hand-off channel full / copy failed $($w.feed_dropped_at_source), wrong size $($w.feed_wrong_size), while lost $($w.feed_discarded_while_lost)) + in flight at the end $inflight (allowed 0..7)"
    $L = $t.loss; $Fates = $t.fates
    Add-MfCheck "$Id/recorder-loss" (Test-MfLe $L.after_delivery_pct 0.5) "delivered but not in the file: $($L.after_delivery_pct) % (limit 0.5 %); thinned by the slot stage (intended selection only if the source is faster): $($w.frames_superseded)"
    Add-MfCheck "$Id/trace-complete" ($t.worker_events.trace_overflow -eq 0) "trace buffer overflow: $($t.worker_events.trace_overflow) (a run with lost trace events is not evaluated: pictures would look undelivered)"
    Add-MfCheck "$Id/not-frozen" ($null -ne $f.distinct_ids -and $f.distinct_ids -ge (0.5 * $exp)) "different window pictures in the file: $($f.distinct_ids) of $exp output frames (at least half must be different: a recording that repeats one picture is not a recording, whatever the loss counters say)"
    Add-MfCheck "$Id/unexplained" (($Fates.other -eq 0) -and ($Fates.lost_in_queue -eq 0) -and ($Fates.written_not_in_file -eq 0) -and ($w.frames_dropped_in_queue -eq 0)) "unexplained $($Fates.other), lost in the queue $($Fates.lost_in_queue), written but not in the file $($Fates.written_not_in_file), dropped in the queue $($w.frames_dropped_in_queue)"
    if ($Mode -eq 'full') {
        Add-MfCheck "$Id/end-to-end" (Test-MfLe $L.end_to_end_pct 0.5) "window pictures absent from the file for any reason: $($L.end_to_end_pct) % (limit 0.5 %); never delivered $($L.never_arrived_pct) %"
        Add-MfCheck "$Id/repeats" (Test-MfLe $L.repeat_pct 0.5) "repeated outputs $($L.repeated_outputs) ($($L.repeat_pct) %, limit 0.5 %)"
        Add-MfCheck "$Id/longest-runs" ((Test-MfLe $L.longest_missing_run 2) -and (Test-MfLe $L.longest_repeat_run 2)) "longest run of missing window pictures $($L.longest_missing_run), of repeated outputs $($L.longest_repeat_run) (limit 2)"
    } else {
        Add-MfVerdict "$Id/end-to-end" 'N/A' "reported only: window pictures absent from the file $($L.end_to_end_pct) % (never delivered $($L.never_arrived_pct) %), repeats $($L.repeat_pct) %, longest missing run $($L.longest_missing_run), longest repeat run $($L.longest_repeat_run)"
    }
    Add-MfVerdict "$Id/stages" 'N/A' "reported: painted $($t.stages.painted) | displayed with evidence $($t.stages.displayed_with_evidence) | delivered readable $($t.stages.delivered_readable) | extra deliveries $($t.stages.extra_deliveries) | handoff dropped $($t.worker_events.handoff_dropped) | copies $($w.feed_copies) (mean $([math]::Round($w.feed_copy_us_sum / [math]::Max(1, $w.feed_copies))) us, max $($w.feed_copy_us_max) us) | offered to slot $($t.stages.offered_to_slot) | chosen $($t.stages.chosen) | queued $($t.stages.queued) | written to the encoder $($t.stages.written_to_encoder) | in the file $($t.stages.in_file) | arming $($w.arm_ms) ms | queue high water $($w.queue_high_water)"
    Add-MfVerdict "$Id/latency" 'N/A' "PARTIAL (reported, not judged): paint end -> capture callback $(Format-MfLat $t.latency_ms.paint_end_to_capture_callback) | callback -> copy done $(Format-MfLat $t.latency_ms.callback_to_copy_done) | slot wait (offer -> slot close) $(Format-MfLat $t.latency_ms.offer_to_slot_close) | queue wait $(Format-MfLat $t.latency_ms.queue_wait) | hand-over to the encoder input $(Format-MfLat $t.latency_ms.encoder_input_write) | paint end -> encoder input $(Format-MfLat $t.latency_ms.paint_end_to_encoder_input); encoding, durability and glass-to-file latency NOT MEASURED"
    Add-MfCheck "$Id/arming" (Test-MfLe $w.arm_ms 3000) "capture start -> encoder ready: $($w.arm_ms) ms (limit 3000 ms)"
    if ($r.sampling -ne 'full') { Add-MfVerdict "$Id/gpu" 'N/A' "GPU counters are read only in the resource runs of CAP-28-G (this run: sampling '$($r.sampling)')" }
    elseif (-not $r.gpu_available) { Add-MfVerdict "$Id/gpu" 'BLOCKED' 'the GPU engine counter of the encoder was not available' }
    else { Add-MfCheck "$Id/gpu" ($r.gpu_videoencode_max_percent -gt 0) "video-encode engine of the encoder: max $($r.gpu_videoencode_max_percent) %" }
    Add-MfCheck "$Id/no-leftover" ($r.pipeline_processes_left_running -eq 0) "worker/encoder/window processes still running after the driver ended: $($r.pipeline_processes_left_running)"
    $ei = $t.encoder_input
    if ($ei) {
        Add-MfVerdict "$Id/encoder-input" 'N/A' "reported (in-process probe, no external sampler): stalls of the encoder input >= $($ei.stalls.threshold_ms) ms in the middle of the recording: $($ei.stalls.count) (longest $($ei.stalls.longest_ms) ms; start-up write $($ei.writes.startup_ms) ms) | evictions $($ei.evictions.total) (inside stalls $($ei.evictions.inside_stalls), outside $($ei.evictions.outside_stalls)) | write us median $($ei.writes.after_startup_us.median) p99 $($ei.writes.after_startup_us.p99) max $($ei.writes.after_startup_us.max) | consumer wait us median $($ei.consumer_wait_us.median) | slot lateness ms median $($ei.slot_lateness_ms.median) p99 $($ei.slot_lateness_ms.p99) max $($ei.slot_lateness_ms.max); slots later than one slot $($ei.slots_later_than_one_slot), than two $($ei.slots_later_than_two_slots) | copy us median $($ei.copy_us.median) p99 $($ei.copy_us.p99) (GPU wait median $($ei.copy_gpu_wait_us.median), memory copy median $($ei.copy_memory_us.median)) | CPU seconds over the recording: worker $($ei.probe.worker_cpu_s), encoder helper $($ei.probe.helper_cpu_s); probe samples $($ei.probe.worker_samples)/$($ei.probe.helper_samples), longest probe gap $($ei.probe.max_helper_gap_ms) ms"
    } else { Add-MfVerdict "$Id/encoder-input" 'N/A' 'not available (a driver without the encoder-input report)' }
    Add-MfVerdict "$Id/resources" 'N/A' "reported (sampling '$($r.sampling)'): CPU time worker $($r.cpu_seconds_cumulative.worker) s ($($r.worker_cpu_percent_of_one_core) % of one core), encoder $($r.cpu_seconds_cumulative.encoder) s ($($r.encoder_cpu_percent_of_one_core) %), pipeline $($r.pipeline_cpu_percent_of_one_core) %; test window (not pipeline) $($r.cpu_seconds_cumulative.window_NOT_PIPELINE) s | worker private peak $($r.peak.worker_priv_mib) MiB, steady median $($r.peak.worker_priv_steady_median_mib) MiB, working set $($r.peak.worker_ws_mib) MiB, handles $($r.peak.worker_handles), threads $($r.peak.worker_threads) | encoder private peak $($r.peak.encoder_priv_mib) MiB | GPU worker mean $(($r.gpu_worker_engines_mean_percent | ConvertTo-Json -Compress)) max $(($r.gpu_worker_engines_max_percent | ConvertTo-Json -Compress)); encoder mean $(($r.gpu_encoder_engines_mean_percent | ConvertTo-Json -Compress)); dedicated memory worker $($r.gpu_worker_dedicated_memory_peak_mib) MiB, encoder $($r.gpu_encoder_dedicated_memory_peak_mib) MiB | disk $($r.disk_written_mib) MiB ($($r.disk_write_mib_per_s_mean) MiB/s)"
}

function Invoke-MfRecord([string]$Id, [string]$Render, [int]$W, [int]$H, [int]$Fps, [int]$Hz, [int]$Seconds, [int]$Kbps, [string]$Exe = $driver, [string]$Sampling = 'off') {
    $d = Join-Path $work $Id
    Invoke-MfCap $Id (Get-MfDriverArgs $d (Join-Path $d 'trace') @('--w', "$W", '--h', "$H", '--fps', "$Fps", '--hz', "$Hz", '--render', $Render, '--seconds', "$Seconds", '--encoder', 'nvenc', '--kbps', "$Kbps")) $Exe $Sampling
}

$results = [ordered]@{}
$p1 = $Part -in 'all', '1'; $p2 = $Part -in 'all', '2'; $p3 = $Part -in 'all', '3'; $p4 = $Part -in 'all', '4'

# One PAIRED regression run (CAP-28-D): the new recorder and the "before" recorder in the same session; the order alternates with the repetition.
function Test-MfPair([string]$Name, [int]$W, [int]$H, [int]$Fps, [int]$Kb, [string]$Render, [int]$Rep) {
    $id = "cap28d-$Name-$Rep"
    if ($Rep % 2 -eq 1) {
        $before = Invoke-MfRecord "$id-before" $Render $W $H $Fps $Fps $ShortSeconds $Kb $driverBase
        $after = Invoke-MfRecord "$id-after" $Render $W $H $Fps $Fps $ShortSeconds $Kb $driver
    } else {
        $after = Invoke-MfRecord "$id-after" $Render $W $H $Fps $Fps $ShortSeconds $Kb $driver
        $before = Invoke-MfRecord "$id-before" $Render $W $H $Fps $Fps $ShortSeconds $Kb $driverBase
    }
    $mode = if ($Render -eq 'd3d') { 'full' } else { 'recorder' }
    Test-Mf28Run "CAP-28-D/$Name/$Rep/after" $after $Fps $ShortSeconds $W $H $mode
    Test-Mf28Run "CAP-28-D/$Name/$Rep/before" $before $Fps $ShortSeconds $W $H 'recorder' $false | Out-Null
    $bj = $before.json; $aj = $after.json
    if ($bj -and $bj.trace -and $aj -and $aj.trace -and $null -ne $aj.trace.loss.end_to_end_pct -and $null -ne $bj.trace.loss.end_to_end_pct -and $null -ne $aj.trace.loss.repeat_pct -and $null -ne $bj.trace.loss.repeat_pct) {
        $e = $aj.trace.loss.end_to_end_pct - $bj.trace.loss.end_to_end_pct; $rp = $aj.trace.loss.repeat_pct - $bj.trace.loss.repeat_pct
        Add-MfCheck "CAP-28-D/$Name/$Rep/paired" ($e -le 1.0 -and $rp -le 1.0) "end-to-end loss before $($bj.trace.loss.end_to_end_pct) % -> after $($aj.trace.loss.end_to_end_pct) % (difference $([math]::Round($e,2)) points, limit +1.0); repeats before $($bj.trace.loss.repeat_pct) % -> after $($aj.trace.loss.repeat_pct) % (difference $([math]::Round($rp,2)) points, limit +1.0); never delivered before $($bj.trace.loss.never_arrived_pct) % -> after $($aj.trace.loss.never_arrived_pct) %; recorder loss after delivery before $($bj.trace.loss.after_delivery_pct) % -> after $($aj.trace.loss.after_delivery_pct) %; first run: $(if ($Rep % 2 -eq 1) { 'before' } else { 'after' })"
        $st = { param($x) "source -> capture callback: never delivered $($x.trace.loss.never_arrived_pct) % | capture callback -> file: lost after delivery $($x.trace.loss.after_delivery_pct) % | source -> file: $($x.trace.loss.end_to_end_pct) % | arming $($x.worker.arm_ms) ms" }
        Add-MfVerdict "CAP-28-D/$Name/$Rep/stages" 'N/A' ("reported separately (not summed): before: " + (& $st $bj) + " || after: " + (& $st $aj))
    } else { Add-MfVerdict "CAP-28-D/$Name/$Rep/paired" 'FAIL' 'a result is missing' }
    $script:results["$id-before"] = $before; $script:results["$id-after"] = $after
}

if ($p1) {
# ---------------------------------------------------------------------------------- CAP-28-A / B (sampling off: nothing outside the recording)
$aRows = @()
foreach ($i in 1..$ShortRuns) {
    $r = Invoke-MfRecord "cap28a-$i" 'd3d' 1920 1080 60 60 $ShortSeconds 16000
    Test-Mf28Run "CAP-28-A/run$i" $r 60 $ShortSeconds 1920 1080 'full'
    $results["cap28a-$i"] = $r; if ($r.json -and $r.json.trace) { $aRows += $r.json.trace.loss.end_to_end_pct }
}
if ($aRows.Count) { Add-MfVerdict 'CAP-28-A/spread' 'N/A' "end-to-end loss per run (%): $($aRows -join ', '); min $(($aRows | Measure-Object -Minimum).Minimum), max $(($aRows | Measure-Object -Maximum).Maximum) (each run is judged alone)" }
foreach ($i in 1..$ShortRuns) {
    $r = Invoke-MfRecord "cap28b-$i" 'gdi' 1920 1080 60 60 $ShortSeconds 16000
    Test-Mf28Run "CAP-28-B/run$i" $r 60 $ShortSeconds 1920 1080 'recorder'
    $results["cap28b-$i"] = $r
}
# ---------------------------------------------------------------------------------- CAP-28-G resource pair ('full' sampler of cap-g3, both runs; the new run is also judged as an A run)
$ra = Invoke-MfRecord 'cap28g-after' 'd3d' 1920 1080 60 60 $ShortSeconds 16000 $driver 'full'
$rb = Invoke-MfRecord 'cap28g-before' 'd3d' 1920 1080 60 60 $ShortSeconds 16000 $driverBase 'full'
Test-Mf28Run 'CAP-28-G/after' $ra 60 $ShortSeconds 1920 1080 'full'
Test-Mf28Run 'CAP-28-G/before' $rb 60 $ShortSeconds 1920 1080 'full' $false
$results['cap28g-after'] = $ra; $results['cap28g-before'] = $rb
if ($ra -and $rb -and $null -ne $ra.pipeline_cpu_percent_of_one_core -and $null -ne $rb.pipeline_cpu_percent_of_one_core) {
    Add-MfCheck 'CAP-28-G/cpu' ($ra.pipeline_cpu_percent_of_one_core -le $rb.pipeline_cpu_percent_of_one_core + 5.0) "pipeline CPU (worker + encoder, percent of one core over the recording, 'full' sampler): before $($rb.pipeline_cpu_percent_of_one_core) % -> after $($ra.pipeline_cpu_percent_of_one_core) % (limit: before + 5 points); worker private steady median before $($rb.peak.worker_priv_steady_median_mib) MiB -> after $($ra.peak.worker_priv_steady_median_mib) MiB; worker peak working set before $($rb.peak.worker_ws_mib) -> after $($ra.peak.worker_ws_mib) MiB; copy cost mean before $([math]::Round($rb.json.worker.feed_copy_us_sum / [math]::Max(1, $rb.json.worker.feed_copies))) us -> after $([math]::Round($ra.json.worker.feed_copy_us_sum / [math]::Max(1, $ra.json.worker.feed_copies))) us; GPU encoder mean before $(($rb.gpu_encoder_engines_mean_percent | ConvertTo-Json -Compress)) -> after $(($ra.gpu_encoder_engines_mean_percent | ConvertTo-Json -Compress))"
} else { Add-MfVerdict 'CAP-28-G/cpu' 'BLOCKED' 'a CPU value is missing' }
# ---------------------------------------------------------------------------------- CAP-28-D paired regression (720p30, 1080p30)
Test-MfPair '720p30' 1280 720 30 8000 'gdi' 1
Test-MfPair '1080p30' 1920 1080 30 12000 'gdi' 1
}
if ($p2) {
# ---------------------------------------------------------------------------------- CAP-28-D paired regression 720p60 (GDI x6, D3D x1; r3)
foreach ($rep in 1..6) { Test-MfPair '720p60' 1280 720 60 12000 'gdi' $rep }
Test-MfPair '720p60-d3d' 1280 720 60 12000 'd3d' 1
# ---------------------------------------------------------------------------------- CAP-28-H controlled back-pressure (stand-in for the encoder helper)
function Invoke-MfStallRun([string]$Id, [string]$Schedule, [int]$Seconds, [int]$Kbps) {
    $slow = Join-Path $bin 'mf-slowpipe.exe'
    if (-not (Test-Path -LiteralPath $slow)) { throw "missing mf-slowpipe.exe in $bin" }
    $d = Join-Path $work $Id
    $a = @('record', '--ffmpeg', "`"$slow`"", '--ffprobe', "`"$ffprobe`"", '--out', "`"$(Join-Path $d 'rec')`"", '--trace-dir', "`"$(Join-Path $d 'trace')`"", '--w', '1280', '--h', '720', '--fps', '60', '--hz', '60', '--render', 'd3d', '--seconds', "$Seconds", '--encoder', 'nvenc', '--kbps', "$Kbps")
    $env:MF_SLOWPIPE_REAL = $ffmpeg; $env:MF_SLOWPIPE_SCHEDULE = $Schedule
    try { Invoke-MfCap $Id $a $driver 'off' } finally { Remove-Item Env:MF_SLOWPIPE_REAL, Env:MF_SLOWPIPE_SCHEDULE -ErrorAction SilentlyContinue }
}
$h1 = Invoke-MfStallRun 'cap28h1-stalls' '300:300,900:1900,1500:5000' 45 12000
$results['cap28h1'] = $h1
$j = $h1.json
if ($j -and $j.worker -and $j.file -and $j.trace -and $j.trace.encoder_input) {
    $w = $j.worker; $f = $j.file; $t = $j.trace; $ei = $t.encoder_input; $exp = 60 * 45
    Add-MfCheck 'CAP-28-H1/outcome' ($h1.exit -eq 0 -and $w.finalized -and $w.complete -and $w.stop_reason -eq 'UserRequest' -and $w.frames_written -eq $exp -and $w.frames_planned -eq $exp -and $f.frames -eq $exp -and $f.unreadable_pictures -eq 0 -and $f.backwards -eq 0) "exit $($h1.exit), finalized=$($w.finalized), complete=$($w.complete), stop=$($w.stop_reason), written $($w.frames_written), planned $($w.frames_planned), in the file $($f.frames) (expected $exp), foreign $($f.unreadable_pictures), backwards $($f.backwards)"
    Add-MfCheck 'CAP-28-H1/accounting' ((($w.frames_written - $w.frames_duplicated) -eq ($w.frames_offered - $w.frames_dropped_in_queue)) -and ($ei.evictions.total -eq $w.frames_dropped_in_queue) -and ($t.fates.lost_in_queue -eq $w.frames_dropped_in_queue) -and ($t.fates.other -eq 0) -and ($t.fates.written_not_in_file -eq 0) -and ($t.worker_events.trace_overflow -eq 0)) "written - repeated = $($w.frames_written - $w.frames_duplicated) vs offered - dropped = $($w.frames_offered - $w.frames_dropped_in_queue); evictions in the trace $($ei.evictions.total) = dropped in the queue $($w.frames_dropped_in_queue) = pictures lost in the queue $($t.fates.lost_in_queue); unexplained $($t.fates.other); written but not in the file $($t.fates.written_not_in_file); trace overflow $($t.worker_events.trace_overflow)"
    Add-MfCheck 'CAP-28-H1/stalls-seen' ($ei.stalls.count -ge 3 -and $ei.stalls.longest_ms -ge 4900 -and $ei.stalls.longest_ms -le 5600) "stalls >= $($ei.stalls.threshold_ms) ms at the encoder input in the middle of the recording: $($ei.stalls.count) (at least the 3 scheduled: 0.3 s, 1.9 s, 5 s), longest $($ei.stalls.longest_ms) ms"
    $pred = 0.0; foreach ($sp in @(@(0.3), @(1.9), @(5.0))) { $pred += [math]::Max(0.0, 60.0 * $sp[0] - ($w.queue_high_water + 1)) }
    Add-MfCheck 'CAP-28-H1/evictions-explained' (($ei.evictions.outside_stalls -eq 0) -and ($ei.evictions.inside_stalls -ge 0.8 * $pred) -and (Test-MfLe $w.queue_high_water 8)) "evictions inside stalls (or within 1.5 s after them) $($ei.evictions.inside_stalls), outside any stall $($ei.evictions.outside_stalls) (must be 0); prediction sum(60 fps * stall - capacity - 1) = $([math]::Round($pred)) (limit: at least 80 % inside); queue high water $($w.queue_high_water) (capacity 8)"
    Add-MfCheck 'CAP-28-H1/no-leftover' ($h1.pipeline_processes_left_running -eq 0) "processes of the pipeline still running afterwards: $($h1.pipeline_processes_left_running)"
} else { Add-MfVerdict 'CAP-28-H1/outcome' 'FAIL' "no complete result (driver exit $($h1.exit))" }
$h2 = Invoke-MfStallRun 'cap28h2-stop-in-stall' '900:12000' 20 12000
$results['cap28h2'] = $h2
$j = $h2.json
if ($j -and $j.worker -and $j.file) {
    $w = $j.worker; $f = $j.file
    Add-MfCheck 'CAP-28-H2/outcome' ($h2.exit -eq 0 -and $w.finalized -and $w.complete -and $w.stop_reason -eq 'UserRequest' -and $w.frames_written -eq 1200 -and $w.frames_planned -eq 1200 -and $f.frames -eq 1200 -and $f.unreadable_pictures -eq 0 -and $h2.wall_s -le 47 -and $h2.pipeline_processes_left_running -eq 0) "stop inside a 12 s stall: exit $($h2.exit), finalized=$($w.finalized), complete=$($w.complete), stop=$($w.stop_reason), written $($w.frames_written)/1200, in the file $($f.frames), wall $($h2.wall_s) s (limit 47 s), leftover $($h2.pipeline_processes_left_running); dropped in the queue $($w.frames_dropped_in_queue) (all counted)"
} else { Add-MfVerdict 'CAP-28-H2/outcome' 'FAIL' "no complete result (driver exit $($h2.exit))" }
$h3 = Invoke-MfStallRun 'cap28h3-permanent-stall' '600:40000' 20 12000
$results['cap28h3'] = $h3
$j = $h3.json
if ($j -and $j.worker) {
    $w = $j.worker
    Add-MfCheck 'CAP-28-H3/outcome' (($w.stop_reason -eq 'Fault') -and ("$($w.fault)" -like '*stopped consuming frames*') -and (-not $w.complete) -and ($h3.wall_s -le 45) -and ($h3.pipeline_processes_left_running -eq 0)) "permanent stall: stop=$($w.stop_reason), complete=$($w.complete), fault='$($w.fault)', wall $($h3.wall_s) s (limit 45 s), leftover $($h3.pipeline_processes_left_running); written $($w.frames_written) of $($w.frames_planned) planned, dropped in the queue $($w.frames_dropped_in_queue)"
} else { Add-MfVerdict 'CAP-28-H3/outcome' 'FAIL' "no worker result (driver exit $($h3.exit))" }
}
if ($p3) {
# ---------------------------------------------------------------------------------- CAP-28-E start/stop series
$dc = Join-Path $work 'cycles'
$rc = Invoke-MfCap 'cycles' @('cycles', '--ffmpeg', "`"$ffmpeg`"", '--ffprobe', "`"$ffprobe`"", '--out', "`"$dc`"", '--w', '1920', '--h', '1080', '--fps', '60', '--seconds', '3', '--cycles', "$Cycles", '--encoder', 'nvenc') $driver 'light'
$jc = $rc.json
if ($jc -and $jc.rows) {
    $good = @($jc.rows | Where-Object { $_.exit -eq 0 -and $_.worker.complete -and $_.file.frames -eq 180 -and $_.file.unreadable_pictures -eq 0 -and $_.file.backwards -eq 0 }).Count
    Add-MfCheck 'CAP-28-E/cycles' ($jc.ok -eq $Cycles -and $good -eq $Cycles) "$good of $Cycles sessions complete, 180 frames, no foreign and no backwards pictures (driver counted $($jc.ok))"
    $lostPer = @($jc.rows | ForEach-Object { if ($_.file.span_ids -gt 0) { [math]::Round(100.0 * [math]::Max(0, $_.file.span_ids - $_.file.distinct_after_slot0) / $_.file.span_ids, 2) } })
    Add-MfVerdict 'CAP-28-E/coverage' 'N/A' "window pictures absent from the file per session (%, GDI source, reported): $($lostPer -join ', ')"
} else { Add-MfVerdict 'CAP-28-E/cycles' 'FAIL' 'no result' }
$ds = @($rc.series | Where-Object { $_.role -eq 'driver' })
$base = $ds | Where-Object { $_.t -ge 10 } | Select-Object -First 1; $end = $ds | Select-Object -Last 1
if ($base -and $end) {
    Add-MfCheck 'CAP-28-E/supervisor-handles' ($end.handles -le $base.handles + 5) "supervisor handles $($base.handles) -> $($end.handles) over $Cycles sessions"
    $g = [math]::Round(($end.priv - $base.priv) / 1MB, 2)
    Add-MfCheck 'CAP-28-E/supervisor-memory' ($g -le 10.0) "supervisor private bytes growth after the baseline: $g MiB"
} else { Add-MfVerdict 'CAP-28-E/supervisor-handles' 'FAIL' 'no baseline sample (the run was shorter than 10 s)' }
Add-MfCheck 'CAP-28-E/no-leftover' ($rc.pipeline_processes_left_running -eq 0) "processes of the pipeline still running after $Cycles sessions: $($rc.pipeline_processes_left_running)"
$results['cycles'] = $rc
# ---------------------------------------------------------------------------------- CAP-28-F source safety
$refKinds = @('other-hwnd', 'other-process', 'bad-created', 'zero-created', 'short-nonce', 'dead-pid', 'duplicate-nonce', 'foreign-class', 'decoy-title')
$refOk = 0; $refRows = @()
foreach ($k in $refKinds) {
    $do = Join-Path $work "refuse-$k"
    $o = & $driver refuse --kind $k --ffmpeg $ffmpeg --out $do 2>&1
    $l = @($o | Where-Object { "$_" -like '{*' } | Select-Object -Last 1)
    $row = if ($l.Count) { $l[0] | ConvertFrom-Json } else { $null }
    $good = [bool]($row -and $row.ok -eq $true -and $row.reason_ok -eq $true)
    if ($good) { $refOk++ }
    $refRows += [pscustomobject]@{ kind = $k; ok = $good; reason = $row.refused }
}
Add-MfCheck 'CAP-28-F/refusals' ($refOk -eq $refKinds.Count) "$refOk of $($refKinds.Count) tampered targets refused for the expected reason with nothing created: $(($refRows | ForEach-Object { "$($_.kind)=$($_.ok)" }) -join ', ')"
$results['refusals'] = $refRows
$d3 = Join-Path $work 'occlusion'
$r3 = Invoke-MfCap 'occlusion' (Get-MfDriverArgs $d3 (Join-Path $d3 'trace') @('--w', '1280', '--h', '720', '--fps', '30', '--seconds', '10', '--encoder', 'nvenc', '--decoy'))
$j3 = $r3.json
if ($j3 -and $j3.file -and $j3.worker) {
    Add-MfCheck 'CAP-28-F/occlusion' ($j3.decoy_above_main -eq $true -and $j3.worker.complete -and $j3.file.frames -eq 300 -and $j3.file.unreadable_pictures -eq 0 -and $j3.file.ids_beyond_window -eq 0 -and $r3.pipeline_processes_left_running -eq 0) "decoy window above the recorded one: $($j3.decoy_above_main); complete=$($j3.worker.complete); frames $($j3.file.frames); foreign pictures $($j3.file.unreadable_pictures)"
} else { Add-MfVerdict 'CAP-28-F/occlusion' 'FAIL' 'no result' }
$results['occlusion'] = $r3
function Test-MfScenario([string]$Id, [string[]]$More, [scriptblock]$Judge) {
    $d = Join-Path $work $Id
    $r = Invoke-MfCap $Id (Get-MfDriverArgs $d (Join-Path $d 'trace') (@('--w', '1280', '--h', '720', '--fps', '30', '--encoder', 'nvenc') + $More))
    $j = $r.json
    if (-not $j -or -not $j.worker) { Add-MfVerdict "CAP-28-F/$Id" 'FAIL' "no worker result (driver exit $($r.exit))"; $script:results[$Id] = $r; return }
    $ok = & $Judge $r $j $j.worker $j.file
    Add-MfCheck "CAP-28-F/$Id" ([bool]$ok.ok) $ok.detail
    Add-MfCheck "CAP-28-F/$Id/no-leftover" ($r.pipeline_processes_left_running -eq 0) "processes of the pipeline still running afterwards: $($r.pipeline_processes_left_running)"
    $script:results[$Id] = $r
}
Test-MfScenario 'close' @('--seconds', '10', '--grace-ms', '2000', '--window-script', '3000:close') {
    param($r, $j, $w, $f)
    $ok = $w.stop_reason -eq 'SourceGone' -and $w.losses -eq 1 -and $w.resumes -eq 0 -and $w.frames_duplicated -eq 0 -and $f.frames -eq $w.frames_written -and $f.unreadable_pictures -eq 0 -and $f.backwards -eq 0 -and $f.ids_beyond_window -eq 0 -and $w.finalized
    @{ ok = $ok; detail = "stop=$($w.stop_reason) losses=$($w.losses) resumes=$($w.resumes) repeated=$($w.frames_duplicated) file $($f.frames) frames $($f.duration_s) s (clean prefix; no fallback to the desktop), foreign $($f.unreadable_pictures), backwards $($f.backwards)" }
}
Test-MfScenario 'stop' @('--seconds', '20', '--stop-after-ms', '4000') {
    param($r, $j, $w, $f)
    $ok = $r.exit -eq 0 -and $w.complete -and $w.stop_reason -eq 'UserRequest' -and $w.frames_written -eq $w.frames_planned -and $f.frames -eq $w.frames_written -and $f.unreadable_pictures -eq 0
    @{ ok = $ok; detail = "complete=$($w.complete) stop=$($w.stop_reason) written $($w.frames_written) planned $($w.frames_planned) file $($f.frames) frames $($f.duration_s) s" }
}
Test-MfScenario 'early-stop' @('--seconds', '20', '--stop-after-ms', '300') {
    param($r, $j, $w, $f)
    # a stop 300 ms after the start: the session may end before the clock ran; the result must be consistent, never "complete" without frames
    $consistent = if ($w.complete) { ($w.frames_written -gt 0) -and ($w.frames_written -eq $w.frames_planned) -and ($f -and $f.frames -eq $w.frames_written) -and ($f.unreadable_pictures -eq 0) } else { $true }
    @{ ok = [bool]$consistent; detail = "complete=$($w.complete) degenerate=$($w.degenerate) stop=$($w.stop_reason) written $($w.frames_written) planned $($w.frames_planned) file frames $($f.frames) fault=$($w.fault) arming $($w.arm_ms) ms" }
}
}
if ($p4) {
# ---------------------------------------------------------------------------------- CAP-28-I (r3, L-220): local changes of the picture, judged on the decoded file
function Test-Mf28Local([string]$Id, $r, [int]$Fps, [int]$Seconds, [int]$ExpW, [int]$ExpH) {
    $j = $r.json
    if (-not $j -or -not $j.worker -or -not $j.file) { Add-MfVerdict "$Id/result" 'FAIL' "the driver produced no complete result (exit $($r.exit))"; return }
    $w = $j.worker; $f = $j.file; $exp = $Fps * $Seconds
    Add-MfCheck "$Id/exit" ($r.exit -eq 0 -and $j.worker_exit -eq 0 -and $w.finalized -and $w.complete -and $w.stop_reason -eq 'UserRequest') "driver $($r.exit), worker $($j.worker_exit), finalized=$($w.finalized), complete=$($w.complete), stop=$($w.stop_reason), fault=$($w.fault)"
    Add-MfCheck "$Id/frames" ($w.frames_written -eq $exp -and $w.frames_planned -eq $exp -and $f.frames -eq $exp) "written $($w.frames_written), planned $($w.frames_planned), in the file $($f.frames), expected $exp"
    Add-MfCheck "$Id/file" ($f.codec -eq 'h264' -and $f.width -eq $ExpW -and $f.height -eq $ExpH -and (Test-MfLe $f.pts_max_deviation_ms 1.0) -and [math]::Abs($f.duration_s - $Seconds) -le 0.05) "codec $($f.codec), $($f.width)x$($f.height), pts spacing deviation max $($f.pts_max_deviation_ms) ms, duration $($f.duration_s) s"
    $mp = $f.media_core_probe
    Add-MfCheck "$Id/media-core" ($mp.ok -and $mp.state -eq 'Complete' -and $mp.codec -eq 'h264' -and $mp.w -eq $ExpW -and $mp.h -eq $ExpH -and [math]::Abs($mp.duration_ms - $Seconds * 1000) -le 50) "metadata probe of MomentForge: ok=$($mp.ok) state=$($mp.state) $($mp.codec) $($mp.w)x$($mp.h) $($mp.duration_ms) ms"
    Add-MfCheck "$Id/content" ($f.unreadable_pictures -eq 0 -and $f.backwards -eq 0) "unreadable pictures (the local numbers could not be read back after lossy coding) $($f.unreadable_pictures), backwards $($f.backwards)"
    Add-MfCheck "$Id/accounting" (($w.frames_written - $w.frames_duplicated) -eq ($w.frames_offered - $w.frames_dropped_in_queue)) "written $($w.frames_written) - repeated $($w.frames_duplicated) = offered $($w.frames_offered) - dropped in the queue $($w.frames_dropped_in_queue)"
    $sum = $w.frames_offered + $w.frames_superseded + $w.frames_identical_merged + $w.warmup_discarded + $w.frames_pending_at_end + $w.frames_refused
    $srcSide = $w.feed_dropped_at_source + $w.feed_wrong_size + $w.feed_discarded_while_lost
    $inflight = $w.feed_delivered - $sum - $srcSide
    Add-MfCheck "$Id/delivery-identity" ($inflight -ge 0 -and $inflight -le 7) "delivered by the capture callback $($w.feed_delivered) = recorder side $sum + source side $srcSide + in flight $inflight (0..7)"
    $span = [double]$f.span_ids; $absent = $span - [double]$f.distinct_after_slot0
    $absentPct = if ($span -gt 0) { [math]::Round(100 * $absent / $span, 3) } else { $null }
    $repPct = if ($f.frames -gt 0) { [math]::Round(100 * [double]$f.repeated_pictures / [double]$f.frames, 3) } else { $null }
    Add-MfCheck "$Id/not-frozen" ($null -ne $f.distinct_ids -and $f.distinct_ids -ge (0.5 * $exp)) "different pictures in the file: $($f.distinct_ids) of $exp output frames (the old behaviour recorded 2)"
    Add-MfCheck "$Id/absent-pictures" (Test-MfLe $absentPct 0.5) "pictures of the covered span ($($f.span_ids) numbers) absent from the file: $absent ($absentPct %, limit 0.5 %)"
    Add-MfCheck "$Id/repeats" (Test-MfLe $repPct 0.5) "repeated outputs $($f.repeated_pictures) ($repPct %, limit 0.5 %)"
    Add-MfCheck "$Id/longest-runs" ((Test-MfLe $f.file_longest_repeat_run 2) -and (Test-MfLe $f.file_longest_missing_run 2)) "longest run of repeated outputs $($f.file_longest_repeat_run), of skipped picture numbers $($f.file_longest_missing_run) (limit 2)"
    Add-MfCheck "$Id/arming" (Test-MfLe $w.arm_ms 3000) "capture start -> encoder ready: $($w.arm_ms) ms (limit 3000 ms)"
    Add-MfCheck "$Id/exact-comparison-used" ($w.dedup_compares -gt 0 -and $w.dedup_collisions -gt 0) "exact comparisons $($w.dedup_compares), collisions of the sparse fingerprint (different pictures it cannot tell apart) $($w.dedup_collisions): the case the old method discarded"
    Add-MfVerdict "$Id/cost" 'N/A' "reported: comparisons $($w.dedup_compares) took $([math]::Round($w.dedup_compare_us_sum / 1000)) ms wall (max $($w.dedup_compare_us_max) us), $($w.dedup_retain_copies) copies of the taken picture $([math]::Round($w.dedup_retain_us_sum / 1000)) ms (max $($w.dedup_retain_us_max) us), retained buffer $($w.dedup_retained_bytes) bytes; merged repeats $($w.frames_identical_merged); thinned $($w.frames_superseded)"
    Add-MfCheck "$Id/no-leftover" ($r.pipeline_processes_left_running -eq 0) "worker/encoder/window processes still running after the driver ended: $($r.pipeline_processes_left_running)"
}
foreach ($i in 1..$ShortRuns) {
    $id = "cap28i-$i"; $d = Join-Path $work $id
    $r = Invoke-MfCap $id @('record', '--ffmpeg', "`"$ffmpeg`"", '--ffprobe', "`"$ffprobe`"", '--out', "`"$d`"", '--w', '1920', '--h', '1080', '--fps', '60', '--hz', '60', '--render', 'd3d', '--pattern', 'local', '--seconds', "$ShortSeconds", '--encoder', 'nvenc', '--kbps', '16000') $driver 'off'
    Test-Mf28Local "CAP-28-I/run$i" $r 60 $ShortSeconds 1920 1080
    $results[$id] = $r
}
}
if ($p3) {
# ---------------------------------------------------------------------------------- CAP-28-C the long run (last: it takes the longest)
$r4 = Invoke-MfRecord 'cap28c-long' 'd3d' 1920 1080 60 60 $LongSeconds 16000 $driver 'light'
Test-Mf28Run 'CAP-28-C/long' $r4 60 $LongSeconds 1920 1080 'full'
$steadyW = @($r4.series | Where-Object { $_.role -eq 'worker' -and $_.t -le ($r4.wall_s - 10) }); $steadyE = @($r4.series | Where-Object { $_.role -eq 'encoder' -and $_.t -le ($r4.wall_s - 10) })
$sw1 = Get-MfSlopeMiBPerMin $steadyW 'priv' 30; $se1 = Get-MfSlopeMiBPerMin $steadyE 'priv' 30
if ($null -ne $sw1) { Add-MfCheck 'CAP-28-C/worker-memory-slope' ($sw1 -le 2.0) "$sw1 MiB/min after 30 s (limit 2.0)" } else { Add-MfVerdict 'CAP-28-C/worker-memory-slope' 'FAIL' 'too few samples' }
if ($null -ne $se1) { Add-MfCheck 'CAP-28-C/encoder-memory-slope' ($se1 -le 5.0) "$se1 MiB/min after 30 s (limit 5.0)" } else { Add-MfVerdict 'CAP-28-C/encoder-memory-slope' 'FAIL' 'too few samples' }
$wb = @($r4.series | Where-Object { $_.role -eq 'worker' -and $_.t -ge 10 }) | Select-Object -First 1; $we = @($steadyW) | Select-Object -Last 1
if ($wb -and $we) { Add-MfCheck 'CAP-28-C/worker-handles' ($we.handles -le $wb.handles + 5) "worker handles $($wb.handles) (at 10 s) -> $($we.handles) (10 s before the end) over $LongSeconds s" } else { Add-MfVerdict 'CAP-28-C/worker-handles' 'FAIL' 'no baseline sample' }
if ($r4.json -and $r4.json.worker) { Add-MfCheck 'CAP-28-C/queue-bounded' (Test-MfLe $r4.json.worker.queue_high_water 4) "queue high water $($r4.json.worker.queue_high_water) (capacity 4)" }
$results['long'] = $r4

}
$hashes = Get-ChildItem -LiteralPath $ff.DirectoryName -File | Sort-Object Name | ForEach-Object { "$($_.Name):$((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.Substring(0,16))" }
$doc = [ordered]@{
    task = 'task028'; generation = $Generation; created = (Get-Date).ToString('s'); cores = [Environment]::ProcessorCount
    binaries_sha256 = [ordered]@{ driver = (Get-FileHash -LiteralPath $driver -Algorithm SHA256).Hash; worker = (Get-FileHash -LiteralPath (Join-Path $bin 'mf-rec-worker.exe') -Algorithm SHA256).Hash; window = (Get-FileHash -LiteralPath (Join-Path $bin 'mf-capwin.exe') -Algorithm SHA256).Hash }
    baseline_binaries_sha256 = [ordered]@{ driver = (Get-FileHash -LiteralPath $driverBase -Algorithm SHA256).Hash; worker = (Get-FileHash -LiteralPath (Join-Path $binBase 'mf-rec-worker.exe') -Algorithm SHA256).Hash; window = (Get-FileHash -LiteralPath (Join-Path $binBase 'mf-capwin.exe') -Algorithm SHA256).Hash }
    ffmpeg_dir_files_sha256_prefix = $hashes
    parameters = [ordered]@{ round = 3; sampling_policy = 'off for loss/latency runs; light for C and E; full for the G pair; no trace for CAP-28-I'; gdi_720p60_pairs = 6; part = $Part; short_seconds = $ShortSeconds; long_seconds = $LongSeconds; short_runs = $ShortRuns; cycles = $Cycles }
    verdicts = $verdicts
    pass = @($verdicts | Where-Object status -eq 'PASS').Count; fail = @($verdicts | Where-Object status -eq 'FAIL').Count; blocked = @($verdicts | Where-Object status -eq 'BLOCKED').Count; not_applicable_reported_only = @($verdicts | Where-Object status -eq 'N/A').Count
    results = $results
}
$doc | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath $Out -Encoding utf8
$verdicts | Format-Table id, status, detail -AutoSize -Wrap | Out-String -Width 240
"PASS=$($doc.pass) FAIL=$($doc.fail) BLOCKED=$($doc.blocked) N/A(reported only)=$($doc.not_applicable_reported_only)  result: $Out"
if ($doc.fail -gt 0) { exit 1 }
if ($doc.blocked -gt 0) { exit 2 }
