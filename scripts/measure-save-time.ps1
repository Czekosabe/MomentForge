#requires -Version 7.0
<#
.SYNOPSIS
  Task 052: runs ONE series of save-time measurements (tests/save_time_it.rs) with the process-tree sampler beside it. Synthetic generator only; nothing is captured.
.DESCRIPTION
  The plan (modes, rounds, scenarios, verification) goes to the test through the environment and is written into run.txt of the run before the first save.
  Every run gets its own folder under perf-results/task052/series (never reused). The launches of FFmpeg/ffprobe are counted by the gate of the task.
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)][string]$Label,
  [string]$Modes = 'combined,per-track-audio-feed',
  [int]$Rounds = 3,
  [string]$Scenarios = 's30,s300,d300',
  [int]$FillSeconds = 306,
  [ValidateSet('none', 'frames')][string]$Verify = 'frames',
  [string]$Target = 'measure',
  [string]$Filter = 'the_time_of_a_save_stage_by_stage',
  [int]$MaxSeconds = 3000
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'mf-evidence-paths.ps1')
$out = New-MfRunFolder -Dir 'perf-results/task052/series' -Stem $Label
$env:MF_ST_MODES = $Modes; $env:MF_ST_ROUNDS = "$Rounds"; $env:MF_ST_SCEN = $Scenarios; $env:MF_ST_FILL_S = "$FillSeconds"; $env:MF_ST_VERIFY = $Verify
Set-Content -LiteralPath (Join-Path $out 'plan.txt') -Value "label=$Label modes=$Modes rounds=$Rounds scenarios=$Scenarios fill=$FillSeconds verify=$Verify target=$Target filter=$Filter max_s=$MaxSeconds start=$(Get-Date -Format s)"
$free = (Get-PSDrive -Name (Get-Location).Drive.Name).Free
if ($free -lt 20GB) { Write-Error "SERIES-REFUSED: free disk $([int]($free / 1GB)) GB < 20 GB"; exit 2 }
$pattern = if ($Target -eq 'measure') { 'save_time_it*' } else { 'exact_it*' }
$sampler = Start-Process -FilePath pwsh -PassThru -WindowStyle Hidden -ArgumentList @('-NoProfile', '-File', 'scripts/sample-replay-cost.ps1', '-RootNamePattern', $pattern, '-OutCsv', "$out/samples.csv", '-Seconds', "$($MaxSeconds + 300)", '-WaitForStartSeconds', '900')
try {
  & pwsh -NoProfile -File scripts/test-replay-engine.ps1 -Target $Target -Filter $Filter -LogDir $out
  $code = $LASTEXITCODE
}
finally {
  if ($sampler -and -not $sampler.HasExited) { Stop-Process -Id $sampler.Id -Force }
}
Add-Content -LiteralPath (Join-Path $out 'plan.txt') -Value "end=$(Get-Date -Format s) exit=$code"
Write-Host "SERIES-DONE $out exit=$code"
exit $code
