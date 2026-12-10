#requires -Version 7.0
<#
.SYNOPSIS
  Development tool (Task 028 round 2, attribution of the CAP-28-D 720p60 GDI result of cap-g4): three variants of the SAME scenario (GDI window 720p60, 30 s) in a rotating
  order (Latin square), every run in new processes, all results kept: O = old recorder (-BinOld), N = new recorder with trace and probe (-BinNew), Q = new recorder
  WITHOUT trace (no trace, no probe thread). The comparison metric that exists in all three variants is the worker's own count of repeated outputs (a missing
  window picture is a repeat on a CFR timeline). Not a gate; never replaces an official result.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinOld, [Parameter(Mandatory)][string]$BinNew, [Parameter(Mandatory)][string]$Out, [int]$Rounds = 3, [int]$Seconds = 30, [int]$Kbps = 12000)
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Out) { throw "refusing to reuse $Out" }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$diag = Join-Path $PSScriptRoot 'diag-task028-capture.ps1'
$orders = @(@('O', 'N', 'Q'), @('N', 'Q', 'O'), @('Q', 'O', 'N'))
$rows = New-Object System.Collections.Generic.List[object]
foreach ($i in 1..$Rounds) {
    foreach ($v in $orders[($i - 1) % 3]) {
        $bin = if ($v -eq 'O') { $BinOld } else { $BinNew }
        $o = Join-Path $Out "$v-$i"
        if ($v -eq 'Q') { & $diag -BinDir $bin -Out $o -Series r2-gdi-720p60 -Runs 1 -Seconds $Seconds -Kbps $Kbps -NoTrace | Out-Null }
        else { & $diag -BinDir $bin -Out $o -Series r2-gdi-720p60 -Runs 1 -Seconds $Seconds -Kbps $Kbps | Out-Null }
        $s = (Get-Content (Join-Path $o 'summary.json') -Raw | ConvertFrom-Json)
        $rep = Get-Content (Join-Path $o 'g720-1/report.json') -Raw | ConvertFrom-Json
        $w = $rep.worker
        $rows.Add([pscustomobject]@{ variant = $v; round = $i; frames = $w.frames_written; repeats = $w.frames_duplicated; repeat_pct = [math]::Round(100.0 * $w.frames_duplicated / [math]::Max(1, $w.frames_written), 2); superseded = $w.frames_superseded; dropped_q = $w.frames_dropped_in_queue; src_drop = $w.feed_dropped_at_source; arm_ms = $w.arm_ms; e2e_pct = $s.e2e_pct })
        Write-Host ("{0}-{1}: repeats {2} ({3} %) superseded {4} arm {5} ms e2e {6}" -f $v, $i, $w.frames_duplicated, ($rows[-1].repeat_pct), $w.frames_superseded, $w.arm_ms, $s.e2e_pct)
    }
}
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Out 'abc.json') -Encoding utf8
