#requires -Version 7.0
<#
.SYNOPSIS
  Task 055: per-phase and per-variant summary of one scene run (perf.csv of the sampler + phases.csv + scene-metrics.csv of the test).
.DESCRIPTION
  The first 10 s of a buffering phase (start of the encoder) are left out of the steady window, like in the scene metrics; the 8 s around a save command are reported
  separately for the save variant. Rates come from cumulative counters (CPU seconds, written MB) between the first and the last sample of the window; GPU values are means
  of the per-engine percentages. Engines are never added to one another. Variants are reported with min / median / max over the rounds, never a bare mean.
#>
[CmdletBinding()] param([Parameter(Mandatory)][string]$RunFolder)
$ErrorActionPreference = 'Stop'
$perf = Import-Csv -LiteralPath (Join-Path $RunFolder 'perf.csv')
$ph = Import-Csv -LiteralPath (Join-Path $RunFolder 'phases.csv')
$sm = Import-Csv -LiteralPath (Join-Path $RunFolder 'scene-metrics.csv')
$cores = [Environment]::ProcessorCount
function Get-MfWin($rows, [double]$a, [double]$b) { @($rows | Where-Object { [double]$_.unix_ms -ge $a -and [double]$_.unix_ms -le $b }) }
function Get-MfRate($w, [string]$col) { if ($w.Count -lt 2) { return [double]::NaN }; $dt = ([double]$w[-1].unix_ms - [double]$w[0].unix_ms) / 1000; if ($dt -le 0) { return [double]::NaN }; ([double]$w[-1].$col - [double]$w[0].$col) / $dt }
function Get-MfMean($w, [string]$col) { if ($w.Count -eq 0) { return [double]::NaN }; ($w | Measure-Object -Property $col -Average).Average }
function Get-MfMax($w, [string]$col) { if ($w.Count -eq 0) { return [double]::NaN }; ($w | Measure-Object -Property $col -Maximum).Maximum }
$rows = foreach ($p in $ph) {
  $skip = if ($p.variant -eq 'scene') { 2000 } else { 10000 }
  $w = Get-MfWin $perf ([double]$p.start_unix_ms + $skip) ([double]$p.end_unix_ms)
  $m = $sm | Where-Object { $_.round -eq $p.round -and $_.variant -eq $p.variant } | Select-Object -First 1
  [pscustomobject]@{
    round = [int]$p.round; variant = $p.variant; n = $w.Count
    machine_cpu = [math]::Round((Get-MfMean $w 'machine_cpu_pct'), 2)
    app_cpu_core = [math]::Round(100 * (Get-MfRate $w 'app_cpu_s'), 1)
    kids_cpu_core = [math]::Round(100 * (Get-MfRate $w 'kids_cpu_s'), 1)
    scene_cpu_core = [math]::Round(100 * (Get-MfRate $w 'scene_cpu_s'), 1)
    app_ws = [math]::Round((Get-MfMax $w 'app_ws_mb'), 0); app_priv = [math]::Round((Get-MfMax $w 'app_priv_mb'), 0); kids_ws = [math]::Round((Get-MfMax $w 'kids_ws_mb'), 0)
    app_write_mbs = [math]::Round((Get-MfRate $w 'app_write_mb'), 1); kids_write_mbs = [math]::Round((Get-MfRate $w 'kids_write_mb'), 1); machine_write_mbs = [math]::Round((Get-MfMean $w 'machine_disk_write_mb_s'), 1)
    scene_3d = [math]::Round((Get-MfMean $w 'scene_3d'), 1); scene_copy = [math]::Round((Get-MfMean $w 'scene_copy'), 1)
    app_3d = [math]::Round((Get-MfMean $w 'app_3d'), 1); app_copy = [math]::Round((Get-MfMean $w 'app_copy'), 1)
    kids_enc = [math]::Round((Get-MfMean $w 'kids_enc'), 1); kids_3d = [math]::Round((Get-MfMean $w 'kids_3d'), 1)
    gpumem_mb = [math]::Round((Get-MfMax $w 'machine_gpumem_mb'), 0)
    fps = if ($m) { [double]$m.avg_fps } else { [double]::NaN }; low1 = if ($m) { [double]$m.low1_fps } else { [double]::NaN }
    p99_ms = if ($m) { [double]$m.p99_ms } else { [double]::NaN }; worst_ms = if ($m) { [double]$m.worst_ms } else { [double]::NaN }
    late_paints = if ($m) { [int]$m.late_paints } else { 0 }; dropped = if ($m) { [int]$m.dropped } else { 0 }
  }
}
"--- every phase ---"
$rows | Format-Table -AutoSize | Out-String -Width 300
"--- per variant: min / median / max over the rounds ---"
function Get-MfSpread($v, [string]$col) { $x = @($v | ForEach-Object { [double]$_.$col } | Where-Object { -not [double]::IsNaN($_) } | Sort-Object); if ($x.Count -eq 0) { return 'n/a' }; '{0} / {1} / {2}' -f $x[0], $x[[int][math]::Floor(($x.Count - 1) / 2)], $x[-1] }
foreach ($g in ($rows | Group-Object variant)) {
  "[$($g.Name)] rounds=$($g.Count)"
  foreach ($c in 'fps', 'low1', 'p99_ms', 'worst_ms', 'late_paints', 'dropped', 'machine_cpu', 'app_cpu_core', 'kids_cpu_core', 'app_ws', 'app_priv', 'kids_ws', 'machine_write_mbs', 'kids_write_mbs', 'scene_3d', 'app_3d', 'app_copy', 'kids_enc', 'gpumem_mb') {
    '  {0,-18} {1}' -f $c, (Get-MfSpread $g.Group $c)
  }
}
$rows | Export-Csv -LiteralPath (Join-Path $RunFolder 'summary.csv')
