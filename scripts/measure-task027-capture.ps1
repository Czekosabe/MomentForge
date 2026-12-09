#requires -Version 7.0
<#
.SYNOPSIS
  Measurements and checks of the REAL window capture of Phase 06-B (Task 027): our own animated test window (mf-capwin) -> Windows.Graphics.Capture
  (CreateForWindow) -> recording core -> NVENC through the pinned FFmpeg helper -> MP4, verified by decoding the file again. Run it from a FROZEN binary
  directory (scripts/freeze-measurement.ps1, generation cap-gN). Only the window of OUR test process is ever captured.

.DESCRIPTION
  Criteria - registered here BEFORE the official run. The thresholds were calibrated on DEVELOPMENT runs (perf-results/task027/dev, not official) and are NOT
  relaxed after an official result is seen. A criterion that cannot be evaluated is BLOCKED, never PASS.

  REC-WGC-01  720p30, window 30 Hz, -ShortSeconds s: driver exit 0; worker exit 0; finalized and complete; stop reason UserRequest; frames written == planned ==
              fps * seconds; file decoded again by FFmpeg: codec h264, 1280x720, frame count, presentation-time spacing within 1 ms of 1/fps, duration within 50 ms,
              the existing metadata probe of MomentForge (media-core) opens it (state Complete); EVERY picture carries the frame number of the test window
              (0 unreadable pictures: nothing foreign), 0 pictures backwards, 0 numbers beyond what the window painted; accounting written - duplicated ==
              offered - dropped; the recording covers its span: ids the window painted inside the span but absent from the file <= 2 %; repeated pictures <= 2 %;
              arming time (capture start -> encoder ready) <= 3000 ms; video-encode engine of the encoder > 0 at least once (BLOCKED if the counter is unavailable).
  REC-WGC-02  1080p30, window 30 Hz, -ShortSeconds s: as REC-WGC-01 with lost ids <= 5 % and repeated pictures <= 5 %.
  REC-WGC-02b 720p60, window 60 Hz: as REC-WGC-01 with lost ids <= 5 % and repeated pictures <= 5 %.
  REC-WGC-02c 1080p60, window 60 Hz: an EXPLORATION of the load limit, judged only on what is not rate-dependent: exit, finalized, frame count, file facts, 0 foreign
              pictures, 0 backwards, accounting, arming, hardware encoder evidence, no leftover processes. The share of window pictures that reach the file is REPORTED, not
              judged: in development it varied from 0.2 % to 30 % between identical runs (before the picture-time stamps: 1.2/8.7/30/28 %; after them: 0.5/0.2/17.6/12/0.7 %; after them and a 1 ms timer request in the worker: 0.5/1.3/9.5/1.8/3.2/12.5 %; after the phase of the slot boundaries was taken from the LARGEST GAP between the arrivals of the first 8 pictures
              instead of from ONE arrival: 11.7/0.3/1.7/1.2/2.8/0.2 %)
              while the slower or smaller formats stayed at or below 5 % (see the calibration note). The loss was not separated from picture drops of the display
              compositor and a source that runs at exactly the output rate has no phase margin, so NO claim of 1080p60 fidelity is made.
  (Calibration note: the limits above come from development runs - 720p30: 0, 0.25, 0, 0 % (older builds) and, with the final alignment, 0 % in 8 runs of 20 s (the build before it
   lost 0 % in 4 runs and 19 % in 2: an alignment to a compositor duplicate); 1080p30: 0, 0, 0, 5.0 (an older build, sampler running), 0, 0, 1.7 % and 0 % in 3 final runs; 720p60: 0.5-0.8 % (old build),
   0.2-0.5 % (stamped build), 0-0.2 % (final) - and were registered here before any official run.
   The first evaluator versions had a name collision that made the coverage limits vacuous; found in a development run and fixed before the official run.)
  REC-WGC-03  content and isolation: (a) every scenario file has 0 unreadable pictures; (b) with a second window of ours (different picture, no frame number) placed
              ON TOP of the recorded one (anti-vacuity: checked to be above it) the file has 0 unreadable pictures and the full frame count; (c) negative control: a
              file made of foreign pictures (FFmpeg test pattern) is flagged by the same evaluator (unreadable > 0).
  REC-WGC-04  loss, stop, errors, recovery (720p30, 10 s windows): window closed -> SourceGone, a clean prefix, nothing repeated or invented after the loss; minimised
              and restored inside the grace period -> resumed, full length, 20..60 repeated pictures; minimised longer than the grace period -> SourceGone; resized
              and back inside the grace period -> resumed, the file keeps 1280x720, wrong-size pictures counted, 0 unreadable; orderly STOP -> complete, frames ==
              planned; worker killed hard -> the encoder helper is gone <= 10 s, the .part is recoverable, the recovered file has 0 unreadable and 0 backwards
              pictures; the encoder helper stopped from outside while recording (provenance: ffmpeg.exe whose parent is the worker of that run) -> no hang, the worker
              ends with an explicit fault, no leftover process, what was written is on disk; an unknown encoder name, a missing encoder program and an output location
              that cannot be created -> an explicit refusal/error with its specific message (the worker error text is compared: "unknown encoder", "cannot start
              helper", "I/O error"), no final file, no leftover process, NO fallback to another encoder. (An AMD-encoder scenario was NOT built: the machine also has an
              AMD integrated GPU and its encoder started in development, so it is not a failure case; no AMD/Intel support is claimed.)
  REC-WGC-05  resources: -Cycles sessions of 2 s (one worker process per session, one supervisor): every cycle finalized with 0 unreadable and 0 backwards pictures
              and 60 frames; supervisor handles end <= baseline + 5, private bytes growth after the baseline <= 10 MiB (baseline = first sample at or after 10 s);
              no process of the pipeline left running; -LongSeconds s (720p30): functional criteria as REC-WGC-01 (lost ids <= 2 %) plus worker private-bytes
              slope <= 2 MiB/min and encoder slope <= 5 MiB/min on the steady part (from 30 s until 10 s before the end), worker handles end <= baseline + 5.
  REC-WGC-06  security: nine tampered targets (another window's handle, another process, wrong creation time, zero creation time, short nonce, a dead process id,
              two windows with the same nonce, a window of another class with the exact title, a decoy window that carries the nonce in another title) are all REFUSED
              (worker exit 3) WITH THE EXPECTED REASON (the refusal text is compared with the rule under test) and create nothing; the static source rule (cargo test -p capture-win --test
              source_rule) is part of the quality gate, not of this script.
  Reported without a threshold: CPU of the worker, of the encoder and of the whole pipeline (percent of one core, mean over the run); the test window and the
  driver are reported SEPARATELY (the window GENERATES the pictures, which a real application does by itself); private bytes, working set, handles, threads;
  GPU engines and dedicated memory of the worker and of the encoder; GPU -> CPU copies (one per delivered picture) and their cost; pictures at every stage
  (painted by the window, delivered by the capture, coalesced, dropped at the source, accepted by the queue, superseded in a slot, written, repeated);
  queue high water; disk volume written. Not measured: the effect on the frame rate of a game, audio, HDR/1440p/4K, other GPU vendors, glass-to-file latency.
  Status per criterion: PASS / FAIL / BLOCKED. The JSON result is never overwritten.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Generation,
    [Parameter(Mandatory)][string]$Out,
    [int]$ShortSeconds = 30,
    [int]$LongSeconds = 300,
    [int]$Cycles = 25,
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$driver = Join-Path $bin 'mf-cap-run.exe'
$synth = Join-Path $bin 'mf-rec-synth.exe'
foreach ($need in @($driver, $synth, (Join-Path $bin 'mf-rec-worker.exe'), (Join-Path $bin 'mf-capwin.exe'))) { if (-not (Test-Path -LiteralPath $need)) { throw "missing $need" } }
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task027/out/$Generation-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$verdicts = New-Object System.Collections.Generic.List[object]
function Add-MfVerdict([string]$Id, [string]$Status, [string]$Detail) { $verdicts.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }) }
function Add-MfCheck([string]$Id, [bool]$Ok, [string]$Detail) { Add-MfVerdict $Id $(if ($Ok) { 'PASS' } else { 'FAIL' }) $Detail }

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

# GPU engines (peak per engine type) and dedicated GPU memory of ONE process, from the Windows performance counters.
function Get-MfGpuOf([int]$ProcessId, [hashtable]$Engines, [ref]$MemPeak, [ref]$EncodePeak) {
    try {
        $ce = Get-Counter -Counter "\GPU Engine(pid_$($ProcessId)_*)\Utilization Percentage" -ErrorAction Stop
        $perType = @{}
        foreach ($cs in $ce.CounterSamples) { if ($cs.InstanceName -match 'engtype_(\w+)') { $perType[$Matches[1]] = [double]$perType[$Matches[1]] + $cs.CookedValue } }
        foreach ($k in $perType.Keys) { $Engines[$k] = [math]::Max([double]$Engines[$k], $perType[$k]) }
        $EncodePeak.Value = [math]::Max($EncodePeak.Value, [double]$perType['VideoEncode'])
    } catch { }
    try {
        $cm = Get-Counter -Counter "\GPU Process Memory(pid_$($ProcessId)_*)\Dedicated Usage" -ErrorAction Stop
        $MemPeak.Value = [math]::Max($MemPeak.Value, [double](($cm.CounterSamples | Measure-Object CookedValue -Sum).Sum))
    } catch { }
}

# A process counts as alive only when it has not exited (an exited process whose handle another process still holds is still returned by Get-Process).
function Test-MfAlive([int]$ProcessId) { $q = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue; return [bool]($q -and -not $q.HasExited) }

# Runs the driver and samples every process of the pipeline (found through the process tree of the driver) about every second.
function Invoke-MfCap([string]$Label, [string[]]$DriverArgs, [int]$KillProbeAtMs = 0, [int]$KillEncoderAtMs = 0) {
    $so = Join-Path $work "$Label.out.json"
    $dp = Start-Process -FilePath $driver -ArgumentList $DriverArgs -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $roles = @{ fixture = @{}; worker = @{}; encoder = @{} }
    $peak = @{ worker = @{ priv = 0L; ws = 0L; handles = 0; threads = 0 }; encoder = @{ priv = 0L; ws = 0L; handles = 0; threads = 0 }; fixture = @{ priv = 0L; ws = 0L; handles = 0; threads = 0 } }
    $gpu = @{ worker = @{}; encoder = @{} }; $gpuMem = @{ worker = 0.0; encoder = 0.0 }; $encodePeak = 0.0; $gpuAvail = $false
    $series = New-Object System.Collections.Generic.List[object]
    $outIdx = [array]::IndexOf($DriverArgs, '--out'); $outDir = if ($outIdx -ge 0) { $DriverArgs[$outIdx + 1].Trim([char]34) } else { $null }
    $fileMax = @{}; $seen = New-Object System.Collections.Generic.HashSet[int]; $probe = $null; $encKilled = $null
    $sw = [Diagnostics.Stopwatch]::StartNew(); $tick = 0
    while (-not $dp.HasExited) {
        $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name -ErrorAction SilentlyContinue)
        $kids = @($all | Where-Object { $_.ParentProcessId -eq $dp.Id })
        $fix = @($kids | Where-Object { $_.Name -eq 'mf-capwin.exe' })
        $wrk = @($kids | Where-Object { $_.Name -eq 'mf-rec-worker.exe' })
        $enc = @($all | Where-Object { $_.Name -eq 'ffmpeg.exe' -and $wrk.ProcessId -contains $_.ParentProcessId })
        if ($KillProbeAtMs -gt 0 -and $null -eq $probe -and $wrk.Count -gt 0) {
            $probe = [pscustomobject]@{ worker_pid = [int]$wrk[0].ProcessId; encoder_pids = [System.Collections.ArrayList]@(); worker_gone_s = $null; encoders_gone_s = $null }
        }
        if ($KillEncoderAtMs -gt 0 -and $null -eq $encKilled -and $sw.ElapsedMilliseconds -ge $KillEncoderAtMs -and $wrk.Count -gt 0 -and $enc.Count -gt 0 -and $enc[0].ParentProcessId -eq $wrk[0].ProcessId) {
            # provenance: image name ffmpeg.exe AND parent = the worker of THIS run, found in the same snapshot of the children of OUR driver
            $encKilled = [int]$enc[0].ProcessId; Stop-Process -Id $encKilled -Force -ErrorAction SilentlyContinue
        }
        if ($probe) {
            if ($null -eq $probe.worker_gone_s) { foreach ($e in $enc) { if ($probe.encoder_pids -notcontains [int]$e.ProcessId) { [void]$probe.encoder_pids.Add([int]$e.ProcessId) } } }
            # when did the killed worker and its encoder helper actually disappear (observed inside the loop, not after the driver ended)?
            $now = [math]::Round($sw.Elapsed.TotalSeconds, 2)
            if ($null -eq $probe.worker_gone_s -and -not (Test-MfAlive $probe.worker_pid)) { $probe.worker_gone_s = $now }
            if ($null -eq $probe.encoders_gone_s -and @($probe.encoder_pids).Count -gt 0 -and @($probe.encoder_pids | Where-Object { Test-MfAlive $_ }).Count -eq 0) { $probe.encoders_gone_s = $now }
        }
        foreach ($pair in @(@('fixture', $fix), @('worker', $wrk), @('encoder', $enc))) {
            $role = $pair[0]
            foreach ($pr in $pair[1]) {
                $gp = Get-Process -Id $pr.ProcessId -ErrorAction SilentlyContinue
                if (-not $gp) { continue }
                [void]$seen.Add([int]$pr.ProcessId)
                $roles[$role][[int]$pr.ProcessId] = $gp.TotalProcessorTime.TotalSeconds
                $pk = $peak[$role]
                $pk.priv = [math]::Max($pk.priv, $gp.PrivateMemorySize64); $pk.ws = [math]::Max($pk.ws, $gp.WorkingSet64)
                $pk.handles = [math]::Max($pk.handles, $gp.HandleCount); $pk.threads = [math]::Max($pk.threads, $gp.Threads.Count)
                if ($role -eq 'worker') { $series.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; role = 'worker'; priv = $gp.PrivateMemorySize64; handles = $gp.HandleCount; threads = $gp.Threads.Count }) }
                if ($role -eq 'encoder') { $series.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; role = 'encoder'; priv = $gp.PrivateMemorySize64; handles = $gp.HandleCount; threads = $gp.Threads.Count }) }
            }
        }
        $dq = Get-Process -Id $dp.Id -ErrorAction SilentlyContinue
        if ($dq) { $series.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; role = 'driver'; priv = $dq.PrivateMemorySize64; handles = $dq.HandleCount; threads = $dq.Threads.Count }) }
        if ($tick % 2 -eq 0) {
            $encDummy = 0.0
            foreach ($pr in $wrk) { $mp = [ref]$gpuMem.worker; $e0 = [ref]$encDummy; Get-MfGpuOf ([int]$pr.ProcessId) $gpu.worker $mp $e0; $gpuMem.worker = $mp.Value }
            foreach ($pr in $enc) { $mp = [ref]$gpuMem.encoder; $e1 = [ref]$encodePeak; Get-MfGpuOf ([int]$pr.ProcessId) $gpu.encoder $mp $e1; $gpuMem.encoder = $mp.Value; $encodePeak = $e1.Value; $gpuAvail = $gpuAvail -or ($gpu.encoder.Count -gt 0) }
        }
        if ($outDir) { foreach ($f in @(Get-ChildItem -LiteralPath $outDir -Recurse -File -ErrorAction SilentlyContinue)) { $fileMax[$f.FullName] = [math]::Max([int64]$fileMax[$f.FullName], (Get-MfOpenFileSize $f.FullName)) } }
        $tick++
        Start-Sleep -Milliseconds 700
    }
    $dp.WaitForExit()
    $wall = $sw.Elapsed.TotalSeconds
    $dirPeak = 0L
    if ($outDir) { foreach ($f in @(Get-ChildItem -LiteralPath $outDir -Recurse -File -ErrorAction SilentlyContinue)) { $fileMax[$f.FullName] = [math]::Max([int64]$fileMax[$f.FullName], (Get-MfOpenFileSize $f.FullName)) } }
    foreach ($v in $fileMax.Values) { $dirPeak += [int64]$v }
    # who of the pipeline is still alive after the driver ended (the driver kills its own test windows; the worker and the encoder must be gone)
    $left = @($seen | Where-Object { Test-MfAlive $_ }).Count
    $json = $null
    $line = @(Get-Content -LiteralPath $so -ErrorAction SilentlyContinue | Where-Object { $_ -like '{*' } | Select-Object -Last 1)
    if ($line.Count -gt 0) { try { $json = $line[0] | ConvertFrom-Json } catch { $json = $null } }
    $cpu = @{}
    foreach ($role in $roles.Keys) { $cpu[$role] = [math]::Round((($roles[$role].Values | Measure-Object -Sum).Sum), 2) }
    # percent of one core over the duration of the RECORDING (the worker's own wall time); the driver's wall time also contains the start of the test window and its extra lifetime. CPU time is the last value seen before a process ended (up to ~1.5 s early).
    $recWall = if ($json -and $json.worker -and $json.worker.wall_ms) { [double]$json.worker.wall_ms / 1000.0 } else { $wall }
    $pct = { param($s) if ($recWall -gt 0) { [math]::Round(100.0 * $s / $recWall, 1) } else { $null } }
    [pscustomobject]@{
        label = $Label; exit = $dp.ExitCode; wall_s = [math]::Round($wall, 2); recording_wall_s = [math]::Round($recWall, 2); json = $json
        cpu_seconds = @{ worker = $cpu.worker; encoder = $cpu.encoder; window_NOT_PIPELINE = $cpu.fixture }
        worker_cpu_percent_of_one_core = (& $pct $cpu.worker); encoder_cpu_percent_of_one_core = (& $pct $cpu.encoder)
        pipeline_cpu_percent_of_one_core = (& $pct ($cpu.worker + $cpu.encoder)); window_cpu_percent_of_one_core_NOT_PIPELINE = (& $pct $cpu.fixture)
        peak = @{ worker_priv_mib = [math]::Round($peak.worker.priv / 1MB, 1); worker_ws_mib = [math]::Round($peak.worker.ws / 1MB, 1); worker_handles = $peak.worker.handles; worker_threads = $peak.worker.threads
                  encoder_priv_mib = [math]::Round($peak.encoder.priv / 1MB, 1); encoder_ws_mib = [math]::Round($peak.encoder.ws / 1MB, 1); encoder_handles = $peak.encoder.handles
                  window_priv_mib_NOT_PIPELINE = [math]::Round($peak.fixture.priv / 1MB, 1) }
        gpu_worker_engines_max_percent = $gpu.worker; gpu_encoder_engines_max_percent = $gpu.encoder
        gpu_worker_dedicated_memory_peak_mib = [math]::Round($gpuMem.worker / 1MB, 1); gpu_encoder_dedicated_memory_peak_mib = [math]::Round($gpuMem.encoder / 1MB, 1)
        gpu_available = $gpuAvail; gpu_videoencode_max_percent = [math]::Round($encodePeak, 1)
        disk_written_mib = [math]::Round($dirPeak / 1MB, 1); disk_write_mib_per_s_mean = if ($wall -gt 0) { [math]::Round(($dirPeak / 1MB) / $wall, 2) } else { $null }
        pipeline_processes_left_running = $left; kill_probe = $probe; encoder_killed_pid = $encKilled; series = $series
    }
}

function Get-MfDriverArgs([string]$OutDir, [string[]]$More) {
    @('record', '--ffmpeg', "`"$ffmpeg`"", '--ffprobe', "`"$ffprobe`"", '--out', "`"$OutDir`"") + $More
}

# ------------------------------------------------------------------ functional evaluation of one real recording
function Test-MfWgcFunctional([string]$Id, $r, [int]$Fps, [int]$Seconds, [int]$ExpW, [int]$ExpH, [double]$MaxLostPct, [double]$MaxRepPct, [bool]$JudgeCoverage = $true) {
    $j = $r.json
    if (-not $j -or -not $j.worker -or -not $j.file) { Add-MfVerdict "$Id/result" 'FAIL' "the driver produced no complete result (exit $($r.exit))"; return }
    $w = $j.worker; $f = $j.file; $exp = $Fps * $Seconds
    Add-MfCheck "$Id/exit" ($r.exit -eq 0 -and $j.worker_exit -eq 0 -and $w.finalized -and $w.complete -and $w.stop_reason -eq 'UserRequest') "driver $($r.exit), worker $($j.worker_exit), finalized=$($w.finalized), complete=$($w.complete), stop=$($w.stop_reason), fault=$($w.fault)"
    Add-MfCheck "$Id/frames" ($w.frames_written -eq $exp -and $w.frames_planned -eq $exp -and $f.frames -eq $exp) "written $($w.frames_written), planned $($w.frames_planned), in the file $($f.frames), expected $exp"
    Add-MfCheck "$Id/file" ($f.codec -eq 'h264' -and $f.width -eq $ExpW -and $f.height -eq $ExpH -and $f.pts_max_deviation_ms -le 1.0 -and [math]::Abs($f.duration_s - $Seconds) -le 0.05) "codec $($f.codec), $($f.width)x$($f.height), pts spacing deviation max $($f.pts_max_deviation_ms) ms, duration $($f.duration_s) s"
    $mp = $f.media_core_probe
    Add-MfCheck "$Id/media-core" ($mp.ok -and $mp.state -eq 'Complete' -and $mp.codec -eq 'h264' -and $mp.w -eq $ExpW -and $mp.h -eq $ExpH -and [math]::Abs($mp.duration_ms - $Seconds * 1000) -le 50) "metadata probe of MomentForge: ok=$($mp.ok) state=$($mp.state) $($mp.codec) $($mp.w)x$($mp.h) $($mp.duration_ms) ms $($mp.fps_milli) fps*1000"
    Add-MfCheck "$Id/content" ($f.unreadable_pictures -eq 0 -and $f.backwards -eq 0 -and $f.ids_beyond_window -eq 0) "unreadable (foreign) pictures $($f.unreadable_pictures), backwards $($f.backwards), numbers beyond the window $($f.ids_beyond_window)"
    Add-MfCheck "$Id/accounting" (($w.frames_written - $w.frames_duplicated) -eq ($w.frames_offered - $w.frames_dropped_in_queue)) "written $($w.frames_written) - repeated $($w.frames_duplicated) = offered $($w.frames_offered) - dropped in the queue $($w.frames_dropped_in_queue)"
    $lost = [math]::Max(0, $f.span_ids - $f.distinct_after_slot0); $lostPct = if ($f.span_ids -gt 0) { [math]::Round(100.0 * $lost / $f.span_ids, 2) } else { 100.0 }
    $repPct = if ($f.frames -gt 0) { [math]::Round(100.0 * $f.repeated_pictures / $f.frames, 2) } else { 100.0 }
    if ($JudgeCoverage) { Add-MfCheck "$Id/coverage" ($lostPct -le $MaxLostPct -and $repPct -le $MaxRepPct) "window pictures inside the span of the recording: $($f.span_ids), present in the file: $($f.distinct_after_slot0), absent: $lost ($lostPct %, limit $MaxLostPct %); repeated pictures $($f.repeated_pictures) ($repPct %, limit $MaxRepPct %)" }
    else { Add-MfVerdict "$Id/coverage" 'N/A' "reported only (not judged): window pictures inside the span $($f.span_ids), present in the file $($f.distinct_after_slot0), absent $lost ($lostPct %); repeated pictures $($f.repeated_pictures) ($repPct %)" }
    Add-MfVerdict "$Id/stages" 'N/A' "reported: window painted $($j.window.painted) (late ticks $($j.window.late_ticks), max lateness $($j.window.max_late_ms) ms) | capture delivered $($w.feed_delivered) | coalesced $($w.feed_coalesced) | dropped at the source $($w.feed_dropped_at_source) | copies GPU->CPU $($w.feed_copies) (mean $([math]::Round($w.feed_copy_us_sum / [math]::Max(1, $w.feed_copies)))us, max $($w.feed_copy_us_max)us) | discarded while arming $($w.warmup_discarded) | accepted by the queue $($w.frames_offered) | superseded in a slot $($w.frames_superseded) | dropped in the queue $($w.frames_dropped_in_queue) | written $($w.frames_written) | repeated $($w.frames_duplicated) | distinct window pictures in the file $($f.distinct_ids) | arming $($w.arm_ms) ms | queue high water $($w.queue_high_water)"
    Add-MfCheck "$Id/arming" ($w.arm_ms -le 3000) "capture start -> encoder ready: $($w.arm_ms) ms (limit 3000 ms); the window pictures of that time are not part of the recording"
    if (-not $r.gpu_available) { Add-MfVerdict "$Id/gpu" 'BLOCKED' 'the GPU engine counter of the encoder was not available' }
    else { Add-MfCheck "$Id/gpu" ($r.gpu_videoencode_max_percent -gt 0) "video-encode engine of the encoder: max $($r.gpu_videoencode_max_percent) %" }
    Add-MfCheck "$Id/no-leftover" ($r.pipeline_processes_left_running -eq 0) "worker/encoder/window processes still running after the driver ended: $($r.pipeline_processes_left_running)"
}

$results = [ordered]@{}
# ---------------------------------------------------------------------------------- REC-WGC-01 / 02
$d1 = Join-Path $work 'wgc01'
$r1 = Invoke-MfCap 'wgc01' (Get-MfDriverArgs $d1 @('--w', '1280', '--h', '720', '--fps', '30', '--seconds', "$ShortSeconds", '--encoder', 'nvenc', '--kbps', '8000'))
Test-MfWgcFunctional 'REC-WGC-01' $r1 30 $ShortSeconds 1280 720 2.0 2.0
$results['wgc01'] = $r1
$d2 = Join-Path $work 'wgc02'
$r2 = Invoke-MfCap 'wgc02' (Get-MfDriverArgs $d2 @('--w', '1920', '--h', '1080', '--fps', '30', '--seconds', "$ShortSeconds", '--encoder', 'nvenc', '--kbps', '12000'))
Test-MfWgcFunctional 'REC-WGC-02' $r2 30 $ShortSeconds 1920 1080 5.0 5.0
$results['wgc02'] = $r2
$d2b = Join-Path $work 'wgc02b'
$r2b = Invoke-MfCap 'wgc02b' (Get-MfDriverArgs $d2b @('--w', '1280', '--h', '720', '--fps', '60', '--seconds', "$ShortSeconds", '--encoder', 'nvenc', '--kbps', '12000'))
Test-MfWgcFunctional 'REC-WGC-02b' $r2b 60 $ShortSeconds 1280 720 5.0 5.0
$results['wgc02b'] = $r2b
$d2c = Join-Path $work 'wgc02c'
$r2c = Invoke-MfCap 'wgc02c' (Get-MfDriverArgs $d2c @('--w', '1920', '--h', '1080', '--fps', '60', '--seconds', "$ShortSeconds", '--encoder', 'nvenc', '--kbps', '16000'))
Test-MfWgcFunctional 'REC-WGC-02c' $r2c 60 $ShortSeconds 1920 1080 100.0 100.0 $false
$results['wgc02c'] = $r2c
# ---------------------------------------------------------------------------------- REC-WGC-03 (b) occlusion, (c) negative control
$d3 = Join-Path $work 'wgc03'
$r3 = Invoke-MfCap 'wgc03' (Get-MfDriverArgs $d3 @('--w', '1280', '--h', '720', '--fps', '30', '--seconds', '10', '--encoder', 'nvenc', '--decoy'))
$j3 = $r3.json
if ($j3 -and $j3.file -and $j3.worker) {
    Add-MfCheck 'REC-WGC-03/occlusion' ($j3.decoy_above_main -eq $true -and $j3.worker.complete -and $j3.file.frames -eq 300 -and $j3.file.unreadable_pictures -eq 0 -and $j3.file.ids_beyond_window -eq 0 -and $r3.pipeline_processes_left_running -eq 0) "decoy window above the recorded one: $($j3.decoy_above_main); complete=$($j3.worker.complete); frames $($j3.file.frames); foreign pictures $($j3.file.unreadable_pictures)"
} else { Add-MfVerdict 'REC-WGC-03/occlusion' 'FAIL' 'no result' }
$results['wgc03'] = $r3
$neg = Join-Path $work 'negative-control.mp4'
& $ffmpeg -v error -f lavfi -i 'testsrc2=size=1280x720:rate=30' -t 2 -pix_fmt yuv420p -c:v h264_nvenc -y $neg 2>&1 | Out-Null
$nv = $null
if (Test-Path -LiteralPath $neg) { $nl = @(& $synth verify --ffmpeg $ffmpeg --ffprobe $ffprobe --file $neg --fps 30 --frames 0 2>&1 | Where-Object { "$_" -like '{*' } | Select-Object -Last 1); if ($nl.Count) { $nv = $nl[0] | ConvertFrom-Json } }
if ($nv) { Add-MfCheck 'REC-WGC-03/negative-control' ($nv.unreadable -gt 0 -and $nv.unreadable -eq $nv.frames) "a file of foreign pictures: $($nv.unreadable) of $($nv.frames) pictures flagged by the evaluator" } else { Add-MfVerdict 'REC-WGC-03/negative-control' 'BLOCKED' 'the control file could not be produced' }

# ---------------------------------------------------------------------------------- REC-WGC-04 scenarios
function Test-MfScenario([string]$Id, [string[]]$More, [scriptblock]$Judge, [bool]$NoReportOk = $false) {
    $d = Join-Path $work $Id
    $enc = if ($More -contains '--encoder') { @() } else { @('--encoder', 'nvenc') }
    $r = Invoke-MfCap $Id (Get-MfDriverArgs $d (@('--w', '1280', '--h', '720', '--fps', '30') + $enc + $More))
    $j = $r.json
    if (-not $j -or (-not $j.worker -and -not $NoReportOk)) { Add-MfVerdict "REC-WGC-04/$Id" 'FAIL' "no worker result (driver exit $($r.exit))"; $script:results[$Id] = $r; return }
    $ok = & $Judge $r $j $j.worker $j.file
    Add-MfCheck "REC-WGC-04/$Id" ([bool]$ok.ok) $ok.detail
    Add-MfCheck "REC-WGC-04/$Id/no-leftover" ($r.pipeline_processes_left_running -eq 0) "processes of the pipeline still running afterwards: $($r.pipeline_processes_left_running)"
    $script:results[$Id] = $r
}
Test-MfScenario 'close' @('--seconds', '10', '--grace-ms', '2000', '--window-script', '3000:close') {
    param($r, $j, $w, $f)
    $ok = $w.stop_reason -eq 'SourceGone' -and $w.losses -eq 1 -and $w.resumes -eq 0 -and $w.frames_duplicated -eq 0 -and $f.frames -eq $w.frames_written -and $f.unreadable_pictures -eq 0 -and $f.backwards -eq 0 -and $f.ids_beyond_window -eq 0 -and $f.duration_s -ge 1.5 -and $f.duration_s -le 3.6 -and $w.finalized
    @{ ok = $ok; detail = "stop=$($w.stop_reason) losses=$($w.losses) resumes=$($w.resumes) repeated=$($w.frames_duplicated) file $($f.frames) frames $($f.duration_s) s (clean prefix of what existed before the window closed), foreign $($f.unreadable_pictures), backwards $($f.backwards)" }
}
Test-MfScenario 'minimize-short' @('--seconds', '10', '--grace-ms', '2000', '--window-script', '2500:minimize;3500:restore') {
    param($r, $j, $w, $f)
    $ok = $w.complete -and $w.losses -eq 1 -and $w.resumes -eq 1 -and $f.frames -eq 300 -and $w.frames_duplicated -ge 20 -and $w.frames_duplicated -le 60 -and $f.unreadable_pictures -eq 0 -and $f.backwards -eq 0
    @{ ok = $ok; detail = "complete=$($w.complete) losses=$($w.losses) resumes=$($w.resumes) frames $($f.frames) repeated $($w.frames_duplicated) (the gap) discarded while minimised $($w.feed_discarded_while_lost) foreign $($f.unreadable_pictures)" }
}
Test-MfScenario 'minimize-long' @('--seconds', '12', '--grace-ms', '1500', '--window-script', '2500:minimize;9000:restore') {
    param($r, $j, $w, $f)
    $ok = $w.stop_reason -eq 'SourceGone' -and $w.losses -eq 1 -and $w.resumes -eq 0 -and $f.duration_s -le 3.6 -and $f.unreadable_pictures -eq 0 -and $w.frames_duplicated -eq 0
    @{ ok = $ok; detail = "stop=$($w.stop_reason) resumes=$($w.resumes) file $($f.duration_s) s repeated $($w.frames_duplicated)" }
}
Test-MfScenario 'resize' @('--seconds', '10', '--grace-ms', '2000', '--window-script', '3000:resize:800x450;4000:resize:1280x720') {
    param($r, $j, $w, $f)
    $ok = $w.complete -and $w.losses -eq 1 -and $w.resumes -eq 1 -and $w.feed_wrong_size -ge 1 -and $f.width -eq 1280 -and $f.height -eq 720 -and $f.frames -eq 300 -and $f.unreadable_pictures -eq 0 -and $f.backwards -eq 0
    @{ ok = $ok; detail = "complete=$($w.complete) losses=$($w.losses) resumes=$($w.resumes) pictures of another size refused $($w.feed_wrong_size) file $($f.width)x$($f.height) frames $($f.frames) foreign $($f.unreadable_pictures)" }
}
Test-MfScenario 'stop' @('--seconds', '20', '--stop-after-ms', '4000') {
    param($r, $j, $w, $f)
    $ok = $r.exit -eq 0 -and $w.complete -and $w.stop_reason -eq 'UserRequest' -and $w.frames_written -eq $w.frames_planned -and $f.frames -eq $w.frames_written -and $f.duration_s -ge 2.5 -and $f.duration_s -le 5.0 -and $f.unreadable_pictures -eq 0
    @{ ok = $ok; detail = "complete=$($w.complete) stop=$($w.stop_reason) written $($w.frames_written) planned $($w.frames_planned) file $($f.frames) frames $($f.duration_s) s" }
}
Test-MfScenario 'encoder-unknown' @('--seconds', '6', '--encoder', 'no-such-encoder') {
    param($r, $j, $w, $f)
    $ok = $j.worker_exit -ne 0 -and -not ($w -and $w.complete) -and $r.wall_s -lt 60 -and -not (Test-Path -LiteralPath (Join-Path $d 'seg-000000.mp4')) -and "$($j.worker_error)" -match 'unknown encoder'
    @{ ok = $ok; detail = "an encoder name the worker does not know: worker exit $($j.worker_exit), no final file, wall $($r.wall_s) s, worker error: $($j.worker_error) (no silent fallback to another encoder)" }
} $true
# the encoder helper is stopped from outside while recording (provenance: image ffmpeg.exe whose parent is the worker of THIS run)
$dh = Join-Path $work 'helper-killed'
$rh = Invoke-MfCap 'helper-killed' (Get-MfDriverArgs $dh @('--w', '1280', '--h', '720', '--fps', '30', '--seconds', '12', '--encoder', 'nvenc')) 0 4500
$jh = $rh.json
if ($null -eq $rh.encoder_killed_pid) { Add-MfVerdict 'REC-WGC-04/helper-killed' 'BLOCKED' 'the encoder helper was not found to stop' }
elseif (-not $jh) { Add-MfVerdict 'REC-WGC-04/helper-killed' 'FAIL' 'no driver result' }
else {
    $okh = $jh.worker_exit -ne 0 -and $rh.wall_s -lt 60 -and $rh.pipeline_processes_left_running -eq 0 -and (-not $jh.worker -or -not $jh.worker.complete)
    Add-MfCheck 'REC-WGC-04/helper-killed' $okh "encoder helper $($rh.encoder_killed_pid) stopped from outside: worker exit $($jh.worker_exit), complete=$($jh.worker.complete), fault=$($jh.worker.fault), wall $($rh.wall_s) s (an explicit failure, no hang), left running $($rh.pipeline_processes_left_running)"
    $partOk = (Test-Path -LiteralPath (Join-Path $dh 'seg-000000.mp4.part')) -or (Test-Path -LiteralPath (Join-Path $dh 'seg-000000.mp4'))
    Add-MfCheck 'REC-WGC-04/helper-killed-data' $partOk 'what was written before the helper stopped is on disk (.part or finished file)'
}
$results['helper-killed'] = $rh
$dm = Join-Path $work 'encoder-missing'
$rm = Invoke-MfCap 'encoder-missing' @('record', '--ffmpeg', "`"$work\no-such-ffmpeg.exe`"", '--ffprobe', "`"$ffprobe`"", '--out', "`"$dm`"", '--w', '1280', '--h', '720', '--fps', '30', '--seconds', '6', '--encoder', 'nvenc')
Add-MfCheck 'REC-WGC-04/encoder-missing' ($rm.json -and $rm.json.worker_exit -ne 0 -and "$($rm.json.worker_error)" -match 'cannot start helper' -and $rm.wall_s -lt 60 -and -not (Test-Path -LiteralPath (Join-Path $dm 'seg-000000.mp4')) -and $rm.pipeline_processes_left_running -eq 0) "worker exit $($rm.json.worker_exit), error: $($rm.json.worker_error), no final file, wall $($rm.wall_s) s, left running $($rm.pipeline_processes_left_running)"
$results['encoder-missing'] = $rm
$blocker = Join-Path $work 'not-a-folder.txt'; Set-Content -LiteralPath $blocker -Value 'x'
$rw = Invoke-MfCap 'write-error' @('record', '--ffmpeg', "`"$ffmpeg`"", '--ffprobe', "`"$ffprobe`"", '--out', "`"$blocker\sub`"", '--w', '1280', '--h', '720', '--fps', '30', '--seconds', '6', '--encoder', 'nvenc')
Add-MfCheck 'REC-WGC-04/write-error' ($rw.json -and $rw.json.worker_exit -ne 0 -and "$($rw.json.worker_error)" -match 'I/O error' -and $rw.wall_s -lt 30 -and $rw.pipeline_processes_left_running -eq 0) "an output location that cannot be created: worker exit $($rw.json.worker_exit), error: $($rw.json.worker_error), wall $($rw.wall_s) s, left running $($rw.pipeline_processes_left_running)"
$results['write-error'] = $rw

# worker killed hard: the encoder helper must disappear, the recording must be recoverable
$dk = Join-Path $work 'kill'
$rk = Invoke-MfCap 'kill' (Get-MfDriverArgs $dk @('--w', '1280', '--h', '720', '--fps', '30', '--seconds', '12', '--encoder', 'nvenc', '--kill-worker-at-ms', '4500')) 1
$gone = $null; $goneAfter = $null
$kp = $rk.kill_probe
if ($kp -and @($kp.encoder_pids).Count -gt 0 -and $null -ne $kp.worker_gone_s) {
    # the helper must have been alive while the worker lived (probe), and gone <= 10 s after the worker died; sampling is every ~0.7 s
    $goneAfter = if ($null -ne $kp.encoders_gone_s) { [math]::Round($kp.encoders_gone_s - $kp.worker_gone_s, 2) } else { $null }
    $gone = ($null -ne $goneAfter -and $goneAfter -le 10.0)
}
$rv = $null
if (Test-Path -LiteralPath (Join-Path $dk 'seg-000000.mp4.part')) {
    $rj = @(& $synth recover --ffmpeg $ffmpeg --dir $dk --tracks 0 2>&1 | Where-Object { "$_" -like '{*' } | Select-Object -Last 1)
    $rec = if ($rj.Count) { ($rj[0] | ConvertFrom-Json).recovered } else { $null }
    if ($rec -and (Test-Path -LiteralPath $rec)) { $vl = @(& $synth verify --ffmpeg $ffmpeg --ffprobe $ffprobe --file $rec --fps 30 --frames 0 2>&1 | Where-Object { "$_" -like '{*' } | Select-Object -Last 1); if ($vl.Count) { $rv = $vl[0] | ConvertFrom-Json } }
}
if ($null -eq $gone) { Add-MfVerdict 'REC-WGC-04/kill-helper' 'BLOCKED' 'the encoder helper was not observed before the kill' } else { Add-MfCheck 'REC-WGC-04/kill-helper' $gone "the encoder helper is gone <= 10 s after the worker died: $gone (worker died at $($kp.worker_gone_s) s, helper gone at $($kp.encoders_gone_s) s, difference $goneAfter s; helper pids seen alive before the kill: $(@($kp.encoder_pids) -join ','))" }
if ($rv) { Add-MfCheck 'REC-WGC-04/kill-recovery' ($rv.codec -eq 'h264' -and $rv.frames -ge 60 -and $rv.unreadable -eq 0 -and $rv.backwards -eq 0) "recovered file: $($rv.frames) frames, foreign $($rv.unreadable), backwards $($rv.backwards), jumps $($rv.gaps) (the arming gap), last picture number $($rv.last_index)" } else { Add-MfVerdict 'REC-WGC-04/kill-recovery' 'FAIL' 'no recovered file' }
Add-MfCheck 'REC-WGC-04/kill-no-leftover' ($rk.pipeline_processes_left_running -eq 0) "processes of the pipeline still running after the kill: $($rk.pipeline_processes_left_running)"
$results['kill'] = $rk; $results['kill_recovered'] = $rv

# ---------------------------------------------------------------------------------- REC-WGC-06 refusals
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
Add-MfCheck 'REC-WGC-06/refusals' ($refOk -eq $refKinds.Count) "$refOk of $($refKinds.Count) tampered targets refused for the expected reason with nothing created: $(($refRows | ForEach-Object { "$($_.kind)=$($_.ok)" }) -join ', ')"
$results['refusals'] = $refRows

# ---------------------------------------------------------------------------------- REC-WGC-05 cycles and the long run
$dc = Join-Path $work 'cycles'
$rc = Invoke-MfCap 'cycles' @('cycles', '--ffmpeg', "`"$ffmpeg`"", '--ffprobe', "`"$ffprobe`"", '--out', "`"$dc`"", '--w', '1280', '--h', '720', '--fps', '30', '--seconds', '2', '--cycles', "$Cycles", '--encoder', 'nvenc')
$jc = $rc.json
if ($jc -and $jc.rows) {
    $good = @($jc.rows | Where-Object { $_.exit -eq 0 -and $_.worker.complete -and $_.file.frames -eq 60 -and $_.file.unreadable_pictures -eq 0 -and $_.file.backwards -eq 0 }).Count
    Add-MfCheck 'REC-WGC-05/cycles' ($jc.ok -eq $Cycles -and $good -eq $Cycles) "$good of $Cycles sessions complete, 60 frames, no foreign and no backwards pictures (driver counted $($jc.ok))"
} else { Add-MfVerdict 'REC-WGC-05/cycles' 'FAIL' 'no result' }
$ds = @($rc.series | Where-Object { $_.role -eq 'driver' })
$base = $ds | Where-Object { $_.t -ge 10 } | Select-Object -First 1; $end = $ds | Select-Object -Last 1
if ($base -and $end) {
    Add-MfCheck 'REC-WGC-05/supervisor-handles' ($end.handles -le $base.handles + 5) "supervisor handles $($base.handles) -> $($end.handles) over $Cycles sessions"
    $g = [math]::Round(($end.priv - $base.priv) / 1MB, 2)
    Add-MfCheck 'REC-WGC-05/supervisor-memory' ($g -le 10.0) "supervisor private bytes growth after the baseline: $g MiB"
} else { Add-MfVerdict 'REC-WGC-05/supervisor-handles' 'FAIL' 'no baseline sample (the run was shorter than 10 s)' }
Add-MfCheck 'REC-WGC-05/cycles-no-leftover' ($rc.pipeline_processes_left_running -eq 0) "processes of the pipeline still running after $Cycles sessions: $($rc.pipeline_processes_left_running)"
$results['cycles'] = $rc

$d4 = Join-Path $work 'wgc05long'
$r4 = Invoke-MfCap 'wgc05long' (Get-MfDriverArgs $d4 @('--w', '1280', '--h', '720', '--fps', '30', '--seconds', "$LongSeconds", '--encoder', 'nvenc', '--kbps', '8000'))
Test-MfWgcFunctional 'REC-WGC-05/long' $r4 30 $LongSeconds 1280 720 2.0 2.0
$steadyW = @($r4.series | Where-Object { $_.role -eq 'worker' -and $_.t -le ($r4.wall_s - 10) }); $steadyE = @($r4.series | Where-Object { $_.role -eq 'encoder' -and $_.t -le ($r4.wall_s - 10) })
$sw1 = Get-MfSlopeMiBPerMin $steadyW 'priv' 30; $se1 = Get-MfSlopeMiBPerMin $steadyE 'priv' 30
if ($null -ne $sw1) { Add-MfCheck 'REC-WGC-05/worker-memory-slope' ($sw1 -le 2.0) "$sw1 MiB/min after 30 s" } else { Add-MfVerdict 'REC-WGC-05/worker-memory-slope' 'FAIL' 'too few samples' }
if ($null -ne $se1) { Add-MfCheck 'REC-WGC-05/encoder-memory-slope' ($se1 -le 5.0) "$se1 MiB/min after 30 s" } else { Add-MfVerdict 'REC-WGC-05/encoder-memory-slope' 'FAIL' 'too few samples' }
$wb = @($r4.series | Where-Object { $_.role -eq 'worker' -and $_.t -ge 10 }) | Select-Object -First 1; $we = @($steadyW) | Select-Object -Last 1   # the last sample of the STEADY part: the stop phase releases things and would hide a leak
if ($wb -and $we) { Add-MfCheck 'REC-WGC-05/worker-handles' ($we.handles -le $wb.handles + 5) "worker handles $($wb.handles) (at 10 s) -> $($we.handles) (10 s before the end) over $LongSeconds s" } else { Add-MfVerdict 'REC-WGC-05/worker-handles' 'FAIL' 'no baseline sample' }
$results['long'] = $r4

$hashes = Get-ChildItem -LiteralPath $ff.DirectoryName -File | Sort-Object Name | ForEach-Object { "$($_.Name):$((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.Substring(0,16))" }
$doc = [ordered]@{
    task = 'task027'; generation = $Generation; created = (Get-Date).ToString('s'); cores = [Environment]::ProcessorCount
    binaries_sha256 = [ordered]@{ driver = (Get-FileHash -LiteralPath $driver -Algorithm SHA256).Hash; worker = (Get-FileHash -LiteralPath (Join-Path $bin 'mf-rec-worker.exe') -Algorithm SHA256).Hash; window = (Get-FileHash -LiteralPath (Join-Path $bin 'mf-capwin.exe') -Algorithm SHA256).Hash; synth = (Get-FileHash -LiteralPath $synth -Algorithm SHA256).Hash }
    ffmpeg_dir_files_sha256_prefix = $hashes
    parameters = [ordered]@{ short_seconds = $ShortSeconds; long_seconds = $LongSeconds; cycles = $Cycles }
    verdicts = $verdicts
    pass = @($verdicts | Where-Object status -eq 'PASS').Count; fail = @($verdicts | Where-Object status -eq 'FAIL').Count; blocked = @($verdicts | Where-Object status -eq 'BLOCKED').Count; not_applicable_reported_only = @($verdicts | Where-Object status -eq 'N/A').Count
    results = $results
}
$doc | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath $Out -Encoding utf8
$verdicts | Format-Table id, status, detail -AutoSize -Wrap | Out-String -Width 240
"PASS=$($doc.pass) FAIL=$($doc.fail) BLOCKED=$($doc.blocked) N/A(reported only)=$($doc.not_applicable_reported_only)  result: $Out"
if ($doc.fail -gt 0) { exit 1 }
if ($doc.blocked -gt 0) { exit 2 }
