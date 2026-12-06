#requires -Version 7.0
<#
.SYNOPSIS
  Task 014 GATE-R01: stability of the Q-10 process-control tests (root cause PID reuse, fixed by process identity; KNOWN_ISSUES L-87).
  Criteria (written before the first run, not changed afterwards):
    A. `cargo test --release --locked -p measurement-harness --test process_control` is run -A times (default 5) in a row on the otherwise idle laptop: every run
       exits 0 and reports EXACTLY 8 passed, 0 failed (fewer tests than the file defines = the run did not execute everything = FAIL).
    B. `cargo test --workspace --release --locked` is run -B times (default 2): every run exits 0, the process_control binary reports exactly 8 passed,
       and the total of passed tests is identical between the runs (a test that disappears is a FAIL).
  One failing run makes the whole scenario FAIL (the history of failures is kept: nothing is retried or averaged). Exit code 0 = PASS, 1 = FAIL.
#>
[CmdletBinding()]
param([int]$A = 5, [int]$B = 2, [string]$Json = 'perf-results/task014/gate-r01.json')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1')
$expectedPc = 8
$rows = [System.Collections.Generic.List[object]]::new()
function Invoke-MfCargoTest([string[]]$a) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $o = & cargo @a 2>&1 | Out-String
    [pscustomobject]@{ code = $LASTEXITCODE; out = $o; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1) }
}
for ($i = 1; $i -le $A; $i++) {
    $r = Invoke-MfCargoTest @('test', '--release', '--locked', '-p', 'measurement-harness', '--test', 'process_control')
    $m = [regex]::Match($r.out, 'test result: (ok|FAILED)\. (\d+) passed; (\d+) failed')
    $ok = $r.code -eq 0 -and $m.Success -and [int]$m.Groups[2].Value -eq $expectedPc -and [int]$m.Groups[3].Value -eq 0
    $rows.Add([pscustomobject]@{ kind = 'A'; run = $i; status = $(if ($ok) { 'PASS' } else { 'FAIL' }); seconds = $r.seconds; detail = $m.Value })
    Write-Host ("A{0} {1} {2} s {3}" -f $i, $rows[-1].status, $r.seconds, $m.Value)
}
$totals = @()
for ($i = 1; $i -le $B; $i++) {
    $r = Invoke-MfCargoTest @('test', '--workspace', '--release', '--locked')
    $passed = ([regex]::Matches($r.out, 'test result: ok\. (\d+) passed') | ForEach-Object { [int]$_.Groups[1].Value } | Measure-Object -Sum).Sum
    $pcRun = [regex]::Match($r.out, 'Running tests[\\/]process_control[^\r\n]*[\r\n]+(?:[^\r\n]*[\r\n]+)*?test result: (ok|FAILED)\. (\d+) passed; (\d+) failed')
    $pcOk = $pcRun.Success -and [int]$pcRun.Groups[2].Value -eq $expectedPc
    $totals += $passed
    $ok = $r.code -eq 0 -and $passed -gt 0 -and $pcOk
    $rows.Add([pscustomobject]@{ kind = 'B'; run = $i; status = $(if ($ok) { 'PASS' } else { 'FAIL' }); seconds = $r.seconds; detail = "total passed $passed; process_control $($pcRun.Groups[2].Value) passed" })
    Write-Host ("B{0} {1} {2} s {3}" -f $i, $rows[-1].status, $r.seconds, $rows[-1].detail)
}
if (@($totals | Select-Object -Unique).Count -gt 1) { $rows.Add([pscustomobject]@{ kind = 'B'; run = 0; status = 'FAIL'; seconds = 0; detail = "the number of passed tests differs between runs: $($totals -join ', ')" }); Write-Host "B totals differ: $($totals -join ', ')" }
New-Item -ItemType Directory -Force -Path (Split-Path -Parent (Join-Path $repo $Json)) | Out-Null
($rows | ConvertTo-Json -Depth 4) | Set-Content -LiteralPath (Join-Path $repo $Json) -Encoding utf8
$fails = @($rows | Where-Object status -ne 'PASS').Count
"GATE-R01: $($rows.Count - $fails) PASS, $fails FAIL"
exit $(if ($fails) { 1 } else { 0 })
