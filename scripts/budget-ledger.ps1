#requires -Version 7.0
<#
.SYNOPSIS
  BUDGET-R01 (Task 016): one shared ledger of the time spent on EXPENSIVE operations, and a runner that refuses to start (or stops its own child)
  when the approved budget would be exceeded. Nothing is moved between categories by this script; exceeding a limit needs the owner's consent.

.DESCRIPTION
  Limits (approved by the owner for Task 016; written once by -Action Init, never overwritten):
    functional pool (40 min):  safety 300 s | formats 1500 s | ui 600 s      (measurements, development attempts, repeats, manual diagnostics)
    build pool (35 min):       build+gates 2100 s                              (compilations, quality gates, test runs)
    one scenario/command: at most 1200 s.
  The ledger counts EVERYTHING that is run through -Action Run or recorded with -Action Add: kind = dev | official | rerun | diag | compile | gate.
  Development attempts and repeats are NOT free: they use the same category as the official run they prepare.

  -Action Init                                   create the limits file (refuses when it exists)
  -Action Status                                 table: used / limit / remaining per category and pool; exit 0
  -Action Check -Category c -NeedSeconds n       exit 0 when n seconds still fit in the category AND its pool; otherwise exit 3 (ask the owner first)
  -Action Run   -Category c -Kind k -Label l -FilePath exe -ArgumentList ...
                                                 checks the remaining budget, starts the command through scripts/resource-guard.ps1 with a hard time limit
                                                 = min(remaining, 1200 s), records the real wall-clock seconds and exit code. Exit: the child's code, 3 =
                                                 budget exhausted before the start, 16 = child stopped at the time limit.
  -Action Add   -Category c -Kind k -Label l -Seconds n   record time spent outside the runner (e.g. a manual step); counted like any other entry
.EXAMPLE
  pwsh -File scripts/budget-ledger.ps1 -Action Run -Category build -Kind compile -Label release-build -FilePath C:\path\cargo.exe -ArgumentList 'build --release -p editor'
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Init', 'Status', 'Check', 'Run', 'Add')][string]$Action,
    [ValidatePattern('^[a-z][a-z0-9_-]{1,30}$')][string]$Category = 'build',
    [ValidateSet('dev', 'official', 'rerun', 'diag', 'compile', 'gate')][string]$Kind = 'dev',
    [string]$Label = '',
    [int]$NeedSeconds = 0,
    [int]$Seconds = 0,
    [string]$FilePath = '',
    [string[]]$ArgumentList = @(),
    [string]$WorkingDirectory = '',
    [string]$Dir = '',
    [ValidateSet('Heavy', 'Light')][string]$Class = 'Heavy',
    # Task 017: the category set comes from limits.json (pool_of); -Layout task017 selects the Task 017 categories when initialising
    [ValidateSet('task016', 'task017')][string]$Layout = 'task016',
    # Task 017-S (L-112): what the recorded time was: active work of the command, waiting for a helper, waiting for the owner's answer, a hung/stalled command, or an estimate.
    # Every second still counts against the category (hung time does not disappear from the ledger); the class only explains it.
    [ValidateSet('active', 'helper-wait', 'owner-wait', 'hung', 'estimated')][string]$TimeClass = 'active'
)
$ErrorActionPreference = 'Stop'
$ArgumentList = @($ArgumentList | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$root = Split-Path -Parent $PSScriptRoot
if (-not $Dir) { $Dir = Join-Path $root 'perf-results/task016/budget' }
$ledger = Join-Path $Dir 'ledger.jsonl'
$limitsFile = Join-Path $Dir 'limits.json'

function Get-MfBudgetLimits {
    if (-not (Test-Path -LiteralPath $limitsFile)) { throw "no limits file ($limitsFile): run -Action Init first" }
    Get-Content -LiteralPath $limitsFile -Raw | ConvertFrom-Json
}
function Get-MfBudgetPoolOf($lim) {
    if ($lim.PSObject.Properties.Name -contains 'pool_of') { $h = @{}; foreach ($p in $lim.pool_of.PSObject.Properties) { $h[$p.Name] = [string]$p.Value }; return $h }
    @{ safety = 'functional'; formats = 'functional'; ui = 'functional'; build = 'build' }
}
function Get-MfBudgetEntries {
    if (-not (Test-Path -LiteralPath $ledger)) { return @() }
    @(Get-Content -LiteralPath $ledger | Where-Object { $_.Trim() } | ForEach-Object { $_ | ConvertFrom-Json })
}
function Get-MfBudgetUse {
    param([string]$Cat)
    $lim = Get-MfBudgetLimits
    $poolOf = Get-MfBudgetPoolOf $lim
    if (-not $poolOf.ContainsKey($Cat)) { throw "unknown category '$Cat' (known: $(($poolOf.Keys | Sort-Object) -join ', '))" }
    $entries = Get-MfBudgetEntries
    $used = [double](($entries | Where-Object { $_.category -eq $Cat } | Measure-Object seconds -Sum).Sum)
    $poolUsed = [double](($entries | Where-Object { $poolOf[$_.category] -eq $poolOf[$Cat] } | Measure-Object seconds -Sum).Sum)
    $catLimit = [double]$lim.categories.$Cat
    $poolLimit = [double]$lim.pools.($poolOf[$Cat])
    [pscustomobject]@{ Category = $Cat; Used = $used; Limit = $catLimit; PoolUsed = $poolUsed; PoolLimit = $poolLimit
        Remaining = [math]::Max(0, [math]::Min($catLimit - $used, $poolLimit - $poolUsed)); PerCommand = [double]$lim.per_command_seconds }
}
function Add-MfBudgetEntry {
    param([string]$Cat, [string]$K, [string]$Lbl, [double]$Sec, $Exit)
    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    $o = [ordered]@{ t = (Get-Date).ToString('s'); category = $Cat; kind = $K; label = $Lbl; seconds = [math]::Round($Sec, 1); exit = $Exit; class = $TimeClass }
    Add-Content -LiteralPath $ledger -Value ($o | ConvertTo-Json -Compress)
}

switch ($Action) {
    'Init' {
        if (Test-Path -LiteralPath $limitsFile) { Write-Host "BUDGET: limits already exist ($limitsFile); never overwritten"; exit 2 }
        New-Item -ItemType Directory -Force -Path $Dir | Out-Null
        if ($Layout -eq 'task017') {
            # 5 min safety/sync/regressions, 10 min library views, 15 min timeline/thumbnails/audio, 10 min UI flow and resources; 35 min builds and gates (owner consent, Task 017)
            $lim = [ordered]@{ task = 'task017'; approved = 'owner, Task 017 consent dialog (40+35 min)'; per_command_seconds = 1200
                categories = [ordered]@{ safety = 300; views = 600; timeline = 900; ui = 600; build = 2100 }
                pool_of = [ordered]@{ safety = 'functional'; views = 'functional'; timeline = 'functional'; ui = 'functional'; build = 'build' }
                pools = [ordered]@{ functional = 2400; build = 2100 } }
        } else {
        $lim = [ordered]@{ task = 'task016'; approved = 'owner, Task 016 consent dialog'; per_command_seconds = 1200
            categories = [ordered]@{ safety = 300; formats = 1500; ui = 600; build = 2100 }
            pools = [ordered]@{ functional = 2400; build = 2100 } }
        }
        $lim | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $limitsFile -Encoding utf8
        Write-Host "BUDGET: limits written to $limitsFile"; exit 0
    }
    'Status' {
        Write-Host ('{0,-10} {1,8} {2,8} {3,10}' -f 'category', 'used s', 'limit s', 'remaining')
        foreach ($c in @((Get-MfBudgetLimits).categories.PSObject.Properties.Name)) { $u = Get-MfBudgetUse $c; Write-Host ('{0,-10} {1,8:N0} {2,8:N0} {3,10:N0}' -f $c, $u.Used, $u.Limit, $u.Remaining) }
        $e = Get-MfBudgetEntries
        $f = [double](($e | Where-Object { $_.category -ne 'build' } | Measure-Object seconds -Sum).Sum)
        $b = [double](($e | Where-Object { $_.category -eq 'build' } | Measure-Object seconds -Sum).Sum)
        Write-Host ("pools: functional {0:N0}/{1:N0} s, build+gates {2:N0}/{3:N0} s; entries: {4}" -f $f, (Get-MfBudgetLimits).pools.functional, $b, (Get-MfBudgetLimits).pools.build, @($e).Count)
        # by class of time (entries before Task 017-S have no class: they are active work unless declared below)
        $byClass = $e | Group-Object { if ($_.PSObject.Properties.Name -contains 'class' -and $_.class) { $_.class } else { 'active' } }
        Write-Host ('time by class: ' + (($byClass | ForEach-Object { '{0} {1:N0} s' -f $_.Name, ($_.Group | Measure-Object seconds -Sum).Sum }) -join ' | '))
        # declared explanations of entries that were recorded as plain active time (time-classes.json next to the ledger; never changes a sum)
        $declared = Join-Path $Dir 'time-classes.json'
        if (Test-Path -LiteralPath $declared) {
            foreach ($d in @(Get-Content -LiteralPath $declared -Raw | ConvertFrom-Json)) { Write-Host ("declared: {0} {1:N0} s = {2} ({3})" -f $d.label, $d.seconds, $d.class, $d.note) }
        }
        exit 0
    }
    'Check' {
        $u = Get-MfBudgetUse $Category
        if ($u.Remaining -ge $NeedSeconds -and $u.Remaining -gt 0) { Write-Host "BUDGET OK: $Category needs $NeedSeconds s, remaining $([int]$u.Remaining) s"; exit 0 }
        Write-Host "BUDGET STOP: $Category needs $NeedSeconds s but only $([int]$u.Remaining) s remain. Ask the owner before starting; nothing is moved between categories."
        exit 3
    }
    'Add' {
        if (-not $Label -or $Seconds -le 0) { Write-Host 'ERROR: -Label and -Seconds (> 0) are required'; exit 2 }
        Add-MfBudgetEntry $Category $Kind $Label $Seconds 'recorded'
        Write-Host "BUDGET: recorded $Seconds s in $Category ($Kind, $Label)"; exit 0
    }
    'Run' {
        if (-not $Label -or -not $FilePath) { Write-Host 'ERROR: -Label and -FilePath are required'; exit 2 }
        $u = Get-MfBudgetUse $Category
        if ($u.Remaining -le 0) { Write-Host "BUDGET STOP: category '$Category' (or its pool) is exhausted. Ask the owner; nothing was started."; exit 3 }
        $limit = [int][math]::Min($u.Remaining, $u.PerCommand)
        Write-Host "BUDGET: '$Label' in $Category may use up to $limit s (remaining $([int]$u.Remaining) s)"
        $stateDir = Join-Path $Dir '../guard'
        $guardArgs = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'resource-guard.ps1'), '-Action', 'Run', '-Name', $Label, '-Class', $Class, '-FilePath', $FilePath,
            '-ArgumentList', ($ArgumentList -join ','), '-TimeoutSec', [string]$limit, '-StateDir', $stateDir)
        if ($WorkingDirectory) { $guardArgs += @('-WorkingDirectory', $WorkingDirectory) }
        $sw = [Diagnostics.Stopwatch]::StartNew()
        & pwsh @guardArgs
        $code = $LASTEXITCODE
        $sw.Stop()
        Add-MfBudgetEntry $Category $Kind $Label $sw.Elapsed.TotalSeconds $code
        $after = Get-MfBudgetUse $Category
        Write-Host ("BUDGET: '{0}' took {1:N0} s (exit {2}); {3} remaining {4:N0} s" -f $Label, $sw.Elapsed.TotalSeconds, $code, $Category, $after.Remaining)
        exit $code
    }
}
