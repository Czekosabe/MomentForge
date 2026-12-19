# mf-budget-time.ps1 - interval-based budget time accounting (D-303). Dot-sourced by budget-sync.ps1 and by test-budget-sync.ps1.
#
# Why (incidents of Tasks 041/042): the wall-clock helper booked time as "wall seconds minus the SUM of the seconds of the entries added since the last sync".
# That broke in four ways: (1) waiting for the owner/coordinator was booked as work; (2) overlapping entries were subtracted twice or not at all; (3) NEGATIVE
# correction lines (-7383.4 s) were treated as "already booked time" and ADDED to the new entry (7477 s instead of ~94 s); (4) nothing stopped a long idle gap
# from being booked silently. This library computes the unbooked time from INTERVALS instead: the window since the last sync, minus the UNION of the intervals
# already covered by ledger entries (runs, adds, earlier syncs; never corrections), minus the marked owner-wait intervals. Re-running it on the same data
# adds nothing (idempotent), and any state it cannot judge is reported as BUDGET-UNCERTAIN, never guessed.
#
# Ledger entry fields used (the existing budget-ledger.ps1 format, extended): t (end, local 's'), category, kind, label, seconds, exit, class, and optionally
# task (ledger id), from/to (explicit interval). Kinds with no time of their own: correction, wait-begin, wait-end, sync-start.
# Local time is used throughout (as the existing ledger does); a daylight-saving change inside a window is not handled (documented limitation).

function Get-MfProp($Obj, [string]$Name, $Default = $null) {
    if ($Obj.PSObject.Properties.Name -contains $Name) { return $Obj.$Name }
    return $Default
}

function ConvertTo-MfEpoch([datetime]$When) {
    return ([datetimeoffset]$When).ToUnixTimeMilliseconds() / 1000.0
}

function ConvertFrom-MfEpoch([double]$Epoch) {
    return [datetimeoffset]::FromUnixTimeMilliseconds([long][math]::Round($Epoch * 1000.0)).LocalDateTime
}

# Strict read: a ledger line that is not valid JSON makes the whole state uncertain (it is never skipped silently).
function Read-MfLedgerStrict([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { throw "BUDGET-UNCERTAIN: ledger not found: $Path" }
    $out = [System.Collections.Generic.List[object]]::new()
    $n = 0
    foreach ($line in [IO.File]::ReadAllLines($Path)) {
        $n++
        if (-not $line.Trim()) { continue }
        try { $out.Add(($line | ConvertFrom-Json -ErrorAction Stop)) }
        catch { throw "BUDGET-UNCERTAIN: ledger line $n is not valid JSON ($($_.Exception.Message))" }   # MUT:strict
    }
    return , $out.ToArray()
}

# The interval [start, end] (epoch seconds) of the time an entry spent, or $null for entries that spend none of their own.
function Get-MfEntryInterval($Entry) {
    $k = [string](Get-MfProp $Entry 'kind' '')
    if ($k -in 'correction', 'wait-begin', 'wait-end', 'wait', 'sync-start') { return $null }
    $sec = [double](Get-MfProp $Entry 'seconds' 0)
    if ($sec -le 0) { return $null }
    $from = Get-MfProp $Entry 'from'; $to = Get-MfProp $Entry 'to'
    if ($from -and $to) { return , @((ConvertTo-MfEpoch ([datetime]$from)), (ConvertTo-MfEpoch ([datetime]$to))) }
    $end = ConvertTo-MfEpoch ([datetime](Get-MfProp $Entry 't'))
    return , @(($end - $sec), $end)
}

# Marked owner-wait intervals: begin/end pairs and closed 'wait' entries. An unterminated begin runs until $Now and is reported.
function Get-MfWaitIntervals($Entries, [double]$Now) {
    $res = [System.Collections.Generic.List[double[]]]::new()
    $open = $null; $unterminated = $false
    foreach ($e in $Entries) {
        $k = [string](Get-MfProp $e 'kind' '')
        if ($k -eq 'wait') {
            $res.Add([double[]]@((ConvertTo-MfEpoch ([datetime]$e.from)), (ConvertTo-MfEpoch ([datetime]$e.to))))
        } elseif ($k -eq 'wait-begin') {
            if ($null -ne $open) { throw 'BUDGET-UNCERTAIN: two wait-begin entries without a wait-end between them' }
            $open = ConvertTo-MfEpoch ([datetime]$e.t)
        } elseif ($k -eq 'wait-end') {
            if ($null -eq $open) { throw 'BUDGET-UNCERTAIN: wait-end without a wait-begin' }
            $res.Add([double[]]@($open, (ConvertTo-MfEpoch ([datetime]$e.t)))); $open = $null
        }
    }
    if ($null -ne $open) { $res.Add([double[]]@($open, $Now)); $unterminated = $true }
    return [pscustomobject]@{ Intervals = $res; Unterminated = $unterminated }
}

function Merge-MfIntervals($List) {
    # a typed list sorted in place: no @() / pipeline, which would unroll a single [start,end] pair into two numbers
    $sorted = [System.Collections.Generic.List[double[]]]::new([System.Collections.Generic.IEnumerable[double[]]]$List)
    $sorted.Sort([Comparison[double[]]]{ param($x, $y) $x[0].CompareTo($y[0]) })
    $m = [System.Collections.Generic.List[double[]]]::new()
    foreach ($i in $sorted) {
        if ($m.Count -gt 0 -and $i[0] -le $m[$m.Count - 1][1]) {
            if ($i[1] -gt $m[$m.Count - 1][1]) { $m[$m.Count - 1][1] = $i[1] }
        } else { $m.Add([double[]]@($i[0], $i[1])) }
    }
    return , $m   # the comma keeps the list a list (a bare return would unroll it into the pipeline)
}

# Seconds of the window [From, To] covered by the (already merged) intervals.
function Get-MfOverlapSeconds($Merged, [double]$From, [double]$To) {
    $sum = 0.0
    foreach ($i in $Merged) {
        $s = [math]::Max($i[0], $From); $e = [math]::Min($i[1], $To)
        if ($e -gt $s) { $sum += ($e - $s) }
    }
    return $sum
}

# The window start: the latest 'to' of a sync/sync-start entry (explicit state in the ledger, never a silent default).
function Get-MfSyncCursor($Entries) {
    $best = $null
    foreach ($e in $Entries) {
        $label = [string](Get-MfProp $e 'label' ''); $k = [string](Get-MfProp $e 'kind' '')
        if ($k -eq 'sync-start' -or $label -like 'sync*') {
            $to = Get-MfProp $e 'to'
            $at = if ($to) { ConvertTo-MfEpoch ([datetime]$to) } else { ConvertTo-MfEpoch ([datetime](Get-MfProp $e 't')) }
            if ($null -eq $best -or $at -gt $best) { $best = $at }
        }
    }
    return $best
}

# The unbooked time of the window since the last sync. Pure function of (entries, now).
function Get-MfUnbooked($Entries, [double]$Now) {
    $cursor = Get-MfSyncCursor $Entries
    if ($null -eq $cursor) { throw 'BUDGET-UNCERTAIN: the ledger has no sync-start / sync entry: the start of the accounted window is unknown (run -Action SyncStart)' }
    $raw = [System.Collections.Generic.List[double[]]]::new()
    foreach ($e in $Entries) { $iv = Get-MfEntryInterval $e; if ($null -ne $iv) { $raw.Add([double[]]$iv) } }
    $w = Get-MfWaitIntervals $Entries $Now
    $wall = [math]::Max(0.0, $Now - $cursor)
    # booked = the window minus the UNION of (seconds already covered by entries) and (marked waits): neither is subtracted twice, corrections are not in it
    $withWaits = [System.Collections.Generic.List[double[]]]::new([System.Collections.Generic.IEnumerable[double[]]]$raw); $withWaits.AddRange([System.Collections.Generic.IEnumerable[double[]]]$w.Intervals)   # MUT:wait
    $union = Merge-MfIntervals $withWaits   # MUT:merge
    $accounted = Get-MfOverlapSeconds $union $cursor $Now
    $covered = Get-MfOverlapSeconds (Merge-MfIntervals $raw) $cursor $Now
    $booked = $wall - $accounted   # MUT:covered
    return [pscustomobject]@{ Cursor = $cursor; Now = $Now; Wall = $wall; Covered = $covered; WaitExcluded = ($accounted - $covered); Booked = [math]::Max(0.0, $booked); Unterminated = $w.Unterminated }
}
