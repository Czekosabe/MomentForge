#requires -Version 7.0
<#
.SYNOPSIS
  Cost and stability measurements of the SYNTHETIC recording pipeline of the recording core (Task 026, Phase 06-A): generated pictures and tones only,
  NVENC hardware encoder through the pinned FFmpeg helper. Measures the own process of the recorder and its own child processes (found by parent id),
  never other processes of the machine. Run it from a FROZEN binary directory.

.DESCRIPTION
  Criteria (registered here BEFORE the official run; thresholds are budgets/proposals, not results):
    REC-SYN-01  720p30, -ShortSeconds s, 2 audio tracks, real-time pacing, NVENC:
                exit 0; finalized; frames_written == frames_expected; accounting invariant (written - duplicated == offered - dropped);
                dropped <= 1 % of the frames; independent verification of the finished file (decoded again): frames == expected, no unreadable
                picture, no backwards index, 2 audio tracks, every click matched with its picture, worst A/V offset <= 12 ms (a third of a frame period; tightened from 40 ms before the first official run, after an independent review showed 40 ms would hide a one-frame error);
                GPU video-encode engine counter of the helper > 0 at least once (hardware evidence; BLOCKED when the counter is unavailable).
    REC-SYN-02  1080p60, -ShortSeconds s, otherwise as REC-SYN-01 EXCEPT the drop-rate limit: drops are reported and must be fully accounted for,
                but the rate is not judged (it is a load-limit exploration of the synthetic generator + colour conversion on the CPU).
    REC-SYN-03  -Cycles recordings of 2 s (640x360, 2 tracks, paced) in ONE process: every cycle finalized; recorder handles end <= baseline + 5;
                threads end <= baseline + 2; private bytes growth after the baseline <= 10 MiB; no child process of the recorder left running;
                baseline = the first sample at or after 10 s.
    REC-SYN-04  720p30, -LongSeconds s: as REC-SYN-01 (drop limit 1 %) plus: recorder private-bytes slope <= 2 MiB/min; helper
                private-bytes slope <= 5 MiB/min (both on the steady part: from 30 s until 10 s before the end, helper only where it exists; the first
                version of the evaluator, run in development, also counted the stop phase and showed a meaningless slope - fixed BEFORE the official run); recorder handles end <= baseline + 5; A/V offset of the LAST click within 12 ms.
  Evaluator history: generation rec-g1 compared the END values (handles, threads, private bytes) of REC-SYN-03 with the empty sample taken after the recorder had exited, so those three checks were vacuous (re-evaluated from the stored samples in the report); generation rec-g2 uses the last sample of the LIVE process.
  Evaluator history (2): generation rec-g3 is the FINAL-CANDIDATE generation of Task 026 (frozen from the tree that is published): it adds reporting only - source-frame accounting from the file itself (distinct source pictures, last index), the number of frames the source never produced, GPU memory and all GPU engines of the helper, disk write volume of the recorder and of every child process (per-process table), CPU of the whole pipeline (recorder + all children). The criteria and thresholds are unchanged from rec-g2.
  CPU numbers are reported (mean percent of one core of the recorder and of its helper) but NOT judged: the recorder of this tool also GENERATES the
  pictures, which a real capture does not. Not measured here: effect on the frame rate of a game, real capture, real audio devices.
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
$tool = Join-Path $bin 'mf-rec-synth.exe'
if (-not (Test-Path -LiteralPath $tool)) { throw "missing $tool" }
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task026/out/$Generation-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$cores = [Environment]::ProcessorCount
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

# Size of a file that another process holds open: asked through an open handle (a directory listing shows a stale size for a file that is still being written).
function Get-MfOpenFileSize([string]$Path) {
    try { $fs = [IO.File]::Open($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete); try { return [int64]$fs.Length } finally { $fs.Dispose() } } catch { return 0L }
}
# Runs the recorder and samples ITS process and ITS children (by parent id) every second.
function Invoke-MfRecord([string]$Label, [string[]]$RecArgs) {
    $so = Join-Path $work "$Label.out.jsonl"
    $p = Start-Process -FilePath $tool -ArgumentList $RecArgs -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $samples = New-Object System.Collections.Generic.List[object]
    $childCpu = @{}; $childPids = New-Object System.Collections.Generic.HashSet[int]; $kidInfo = @{}; $recWrite = 0L; $gpuMemPeak = 0.0; $gpuEng = @{}; $fileMax = @{}
    $outIdx = [array]::IndexOf($RecArgs, '--out'); $outDir = if ($outIdx -ge 0) { $RecArgs[$outIdx + 1].Trim([char]96, [char]34) } else { $null }
    $gpuEnc = New-Object System.Collections.Generic.List[double]; $gpuAvailable = $false
    $sw = [Diagnostics.Stopwatch]::StartNew(); $cpu0 = $null
    while (-not $p.HasExited) {
        $q = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
        if ($q) {
            $kids = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" -ErrorAction SilentlyContinue)
            if ($outDir) { foreach ($f in @(Get-ChildItem -LiteralPath $outDir -Recurse -File -ErrorAction SilentlyContinue)) { $fileMax[$f.FullName] = [math]::Max([int64]$fileMax[$f.FullName], (Get-MfOpenFileSize $f.FullName)) } }
            $self = Get-CimInstance Win32_Process -Filter "ProcessId=$($p.Id)" -ErrorAction SilentlyContinue
            if ($self) { $recWrite = [math]::Max($recWrite, [int64]$self.WriteTransferCount) }
            $kpriv = 0L; $kws = 0L; $kh = 0
            foreach ($k in $kids) {
                [void]$childPids.Add([int]$k.ProcessId)
                $kp = Get-Process -Id $k.ProcessId -ErrorAction SilentlyContinue
                if ($kp) {
                    $kpriv += $kp.PrivateMemorySize64; $kws += $kp.WorkingSet64; $kh += $kp.HandleCount; $childCpu[[int]$k.ProcessId] = $kp.TotalProcessorTime.TotalSeconds
                    $kid = [int]$k.ProcessId
                    if (-not $kidInfo.ContainsKey($kid)) { $kidInfo[$kid] = [pscustomobject]@{ pid = $kid; first_seen_s = [math]::Round($sw.Elapsed.TotalSeconds, 1); last_seen_s = 0.0; cpu_s = 0.0; write_bytes = 0L } }
                    $ki = $kidInfo[$kid]; $ki.last_seen_s = [math]::Round($sw.Elapsed.TotalSeconds, 1); $ki.cpu_s = [math]::Round($kp.TotalProcessorTime.TotalSeconds, 2)
                    $ki.write_bytes = [math]::Max([int64]$ki.write_bytes, [int64]$k.WriteTransferCount) # I/O counter of the process: includes pipes, not only disk
                }
            }
            if ($kids.Count -gt 0 -and ($samples.Count % 2 -eq 0)) {
                try {
                    $c = Get-Counter -Counter "\GPU Engine(pid_$($kids[0].ProcessId)*engtype_VideoEncode*)\Utilization Percentage" -ErrorAction Stop
                    $gpuAvailable = $true
                    $gpuEnc.Add([double](($c.CounterSamples | Measure-Object CookedValue -Sum).Sum))
                } catch { }
                # every GPU engine of the helper (sum per engine type) and its dedicated GPU memory
                try {
                    $ce = Get-Counter -Counter "\GPU Engine(pid_$($kids[0].ProcessId)*)\Utilization Percentage" -ErrorAction Stop
                    $perType = @{}
                    foreach ($cs in $ce.CounterSamples) { if ($cs.InstanceName -match 'engtype_(\w+)') { $perType[$Matches[1]] = [double]$perType[$Matches[1]] + $cs.CookedValue } }
                    foreach ($k2 in $perType.Keys) { $gpuEng[$k2] = [math]::Max([double]$gpuEng[$k2], $perType[$k2]) }
                } catch { }
                try {
                    $cm = Get-Counter -Counter "\GPU Process Memory(pid_$($kids[0].ProcessId)*)\Dedicated Usage" -ErrorAction Stop
                    $gpuMemPeak = [math]::Max($gpuMemPeak, [double](($cm.CounterSamples | Measure-Object CookedValue -Sum).Sum))
                } catch { }
            }
            if ($null -eq $cpu0) { $cpu0 = $q.TotalProcessorTime.TotalSeconds }
            $samples.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; ws = $q.WorkingSet64; priv = $q.PrivateMemorySize64; handles = $q.HandleCount; threads = $q.Threads.Count
                cpu = $q.TotalProcessorTime.TotalSeconds; kpriv = $kpriv; kws = $kws; khandles = $kh; kids = $kids.Count })
        }
        Start-Sleep -Milliseconds 800
    }
    $p.WaitForExit()
    $wall = $sw.Elapsed.TotalSeconds
    $dirPeak = 0L
    if ($outDir) { foreach ($f in @(Get-ChildItem -LiteralPath $outDir -Recurse -File -ErrorAction SilentlyContinue)) { $fileMax[$f.FullName] = [math]::Max([int64]$fileMax[$f.FullName], (Get-MfOpenFileSize $f.FullName)) } }
    foreach ($v in $fileMax.Values) { $dirPeak += [int64]$v }
    $left = @($childPids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }).Count
    $lines = @(Get-Content -LiteralPath $so -ErrorAction SilentlyContinue | Where-Object { $_ -like '{*' } | ForEach-Object { $_ | ConvertFrom-Json })
    $last = $samples | Select-Object -Last 1
    $recCpu = if ($last -and $null -ne $cpu0) { $last.cpu - $cpu0 } else { 0 }
    $kidCpu = ($childCpu.Values | Measure-Object -Sum).Sum
    [pscustomobject]@{
        label = $Label; exit = $p.ExitCode; wall_s = [math]::Round($wall, 2); samples = $samples.Count; cycles = $lines
        recorder_cpu_percent_of_one_core = if ($wall -gt 0) { [math]::Round(100.0 * $recCpu / $wall, 1) } else { $null }
        helper_cpu_percent_of_one_core = if ($wall -gt 0 -and $null -ne $kidCpu) { [math]::Round(100.0 * $kidCpu / $wall, 1) } else { $null }
        recorder_priv_peak_mib = [math]::Round((($samples | Measure-Object priv -Maximum).Maximum) / 1MB, 1)
        helper_priv_peak_mib = [math]::Round((($samples | Measure-Object kpriv -Maximum).Maximum) / 1MB, 1)
        helper_ws_peak_mib = [math]::Round((($samples | Measure-Object kws -Maximum).Maximum) / 1MB, 1)
        handles_peak = ($samples | Measure-Object handles -Maximum).Maximum; threads_peak = ($samples | Measure-Object threads -Maximum).Maximum
        gpu_encode_available = $gpuAvailable; gpu_encode_max_percent = if ($gpuEnc.Count) { [math]::Round(($gpuEnc | Measure-Object -Maximum).Maximum, 1) } else { $null }
        gpu_encode_mean_percent = if ($gpuEnc.Count) { [math]::Round(($gpuEnc | Measure-Object -Average).Average, 1) } else { $null }
        pipeline_cpu_percent_of_one_core = if ($wall -gt 0) { [math]::Round(100.0 * ($recCpu + [double]$kidCpu) / $wall, 1) } else { $null }
        gpu_engines_max_percent = $gpuEng
        gpu_dedicated_memory_peak_mib = [math]::Round($gpuMemPeak / 1MB, 1)
        # DISK volume: the sum of the largest size seen of every file of the output folder (.part + raw audio + final MP4 + logs; each file is only appended or created once, so this is the volume written; sampled every 0.8 s, so the sizes of files deleted by the finalisation are up to 0.8 s stale = a slight underestimate). Per-process I/O counters include the pipe traffic of the pictures to the helper and are NOT disk traffic.
        disk_written_mib = [math]::Round($dirPeak / 1MB, 1)
        disk_write_mib_per_s_mean = if ($wall -gt 0) { [math]::Round(($dirPeak / 1MB) / $wall, 2) } else { $null }
        recorder_io_write_mib_incl_pipes_NOT_DISK = [math]::Round($recWrite / 1MB, 1)
        children = @($kidInfo.Values | Sort-Object first_seen_s | Select-Object -First 60)
        children_left_running = $left; samples_series = $samples
    }
}

function Invoke-MfVerify([string]$File, [int]$Fps, [int]$Frames, [int]$Tracks) {
    $o = & $tool verify --ffmpeg $ffmpeg --ffprobe $ffprobe --file $File --fps $Fps --frames $Frames --tracks $Tracks 2>&1
    $line = @($o | Where-Object { "$_" -like '{*' } | Select-Object -Last 1)
    if ($line.Count -eq 0) { return $null }
    $line[0] | ConvertFrom-Json
}

function Test-MfFunctional([string]$Id, $r, [int]$Fps, [int]$Seconds, [int]$Tracks, [bool]$JudgeDrops, [string]$File) {
    $c = $r.cycles | Select-Object -First 1
    $exp = $Fps * $Seconds
    Add-MfCheck "$Id/exit" ($r.exit -eq 0 -and $c -and $c.finalized) "exit $($r.exit), finalized=$($c.finalized), fault=$($c.fault)"
    if (-not $c) { return }
    Add-MfCheck "$Id/frames" ($c.frames_written -eq $exp -and $c.frames_expected -eq $exp) "written $($c.frames_written) of $exp"
    Add-MfCheck "$Id/accounting" (($c.frames_written - $c.frames_duplicated) -eq ($c.frames_offered - $c.frames_dropped_in_queue)) "written $($c.frames_written) - duplicated $($c.frames_duplicated) = offered $($c.frames_offered) - dropped $($c.frames_dropped_in_queue)"
    if ($JudgeDrops) { Add-MfCheck "$Id/drops" ($c.frames_dropped_in_queue -le [math]::Ceiling($exp * 0.01)) "dropped $($c.frames_dropped_in_queue) of $exp (limit 1 %)" }
    else { Add-MfVerdict "$Id/drops" 'PASS' "reported only: dropped $($c.frames_dropped_in_queue) of $exp, duplicated $($c.frames_duplicated), queue high water $($c.queue_high_water)" }
    $v = Invoke-MfVerify $File $Fps $exp $Tracks
    if ($v) { Add-MfVerdict "$Id/source-frames" 'PASS' "reported: source frames offered $($c.frames_offered), skipped (never produced) $($c.frames_skipped), dropped in queue $($c.frames_dropped_in_queue), duplicated to fill gaps $($c.frames_duplicated), written $($c.frames_written); in the FILE: distinct source pictures $($v.distinct) of $exp (last index $($v.last_index), repeats $($v.repeats)) => source pictures missing from the file: $($exp - $v.distinct)" }
    if (-not $v) { Add-MfVerdict "$Id/verify" 'FAIL' 'the verification produced no result'; return }
    Add-MfCheck "$Id/verify" ($v.frames -eq $exp -and $v.unreadable -eq 0 -and $v.backwards -eq 0 -and $v.audio_tracks -eq $Tracks -and $v.clicks_matched -eq $v.clicks -and $v.clicks -gt 0 -and $v.worst_av_offset_ms -le 12.0) ("frames $($v.frames), unreadable $($v.unreadable), backwards $($v.backwards), repeats $($v.repeats), gaps $($v.gaps), audio tracks $($v.audio_tracks), clicks $($v.clicks_matched)/$($v.clicks), worst A/V offset $($v.worst_av_offset_ms) ms")
    $v
}

function Test-MfGpu([string]$Id, $r) {
    if (-not $r.gpu_encode_available) { Add-MfVerdict "$Id/gpu" 'BLOCKED' 'the GPU engine counter of the helper was not available'; return }
    Add-MfCheck "$Id/gpu" ($r.gpu_encode_max_percent -gt 0) "video-encode engine of the helper: max $($r.gpu_encode_max_percent) %, mean $($r.gpu_encode_mean_percent) %"
}

$results = [ordered]@{}
# ---- REC-SYN-01 ----
$d1 = Join-Path $work 'syn01'
$r1 = Invoke-MfRecord 'syn01' @('record', '--ffmpeg', "`"$ffmpeg`"", '--out', "`"$d1`"", '--seconds', "$ShortSeconds", '--width', '1280', '--height', '720', '--fps', '30', '--kbps', '6000', '--encoder', 'nvenc', '--tracks', '2', '--paced', '--queue', '8')
$v1 = Test-MfFunctional 'REC-SYN-01' $r1 30 $ShortSeconds 2 $true (Join-Path $d1 'seg-000000.mp4')
Test-MfGpu 'REC-SYN-01' $r1
$results['syn01'] = $r1; $results['syn01_verify'] = $v1
# ---- REC-SYN-02 ----
$d2 = Join-Path $work 'syn02'
$r2 = Invoke-MfRecord 'syn02' @('record', '--ffmpeg', "`"$ffmpeg`"", '--out', "`"$d2`"", '--seconds', "$ShortSeconds", '--width', '1920', '--height', '1080', '--fps', '60', '--kbps', '16000', '--encoder', 'nvenc', '--tracks', '2', '--paced', '--queue', '8')
$v2 = Test-MfFunctional 'REC-SYN-02' $r2 60 $ShortSeconds 2 $false (Join-Path $d2 'seg-000000.mp4')
Test-MfGpu 'REC-SYN-02' $r2
$results['syn02'] = $r2; $results['syn02_verify'] = $v2
# ---- REC-SYN-03 ----
$d3 = Join-Path $work 'syn03'
$r3 = Invoke-MfRecord 'syn03' @('record', '--ffmpeg', "`"$ffmpeg`"", '--out', "`"$d3`"", '--seconds', '2', '--width', '640', '--height', '360', '--fps', '30', '--kbps', '2000', '--encoder', 'nvenc', '--tracks', '2', '--paced', '--cycles', "$Cycles")
$ok3 = @($r3.cycles | Where-Object { $_.finalized -and -not $_.fault }).Count
Add-MfCheck 'REC-SYN-03/cycles' ($r3.exit -eq 0 -and $ok3 -eq $Cycles) "$ok3 of $Cycles cycles finalized, exit $($r3.exit)"
$base = $r3.samples_series | Where-Object { $_.t -ge 10 } | Select-Object -First 1; $end = $r3.samples_series | Where-Object { $_.handles -gt 0 -and $null -ne $_.priv } | Select-Object -Last 1   # last sample of a LIVE process (rec-g1 took the empty sample taken after the exit)
if ($base -and $end) {
    Add-MfCheck 'REC-SYN-03/handles' ($end.handles -le $base.handles + 5) "$($base.handles) -> $($end.handles)"
    Add-MfCheck 'REC-SYN-03/threads' ($end.threads -le $base.threads + 2) "$($base.threads) -> $($end.threads)"
    $g = [math]::Round(($end.priv - $base.priv) / 1MB, 2)
    Add-MfCheck 'REC-SYN-03/memory' ($g -le 10.0) "private bytes growth after the baseline: $g MiB"
} else { Add-MfVerdict 'REC-SYN-03/handles' 'FAIL' 'no baseline sample (the run was shorter than 10 s)' }
Add-MfCheck 'REC-SYN-03/children' ($r3.children_left_running -eq 0) "child processes of the recorder still running after it ended: $($r3.children_left_running)"
$results['syn03'] = $r3
# ---- REC-SYN-04 ----
$d4 = Join-Path $work 'syn04'
$r4 = Invoke-MfRecord 'syn04' @('record', '--ffmpeg', "`"$ffmpeg`"", '--out', "`"$d4`"", '--seconds', "$LongSeconds", '--width', '1280', '--height', '720', '--fps', '30', '--kbps', '6000', '--encoder', 'nvenc', '--tracks', '2', '--paced', '--queue', '8')
$v4 = Test-MfFunctional 'REC-SYN-04' $r4 30 $LongSeconds 2 $true (Join-Path $d4 'seg-000000.mp4')
# the slopes use only the steady part: from 30 s until 10 s before the end, and (helper) only samples where the helper process exists
$steady = @($r4.samples_series | Where-Object { $_.t -le ($r4.wall_s - 10) })
$sr = Get-MfSlopeMiBPerMin $steady 'priv' 30; $sh = Get-MfSlopeMiBPerMin @($steady | Where-Object { $_.kids -gt 0 }) 'kpriv' 30
if ($null -ne $sr) { Add-MfCheck 'REC-SYN-04/recorder-memory-slope' ($sr -le 2.0) "$sr MiB/min after 30 s" } else { Add-MfVerdict 'REC-SYN-04/recorder-memory-slope' 'FAIL' 'too few samples' }
if ($null -ne $sh) { Add-MfCheck 'REC-SYN-04/helper-memory-slope' ($sh -le 5.0) "$sh MiB/min after 30 s" } else { Add-MfVerdict 'REC-SYN-04/helper-memory-slope' 'FAIL' 'too few samples' }
$b4 = $r4.samples_series | Where-Object { $_.t -ge 10 } | Select-Object -First 1; $e4 = $r4.samples_series | Where-Object { $_.handles -gt 0 -and $null -ne $_.priv } | Select-Object -Last 1
if ($b4 -and $e4) { Add-MfCheck 'REC-SYN-04/handles' ($e4.handles -le $b4.handles + 5) "$($b4.handles) -> $($e4.handles)" }
Test-MfGpu 'REC-SYN-04' $r4
$results['syn04'] = $r4; $results['syn04_verify'] = $v4

$hashes = Get-ChildItem -LiteralPath $ff.DirectoryName -File | Sort-Object Name | ForEach-Object { "$($_.Name):$((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.Substring(0,16))" }
$doc = [ordered]@{
    task = 'task026'; generation = $Generation; created = (Get-Date).ToString('s'); cores = $cores
    recorder_sha256 = (Get-FileHash -LiteralPath $tool -Algorithm SHA256).Hash
    ffmpeg_dir_files_sha256_prefix = $hashes
    parameters = [ordered]@{ short_seconds = $ShortSeconds; long_seconds = $LongSeconds; cycles = $Cycles }
    verdicts = $verdicts
    pass = @($verdicts | Where-Object status -eq 'PASS').Count; fail = @($verdicts | Where-Object status -eq 'FAIL').Count; blocked = @($verdicts | Where-Object status -eq 'BLOCKED').Count
    results = $results
}
$doc | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Out -Encoding utf8
$verdicts | Format-Table id, status, detail -AutoSize -Wrap | Out-String -Width 220
"PASS=$($doc.pass) FAIL=$($doc.fail) BLOCKED=$($doc.blocked)  result: $Out"
if ($doc.fail -gt 0) { exit 1 }
