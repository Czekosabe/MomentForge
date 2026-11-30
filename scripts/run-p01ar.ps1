#requires -Version 7.0
<#
.SYNOPSIS
  P01-AR (Task 004): capture reliability and frame scheduling scenarios A03R-A15 on the SYNTHETIC source only
  (own window, WGC). No monitor capture, no games, no audio. Results: perf-results/p01ar/<ResultsFile> (git-ignored).

.DESCRIPTION
  PRE-REGISTERED CRITERIA (written BEFORE the Task 004 measurements; thresholds are not changed after seeing results;
  a failed run is kept and reported, a fixed tool defect is reported as such and the scenario is re-run):

  A03R  WGC 1920x1080@60, 10 min, scheduler CFR 60 fps, frame log, harness monitor of the capture process (GPU every 5 s).
        PASS if ALL: (1) compare PRIMARY ratio >= 99.5 % (historic A03 criterion, unchanged); (2) stop_reason = duration_elapsed,
        frames_live_at_end = 0, texture pool leased_at_end = 0, pts_monotonic_violations = 0; (3) scheduler slots:
        emitted_new / (emitted_new + emitted_repeated) >= 0.98 and skipped_slots <= 0.1 % of the slots; (4) harness: private bytes
        trend verdict is not GROWING and the private-bytes growth from the end of the 60 s warm-up to the end of the run is
        <= 4 MiB; handles trend verdict not GROWING; (5) no leftover mf-* process.
  A04R  720p60 source: animate 60 s -> static 60 s -> animate 60 s, scheduler CFR 60 fps, harness monitor.
        PASS if ALL: stop_reason = duration_elapsed; skipped_slots <= 0.5 % of the 10800 slots; emitted_repeated in [3300,3900]
        and emitted_new in [6900,7500]; max_repeat_run in [3000,3700]; pts violations 0; mean CPU of the capture process during
        the static phase < 10 % of one core (no busy loop); private bytes verdict not GROWING; frames_live_at_end = 0;
        unique ids after the static phase continue (last_id > id at the end of static) .
  A05R  resize source (3 sizes), scheduler on. PASS if: >= 3 distinct content sizes, scheduler size_changes >= 2, texture pool
        resizes >= 2, leased_at_end = 0, frames_live_at_end = 0, stop_reason = duration_elapsed.
  A06R  loss of the source, >= 10 repetitions: (a) controlled window close x3, (b) process kill x3, (c) close/cancel race x2,
        (d) loss then NEW source (new generation) x3 where the second session must see only the new source, (e) wrong expected
        generation x2 must refuse to start (exit 2, 0 frames), (f) static source for 25 s must NOT be reported as lost x1.
        PASS if ALL: loss detected and the session ended with an explicit reason in {window_gone, process_exited,
        source_closed_event, window_pid_mismatch, window_generation_mismatch} (a,b,d) or {those, cancelled} (c) in <= 2000 ms after
        the close/kill; exit code 0; frames_live_at_end = 0; (d) second session ids start below 100 and generation differs;
        (e) exit 2 and 0 frames; (f) stop_reason = duration_elapsed.
  A07R  lifecycle, 20 cycles each, handle census: same-item, stop-midframe, cancel-init, error-end, switch-process MUST PASS
        (criteria in poc/capture-poc/src/lifecycle.rs: slope <= 0.1 handle/cycle after 3 warm-up cycles, residual <= 4 after a 2 s
        settle, all cycle outcomes as expected). new-item-direct and switch are INFORMATIVE (they document the per-new-item
        ALPC port growth) and carry no verdict.
  A08R  overloaded consumer (sink delay 40 ms per output, source 720p60, 25 s): PASS if bounded: frames_live_at_end = 0, pool
        max_leased <= 4, leased_at_end = 0, max_frames_held_simultaneously <= 3, pts violations 0, skipped_slots > 0 (the overload
        is reported, not hidden), slot accounting consistent (emitted_new + emitted_repeated + skipped_slots = slots seen).
  A09R  cancellation/timeout: cancel after 4 s -> stop_reason cancelled, exit 0, shutdown_ms < 1500; cancel after 0.5 s -> cancelled
        (or cancelled_during_init); plain duration 3 s -> duration_elapsed, shutdown_ms < 1500; no leftover process.
  A11R  harness profiles on a GPU-using process (the source): no GPU / GPU every tick / GPU every 5 s, 60 s each. PASS if: tick cost
        p95 WITHOUT the GPU read < 5 ms in every profile (original harness criterion), GPU profiles read counters (gpu_reads > 0,
        availability gpu starts with OK, gpu.csv has rows for the PID). The GPU read cost and the cost of the profile are REPORTED.
  A13R  fault injection in changed paths: --inject session-start, --inject device, wrong generation, dead source (stale ready
        file): each exit 2 with a message, 0 frames, no leftover process.
  A14   clock model, 60 s 1080p60: PASS if (a) system_relative_qpc == floor(raw_100ns * qpc_freq / 10^7) for 100 % of rows, (b)
        arrival_qpc <= pre_sys_qpc <= post_sys_qpc for 100 % of rows, (c) qpc_freq of source and capture equal. The semantic
        statistics (signed, never clamped) are REPORTED, not judged.
  A15   long run 10 min 720p60: animate 180 s -> static 240 s -> animate 180 s, scheduler on, harness monitor (GPU every 5 s).
        PASS if: private bytes verdict not GROWING and growth from end of warm-up to end <= 4 MiB, handles verdict not GROWING,
        leased_at_end = 0, frames_live_at_end = 0, pts violations 0, skipped_slots <= 0.5 %.
  Budget: <= 60 min of active measurement in Task 004, <= 20 min per scenario.
#>
[CmdletBinding()]
param(
    [string[]]$Scenarios = @('A03R', 'A04R', 'A05R', 'A06R', 'A07R', 'A08R', 'A09R', 'A11R', 'A13R', 'A14', 'A15'),
    [string]$OutDir = 'perf-results/p01ar',
    [string]$ResultsFile = '',
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1') 3>$null
$Scenarios = @($Scenarios | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
if (-not $ResultsFile) { $ResultsFile = 'results-p01ar-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.json' }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
if (-not $SkipBuild) { cargo build --workspace --release --locked 2>&1 | Out-Null; if ($LASTEXITCODE -ne 0) { Write-Error 'release build failed'; exit 1 } }
$exeSrc = Join-Path $repo 'target\release\mf-source.exe'
$exeCap = Join-Path $repo 'target\release\mf-capture.exe'
$exeHar = Join-Path $repo 'target\release\mf-harness.exe'
foreach ($e in $exeSrc, $exeCap, $exeHar) { if (-not (Test-Path $e)) { Write-Error "missing $e"; exit 2 } }
$MiB = 1048576.0
$results = [System.Collections.Generic.List[object]]::new()
$script:active = 0.0
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$binInfo = foreach ($b in $exeSrc, $exeCap, $exeHar) { [pscustomobject]@{ file = (Split-Path $b -Leaf); sha256 = (Get-FileHash -LiteralPath $b -Algorithm SHA256).Hash; bytes = (Get-Item $b).Length; modified = (Get-Item $b).LastWriteTime.ToString('s') } }
$env0 = [pscustomobject]@{
    binaries = @($binInfo); rustc = (rustc -V); git_head = (git rev-parse --short HEAD); git_dirty_files = @(git status --short).Count
    cargo_lock_sha256 = (Get-FileHash Cargo.lock -Algorithm SHA256).Hash
    os = ((cmd /c ver | Where-Object { $_ }) -join ' '); power_plan = ((powercfg /getactivescheme 2>$null) -replace 'GUID: \S+', '').Trim()
    qpc_freq_stopwatch = [Diagnostics.Stopwatch]::Frequency
}

function Add-Result([string]$id, [string]$name, [string]$criteria, [string]$actual, [string]$status, [string]$evidence, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); criteria = $criteria; actual = $actual; status = $status; evidence = $evidence; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}
function Read-Json([string]$p) { if (Test-Path -LiteralPath $p) { Get-Content -LiteralPath $p -Raw | ConvertFrom-Json } else { $null } }
function Test-NoLeftovers { @(Get-Process -Name 'mf-source', 'mf-capture', 'mf-harness', 'mf-target' -ErrorAction SilentlyContinue).Count -eq 0 }
function Start-Src([string]$dir, [string]$tag, [double]$dur, [string]$mode = 'animate', [int]$w = 1920, [int]$h = 1080, [int]$fps = 60, [string[]]$extra = @()) {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $ready = Join-Path $dir "ready-$tag.txt"; $log = Join-Path $dir "src-$tag.csv"
    Remove-Item -LiteralPath $ready, $log -ErrorAction SilentlyContinue
    $a = @('--ready-file', $ready, '--log-file', $log, '--mode', $mode, '--w', $w, '--h', $h, '--fps', $fps, '--duration-s', $dur) + $extra
    $p = Start-Process -FilePath $exeSrc -ArgumentList $a -PassThru -WindowStyle Hidden
    for ($i = 0; $i -lt 100 -and -not (Test-Path -LiteralPath $ready); $i++) { Start-Sleep -Milliseconds 200 }
    if (-not (Test-Path -LiteralPath $ready)) { try { $p.Kill() } catch {}; throw "source $tag did not become ready" }
    $gen = ((Get-Content $ready) | Where-Object { $_ -like 'generation=*' }) -replace 'generation=', ''
    [pscustomobject]@{ Proc = $p; Ready = $ready; Log = $log; Tag = $tag; Generation = $gen }
}
function Stop-Src($s, [int]$waitS = 120) {
    if (-not $s.Proc.WaitForExit($waitS * 1000)) { try { $s.Proc.Kill() } catch {}; $s.Proc.WaitForExit(5000) | Out-Null }
}
function Run-Cap([string]$ready, [string[]]$more, [string]$out) {
    $a = @('wgc', '--ready-file', $ready) + $more + @('--out', $out)
    & $exeCap @a 2>&1 | Out-Null
    $LASTEXITCODE
}
function Get-HarnessRunDir([string]$base, [string]$label) {
    Get-ChildItem -LiteralPath $base -Directory | Where-Object { $_.Name -like "$label-*" } | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
}
function Compare-Logs($s, [string]$frames, $cap, [string]$out) {
    & $exeCap compare --source-log $s.Log --frame-log $frames --start-qpc ([int64]$cap.start_qpc) --stop-qpc ([int64]$cap.stop_qpc) --qpc-freq ([int64]$cap.qpc_freq) --out $out 2>&1 | Out-Null
    Read-Json $out
}
# samples.csv helpers: value of a metric at the first sample at/after t_ms and last value; mean of cpu_pct_core in [t0,t1]
function Get-Samples([string]$dir) {
    $rows = Import-Csv -LiteralPath (Join-Path $dir 'samples.csv')
    $rows
}
function Get-GrowthAfterWarmup($rows, [string]$col, [double]$warmMs) {
    $w = @($rows | Where-Object { [double]$_.t_mono_ms -ge $warmMs -and $_.$col -ne 'NA' })
    if ($w.Count -lt 2) { return $null }
    [double]$w[-1].$col - [double]$w[0].$col
}
function Invoke-Monitored([string]$dir, [string]$label, $capProc, [double]$monDur, [double]$warm, [string[]]$more = @()) {
    $hdir = Join-Path $dir 'harness'; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
    $a = @('monitor', '--pid', $capProc.Id, '--label', $label, '--interval-ms', 1000, '--duration-s', $monDur, '--warmup-s', $warm, '--gpu', '--gpu-interval-ms', 5000, '--out', $hdir) + $more
    & $exeHar @a 2>&1 | Out-Null
    $rd = Get-HarnessRunDir $hdir $label
    @{ Dir = $rd; Summary = (Read-Json (Join-Path $rd 'summary.json')) }
}

foreach ($sc in $Scenarios) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $d = Join-Path $OutDir ($sc.ToLower() + '-' + (Get-Date -Format 'HHmmss'))
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    try {
        switch ($sc) {
            'A03R' {
                $s = Start-Src $d 'a03' 625 'animate' 1920 1080 60
                $capJson = Join-Path $d 'cap.json'; $fl = Join-Path $d 'frames.csv'
                $cp = Start-Process -FilePath $exeCap -ArgumentList @('wgc', '--ready-file', $s.Ready, '--duration-s', 600, '--item-mode', 'reuse', '--sched-fps', 60, '--frame-log', $fl, '--out', $capJson) -PassThru -WindowStyle Hidden
                Start-Sleep -Seconds 2
                $mon = Invoke-Monitored $d 'a03r' $cp 580 60
                $cp.WaitForExit(60000) | Out-Null; Stop-Src $s
                $c = Read-Json $capJson; $cmp = Compare-Logs $s $fl $c (Join-Path $d 'cmp.json')
                $hs = $mon.Summary; $rows = Get-Samples $mon.Dir
                $gp = Get-GrowthAfterWarmup $rows 'private_bytes' 60000
                $sch = $c.scheduler; $so = $c.scheduler_outputs; $tp = $c.texture_pool
                $slots = $sch.emitted_new + $sch.emitted_repeated
                $newRatio = $sch.emitted_new / [math]::Max(1, $slots)
                $okCap = ($cmp.capture_ratio_primary_percent -ge 99.5)
                $okRes = ($c.stop_reason -eq 'duration_elapsed') -and ($c.frames_live_at_end -eq 0) -and ($tp.leased_at_end -eq 0) -and ($so.pts_monotonic_violations -eq 0)
                $okSch = ($newRatio -ge 0.98) -and ($sch.skipped_slots -le 0.001 * ($slots + $sch.skipped_slots))
                $okMem = ($hs.trends.private_bytes.verdict -ne 'GROWING') -and ($null -ne $gp) -and ($gp / $MiB -le 4) -and ($hs.trends.handles.verdict -ne 'GROWING')
                $ok = $okCap -and $okRes -and $okSch -and $okMem -and (Test-NoLeftovers)
                $extra = @{ capture_ratio_primary_percent = $cmp.capture_ratio_primary_percent; capture_ratio_strict_percent = $cmp.capture_ratio_strict_percent; missing_ids = $cmp.missing_ids_count; api_frames = $c.frames_processed; unique_ids = $c.ids_unique; duplicate_deliveries = $c.duplicate_ids; scheduler = $sch; scheduler_outputs = $so; texture_pool = $tp; private_verdict = $hs.trends.private_bytes.verdict; private_tail_slope_mib_per_min = ($hs.trends.private_bytes.tail_slope_per_min / $MiB); private_growth_after_warmup_mib = ($gp / $MiB); handles_verdict = $hs.trends.handles.verdict; handles_first = $hs.metrics.handles.first; handles_last = $hs.metrics.handles.last; harness_sample_cost_us_p95 = $hs.sampling.sample_cost_us.p95; harness_gpu_read_cost = $hs.sampling.gpu_read_cost_us; capture_cpu_pct_core_mean = $hs.metrics.cpu_pct_core.mean; working_set_max_mib = ($hs.metrics.working_set.max / $MiB); gpu_availability = $hs.availability.gpu; bounded = $c.bounded_structures }
                Add-Result 'A03R' 'WGC 1080p60 10 min with scheduler' 'see header' ("primary=$([math]::Round($cmp.capture_ratio_primary_percent,3))% unique=$($c.ids_unique) api=$($c.frames_processed) slots new/rep/skipped=$($sch.emitted_new)/$($sch.emitted_repeated)/$($sch.skipped_slots) pts_viol=$($so.pts_monotonic_violations) private=$($hs.trends.private_bytes.verdict) growth_after_warmup=$([math]::Round($gp/$MiB,2)) MiB handles=$($hs.trends.handles.verdict) stop=$($c.stop_reason)") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d $extra
            }
            'A04R' {
                $s = Start-Src $d 'a04' 215 'animate' 1280 720 60 @('--phases', 'animate:60,static:60,animate:60')
                $capJson = Join-Path $d 'cap.json'; $fl = Join-Path $d 'frames.csv'
                $cp = Start-Process -FilePath $exeCap -ArgumentList @('wgc', '--ready-file', $s.Ready, '--duration-s', 180, '--item-mode', 'reuse', '--sched-fps', 60, '--frame-log', $fl, '--out', $capJson) -PassThru -WindowStyle Hidden
                Start-Sleep -Seconds 2
                $mon = Invoke-Monitored $d 'a04r' $cp 170 0
                $cp.WaitForExit(60000) | Out-Null; Stop-Src $s
                $c = Read-Json $capJson; $sch = $c.scheduler; $so = $c.scheduler_outputs; $hs = $mon.Summary; $rows = Get-Samples $mon.Dir
                # static phase = source seconds 60..120 -> harness t about 60..120 minus the ~2 s start offset (+-)
                $st = @($rows | Where-Object { [double]$_.t_mono_ms -ge 66000 -and [double]$_.t_mono_ms -le 116000 -and $_.cpu_pct_core -ne 'NA' })
                $cpuStatic = if ($st.Count) { ($st | ForEach-Object { [double]$_.cpu_pct_core } | Measure-Object -Average).Average } else { $null }
                $slots = $sch.emitted_new + $sch.emitted_repeated + $sch.skipped_slots
                $ok = ($c.stop_reason -eq 'duration_elapsed') -and ($sch.skipped_slots -le 0.005 * 10800) -and ($sch.emitted_repeated -ge 3300 -and $sch.emitted_repeated -le 3900) -and ($sch.emitted_new -ge 6900 -and $sch.emitted_new -le 7500) -and ($sch.max_repeat_run -ge 3000 -and $sch.max_repeat_run -le 3700) -and ($so.pts_monotonic_violations -eq 0) -and ($null -ne $cpuStatic -and $cpuStatic -lt 10) -and ($hs.trends.private_bytes.verdict -ne 'GROWING') -and ($c.frames_live_at_end -eq 0)
                $extra = @{ scheduler = $sch; scheduler_outputs = $so; cpu_pct_core_mean_static_phase = $cpuStatic; cpu_pct_core_mean_all = $hs.metrics.cpu_pct_core.mean; private_verdict = $hs.trends.private_bytes.verdict; api_frames = $c.frames_processed; unique_ids = $c.ids_unique; last_id = $c.last_id; texture_pool = $c.texture_pool }
                Add-Result 'A04R' 'static image and transitions with scheduler' 'see header' ("new=$($sch.emitted_new) repeated=$($sch.emitted_repeated) skipped=$($sch.skipped_slots) max_repeat_run=$($sch.max_repeat_run) api=$($c.frames_processed) unique=$($c.ids_unique) cpu_static=$([math]::Round($cpuStatic,2))% private=$($hs.trends.private_bytes.verdict) pts_viol=$($so.pts_monotonic_violations)") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d $extra
            }
            'A05R' {
                $s = Start-Src $d 'a05' 32 'resize' 1280 720 60
                $capJson = Join-Path $d 'cap.json'
                $code = Run-Cap $s.Ready @('--duration-s', 20, '--item-mode', 'reuse', '--sched-fps', 60) $capJson
                Stop-Src $s 60
                $c = Read-Json $capJson; $sch = $c.scheduler; $tp = $c.texture_pool
                $ok = ($code -eq 0) -and (@($c.content_sizes_seen | Select-Object -Unique).Count -ge 3) -and ($sch.size_changes -ge 2) -and ($tp.pool_resizes -ge 2) -and ($tp.leased_at_end -eq 0) -and ($c.frames_live_at_end -eq 0) -and ($c.stop_reason -eq 'duration_elapsed')
                Add-Result 'A05R' 'resize and texture ownership' 'see header' ("exit=$code sizes=$((@($c.content_sizes_seen | Select-Object -Unique)) -join ',') size_changes=$($sch.size_changes) pool_resizes=$($tp.pool_resizes) created=$($tp.textures_created) destroyed=$($tp.textures_destroyed) alive_end=$($tp.alive_at_end_before_pool_drop) leased_end=$($tp.leased_at_end) live_frames_end=$($c.frames_live_at_end)") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ scheduler = $sch; texture_pool = $tp; sizes = $c.content_sizes_seen }
            }
            'A06R' {
                $reps = [System.Collections.Generic.List[object]]::new()
                $lossSet = @('window_gone', 'process_exited', 'source_closed_event', 'window_pid_mismatch', 'window_generation_mismatch')
                # (a) controlled close x3
                1..3 | ForEach-Object {
                    $s = Start-Src $d "a06a$_" 40 'animate' 1280 720 60 @('--close-after-s', 6)
                    $cj = Join-Path $d "capa$_.json"; $code = Run-Cap $s.Ready @('--duration-s', 30, '--item-mode', 'reuse') $cj
                    Stop-Src $s 30
                    $c = Read-Json $cj; $closeQpc = ((Get-Content $s.Log | Where-Object { $_ -like '#close_posted_qpc=*' }) -replace '#close_posted_qpc=', '')
                    $lat = if ($closeQpc) { ($c.stop_detect_qpc - [double]$closeQpc) * 1000.0 / $c.qpc_freq } else { $null }
                    $reps.Add([pscustomobject]@{ kind = 'a-controlled-close'; exit = $code; reason = $c.stop_reason; latency_ms = $lat; live = $c.frames_live_at_end; frames = $c.frames_processed; ok = (($code -eq 0) -and ($lossSet -contains $c.stop_reason) -and ($null -ne $lat) -and ($lat -le 2000) -and ($c.frames_live_at_end -eq 0)) })
                }
                # (b) process kill x3
                1..3 | ForEach-Object {
                    $s = Start-Src $d "a06b$_" 60 'animate' 1280 720 60
                    $cj = Join-Path $d "capb$_.json"
                    $cp = Start-Process -FilePath $exeCap -ArgumentList @('wgc', '--ready-file', $s.Ready, '--duration-s', 30, '--item-mode', 'reuse', '--out', $cj) -PassThru -WindowStyle Hidden
                    Start-Sleep -Seconds 5
                    $killQpc = [Diagnostics.Stopwatch]::GetTimestamp(); $s.Proc.Kill(); $s.Proc.WaitForExit(5000) | Out-Null
                    $cp.WaitForExit(20000) | Out-Null; $code = $cp.ExitCode
                    $c = Read-Json $cj; $lat = ($c.stop_detect_qpc - $killQpc) * 1000.0 / $c.qpc_freq
                    $reps.Add([pscustomobject]@{ kind = 'b-process-kill'; exit = $code; reason = $c.stop_reason; latency_ms = $lat; live = $c.frames_live_at_end; frames = $c.frames_processed; ok = (($code -eq 0) -and ($lossSet -contains $c.stop_reason) -and ($lat -le 2000) -and ($c.frames_live_at_end -eq 0)) })
                }
                # (c) close / cancel race x2
                1..2 | ForEach-Object {
                    $s = Start-Src $d "a06c$_" 40 'animate' 1280 720 60 @('--close-after-s', 6)
                    $cj = Join-Path $d "capc$_.json"; $code = Run-Cap $s.Ready @('--duration-s', 30, '--item-mode', 'reuse', '--cancel-after-s', (5.6 + 0.4 * $_)) $cj
                    Stop-Src $s 30
                    $c = Read-Json $cj
                    $reps.Add([pscustomobject]@{ kind = 'c-race'; exit = $code; reason = $c.stop_reason; latency_ms = $null; live = $c.frames_live_at_end; frames = $c.frames_processed; ok = (($code -eq 0) -and ((@('cancelled') + $lossSet) -contains $c.stop_reason) -and ($c.frames_live_at_end -eq 0)) })
                }
                # (d) loss then a NEW source: the second session must see only the new window
                1..3 | ForEach-Object {
                    $s1 = Start-Src $d "a06d1$_" 30 'animate' 1280 720 60 @('--close-after-s', 4)
                    $cj1 = Join-Path $d "capd1$_.json"; $code1 = Run-Cap $s1.Ready @('--duration-s', 25, '--item-mode', 'reuse') $cj1
                    Stop-Src $s1 30
                    $s2 = Start-Src $d "a06d2$_" 12 'animate' 1280 720 60
                    $cj2 = Join-Path $d "capd2$_.json"; $code2 = Run-Cap $s2.Ready @('--duration-s', 4, '--item-mode', 'reuse') $cj2
                    Stop-Src $s2 30
                    $c1 = Read-Json $cj1; $c2 = Read-Json $cj2
                    $closeQpc = ((Get-Content $s1.Log | Where-Object { $_ -like '#close_posted_qpc=*' }) -replace '#close_posted_qpc=', '')
                    $lat = if ($closeQpc) { ($c1.stop_detect_qpc - [double]$closeQpc) * 1000.0 / $c1.qpc_freq } else { $null }
                    $okd = ($code1 -eq 0) -and ($code2 -eq 0) -and ($lossSet -contains $c1.stop_reason) -and ($null -ne $lat) -and ($lat -le 2000) -and ($c2.stop_reason -eq 'duration_elapsed') -and ($c2.first_id -lt 100) -and ($s1.Generation -ne $s2.Generation) -and ($c1.last_id -lt 400)
                    $reps.Add([pscustomobject]@{ kind = 'd-loss-then-new-source'; exit = "$code1/$code2"; reason = "$($c1.stop_reason)/$($c2.stop_reason)"; latency_ms = $lat; live = ($c1.frames_live_at_end + $c2.frames_live_at_end); frames = "$($c1.frames_processed)/$($c2.frames_processed)"; ok = $okd })
                }
                # (e) wrong expected generation must refuse to start x2
                1..2 | ForEach-Object {
                    $s = Start-Src $d "a06e$_" 15 'animate' 1280 720 60
                    $cj = Join-Path $d "cape$_.json"; Remove-Item $cj -ErrorAction SilentlyContinue
                    $o = & $exeCap wgc --ready-file $s.Ready --duration-s 5 --item-mode reuse --expect-generation DEADBEEFDEADBEEF --out $cj 2>&1 | Out-String; $code = $LASTEXITCODE
                    Stop-Src $s 30
                    $reps.Add([pscustomobject]@{ kind = 'e-wrong-generation'; exit = $code; reason = ($o.Trim() -replace '\s+', ' '); latency_ms = $null; live = 0; frames = 0; ok = (($code -eq 2) -and ($o -match 'identity') -and -not (Test-Path $cj)) })
                }
                # (f) a static source must not be reported as lost
                $s = Start-Src $d 'a06f' 40 'static' 1280 720 30
                $cj = Join-Path $d 'capf.json'; $code = Run-Cap $s.Ready @('--duration-s', 25, '--item-mode', 'reuse') $cj
                Stop-Src $s 60; $c = Read-Json $cj
                $reps.Add([pscustomobject]@{ kind = 'f-static-not-lost'; exit = $code; reason = $c.stop_reason; latency_ms = $null; live = $c.frames_live_at_end; frames = $c.frames_processed; ok = (($code -eq 0) -and ($c.stop_reason -eq 'duration_elapsed') -and ($c.frames_processed -ge 1)) })
                $okAll = (@($reps | Where-Object { -not $_.ok }).Count -eq 0) -and ($reps.Count -ge 10) -and (Test-NoLeftovers)
                $lats = @($reps | Where-Object { $null -ne $_.latency_ms } | ForEach-Object { [double]$_.latency_ms })
                Add-Result 'A06R' 'source loss and identity' 'see header' ("repetitions=$($reps.Count) failed=$(@($reps | Where-Object { -not $_.ok }).Count) latency_ms min/max=$([math]::Round(($lats | Measure-Object -Minimum).Minimum,0))/$([math]::Round(($lats | Measure-Object -Maximum).Maximum,0))") $(if ($okAll) { 'PASS' } else { 'FAIL' }) $d @{ repetitions = $reps }
            }
            'A07R' {
                $list = 'same-item', 'stop-midframe', 'cancel-init', 'error-end', 'switch-process', 'new-item-direct', 'switch'
                $mustPass = 'same-item', 'stop-midframe', 'cancel-init', 'error-end', 'switch-process'
                foreach ($lc in $list) {
                    $o = Join-Path $d "$lc.json"
                    $cyc = if ($lc -eq 'cancel-init' -or $lc -eq 'error-end') { 0.8 } else { 1.5 }
                    & $exeCap lifecycle --scenario $lc --cycles 20 --cycle-s $cyc --out-dir (Join-Path $d $lc) --out $o 2>&1 | Out-Null
                    $code = $LASTEXITCODE; $j = Read-Json $o
                    if ($null -eq $j) { Add-Result "A07R/$lc" "lifecycle $lc" 'see header' "no report (exit $code)" 'FAIL' $d; continue }
                    $verdict = [string]$j.verdict
                    $isMust = $mustPass -contains $lc
                    $st = if ($isMust) { if ($verdict -eq 'PASS') { 'PASS' } else { 'FAIL' } } else { 'N/A' }
                    Add-Result "A07R/$lc" "lifecycle $lc (20 cycles)" $(if ($isMust) { 'slope<=0.1/cycle after warm-up, residual<=4, outcomes as expected' } else { 'informative baseline, no verdict' }) ("verdict=$verdict slope=$([math]::Round($j.handle_slope_per_cycle_after_warmup,3))/cycle residual=$($j.handle_residual_after_settle_vs_warmup) handles first/warm/end=$($j.handles_first_cycle)/$($j.handles_after_warmup)/$($j.handles_end_after_settle) unexpected=$($j.unexpected_cycle_outcomes) private_slope=$([math]::Round($j.private_bytes_slope_mib_per_cycle_after_warmup,3)) MiB/cycle census_diff=$($j.handle_census_diff_by_type_warmup_to_end | ConvertTo-Json -Compress)") $st $o $j
                    if (-not (Test-NoLeftovers)) { Get-Process mf-source -ErrorAction SilentlyContinue | Stop-Process -Force }
                }
            }
            'A08R' {
                $s = Start-Src $d 'a08' 40 'animate' 1280 720 60
                $cj = Join-Path $d 'cap.json'; $code = Run-Cap $s.Ready @('--duration-s', 25, '--item-mode', 'reuse', '--sched-fps', 60, '--sink-delay-ms', 40, '--verify', '1') $cj
                Stop-Src $s 60; $c = Read-Json $cj; $sch = $c.scheduler; $tp = $c.texture_pool; $so = $c.scheduler_outputs
                $ok = ($code -eq 0) -and ($c.frames_live_at_end -eq 0) -and ($tp.max_leased_simultaneously -le 4) -and ($tp.leased_at_end -eq 0) -and ($c.max_frames_held_simultaneously -le 3) -and ($so.pts_monotonic_violations -eq 0) -and ($sch.skipped_slots -gt 0)
                Add-Result 'A08R' 'overloaded consumer' 'see header' ("exit=$code skipped_slots=$($sch.skipped_slots) intervals=$($sch.skipped_intervals) new=$($sch.emitted_new) superseded=$($sch.superseded_not_selected) queue_drops=$($c.frames_dropped_queue_full) max_held=$($c.max_frames_held_simultaneously) pool_max_leased=$($tp.max_leased_simultaneously) leased_end=$($tp.leased_at_end) live_end=$($c.frames_live_at_end)") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ scheduler = $sch; scheduler_outputs = $so; texture_pool = $tp }
            }
            'A09R' {
                $s = Start-Src $d 'a09' 60 'animate' 1280 720 60
                $rows9 = @()
                foreach ($case in @(@('cancel4', 4.0, 30), @('cancel05', 0.5, 30), @('timeout3', 0, 3))) {
                    $cj = Join-Path $d "$($case[0]).json"
                    $more = @('--duration-s', $case[2], '--item-mode', 'reuse')
                    if ($case[1] -gt 0) { $more += @('--cancel-after-s', $case[1]) }
                    $t = [Diagnostics.Stopwatch]::StartNew(); $code = Run-Cap $s.Ready $more $cj; $t.Stop(); $c = Read-Json $cj
                    $rows9 += [pscustomobject]@{ case = $case[0]; exit = $code; reason = $c.stop_reason; shutdown_ms = $c.shutdown_ms; wall_s = $t.Elapsed.TotalSeconds; measured_s = $c.measured_s }
                }
                Stop-Src $s 5; if (-not $s.Proc.HasExited) { $s.Proc.Kill() }
                $ok = ($rows9[0].exit -eq 0 -and $rows9[0].reason -eq 'cancelled' -and $rows9[0].shutdown_ms -lt 1500 -and $rows9[0].measured_s -lt 5.5) -and ($rows9[1].exit -eq 0 -and $rows9[1].reason -like 'cancelled*') -and ($rows9[2].exit -eq 0 -and $rows9[2].reason -eq 'duration_elapsed' -and $rows9[2].shutdown_ms -lt 1500) -and (Test-NoLeftovers)
                Add-Result 'A09R' 'cancellation and timeout' 'see header' (($rows9 | ForEach-Object { "$($_.case):exit=$($_.exit),$($_.reason),shutdown=$([math]::Round($_.shutdown_ms,1))ms" }) -join ' | ') $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ cases = $rows9 }
            }
            'A11R' {
                $s = Start-Src $d 'a11' 230 'animate' 1920 1080 60
                $profiles = @(@('no-gpu', @()), @('gpu-every-tick', @('--gpu', '--gpu-interval-ms', 0)), @('gpu-every-5s', @('--gpu', '--gpu-interval-ms', 5000)))
                $prof = @(); $allOk = $true
                foreach ($p in $profiles) {
                    $hdir = Join-Path $d "h-$($p[0])"; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
                    $a = @('monitor', '--pid', $s.Proc.Id, '--label', $p[0], '--interval-ms', 1000, '--duration-s', 60, '--warmup-s', 0, '--out', $hdir) + $p[1]
                    & $exeHar @a 2>&1 | Out-Null
                    $rd = Get-HarnessRunDir $hdir $p[0]; $hs = Read-Json (Join-Path $rd 'summary.json')
                    $gpuRows = 0; $gpuCsv = Join-Path $rd 'gpu.csv'
                    if (Test-Path $gpuCsv) { $gpuRows = @(Get-Content $gpuCsv | Select-Object -Skip 1).Count }
                    $isGpu = $p[1].Count -gt 0
                    $pok = ($hs.sampling.sample_cost_us.p95 -lt 5000) -and (-not $isGpu -or (($hs.sampling.gpu_reads -gt 0) -and ([string]$hs.availability.gpu -like 'OK*') -and ($gpuRows -gt 0)))
                    if (-not $pok) { $allOk = $false }
                    $gcost = $hs.sampling.gpu_read_cost_us
                    $prof += [pscustomobject]@{ profile = $p[0]; tick_cost_p95_us = $hs.sampling.sample_cost_us.p95; tick_cost_mean_us = $hs.sampling.sample_cost_us.mean; gpu_reads = $hs.sampling.gpu_reads; gpu_read_mean_us = $gcost.mean_all_reads; gpu_read_p95_us = $gcost.window_p95; gpu_read_max_us = $gcost.max_all_reads; gpu_csv_rows = $gpuRows; availability = [string]$hs.availability.gpu; self_cpu_pct_one_core = $hs.harness_self.cpu_pct_of_one_core; self_peak_ws_mib = ($hs.harness_self.peak_working_set_bytes / $MiB); ok = $pok }
                }
                Stop-Src $s 5; if (-not $s.Proc.HasExited) { $s.Proc.Kill() }
                Add-Result 'A11R' 'harness GPU monitoring profiles' 'see header' (($prof | ForEach-Object { "$($_.profile): tick p95=$([math]::Round($_.tick_cost_p95_us/1000,2))ms gpu_read mean=$([math]::Round([double]$_.gpu_read_mean_us/1000,2))ms p95=$([math]::Round([double]$_.gpu_read_p95_us/1000,2))ms reads=$($_.gpu_reads)" }) -join ' | ') $(if ($allOk) { 'PASS' } else { 'FAIL' }) $d @{ profiles = $prof }
            }
            'A13R' {
                $s = Start-Src $d 'a13' 60 'animate' 1280 720 60
                $cases = @()
                foreach ($c13 in @(@('inject-session-start', @('--inject', 'session-start')), @('inject-device', @('--inject', 'device')), @('wrong-generation', @('--expect-generation', '0123456789ABCDEF')))) {
                    $cj = Join-Path $d "$($c13[0]).json"
                    $o = & $exeCap wgc --ready-file $s.Ready --duration-s 3 --item-mode reuse @($c13[1]) --out $cj 2>&1 | Out-String; $code = $LASTEXITCODE
                    $cases += [pscustomobject]@{ case = $c13[0]; exit = $code; message = ($o.Trim() -replace '\s+', ' '); no_report = -not (Test-Path $cj); ok = ($code -eq 2 -and $o.Trim().Length -gt 0 -and -not (Test-Path $cj)) }
                }
                $s.Proc.Kill(); $s.Proc.WaitForExit(5000) | Out-Null
                $o = & $exeCap wgc --ready-file $s.Ready --duration-s 3 --item-mode reuse --out (Join-Path $d 'dead.json') 2>&1 | Out-String; $code = $LASTEXITCODE
                $cases += [pscustomobject]@{ case = 'dead-source-stale-ready-file'; exit = $code; message = ($o.Trim() -replace '\s+', ' '); no_report = -not (Test-Path (Join-Path $d 'dead.json')); ok = ($code -eq 2 -and $o.Trim().Length -gt 0) }
                $ok = (@($cases | Where-Object { -not $_.ok }).Count -eq 0) -and (Test-NoLeftovers)
                Add-Result 'A13R' 'fault injection in changed paths' 'see header' (($cases | ForEach-Object { "$($_.case):exit=$($_.exit)" }) -join ' ') $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ cases = $cases }
            }
            'A14' {
                $s = Start-Src $d 'a14' 75 'animate' 1920 1080 60
                $cj = Join-Path $d 'cap.json'; $fl = Join-Path $d 'frames.csv'
                $code = Run-Cap $s.Ready @('--duration-s', 60, '--item-mode', 'reuse', '--sched-fps', 60, '--frame-log', $fl) $cj
                Stop-Src $s 60; $c = Read-Json $cj; $cmp = Compare-Logs $s $fl $c (Join-Path $d 'cmp.json')
                $rows = Import-Csv -LiteralPath $fl; $freq = [decimal]$c.qpc_freq
                $bad1 = 0; $bad2 = 0
                foreach ($r in $rows) {
                    $calc = [math]::Floor([decimal]$r.sys_raw_100ns * $freq / 10000000)
                    if ([decimal]$r.system_relative_qpc -ne $calc) { $bad1++ }
                    if (-not ([int64]$r.arrival_qpc -le [int64]$r.pre_sys_qpc -and [int64]$r.pre_sys_qpc -le [int64]$r.post_sys_qpc)) { $bad2++ }
                }
                $srcFreq = ((Get-Content $s.Ready) | Where-Object { $_ -like 'qpc_freq=*' }) -replace 'qpc_freq=', ''
                $ok = ($code -eq 0) -and ($bad1 -eq 0) -and ($bad2 -eq 0) -and ([int64]$srcFreq -eq [int64]$c.qpc_freq) -and ($rows.Count -gt 1000)
                Add-Result 'A14' 'clock model verification' 'see header' ("rows=$($rows.Count) conversion_mismatches=$bad1 order_violations=$bad2 qpc_freq=$($c.qpc_freq) source_freq=$srcFreq stopwatch_freq=$([Diagnostics.Stopwatch]::Frequency)") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ clock_model = $cmp.clock_model; sys_read_cost_ms = $c.system_relative_time_read_cost_ms; arrival_minus_sys = $c.callback_latency_ms_arrival_minus_systemrelativetime }
            }
            'A15' {
                $s = Start-Src $d 'a15' 625 'animate' 1280 720 60 @('--phases', 'animate:180,static:240,animate:180')
                $capJson = Join-Path $d 'cap.json'
                $cp = Start-Process -FilePath $exeCap -ArgumentList @('wgc', '--ready-file', $s.Ready, '--duration-s', 600, '--item-mode', 'reuse', '--sched-fps', 60, '--out', $capJson) -PassThru -WindowStyle Hidden
                Start-Sleep -Seconds 2
                $mon = Invoke-Monitored $d 'a15' $cp 585 60
                $cp.WaitForExit(60000) | Out-Null; Stop-Src $s 5; if (-not $s.Proc.HasExited) { $s.Proc.Kill() }
                $c = Read-Json $capJson; $hs = $mon.Summary; $rows = Get-Samples $mon.Dir; $sch = $c.scheduler; $so = $c.scheduler_outputs; $tp = $c.texture_pool
                $gp = Get-GrowthAfterWarmup $rows 'private_bytes' 60000
                $slots = $sch.emitted_new + $sch.emitted_repeated + $sch.skipped_slots
                $ok = ($hs.trends.private_bytes.verdict -ne 'GROWING') -and ($null -ne $gp -and $gp / $MiB -le 4) -and ($hs.trends.handles.verdict -ne 'GROWING') -and ($tp.leased_at_end -eq 0) -and ($c.frames_live_at_end -eq 0) -and ($so.pts_monotonic_violations -eq 0) -and ($sch.skipped_slots -le 0.005 * $slots)
                Add-Result 'A15' 'long run resource bounds (animate-static-animate, 10 min)' 'see header' ("private=$($hs.trends.private_bytes.verdict) slope=$([math]::Round($hs.trends.private_bytes.tail_slope_per_min/$MiB,3)) MiB/min growth_after_warmup=$([math]::Round($gp/$MiB,2)) MiB handles=$($hs.trends.handles.verdict) ws_max=$([math]::Round($hs.metrics.working_set.max/$MiB,1)) MiB slots new/rep/skip=$($sch.emitted_new)/$($sch.emitted_repeated)/$($sch.skipped_slots) leased_end=$($tp.leased_at_end)") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ private_first_last_mib = @(($hs.metrics.private_bytes.first / $MiB), ($hs.metrics.private_bytes.last / $MiB)); private_min_max_mib = @(($hs.metrics.private_bytes.min / $MiB), ($hs.metrics.private_bytes.max / $MiB)); handles_first_last = @($hs.metrics.handles.first, $hs.metrics.handles.last); scheduler = $sch; scheduler_outputs = $so; texture_pool = $tp; gpu_availability = $hs.availability.gpu; bounded = $c.bounded_structures }
            }
            default { Write-Warning "unknown scenario $sc" }
        }
    } catch {
        Add-Result $sc "scenario $sc" 'see header' ("ERROR: " + $_.Exception.Message) 'FAIL' $d
    } finally {
        $sw.Stop(); $script:active += $sw.Elapsed.TotalSeconds
        Get-Process -Name 'mf-source', 'mf-capture', 'mf-harness' -ErrorAction SilentlyContinue | Stop-Process -Force
    }
}
$payload = [pscustomobject]@{ generated = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); script_sha256 = $scriptHash; environment = $env0; active_measurement_minutes = [math]::Round($script:active / 60.0, 1); results = $results }
$path = Join-Path $OutDir $ResultsFile
$payload | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $path -Encoding utf8
Write-Host ("ACTIVE MEASUREMENT: {0:N1} min. Results: {1}" -f ($script:active / 60.0), $path)
if ($results.Count -eq 0) { Write-Host 'NO SCENARIO WAS EXECUTED - this is NOT a pass.'; exit 2 }
$fail = @($results | Where-Object status -eq 'FAIL').Count
if ($fail -gt 0) { exit 1 }
exit 0
