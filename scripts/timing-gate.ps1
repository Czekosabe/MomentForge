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
param([string]$Root = (Split-Path -Parent $PSScriptRoot), [switch]$Release, [double]$QuietCpuPct = 40)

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
if ($MyInvocation.InvocationName -eq '.') { return }   # dot-sourced by the tests: only the function is wanted

$ErrorActionPreference = 'Stop'
Set-Location $Root
. (Join-Path $Root 'scripts/env.ps1') 3>$null
$cargo = (Get-Command cargo -ErrorAction Stop).Source
$cpu = New-Object System.Diagnostics.PerformanceCounter('Processor', '% Processor Time', '_Total')
[void]$cpu.NextValue()
$worst = 0
foreach ($profileName in @('debug') + $(if ($Release) { @('release') } else { @() })) {
    $cargoArgs = @('test', '-p', 'library', '--locked') + $(if ($profileName -eq 'release') { @('--release') } else { @() }) + @('--test', 'views_scale', '--test', 'org_scale', '--', '--ignored', '--test-threads', '1')
    $outFile = Join-Path ([IO.Path]::GetTempPath()) ("mf-timing-" + [guid]::NewGuid().ToString('N').Substring(0, 8) + '.log')
    $errFile = "$outFile.err"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $cargo -ArgumentList $cargoArgs -WorkingDirectory $Root -NoNewWindow -PassThru -RedirectStandardOutput $outFile -RedirectStandardError $errFile
    $samples = New-Object System.Collections.Generic.List[double]
    while (-not $p.HasExited) { Start-Sleep -Milliseconds 500; $samples.Add([double]$cpu.NextValue()) }
    $p.WaitForExit()
    $code = $p.ExitCode
    $sw.Stop()
    $text = ((Get-Content -LiteralPath $outFile -Raw -ErrorAction SilentlyContinue) + (Get-Content -LiteralPath $errFile -Raw -ErrorAction SilentlyContinue))
    $run = 0; foreach ($m in [regex]::Matches($text, 'test result: \w+\. (\d+) passed; (\d+) failed')) { $run += [int]$m.Groups[1].Value + [int]$m.Groups[2].Value }
    $mean = if ($samples.Count) { ($samples | Measure-Object -Average).Average } else { 0 }
    $maxCpu = if ($samples.Count) { ($samples | Measure-Object -Maximum).Maximum } else { 0 }
    $problems = @(Get-MfTimingCompleteness -Text $text) + @(Get-MfTimingLimitProblems -Root $Root)
    $v = Get-MfTimingVerdict -Passed ($code -eq 0) -TestsRun $run -MeanCpuPct $mean -QuietCpuPct $QuietCpuPct -Problems $problems
    $breach = ([regex]::Matches($text, "(\d+) records, '([^']+)': p95 ([\d.]+) ms") | ForEach-Object { "$($_.Groups[1].Value) rec '$($_.Groups[2].Value)' $($_.Groups[3].Value) ms" } | Select-Object -First 3) -join '; '
    Write-Output ("TIMING {0,-7} {1,-7} {2} tests in {3:N0} s, machine load mean {4:N0}% max {5:N0}% (quiet <= {6:N0}%){7}{8}" -f $profileName, $v, $run, $sw.Elapsed.TotalSeconds, $mean, $maxCpu, $QuietCpuPct, $(if ($breach) { "; limit exceeded: $breach" } else { '' }), $(if ($problems.Count) { "; PROBLEMS: $($problems -join ' | ')" } else { '' }))
    # the temporary logs are this script's own files (name checked before deletion)
    foreach ($f in @($outFile, $errFile)) { if ((Split-Path -Leaf $f) -like 'mf-timing-*' -and (Test-Path -LiteralPath $f)) { Remove-Item -LiteralPath $f -Force } }
    if ($v -eq 'FAIL') { $worst = 1 } elseif ($v -eq 'BLOCKED' -and $worst -eq 0) { $worst = 2 }
}
exit $worst
