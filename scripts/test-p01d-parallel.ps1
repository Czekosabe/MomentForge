#requires -Version 7.0
<#
.SYNOPSIS
  Independence test of two SIMULTANEOUS measurement runs (Task 007, closing the Task 006 defect "the end-of-scenario cleanup of one lane killed
  the encode of the other lane"). Starts two real runs of scripts/run-p01d.ps1 (scenario D14: worker + source + hardware encoder, ~25 s each)
  with different -RunId, the second started a few seconds later, so that the FIRST run finishes (and runs its cleanup) while the SECOND is still
  encoding. Expected: both exit 0, both D14 results PASS, separate directories and ledgers, the cleanup of run A did not touch run B.
  Criteria (registered before the test): (1) both runner exit codes 0; (2) both result files contain D14 = PASS; (3) the runs overlap: A's
  exit time lies between B's start and B's exit (otherwise the test is INVALID -> exit 2); (4) the result files, directories and ledger files
  are different per run; (5) no process of either run is left (checked by PID through the runs' own Q-17-like check inside D14 and here by the
  absence of 'mf-*' processes started after this test began).
  Exit: 0 PASS, 1 FAIL, 2 INVALID (no overlap / could not run).
#>
[CmdletBinding()]
param([int]$OffsetSeconds = 9, [string]$OutDir = 'perf-results/task007/parallel')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$ids = @("par-a-$stamp", "par-b-$stamp")
$started = Get-Date
$common = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'run-p01d.ps1'), '-Mini', '-Scenarios', 'D14', '-OutDir', $OutDir, '-LimitGiB', '1', '-BudgetPhase', 'parallel-test')
$procs = @()
for ($i = 0; $i -lt 2; $i++) {
    $argList = $common + @('-RunId', $ids[$i])
    $logOut = Join-Path $repo "$OutDir-$($ids[$i]).log"
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $logOut) | Out-Null
    $procs += Start-Process -FilePath pwsh -ArgumentList $argList -RedirectStandardOutput $logOut -RedirectStandardError "$logOut.err" -WindowStyle Hidden -PassThru
    if ($i -eq 0) { Start-Sleep -Seconds $OffsetSeconds }
}
foreach ($pr in $procs) { if (-not $pr.WaitForExit(300000)) { try { $pr.Kill() } catch {}; Write-Host "run $($pr.Id) timed out"; exit 1 } }
$a = $procs[0]; $b = $procs[1]
$overlap = ($a.ExitTime -gt $b.StartTime) -and ($a.ExitTime -lt $b.ExitTime)
$res = @()
foreach ($id in $ids) {
    $f = Join-Path $repo "$OutDir/$id/results-$id.json"
    $res += if (Test-Path -LiteralPath $f) { Get-Content -LiteralPath $f -Raw | ConvertFrom-Json } else { $null }
}
$d14 = @($res | ForEach-Object { if ($_) { ($_.results | Where-Object id -eq 'D14').status } else { 'NO RESULT' } })
$ledgers = @($ids | ForEach-Object { Test-Path -LiteralPath (Join-Path $repo "perf-results/task007/budget-ledger-$_.csv") })
$left = @(Get-Process -Name 'mf-*' -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -gt $started })
$c = [ordered]@{
    exit_codes_zero = ($a.ExitCode -eq 0 -and $b.ExitCode -eq 0)
    both_d14_pass = (@($d14 | Where-Object { $_ -ne 'PASS' }).Count -eq 0)
    separate_results = ($res[0] -and $res[1] -and $ids[0] -ne $ids[1])
    separate_ledgers = (@($ledgers | Where-Object { -not $_ }).Count -eq 0)
    no_leftover_processes = ($left.Count -eq 0)
}
Write-Host ("A: exit {0} ({1:HH:mm:ss} -> {2:HH:mm:ss}) D14={3} | B: exit {4} ({5:HH:mm:ss} -> {6:HH:mm:ss}) D14={7} | overlap={8}" -f $a.ExitCode, $a.StartTime, $a.ExitTime, $d14[0], $b.ExitCode, $b.StartTime, $b.ExitTime, $d14[1], $overlap)
foreach ($k in $c.Keys) { Write-Host ('  {0,-24} {1}' -f $k, $(if ($c[$k]) { 'PASS' } else { 'FAIL' })) }
if (-not $overlap) { Write-Host 'INVALID: run A did not finish while run B was still running - nothing is proven.'; exit 2 }
if (@($c.Keys | Where-Object { -not $c[$_] }).Count -gt 0) { Write-Host 'PARALLEL INDEPENDENCE: FAIL'; exit 1 }
Write-Host 'PARALLEL INDEPENDENCE: PASS'
exit 0
