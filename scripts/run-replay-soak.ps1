#requires -Version 7.0
<#
.SYNOPSIS
  Runs the Instant Replay trial (Task 051): the real engine on the built-in generator, saves on a schedule, every clip verified, the process tree sampled.
.DESCRIPTION
  Nothing is captured: the source is the generator of the test target. Mode Smoke (default) is the short check of the automation (135 s). Mode Full is the 8 h
  trial of docs/procedures/INSTANT_REPLAY_STABILITY_8H.md and is REFUSED without -DecisionId (the decision to run it is the owner's / the coordinator's; Task 051
  did not run it). Schedules: -SaveCount 100 spreads 100 saves evenly; the default is a save every 7 minutes (about 68 saves in 8 h). The guards of the plan live
  in the test target (hard time limit, free disk >= 20 GB, buffer <= 1.25 x its limit). Logs and samples: <OutDir>.
#>
[CmdletBinding()]
param(
  [ValidateSet('Smoke', 'Full')][string]$Mode = 'Smoke',
  [string]$DecisionId = '',
  [int]$SaveCount = 0,
  [string]$OutDir = 'perf-results/task052/soak'
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
if ($Mode -eq 'Full' -and [string]::IsNullOrWhiteSpace($DecisionId)) {
  Write-Error 'SOAK-REFUSED: the full 8 h trial needs its own decision (-DecisionId). Nothing was started.'
  exit 2
}
# a fresh folder per run: an earlier run's samples and logs are never reused or overwritten (Task 052)
. (Join-Path $PSScriptRoot 'mf-evidence-paths.ps1')
$OutDir = New-MfRunFolder -Dir $OutDir -Stem $(if ($Mode -eq 'Full') { 'full' } else { 'smoke' })
$env:MF_SOAK_TOTAL_S = if ($Mode -eq 'Full') { '28800' } else { '135' }
$env:MF_SOAK_HISTORY_S = if ($Mode -eq 'Full') { '300' } else { '40' }
$env:MF_SOAK_FIRST_S = if ($Mode -eq 'Full') { '300' } else { '45' }
$env:MF_SOAK_PERIOD_S = if ($Mode -eq 'Full') { '420' } else { '25' }
$env:MF_SOAK_LENGTHS = if ($Mode -eq 'Full') { '15,30,60,120,300' } else { '10,20,40' }
$env:MF_SOAK_OVERLAP_EVERY = if ($Mode -eq 'Full') { '10' } else { '3' }
$env:MF_SOAK_MAX_BYTES = if ($Mode -eq 'Full') { '1288490188' } else { '629145600' }
$env:MF_SOAK_COUNT = [string]$SaveCount
$env:MF_REPLAY_IT_TASK = 'task054'
if ($Mode -eq 'Full') { $env:MF_SOAK_FULL = $DecisionId } else { Remove-Item -LiteralPath Env:MF_SOAK_FULL -ErrorAction SilentlyContinue }
$free = (Get-PSDrive -Name (Get-Location).Drive.Name).Free
if ($free -lt 20GB) { Write-Error "SOAK-REFUSED: free disk $([int]($free / 1GB)) GB < 20 GB"; exit 2 }
$sampler = Start-Process -FilePath pwsh -PassThru -WindowStyle Hidden -ArgumentList @('-NoProfile', '-File', 'scripts/sample-replay-cost.ps1', '-RootNamePattern', 'soak_it*', '-OutCsv', "$OutDir/samples.csv", '-Seconds', ([string]([int]$env:MF_SOAK_TOTAL_S + 600)), '-WaitForStartSeconds', '1200')
try {
  # external supervision of the whole process tree (Task 054): hard time limit, heartbeat of soak.csv, disk / memory / game guards every 60 s
  . (Join-Path $PSScriptRoot 'mf-trial-guards.ps1')
  $hard = [int]$env:MF_SOAK_TOTAL_S + $(if ($Mode -eq 'Full') { 3600 } else { 420 })
  $sup = Invoke-MfSupervised -FilePath 'pwsh' -ArgumentList @('-NoProfile', '-File', 'scripts/test-replay-engine.ps1', '-Filter', 'the_trial_saves_on_schedule', '-LogDir', $OutDir, '-Target', 'soak') `
    -HardLimitSeconds $hard -HeartbeatPath (Join-Path (Get-Location) 'perf-results/task054/it/soak-*/soak.csv') -Drive (Get-Location).Drive.Name -LogPath (Join-Path $OutDir 'supervisor.log')
  $code = $sup.ExitCode
  if ($sup.Reason) { Write-Host "SOAK-STOPPED by the supervisor: $($sup.Reason)" }
}
finally {
  if ($sampler -and -not $sampler.HasExited) { Stop-Process -Id $sampler.Id -Force }
}
exit $code
