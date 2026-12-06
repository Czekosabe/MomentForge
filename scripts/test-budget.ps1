#requires -Version 7.0
<#
.SYNOPSIS
  BUDGET-R01 tests for scripts/budget-ledger.ps1. Everything happens in a scratch folder under the system temp directory (created and removed here; the
  path is checked before deletion). The tests use small limits written directly into the scratch limits file.
#>
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$ledger = Join-Path $here 'budget-ledger.ps1'
$pwshExe = (Get-Process -Id $PID).Path
$scratch = Join-Path ([IO.Path]::GetTempPath()) ("mf-budget-test-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $scratch | Out-Null
$dir = Join-Path $scratch 'budget'
$results = New-Object System.Collections.Generic.List[object]
function Add-MfBudgetCase([string]$Id, [string]$Name, $Expected, $Actual) {
    $ok = ($Expected -eq $Actual)
    $results.Add([pscustomobject]@{ id = $Id; ok = $ok })
    Write-Host ("[{0}] {1} {2} -> {3} (expected {4})" -f $Id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $Name, $Actual, $Expected)
}
function Invoke-MfBudget([string[]]$Arguments) { & pwsh -NoProfile -File $ledger @Arguments -Dir $dir *> $null; $LASTEXITCODE }
try {
    Add-MfBudgetCase 'BUD-01' 'Init writes the limits file' 0 (Invoke-MfBudget @('-Action', 'Init'))
    Add-MfBudgetCase 'BUD-02' 'Init never overwrites the limits' 2 (Invoke-MfBudget @('-Action', 'Init'))
    # small limits for the tests: safety 6 s, formats 20 s, functional pool 10 s, per command 100 s
    $lim = [ordered]@{ task = 'test'; per_command_seconds = 100; categories = [ordered]@{ safety = 6; formats = 20; ui = 5; build = 30 }; pools = [ordered]@{ functional = 10; build = 30 } }
    Set-Content -LiteralPath (Join-Path $dir 'limits.json') -Value ($lim | ConvertTo-Json -Depth 4)
    $sleeper = Join-Path $scratch 'sleep.ps1'
    $marker = Join-Path $scratch 'started.txt'
    Set-Content -LiteralPath $sleeper -Value 'param([int]$S = 1); Set-Content -LiteralPath (Join-Path (Split-Path -Parent $PSCommandPath) "started.txt") -Value "started"; Start-Sleep -Seconds $S'
    Add-MfBudgetCase 'BUD-03' 'a command that fits is run and its exit code passed through' 0 (Invoke-MfBudget @('-Action', 'Run', '-Category', 'safety', '-Kind', 'dev', '-Label', 'short', '-Class', 'Light', '-FilePath', $pwshExe, '-ArgumentList', "$sleeper 1"))
    $n1 = @(Get-Content -LiteralPath (Join-Path $dir 'ledger.jsonl')).Count
    Add-MfBudgetCase 'BUD-04' 'the run was recorded with its real seconds' 1 $(if ($n1 -eq 1 -and ((Get-Content -LiteralPath (Join-Path $dir 'ledger.jsonl') | ConvertFrom-Json).seconds -ge 1)) { 1 } else { 0 })
    Remove-Item -LiteralPath $marker -Force
    # safety has 6 s, 1-2 s used: a 60 s child must be stopped by the guard at the remaining time
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $code = Invoke-MfBudget @('-Action', 'Run', '-Category', 'safety', '-Kind', 'dev', '-Label', 'toolong', '-Class', 'Light', '-FilePath', $pwshExe, '-ArgumentList', "$sleeper 60")
    $sw.Stop()
    Add-MfBudgetCase 'BUD-05' 'a command that would exceed the budget is stopped at the limit (exit 16)' 16 $code
    Add-MfBudgetCase 'BUD-06' 'it was stopped long before its own 60 s' 1 $(if ($sw.Elapsed.TotalSeconds -lt 40) { 1 } else { 0 })
    Remove-Item -LiteralPath $marker -Force -ErrorAction SilentlyContinue
    Add-MfBudgetCase 'BUD-07' 'an exhausted category refuses to start anything (exit 3)' 3 (Invoke-MfBudget @('-Action', 'Run', '-Category', 'safety', '-Kind', 'dev', '-Label', 'refused', '-Class', 'Light', '-FilePath', $pwshExe, '-ArgumentList', "$sleeper 1"))
    Add-MfBudgetCase 'BUD-08' '... and really started nothing' 1 $(if (-not (Test-Path -LiteralPath $marker)) { 1 } else { 0 })
    Add-MfBudgetCase 'BUD-09' 'Check refuses when the need does not fit (exit 3)' 3 (Invoke-MfBudget @('-Action', 'Check', '-Category', 'safety', '-NeedSeconds', '2'))
    # the functional pool (10 s) is shared: safety used about 6 s, so formats has at most about 4 s although its own limit is 20 s; nothing is moved
    Add-MfBudgetCase 'BUD-10' 'the pool limit applies across categories (formats cannot use 15 s)' 3 (Invoke-MfBudget @('-Action', 'Check', '-Category', 'formats', '-NeedSeconds', '15'))
    Add-MfBudgetCase 'BUD-11' 'the build pool is separate and untouched' 0 (Invoke-MfBudget @('-Action', 'Check', '-Category', 'build', '-NeedSeconds', '25'))
    Add-MfBudgetCase 'BUD-12' 'a manual record is counted like any other' 0 (Invoke-MfBudget @('-Action', 'Add', '-Category', 'build', '-Kind', 'diag', '-Label', 'manual', '-Seconds', '10'))
    Add-MfBudgetCase 'BUD-13' '... and reduces what is left (need 25 no longer fits)' 3 (Invoke-MfBudget @('-Action', 'Check', '-Category', 'build', '-NeedSeconds', '25'))
    Add-MfBudgetCase 'BUD-14' 'Status works' 0 (Invoke-MfBudget @('-Action', 'Status'))
} finally {
    $tmpRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
    if ($scratch.StartsWith($tmpRoot) -and (Split-Path -Leaf $scratch).StartsWith('mf-budget-test-')) { Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue }
}
$bad = @($results | Where-Object { -not $_.ok }).Count
Write-Host "BUDGET TESTS: $($results.Count) cases, $bad not as expected"
exit $(if ($bad) { 1 } else { 0 })
