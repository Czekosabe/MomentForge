#requires -Version 7.0
# Task 054: tests of the guards and of the external supervisor on DUMMY processes (pwsh sleeping). No engine, no FFmpeg, nothing of the user's is touched.
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'mf-trial-guards.ps1')
$fails = 0
function Assert-MfCase([string]$Name, [bool]$Ok, [string]$Detail = '') { if ($Ok) { Write-Host "PASS $Name $Detail" } else { Write-Host "FAIL $Name $Detail"; $script:fails++ } }
$good = { param($own) [pscustomobject]@{ FreeBytes = 100GB; CommitPct = 30.0; FullscreenForeign = $false; GamePresent = $false } }
$drive = (Get-Location).Drive.Name
$dummy = (Get-Command pwsh).Source
$sleepArgs = @('-NoProfile', '-Command', 'Start-Sleep -Seconds 120')

# snapshot checks
foreach ($c in @(
    @{ n = 'disk below 20 GB'; s = [pscustomobject]@{ FreeBytes = 19GB; CommitPct = 10.0; FullscreenForeign = $false; GamePresent = $false } },
    @{ n = 'commit 80 %'; s = [pscustomobject]@{ FreeBytes = 50GB; CommitPct = 80.0; FullscreenForeign = $false; GamePresent = $false } },
    @{ n = 'foreign full-screen'; s = [pscustomobject]@{ FreeBytes = 50GB; CommitPct = 10.0; FullscreenForeign = $true; GamePresent = $false } },
    @{ n = 'game present'; s = [pscustomobject]@{ FreeBytes = 50GB; CommitPct = 10.0; FullscreenForeign = $false; GamePresent = $true } })) {
  $r = Test-MfGuardSnapshot -Snapshot $c.s
  Assert-MfCase "snapshot violates: $($c.n)" ($r.Count -eq 1) ($r -join '|')
}
Assert-MfCase 'snapshot clean' ((Test-MfGuardSnapshot -Snapshot (& $good 0)).Count -eq 0)
Assert-MfCase 'exactly 20 GB is allowed, 79.9 % is allowed' ((Test-MfGuardSnapshot -Snapshot ([pscustomobject]@{ FreeBytes = 20GB; CommitPct = 79.9; FullscreenForeign = $false; GamePresent = $false })).Count -eq 0)

# the real snapshot runs and has the right shape (no names or paths in it)
$real = Get-MfGuardSnapshot -Drive $drive
Assert-MfCase 'real snapshot shape' (($real.PSObject.Properties.Name -join ',') -eq 'FreeBytes,CommitPct,FullscreenForeign,GamePresent') ($real | ConvertTo-Json -Compress)

# a command that ends by itself keeps its exit code
$r = Invoke-MfSupervised -FilePath $dummy -ArgumentList @('-NoProfile', '-Command', 'exit 7') -HardLimitSeconds 60 -Drive $drive -SnapshotProvider $good -CheckEverySeconds 1
Assert-MfCase 'exit code passes through' ($r.ExitCode -eq 7 -and $r.Reason -eq '') "$($r.ExitCode)"

# the hard limit ends a command that would run for 120 s; the process is gone afterwards
$sw = [Diagnostics.Stopwatch]::StartNew()
$r = Invoke-MfSupervised -FilePath $dummy -ArgumentList $sleepArgs -HardLimitSeconds 4 -Drive $drive -SnapshotProvider $good -CheckEverySeconds 1
Assert-MfCase 'hard limit kills the own process' ($r.ExitCode -eq 125 -and $r.Reason -like 'hard time limit*' -and $sw.Elapsed.TotalSeconds -lt 30) "$($sw.Elapsed.TotalSeconds) s: $($r.Reason)"

# a stale heartbeat (a hung read after the trial's own clock loop stopped) ends it
$hb = Join-Path ([IO.Path]::GetTempPath()) "mf-hb-$PID.txt"; Set-Content -LiteralPath $hb -Value 'x'; (Get-Item -LiteralPath $hb).LastWriteTime = (Get-Date).AddMinutes(-10)
$r = Invoke-MfSupervised -FilePath $dummy -ArgumentList $sleepArgs -HardLimitSeconds 60 -HeartbeatPath $hb -HeartbeatGraceSeconds 1 -HeartbeatStaleSeconds 3 -Drive $drive -SnapshotProvider $good -CheckEverySeconds 1
Assert-MfCase 'stale heartbeat ends the run' ($r.ExitCode -eq 125 -and $r.Reason -like 'no heartbeat*') $r.Reason
Remove-Item -LiteralPath $hb -Force

# a guard violation during the run ends it (provider turns bad after the start)
$flag = Join-Path ([IO.Path]::GetTempPath()) "mf-flag-$PID.txt"; if (Test-Path -LiteralPath $flag) { Remove-Item -LiteralPath $flag -Force }
$provider = { param($own) if ($own -ne 0) { [pscustomobject]@{ FreeBytes = 5GB; CommitPct = 30.0; FullscreenForeign = $false; GamePresent = $false } } else { [pscustomobject]@{ FreeBytes = 100GB; CommitPct = 30.0; FullscreenForeign = $false; GamePresent = $false } } }
$r = Invoke-MfSupervised -FilePath $dummy -ArgumentList $sleepArgs -HardLimitSeconds 60 -GuardEverySeconds 2 -Drive $drive -SnapshotProvider $provider -CheckEverySeconds 1
Assert-MfCase 'guard violation ends the run' ($r.ExitCode -eq 125 -and $r.Reason -like 'guard:*free disk*') $r.Reason

# a violated guard before the start refuses to start at all
$bad = { param($own) [pscustomobject]@{ FreeBytes = 100GB; CommitPct = 30.0; FullscreenForeign = $false; GamePresent = $true } }
$before = @(Get-Process pwsh).Count
$r = Invoke-MfSupervised -FilePath $dummy -ArgumentList $sleepArgs -HardLimitSeconds 60 -Drive $drive -SnapshotProvider $bad -CheckEverySeconds 1
Assert-MfCase 'refused before the start' ($r.ExitCode -eq 125 -and $r.Reason -like 'refused*' -and @(Get-Process pwsh).Count -eq $before) $r.Reason

# a foreign process is never touched: a sleeping pwsh that the supervisor did not start survives a supervised kill
$foreign = Start-Process -FilePath $dummy -ArgumentList $sleepArgs -PassThru -WindowStyle Hidden
try {
  $r = Invoke-MfSupervised -FilePath $dummy -ArgumentList $sleepArgs -HardLimitSeconds 3 -Drive $drive -SnapshotProvider $good -CheckEverySeconds 1
  Assert-MfCase 'a foreign process survives' (-not $foreign.HasExited)
}
finally { if (-not $foreign.HasExited) { Stop-Process -Id $foreign.Id -Force } }

if ($fails -gt 0) { Write-Host "FAIL: $fails case(s)"; exit 1 }
Write-Host 'ALL PASS'
