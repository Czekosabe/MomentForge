#requires -Version 7.0
<#
.SYNOPSIS
  Offline replay of RECORDED delivery streams (Task 028): takes the `Offered` events of a worker trace (picture number, capture stamp) and runs them through
  (a) the slot policy of Task 027 ("the newest picture of a slot wins") and (b) the smoothing queue of Task 028, on the slot grid the recorder really used.
  Purpose: (1) VALIDATE the replay - the old policy must reproduce the loss that was actually measured in that run; (2) show what the new policy does with
  exactly the same arrivals (also arrival streams from a display state that cannot be reproduced on demand). A development tool, not a gate.
.EXAMPLE
  pwsh -File scripts/replay-task028-slots.ps1 -Run perf-results/task028/diag/base-d3d-1080p60/d3d60-1
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string[]]$Run, [int]$MaxPending = 3, [int]$ReadyLimit = 2, [int]$LookaheadMs = 3)
$ErrorActionPreference = 'Stop'

foreach ($r in $Run) {
    $dir = (Resolve-Path -LiteralPath $r).Path
    $lines = Get-Content -LiteralPath (Join-Path $dir 'trace/worker.csv')
    $ev = $lines | Select-Object -Skip 1 | ForEach-Object { $p = $_.Split(','); [pscustomobject]@{ s = [int]$p[1]; a = [int64]$p[2]; b = [int64]$p[3]; c = [int64]$p[4]; d = [int64]$p[5] } }
    $armed = $ev | Where-Object s -eq 9 | Select-Object -First 1
    $t0 = $armed.c; $dt = $armed.d
    $offers = @($ev | Where-Object { $_.s -eq 4 -and $_.d -ge 0 } | ForEach-Object { [pscustomobject]@{ id = $_.a; at = $_.d } })
    $rep = Get-Content -LiteralPath (Join-Path $dir 'report.json') -Raw | ConvertFrom-Json
    $slots = [int]$rep.worker.frames_planned
    $uniq = ($offers | Select-Object -ExpandProperty id -Unique).Count
    # ---- old policy: slot k takes the NEWEST offer stamped in [t0+(k-1)dt, t0+k dt)
    $oldChosen = New-Object System.Collections.Generic.HashSet[int64]; $oldRepeats = 0
    $i = 0
    for ($k = 1; $k -lt $slots; $k++) {
        $deadline = $t0 + $k * $dt; $best = $null
        while ($i -lt $offers.Count -and $offers[$i].at -lt $deadline) { $best = $offers[$i]; $i++ }
        if ($best) { [void]$oldChosen.Add($best.id) } else { $oldRepeats++ }
    }
    # ---- new policy: smoothing queue
    $q = New-Object System.Collections.Generic.List[object]; $newChosen = New-Object System.Collections.Generic.HashSet[int64]; $newRepeats = 0; $thinned = 0; $merged = 0
    $i = 0
    for ($k = 1; $k -lt $slots; $k++) {
        $deadline = $t0 + $k * $dt
        # offers received up to the end of this slot (the recorder offers everything the source holds before it closes the slot)
        while ($i -lt $offers.Count -and $offers[$i].at -lt $deadline + $LookaheadMs * 1000000) {
            $o = $offers[$i]; $i++
            if ($q.Count -gt 0 -and $q[$q.Count - 1].id -eq $o.id) { $merged++; continue }
            if ($q.Count -ge $MaxPending) { $q.RemoveAt(0); $thinned++ }
            $q.Add($o)
        }
        $ready = 0; foreach ($e in $q) { if ($e.at -lt $deadline) { $ready++ } else { break } }
        while ($ready -gt $ReadyLimit) { $q.RemoveAt(0); $thinned++; $ready-- }
        if ($ready -gt 0) { [void]$newChosen.Add($q[0].id); $q.RemoveAt(0) } else { $newRepeats++ }
    }
    $lostOld = $uniq - $oldChosen.Count; $lostNew = $uniq - $newChosen.Count
    [pscustomobject]@{
        run = Split-Path $dir -Leaf; slots = $slots; unique_pictures_delivered = $uniq
        measured_lost_in_slot = [int]($rep.trace.fates.superseded_in_slot); replay_old_lost = $lostOld; replay_old_repeats = $oldRepeats
        replay_new_lost = $lostNew; replay_new_repeats = $newRepeats; replay_new_thinned = $thinned; replay_new_merged = $merged
    }
}
