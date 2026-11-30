#requires -Version 7.0
<#
.SYNOPSIS
  P01-0 measurement scenarios H01-H05, H10 and the GPU-counter plumbing check. LONG-RUNNING (about 33 minutes of
  active measurement in total) and therefore never part of the quick quality gate: it is invoked explicitly, or by
  `scripts/quality.ps1 -Mode measure`.
.DESCRIPTION
  The acceptance criteria below were written BEFORE the first run and must not be edited after the fact to obtain a
  pass. Their SHA-256 (of this script) is stored with every result. Raw data goes to perf-results/ (ignored by Git).
  Statuses: PASS / FAIL / BLOCKED (a precondition of the test was not met: the test did not test what it claims).
  Exit code: 0 = all executed scenarios PASS; 1 = any FAIL; 2 = any BLOCKED (and no FAIL).
#>
[CmdletBinding()]
param(
    [string[]]$Scenarios = @('H01', 'H02', 'H03', 'H04', 'H05', 'H10', 'GPUPROBE', 'TESTS'),
    [string]$OutDir = 'perf-results/p010',
    [string]$ResultsFile = 'results.json',
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1')
. (Join-Path $PSScriptRoot 'measure-lib.ps1')

$MiB = 1048576.0
$h = Join-Path $repo 'target\release\mf-harness.exe'
$t = Join-Path $repo 'target\release\mf-target.exe'
if (-not $SkipBuild) {
    cargo build --workspace --release --locked 2>&1 | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Error 'release build failed'; exit 1 }
}
foreach ($exe in $h, $t) { if (-not (Test-Path $exe)) { Write-Error "missing $exe"; exit 2 } }

# pwsh -File passes an array argument as ONE string: split on commas/semicolons explicitly.
$Scenarios = @($Scenarios | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$pwrLine = (powercfg /getactivescheme 2>$null) -replace 'GUID: \S+', ''
$sideProcs = @('SteelSeriesGG', 'SteelSeriesGGEZ', 'SteelSeriesSonar', 'SteelSeriesEngine', 'SteelSeriesMoments', 'SteelSeriesPrism') | ForEach-Object { "$_=$([bool](Get-Process -Name $_ -ErrorAction SilentlyContinue))" }
$binInfo = foreach ($b in $h, $t) { [pscustomobject]@{ file = (Split-Path $b -Leaf); sha256 = (Get-FileHash -LiteralPath $b -Algorithm SHA256).Hash; bytes = (Get-Item $b).Length; modified = (Get-Item $b).LastWriteTime.ToString('s') } }
$srcState = [pscustomobject]@{
    cargo_lock_sha256 = (Get-FileHash -LiteralPath (Join-Path $repo 'Cargo.lock') -Algorithm SHA256).Hash
    rust_toolchain = ((Get-Content (Join-Path $repo 'rust-toolchain.toml') | Where-Object { $_ -match 'channel' }) -join ' ').Trim()
    rustc = (rustc -V)
    git_head = (git -C $repo rev-parse --short HEAD)
    git_dirty_files = @(git -C $repo status --short).Count
    sources_sha256 = ((Get-ChildItem (Join-Path $repo 'poc') -Recurse -File -Include *.rs, Cargo.toml | Sort-Object FullName | ForEach-Object { (Get-FileHash $_.FullName -Algorithm SHA256).Hash }) -join '' | ForEach-Object { [BitConverter]::ToString([System.Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($_))).Replace('-', '') })
}
$environment = [pscustomobject]@{ os = ((cmd /c ver | Where-Object { $_ }) -join ' '); power_plan = ($pwrLine -join ' ').Trim(); steelseries_processes = $sideProcs; binaries = @($binInfo); sources = $srcState; sampling_defaults = 'interval 1000 ms (H10 also 100 ms), threads every 5000 ms, warm-up per scenario, release binaries' }
$results = [System.Collections.Generic.List[object]]::new()
$activeSeconds = 0.0

function Get-Summary([string]$dir) { Get-Content -LiteralPath (Join-Path $dir 'summary.json') -Raw | ConvertFrom-Json }

function Get-RunDir([string]$label) {
    Get-ChildItem -LiteralPath $OutDir -Directory | Where-Object { $_.Name -like "$label-*" } | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
}

function Test-NoLeftovers([string[]]$names = @('mf-target')) {
    $left = @(Get-Process -Name $names -ErrorAction SilentlyContinue)
    return $left.Count -eq 0
}

function Add-Result([string]$id, [string]$name, [string]$criteria, [string]$expected, [string]$actual, [string]$status, [string]$dir, $extra = $null) {
    $results.Add([pscustomobject]@{
            id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); criteria = $criteria; expected = $expected; actual = $actual
            status = $status; evidence = $dir; script_sha256 = $scriptHash; extra = $extra
        })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}

function Invoke-HarnessRun([string]$label, [string[]]$targetArgs, [int]$duration, [int]$warmup, [int]$interval = 1000) {
    $a = @('run', '--label', $label, '--interval-ms', $interval, '--duration-s', $duration, '--warmup-s', $warmup, '--out', $OutDir, '--', $t) + $targetArgs
    & $h @a | Out-Host
    $code = $LASTEXITCODE
    $dir = Get-RunDir $label
    return @{ Code = $code; Dir = $dir; Summary = (Get-Summary $dir) }
}

function Get-Trend($sum, [string]$metric) { $sum.trends.$metric }

# --------------------------------------------------------------------------------------------------------------------
# PRE-REGISTERED CRITERIA (written before the first run; see header)
#   P01-0R (Task 003, written BEFORE the P01-0R measurements): the ORIGINAL criteria below are UNCHANGED and apply to the final build.
#     Additions: H10 = three independent 1000 ms runs of 180 s (each must meet the criteria; all results are reported), one 100 ms run of 60 s,
#     one informative 1000 ms run with the thread metric off; extra NON-blocking goal: p95 sample cost < 3 ms; TESTS = the named H06-H09 /
#     process-control / analysis-limit tests must be reported ok; default scenarios: H01-H05, H10, GPUPROBE, TESTS (the dwm.exe monitor scenario 'GPU'
#     was BLOCKED by design in P01-0 and is replaced by GPUPROBE here and by own-process GPU tests in P01-A).
#   Trend method/params: docs/PERFORMANCE.md §5 + poc/measurement-harness/src/stats.rs (z>=3.0, tail=50%,
#   memory floor 0.5 MiB/min and 1 MiB growth, count floor 1/min and 4 units, minimum window 120 s).
#   H01 stable 64 MiB, 240 s, warm-up 60 s      -> private_bytes, handles, threads all STABLE; median private bytes 60..90 MiB;
#                                                  >= 230 samples; target exit 0.
#   H02 leak 1 MiB/min, 600 s, warm-up 60 s     -> private_bytes GROWING with tail slope 0.7..1.3 MiB/min; handles STABLE.
#   H03 warm-up ramp 60 s to 64 MiB, 300 s      -> analysed with warm-up 0: private_bytes WARMUP_THEN_STABLE (never GROWING);
#                                                  re-analysed with warm-up 60: STABLE.
#   H04 alloc/free 32 MiB cycle (20 s), 240 s   -> private_bytes != GROWING; oscillation amplitude (max-min) >= 16 MiB observed,
#                                                  otherwise BLOCKED (the test would not exercise oscillation).
#   H05 +20 handles/min up to 128, 300 s        -> handles GROWING with tail slope 14..26 /min; private_bytes != GROWING;
#                                                  target exits 0 and no mf-target process remains (handles released).
#   H10 harness overhead (stable target)        -> at 1000 ms interval, mean CPU < 1 % of ONE core, peak working set < 20 MiB,
#                                                  p95 sample cost < 5 ms, p95 |interval error| < 20 ms; at 100 ms interval,
#                                                  mean CPU < 5 % of one core. (Budget proposals; results are reported either way.)
#   GPU  plumbing check on a GPU-using system process (dwm.exe, read-only) -> counters open; >= 1 engine row and >= 1 memory
#        row attributed to that PID; adapter LUIDs present; if the counters cannot be read: BLOCKED with the reason.
#   GPUPROBE (added after run 1, criterion written BEFORE its first run): 'mf-harness gpu-probe --pid <dwm.exe> --samples 3' exits 0,
#        prints >= 1 engine line and >= 1 memory line for the PID after priming, and >= 1 distinct adapter LUID; else BLOCKED.
#   RUN 2 (after run 1: H10@1000ms FAILED the 5 ms cost budget; cause measured = Toolhelp snapshot; tool changed to
#        NtQuerySystemInformation). Criteria unchanged; run 1 result is kept in results-run1.json.
# --------------------------------------------------------------------------------------------------------------------

foreach ($sc in $Scenarios) {
    switch ($sc) {
        'H01' {
            $r = Invoke-HarnessRun 'h01' @('stable', '--mib', '64', '--duration-s', '260') 240 60
            $s = $r.Summary; $pb = Get-Trend $s 'private_bytes'; $hd = Get-Trend $s 'handles'; $th = Get-Trend $s 'threads'
            $med = $s.metrics.private_bytes.median / $MiB
            $ok = ($pb.verdict -eq 'STABLE') -and ($hd.verdict -eq 'STABLE') -and ($th.verdict -eq 'STABLE') -and ($med -ge 60 -and $med -le 90) -and ($s.samples -ge 230)
            $activeSeconds += $s.harness_wall_s
            Add-Result 'H01' 'stable process' 'private/handles/threads STABLE; median 60..90 MiB; >=230 samples' 'STABLE x3' ("private=$($pb.verdict) handles=$($hd.verdict) threads=$($th.verdict) median=$([math]::Round($med,1)) MiB samples=$($s.samples) tail_slope=$([math]::Round($pb.tail_slope_per_min/$MiB,3)) MiB/min") $(if ($ok) { 'PASS' } else { 'FAIL' }) $r.Dir
        }
        'H02' {
            $r = Invoke-HarnessRun 'h02' @('leak', '--base-mib', '16', '--mib-per-min', '1', '--max-mib', '128', '--duration-s', '620') 600 60
            $s = $r.Summary; $pb = Get-Trend $s 'private_bytes'; $hd = Get-Trend $s 'handles'
            $slope = $pb.tail_slope_per_min / $MiB
            $ok = ($pb.verdict -eq 'GROWING') -and ($slope -ge 0.7 -and $slope -le 1.3) -and ($hd.verdict -eq 'STABLE')
            $activeSeconds += $s.harness_wall_s
            Add-Result 'H02' 'controlled growth 1 MiB/min' 'private GROWING, tail slope 0.7..1.3 MiB/min, handles STABLE' 'GROWING ~1.0 MiB/min' ("private=$($pb.verdict) slope=$([math]::Round($slope,3)) MiB/min (z=$([math]::Round($pb.tail_z,1))) handles=$($hd.verdict) samples=$($s.samples)") $(if ($ok) { 'PASS' } else { 'FAIL' }) $r.Dir
        }
        'H03' {
            $r = Invoke-HarnessRun 'h03' @('warmup', '--limit-mib', '64', '--ramp-s', '60', '--duration-s', '320') 300 0
            $s = $r.Summary; $pb = Get-Trend $s 'private_bytes'
            $re = & $h analyze --in $r.Dir --warmup-s 60 | ConvertFrom-Json
            $v2 = $re.trends.private_bytes.verdict
            $ok = ($pb.verdict -eq 'WARMUP_THEN_STABLE') -and ($v2 -eq 'STABLE')
            $activeSeconds += $s.harness_wall_s
            Add-Result 'H03' 'cache warm-up then stable' 'warm-up 0 => WARMUP_THEN_STABLE; warm-up 60 => STABLE; never GROWING' 'WARMUP_THEN_STABLE / STABLE' ("warmup0=$($pb.verdict) warmup60=$v2 tail_slope=$([math]::Round($pb.tail_slope_per_min/$MiB,3)) MiB/min") $(if ($ok) { 'PASS' } else { 'FAIL' }) $r.Dir
        }
        'H04' {
            $r = Invoke-HarnessRun 'h04' @('cycle', '--mib', '32', '--period-s', '20', '--duration-s', '260') 240 60
            $s = $r.Summary; $pb = Get-Trend $s 'private_bytes'
            $amp = ($s.metrics.private_bytes.max - $s.metrics.private_bytes.min) / $MiB
            $activeSeconds += $s.harness_wall_s
            if ($amp -lt 16) {
                Add-Result 'H04' 'alloc/free cycles' 'oscillation >= 16 MiB observed AND verdict != GROWING' 'oscillation observed' ("amplitude only $([math]::Round($amp,1)) MiB: allocator retained memory or test did not oscillate; verdict=$($pb.verdict)") 'BLOCKED' $r.Dir
            } else {
                $ok = $pb.verdict -ne 'GROWING'
                Add-Result 'H04' 'alloc/free cycles' 'oscillation >= 16 MiB observed AND verdict != GROWING' 'STABLE (not GROWING)' ("verdict=$($pb.verdict) amplitude=$([math]::Round($amp,1)) MiB tail_slope=$([math]::Round($pb.tail_slope_per_min/$MiB,3)) MiB/min min=$([math]::Round($s.metrics.private_bytes.min/$MiB,1)) max=$([math]::Round($s.metrics.private_bytes.max/$MiB,1))") $(if ($ok) { 'PASS' } else { 'FAIL' }) $r.Dir
            }
        }
        'H05' {
            $r = Invoke-HarnessRun 'h05' @('handles', '--per-min', '20', '--max', '128', '--duration-s', '320') 300 30
            $s = $r.Summary; $hd = Get-Trend $s 'handles'; $pb = Get-Trend $s 'private_bytes'
            $slope = $hd.tail_slope_per_min
            $clean = (Test-NoLeftovers) -and ($null -eq $s.target_exit_code -or $s.target_exit_code -eq 0 -or $s.ended_reason -eq 'duration_elapsed')
            $ok = ($hd.verdict -eq 'GROWING') -and ($slope -ge 14 -and $slope -le 26) -and ($pb.verdict -ne 'GROWING') -and $clean
            $activeSeconds += $s.harness_wall_s
            Add-Result 'H05' 'handle growth' 'handles GROWING tail slope 14..26/min; private != GROWING; no leftover process' 'GROWING ~20/min' ("handles=$($hd.verdict) slope=$([math]::Round($slope,2))/min (z=$([math]::Round($hd.tail_z,1))) private=$($pb.verdict) first=$($s.metrics.handles.first) last=$($s.metrics.handles.last) leftover_free=$clean") $(if ($ok) { 'PASS' } else { 'FAIL' }) $r.Dir
        }
        { $_ -in 'H10', 'H10S' } {
            # P01-0R: three independent 1000 ms runs (180 s each), one 100 ms run (60 s), and one informative 1000 ms run
            # with the thread metric disabled (60 s). ALL results are reported; the criteria are the original ones.
            # H10S (Task 004, Q-16 closure): ONE 1000 ms run of 60 s with the original H10 criteria. It verifies the orchestrator
            # end-to-end on a real measurement; it is NOT a re-validation of H10 (no three 180 s runs) and is reported as such.
            $plan = if ($sc -eq 'H10S') { @(@{ Interval = 1000; Dur = 60; Extra = @(); Info = $false }) } else { @(
                @{ Interval = 1000; Dur = 180; Extra = @(); Info = $false }, @{ Interval = 1000; Dur = 180; Extra = @(); Info = $false }, @{ Interval = 1000; Dur = 180; Extra = @(); Info = $false },
                @{ Interval = 100; Dur = 60; Extra = @(); Info = $false }, @{ Interval = 1000; Dur = 60; Extra = @('--threads-interval-ms', '0'); Info = $true }
            ) }
            $k = 0
            foreach ($cfg in $plan) {
                $k++
                $iv = $cfg.Interval; $dur = $cfg.Dur
                $lab = if ($sc -eq 'H10S') { 'h10s' } else { 'h10' }
                $innerOut = Join-Path $OutDir "$lab-inner-$iv-$k"
                if ($sc -eq 'H10S') { $innerOut = "$innerOut-$(Get-Date -Format 'yyyyMMddHHmmss')" }
                New-Item -ItemType Directory -Force -Path $innerOut | Out-Null
                $argList = @('run', '--label', "${lab}i$iv-$k", '--interval-ms', "$iv", '--duration-s', "$dur", '--warmup-s', '0', '--out', $innerOut) + $cfg.Extra + @('--', $t, 'stable', '--mib', '32', '--duration-s', "$($dur + 15)")
                $p = Start-Process -FilePath $h -ArgumentList $argList -PassThru -WindowStyle Hidden
                Start-Sleep -Seconds 2
                & $h monitor --pid $p.Id --label "${lab}o$iv-$k" --interval-ms 1000 --duration-s ($dur - 6) --warmup-s 0 --threads-interval-ms 0 --out $OutDir | Out-Host
                $p.WaitForExit()
                $activeSeconds += $dur
                $outerDir = Get-RunDir "${lab}o$iv-$k"
                $outer = Get-Summary $outerDir
                $innerDir = Get-ChildItem -LiteralPath $innerOut -Directory | Select-Object -Last 1 -ExpandProperty FullName
                $inner = Get-Summary $innerDir
                $cpuMean = $outer.metrics.cpu_pct_core.mean
                $wsMax = $outer.metrics.working_set.max / $MiB
                $cost95 = $inner.sampling.sample_cost_us.p95 / 1000.0
                $err95 = $inner.sampling.abs_interval_error_ms.p95
                $bytesPerSample = $inner.output_bytes_samples_csv / [math]::Max(1, $inner.samples)
                if ($iv -eq 1000) { $ok = ($cpuMean -lt 1.0) -and ($wsMax -lt 20) -and ($cost95 -lt 5) -and ($err95 -lt 20) } else { $ok = ($cpuMean -lt 5.0) }
                $ok = $ok -and ($inner.samples -gt 0) -and (Test-NoLeftovers)
                $goal3 = ($cost95 -lt 3)
                $thr = $inner.sampling.threads_read_cost_us
                $extra = @{ run = $k; interval_ms = $iv; duration_s = $dur; informative_threads_off = $cfg.Info; outer_cpu_pct_core_mean = $cpuMean; outer_working_set_max_mib = $wsMax; inner_self_cpu_pct_one_core = $inner.harness_self.cpu_pct_of_one_core; inner_self_cpu_pct_machine = $inner.harness_self.cpu_pct_of_machine; inner_peak_ws_mib = ($inner.harness_self.peak_working_set_bytes / $MiB); sample_cost_us_p95 = $inner.sampling.sample_cost_us.p95; sample_cost_us_mean = $inner.sampling.sample_cost_us.mean; margin_to_5ms_ms = (5 - $cost95); goal_p95_below_3ms_met = $goal3; threads_read_cost_us_p95 = $thr.p95; threads_reads = $thr.n; abs_interval_error_ms_p95 = $err95; abs_interval_error_ms_max = $inner.sampling.abs_interval_error_ms.max; csv_bytes_total = $inner.output_bytes_samples_csv; csv_bytes_per_sample = $bytesPerSample; samples = $inner.samples }
                $tag = if ($cfg.Info) { ' [informative, threads off]' } else { '' }
                $rid = if ($sc -eq 'H10S') { "H10S@${iv}ms#$k" } else { "H10@${iv}ms#$k" }
                if ($sc -eq 'H10S') { $tag = ' [short orchestrator verification, NOT an H10 re-validation]' }
                Add-Result $rid "harness own overhead$tag" 'original: 1000ms: CPU<1% of one core, WS<20MiB, p95 cost<5ms, p95 interval err<20ms; 100ms: CPU<5% of one core; extra goal p95<3ms (non-blocking)' 'within budget' ("outerCPU=$([math]::Round($cpuMean,3))% of one core  selfCPU=$([math]::Round($inner.harness_self.cpu_pct_of_one_core,3))%  WSmax=$([math]::Round($wsMax,1)) MiB  cost p95=$([math]::Round($cost95,3)) ms (margin to 5 ms: $([math]::Round(5-$cost95,2)) ms; <3 ms goal: $goal3)  interval err p95=$([math]::Round($err95,2)) ms  bytes/sample=$([math]::Round($bytesPerSample,0))") $(if ($ok) { 'PASS' } else { 'FAIL' }) $outerDir $extra
            }
        }
        'TESTS' {
            # H06-H09 evidence: the deterministic suites are executed and the named tests must be reported ok.
            $o = (& cargo test -p measurement-harness --locked -- --test-threads 4 2>&1 | Out-String)
            $code = $LASTEXITCODE
            $activeSeconds += 60
            $need = @('h06_normal_exit_of_target_is_recorded_and_data_kept', 'h06_unexpected_termination_is_detected_and_data_kept', 'h07_invalid_inputs_are_rejected_without_panic', 'h07_unwritable_output_location_is_an_output_error', 'h07_unavailable_gpu_data_is_reported_not_zeroed', 'h07_protected_system_process_is_handled_without_panic', 'h08_cancel_stops_cleanly_saves_data_and_leaves_no_process', 'h09_linear_one_mib_per_minute_is_growing_with_correct_slope', 'h09_plateau_after_ramp_is_warmup_not_growth', 'h09_sawtooth_alloc_free_cycle_is_stable', 'pc1_default_mode_leaves_no_process_in_20_repetitions', 'pc3_pc4_injected_faults_never_run_the_child_and_leave_nothing', 'pc7_killing_the_harness_itself_kills_the_tree_and_pc8_spares_unrelated_processes', 'analysis_is_bounded_in_time_and_memory_for_all_sizes', 'damaged_files_are_incomplete_and_never_stable')
            $missing = Get-MissingNamedTests $o $need
            $passed = Get-PassedTestCount $o
            $ok = ($code -eq 0) -and ($missing.Count -eq 0) -and ($passed -gt 0)
            Add-Result 'TESTS' 'H06-H09 deterministic suites (process control, errors, cancel, statistics, analysis limits)' 'cargo test exit 0 and all named tests reported ok' 'all named tests ok' ("exit=$code passed=$passed missing=[$($missing -join ', ')]") $(if ($ok) { 'PASS' } else { 'FAIL' }) '' @{ tests_passed = $passed }
        }        'GPU' {
            $dwm = Get-Process -Name dwm -ErrorAction SilentlyContinue | Select-Object -First 1
            if (-not $dwm) { Add-Result 'GPU' 'GPU counters plumbing' 'see header' 'counters read for a GPU-using process' 'dwm.exe not found' 'BLOCKED' ''; break }
            & $h monitor --pid $dwm.Id --label gpu --interval-ms 1000 --duration-s 8 --warmup-s 0 --gpu --out $OutDir | Out-Host
            $activeSeconds += 8
            $dir = Get-RunDir 'gpu'
            if (-not $dir) { Add-Result 'GPU' 'GPU counters plumbing' 'see header' 'counters read for a GPU-using process' 'monitor refused (e.g. access denied for dwm.exe)' 'BLOCKED' ''; break }
            $s = Get-Summary $dir
            $g = if (Test-Path (Join-Path $dir 'gpu.csv')) { @(Get-Content (Join-Path $dir 'gpu.csv') | Select-Object -Skip 1) } else { @() }
            $eng = @($g | Where-Object { $_ -match ',engine_util_pct,' }); $mem = @($g | Where-Object { $_ -match ',mem_dedicated_bytes,|,mem_shared_bytes,' })
            $luids = @($g | ForEach-Object { ($_ -split ',')[3] } | Sort-Object -Unique)
            $types = @($eng | ForEach-Object { (($_ -split ',')[4] -split '\|')[1] } | Sort-Object -Unique)
            $note = "gpu_status=$($s.availability.gpu) engine_rows=$($eng.Count) memory_rows=$($mem.Count) adapters=$($luids.Count) engine_types=[$($types -join '; ')]"
            if ($eng.Count -ge 1 -and $mem.Count -ge 1 -and $luids.Count -ge 1) { Add-Result 'GPU' 'GPU counters plumbing' 'engine+memory rows attributed to PID, LUIDs present' 'counters read for a GPU-using process' $note 'PASS' $dir @{ luids = $luids; engine_types = $types } }
            else { Add-Result 'GPU' 'GPU counters plumbing' 'engine+memory rows attributed to PID, LUIDs present' 'counters read for a GPU-using process' $note 'BLOCKED' $dir }
        }
        'GPUPROBE' {
            $dwm = Get-Process -Name dwm -ErrorAction SilentlyContinue | Select-Object -First 1
            if (-not $dwm) { Add-Result 'GPUPROBE' 'GPU counters via gpu-probe' 'see header' 'engine+memory lines for the PID' 'dwm.exe not found' 'BLOCKED' ''; break }
            $lines = @(& $h gpu-probe --pid $dwm.Id --samples 3 --interval-ms 1000)
            $code = $LASTEXITCODE
            $activeSeconds += 3
            $eng = @($lines | Where-Object { $_ -match ' engine luid=' }); $mem = @($lines | Where-Object { $_ -match ' memory luid=' })
            $luids = @($lines | ForEach-Object { if ($_ -match 'luid=(0x[0-9A-Fa-f]+_0x[0-9A-Fa-f]+)') { $Matches[1] } } | Sort-Object -Unique)
            $types = @($lines | ForEach-Object { if ($_ -match 'type="([^"]+)"') { $Matches[1] } } | Sort-Object -Unique)
            $evidence = Join-Path $OutDir 'gpuprobe-dwm.txt'; $lines | Set-Content -LiteralPath $evidence -Encoding utf8
            $note = "exit=$code engine_lines=$($eng.Count) memory_lines=$($mem.Count) adapters=$($luids.Count) engine_types=[$($types -join '; ')]"
            if ($code -eq 0 -and $eng.Count -ge 1 -and $mem.Count -ge 1 -and $luids.Count -ge 1) { Add-Result 'GPUPROBE' 'GPU counters via gpu-probe' 'engine+memory lines for the PID, >=1 adapter' 'counters read for a GPU-using process' $note 'PASS' $evidence @{ luids = $luids; engine_types = $types } }
            else { Add-Result 'GPUPROBE' 'GPU counters via gpu-probe' 'engine+memory lines for the PID, >=1 adapter' 'counters read for a GPU-using process' $note 'BLOCKED' $evidence }
        }        default { Write-Warning "unknown scenario $sc" }
    }
    if (-not (Test-NoLeftovers @('mf-target', 'mf-harness'))) { Write-Warning "leftover test process after $sc"; Get-Process -Name mf-target, mf-harness -ErrorAction SilentlyContinue | Stop-Process -Force }
}

# A requested scenario without any result row is NOT RUN (never silently dropped, never a pass).
foreach ($u in (Get-UncoveredScenarios $Scenarios @($results | ForEach-Object { $_.id }))) {
    Add-Result $u 'requested scenario produced no result' 'every requested scenario must produce a result' 'a result row' 'no result was produced (unknown name or skipped)' 'NOT RUN' ''
}
$summaryPath = Join-Path $OutDir $ResultsFile
$payload = [pscustomobject]@{
    generated = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); script_sha256 = $scriptHash; os = (cmd /c ver | Where-Object { $_ }) -join ' '; environment = $environment
    active_measurement_minutes = [math]::Round($activeSeconds / 60.0, 1); results = $results
}
$payload | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $summaryPath -Encoding utf8
Write-Host ("ACTIVE MEASUREMENT: {0:N1} min (budget 60 min for the whole P01-0). Results: {1}" -f ($activeSeconds / 60.0), $summaryPath)
if ($results.Count -eq 0) { Write-Host 'NO SCENARIO WAS EXECUTED (unknown names?) - this is NOT a pass.'; exit 2 }
$fail = @($results | Where-Object status -eq 'FAIL').Count
$blocked = @($results | Where-Object { $_.status -in 'BLOCKED', 'NOT RUN' }).Count
if ($fail -gt 0) { exit 1 }
if ($blocked -gt 0) { exit 2 }
exit 0
