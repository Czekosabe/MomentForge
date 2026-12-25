#requires -Version 7.0
<#
.SYNOPSIS
  Task 055: cost of the REAL release MomentForge window (one binary per run) on an isolated profile: opening, an idle visible window, the minimised window.
.DESCRIPTION
  Starts the given mf-library.exe with an own data folder (a fresh one per run, below perf-results/task055/app-cost/<run>), either an empty library or a synthetic one
  (mf-libtool gen-db, records only: the files do not exist), WITHOUT thumbnails, audio and the file watcher. Phases: open (first -OpenSeconds), idle visible (-IdleSeconds),
  minimised (-MinSeconds; the window of THIS process is minimised with ShowWindow, nothing else), restored (-IdleSeconds). One row per second: process CPU seconds, working set,
  private bytes, context switches per second of all threads of the process (wake-ups), GPU engine utilisation of this process (3D / Copy / Video Encode, never summed across engines).
  Only the process started here is read and stopped (by pid + start time). Nothing is captured; nothing outside the repository is written.
.OUTPUTS  <run>/samples.csv, <run>/phases.csv (per phase: mean CPU % of ONE core and of the whole machine, WS/private at the end, mean context switches/s), <run>/run.txt
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)][string]$Exe,
  [Parameter(Mandatory)][string]$Label,
  [ValidateSet('empty', 'synthetic')][string]$Library = 'empty',
  [int]$Records = 1000,
  [string]$WindowSize = '1360x820',
  [int]$OpenSeconds = 20, [int]$IdleSeconds = 30, [int]$MinSeconds = 30,
  [string]$Extra = '',
  [string]$OutRoot = 'perf-results/task055/app-cost'
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'mf-evidence-paths.ps1')
$run = New-MfRunFolder -Dir $OutRoot -Stem $Label
$data = Join-Path $run 'data'
New-Item -ItemType Directory -Force -Path $data | Out-Null
if ($Library -eq 'synthetic') {
  $db = Join-Path $data 'db/library.db'
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $db) | Out-Null
  & (Join-Path (Split-Path -Parent $Exe) 'mf-libtool.exe') gen-db --db $db --n $Records | Out-Null
  if ($LASTEXITCODE -ne 0) { throw 'gen-db failed' }
}
Add-Type -Namespace MfNative -Name Win -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int cmd);
'@
$cores = [Environment]::ProcessorCount
$argv = @('--data-dir', $data, '--no-thumbs', '--no-audio', '--no-watch', '--window-size', $WindowSize)
if ($Extra) { $argv += ($Extra -split ' ') }
"exe=$Exe label=$Label library=$Library records=$Records window=$WindowSize open=$OpenSeconds idle=$IdleSeconds min=$MinSeconds extra=$Extra cores=$cores" | Set-Content -LiteralPath (Join-Path $run 'run.txt')
$p = Start-Process -FilePath $Exe -ArgumentList $argv -PassThru
$startedAt = $p.StartTime
'phase,t_s,cpu_s,ws_mb,private_mb,ctx_switches_s,gpu3d,gpucopy,gpuenc,gpumem_mb' | Set-Content -LiteralPath (Join-Path $run 'samples.csv')
$script:phase = 'open'
function Get-MfOwnSample([System.Diagnostics.Process]$P0) {
  $P0.Refresh()
  if ($P0.HasExited) { return $null }
  $ctx = 0.0
  try { $ctx = (Get-Counter -Counter "\Thread($($P0.ProcessName)*)\Context Switches/sec" -ErrorAction Stop).CounterSamples | Where-Object { $_.Path -match [regex]::Escape($P0.ProcessName) } | Measure-Object CookedValue -Sum | Select-Object -ExpandProperty Sum } catch { }
  $g3 = 0.0; $gc = 0.0; $ge = 0.0; $gm = 0.0
  try {
    $s = (Get-Counter -Counter @('\GPU Engine(*)\Utilization Percentage', '\GPU Process Memory(*)\Dedicated Usage') -ErrorAction Stop).CounterSamples | Where-Object { $_.Path -like "*pid_$($P0.Id)_*" }
    foreach ($x in $s) {
      if ($x.Path -like '*gpu engine*') {
        if ($x.InstanceName -match 'engtype_3D') { $g3 += $x.CookedValue } elseif ($x.InstanceName -match 'engtype_Copy') { $gc += $x.CookedValue } elseif ($x.InstanceName -match 'engtype_VideoEncode') { $ge += $x.CookedValue }
      } else { $gm += $x.CookedValue / 1MB }
    }
  } catch { }
  [pscustomobject]@{ cpu = $P0.TotalProcessorTime.TotalSeconds; ws = $P0.WorkingSet64 / 1MB; priv = $P0.PrivateMemorySize64 / 1MB; ctx = $ctx; g3 = $g3; gc = $gc; ge = $ge; gm = $gm }
}
$plan = @(@('open', $OpenSeconds), @('idle', $IdleSeconds), @('minimised', $MinSeconds), @('restored', $IdleSeconds))
$t0 = Get-Date
try {
  foreach ($ph in $plan) {
    $name = $ph[0]; $len = $ph[1]
    if ($name -eq 'minimised') {
      $p.Refresh(); [void][MfNative.Win]::ShowWindow($p.MainWindowHandle, 6)   # SW_MINIMIZE of our own window
    }
    if ($name -eq 'restored') { $p.Refresh(); [void][MfNative.Win]::ShowWindow($p.MainWindowHandle, 9) }   # SW_RESTORE
    $until = (Get-Date).AddSeconds($len)
    while ((Get-Date) -lt $until) {
      $s = Get-MfOwnSample $p
      if (-not $s) { throw "the process ended during phase $name" }
      "{0},{1:N1},{2:N3},{3:N1},{4:N1},{5:N0},{6:N1},{7:N1},{8:N1},{9:N1}" -f $name, ((Get-Date) - $t0).TotalSeconds, $s.cpu, $s.ws, $s.priv, $s.ctx, $s.g3, $s.gc, $s.ge, $s.gm | Add-Content -LiteralPath (Join-Path $run 'samples.csv')
      Start-Sleep -Milliseconds 700
    }
  }
}
finally {
  if ($p -and -not $p.HasExited -and $p.StartTime -eq $startedAt) { Stop-Process -Id $p.Id -Force; [void]$p.WaitForExit(10000) }
}
$rows = Import-Csv -LiteralPath (Join-Path $run 'samples.csv')
$out = foreach ($g in ($rows | Group-Object phase)) {
  $r = @($g.Group); if ($r.Count -lt 2) { continue }
  $dt = [double]$r[-1].t_s - [double]$r[0].t_s; $dc = [double]$r[-1].cpu_s - [double]$r[0].cpu_s
  [pscustomobject]@{
    phase = $g.Name; seconds = [math]::Round($dt, 1)
    cpu_core_pct = [math]::Round(100 * $dc / $dt, 2); cpu_machine_pct = [math]::Round(100 * $dc / $dt / $cores, 3)
    ws_end_mb = [double]$r[-1].ws_mb; private_end_mb = [double]$r[-1].private_mb
    ctx_switches_s = [math]::Round(($r | Measure-Object -Property ctx_switches_s -Average).Average, 0)
    gpu3d = [math]::Round(($r | Measure-Object -Property gpu3d -Average).Average, 2)
    gpucopy = [math]::Round(($r | Measure-Object -Property gpucopy -Average).Average, 2)
    gpumem_mb = [math]::Round(($r | Measure-Object -Property gpumem_mb -Average).Average, 0)
  }
}
$out | Export-Csv -LiteralPath (Join-Path $run 'phases.csv') -NoTypeInformation
$out | Format-Table -AutoSize | Out-String -Width 200
Write-Host "APP-COST-DONE $run"
