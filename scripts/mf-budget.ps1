# Budget ledger helper for manual and diagnostic active measurements (Task 008 §20: every active measurement is logged, not estimated).
# Dot-source:  . .\scripts\mf-budget.ps1 ; Invoke-MfTimed -Phase 'task008-p01g-diag' -Item 'L38-device' -Script { ... }
# Writes one CSV row per call to perf-results/task008/budget-ledger-manual.csv (timestamp,phase,item,seconds; invariant culture).

function Add-MfBudgetRow {
    param(
        [Parameter(Mandatory)][string]$Phase,
        [Parameter(Mandatory)][string]$Item,
        [Parameter(Mandatory)][double]$Seconds,
        [string]$LedgerPath = (Join-Path $PSScriptRoot '..\perf-results\task008\budget-ledger-manual.csv')
    )
    $dir = Split-Path -Parent $LedgerPath
    if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }
    if (-not (Test-Path -LiteralPath $LedgerPath)) { Set-Content -LiteralPath $LedgerPath -Value 'timestamp,phase,item,seconds' }
    $inv = [System.Globalization.CultureInfo]::InvariantCulture
    $row = '{0},{1},{2},{3}' -f (Get-Date).ToString('s', $inv), $Phase, $Item, $Seconds.ToString('0.0', $inv)
    Add-Content -LiteralPath $LedgerPath -Value $row
}

function Invoke-MfTimed {
    param(
        [Parameter(Mandatory)][string]$Phase,
        [Parameter(Mandatory)][string]$Item,
        [Parameter(Mandatory)][scriptblock]$Script
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    try { & $Script } finally {
        $sw.Stop()
        Add-MfBudgetRow -Phase $Phase -Item $Item -Seconds $sw.Elapsed.TotalSeconds
    }
}
