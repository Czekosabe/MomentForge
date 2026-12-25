#requires -Version 7.0
<#
.SYNOPSIS
  Q-22 (Task 024, L-169): the REQUIRED, controlled timing step of the quality gate. The timing tests of the library (views_scale, org_scale: p95 <= 150 ms at
  1 000 and <= 400 ms at 50 000 records, limits unchanged) are `#[ignore]`d in the parallel `cargo test` and are run HERE, one at a time.
.DESCRIPTION
  Criteria (registered before use; the limits themselves live in the tests and are not touched here):
    * profiles: debug always; release too when -Release is given (the quality gate does so in -Mode full). The two are reported separately and are NOT
      comparable with each other (ORG-SCALE-01 was specified for debug and officially measured in release - both numbers are kept).
    * sequential: `--ignored --test-threads 1`, nothing else of this gate runs at the same time.
    * the machine load is measured DURING the run (total processor time, sampled every 500 ms).
    * verdict per profile: the tests passed -> PASS (whatever the load); the tests failed on a QUIET machine (mean load <= QuietCpuPct) -> FAIL;
      the tests failed while the machine was BUSY (mean load > QuietCpuPct) -> BLOCKED (inconclusive: not PASS, not a defect finding; run it again on a quiet
      machine). A failed run is NEVER repeated automatically and a pass is never searched for by repetition.
    * a build/start problem (tests not found, zero tests run) is FAIL: no test run is not a pass.
  Evidence for the thresholds: perf-results/task024/l169-experiment.json (unloaded debug 107-116 ms, release 66 ms, 12 CPU burners up to 2 003 ms).
  Exit: 0 PASS, 1 FAIL, 2 BLOCKED. Output: one line per profile.
#>
[CmdletBinding()]
param([string]$Root = (Split-Path -Parent $PSScriptRoot), [switch]$Release, [double]$QuietCpuPct = 40, [int]$BuildDeadlineSec = 900, [int]$RunDeadlineSec = 600, [string]$CargoPath = '', [string]$EvidenceDir = '', [string]$SamplerScript = '')

# The scenarios this gate must measure (review R-16): identity, number and the UNCHANGED limits. The limits live in the test sources; the gate reads them back, so a
# test that was renamed, filtered out, ignored, duplicated or relaxed can never end in a PASS.
$script:MfExpectedTimingTests = @(
    @{ name = 'view_changes_on_1000_records_meet_the_time_limit'; file = 'crates/library/tests/views_scale.rs'; call = 'run_scale(1_000, 150.0);' },
    @{ name = 'view_changes_on_50000_records_meet_the_time_limit'; file = 'crates/library/tests/views_scale.rs'; call = 'run_scale(50_000, 400.0);' },
    @{ name = 'organisation_queries_on_1000_records_meet_the_time_limit'; file = 'crates/library/tests/org_scale.rs'; call = 'run_scale(1_000, 150.0);' },
    @{ name = 'organisation_queries_on_50000_records_meet_the_time_limit'; file = 'crates/library/tests/org_scale.rs'; call = 'run_scale(50_000, 400.0);' })

function Get-MfTimingCompleteness {
    # problems found in the OUTPUT of one profile run: an expected test that did not run, ran twice, did not end in "ok", or a test nobody expected
    param([AllowEmptyString()][string]$Text, [object[]]$Expected = $script:MfExpectedTimingTests)
    $obs = @([regex]::Matches($Text, '(?m)^test (?:[\w:]*::)?(\w+) \.\.\. (\w+)') | ForEach-Object { [pscustomobject]@{ Name = $_.Groups[1].Value; Result = $_.Groups[2].Value } })
    foreach ($e in $Expected) {
        $m = @($obs | Where-Object { $_.Name -ceq $e.name })
        if ($m.Count -eq 0) { "expected timing test '$($e.name)' did not run" }
        elseif ($m.Count -gt 1) { "timing test '$($e.name)' was reported $($m.Count) times (duplicate measurement)" }
        elseif ($m[0].Result -cne 'ok') { "timing test '$($e.name)' ended '$($m[0].Result)', not ok" }
    }
    foreach ($o in $obs) { if (@($Expected | Where-Object { $_.name -ceq $o.Name }).Count -eq 0) { "unexpected test '$($o.Name)' ran in the timing step" } }
}

function Get-MfTimingLimitProblems {
    # the limits are NOT relaxed: every expected test still carries #[ignore] and its body is exactly the one registered here (1 000 records 150 ms, 50 000 records 400 ms)
    param([string]$Root, [object[]]$Expected = $script:MfExpectedTimingTests)
    foreach ($e in $Expected) {
        $path = Join-Path $Root $e.file
        if (-not (Test-Path -LiteralPath $path)) { "test source $($e.file) is missing"; continue }
        $src = [IO.File]::ReadAllText($path)
        $m = [regex]::Match($src, '(?s)#\[test\]\s*#\[ignore[^\]]*\]\s*fn ' + [regex]::Escape($e.name) + '\(\)\s*\{\s*(.*?)\s*\}')
        if (-not $m.Success) { "timing test '$($e.name)' is not an #[ignore]d #[test] in $($e.file)"; continue }
        if ($m.Groups[1].Value -cne $e.call) { "timing test '$($e.name)' no longer calls '$($e.call)' (found '$($m.Groups[1].Value)'): the limit was changed" }
    }
}

function Get-MfTimingVerdict {
    # pure decision rule (tested without running anything); any completeness/limit problem is a FAIL (never BLOCKED: it is not about machine load)
    param([bool]$Passed, [int]$TestsRun, [double]$MeanCpuPct, [double]$QuietCpuPct = 40, [string[]]$Problems = @())
    if ($TestsRun -lt 1) { return 'FAIL' }
    if (@($Problems | Where-Object { $_ }).Count -gt 0) { return 'FAIL' }
    if ($Passed) { return 'PASS' }
    if ($MeanCpuPct -le $QuietCpuPct) { return 'FAIL' }
    'BLOCKED'
}
function Get-MfCounterDelta {
    # 057H: growth of ONE cumulative counter over time-ordered readings. Only neighbouring readings with state ok, the same process identity (id + creation time), a counter that
    # did not go backwards and no hole in the sampling are used; everything else is a break, never a zero. Delta is NaN when no pair of readings was usable or the process changed.
    param([AllowEmptyCollection()][object[]]$Rows = @(), [Parameter(Mandatory)][string]$Name, [int]$MaxGapMs = 1600)
    $sum = 0.0; $covered = 0.0; $pairs = 0; $breaks = 0; $prev = $null
    foreach ($r in $Rows) {
        $ok = ($r.State -eq 'ok') -and -not [double]::IsNaN([double]$r.$Name)
        if ($prev -and $ok -and $r.Pid -eq $prev.Pid -and $r.Start -eq $prev.Start -and [double]$r.$Name -ge [double]$prev.$Name -and ($r.Begin - $prev.End) -le $MaxGapMs) {
            $sum += [double]$r.$Name - [double]$prev.$Name; $covered += $r.Begin - $prev.Begin; $pairs++
        } elseif ($prev -or -not $ok) { $breaks++ }
        $prev = if ($ok) { $r } else { $null }
    }
    if (@($Rows | Where-Object { $_.State -eq 'ok' } | ForEach-Object { "$($_.Pid)/$($_.Start)" } | Sort-Object -Unique).Count -gt 1) { $pairs = 0; $covered = 0.0 }   # two processes: a sum of both would belong to neither
    [pscustomobject]@{ Delta = $(if ($pairs) { $sum } else { [double]::NaN }); CoveredMs = $covered; Pairs = $pairs; Breaks = $breaks }
}

function Format-MfProcGrowth {
    # the counters of the test process over the given readings, as text; a counter without a usable pair is "n/a"
    param([AllowEmptyCollection()][object[]]$Rows = @())
    if (-not (Get-MfCounterDelta -Rows $Rows -Name 'CpuS').Pairs) {
        $pause = 0; for ($i = 1; $i -lt $Rows.Count; $i++) { $pause = [Math]::Max($pause, $Rows[$i].Begin - $Rows[$i - 1].Begin) }
        return "no growth can be stated (it takes two valid neighbouring readings of one and the same process$(if ($pause) { "; longest pause between readings $pause ms" }))"
    }
    $d = @{}; foreach ($n in 'CpuS', 'ReadBytes', 'WriteBytes', 'OtherBytes', 'ReadOps', 'WriteOps', 'OtherOps', 'PageFaults') { $d[$n] = Get-MfCounterDelta -Rows $Rows -Name $n }
    $v = { param($n, $scale, $digits) if ($d[$n].Pairs) { "$([Math]::Round($d[$n].Delta / $scale, $digits))$(if ($d[$n].Breaks) { "*" })" } else { 'n/a' } }
    $breaks = ($d.Values | Where-Object { $_.Pairs } | Measure-Object Breaks -Maximum).Maximum
    "test-process CPU $(& $v 'CpuS' 1 3) s, read $(& $v 'ReadBytes' 1MB 2) MB in $(& $v 'ReadOps' 1 0) operations, written $(& $v 'WriteBytes' 1MB 2) MB in $(& $v 'WriteOps' 1 0), other $(& $v 'OtherBytes' 1MB 2) MB in $(& $v 'OtherOps' 1 0), page faults (with and without disk) $(& $v 'PageFaults' 1 0), covering $([Math]::Round($d['CpuS'].CoveredMs)) ms$(if ($breaks) { ' (* = incomplete: unusable steps between readings were left out)' })"
}

function Format-MfStallWindow {
    # What the sampler saw between FromMs and ToMs (one repetition, or neighbouring slow repetitions taken together). INSIDE = taken completely within the operation;
    # AROUND = the last reading before to the first one after it: it includes neighbouring work and is never presented as the cost of the operation.
    param([int64]$FromMs, [int64]$ToMs, [object[]]$Samples = @(), $ProcRows = $null)
    $mx = { param($set, $n) $m = ($set | ForEach-Object { [double]$_.$n } | Where-Object { -not [double]::IsNaN($_) } | Measure-Object -Maximum).Maximum; if ($null -eq $m) { [double]::NaN } else { $m } }
    $machine = { param($set) "machine CPU max $([Math]::Round((& $mx $set 'Cpu')))%, disk busy max $([Math]::Round((& $mx $set 'DiskBusy')))%, disk queue max $([Math]::Round((& $mx $set 'DiskQ'), 1)), disk MB/s max $([Math]::Round((& $mx $set 'DiskBytes') / 1MB, 1)), pages/s max $([Math]::Round((& $mx $set 'Pages'))), background CPU max $([Math]::Round((& $mx $set 'BgCpu')))%, available MB min $([Math]::Round(($set | ForEach-Object { [double]$_.AvailMb } | Measure-Object -Minimum).Minimum))" }
    # a machine value is a rate since the previous sample: it belongs to the operation only when that whole interval does
    $readEnd = @{}; foreach ($p in @($ProcRows)) { if ($p) { $readEnd[[int64]$p.MachineBegin] = [int64]$p.Begin } }
    $in = @(); $near = @()
    for ($i = 0; $i -lt $Samples.Count; $i++) {
        $u = [int64]$Samples[$i].Unix
        $e = if ($readEnd.ContainsKey($u)) { $readEnd[$u] } else { $u }
        if ($i -gt 0 -and [int64]$Samples[$i - 1].Unix -ge $FromMs -and $e -le $ToMs) { $in += $Samples[$i] } elseif ($u -ge $FromMs - 500 -and $u -le $ToMs + 500) { $near += $Samples[$i] }
    }
    if (-not $in.Count -and -not $near.Count) { $m = 'no sampler rows in its window' } else {
        $m = $(if ($in.Count) { "inside ($($in.Count) samples): $(& $machine $in)" } else { 'no machine sample lies completely inside' }) + $(if ($near.Count) { "; at its edges ($($near.Count) samples, shared with neighbouring work): $(& $machine $near)" } else { '' })
    }
    if ($null -eq $ProcRows) { return "$m; test-process CPU not stated (this format does not record which process was read)" }
    $inside = @($ProcRows | Where-Object { $_.Begin -ge $FromMs -and $_.End -le $ToMs })
    $valid = @($inside | Where-Object { $_.State -eq 'ok' })
    $before = $ProcRows | Where-Object { $_.End -le $FromMs } | Select-Object -Last 1
    $after = $ProcRows | Where-Object { $_.Begin -ge $ToMs } | Select-Object -First 1
    $states = @($inside | Where-Object { $_.State -ne 'ok' } | ForEach-Object { $_.State } | Sort-Object -Unique) -join ', '
    $p = "test process inside ($($valid.Count) valid readings in $($ToMs - $FromMs) ms$(if ($states) { "; others: $states" })): $(Format-MfProcGrowth $inside)"
    if ($before -and $after) { $p += "; around it ($([Math]::Round($after.Begin - $before.Begin)) ms, includes neighbouring work): $(Format-MfProcGrowth @($ProcRows | Where-Object { $_.Begin -ge $before.Begin -and $_.Begin -le $after.Begin }))" }
    "$m; $p"
}

function Get-MfStallSummary {
    # Task 038 (L-204, L-228, L-268): pure, informational. RepLines = the lines the timing tests write when MF_TIMING_LOG is set
    # ("wall_start_unix_ms<TAB>test<TAB>label<TAB>index<TAB>duration_ms"); Samples = rows of the sampler (Unix, Cpu, DiskBusy, DiskQ, DiskBytes, Pages, AvailMb, TestCpuS, BgCpu);
    # ProcRows = the readings of the identified test process (Read-MfProcRows), $null for the older format that has none.
    # A STALL is a repetition that took >= Factor x the median of its own variant AND >= MinMs. Consecutive stalls also get one STALL-GROUP line over their common window, so
    # overlapping growth is not added up twice. These are correlations: the counters name no file, device or cause.
    # It never changes a verdict: a failure of this code is the caller's to ignore.
    param([AllowEmptyCollection()][string[]]$RepLines = @(), [AllowEmptyCollection()][object[]]$Samples = @(), [double]$Factor = 3, [double]$MinMs = 200, $ProcRows = $null)
    $ic = [Globalization.CultureInfo]::InvariantCulture
    $reps = @(foreach ($l in $RepLines) {
            $c = $l -split "`t"
            if ($c.Count -ge 5 -and $c[0] -match '^\d+$' -and $c[2] -notlike 'setup:*') { [pscustomobject]@{ Wall = [int64]$c[0]; Test = $c[1]; Label = $c[2]; Index = $c[3]; Ms = [double]::Parse($c[4], $ic) } }
        })
    foreach ($g in ($reps | Group-Object Test, Label)) {
        $sorted = @($g.Group | ForEach-Object { $_.Ms } | Sort-Object)
        if ($sorted.Count -lt 3) { continue }
        $median = $sorted[[int][Math]::Floor($sorted.Count / 2)]
        $run = @()
        foreach ($r in @($g.Group) + @($null)) {
            $slow = $r -and $r.Ms -ge $MinMs -and $r.Ms -ge $Factor * [Math]::Max($median, 0.001)
            if ($run.Count -and -not ($slow -and [int]$r.Index -eq [int]$run[-1].Index + 1)) {
                if ($run.Count -gt 1) {
                    $a = $run[0].Wall + 1; $b = $run[-1].Wall + [int64][Math]::Floor($run[-1].Ms)
                    "STALL-GROUP $($run[0].Test) '$($run[0].Label)' repetitions $($run[0].Index)-$($run[-1].Index) together: $($b - $a + 1) ms; $(Format-MfStallWindow -FromMs $a -ToMs $b -Samples $Samples -ProcRows $ProcRows)"
                }
                $run = @()
            }
            if (-not $slow) { continue }
            $run += $r
            $when = [DateTimeOffset]::FromUnixTimeMilliseconds($r.Wall).ToLocalTime().ToString('HH:mm:ss.fff')
            # the start is known to the millisecond (rounded down): the window is narrowed so that "inside" is certain
            "STALL $($r.Test) '$($r.Label)' repetition $($r.Index): $([Math]::Round($r.Ms)) ms at $when (median of the variant $([Math]::Round($median, 1)) ms); $(Format-MfStallWindow -FromMs ($r.Wall + 1) -ToMs ($r.Wall + [int64][Math]::Floor($r.Ms)) -Samples $Samples -ProcRows $ProcRows)"
        }
    }
}

# Format-MfSampleRow / New-MfSampler / Get-MfSample live in mf-sampler-lib.ps1 (also needed by the tests that dot-source this file)
. (Join-Path $PSScriptRoot 'mf-sampler-lib.ps1')
if ($MyInvocation.InvocationName -eq '.') { return }   # dot-sourced by the tests: only the function is wanted
$ErrorActionPreference = 'Stop'
Set-Location $Root
. (Join-Path $Root 'scripts/env.ps1') 3>$null
. (Join-Path $PSScriptRoot 'mf-supervise-lib.ps1')
# -CargoPath, -EvidenceDir and -SamplerScript are test hooks (test-gates cases TG-*: a stub command that fails, hangs or passes); production callers never pass them
$cargo = if ($CargoPath) { $CargoPath } else { (Get-Command cargo -ErrorAction Stop).Source }
# L-357 (056B): MF_GATE_SAMPLES_DIR lets a caller that runs this gate in a throw-away copy (test-gates P0) keep the samples and kept logs OUTSIDE the copy; the default is unchanged
$sampleDir = if ($EvidenceDir) { $EvidenceDir } elseif ($env:MF_GATE_SAMPLES_DIR) { $env:MF_GATE_SAMPLES_DIR } else { Join-Path $Root 'perf-results/gate-samples' }
New-Item -ItemType Directory -Force -Path $sampleDir | Out-Null
$worst = 0
# 057H (L-377): the counter calls for the sampler are compiled here, before anything is measured; without them the sampler reads the CPU time only
$counterDll = New-MfCounterLibrary (Join-Path ([IO.Path]::GetTempPath()) ("mf-timing-" + [guid]::NewGuid().ToString('N').Substring(0, 8) + '.counters.dll'))
foreach ($profileName in @('debug') + $(if ($Release) { @('release') } else { @() })) {
    $relArg = if ($profileName -eq 'release') { @('--release') } else { @() }
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("mf-timing-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    $csv = Join-Path $sampleDir "timing-$profileName-$stamp-samples.csv"
    $repsFile = Join-Path $sampleDir "timing-$profileName-$stamp-reps.tsv"
    $markerFile = "$repsFile.proc"; $procFile = Join-Path $sampleDir "timing-$profileName-$stamp-process.tsv"   # the test process names itself in the first; the sampler writes the second
    $problems = @()
    $orphans = ''; $samplerNote = ''; $run = 0; $mean = 0.0; $maxCpu = 0.0; $text = ''; $code = 1; $secs = 0.0; $stalls = @()
    # 1. build phase: NOT measured, bounded (the machine load below covers the run only; the compile of an earlier `cargo test` used to be part of that mean)
    $bargs = (@('test', '-p', 'library', '--locked') + $relArg + @('--test', 'views_scale', '--test', 'org_scale', '--no-run')) -join ' '
    $bh = Start-MfSupervised -FilePath $cargo -ArgumentList $bargs -WorkingDirectory $Root -OutFile "$tmp.build.out" -ErrFile "$tmp.build.err"
    $br = Wait-MfSupervised -Handle $bh -DeadlineSec $BuildDeadlineSec
    if ($br.Code -ne 0) {
        $btail = (@((Get-Content -LiteralPath "$tmp.build.err" -Tail 4 -ErrorAction SilentlyContinue) + (Get-Content -LiteralPath "$tmp.build.out" -Tail 2 -ErrorAction SilentlyContinue)) | Where-Object { $_ -and $_.Trim() } | ForEach-Object { $_.Trim() }) -join ' | '
        $problems += "build of the timing tests ended '$($br.Class)' (code $($br.Code)) after $($br.Seconds) s$(if ($br.Survivors) { "; processes left: $($br.Survivors)" })$(if ($btail) { "; last build output: $btail" })"
    } else {
        # 2. run phase: the measured one, bounded, sampled
        $rargs = (@('test', '-p', 'library', '--locked') + $relArg + @('--test', 'views_scale', '--test', 'org_scale', '--', '--ignored', '--test-threads', '1')) -join ' '
        # the sampler is its OWN supervised child process (L-281): nothing it does can delay the deadline of the measured command, and it is ended whatever it is doing
        $smpScript = if ($SamplerScript) { $SamplerScript } else { Join-Path $PSScriptRoot 'mf-sampler.ps1' }
        $smpH = Start-MfSampler -ScriptFile $smpScript -CsvFile $csv -IntervalMs 500 -MaxSeconds ($RunDeadlineSec + 30) -ExtraArguments (('-MarkerFile "{0}" -DiagFile "{1}"' -f (Get-MfFullPath $markerFile), (Get-MfFullPath $procFile)) + $(if ($counterDll) { ' -CounterDll "{0}"' -f $counterDll }))
        $smp = $null
        try {
            $rh = Start-MfSupervised -FilePath $cargo -ArgumentList $rargs -WorkingDirectory $Root -OutFile "$tmp.out" -ErrFile "$tmp.err" -Env @{ MF_TIMING_LOG = $repsFile }
            $rr = Wait-MfSupervised -Handle $rh -DeadlineSec $RunDeadlineSec
        } finally { $smp = Stop-MfSampler -Handle $smpH }
        $samples = @($smp.Samples)
        if ($smp.State -ne 'OK') { $samplerNote = "sampler $($smp.State): $($smp.Detail)" }
        $code = $rr.Code; $secs = $rr.Seconds
        $supFail = ($rr.Class -match '^(TIMEOUT|NO-JOB|CLOSED)') -or ($rr.Class -like '*SURVIVED')   # decided on the CLASS: the command's own exit code may legitimately be 124/125/126
        if ($rr.Survivors -and -not $supFail) { $orphans = $rr.Survivors }   # ended by the supervisor after the command itself exited; reported, not a verdict input
        if ($supFail) { $problems += "timing run ended '$($rr.Class)' (code $($rr.Code)) after $($rr.Seconds) s: a timeout is a failure, never a pass$(if ($rr.Survivors) { "; processes left: $($rr.Survivors)" })" }
        $text = ((Get-Content -LiteralPath "$tmp.out" -Raw -ErrorAction SilentlyContinue) + (Get-Content -LiteralPath "$tmp.err" -Raw -ErrorAction SilentlyContinue))
        foreach ($m in [regex]::Matches($text, 'test result: \w+\. (\d+) passed; (\d+) failed')) { $run += [int]$m.Groups[1].Value + [int]$m.Groups[2].Value }
        $cpuVals = @($samples | ForEach-Object { $_.Cpu } | Where-Object { -not [double]::IsNaN($_) })
        if ($cpuVals.Count) { $mean = ($cpuVals | Measure-Object -Average).Average; $maxCpu = ($cpuVals | Measure-Object -Maximum).Maximum }
        $procRows = @(); try { $procRows = @(Read-MfProcRows $procFile) } catch { }
        try { if (Test-Path -LiteralPath $repsFile) { $stalls = @(Get-MfStallSummary -RepLines (Get-Content -LiteralPath $repsFile) -Samples $samples -ProcRows $procRows) } } catch { }
        if ($stalls.Count) { Add-Content -LiteralPath $csv -Value ($stalls | ForEach-Object { "# $_" }) }
    }
    $problems += @(Get-MfTimingCompleteness -Text $text) + @(Get-MfTimingLimitProblems -Root $Root)
    $v = Get-MfTimingVerdict -Passed ($code -eq 0 -and $br.Code -eq 0) -TestsRun $run -MeanCpuPct $mean -QuietCpuPct $QuietCpuPct -Problems $problems
    $breach = ([regex]::Matches($text, "(\d+) records, '([^']+)': p95 ([\d.]+) ms") | ForEach-Object { "$($_.Groups[1].Value) rec '$($_.Groups[2].Value)' $($_.Groups[3].Value) ms" } | Select-Object -First 3) -join '; '
    $prob = @($problems | Where-Object { $_ })
    Write-Output ("TIMING {0,-7} {1,-7} {2} tests in {3:N0} s (run phase only), machine load mean {4:N0}% max {5:N0}% (quiet <= {6:N0}%), stalls {7}{8}{9}; evidence {10}" -f $profileName, $v, $run, $secs, $mean, $maxCpu, $QuietCpuPct, @($stalls | Where-Object { $_ -like 'STALL *' }).Count, $(if ($breach) { "; limit exceeded: $breach" } else { '' }), ($(if ($prob.Count) { "; problems: $($prob -join ' / ')" } else { '' }) + $(if ($orphans) { "; processes ended by the supervisor after the command exited: $orphans" } else { '' }) + $(if ($samplerNote) { "; $samplerNote" } else { '' })), [IO.Path]::GetRelativePath($Root, $csv).Replace('\', '/'))
    foreach ($st in (@($stalls | Where-Object { $_ -like 'STALL-GROUP *' }) + @($stalls | Where-Object { $_ -like 'STALL *' }) | Select-Object -First 5)) { Write-Output "TIMING-DETAIL $profileName $st" }
    # the temporary logs are this script's own files (name checked before any removal). Evidence of anything but a PASS (failed build, timeout, failing test) is KEPT next to the samples.
    foreach ($f in @("$tmp.build.out", "$tmp.build.err", "$tmp.out", "$tmp.err")) {
        if ((Split-Path -Leaf $f) -notlike 'mf-timing-*' -or -not (Test-Path -LiteralPath $f)) { continue }
        if ($v -ne 'PASS' -and (Get-Item -LiteralPath $f).Length -gt 0) {
            $dest = Join-Path $sampleDir "timing-$profileName-$stamp-$((Split-Path -Leaf $f) -replace '^mf-timing-[0-9a-f]+\.', '')"
            if (Test-Path -LiteralPath $dest) { $dest = "$dest.prev-$([DateTime]::UtcNow.Ticks)" }   # evidence is never overwritten
            Move-Item -LiteralPath $f -Destination $dest
        } else { Remove-Item -LiteralPath $f -Force }
    }
    if ($v -eq 'FAIL') { $worst = 1 } elseif ($v -eq 'BLOCKED' -and $worst -eq 0) { $worst = 2 }
}
if ($counterDll -and (Split-Path -Leaf $counterDll) -like 'mf-timing-*.counters.dll') { Remove-Item -LiteralPath $counterDll -Force -ErrorAction SilentlyContinue }   # this script's own temporary file
exit $worst
