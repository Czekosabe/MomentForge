#requires -Version 7.0
<#
.SYNOPSIS
  Development experiment of Task 028 round 3 (L-221): how much does a 720p60 GDI recording differ between two consecutive runs of the SAME recorder version?
  The official criterion compares the new recorder with the baseline recorder in pairs and allows +1.0 percentage point of end-to-end loss; if two consecutive
  runs of ONE version already differ by more than that, the criterion cannot tell a code change from the variation of the source and the environment.

.DESCRIPTION
  Pre-registered design (written before the first run; nothing is repeated until a result looks good):
    12 runs of 720p60, GDI test window, 30 s each, new processes every run, trace on and no external sampler (the 'off' policy of the official runs).
    Order of the six same-version pairs: B B | A A | A A | B B | B B | A A   (A = baseline recorder with the Task 027 slot policy, B = the candidate).
    Per run, reported separately: source -> capture callback (pictures the window painted that never arrived), capture callback -> file (loss after delivery),
    source -> file (end to end), repeats, arming time (a proxy of the machine state: slow encoder start = busy machine).
    Per pair: |difference| of the end-to-end loss in percentage points. Reading rule registered in advance: when at least two of the six same-version pairs differ by
    more than 1.0 pp, the run-to-run variation of the source/environment alone exceeds the limit of the paired criterion.
  Only our own test window is captured. Output folder is new for every call.
.EXAMPLE
  pwsh -File scripts/diag-task028-l221.ps1 -BinA perf-results/task028/bin-base3 -BinB perf-results/task028/bin-r3b -Out perf-results/task028/diag/r3-l221
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinA,
    [Parameter(Mandatory)][string]$BinB,
    [Parameter(Mandatory)][string]$Out,
    [int]$Seconds = 30,
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
if (Test-Path -LiteralPath $Out) { throw "refusing to reuse $Out" }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path -LiteralPath $Out).Path
$plan = @('B', 'A', 'A', 'B', 'B', 'A')
$rows = New-Object System.Collections.Generic.List[object]
$k = 0
foreach ($side in $plan) {
    $k++
    $bin = if ($side -eq 'A') { $BinA } else { $BinB }
    $o = Join-Path $Out ("pair$k-$side")
    & pwsh -NoProfile -File (Join-Path $Repo 'scripts/diag-task028-capture.ps1') -BinDir $bin -Out $o -Series 'r3-gdi-720p60' -Runs 2 -Seconds $Seconds -Kbps 12000 | Out-Null
    $s = Get-Content -LiteralPath (Join-Path $o 'summary.json') -Raw | ConvertFrom-Json
    $i = 0
    foreach ($r in @($s)) {
        $i++
        $rep = Get-Content -LiteralPath (Join-Path $o "$($r.label)/report.json") -Raw | ConvertFrom-Json
        $t = $rep.trace
        $painted = [double]$t.stages.painted
        $never = [double]$t.fates.never_arrived
        $rows.Add([pscustomobject]@{
                pair = $k; side = $side; run = $i; label = $r.label
                painted = $painted; never_arrived = $never
                source_to_callback_loss_pct = $(if ($painted -gt 0) { [math]::Round(100 * $never / $painted, 2) } else { $null })
                after_delivery_pct = $t.loss.after_delivery_pct; end_to_end_pct = $t.loss.end_to_end_pct; repeat_pct = $t.loss.repeat_pct
                arm_ms = $rep.worker.arm_ms; stalls = $t.encoder_input.stalls.count; exit = $r.exit
            })
    }
}
$rows | Format-Table -AutoSize | Out-String -Width 220 | Write-Host
$pairs = foreach ($g in ($rows | Group-Object pair)) {
    $a = @($g.Group)
    [pscustomobject]@{ pair = $g.Name; side = $a[0].side; e2e_run1 = $a[0].end_to_end_pct; e2e_run2 = $a[1].end_to_end_pct; abs_delta_pp = [math]::Round([math]::Abs([double]$a[1].end_to_end_pct - [double]$a[0].end_to_end_pct), 2); src_loss_delta_pp = [math]::Round([math]::Abs([double]$a[1].source_to_callback_loss_pct - [double]$a[0].source_to_callback_loss_pct), 2); arm_ms_1 = $a[0].arm_ms; arm_ms_2 = $a[1].arm_ms }
}
$pairs | Format-Table -AutoSize | Out-String -Width 220 | Write-Host
$over = @($pairs | Where-Object { $_.abs_delta_pp -gt 1.0 }).Count
Write-Host ("same-version pairs with |delta end-to-end| > 1.0 pp: {0} of {1} (reading rule: >= 2 means the source/environment alone exceeds the limit of the paired criterion)" -f $over, @($pairs).Count)
[pscustomobject]@{ rows = $rows; pairs = $pairs; over_limit = $over } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $Out 'l221-summary.json') -Encoding utf8
