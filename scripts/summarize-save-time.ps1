#requires -Version 7.0
<#
.SYNOPSIS
  Task 052: summarises one run folder of scripts/measure-save-time.ps1 (saves.csv, stages.csv): every clip, then median and maximum per mode/scenario/clip index.
  No percentiles are computed from a few runs; a single observation is labelled as such.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$RunFolder)
$ErrorActionPreference = 'Stop'
$csv = Get-ChildItem -LiteralPath $RunFolder -Recurse -Filter saves.csv | Select-Object -First 1
if (-not $csv) { Write-Error 'no saves.csv'; exit 2 }
$dir = $csv.DirectoryName
$saves = Import-Csv -LiteralPath (Join-Path $dir 'saves.csv')
$stages = Import-Csv -LiteralPath (Join-Path $dir 'stages.csv')
'--- every clip (ms from its own T) ---'
$saves | Sort-Object { [int]$_.round }, mode, scenario, { [int]$_.k } | Format-Table round, mode, scenario, k, t_axis_ms, ready_ms, visible_ms, pinned_ms, tail_ready_ms, planned_ms, processed_ms, published_ms, processes -AutoSize | Out-String -Width 250
'--- median / max / n of ready_ms per mode, scenario, clip index ---'
$saves | Group-Object mode, scenario, k | ForEach-Object {
    $v = @($_.Group | ForEach-Object { [int]$_.ready_ms } | Sort-Object)
    $n = $v.Count
    $med = if ($n % 2) { $v[($n - 1) / 2] } else { [int](($v[$n / 2 - 1] + $v[$n / 2]) / 2) }
    [pscustomobject]@{ group = $_.Name; n = $n; median_ms = $med; max_ms = $v[-1]; values = ($v -join ' ') }
} | Format-Table -AutoSize | Out-String -Width 250
'--- per stage: median wall / cpu (user+kernel) / fed MB / blocked per mode, scenario, tag ---'
$stages | Group-Object mode, scenario, tag | ForEach-Object {
    $w = @($_.Group | ForEach-Object { [int]$_.wall_ms } | Sort-Object)
    $c = @($_.Group | ForEach-Object { [int]$_.cpu_user_ms + [int]$_.cpu_kernel_ms } | Sort-Object)
    $f = @($_.Group | ForEach-Object { [double]$_.fed_bytes / 1MB } | Sort-Object)
    $b = @($_.Group | ForEach-Object { [int]$_.feed_blocked_ms } | Sort-Object)
    $m = { param($a) $a[[int][math]::Floor(($a.Count - 1) / 2)] }
    [pscustomobject]@{ group = $_.Name; n = $w.Count; wall_med = (& $m $w); wall_max = $w[-1]; cpu_med = (& $m $c); fed_mb_med = [math]::Round((& $m $f), 1); blocked_med = (& $m $b) }
} | Format-Table -AutoSize | Out-String -Width 250
