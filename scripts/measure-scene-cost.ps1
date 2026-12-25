#requires -Version 7.0
<#
.SYNOPSIS
  Task 055: the interleaved scene comparison (scene alone / buffering / buffering + a save) on OUR OWN D3D test window, with the process-group sampler beside it.
.DESCRIPTION
  Runs the ignored test `the_scene_alone_buffering_and_buffering_with_a_save_run_interleaved_on_one_scene` of the application crate (non-distributed test target;
  the product stays locked). -Load is the GPU load of the scene (0 = light, about 5 % of the 3D engine at 1080p; 7 = heavier, about 40 %). Nothing is captured but
  that window. A fresh folder per run under perf-results/task055/scene.
#>
[CmdletBinding()]
param(
  [int]$Load = 0, [ValidateSet('720', '1080')][string]$Size = '1080', [int]$PhaseSeconds = 36, [int]$Rounds = 3,
  [string]$Variants = 'scene,buffer,save', [string]$Label = 'scene'
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'mf-evidence-paths.ps1')
$out = New-MfRunFolder -Dir 'perf-results/task055/scene' -Stem "$Label-l$Load-$Size"
$free = (Get-PSDrive -Name (Get-Location).Drive.Name).Free
if ($free -lt 20GB) { Write-Error "REFUSED: free disk below 20 GB"; exit 2 }
$env:MF_SC_OUT = (Resolve-Path -LiteralPath $out).Path; $env:MF_APP_IT_TASK = 'task055'; $env:MF_WGC_SIZE = $Size; $env:MF_SC_LOAD = "$Load"; $env:MF_SC_PHASE_S = "$PhaseSeconds"; $env:MF_SC_ROUNDS = "$Rounds"; $env:MF_SC_VARIANTS = $Variants
"label=$Label load=$Load size=$Size phase_s=$PhaseSeconds rounds=$Rounds variants=$Variants" | Set-Content -LiteralPath (Join-Path $out 'plan.txt')
$total = $PhaseSeconds * $Rounds * ($Variants -split ',').Count + 200
$sampler = Start-Process -FilePath pwsh -PassThru -WindowStyle Hidden -ArgumentList @('-NoProfile', '-File', 'scripts/sample-scene-cost.ps1', '-AppPattern', 'mf_library*', '-OutCsv', "$out/perf.csv", '-Seconds', "$total", '-WaitForStartSeconds', '600')
try {
  & pwsh -NoProfile -File scripts/test-replay-engine.ps1 -Target app-wgc -LogDir $out -Filter the_scene_alone_buffering
  $code = $LASTEXITCODE
}
finally { if ($sampler -and -not $sampler.HasExited) { Stop-Process -Id $sampler.Id -Force } }
Write-Host "SCENE-DONE $out exit=$code"
exit $code
