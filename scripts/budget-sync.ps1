#requires -Version 7.0
<#
.SYNOPSIS
  Reliable budget time accounting layer (D-303) for the ledgers of scripts/budget-ledger.ps1. It never edits or deletes an existing ledger line; it only appends.
.DESCRIPTION
  Actions
    SyncStart  -Task t -Category c -Label l       one-time marker: the start of the accounted window (required before the first Sync; never guessed)
    WaitBegin  -Task t -Category c -Label l       the agent starts waiting for the owner/coordinator: this time is NOT work and is never booked
    WaitEnd    -Task t -Category c -Label l       the wait is over
    WaitAdd    -Task t -Category c -Label l -From <time> -To <time>   a CLOSED wait recorded afterwards (e.g. from transcript timestamps)
    Sync       -Task t -Category c -Label l       books the unbooked wall-clock time since the last sync into ONE entry with explicit from/to and task.
                                                   Union of covered intervals (no double counting), marked waits excluded, corrections never counted as time.
                                                   Idempotent: a second Sync on the same data books 0. More than -MaxUnmarkedSeconds (1800) of unmarked time is
                                                   refused (exit 3, BUDGET-UNCERTAIN): mark it with WaitAdd, or pass -AcceptUnmarked <seconds> equal to what is booked.
    Check      -Task t -Category c -NeedSeconds n -ReserveSeconds r   exit 0 only when n + r seconds still fit (the reserve is for integrity, report and snapshot)
  Exit codes: 0 ok; 2 usage / ledger state uncertain (malformed ledger, task mismatch, missing start marker, unmatched wait markers); 3 uncertain amount or budget stop.
  Every refusal says why; nothing is ever skipped silently.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('SyncStart', 'WaitBegin', 'WaitEnd', 'WaitAdd', 'Sync', 'Check')][string]$Action,
    [Parameter(Mandatory)][string]$Task,
    [Parameter(Mandatory)][string]$Category,
    [string]$Dir = '',
    [string]$Label = '',
    [string]$From = '', [string]$To = '',
    [int]$MaxUnmarkedSeconds = 1800,
    [int]$AcceptUnmarked = -1,
    [int]$NeedSeconds = 0, [int]$ReserveSeconds = 0,
    [string]$Now = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Dir) { throw 'BUDGET-UNCERTAIN: -Dir (the ledger directory) is required: the ledger id is explicit, there is no default task' }
# test-only override of the clock (synthetic ledgers): refused unless MF_BUDGET_TEST=1
if ($Now -and $env:MF_BUDGET_TEST -ne '1') { Write-Host 'REFUSED: -Now is a test-only override'; exit 2 }
. (Join-Path $PSScriptRoot 'mf-budget-time.ps1')
$ledger = Join-Path $Dir 'ledger.jsonl'
$limitsFile = Join-Path $Dir 'limits.json'
function Stop-Mf([int]$Code, [string]$Msg) { Write-Host $Msg; exit $Code }

try {
    if (-not (Test-Path -LiteralPath $limitsFile)) { Stop-Mf 2 "BUDGET-UNCERTAIN: no limits.json in $Dir" }
    $limits = Get-Content -LiteralPath $limitsFile -Raw | ConvertFrom-Json
    if ($Task -ne $limits.task) { Stop-Mf 2 "BUDGET-UNCERTAIN: ledger id mismatch: this ledger is '$($limits.task)', the call says '$Task' (nothing written)" }   # MUT:task
    if ($limits.categories.PSObject.Properties.Name -notcontains $Category) { Stop-Mf 2 "BUDGET-UNCERTAIN: unknown category '$Category'" }
    $nowDt = if ($Now) { [datetime]$Now } else { Get-Date }
    $nowE = ConvertTo-MfEpoch $nowDt
    $entries = if (Test-Path -LiteralPath $ledger) { Read-MfLedgerStrict $ledger } else { @() }

    function Add-MfSyncLine([hashtable]$Fields) {
        $o = [ordered]@{ t = $nowDt.ToString('s'); category = $Category; kind = ''; label = $Label; seconds = 0; exit = 'recorded'; class = 'active'; task = $Task }
        foreach ($k in $Fields.Keys) { $o[$k] = $Fields[$k] }
        [IO.File]::AppendAllText($ledger, (($o | ConvertTo-Json -Compress) + "`r`n"))
    }

    switch ($Action) {
        'SyncStart' {
            if ($null -ne (Get-MfSyncCursor $entries)) { Stop-Mf 2 'BUDGET-UNCERTAIN: the ledger already has a start marker or a sync; it is never re-started' }
            Add-MfSyncLine @{ kind = 'sync-start'; label = "sync-start $Label"; to = $nowDt.ToString('s') }
            Write-Host "BUDGET-SYNC: start marker written for ledger '$Task'"; exit 0
        }
        'WaitBegin' {
            $null = Get-MfWaitIntervals (@($entries) + @([pscustomobject]@{ kind = 'wait-begin'; t = $nowDt.ToString('s') })) $nowE   # validates BEFORE writing (two begins in a row throw)
            Add-MfSyncLine @{ kind = 'wait-begin'; class = 'owner-wait'; label = "wait $Label" }
            Write-Host 'BUDGET-SYNC: wait begins (not work)'; exit 0
        }
        'WaitEnd' {
            $null = Get-MfWaitIntervals (@($entries) + @([pscustomobject]@{ kind = 'wait-end'; t = $nowDt.ToString('s') })) $nowE   # validates BEFORE writing (an end without a begin throws)
            Add-MfSyncLine @{ kind = 'wait-end'; class = 'owner-wait'; label = "wait $Label" }
            Write-Host 'BUDGET-SYNC: wait over'; exit 0
        }
        'WaitAdd' {
            if (-not $From -or -not $To) { Stop-Mf 2 'WaitAdd needs -From and -To' }
            if ([datetime]$To -le [datetime]$From) { Stop-Mf 2 'WaitAdd: -To must be later than -From' }
            Add-MfSyncLine @{ kind = 'wait'; class = 'owner-wait'; label = "wait $Label"; from = ([datetime]$From).ToString('s'); to = ([datetime]$To).ToString('s') }
            Write-Host "BUDGET-SYNC: closed wait recorded ($From .. $To), not work"; exit 0
        }
        'Sync' {
            $u = Get-MfUnbooked $entries $nowE
            $booked = [math]::Round($u.Booked, 1)
            if ($u.Unterminated) { Write-Host 'BUDGET-SYNC: WARNING: a wait is still open (counted as waiting until now)' }
            if ($booked -le 0) { Write-Host "BUDGET-SYNC: nothing to book (wall $([math]::Round($u.Wall,1)) s, covered $([math]::Round($u.Covered,1)) s, waiting $([math]::Round($u.WaitExcluded,1)) s)"; exit 0 }
            if ($booked -gt $MaxUnmarkedSeconds -and $AcceptUnmarked -ne [int][math]::Round($booked)) {   # MUT:guard
                Stop-Mf 3 "BUDGET-UNCERTAIN: $booked s of unmarked wall-clock time since the last sync (limit $MaxUnmarkedSeconds s). Nothing booked. Mark the waits (WaitAdd -From -To) or pass -AcceptUnmarked $([int][math]::Round($booked)) to book it as work."
            }
            Add-MfSyncLine @{ kind = 'diag'; label = "sync-$Label"; seconds = $booked; from = (ConvertFrom-MfEpoch $u.Cursor).ToString('s'); to = $nowDt.ToString('s') }
            Write-Host "BUDGET-SYNC: booked $booked s in $Category (wall $([math]::Round($u.Wall,1)) s, covered $([math]::Round($u.Covered,1)) s, waiting $([math]::Round($u.WaitExcluded,1)) s)"; exit 0
        }
        'Check' {
            $used = [double](($entries | Where-Object { (Get-MfProp $_ 'category') -eq $Category } | Measure-Object seconds -Sum).Sum)
            $limit = [double]$limits.categories.$Category
            $remaining = $limit - $used
            if ($remaining -ge ($NeedSeconds + $ReserveSeconds)) { Write-Host "BUDGET OK: $Category needs $NeedSeconds s + reserve $ReserveSeconds s, remaining $([int]$remaining) s"; exit 0 }
            Stop-Mf 3 "BUDGET STOP: $Category needs $NeedSeconds s + reserve $ReserveSeconds s but only $([int]$remaining) s remain (reserve = integrity, report, snapshot)."
        }
    }
} catch {
    $m = $_.Exception.Message
    if ($m -notlike 'BUDGET-UNCERTAIN*') { $m = "BUDGET-UNCERTAIN: $m" }
    Write-Host $m; exit 2
}
