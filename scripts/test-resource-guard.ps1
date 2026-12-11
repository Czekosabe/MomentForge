#requires -Version 7.0
<#
.SYNOPSIS
  Tests of scripts/resource-guard.ps1 (RES-01, Task 015). No real memory pressure is created: the abort path is exercised by
  lowering the guard's own thresholds (visible in its log line), which proves the stop logic, not the thresholds themselves.
  Each case has a negative control (it must be able to fail). Output: one line per case; exit 0 only if all cases PASS.
#>
[CmdletBinding()]
param([string]$StateRoot = '')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$guard = Join-Path $PSScriptRoot 'resource-guard.ps1'
# Task 017-U (L-126): isolate the cases from an ENCLOSING guard. A guarded parent (scripts/resource-guard.ps1) sets CARGO_BUILD_JOBS and
# MF_RESOURCE_GUARDED; inherited here they made G7, G8a and G8b judge the parent's environment instead of their own (9 of 12 PASS when run inside a guard,
# 12 of 12 directly). The cases now start from a clean environment and the caller's values are restored afterwards. No check is weakened: the guard
# and quality.ps1 run their full resource precheck in the cases that test it, and the enclosing guard's protection of this process is untouched.
$savedGuardEnv = @{ MF_RESOURCE_GUARDED = $env:MF_RESOURCE_GUARDED; CARGO_BUILD_JOBS = $env:CARGO_BUILD_JOBS; MF_GUARD_TIMEOUT_S = $env:MF_GUARD_TIMEOUT_S }
Remove-Item -LiteralPath Env:\MF_RESOURCE_GUARDED -ErrorAction SilentlyContinue
Remove-Item -LiteralPath Env:\CARGO_BUILD_JOBS -ErrorAction SilentlyContinue
if (-not $StateRoot) { $StateRoot = Join-Path $repo 'perf-results/task015' }
$scratch = Join-Path $StateRoot ("guardtest-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force -Path $scratch | Out-Null
$scratchFull = [System.IO.Path]::GetFullPath($scratch)
$results = [System.Collections.Generic.List[object]]::new()

function Add-MfGuardTestResult {
    param([string]$Id, [string]$What, [bool]$Ok, [string]$Detail)
    $results.Add([pscustomobject]@{ Id = $Id; What = $What; Ok = $Ok; Detail = $Detail })
    '{0} {1} - {2} ({3})' -f ($(if ($Ok) { 'PASS' } else { 'FAIL' })), $Id, $What, $Detail
}
function Invoke-MfGuard {
    param([string[]]$GuardArgs)
    $out = & pwsh -NoProfile -File $guard @GuardArgs
    [pscustomobject]@{ Exit = $LASTEXITCODE; Out = ($out -join "`n") }
}
function Test-MfAlive { param([int]$ProcessId) $null -ne (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue) }
function Remove-MfScratchItem {
    param([string]$Target)
    $full = [System.IO.Path]::GetFullPath($Target)
    if (($full -ne $scratchFull) -and -not $full.StartsWith($scratchFull + [System.IO.Path]::DirectorySeparatorChar)) { throw "refusing to delete outside the test scratch: $full" }
    Remove-Item -LiteralPath $full -Recurse -Force
}

# child programs are tiny script files (no quoting problems through two levels of command lines)
$kids = Join-Path $scratch 'kids'
New-Item -ItemType Directory -Force -Path $kids | Out-Null
$mark1 = Join-Path $kids 'started1.txt'
$mark2 = Join-Path $kids 'started2.txt'
Set-Content -LiteralPath (Join-Path $kids 'sleep.ps1') -Value 'Start-Sleep -Seconds 90'
Set-Content -LiteralPath (Join-Path $kids 'exit0.ps1') -Value 'exit 0'
Set-Content -LiteralPath (Join-Path $kids 'exit7.ps1') -Value 'exit 7'
Set-Content -LiteralPath (Join-Path $kids 'jobs.ps1') -Value 'Write-Output "jobs=$env:CARGO_BUILD_JOBS"'
Set-Content -LiteralPath (Join-Path $kids 'limit.ps1') -Value 'Write-Output "limit=$env:MF_GUARD_TIMEOUT_S"'
Set-Content -LiteralPath (Join-Path $kids 'mark1.ps1') -Value "Set-Content -LiteralPath '$mark1' -Value x"
Set-Content -LiteralPath (Join-Path $kids 'mark2.ps1') -Value "Set-Content -LiteralPath '$mark2' -Value x"
# first token of -ArgumentList must not start with a dash (the guard's own parameter binder would take it for a parameter name):
# `pwsh <script.ps1>` runs the script, exactly like `pwsh -File <script.ps1>`.
function Get-MfKidArgs { param([string]$Kid) (Join-Path $kids $Kid) }

try {
    # G1 precheck blocks when criteria cannot be met (and starts nothing)
    $sd = Join-Path $scratch 'g1'
    $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g1', '-Class', 'Heavy', '-MinAvailMB', '99999999', '-StateDir', $sd, '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'mark1.ps1'))
    Add-MfGuardTestResult 'G1' 'impossible start criterion -> BLOCKED(12), child never started' (($r.Exit -eq 12) -and -not (Test-Path -LiteralPath $mark1)) "exit=$($r.Exit)"

    # G2 negative control of G1: with the registered criteria the same kind of child DOES start (otherwise G1 proves nothing)
    $sd = Join-Path $scratch 'g2'
    $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g2', '-Class', 'Light', '-StateDir', $sd, '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'mark2.ps1'))
    Add-MfGuardTestResult 'G2' 'registered Light criteria on this machine -> child started, exit 0' (($r.Exit -eq 0) -and (Test-Path -LiteralPath $mark2)) "exit=$($r.Exit); $($r.Out.Split("`n")[0])"

    # G3 exit code of the child is passed through
    $sd = Join-Path $scratch 'g3'
    $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g3', '-Class', 'Light', '-StateDir', $sd, '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'exit7.ps1'))
    Add-MfGuardTestResult 'G3' 'child exit code 7 is passed through' ($r.Exit -eq 7) "exit=$($r.Exit)"

    # G4 pressure stop: only OUR child tree dies; an unrelated process with the SAME image name survives
    $sd = Join-Path $scratch 'g4'
    $decoy = Start-Process -FilePath 'pwsh' -ArgumentList @('-NoProfile', '-File', (Join-Path $kids 'sleep.ps1')) -PassThru -WindowStyle Hidden
    try {
        $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g4', '-Class', 'Light', '-StateDir', $sd, '-AbortAvailMB', '99999999', '-PollMs', '300', '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'sleep.ps1'))
        $log = Get-Content -LiteralPath (Join-Path $sd 'resource-guard.jsonl') | ForEach-Object { $_ | ConvertFrom-Json }
        $started = @($log | Where-Object { $_.event -eq 'child-started' })[0]
        $childGone = $started -and -not (Test-MfAlive -ProcessId ([int]$started.childPid))
        Add-MfGuardTestResult 'G4a' 'pressure -> exit 13, own child gone' (($r.Exit -eq 13) -and $childGone) "exit=$($r.Exit); childGone=$childGone"
        Add-MfGuardTestResult 'G4b' 'unrelated process with the same image name is untouched' (Test-MfAlive -ProcessId $decoy.Id) "decoy pid=$($decoy.Id)"
        Add-MfGuardTestResult 'G4c' 'stop marker written' (Test-Path -LiteralPath (Join-Path $sd 'stop-g4.json')) 'stop-g4.json'
    } finally { if (-not $decoy.HasExited) { $decoy.Kill($true) } }

    # G5 no automatic retry after a resource stop; deliberate acknowledgement allows it
    $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g4', '-Class', 'Light', '-StateDir', $sd, '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'exit0.ps1'))
    Add-MfGuardTestResult 'G5a' 'repeat after resource stop is refused (15)' ($r.Exit -eq 15) "exit=$($r.Exit)"
    $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g4', '-Class', 'Light', '-StateDir', $sd, '-AcknowledgeStop', '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'exit0.ps1'))
    Add-MfGuardTestResult 'G5b' 'repeat with -AcknowledgeStop runs (0)' ($r.Exit -eq 0) "exit=$($r.Exit)"

    # G6 one heavy operation at a time (the second one is refused, not queued)
    $sd = Join-Path $scratch 'g6'
    New-Item -ItemType Directory -Force -Path $sd | Out-Null
    $kidSleep = Join-Path $kids 'sleep.ps1'
    $first = Start-Process -FilePath 'pwsh' -PassThru -WindowStyle Hidden -ArgumentList @('-NoProfile', '-File', $guard, '-Action', 'Run', '-Name', 'g6a', '-Class', 'Heavy', '-StateDir', $sd, '-FilePath', 'pwsh', '-ArgumentList', $kidSleep)
    try {
        $lock = Join-Path $sd 'heavy.lock.json'
        $deadline = (Get-Date).AddSeconds(40)
        while (-not (Test-Path -LiteralPath $lock) -and (Get-Date) -lt $deadline -and -not $first.HasExited) { Start-Sleep -Milliseconds 300 }
        if (Test-Path -LiteralPath $lock) {
            $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g6b', '-Class', 'Heavy', '-StateDir', $sd, '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'exit0.ps1'))
            Add-MfGuardTestResult 'G6' 'second heavy operation while the first is alive -> refused (14)' ($r.Exit -eq 14) "exit=$($r.Exit)"
        } else {
            # the machine may not meet the Heavy criteria right now: then G6 did not run and is reported as a failure, never PASS
            Add-MfGuardTestResult 'G6' 'second heavy operation refused (14)' $false 'NOT RUN: first guard did not take the lock (Heavy precheck blocked?)'
        }
    } finally { if (-not $first.HasExited) { & taskkill.exe /PID ([string]$first.Id) /T /F *> $null } }

    # G7 CARGO_BUILD_JOBS reaches the child only; the caller's environment is unchanged
    $sd = Join-Path $scratch 'g7'
    $outLog = Join-Path $kids 'child.log'
    $before = $env:CARGO_BUILD_JOBS
    $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g7', '-Class', 'Light', '-StateDir', $sd, '-LogPath', $outLog, '-CargoJobs', '3', '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'jobs.ps1'))
    $txt = if (Test-Path -LiteralPath $outLog) { (Get-Content -LiteralPath $outLog -Raw).Trim() } else { '' }
    Add-MfGuardTestResult 'G7' 'child sees CARGO_BUILD_JOBS=3; this process is unchanged' (($txt -eq 'jobs=3') -and ($env:CARGO_BUILD_JOBS -eq $before)) "child said '$txt'"

    # G9 (Task 031, L-241) the effective time limit reaches the child as MF_GUARD_TIMEOUT_S (informational); the caller's environment is unchanged
    $sd = Join-Path $scratch 'g9'
    $outLog9 = Join-Path $kids 'child9.log'
    $before9 = $env:MF_GUARD_TIMEOUT_S
    $r = Invoke-MfGuard @('-Action', 'Run', '-Name', 'g9', '-Class', 'Light', '-StateDir', $sd, '-LogPath', $outLog9, '-TimeoutSec', '77', '-FilePath', 'pwsh', '-ArgumentList', (Get-MfKidArgs 'limit.ps1'))
    $txt9 = if (Test-Path -LiteralPath $outLog9) { (Get-Content -LiteralPath $outLog9 -Raw).Trim() } else { '' }
    Add-MfGuardTestResult 'G9' 'child sees MF_GUARD_TIMEOUT_S=77; this process is unchanged' (($txt9 -eq 'limit=77') -and ($env:MF_GUARD_TIMEOUT_S -eq $before9)) "child said '$txt9'"

    # G8 quality.ps1 does not start ANY check when the resource precheck fails (exit 2, BLOCKED); negative control: the
    # same call without the impossible criterion is not blocked by RES-01 (only the Q-21 line is inspected, -Only Q-03 = cheap logo check)
    $env:MF_RES_MIN_AVAIL_MB = '99999999'
    try { $q = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'quality.ps1') -Mode quick -Only Q-03; $qExit = $LASTEXITCODE } finally { Remove-Item Env:\MF_RES_MIN_AVAIL_MB }
    $qText = $q -join "`n"
    Add-MfGuardTestResult 'G8a' 'quality.ps1 with an unmeetable resource criterion -> exit 2, Q-21 BLOCKED, no check line' (($qExit -eq 2) -and ($qText -match '\[Q-21\] BLOCKED') -and ($qText -notmatch '\[Q-03\]')) "exit=$qExit"
    $q = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'quality.ps1') -Mode quick -Only Q-03
    $qText = $q -join "`n"
    Add-MfGuardTestResult 'G8b' 'quality.ps1 under the registered criteria -> Q-21 PASS and the check runs' (($LASTEXITCODE -eq 0) -and ($qText -match '\[Q-21\] PASS') -and ($qText -match '\[Q-03\] PASS')) "exit=$LASTEXITCODE"
} finally {
    foreach ($k in $savedGuardEnv.Keys) { if ($null -ne $savedGuardEnv[$k]) { Set-Item -LiteralPath "Env:\$k" -Value $savedGuardEnv[$k] } }
    Start-Sleep -Milliseconds 500
    if (Test-Path -LiteralPath $scratch) { Remove-MfScratchItem -Target $scratch }
}
$bad = @($results | Where-Object { -not $_.Ok }).Count
"SUMMARY: $($results.Count - $bad) PASS, $bad not PASS"
if ($bad -gt 0) { exit 1 } else { exit 0 }
