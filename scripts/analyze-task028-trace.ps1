#requires -Version 7.0
<#
.SYNOPSIS
  Development tool (Task 028 round 2): per-run analysis of a worker trace (`trace/worker.csv`): write stalls of the encoder input (with the state of the
  helper process during each stall), queue evictions, the lateness of the slot clock and the split of the copy time. Measures, does not judge.
.EXAMPLE
  pwsh -File scripts/analyze-task028-trace.ps1 -Run perf-results/task028/diag/r2-x1-gdi720/g720-1,perf-results/task028/diag/r2-x1-gdi720/g720-2
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string[]]$Run, [int]$StallMs = 60)
$ErrorActionPreference = 'Stop'
function Get-MfTraceRows([string]$Path) {
    Get-Content -LiteralPath $Path | Select-Object -Skip 1 | ForEach-Object {
        $p = $_.Split(',')
        [pscustomobject]@{ t = [int64]$p[0]; s = [int]$p[1]; a = [int64]$p[2]; b = [int64]$p[3]; c = [int64]$p[4]; d = [int64]$p[5] }
    }
}
function Get-MfPct([double[]]$Sorted, [double]$P) { if ($Sorted.Count -eq 0) { return $null }; $Sorted[[math]::Min($Sorted.Count - 1, [int][math]::Floor($Sorted.Count * $P))] }
foreach ($r in $Run) {
    $dir = (Resolve-Path -LiteralPath $r).Path
    $rows = @(Get-MfTraceRows (Join-Path $dir 'trace/worker.csv'))
    $arm = $rows | Where-Object s -eq 9 | Select-Object -First 1
    $t0 = if ($arm) { $arm.c } else { 0 }; $dt = if ($arm) { $arm.d } else { 16666667 }
    $w = @($rows | Where-Object s -eq 8)
    $ev = @($rows | Where-Object { $s7 = $_; $s7.s -eq 7 -and $s7.c -eq 1 })
    $hp = @($rows | Where-Object s -eq 10)
    $sp = @($rows | Where-Object s -eq 12)
    $cp = @($rows | Where-Object { $_.s -eq 3 -and $_.c -gt 0 })
    $late = @($rows | Where-Object { $_.s -eq 6 -and $_.b -ge 1 } | ForEach-Object { ($_.t - ($t0 + $_.b * $dt)) / 1e6 } | Sort-Object)
    $copy = @($cp | ForEach-Object { $_.c } | Sort-Object); $wait = @($cp | ForEach-Object { $_.d } | Sort-Object)
    $wr = @($w | ForEach-Object { $_.c } | Sort-Object)
    Write-Host ("== {0}: writes={1} write_us med={2} p99={3} max={4}; evictions={5}; probes helper={6} self={7}" -f (Split-Path $dir -Leaf), $w.Count, (Get-MfPct $wr 0.5), (Get-MfPct $wr 0.99), $wr[-1], $ev.Count, $hp.Count, $sp.Count)
    if ($late.Count) { Write-Host ("   slot lateness ms: med={0:N2} p99={1:N2} max={2:N1}; slots > 1 slot late={3}" -f (Get-MfPct $late 0.5), (Get-MfPct $late 0.99), $late[-1], @($late | Where-Object { $_ -gt $dt / 1e6 }).Count) }
    if ($copy.Count) { Write-Host ("   copies={0}: total us med={1} p99={2}; GPU wait (CopyResource+Map) us med={3} p99={4}; memory copy us med={5}" -f $copy.Count, (Get-MfPct $copy 0.5), (Get-MfPct $copy 0.99), (Get-MfPct $wait 0.5), (Get-MfPct $wait 0.99), (Get-MfPct @($cp | ForEach-Object { $_.c - $_.d } | Sort-Object) 0.5)) }
    foreach ($x in ($w | Where-Object { $_.c -gt $StallMs * 1000 })) {
        $start = $x.t - $x.c * 1000; $end = $x.t
        $kind = if ($x.b -le 3) { 'START-UP' } else { 'MID-RUN' }
        $pe = @($ev | Where-Object { $_.t -ge $start -and $_.t -le $end + 50e6 }).Count
        $h0 = $hp | Where-Object { $_.t -le $start } | Select-Object -Last 1
        $h1 = $hp | Where-Object { $_.t -ge $end } | Select-Object -First 1
        $s0 = $sp | Where-Object { $_.t -le $start } | Select-Object -Last 1
        $s1 = $sp | Where-Object { $_.t -ge $end } | Select-Object -First 1
        $line = "   {0} write #{1}: {2:N0} ms (ends at {3:N2} s); evictions in/after: {4}" -f $kind, $x.b, ($x.c / 1000), ($x.t / 1e9), $pe
        if ($h0 -and $h1) {
            $ms = ($h1.t - $h0.t) / 1e6
            $line += ("`n      helper over {0:N0} ms: CPU {1:N0} ms, read {2:N2} MiB, wrote {3:N2} MiB; system idle {4:N1} % of {5} CPUs" -f $ms, (($h1.a - $h0.a) / 1e4), (($h1.b - $h0.b) / 1MB), (($h1.c - $h0.c) / 1MB), (100.0 * ($h1.d - $h0.d) / 1e4 / $ms / [Environment]::ProcessorCount), [Environment]::ProcessorCount)
        }
        if ($s0 -and $s1) {
            $ms = ($s1.t - $s0.t) / 1e6
            $line += ("`n      worker CPU {0:N0} ms; system busy {1:N1} % of {2} CPUs" -f (($s1.a - $s0.a) / 1e4), (100.0 * ($s1.c - $s0.c) / 1e4 / $ms / [Environment]::ProcessorCount), [Environment]::ProcessorCount)
        }
        Write-Host $line
    }
    if ($hp.Count -gt 10) {
        # typical helper behaviour outside stalls: CPU % of one core and read rate
        $a = $hp[0]; $b = $hp[-1]; $ms = ($b.t - $a.t) / 1e6
        Write-Host ("   helper overall: CPU {0:N1} % of one core, read {1:N1} MiB/s, wrote {2:N2} MiB/s" -f (100.0 * ($b.a - $a.a) / 1e4 / $ms), (($b.b - $a.b) / 1MB / ($ms / 1000)), (($b.c - $a.c) / 1MB / ($ms / 1000)))
    }
}
