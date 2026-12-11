#requires -Version 7.0
<#
.SYNOPSIS
  L-241 (Task 031): timing of the negative-test run scripts/test-gates.ps1 - per-case seconds, the most expensive cases, an ESTIMATE of the total
  from the last COMPLETE run and the time reserve against the known per-command limit, printed before the run starts.

.DESCRIPTION
  Dot-sourced by scripts/test-gates.ps1 (and by its own self-test cases GT-1..GT-8). Purely informational: nothing here changes a case, its order,
  its expectation, the result table or the exit code of test-gates. The estimate is NOT a guarantee of the run time.

  History: perf-results/gate-timing-history.jsonl (outside Git), one JSON line per COMPLETE run (every case executed and the report written);
  "complete" means the run reached its report - a case whose own result is NOT RUN (a missing tool, as defined by that case) still took real time.
  a run stopped by a time limit or an error never writes a line, so the estimate always comes from a complete run. The file is bounded:
  only the newest $MfGateTimingKeep lines are kept. A line may be a bootstrap record (bootstrap = true, per-case times unknown) taken from a
  budget ledger; it carries its source.

  Time limit: the effective per-command limit of the guarded run is exported by scripts/resource-guard.ps1 as MF_GUARD_TIMEOUT_S (0 = none).
#>

$MfGateTimingKeep = 50

function Read-MfGateTimingHistory([string]$Path) {
    if (-not $Path -or -not (Test-Path -LiteralPath $Path)) { return @() }
    $out = [System.Collections.Generic.List[object]]::new()
    foreach ($line in Get-Content -LiteralPath $Path) {
        if (-not $line.Trim()) { continue }
        # a damaged line (not JSON, or a field of the wrong type) is skipped, never trusted - and never throws into the gate run
        try {
            $o = $line | ConvertFrom-Json
            $ok = ($o.complete -eq $true) -and ([double]$o.total_seconds -gt 0) -and ([int]$o.cases -gt 0)
        } catch { continue }
        if ($ok) { $out.Add($o) }
    }
    return $out.ToArray()
}

function Get-MfGateTopCases([object[]]$Cases, [int]$N = 10) {
    @($Cases | Where-Object { $null -ne $_.seconds } | Sort-Object -Property @{ Expression = { [double]$_.seconds }; Descending = $true }, @{ Expression = 'id' } | Select-Object -First $N)
}

# Estimate from the newest complete run; $null when there is none.
function Get-MfGateEstimate([object[]]$History) {
    if (-not $History -or $History.Count -eq 0) { return $null }
    $last = $History[-1]
    [pscustomobject]@{
        total_seconds = [math]::Round([double]$last.total_seconds, 0)
        cases         = [int]$last.cases
        finished      = [string]$last.finished
        bootstrap     = [bool]($last.bootstrap -eq $true)
        source        = [string]$last.source
        top           = @(if ($last.per_case) { Get-MfGateTopCases @($last.per_case) 5 } else { @() })
    }
}

# Reserve = limit - estimate. Returns an object with a verdict word for the banner: OK / TIGHT (reserve < 15 % of the estimate) / OVER / UNKNOWN.
function Get-MfGateReserve($Estimate, [double]$LimitSeconds) {
    if ($null -eq $Estimate) { return [pscustomobject]@{ verdict = 'UNKNOWN'; reserve_seconds = $null; reason = 'no complete timed run recorded yet' } }
    if ($LimitSeconds -le 0) { return [pscustomobject]@{ verdict = 'UNKNOWN'; reserve_seconds = $null; reason = 'no per-command time limit known (MF_GUARD_TIMEOUT_S not set)' } }
    $res = [math]::Round($LimitSeconds - [double]$Estimate.total_seconds, 0)
    $v = if ($res -lt 0) { 'OVER' } elseif ($res -lt 0.15 * [double]$Estimate.total_seconds) { 'TIGHT' } else { 'OK' }
    [pscustomobject]@{ verdict = $v; reserve_seconds = $res; reason = '' }
}

function Format-MfGateBanner($Estimate, $Reserve, [double]$LimitSeconds) {
    $lines = [System.Collections.Generic.List[string]]::new()
    if ($null -eq $Estimate) { $lines.Add('GATE-TIMING: no estimate (no complete timed run recorded yet in perf-results/gate-timing-history.jsonl)') }
    else {
        $kind = if ($Estimate.bootstrap) { "bootstrap record: $($Estimate.source)" } else { 'measured by test-gates' }
        $lines.Add(("GATE-TIMING: estimate ~{0} s from the last complete run ({1}, {2} cases; {3}); an estimate, not a guarantee" -f $Estimate.total_seconds, $Estimate.finished, $Estimate.cases, $kind))
        if ($Estimate.top.Count -gt 0) { $lines.Add('GATE-TIMING: most expensive cases last time: ' + (($Estimate.top | ForEach-Object { '{0} {1} s' -f $_.id, $_.seconds }) -join ', ')) }
    }
    if ($LimitSeconds -gt 0) {
        if ($null -ne $Reserve.reserve_seconds) { $lines.Add(("GATE-TIMING: time limit {0} s -> reserve ~{1} s [{2}]" -f $LimitSeconds, $Reserve.reserve_seconds, $Reserve.verdict)) }
        else { $lines.Add(("GATE-TIMING: time limit {0} s; reserve unknown ({1})" -f $LimitSeconds, $Reserve.reason)) }
    } else { $lines.Add('GATE-TIMING: no per-command time limit known (not run under resource-guard -TimeoutSec)') }
    return $lines.ToArray()
}

# Appends one record for a COMPLETE run and keeps only the newest $MfGateTimingKeep lines (bounded file).
function Add-MfGateTimingRecord([string]$Path, [object[]]$Cases, [double]$TotalSeconds, [int]$CommitDelta, [double]$LimitSeconds) {
    $rec = [ordered]@{
        finished = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); complete = $true; bootstrap = $false; source = 'scripts/test-gates.ps1'
        total_seconds = [math]::Round($TotalSeconds, 1); cases = $Cases.Count; commit_delta = $CommitDelta; limit_seconds = $LimitSeconds
        not_as_expected = @($Cases | Where-Object { $_.result -ne 'PASS' }).Count
        per_case = @($Cases | ForEach-Object { [ordered]@{ id = [string]$_.id; seconds = $_.seconds } })
    }
    $line = $rec | ConvertTo-Json -Depth 4 -Compress
    $dir = Split-Path -Parent $Path
    if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
    $old = @(if (Test-Path -LiteralPath $Path) { Get-Content -LiteralPath $Path | Where-Object { $_.Trim() } } else { @() })
    $all = @($old) + @($line)
    if ($all.Count -gt $MfGateTimingKeep) { $all = $all[($all.Count - $MfGateTimingKeep)..($all.Count - 1)] }
    Set-Content -LiteralPath $Path -Value $all -Encoding utf8
}
