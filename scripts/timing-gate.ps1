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
function Get-MfStallSummary {
    # Task 038 (L-204, L-228, L-268): pure, informational. RepLines = the lines the timing tests write when MF_TIMING_LOG is set
    # ("wall_start_unix_ms<TAB>test<TAB>label<TAB>index<TAB>duration_ms"); Samples = rows of the sampler (Unix, Cpu, DiskBusy, DiskQ, DiskBytes, Pages, AvailMb, TestCpuS, BgCpu).
    # A STALL is a repetition that took >= Factor x the median of its own variant AND >= MinMs. For each stall the sampler rows of its window are summarised, so
    # "waiting outside the CPU" (test-process CPU time far below the wall time, disk queue / paging elevated) can be told from "work" (CPU time ~ wall time).
    # It never changes a verdict: a failure of this code is the caller's to ignore.
    param([AllowEmptyCollection()][string[]]$RepLines = @(), [AllowEmptyCollection()][object[]]$Samples = @(), [double]$Factor = 3, [double]$MinMs = 200)
    $reps = @(foreach ($l in $RepLines) {
            $c = $l -split "`t"
            if ($c.Count -ge 5 -and $c[0] -match '^\d+$' -and $c[2] -notlike 'setup:*') { [pscustomobject]@{ Wall = [int64]$c[0]; Test = $c[1]; Label = $c[2]; Index = $c[3]; Ms = [double]$c[4] } }
        })
    foreach ($g in ($reps | Group-Object Test, Label)) {
        $sorted = @($g.Group | ForEach-Object { $_.Ms } | Sort-Object)
        if ($sorted.Count -lt 3) { continue }
        $median = $sorted[[int][Math]::Floor($sorted.Count / 2)]
        foreach ($r in $g.Group) {
            if ($r.Ms -lt $MinMs -or $r.Ms -lt $Factor * [Math]::Max($median, 0.001)) { continue }
            $lo = $r.Wall - 500; $hi = $r.Wall + [int64][Math]::Ceiling($r.Ms) + 500
            $w = @($Samples | Where-Object { $_.Unix -ge $lo -and $_.Unix -le $hi })
            $when = [DateTimeOffset]::FromUnixTimeMilliseconds($r.Wall).ToLocalTime().ToString('HH:mm:ss.fff')
            $head = "STALL $($r.Test) '$($r.Label)' repetition $($r.Index): $([Math]::Round($r.Ms)) ms at $when (median of the variant $([Math]::Round($median, 1)) ms)"
            if ($w.Count -lt 2) { "$head; no sampler rows in its window"; continue }
            $wallS = [Math]::Max(($w[-1].Unix - $w[0].Unix) / 1000.0, 0.001)
            $cpuS = [Math]::Max([double]$w[-1].TestCpuS - [double]$w[0].TestCpuS, 0)
            $mx = { param($n) ($w | ForEach-Object { [double]$_.$n } | Where-Object { -not [double]::IsNaN($_) } | Measure-Object -Maximum).Maximum }
            "$head; window $([Math]::Round($wallS, 1)) s: test-process CPU $([Math]::Round($cpuS, 2)) s ($([Math]::Round(100 * $cpuS / $wallS))% of one core), machine CPU max $([Math]::Round((& $mx 'Cpu')))%, disk busy max $([Math]::Round((& $mx 'DiskBusy')))%, disk queue max $([Math]::Round((& $mx 'DiskQ'), 1)), disk MB/s max $([Math]::Round((& $mx 'DiskBytes') / 1MB, 1)), pages/s max $([Math]::Round((& $mx 'Pages'))), available MB min $([Math]::Round(($w | ForEach-Object { [double]$_.AvailMb } | Measure-Object -Minimum).Minimum)), background CPU max $([Math]::Round((& $mx 'BgCpu')))%"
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
$sampleDir = if ($EvidenceDir) { $EvidenceDir } else { Join-Path $Root 'perf-results/gate-samples' }
New-Item -ItemType Directory -Force -Path $sampleDir | Out-Null
$worst = 0
foreach ($profileName in @('debug') + $(if ($Release) { @('release') } else { @() })) {
    $relArg = if ($profileName -eq 'release') { @('--release') } else { @() }
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("mf-timing-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    $csv = Join-Path $sampleDir "timing-$profileName-$stamp-samples.csv"
    $repsFile = Join-Path $sampleDir "timing-$profileName-$stamp-reps.tsv"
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
        $smpH = Start-MfSampler -ScriptFile $smpScript -CsvFile $csv -IntervalMs 500 -MaxSeconds ($RunDeadlineSec + 30)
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
        try { if (Test-Path -LiteralPath $repsFile) { $stalls = @(Get-MfStallSummary -RepLines (Get-Content -LiteralPath $repsFile) -Samples $samples) } } catch { }
        if ($stalls.Count) { Add-Content -LiteralPath $csv -Value ($stalls | ForEach-Object { "# $_" }) }
    }
    $problems += @(Get-MfTimingCompleteness -Text $text) + @(Get-MfTimingLimitProblems -Root $Root)
    $v = Get-MfTimingVerdict -Passed ($code -eq 0 -and $br.Code -eq 0) -TestsRun $run -MeanCpuPct $mean -QuietCpuPct $QuietCpuPct -Problems $problems
    $breach = ([regex]::Matches($text, "(\d+) records, '([^']+)': p95 ([\d.]+) ms") | ForEach-Object { "$($_.Groups[1].Value) rec '$($_.Groups[2].Value)' $($_.Groups[3].Value) ms" } | Select-Object -First 3) -join '; '
    $prob = @($problems | Where-Object { $_ })
    Write-Output ("TIMING {0,-7} {1,-7} {2} tests in {3:N0} s (run phase only), machine load mean {4:N0}% max {5:N0}% (quiet <= {6:N0}%), stalls {7}{8}{9}; evidence {10}" -f $profileName, $v, $run, $secs, $mean, $maxCpu, $QuietCpuPct, $stalls.Count, $(if ($breach) { "; limit exceeded: $breach" } else { '' }), ($(if ($prob.Count) { "; problems: $($prob -join ' / ')" } else { '' }) + $(if ($orphans) { "; processes ended by the supervisor after the command exited: $orphans" } else { '' }) + $(if ($samplerNote) { "; $samplerNote" } else { '' })), [IO.Path]::GetRelativePath($Root, $csv).Replace('\', '/'))
    foreach ($st in ($stalls | Select-Object -First 5)) { Write-Output "TIMING-DETAIL $profileName $st" }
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
exit $worst
