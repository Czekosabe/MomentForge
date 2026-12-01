#requires -Version 7.0
<#
.SYNOPSIS
  Task 005: final capture acceptance in the supervisor/worker (process isolation) model, on the SYNTHETIC source only
  (own window, WGC). No monitor capture, no games, no audio. Results: perf-results/task005/<ResultsFile> (git-ignored).

.DESCRIPTION
  PRE-REGISTERED CRITERIA (written BEFORE the Task 005 measurements; thresholds are not changed after seeing results; a failed
  run is kept and reported, a fixed tool defect is reported as such and the scenario is re-run):

  Common to every session started through the supervisor: supervisor outcome reason as stated, worker exit code 0 (unless a
  crash/termination is the scenario), exit confirmed, 0 processes left in the job, 0 live frames and 0 leased textures reported by
  the worker, no leftover mf-* process.

  A03F  1080p60, 10 min, supervisor + worker + scheduler CFR 60, harness on the WORKER (A11R2 profile) and on the SUPERVISOR.
        PASS if ALL: compare PRIMARY ratio >= 99.5 % (original A03 criterion); outcome normal_end; worker stop_reason
        duration_elapsed, pts violations 0; slots new/(new+repeated) >= 0.98 and skipped <= 0.1 %; worker private bytes verdict not
        GROWING and growth after the 60 s warm-up <= 4 MiB, handles verdict not GROWING; supervisor handles last - first <= 2 and
        private-bytes growth after warm-up <= 1 MiB. REPORTED: RAM/VRAM (working set, private bytes, dedicated/shared GPU memory),
        handles, live textures, copy cost, worker start (first progress) and stop->exit times, supervisor CPU and memory,
        monitoring overhead.
  A04R2 + A15F  one 10-minute run, 720p60: animate 180 s -> static 240 s -> animate 180 s, scheduler CFR 60, id verification
        (diagnostic), harness on worker (A11R2 profile) and supervisor.
        A04R2 PASS if ALL: `mf-capture a04r2` verdict PASS (rules in poc/capture-poc/src/phases.rs: static id == S in every judged
        static slot, monotonic ids and >= 98 % new slots in the animated phases, 0 skipped slots, exact slot count per phase, exact and
        increasing PTS, counters within their populations, return to animation visible); worker stop_reason duration_elapsed and no
        source loss reported (no false loss detection); mean CPU of the worker in the static phase < 10 % of one core.
        A15F PASS if ALL: worker private-bytes verdict not GROWING and growth after the 60 s warm-up <= 4 MiB; handles verdict not
        GROWING; leased textures 0, live frames 0; pts violations 0; skipped <= 0.5 % of the slots; supervisor handles last - first
        <= 2.
  A05F  resize source (3 sizes) through the worker. PASS if >= 3 distinct content sizes, scheduler size_changes >= 2, texture pool
        resizes >= 2, leased 0, live frames 0, outcome normal_end.
  A06F  loss of the source, >= 10 repetitions through the supervisor: (a) controlled window close x3, (b) source process kill x3,
        (c) close/cancel race x2, (d) loss then an explicitly authorised NEW source x3 (the first worker is gone before the second
        starts; second session sees only the new window: first id < 100, other generation), (e) wrong expected generation x2 must be
        REFUSED (exit 2, no worker started), (f) static source 25 s must NOT be reported lost x1.
        PASS if ALL: (a,b,d) outcome source_lost:<reason in {window_gone, process_exited, source_closed_event, window_pid_mismatch,
        window_generation_mismatch}>, worker exit 0, detection <= 2000 ms after the close/kill, worker process gone; (c) cancelled or
        source_lost; (e) as stated; (f) normal_end; no leftover process, never more than one worker.
  A07R2-A  mf-capture lifecycle --scenario reuse-r2 --cycles 45 --cycle-s 1.0, TWO independent runs (5 warm-up cycles + 40 judged):
        criteria in poc/capture-poc/src/criteria.rs (excursion <= baseline+4, final <= baseline+2 after 2 s settle, <= 2 new highs,
        ALPC Theil-Sen <= 0.01 and final <= baseline, outcomes as expected, 0 live frames/leased textures).
  A07R2-B  mf-supervisor switch --cycles 20 --cycle-s 1.5, TWO independent runs: criteria in poc/capture-poc/src/isolation.rs.
  A08F  overloaded receiver (sink delay 40 ms) through the worker, 720p60, 25 s. PASS if bounded: live 0, pool max_leased <= 4,
        leased 0, max held frames <= 3, pts violations 0, skipped > 0 (reported, not hidden), outcome normal_end.
  A09F  cancel/timeout/failure of the worker through the supervisor: cancel after 4 s -> cancelled, stop->exit < 1500 ms, not forced;
        cancel after 0.5 s -> cancelled; supervisor timeout 3 s -> timeout; plain 3 s -> normal_end with shutdown_ms < 1500; worker
        crash (abort at 3 s) -> worker_crashed, exit confirmed; abrupt kill while frames arrive (3 s) -> killed_by_test and the NEXT
        session works; hung worker (hang at 3 s, stall 2 s, grace 1.5 s) -> worker_terminated_after_grace, job empty; supervisor
        crash (abort at 4 s) with job -> worker gone <= 5 s; supervisor crash without job -> worker ends by itself <= 8 s with a
        `cancelled` report; no leftover process after every case.
  A10F  adapter matrix render x capture (hardware adapters) through the worker, 8 s each: outcome normal_end and frames > 100.
  A11R2 harness profile for capture/encode benchmarks: interval 1000 ms, GPU every 5000 ms, thread counting OFF, three independent
        180 s runs on our own GPU process (the source, 1080p60). PASS per run if ALL: total tick cost incl. GPU read p95 < 5 ms;
        harness CPU < 1 % of one logical processor; p95 absolute interval error < 20 ms; GPU data valid (availability OK, rows only for
        the PID, expected LUID present, >= 30 reads spaced 5000 +/- 200 ms, one distinct time stamp per read in gpu.csv, no row copied
        into other ticks); threads DISABLED; 0 late ticks; second-half p95 tick cost <= 1.5 x first half + 0.5 ms. REPORTED: p99,
        max, GPU read cost, ticks with/without GPU read, skipped ticks, peak working set, data size.
  A13F  fault injection in the changed paths: worker --inject device, --inject session-start, unknown --fault, unwritable report
        path -> worker_init_error; wrong generation, dead source, ready file without generation -> refused (exit 2, no worker).
  A14F  clock model through the worker, 30 s 1080p60: system_relative_qpc == floor(raw*qpc_freq/1e7) for 100 % of rows,
        arrival <= pre <= post for 100 %, qpc_freq of source and worker equal. Statistics REPORTED, not judged.
  TASK 006 additions (registered BEFORE the measurement; coordinator decision):
  A04R3 one animate-static-animate run (300 s: 90/120/90 s, 720p60, scheduler CFR 60, id verification as diagnostic) judged by
        `mf-capture a04r2 --policy a04r3` (rules in phases.rs): <= 0.1 % of the slots skipped in total, <= 2 CONSECUTIVE skipped
        slots, exact increasing PTS and exact slot timeline, no growing drift of the OUTPUT timeline (slot QPC span = PTS span
        within 1 ms; the frame age is reported only: source and slot grid are free-running clocks), static slots after the 1 s transition all carry the static id, return to animation,
        no false source loss (stop_reason duration_elapsed, source_loss null); plus: worker private bytes growth after 30 s
        warm-up <= 4 MiB and handles verdict not GROWING, 0 leased textures and live frames, worker static-phase CPU < 10 %.
        Skipped scheduler slots are NOT lost source frames (the A03F capture criterion is unchanged and not re-measured here).
  H10R  profile Standard (scripts/harness-profiles.ps1: 1000 ms, no thread counting, no GPU), 3 independent runs of 180 s on a stable
        test process. PASS per run if ALL: p95 of the TOTAL tick cost < 5 ms; harness CPU < 1 % of one logical processor; working
        set < 20 MiB; p95 |interval error| < 20 ms; 0 late ticks and no growth of the tick cost (second-half p95 <= 1.5 x first
        half + 0.5 ms). Historical H10 results stay unchanged (not re-judged).
  Budget: capture part <= 45 min of active measurement, <= 20 min per scenario (Task 005).
#>
[CmdletBinding()]
param(
    [string[]]$Scenarios = @('A03F', 'A04R2', 'A04R3', 'H10R', 'A05F', 'A06F', 'A07R2A', 'A07R2B', 'A08F', 'A09F', 'A10F', 'A11R2', 'A13F', 'A14F'),
    [string]$OutDir = 'perf-results/task005',
    [string]$ResultsFile = '',
    [string]$ManifestPath = '',
    [string]$BudgetPhase = 'capture',
    [switch]$SkipBuild,
    [switch]$Mini
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1') 3>$null
$Scenarios = @($Scenarios | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
if (-not $ResultsFile) { $ResultsFile = 'results-task005-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.json' }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
if (-not $SkipBuild) { cargo build --workspace --release --locked 2>&1 | Out-Null; if ($LASTEXITCODE -ne 0) { Write-Error 'release build failed'; exit 1 } }
$bin = Join-Path $repo 'target\release'
$exeSrc = Join-Path $bin 'mf-source.exe'; $exeCap = Join-Path $bin 'mf-capture.exe'; $exeHar = Join-Path $bin 'mf-harness.exe'
$exeSup = Join-Path $bin 'mf-supervisor.exe'; $exeWrk = Join-Path $bin 'mf-worker.exe'
foreach ($e in $exeSrc, $exeCap, $exeHar, $exeSup, $exeWrk) { if (-not (Test-Path -LiteralPath $e)) { Write-Error "missing $e"; exit 2 } }
$MiB = 1048576.0
. (Join-Path $PSScriptRoot 'harness-profiles.ps1')
# -Mini only checks the SCRIPT itself with short durations; its results are never acceptance results
$P = if ($Mini) {
    @{ a03Dur = 40; a03Mon = 30; warm = 5; a43Phases = 'animate:10,static:10,animate:10'; a43Dur = 30; a43Mon = 25; h10rDur = 20; a04Phases = 'animate:10,static:10,animate:10'; a04Dur = 30; a04Mon = 25; stLo = 13000; stHi = 17000; a11Dur = 20 }
} else {
    @{ a03Dur = 600; a03Mon = 580; warm = 60; a43Phases = 'animate:90,static:120,animate:90'; a43Dur = 300; a43Mon = 280; h10rDur = 180; a04Phases = 'animate:180,static:240,animate:180'; a04Dur = 600; a04Mon = 580; stLo = 200000; stHi = 400000; a11Dur = 180 }
}
$results =[System.Collections.Generic.List[object]]::new()
$script:active = 0.0
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$ledger = Join-Path $OutDir 'budget-ledger.csv'
if (-not (Test-Path -LiteralPath $ledger)) { 'timestamp,phase,item,seconds' | Set-Content -LiteralPath $ledger -Encoding utf8 }
$manifestBefore = $null
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath | Out-Host
    $manifestBefore = $LASTEXITCODE
    if ($manifestBefore -ne 0) { Write-Error "manifest verification BEFORE the run failed (exit $manifestBefore): the files differ from those the manifest describes"; exit 2 }
}
$binInfo = foreach ($b in $exeSrc, $exeCap, $exeHar, $exeSup, $exeWrk) { [pscustomobject]@{ file = (Split-Path $b -Leaf); sha256 = (Get-FileHash -LiteralPath $b -Algorithm SHA256).Hash } }

function Add-MfResult([string]$id, [string]$name, [string]$actual, [string]$status, [string]$evidence, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); actual = $actual; status = $status; evidence = $evidence; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-5} {2}' -f $id, $status, $actual)
}
function Read-MfJson([string]$p) { if (Test-Path -LiteralPath $p) { Get-Content -LiteralPath $p -Raw | ConvertFrom-Json } else { $null } }
function Get-MfLeftovers { @(Get-Process -Name 'mf-source', 'mf-capture', 'mf-harness', 'mf-target', 'mf-worker', 'mf-supervisor', 'mf-fake-worker' -ErrorAction SilentlyContinue) }
function Test-MfNoLeftovers { (Get-MfLeftovers).Count -eq 0 }
function Test-MfNoWorkers { @(Get-Process -Name 'mf-worker', 'mf-supervisor' -ErrorAction SilentlyContinue).Count -eq 0 }
function Stop-MfWorkers { Get-Process -Name 'mf-worker', 'mf-supervisor' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue }
function Stop-MfLeftovers { Get-MfLeftovers | Stop-Process -Force -ErrorAction SilentlyContinue }
function Start-MfSource([string]$dir, [string]$tag, [double]$dur, [string]$mode = 'animate', [int]$w = 1920, [int]$h = 1080, [int]$fps = 60, [string[]]$extra = @(), [string]$luid = '') {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $ready = Join-Path $dir "ready-$tag.txt"; $log = Join-Path $dir "src-$tag.csv"
    if (Test-Path -LiteralPath $ready) { Remove-Item -LiteralPath $ready }
    $a = @('--ready-file', $ready, '--log-file', $log, '--mode', $mode, '--w', $w, '--h', $h, '--fps', $fps, '--duration-s', $dur) + $extra
    if ($luid) { $a += @('--adapter-luid', $luid) }
    $p = Start-Process -FilePath $exeSrc -ArgumentList $a -PassThru -WindowStyle Hidden
    for ($i = 0; $i -lt 100 -and -not (Test-Path -LiteralPath $ready); $i++) { Start-Sleep -Milliseconds 200 }
    if (-not (Test-Path -LiteralPath $ready)) { try { $p.Kill() } catch {}; throw "source $tag did not become ready" }
    $kv = @{}; Get-Content -LiteralPath $ready | ForEach-Object { if ($_ -match '^([^=]+)=(.*)$') { $kv[$Matches[1]] = $Matches[2] } }
    [pscustomobject]@{ Proc = $p; Ready = $ready; Log = $log; Tag = $tag; Generation = $kv['generation']; Info = $kv }
}
function Stop-MfSource($s, [int]$waitS = 120) {
    if (-not $s.Proc.WaitForExit($waitS * 1000)) { try { $s.Proc.Kill() } catch {}; $s.Proc.WaitForExit(5000) | Out-Null }
}
function Start-MfSupervisor([string]$ready, [double]$dur, [string]$report, [string]$out, [string[]]$supExtra = @(), [string[]]$workerArgs = @()) {
    $a = @('run', '--ready-file', $ready, '--duration-s', $dur, '--report', $report, '--out', $out) + $supExtra
    if ($workerArgs.Count) { $a += @('--') + $workerArgs }
    Start-Process -FilePath $exeSup -ArgumentList $a -PassThru -WindowStyle Hidden
}
function Wait-MfWorkerPid([int]$timeoutS = 20) {
    for ($i = 0; $i -lt $timeoutS * 10; $i++) { $w = Get-Process -Name 'mf-worker' -ErrorAction SilentlyContinue | Select-Object -First 1; if ($w) { return $w.Id }; Start-Sleep -Milliseconds 100 }
    $null
}
# Blocking session: returns exit code, supervisor outcome, worker report and wall time
function Invoke-MfSession([string]$dir, [string]$tag, [string]$ready, [double]$dur, [string[]]$supExtra = @(), [string[]]$workerArgs = @()) {
    $rep = Join-Path $dir "report-$tag.json"; $out = Join-Path $dir "outcome-$tag.json"
    foreach ($f in $rep, $out) { if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f } }
    $t = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-MfSupervisor $ready $dur $rep $out $supExtra $workerArgs
    $p.WaitForExit(([int]($dur + 60)) * 1000) | Out-Null
    if (-not $p.HasExited) { try { $p.Kill() } catch {} }
    $p.WaitForExit(5000) | Out-Null
    $t.Stop()
    [pscustomobject]@{ Code = $p.ExitCode; Outcome = (Read-MfJson $out); Report = (Read-MfJson $rep); WallS = $t.Elapsed.TotalSeconds; Sup = $p }
}
# harness monitor, A11R2 profile: 1000 ms, GPU every 5000 ms, thread counting off
function Invoke-MfMonitor([string]$dir, [string]$label, [int]$targetPid, [double]$monDur, [double]$warm, [switch]$Gpu) {
    $hdir = Join-Path $dir 'harness'; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
    $a = @('monitor', '--pid', $targetPid, '--label', $label, '--interval-ms', 1000, '--duration-s', $monDur, '--warmup-s', $warm, '--threads-interval-ms', 0, '--out', $hdir)
    if ($Gpu) { $a += @('--gpu', '--gpu-interval-ms', 5000) }
    & $exeHar @a 2>&1 | Out-Null
    $rd = Get-ChildItem -LiteralPath $hdir -Directory | Where-Object { $_.Name -like "$label-*" } | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
    @{ Dir = $rd; Summary = (Read-MfJson (Join-Path $rd 'summary.json')) }
}
function Start-MfMonitor([string]$dir, [string]$label, [int]$targetPid, [double]$monDur, [double]$warm) {
    $hdir = Join-Path $dir 'harness'; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
    Start-Process -FilePath $exeHar -ArgumentList @('monitor', '--pid', $targetPid, '--label', $label, '--interval-ms', 1000, '--duration-s', $monDur, '--warmup-s', $warm, '--threads-interval-ms', 0, '--out', $hdir) -PassThru -WindowStyle Hidden
}
function Get-MfRunDir([string]$dir, [string]$label) {
    Get-ChildItem -LiteralPath (Join-Path $dir 'harness') -Directory | Where-Object { $_.Name -like "$label-*" } | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
}
function Get-MfGrowth($rows, [string]$col, [double]$warmMs) {
    $w = @($rows | Where-Object { [double]$_.t_mono_ms -ge $warmMs -and $_.$col -ne 'NA' })
    if ($w.Count -lt 2) { return $null }
    [double]$w[-1].$col - [double]$w[0].$col
}
function Compare-MfLogs($s, [string]$frames, $cap, [string]$out) {
    & $exeCap compare --source-log $s.Log --frame-log $frames --start-qpc ([int64]$cap.start_qpc) --stop-qpc ([int64]$cap.stop_qpc) --qpc-freq ([int64]$cap.qpc_freq) --out $out 2>&1 | Out-Null
    Read-MfJson $out
}
function Test-MfCommon($o, $rep, [switch]$AllowNonNormal) {
    # common session properties; returns a list of failed property names
    $bad = @()
    if (-not $o) { return @('no supervisor outcome') }
    if (-not $AllowNonNormal -and $o.reason -ne 'normal_end') { $bad += "reason=$($o.reason)" }
    if (-not $AllowNonNormal -and $o.worker_exit_code -ne 0) { $bad += "worker_exit=$($o.worker_exit_code)" }
    if (-not $o.exit_confirmed) { $bad += 'exit not confirmed' }
    if ($o.job_processes_left -ne 0) { $bad += "job_left=$($o.job_processes_left)" }
    if ($null -ne $o.worker_live_frames_at_end -and $o.worker_live_frames_at_end -ne 0) { $bad += "live_frames=$($o.worker_live_frames_at_end)" }
    if ($null -ne $o.worker_leased_textures_at_end -and $o.worker_leased_textures_at_end -ne 0) { $bad += "leased=$($o.worker_leased_textures_at_end)" }
    $bad
}
function Get-MfInventory { $f = Join-Path $OutDir 'inventory.json'; & $exeCap inventory --out $f | Out-Null; Read-MfJson $f }

foreach ($sc in $Scenarios) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $d = Join-Path $OutDir ($sc.ToLower() + '-' + (Get-Date -Format 'HHmmss'))
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    try {
        switch ($sc) {
            'A03F' {
                $s = Start-MfSource $d 'a03f' ($P.a03Dur + 25) 'animate' 1920 1080 60
                $fl = Join-Path $d 'frames.csv'
                $rep = Join-Path $d 'report.json'; $out = Join-Path $d 'outcome.json'
                $sup = Start-MfSupervisor $s.Ready $P.a03Dur $rep $out @() @('--sched-fps', 60, '--frame-log', $fl)
                $wp = Wait-MfWorkerPid
                if (-not $wp) { throw 'worker did not start' }
                Start-Sleep -Seconds 2
                $monS = Start-MfMonitor $d 'a03fsup' $sup.Id $P.a03Mon $P.warm
                $monW = Invoke-MfMonitor $d 'a03fwrk' $wp $P.a03Mon $P.warm -Gpu
                $monS.WaitForExit(30000) | Out-Null
                $sup.WaitForExit(90000) | Out-Null; Stop-MfSource $s
                $o = Read-MfJson $out; $c = Read-MfJson $rep
                $cmp = Compare-MfLogs $s $fl $c (Join-Path $d 'cmp.json')
                $hw = $monW.Summary; $hs = (Read-MfJson (Join-Path (Get-MfRunDir $d 'a03fsup') 'summary.json'))
                $rw = Import-Csv -LiteralPath (Join-Path $monW.Dir 'samples.csv'); $rs = Import-Csv -LiteralPath (Join-Path (Get-MfRunDir $d 'a03fsup') 'samples.csv')
                $gw = Get-MfGrowth $rw 'private_bytes' ($P.warm * 1000); $gs = Get-MfGrowth $rs 'private_bytes' ($P.warm * 1000)
                $sch = $c.scheduler; $so = $c.scheduler_outputs; $tp = $c.texture_pool
                $slots = $sch.emitted_new + $sch.emitted_repeated
                $bad = @(Test-MfCommon $o $c)
                if (-not ($cmp.capture_ratio_primary_percent -ge 99.5)) { $bad += "primary=$($cmp.capture_ratio_primary_percent)" }
                if ($c.stop_reason -ne 'duration_elapsed' -or $so.pts_monotonic_violations -ne 0) { $bad += 'stop/pts' }
                if (-not (($sch.emitted_new / [math]::Max(1, $slots)) -ge 0.98 -and $sch.skipped_slots -le 0.001 * ($slots + $sch.skipped_slots))) { $bad += 'slots' }
                if (-not ($hw.trends.private_bytes.verdict -ne 'GROWING' -and $null -ne $gw -and $gw / $MiB -le 4 -and $hw.trends.handles.verdict -ne 'GROWING')) { $bad += 'worker memory/handles' }
                if (-not ($null -ne $gs -and $gs / $MiB -le 1 -and ($hs.metrics.handles.last - $hs.metrics.handles.first) -le 2)) { $bad += 'supervisor memory/handles' }
                if (-not (Test-MfNoLeftovers)) { $bad += 'leftover process' }
                $extra = @{ failed = $bad; outcome = $o; capture_ratio_primary_percent = $cmp.capture_ratio_primary_percent; capture_ratio_strict_percent = $cmp.capture_ratio_strict_percent; missing_ids = $cmp.missing_ids_count; api_frames = $c.frames_processed; unique_ids = $c.ids_unique; scheduler = $sch; scheduler_outputs = $so; texture_pool = $tp
                    worker = @{ private_verdict = $hw.trends.private_bytes.verdict; private_growth_after_warmup_mib = ($gw / $MiB); private_first_last_mib = @(($hw.metrics.private_bytes.first / $MiB), ($hw.metrics.private_bytes.last / $MiB)); ws_max_mib = ($hw.metrics.working_set.max / $MiB); handles_first_last = @($hw.metrics.handles.first, $hw.metrics.handles.last); handles_verdict = $hw.trends.handles.verdict; cpu_pct_core_mean = $hw.metrics.cpu_pct_core.mean; gpu_availability = $hw.availability.gpu; harness_sampling = $hw.sampling; harness_self = $hw.harness_self }
                    supervisor = @{ private_growth_after_warmup_mib = ($gs / $MiB); handles_first_last = @($hs.metrics.handles.first, $hs.metrics.handles.last); ws_max_mib = ($hs.metrics.working_set.max / $MiB); cpu_pct_core_mean = $hs.metrics.cpu_pct_core.mean; private_first_last_mib = @(($hs.metrics.private_bytes.first / $MiB), ($hs.metrics.private_bytes.last / $MiB)) } }
                Add-MfResult 'A03F' 'WGC 1080p60 10 min, supervisor+worker+scheduler' ("primary=$([math]::Round($cmp.capture_ratio_primary_percent,3))% unique=$($c.ids_unique) api=$($c.frames_processed) slots new/rep/skip=$($sch.emitted_new)/$($sch.emitted_repeated)/$($sch.skipped_slots) pts_viol=$($so.pts_monotonic_violations) worker_private=$($hw.trends.private_bytes.verdict)(+$([math]::Round($gw/$MiB,2)) MiB) handles=$($hw.trends.handles.verdict) sup_handles=$($hs.metrics.handles.first)->$($hs.metrics.handles.last) outcome=$($o.reason) failed=[$($bad -join '; ')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $d $extra
            }
            'A04R2' {
                $s = Start-MfSource $d 'a04r2' ($P.a04Dur + 25) 'animate' 1280 720 60 @('--phases', $P.a04Phases)
                $fl = Join-Path $d 'frames.csv'; $sl = Join-Path $d 'slots.csv'
                $rep = Join-Path $d 'report.json'; $out = Join-Path $d 'outcome.json'
                $sup = Start-MfSupervisor $s.Ready $P.a04Dur $rep $out @() @('--sched-fps', 60, '--verify', 1, '--frame-log', $fl, '--slot-log', $sl)
                $wp = Wait-MfWorkerPid
                if (-not $wp) { throw 'worker did not start' }
                Start-Sleep -Seconds 2
                $monS = Start-MfMonitor $d 'a15fsup' $sup.Id $P.a04Mon $P.warm
                $monW = Invoke-MfMonitor $d 'a15fwrk' $wp $P.a04Mon $P.warm -Gpu
                $monS.WaitForExit(30000) | Out-Null
                $sup.WaitForExit(90000) | Out-Null; Stop-MfSource $s 30
                $o = Read-MfJson $out; $c = Read-MfJson $rep
                & $exeCap a04r2 --source-log $s.Log --slot-log $sl --frame-log $fl --qpc-freq ([int64]$c.qpc_freq) --rate 60/1 --out (Join-Path $d 'a04r2.json') 2>&1 | Out-Null
                $a2 = Read-MfJson (Join-Path $d 'a04r2.json')
                $hw = $monW.Summary; $hs = (Read-MfJson (Join-Path (Get-MfRunDir $d 'a15fsup') 'summary.json'))
                $rw = Import-Csv -LiteralPath (Join-Path $monW.Dir 'samples.csv'); $rs = Import-Csv -LiteralPath (Join-Path (Get-MfRunDir $d 'a15fsup') 'samples.csv')
                $gw = Get-MfGrowth $rw 'private_bytes' ($P.warm * 1000)
                $st = @($rw | Where-Object { [double]$_.t_mono_ms -ge $P.stLo -and [double]$_.t_mono_ms -le $P.stHi -and $_.cpu_pct_core -ne 'NA' })
                $cpuStatic = if ($st.Count) { ($st | ForEach-Object { [double]$_.cpu_pct_core } | Measure-Object -Average).Average } else { $null }
                $sch = $c.scheduler; $so = $c.scheduler_outputs; $tp = $c.texture_pool
                $slots = $sch.emitted_new + $sch.emitted_repeated + $sch.skipped_slots
                $common = @(Test-MfCommon $o $c)
                $bad2 = @($common)
                if ($null -eq $a2 -or $a2.verdict -ne 'PASS') { $bad2 += 'a04r2 analysis not PASS' }
                if ($c.stop_reason -ne 'duration_elapsed' -or $null -ne $c.source_loss) { $bad2 += 'false source loss or wrong stop' }
                if (-not ($null -ne $cpuStatic -and $cpuStatic -lt 10)) { $bad2 += 'static-phase CPU' }
                $bad15 = @($common)
                if (-not ($hw.trends.private_bytes.verdict -ne 'GROWING' -and $null -ne $gw -and $gw / $MiB -le 4)) { $bad15 += 'worker private bytes' }
                if ($hw.trends.handles.verdict -eq 'GROWING') { $bad15 += 'worker handles' }
                if (-not ($tp.leased_at_end -eq 0 -and $c.frames_live_at_end -eq 0 -and $so.pts_monotonic_violations -eq 0)) { $bad15 += 'leases/live/pts' }
                if (-not ($sch.skipped_slots -le 0.005 * $slots)) { $bad15 += 'skipped slots' }
                if (-not (($hs.metrics.handles.last - $hs.metrics.handles.first) -le 2)) { $bad15 += 'supervisor handles' }
                if (-not (Test-MfNoLeftovers)) { $bad2 += 'leftover process'; $bad15 += 'leftover process' }
                $phaseTable = if ($a2) { @($a2.phases) } else { @() }
                Add-MfResult 'A04R2' 'static image and timeline correctness (10 min)' ("verdict=$($a2.verdict) static_id=$($a2.static_id) static_s=$([math]::Round($a2.static_phase_s,3)) delivered=$($a2.delivered_slots_total) same_id_as_prev_slot=$($a2.same_id_as_previous_slot_total) cpu_static=$([math]::Round($cpuStatic,2))% failed=[$($bad2 -join '; ')]") $(if ($bad2.Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ failed = $bad2; analysis = $a2; scheduler = $sch; scheduler_outputs = $so; api_frames = $c.frames_processed; ids_unique = $c.ids_unique; duplicate_deliveries = $c.duplicate_ids; cpu_pct_core_mean_static = $cpuStatic; failed_checks = @($a2.checks | Where-Object { -not $_.ok }) }
                Add-MfResult 'A15F' 'bounded resources during animation and static image (10 min)' ("worker private=$($hw.trends.private_bytes.verdict) growth_after_warmup=$([math]::Round($gw/$MiB,2)) MiB (first/last $([math]::Round($hw.metrics.private_bytes.first/$MiB,2))/$([math]::Round($hw.metrics.private_bytes.last/$MiB,2))) handles=$($hw.trends.handles.verdict) $($hw.metrics.handles.first)->$($hw.metrics.handles.last) ws_max=$([math]::Round($hw.metrics.working_set.max/$MiB,1)) MiB slots new/rep/skip=$($sch.emitted_new)/$($sch.emitted_repeated)/$($sch.skipped_slots) leased_end=$($tp.leased_at_end) sup_handles=$($hs.metrics.handles.first)->$($hs.metrics.handles.last) failed=[$($bad15 -join '; ')]") $(if ($bad15.Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ failed = $bad15; outcome = $o; texture_pool = $tp; worker_harness_sampling = $hw.sampling; worker_harness_self = $hw.harness_self; supervisor = @{ handles_first_last = @($hs.metrics.handles.first, $hs.metrics.handles.last); ws_max_mib = ($hs.metrics.working_set.max / $MiB); cpu_pct_core_mean = $hs.metrics.cpu_pct_core.mean }; gpu_availability = $hw.availability.gpu; bounded = $c.bounded_structures }
            }
            'A04R3' {
                $s = Start-MfSource $d 'a04r3' ($P.a43Dur + 25) 'animate' 1280 720 60 @('--phases', $P.a43Phases)
                $fl = Join-Path $d 'frames.csv'; $sl = Join-Path $d 'slots.csv'
                $rep = Join-Path $d 'report.json'; $out = Join-Path $d 'outcome.json'
                $sup = Start-MfSupervisor $s.Ready $P.a43Dur $rep $out @() @('--sched-fps', 60, '--verify', 1, '--frame-log', $fl, '--slot-log', $sl)
                $wp = Wait-MfWorkerPid
                if (-not $wp) { throw 'worker did not start' }
                Start-Sleep -Seconds 2
                $warmS = [math]::Min(30, $P.warm)
                $monW = Invoke-MfMonitor $d 'a04r3wrk' $wp $P.a43Mon $warmS -Gpu
                $sup.WaitForExit(90000) | Out-Null; Stop-MfSource $s 30
                $o = Read-MfJson $out; $c = Read-MfJson $rep
                & $exeCap a04r2 --source-log $s.Log --slot-log $sl --frame-log $fl --qpc-freq ([int64]$c.qpc_freq) --rate 60/1 --policy a04r3 --out (Join-Path $d 'a04r3.json') 2>&1 | Out-Null
                $a3 = Read-MfJson (Join-Path $d 'a04r3.json')
                $hw = $monW.Summary; $rw = Import-Csv -LiteralPath (Join-Path $monW.Dir 'samples.csv')
                $gw = Get-MfGrowth $rw 'private_bytes' ($warmS * 1000)
                $stLo = if ($Mini) { 13000 } else { 100000 }; $stHi = if ($Mini) { 17000 } else { 200000 }
                $st = @($rw | Where-Object { [double]$_.t_mono_ms -ge $stLo -and [double]$_.t_mono_ms -le $stHi -and $_.cpu_pct_core -ne 'NA' })
                $cpuStatic = if ($st.Count) { ($st | ForEach-Object { [double]$_.cpu_pct_core } | Measure-Object -Average).Average } else { $null }
                $tp = $c.texture_pool
                $bad = @(Test-MfCommon $o $c)
                if ($null -eq $a3 -or $a3.verdict -ne 'PASS') { $bad += 'a04r3 analysis not PASS' }
                if ($c.stop_reason -ne 'duration_elapsed' -or $null -ne $c.source_loss) { $bad += 'false source loss or wrong stop' }
                if (-not ($null -ne $gw -and $gw / $MiB -le 4 -and $hw.trends.handles.verdict -ne 'GROWING')) { $bad += 'worker memory/handles' }
                if (-not ($tp.leased_at_end -eq 0 -and $c.frames_live_at_end -eq 0)) { $bad += 'leases/live' }
                if (-not ($null -ne $cpuStatic -and $cpuStatic -lt 10)) { $bad += 'static-phase CPU' }
                Add-MfResult 'A04R3' 'static image and timeline, realistic scheduler criterion (5 min)' ("verdict=$($a3.verdict) static_id=$($a3.static_id) static_s=$([math]::Round($a3.static_phase_s,2)) delivered=$($a3.delivered_slots_total) skipped=$($a3.skipped_slots_total) longest_run=$($a3.longest_skipped_run) age_drift_ms=$([math]::Round([double]$a3.frame_age_drift_ms,3)) same_id=$($a3.same_id_as_previous_slot_total) cpu_static=$([math]::Round($cpuStatic,2))% private_growth=$([math]::Round($gw/$MiB,2)) MiB failed=[$($bad -join '; ')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ failed = $bad; analysis = $a3; scheduler = $c.scheduler; scheduler_outputs = $c.scheduler_outputs; outcome = $o; failed_checks = @($a3.checks | Where-Object { -not $_.ok }) }
            }
            'H10R' {
                $runs = @()
                foreach ($k in 1, 2, 3) {
                    $innerOut = Join-Path $d "inner-$k"; New-Item -ItemType Directory -Force -Path $innerOut | Out-Null
                    $prof = @(Get-MfHarnessProfileArgs 'Standard')
                    $tgt = Join-Path $bin 'mf-target.exe'
                    $argList = @('run', '--label', "h10r-$k", '--duration-s', "$($P.h10rDur)", '--warmup-s', '0', '--out', $innerOut) + $prof + @('--', $tgt, 'stable', '--mib', '32', '--duration-s', "$($P.h10rDur + 15)")
                    $hp = Start-Process -FilePath $exeHar -ArgumentList $argList -PassThru -WindowStyle Hidden
                    Start-Sleep -Seconds 2
                    & $exeHar monitor --pid $hp.Id --label "h10ro-$k" --interval-ms 1000 --duration-s ($P.h10rDur - 6) --warmup-s 0 --threads-interval-ms 0 --out $d 2>&1 | Out-Null
                    $hp.WaitForExit()
                    $outerDir = Get-ChildItem -LiteralPath $d -Directory | Where-Object { $_.Name -like "h10ro-$k-*" } | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
                    $outer = Read-MfJson (Join-Path $outerDir 'summary.json')
                    $innerDir = Get-ChildItem -LiteralPath $innerOut -Directory | Select-Object -Last 1 -ExpandProperty FullName
                    $inner = Read-MfJson (Join-Path $innerDir 'summary.json')
                    $tc = $inner.sampling.tick_total_cost_us_incl_gpu_read; $h1 = $inner.sampling.tick_total_cost_us_first_half; $h2 = $inner.sampling.tick_total_cost_us_second_half
                    $cpu = $outer.metrics.cpu_pct_core.mean; $ws = $outer.metrics.working_set.max / $MiB
                    $checks = [ordered]@{
                        tick_total_p95_lt_5ms = ($tc.p95 -lt 5000)
                        cpu_lt_1pct = ($cpu -lt 1.0)
                        working_set_lt_20mib = ($ws -lt 20)
                        interval_error_p95_lt_20ms = ($inner.sampling.interval_error_abs_ms.p95 -lt 20)
                        no_late_ticks = ($inner.sampling.late_ticks_skipped -eq 0)
                        no_growth_of_tick_cost = ($h2.p95 -le 1.5 * $h1.p95 + 500)
                        threads_disabled = ([string]$inner.availability.threads -like 'DISABLED*')
                    }
                    $fails = @($checks.Keys | Where-Object { -not $checks[$_] })
                    $runs += [pscustomobject]@{ run = $k; ok = ($fails.Count -eq 0); failed = $fails; tick_total_us = $tc; first_half_us = $h1; second_half_us = $h2; outer_cpu_pct_core_mean = $cpu; inner_self_cpu_pct_one_core = $inner.harness_self.cpu_pct_of_one_core; outer_working_set_max_mib = $ws; inner_peak_ws_mib = ($inner.harness_self.peak_working_set_bytes / $MiB); interval_error_abs_ms = $inner.sampling.interval_error_abs_ms; late_ticks = $inner.sampling.late_ticks_skipped; samples = $inner.samples; bytes_per_sample = ($inner.output_bytes_samples_csv / [math]::Max(1, $inner.samples)); threads_availability = [string]$inner.availability.threads }
                }
                $allOk = (@($runs | Where-Object { -not $_.ok }).Count -eq 0) -and $runs.Count -eq 3 -and (Test-MfNoLeftovers)
                Add-MfResult 'H10R' 'harness profile Standard (3 x 180 s)' (($runs | ForEach-Object { "run$($_.run): $(if ($_.ok) { 'ok' } else { 'FAIL[' + ($_.failed -join ',') + ']' }) tick p95=$([math]::Round($_.tick_total_us.p95/1000,3))ms p99=$([math]::Round($_.tick_total_us.p99/1000,3))ms max=$([math]::Round($_.tick_total_us.max/1000,3))ms outerCPU=$([math]::Round($_.outer_cpu_pct_core_mean,3))% WS=$([math]::Round($_.outer_working_set_max_mib,2))MiB interval_err_p95=$([math]::Round($_.interval_error_abs_ms.p95,3))ms" }) -join ' | ') $(if ($allOk) { 'PASS' } else { 'FAIL' }) $d @{ runs = $runs }
            }
            'A05F' {
                $s = Start-MfSource $d 'a05f' 32 'resize' 1280 720 60
                $r = Invoke-MfSession $d 'a05f' $s.Ready 20 @() @('--sched-fps', 60)
                Stop-MfSource $s 60
                $c = $r.Report; $sch = $c.scheduler; $tp = $c.texture_pool
                $bad = @(Test-MfCommon $r.Outcome $c)
                if (-not (@($c.content_sizes_seen | Select-Object -Unique).Count -ge 3 -and $sch.size_changes -ge 2 -and $tp.pool_resizes -ge 2 -and $tp.leased_at_end -eq 0 -and $c.frames_live_at_end -eq 0)) { $bad += 'resize/ownership' }
                Add-MfResult 'A05F' 'resize and texture ownership through the worker' ("exit=$($r.Code) sizes=$((@($c.content_sizes_seen | Select-Object -Unique)) -join ',') size_changes=$($sch.size_changes) pool_resizes=$($tp.pool_resizes) created=$($tp.textures_created) destroyed=$($tp.textures_destroyed) alive_end=$($tp.alive_at_end_before_pool_drop) leased_end=$($tp.leased_at_end) failed=[$($bad -join '; ')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ outcome = $r.Outcome; scheduler = $sch; texture_pool = $tp }
            }
            'A06F' {
                $reps = [System.Collections.Generic.List[object]]::new()
                $lossSet = @('window_gone', 'process_exited', 'source_closed_event', 'window_pid_mismatch', 'window_generation_mismatch')
                $isLoss = { param($o) $o -and $o.reason -like 'source_lost:*' -and ($lossSet -contains ($o.reason -replace '^source_lost:', '')) }
                $workerGone = { $null -eq (Get-Process -Name 'mf-worker' -ErrorAction SilentlyContinue) }
                1..3 | ForEach-Object {
                    $s = Start-MfSource $d "a06fa$_" 40 'animate' 1280 720 60 @('--close-after-s', 6)
                    $r = Invoke-MfSession $d "a06fa$_" $s.Ready 30 @()
                    Stop-MfSource $s 30
                    $closeQpc = ((Get-Content $s.Log | Where-Object { $_ -like '#close_posted_qpc=*' }) -replace '#close_posted_qpc=', '')
                    $lat = if ($closeQpc -and $r.Report) { ($r.Report.stop_detect_qpc - [double]$closeQpc) * 1000.0 / $r.Report.qpc_freq } else { $null }
                    $reps.Add([pscustomobject]@{ kind = 'a-controlled-close'; exit = $r.Code; reason = $r.Outcome.reason; latency_ms = $lat; worker_exit = $r.Outcome.worker_exit_code; ok = ((& $isLoss $r.Outcome) -and $r.Outcome.worker_exit_code -eq 0 -and $null -ne $lat -and $lat -le 2000 -and (Test-MfCommon $r.Outcome $r.Report -AllowNonNormal).Count -eq 0 -and (& $workerGone)) })
                }
                1..3 | ForEach-Object {
                    $s = Start-MfSource $d "a06fb$_" 60 'animate' 1280 720 60
                    $rep = Join-Path $d "report-a06fb$_.json"; $out = Join-Path $d "outcome-a06fb$_.json"
                    $sup = Start-MfSupervisor $s.Ready 30 $rep $out
                    Start-Sleep -Seconds 5
                    $killQpc = [Diagnostics.Stopwatch]::GetTimestamp(); $s.Proc.Kill(); $s.Proc.WaitForExit(5000) | Out-Null
                    $sup.WaitForExit(30000) | Out-Null
                    $o = Read-MfJson $out; $c = Read-MfJson $rep
                    $lat = if ($c) { ($c.stop_detect_qpc - $killQpc) * 1000.0 / $c.qpc_freq } else { $null }
                    $reps.Add([pscustomobject]@{ kind = 'b-process-kill'; exit = $sup.ExitCode; reason = $o.reason; latency_ms = $lat; worker_exit = $o.worker_exit_code; ok = ((& $isLoss $o) -and $o.worker_exit_code -eq 0 -and $null -ne $lat -and $lat -le 2000 -and (Test-MfCommon $o $c -AllowNonNormal).Count -eq 0 -and (& $workerGone)) })
                }
                1..2 | ForEach-Object {
                    $s = Start-MfSource $d "a06fc$_" 40 'animate' 1280 720 60 @('--close-after-s', 6)
                    $r = Invoke-MfSession $d "a06fc$_" $s.Ready 30 @('--cancel-after-s', (5.6 + 0.4 * $_))
                    Stop-MfSource $s 30
                    $reps.Add([pscustomobject]@{ kind = 'c-race'; exit = $r.Code; reason = $r.Outcome.reason; latency_ms = $null; worker_exit = $r.Outcome.worker_exit_code; ok = (($r.Outcome.reason -eq 'cancelled' -or (& $isLoss $r.Outcome)) -and $r.Outcome.worker_exit_code -eq 0 -and (Test-MfCommon $r.Outcome $r.Report -AllowNonNormal).Count -eq 0 -and (& $workerGone)) })
                }
                1..3 | ForEach-Object {
                    $s1 = Start-MfSource $d "a06fd1$_" 30 'animate' 1280 720 60 @('--close-after-s', 4)
                    $r1 = Invoke-MfSession $d "a06fd1$_" $s1.Ready 25 @()
                    Stop-MfSource $s1 30
                    $goneBeforeSecond = & $workerGone
                    $s2 = Start-MfSource $d "a06fd2$_" 12 'animate' 1280 720 60
                    $r2 = Invoke-MfSession $d "a06fd2$_" $s2.Ready 4 @()
                    Stop-MfSource $s2 30
                    $closeQpc = ((Get-Content $s1.Log | Where-Object { $_ -like '#close_posted_qpc=*' }) -replace '#close_posted_qpc=', '')
                    $lat = if ($closeQpc -and $r1.Report) { ($r1.Report.stop_detect_qpc - [double]$closeQpc) * 1000.0 / $r1.Report.qpc_freq } else { $null }
                    $okd = (& $isLoss $r1.Outcome) -and $goneBeforeSecond -and $r2.Outcome.reason -eq 'normal_end' -and $r2.Report.first_id -lt 100 -and ($s1.Generation -ne $s2.Generation) -and $r1.Report.last_id -lt 400 -and $null -ne $lat -and $lat -le 2000
                    $reps.Add([pscustomobject]@{ kind = 'd-loss-then-new-source'; exit = "$($r1.Code)/$($r2.Code)"; reason = "$($r1.Outcome.reason)/$($r2.Outcome.reason)"; latency_ms = $lat; worker_exit = "$($r1.Outcome.worker_exit_code)/$($r2.Outcome.worker_exit_code)"; ok = $okd })
                }
                1..2 | ForEach-Object {
                    $s = Start-MfSource $d "a06fe$_" 15 'animate' 1280 720 60
                    $o = & $exeSup run --ready-file $s.Ready --duration-s 5 --report (Join-Path $d "report-a06fe$_.json") --out (Join-Path $d "outcome-a06fe$_.json") --expect-generation DEADBEEFDEADBEEF 2>&1 | Out-String; $code = $LASTEXITCODE
                    $started = -not (Test-Path -LiteralPath (Join-Path $d "outcome-a06fe$_.json"))
                    Stop-MfSource $s 30
                    $reps.Add([pscustomobject]@{ kind = 'e-wrong-generation'; exit = $code; reason = ($o.Trim() -replace '\s+', ' '); latency_ms = $null; worker_exit = $null; ok = ($code -eq 2 -and $o -match 'refused' -and $started -and (& $workerGone)) })
                }
                $s = Start-MfSource $d 'a06ff' 40 'static' 1280 720 30
                $r = Invoke-MfSession $d 'a06ff' $s.Ready 25 @()
                Stop-MfSource $s 60
                $reps.Add([pscustomobject]@{ kind = 'f-static-not-lost'; exit = $r.Code; reason = $r.Outcome.reason; latency_ms = $null; worker_exit = $r.Outcome.worker_exit_code; ok = ($r.Outcome.reason -eq 'normal_end' -and $r.Report.frames_processed -ge 1 -and (Test-MfCommon $r.Outcome $r.Report).Count -eq 0) })
                $okAll = (@($reps | Where-Object { -not $_.ok }).Count -eq 0) -and ($reps.Count -ge 10) -and (Test-MfNoLeftovers)
                $lats = @($reps | Where-Object { $null -ne $_.latency_ms } | ForEach-Object { [double]$_.latency_ms })
                Add-MfResult 'A06F' 'loss of the source and controlled end of the worker' ("repetitions=$($reps.Count) failed=$(@($reps | Where-Object { -not $_.ok }).Count) detection_ms min/max=$([math]::Round(($lats | Measure-Object -Minimum).Minimum,0))/$([math]::Round(($lats | Measure-Object -Maximum).Maximum,0))") $(if ($okAll) { 'PASS' } else { 'FAIL' }) $d @{ repetitions = $reps }
            }
            'A07R2A' {
                $runs = @()
                foreach ($run in 1, 2) {
                    $o = Join-Path $d "run$run.json"
                    & $exeCap lifecycle --scenario reuse-r2 --cycles 45 --cycle-s 1.0 --out-dir (Join-Path $d "run$run") --out $o 2>&1 | Out-Null
                    $code = $LASTEXITCODE; $j = Read-MfJson $o
                    $runs += [pscustomobject]@{ run = $run; exit = $code; verdict = $(if ($j) { [string]$j.verdict } else { 'NO REPORT' }); handles = $(if ($j) { $j.handles_after_each_cycle } else { $null }); alpc = $(if ($j) { $j.alpc_after_each_cycle } else { $null }); handles_end = $(if ($j) { $j.handles_end_after_settle } else { $null }); alpc_end = $(if ($j) { $j.alpc_final_after_settle } else { $null }); checks = $(if ($j) { $j.r2_checks } else { $null }); census_diff = $(if ($j) { $j.handle_census_diff_by_type_warmup_to_end } else { $null }) }
                    Stop-MfLeftovers
                }
                $ok = (@($runs | Where-Object { $_.verdict -ne 'PASS' }).Count -eq 0) -and $runs.Count -eq 2
                Add-MfResult 'A07R2-A' 'reuse of the same item/source, 2 x (5 warm-up + 40 cycles)' (($runs | ForEach-Object { $h = @($_.handles); "run$($_.run): $($_.verdict) handles baseline(c5)=$($h[4]) max_after=$(($h[5..($h.Count-1)] | Measure-Object -Maximum).Maximum) end=$($_.handles_end) alpc baseline=$(@($_.alpc)[4]) end=$($_.alpc_end)" }) -join ' | ') $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ runs = $runs }
            }
            'A07R2B' {
                $runs = @()
                foreach ($run in 1, 2) {
                    $o = Join-Path $d "run$run.json"
                    & $exeSup switch --cycles 20 --cycle-s 1.5 --out-dir (Join-Path $d "run$run") --out $o 2>&1 | Out-Null
                    $code = $LASTEXITCODE; $j = Read-MfJson $o
                    $runs += [pscustomobject]@{ run = $run; exit = $code; verdict = $(if ($j) { [string]$j.verdict } else { 'NO REPORT' }); handles = $(if ($j) { $j.supervisor_handles_after_each_change } else { $null }); alpc = $(if ($j) { $j.supervisor_alpc_after_each_change } else { $null }); jobs = $(if ($j) { $j.supervisor_job_handles_after_each_change } else { $null }); processes = $(if ($j) { $j.supervisor_process_handles_after_each_change } else { $null }); files = $(if ($j) { $j.supervisor_file_handles_after_each_change } else { $null }); handles_end = $(if ($j) { $j.handles_final_after_settle } else { $null }); alpc_end = $(if ($j) { $j.alpc_final_after_settle } else { $null }); checks = $(if ($j) { $j.checks } else { $null }) }
                    Stop-MfLeftovers
                }
                $ok = (@($runs | Where-Object { $_.verdict -ne 'PASS' }).Count -eq 0) -and $runs.Count -eq 2 -and (Test-MfNoLeftovers)
                Add-MfResult 'A07R2-B' 'change of source with process isolation, 2 x 20 changes' (($runs | ForEach-Object { $h = @($_.handles); "run$($_.run): $($_.verdict) supervisor handles baseline(c5)=$($h[4]) end=$($_.handles_end) alpc baseline=$(@($_.alpc)[4]) end=$($_.alpc_end)" }) -join ' | ') $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ runs = $runs }
            }
            'A08F' {
                $s = Start-MfSource $d 'a08f' 40 'animate' 1280 720 60
                $r = Invoke-MfSession $d 'a08f' $s.Ready 25 @() @('--sched-fps', 60, '--sink-delay-ms', 40, '--verify', 1)
                Stop-MfSource $s 60
                $c = $r.Report; $sch = $c.scheduler; $tp = $c.texture_pool; $so = $c.scheduler_outputs
                $bad = @(Test-MfCommon $r.Outcome $c)
                if (-not ($tp.max_leased_simultaneously -le 4 -and $tp.leased_at_end -eq 0 -and $c.max_frames_held_simultaneously -le 3 -and $so.pts_monotonic_violations -eq 0 -and $sch.skipped_slots -gt 0)) { $bad += 'bounds/skips' }
                Add-MfResult 'A08F' 'overloaded receiver through the worker' ("exit=$($r.Code) skipped_slots=$($sch.skipped_slots) intervals=$($sch.skipped_intervals) new=$($sch.emitted_new) superseded=$($sch.superseded_not_selected) queue_drops=$($c.frames_dropped_queue_full) max_held=$($c.max_frames_held_simultaneously) pool_max_leased=$($tp.max_leased_simultaneously) leased_end=$($tp.leased_at_end) failed=[$($bad -join '; ')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ scheduler = $sch; scheduler_outputs = $so; texture_pool = $tp; outcome = $r.Outcome }
            }
            'A09F' {
                $cases = @()
                $s = Start-MfSource $d 'a09f' 240 'animate' 1280 720 60
                $addCase = { param($name, $r, $ok, $note) $script:cases += [pscustomobject]@{ case = $name; exit = $r.Code; reason = $r.Outcome.reason; stop_to_exit_ms = $r.Outcome.stop_to_exit_ms; forced = $r.Outcome.forced_termination; wall_s = $r.WallS; worker_exit = $r.Outcome.worker_exit_code; ok = ([bool]$ok -and (Test-MfNoWorkers)); note = $note } }
                $script:cases = @()
                $r = Invoke-MfSession $d 'cancel4' $s.Ready 30 @('--cancel-after-s', 4) @('--sched-fps', 60)
                & $addCase 'cancel-after-4s-frames-flowing' $r ($r.Outcome.reason -eq 'cancelled' -and $r.Outcome.stop_to_exit_ms -lt 1500 -and -not $r.Outcome.forced_termination -and $r.Outcome.worker_exit_code -eq 0 -and $r.Report.measured_s -lt 5.5 -and (Test-MfCommon $r.Outcome $r.Report -AllowNonNormal).Count -eq 0) "shutdown_ms=$($r.Report.shutdown_ms)"
                $r = Invoke-MfSession $d 'cancel05' $s.Ready 30 @('--cancel-after-s', 0.5)
                & $addCase 'cancel-after-0.5s' $r ($r.Outcome.reason -eq 'cancelled' -and -not $r.Outcome.forced_termination -and $r.Outcome.worker_exit_code -eq 0) ''
                $r = Invoke-MfSession $d 'timeout3' $s.Ready 30 @('--timeout-s', 3)
                & $addCase 'supervisor-timeout-3s' $r ($r.Outcome.reason -eq 'timeout' -and -not $r.Outcome.forced_termination -and $r.Outcome.worker_exit_code -eq 0) ''
                $r = Invoke-MfSession $d 'plain3' $s.Ready 3 @()
                & $addCase 'plain-3s-normal-end' $r ($r.Outcome.reason -eq 'normal_end' -and $r.Report.shutdown_ms -lt 1500 -and (Test-MfCommon $r.Outcome $r.Report).Count -eq 0) "shutdown_ms=$($r.Report.shutdown_ms)"
                $r = Invoke-MfSession $d 'crash' $s.Ready 30 @() @('--sched-fps', 60, '--fault', 'crash-after-ms=3000')
                & $addCase 'worker-crash-at-3s' $r ($r.Outcome.reason -like 'worker_crashed:*' -and $r.Outcome.exit_confirmed -and $r.Outcome.job_processes_left -eq 0 -and $r.Outcome.worker_exit_code -ne 0) ''
                $r = Invoke-MfSession $d 'kill3' $s.Ready 30 @('--kill-after-s', 3) @('--sched-fps', 60)
                & $addCase 'abrupt-kill-while-receiving-frames' $r ($r.Outcome.reason -eq 'killed_by_test' -and $r.Outcome.exit_confirmed -and $r.Outcome.job_processes_left -eq 0) ''
                $r = Invoke-MfSession $d 'after-kill' $s.Ready 3 @()
                & $addCase 'next-session-after-kill-works' $r ($r.Outcome.reason -eq 'normal_end' -and (Test-MfCommon $r.Outcome $r.Report).Count -eq 0) ''
                $r = Invoke-MfSession $d 'hang' $s.Ready 30 @('--stall-ms', 2000, '--grace-ms', 1500) @('--sched-fps', 60, '--fault', 'hang-after-ms=3000')
                & $addCase 'hung-worker-terminated-after-grace' $r ($r.Outcome.reason -like 'worker_terminated_after_grace:*' -and $r.Outcome.forced_termination -and $r.Outcome.exit_confirmed -and $r.Outcome.job_processes_left -eq 0 -and $r.WallS -lt 14) ''
                # supervisor crash WITH the job: the worker must be gone shortly after
                $rep = Join-Path $d 'report-supcrash.json'; $out = Join-Path $d 'outcome-supcrash.json'
                $sup = Start-MfSupervisor $s.Ready 30 $rep $out @('--die-after-s', 4) @('--sched-fps', 60)
                $sup.WaitForExit(20000) | Out-Null
                $t = [Diagnostics.Stopwatch]::StartNew(); while ($t.Elapsed.TotalSeconds -lt 6 -and (Get-Process -Name 'mf-worker' -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 100 }
                $gone = $null -eq (Get-Process -Name 'mf-worker' -ErrorAction SilentlyContinue)
                $cases += [pscustomobject]@{ case = 'supervisor-crash-with-job'; exit = $sup.ExitCode; reason = 'supervisor aborted'; stop_to_exit_ms = $null; forced = $null; wall_s = $t.Elapsed.TotalSeconds; worker_exit = $null; ok = ($gone -and $sup.ExitCode -ne 0); note = "worker gone $([math]::Round($t.Elapsed.TotalSeconds,2)) s after the supervisor ended" }
                Stop-MfWorkers
                # supervisor crash WITHOUT the job: the worker ends by itself (end of its control input)
                $rep = Join-Path $d 'report-supcrash2.json'; $out = Join-Path $d 'outcome-supcrash2.json'
                $sup = Start-MfSupervisor $s.Ready 30 $rep $out @('--die-after-s', 4, '--no-job') @('--sched-fps', 60)
                $sup.WaitForExit(20000) | Out-Null
                $t = [Diagnostics.Stopwatch]::StartNew(); while ($t.Elapsed.TotalSeconds -lt 10 -and (Get-Process -Name 'mf-worker' -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 100 }
                $gone = $null -eq (Get-Process -Name 'mf-worker' -ErrorAction SilentlyContinue)
                $wr = Read-MfJson $rep
                $cases += [pscustomobject]@{ case = 'supervisor-crash-without-job-worker-ends-itself'; exit = $sup.ExitCode; reason = 'supervisor aborted'; stop_to_exit_ms = $null; forced = $null; wall_s = $t.Elapsed.TotalSeconds; worker_exit = $null; ok = ($gone -and $t.Elapsed.TotalSeconds -le 8 -and $wr -and $wr.stop_reason -eq 'cancelled' -and $wr.frames_live_at_end -eq 0); note = "worker report stop_reason=$($wr.stop_reason)" }
                Stop-MfWorkers
                Stop-MfSource $s 5; if (-not $s.Proc.HasExited) { $s.Proc.Kill() }
                $okAll = (@($cases | Where-Object { -not $_.ok }).Count -eq 0) -and (Test-MfNoLeftovers)
                Add-MfResult 'A09F' 'cancel, timeout and failures of the worker/supervisor' (($cases | ForEach-Object { "$($_.case):$(if ($_.ok) { 'ok' } else { 'FAIL' }):$($_.reason)" }) -join ' | ') $(if ($okAll) { 'PASS' } else { 'FAIL' }) $d @{ cases = $cases }
            }
            'A10F' {
                $inv = Get-MfInventory
                $amd = @($inv | Where-Object { $_.vendor_id -eq '0x1002' -and -not $_.software_adapter }) | Select-Object -First 1
                $nv = @($inv | Where-Object { $_.vendor_id -eq '0x10DE' -and -not $_.software_adapter }) | Select-Object -First 1
                $rows = @()
                foreach ($rd in @($amd, $nv) | Where-Object { $_ }) { foreach ($cp in @($amd, $nv) | Where-Object { $_ }) {
                        $tag = "a10f-$($rd.vendor_id)-$($cp.vendor_id)"
                        $s = Start-MfSource $d $tag 30 'animate' 1920 1080 60 @() $rd.luid
                        $r = Invoke-MfSession $d $tag $s.Ready 8 @() @('--sched-fps', 60, '--adapter-luid', $cp.luid, '--frame-log', (Join-Path $d "frames-$tag.csv"))
                        Stop-MfSource $s 60; $c = $r.Report
                        $ok = ($r.Outcome.reason -eq 'normal_end') -and ($c.frames_processed -gt 100) -and ((Test-MfCommon $r.Outcome $c).Count -eq 0)
                        $rows += [pscustomobject]@{ render = $rd.name; capture = $cp.name; cross_adapter = ($rd.luid -ne $cp.luid); status = $(if ($ok) { 'PASS' } else { 'FAIL' }); frames = $c.frames_processed; fps = $c.mean_fps_processed; reason = $r.Outcome.reason; unique_ids = $c.ids_unique }
                        Start-Sleep -Seconds 2 } }
                $bad = @($rows | Where-Object status -ne 'PASS').Count
                Add-MfResult 'A10F' 'adapter matrix through the worker' (($rows | ForEach-Object { "$($_.render)->$($_.capture): $($_.status) frames=$($_.frames) fps=$([math]::Round([double]$_.fps,1))" }) -join ' | ') $(if ($rows.Count -ge 2 -and $bad -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ rows = $rows }
            }
            'A11R2' {
                $runs = @()
                foreach ($run in 1, 2, 3) {
                    $tag = "a11r2-$run"
                    $s = Start-MfSource $d $tag ($P.a11Dur + 50) 'animate' 1920 1080 60
                    $hdir = Join-Path $d "h-$run"; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
                    & $exeHar monitor --pid $s.Proc.Id --label $tag --interval-ms 1000 --duration-s $($P.a11Dur) --warmup-s 0 --gpu --gpu-interval-ms 5000 --threads-interval-ms 0 --out $hdir 2>&1 | Out-Null
                    $rd = Get-ChildItem -LiteralPath $hdir -Directory | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
                    $hs = Read-MfJson (Join-Path $rd 'summary.json')
                    $luid = $s.Info['adapter_luid']
                    Stop-MfSource $s 5; if (-not $s.Proc.HasExited) { try { $s.Proc.Kill() } catch {} }
                    $gpuRows = @(Import-Csv -LiteralPath (Join-Path $rd 'gpu.csv'))
                    $reads = @(Import-Csv -LiteralPath (Join-Path $rd 'gpu_reads.csv'))
                    $samples = @(Import-Csv -LiteralPath (Join-Path $rd 'samples.csv'))
                    $gaps = @(); for ($i = 1; $i -lt $reads.Count; $i++) { $gaps += ([double]$reads[$i].read_start_ms - [double]$reads[$i - 1].read_start_ms) }
                    $gapsOk = ($gaps.Count -ge ($P.a11Dur / 5 - 7)) -and (@($gaps | Where-Object { $_ -lt 4800 -or $_ -gt 5200 }).Count -eq 0)
                    $distinctT = @($gpuRows | ForEach-Object { $_.t_mono_ms } | Sort-Object -Unique).Count
                    $readsWithRows = @($reads | Where-Object { [int]$_.rows_written -gt 0 }).Count
                    $pidsOk = @($gpuRows | Where-Object { [int]$_.pid -ne $s.Proc.Id }).Count -eq 0
                    $luidOk = @($gpuRows | Where-Object { $_.luid -ieq $luid }).Count -gt 0
                    $threadsNa = @($samples | Where-Object { $_.threads -ne 'NA' }).Count -eq 0
                    $tc = $hs.sampling.tick_total_cost_us_incl_gpu_read; $h1 = $hs.sampling.tick_total_cost_us_first_half; $h2 = $hs.sampling.tick_total_cost_us_second_half
                    $checks = [ordered]@{
                        tick_total_p95_lt_5ms = ($tc.p95 -lt 5000)
                        harness_cpu_lt_1pct = ($hs.harness_self.cpu_pct_of_one_core -lt 1)
                        interval_error_p95_lt_20ms = ($hs.sampling.interval_error_abs_ms.p95 -lt 20)
                        gpu_availability_ok = ([string]$hs.availability.gpu -like 'OK*')
                        gpu_rows_only_for_pid_and_expected_luid = ($pidsOk -and $luidOk)
                        gpu_reads_30plus_spaced_5s = ($gapsOk -and $reads.Count -ge ($P.a11Dur / 5 - 6))
                        one_time_stamp_per_read = ($distinctT -eq $readsWithRows)
                        threads_disabled = (([string]$hs.availability.threads -like 'DISABLED*') -and $threadsNa)
                        no_late_ticks = ($hs.sampling.late_ticks_skipped -eq 0)
                        no_growth_of_tick_cost = ($h2.p95 -le 1.5 * $h1.p95 + 500)
                    }
                    $fails = @($checks.Keys | Where-Object { -not $checks[$_] })
                    $runs += [pscustomobject]@{ run = $run; ok = ($fails.Count -eq 0); failed = $fails; target_pid = $s.Proc.Id; render_luid = $luid
                        tick_total_us = $tc; tick_with_gpu_us = $hs.sampling.tick_total_cost_us_ticks_with_gpu_read; tick_without_gpu_us = $hs.sampling.tick_total_cost_us_ticks_without_gpu_read; first_half_us = $h1; second_half_us = $h2
                        tick_cost_excl_gpu_us_legacy_metric = $hs.sampling.sample_cost_us; interval_error_abs_ms = $hs.sampling.interval_error_abs_ms; gpu_read_cost_us = $hs.sampling.gpu_read_cost_us; gpu_reads = $hs.sampling.gpu_reads; late_ticks = $hs.sampling.late_ticks_skipped
                        harness_cpu_pct_one_core = $hs.harness_self.cpu_pct_of_one_core; harness_peak_ws_mib = ($hs.harness_self.peak_working_set_bytes / $MiB); samples = $hs.samples; data_bytes = @{ samples_csv = (Get-Item (Join-Path $rd 'samples.csv')).Length; gpu_csv = (Get-Item (Join-Path $rd 'gpu.csv')).Length; gpu_reads_csv = (Get-Item (Join-Path $rd 'gpu_reads.csv')).Length }
                        gpu_gap_ms_min_max = @(($gaps | Measure-Object -Minimum).Minimum, ($gaps | Measure-Object -Maximum).Maximum); gpu_availability = [string]$hs.availability.gpu; threads_availability = [string]$hs.availability.threads }
                }
                $allOk = (@($runs | Where-Object { -not $_.ok }).Count -eq 0) -and $runs.Count -eq 3
                Add-MfResult 'A11R2' 'harness profile for capture/encode benchmarks (3 x 180 s)' (($runs | ForEach-Object { "run$($_.run): $(if ($_.ok) { 'ok' } else { 'FAIL[' + ($_.failed -join ',') + ']' }) tick p95=$([math]::Round($_.tick_total_us.p95/1000,3))ms p99=$([math]::Round($_.tick_total_us.p99/1000,3))ms max=$([math]::Round($_.tick_total_us.max/1000,3))ms cpu=$([math]::Round($_.harness_cpu_pct_one_core,3))% interval_err_p95=$([math]::Round($_.interval_error_abs_ms.p95,3))ms gpu_reads=$($_.gpu_reads)" }) -join ' | ') $(if ($allOk) { 'PASS' } else { 'FAIL' }) $d @{ runs = $runs }
            }
            'A13F' {
                $s = Start-MfSource $d 'a13f' 90 'animate' 1280 720 60
                $cases = @()
                foreach ($c13 in @(@('worker-inject-device', @('--inject', 'device')), @('worker-inject-session-start', @('--inject', 'session-start')), @('worker-unknown-fault', @('--fault', 'nonsense')))) {
                    $r = Invoke-MfSession $d $c13[0] $s.Ready 3 @() $c13[1]
                    $cases += [pscustomobject]@{ case = $c13[0]; exit = $r.Code; reason = $r.Outcome.reason; ok = ($r.Outcome.reason -like 'worker_init_error:*' -and $r.Outcome.exit_confirmed -and $r.Outcome.job_processes_left -eq 0 -and -not $r.Outcome.report_present) }
                }
                $outUr = Join-Path $d 'out-unwritable-report.json'
                & $exeSup run --ready-file $s.Ready --duration-s 2 --report (Join-Path $d 'no-such-dir\r.json') --out $outUr 2>&1 | Out-Null
                $o = Read-MfJson $outUr
                $cases += [pscustomobject]@{ case = 'worker-unwritable-report'; exit = $LASTEXITCODE; reason = $o.reason; ok = ($o.reason -like 'worker_init_error:*' -and $o.exit_confirmed -and $o.job_processes_left -eq 0) }
                $o = & $exeSup run --ready-file $s.Ready --duration-s 3 --report (Join-Path $d 'rep-wg.json') --out (Join-Path $d 'out-wg.json') --expect-generation 0123456789ABCDEF 2>&1 | Out-String; $code = $LASTEXITCODE
                $cases += [pscustomobject]@{ case = 'supervisor-wrong-generation'; exit = $code; reason = ($o.Trim() -replace '\s+', ' '); ok = ($code -eq 2 -and $o -match 'refused' -and -not (Test-Path (Join-Path $d 'out-wg.json'))) }
                $noGen = Join-Path $d 'ready-nogen.txt'
                (Get-Content -LiteralPath $s.Ready) | Where-Object { $_ -notlike 'generation=*' } | Set-Content -LiteralPath $noGen
                $o = & $exeSup run --ready-file $noGen --duration-s 3 --report (Join-Path $d 'rep-ng.json') --out (Join-Path $d 'out-ng.json') 2>&1 | Out-String; $code = $LASTEXITCODE
                $cases += [pscustomobject]@{ case = 'supervisor-ready-file-without-generation'; exit = $code; reason = ($o.Trim() -replace '\s+', ' '); ok = ($code -eq 2 -and $o -match 'refused' -and -not (Test-Path (Join-Path $d 'out-ng.json'))) }
                $s.Proc.Kill(); $s.Proc.WaitForExit(5000) | Out-Null
                $o = & $exeSup run --ready-file $s.Ready --duration-s 3 --report (Join-Path $d 'rep-dead.json') --out (Join-Path $d 'out-dead.json') 2>&1 | Out-String; $code = $LASTEXITCODE
                $cases += [pscustomobject]@{ case = 'supervisor-dead-source-stale-ready-file'; exit = $code; reason = ($o.Trim() -replace '\s+', ' '); ok = ($code -eq 2 -and $o.Trim().Length -gt 0 -and -not (Test-Path (Join-Path $d 'out-dead.json'))) }
                $ok = (@($cases | Where-Object { -not $_.ok }).Count -eq 0) -and (Test-MfNoLeftovers)
                Add-MfResult 'A13F' 'fault injection in the changed paths' (($cases | ForEach-Object { "$($_.case):$(if ($_.ok) { 'ok' } else { 'FAIL' })" }) -join ' ') $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ cases = $cases }
            }
            'A14F' {
                $s = Start-MfSource $d 'a14f' 45 'animate' 1920 1080 60
                $fl = Join-Path $d 'frames.csv'
                $r = Invoke-MfSession $d 'a14f' $s.Ready 30 @() @('--sched-fps', 60, '--frame-log', $fl)
                Stop-MfSource $s 60; $c = $r.Report
                $rows = Import-Csv -LiteralPath $fl; $freq = [decimal]$c.qpc_freq
                $bad1 = 0; $bad2 = 0
                foreach ($row in $rows) {
                    $calc = [math]::Floor([decimal]$row.sys_raw_100ns * $freq / 10000000)
                    if ([decimal]$row.system_relative_qpc -ne $calc) { $bad1++ }
                    if (-not ([int64]$row.arrival_qpc -le [int64]$row.pre_sys_qpc -and [int64]$row.pre_sys_qpc -le [int64]$row.post_sys_qpc)) { $bad2++ }
                }
                $srcFreq = $s.Info['qpc_freq']
                $ok = ((Test-MfCommon $r.Outcome $c).Count -eq 0) -and ($bad1 -eq 0) -and ($bad2 -eq 0) -and ([int64]$srcFreq -eq [int64]$c.qpc_freq) -and ($rows.Count -gt 1000)
                Add-MfResult 'A14F' 'clock model through the worker' ("rows=$($rows.Count) conversion_mismatches=$bad1 order_violations=$bad2 qpc_freq worker=$($c.qpc_freq) source=$srcFreq stopwatch=$([Diagnostics.Stopwatch]::Frequency)") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ sys_read_cost_ms = $c.system_relative_time_read_cost_ms; arrival_minus_sys = $c.callback_latency_ms_arrival_minus_systemrelativetime; arrival_interval_ms = $c.arrival_interval_ms }
            }
            default { Write-Warning "unknown scenario $sc" }
        }
    } catch {
        Add-MfResult $sc "scenario $sc" ("ERROR: " + $_.Exception.Message) 'FAIL' $d
    } finally {
        $sw.Stop(); $script:active += $sw.Elapsed.TotalSeconds
        ('{0},{1},{2},{3:N1}' -f (Get-Date -Format 's'), $BudgetPhase, $sc, $sw.Elapsed.TotalSeconds) | Add-Content -LiteralPath $ledger
        Stop-MfLeftovers
    }
}
$manifestAfter = $null
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath | Out-Host
    $manifestAfter = $LASTEXITCODE
}
$payload = [pscustomobject]@{ generated = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); script_sha256 = $scriptHash; manifest = $ManifestPath; manifest_verify_before_exit = $manifestBefore; manifest_verify_after_exit = $manifestAfter; binaries = @($binInfo); active_measurement_minutes = [math]::Round($script:active / 60.0, 1); results = $results }
$path = Join-Path $OutDir $ResultsFile
$payload | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath $path -Encoding utf8
Write-Host ("ACTIVE MEASUREMENT: {0:N1} min. Results: {1}" -f ($script:active / 60.0), $path)
if ($results.Count -eq 0) { Write-Host 'NO SCENARIO WAS EXECUTED - this is NOT a pass.'; exit 2 }
if ($ManifestPath -and $manifestAfter -ne 0) { Write-Host 'MANIFEST VERIFICATION AFTER THE RUN FAILED - the results cannot be attributed to the recorded files.'; exit 1 }
$fail = @($results | Where-Object status -eq 'FAIL').Count
if ($fail -gt 0) { exit 1 }
exit 0
