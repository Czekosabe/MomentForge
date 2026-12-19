#requires -Version 7.0
<#
.SYNOPSIS
  Regression, negative and mutation tests of scripts/budget-sync.ps1 + scripts/mf-budget-time.ps1 (D-303) on SYNTHETIC ledgers only. No historical ledger is read or written.
.DESCRIPTION
  Reproduces the accounting incidents of Tasks 041/042 on a synthetic ledger: owner-wait booked as work, double counting of overlapping entries, wall-clock sync
  that treated NEGATIVE correction lines as booked time (the historical case: corrections -7383.4 s turned a real 94 s into 7477 s), a long unmarked idle gap, a
  malformed ledger line, a ledger of another task, a missing start marker, unmatched wait markers, the reserve check and idempotence. Then every MUT:<name> line of
  the two scripts is replaced by a broken variant in a scratch copy and the cases must FAIL for it (a surviving mutant is a FAIL of this test).
  Exit 0 = every case passed and every mutant was killed; 1 otherwise. Scratch files live under target/budget-sync-test (task-owned, removed at the end).
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$scratch = [IO.Path]::GetFullPath((Join-Path $root 'target/budget-sync-test'))
$targetRoot = [IO.Path]::GetFullPath((Join-Path $root 'target')) + [IO.Path]::DirectorySeparatorChar
if (-not $scratch.StartsWith($targetRoot)) { throw 'unsafe scratch directory' }
if (Test-Path -LiteralPath $scratch) { Remove-Item -LiteralPath $scratch -Recurse -Force }
New-Item -ItemType Directory -Force -Path $scratch | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
$n = 0

function New-MfSynth([string]$Name, [string[]]$Lines, [string]$Task = 'tsynth') {
    $d = Join-Path $scratch ("$Name-$script:n"); $script:n++
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    @{ task = $Task; approved = 'synthetic'; per_command_seconds = 1800; categories = @{ work = 3000; final = 4500 }; pool_of = @{ work = 'work'; final = 'final' }; pools = @{ work = 3000; final = 4500 } } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $d 'limits.json')
    [IO.File]::WriteAllText((Join-Path $d 'ledger.jsonl'), (($Lines -join "`r`n") + "`r`n"))
    return $d
}
function E([string]$At, [string]$Kind, [double]$Sec, [string]$Cat = 'work', [string]$Label = 'x', [string]$Extra = '') {
    $x = if ($Extra) { ',' + $Extra } else { '' }
    return '{"t":"' + $At + '","category":"' + $Cat + '","kind":"' + $Kind + '","label":"' + $Label + '","seconds":' + $Sec.ToString([Globalization.CultureInfo]::InvariantCulture) + ',"exit":"recorded","class":"active"' + $x + '}'
}
function Invoke-Sync([string]$ScriptDir, [string]$Dir, [string[]]$Rest) {
    $env:MF_BUDGET_TEST = '1'
    $o = & pwsh -NoProfile -File (Join-Path $ScriptDir 'budget-sync.ps1') -Dir $Dir @Rest 2>&1 | Out-String
    return [pscustomobject]@{ Code = $LASTEXITCODE; Out = $o }
}
function Get-Lines([string]$Dir) { @([IO.File]::ReadAllLines((Join-Path $Dir 'ledger.jsonl')) | Where-Object { $_.Trim() }) }
function Get-Booked([string]$Dir) {
    $l = Get-Lines $Dir | Select-Object -Last 1 | ConvertFrom-Json
    return [double]$l.seconds
}

# every case returns $true when the behaviour is right; $sd = directory holding the (possibly mutated) scripts under test
$cases = [ordered]@{}
$cases['T1 historical: negative corrections (-7383.4 s) are not booked time (94 s, not 7477 s)'] = {
    param($sd)
    $d = New-MfSynth 't1' @(
        (E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'),
        (E '2026-12-16T10:30:00' 'diag' 1800 'work' 'sync6-before'),
        (E '2026-12-16T10:31:00' 'correction' -2812.9 'work' 'corr0'),
        (E '2026-12-16T10:31:00' 'correction' -4155.9 'final' 'corr1'),
        (E '2026-12-16T10:31:00' 'correction' -414.6 'final' 'corr2'))
    $r = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'final', '-Label', 't1', '-Now', '2026-12-16T10:31:34')
    ($r.Code -eq 0) -and ([math]::Abs((Get-Booked $d) - 94.0) -lt 0.2)
}
$cases['T2 owner-wait between begin/end is not booked (600 of 1200 s)'] = {
    param($sd)
    $d = New-MfSynth 't2' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'),
        (E '2026-12-16T10:05:00' 'wait-begin' 0 'work' 'w'), (E '2026-12-16T10:15:00' 'wait-end' 0 'work' 'w'))
    $r = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 't2', '-Now', '2026-12-16T10:20:00')
    ($r.Code -eq 0) -and ([math]::Abs((Get-Booked $d) - 600.0) -lt 0.2)
}
$cases['T3 idempotent: the same data books 0 the second time; a later call books only the increment'] = {
    param($sd)
    $d = New-MfSynth 't3' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'))
    $a = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 'a', '-Now', '2026-12-16T10:10:00')
    $c1 = (Get-Lines $d).Count
    $b = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 'b', '-Now', '2026-12-16T10:10:00')
    $c2 = (Get-Lines $d).Count
    $c = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 'c', '-Now', '2026-12-16T10:11:00')
    ($a.Code -eq 0) -and ($b.Code -eq 0) -and ($c1 -eq $c2) -and ($c.Code -eq 0) -and ([math]::Abs((Get-Booked $d) - 60.0) -lt 0.2)
}
$cases['T4 overlapping entries are counted once (union 420 s of 1200 s covered -> 780 s booked)'] = {
    param($sd)
    $d = New-MfSynth 't4' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'),
        (E '2026-12-16T10:10:00' 'gate' 300 'work' 'runA'), (E '2026-12-16T10:12:00' 'gate' 420 'work' 'runB'))
    $r = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 't4', '-Now', '2026-12-16T10:20:00')
    ($r.Code -eq 0) -and ([math]::Abs((Get-Booked $d) - 780.0) -lt 0.2)
}
$cases['T5 a ledger of another task is refused and nothing is written'] = {
    param($sd)
    $d = New-MfSynth 't5' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'))
    $before = (Get-Lines $d).Count
    $r = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'othertask', '-Category', 'work', '-Label', 't5', '-Now', '2026-12-16T10:10:00')
    ($r.Code -eq 2) -and ($r.Out -match 'mismatch') -and ((Get-Lines $d).Count -eq $before)
}
$cases['T6 a malformed ledger line makes the state uncertain (exit 2, nothing written)'] = {
    param($sd)
    $d = New-MfSynth 't6' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'), '{"t":"2026-12-16T10:05:00","category":"work" BROKEN')
    $before = (Get-Lines $d).Count
    $r = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 't6', '-Now', '2026-12-16T10:10:00')
    ($r.Code -eq 2) -and ($r.Out -match 'not valid JSON') -and ((Get-Lines $d).Count -eq $before)
}
$cases['T7 a long unmarked gap (7200 s) is refused; accepted explicitly it is booked'] = {
    param($sd)
    $d = New-MfSynth 't7' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'))
    $a = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 't7', '-Now', '2026-12-16T12:00:00')
    $n1 = (Get-Lines $d).Count
    $b = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 't7', '-Now', '2026-12-16T12:00:00', '-AcceptUnmarked', '7200')
    ($a.Code -eq 3) -and ($a.Out -match 'BUDGET-UNCERTAIN') -and ($n1 -eq 1) -and ($b.Code -eq 0) -and ([math]::Abs((Get-Booked $d) - 7200.0) -lt 0.2)
}
$cases['T8 an open wait is excluded until now and reported'] = {
    param($sd)
    $d = New-MfSynth 't8' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'), (E '2026-12-16T10:05:00' 'wait-begin' 0 'work' 'w'))
    $r = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 't8', '-Now', '2026-12-16T10:20:00')
    ($r.Code -eq 0) -and ($r.Out -match 'WARNING') -and ([math]::Abs((Get-Booked $d) - 300.0) -lt 0.2)
}
$cases['T9 no start marker: the window is unknown, refused (exit 2)'] = {
    param($sd)
    $d = New-MfSynth 't9' @((E '2026-12-16T10:00:00' 'gate' 100 'work' 'run'))
    $r = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 't9', '-Now', '2026-12-16T10:10:00')
    ($r.Code -eq 2) -and ($r.Out -match 'no sync-start')
}
$cases['T10 wait-end without begin is refused BEFORE anything is written'] = {
    param($sd)
    $d = New-MfSynth 't10' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'))
    $before = (Get-Lines $d).Count
    $r = Invoke-Sync $sd $d @('-Action', 'WaitEnd', '-Task', 'tsynth', '-Category', 'work', '-Label', 't10', '-Now', '2026-12-16T10:10:00')
    ($r.Code -eq 2) -and ((Get-Lines $d).Count -eq $before)
}
$cases['T11 reserve: need + reserve must fit (integrity, report and snapshot keep their share)'] = {
    param($sd)
    $d = New-MfSynth 't11' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'), (E '2026-12-16T10:10:00' 'gate' 2000 'work' 'used'))
    $a = Invoke-Sync $sd $d @('-Action', 'Check', '-Task', 'tsynth', '-Category', 'work', '-NeedSeconds', '500', '-ReserveSeconds', '600')
    $b = Invoke-Sync $sd $d @('-Action', 'Check', '-Task', 'tsynth', '-Category', 'work', '-NeedSeconds', '300', '-ReserveSeconds', '600')
    ($a.Code -eq 3) -and ($b.Code -eq 0)
}
$cases['T12 a closed wait recorded afterwards (WaitAdd) is excluded and an overlapping run is not subtracted twice'] = {
    param($sd)
    $d = New-MfSynth 't12' @((E '2026-12-16T10:00:00' 'sync-start' 0 'work' 'start' '"to":"2026-12-16T10:00:00"'), (E '2026-12-16T10:09:00' 'gate' 300 'work' 'run'))
    $w = Invoke-Sync $sd $d @('-Action', 'WaitAdd', '-Task', 'tsynth', '-Category', 'work', '-Label', 'late', '-From', '2026-12-16T10:06:00', '-To', '2026-12-16T10:12:00', '-Now', '2026-12-16T10:20:00')
    $r = Invoke-Sync $sd $d @('-Action', 'Sync', '-Task', 'tsynth', '-Category', 'work', '-Label', 't12', '-Now', '2026-12-16T10:20:00')
    # window 1200 s; run covers 10:04-10:09, wait 10:06-10:12: union 10:04-10:12 = 480 s -> 720 s booked
    ($w.Code -eq 0) -and ($r.Code -eq 0) -and ([math]::Abs((Get-Booked $d) - 720.0) -lt 0.2)
}

function Invoke-Cases([string]$ScriptDir) {
    $out = [ordered]@{}
    foreach ($k in $cases.Keys) {
        try { $out[$k] = [bool](& $cases[$k] $ScriptDir) } catch { $out[$k] = $false; Write-Host "   (exception in case: $($_.Exception.Message))" }
    }
    return $out
}

# 1. the real scripts: every case must pass
$real = Invoke-Cases $PSScriptRoot
foreach ($k in $real.Keys) {
    $results.Add([pscustomobject]@{ id = ($k -split ' ')[0]; what = $k; result = $(if ($real[$k]) { 'PASS' } else { 'FAIL' }) })
    Write-Host ('[{0}] {1}' -f $(if ($real[$k]) { 'PASS' } else { 'FAIL' }), $k)
}

# 2. mutants: each MUT line replaced by a broken variant in a scratch copy; at least one case must fail
$mutants = @(
    @{ name = 'wait'; file = 'mf-budget-time.ps1'; repl = '    $withWaits = [System.Collections.Generic.List[double[]]]::new([System.Collections.Generic.IEnumerable[double[]]]$raw)   # MUT:wait' },
    @{ name = 'merge'; file = 'mf-budget-time.ps1'; repl = '    $union = $withWaits   # MUT:merge' },
    @{ name = 'covered'; file = 'mf-budget-time.ps1'; repl = '    $booked = $wall - [double](@($Entries | Where-Object { (([datetime](Get-MfProp $_ ''t'')) -ge (ConvertFrom-MfEpoch $cursor)) -and (([string](Get-MfProp $_ ''label'')) -notlike ''sync*'') }) | Measure-Object seconds -Sum).Sum   # MUT:covered' },
    @{ name = 'strict'; file = 'mf-budget-time.ps1'; repl = '        catch { continue }   # MUT:strict' },
    @{ name = 'task'; file = 'budget-sync.ps1'; repl = '    if ($false) { }   # MUT:task' },
    @{ name = 'guard'; file = 'budget-sync.ps1'; repl = '            if ($false) {   # MUT:guard' }
)
foreach ($m in $mutants) {
    $md = Join-Path $scratch ("mut-" + $m.name)
    New-Item -ItemType Directory -Force -Path $md | Out-Null
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'budget-sync.ps1'), (Join-Path $PSScriptRoot 'mf-budget-time.ps1') -Destination $md
    $f = Join-Path $md $m.file
    $lines = [IO.File]::ReadAllLines($f)
    $idx = @(0..($lines.Count - 1) | Where-Object { $lines[$_] -match [regex]::Escape("# MUT:$($m.name)") })
    if ($idx.Count -ne 1) { $results.Add([pscustomobject]@{ id = "M-$($m.name)"; what = "mutant line MUT:$($m.name) found $($idx.Count) times"; result = 'FAIL' }); Write-Host "[FAIL] mutant $($m.name): marker found $($idx.Count) times"; continue }
    $lines[$idx[0]] = $m.repl
    [IO.File]::WriteAllLines($f, $lines)
    $mr = Invoke-Cases $md
    $killedBy = @($mr.Keys | Where-Object { -not $mr[$_] } | ForEach-Object { ($_ -split ' ')[0] })
    $killed = $killedBy.Count -gt 0
    $results.Add([pscustomobject]@{ id = "M-$($m.name)"; what = "mutant '$($m.name)' is detected"; result = $(if ($killed) { 'PASS' } else { 'FAIL' }); killed_by = ($killedBy -join ',') })
    Write-Host ('[{0}] mutant {1} {2}' -f $(if ($killed) { 'PASS' } else { 'FAIL' }), $m.name, $(if ($killed) { "killed by $($killedBy -join ',')" } else { 'SURVIVED' }))
}

$fail = @($results | Where-Object { $_.result -ne 'PASS' }).Count
Write-Host ("test-budget-sync: {0} checks, {1} FAIL" -f $results.Count, $fail)
$out = Join-Path $root 'perf-results/budgetfix'
if (Test-Path -LiteralPath $out) { $results | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $out 'test-budget-sync.json') -Encoding utf8 }
if ($scratch.StartsWith($targetRoot)) { Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue }
exit $(if ($fail) { 1 } else { 0 })
