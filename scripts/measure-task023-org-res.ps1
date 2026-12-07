#requires -Version 7.0
<#
.SYNOPSIS
  ORG-RES-01 (Task 023): resources while a user switches between views, tags, manual collections, a smart collection and groupings many times.
  A SYNTHETIC library of 1 000 records with organisation data (mf-libtool gen-db --org; the clip files do not exist, so nothing can be decoded) is opened
  in the real mf-library window (own window only, UI Automation of its accessibility tree, --no-thumbs --no-audio --no-watch). The window is started,
  left idle, measured; then 240+ switches are made; then it is left idle again and measured. Counts of the lists are compared with INDEPENDENT SQL
  counts read from the database file (read-only). A burst of five switches without waiting must end on the list of the LAST one (a stale answer must
  never replace a newer one). Criteria: docs/phases/ADVANCED_LIBRARY_ORGANIZATION.md §3 (ORG-RES-01).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Out,
    [int]$Switches = 240,
    [string]$Root = ''
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$exe = Join-Path $bin 'mf-library.exe'; $tool = Join-Path $bin 'mf-libtool.exe'
foreach ($f in 'mf-library.exe', 'mf-libtool.exe') { if (-not (Test-Path -LiteralPath (Join-Path $bin $f))) { throw "$f missing in $bin" } }
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace
if ($free -lt 25GB) { throw 'less than 25 GiB free: not running' }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$run = Join-Path $Root ("perf-results/task023/res-run-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$data = Join-Path $run 'data'; New-Item -ItemType Directory -Path (Join-Path $data 'db') | Out-Null
$dbFile = Join-Path $data 'db/library.db'
& $tool gen-db --db $dbFile --n 1000 --org | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'gen-db failed' }
& $tool seed-smart --db $dbFile --name 'Tag 1 lub 2, nie ulubione' --rule 'all(any(tag:any:1,tag:any:2),not(fav:is:1))' | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'seed-smart failed' }
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfResult([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host ("[{0}] {1} - {2}" -f $Status, $Id, $Detail) }
function Invoke-MfSql([string]$Sql) {
    $code = "import sqlite3,sys,json,pathlib`nc=sqlite3.connect(pathlib.Path(sys.argv[1]).as_uri()+'?mode=ro',uri=True)`nprint(json.dumps(c.execute(sys.argv[2]).fetchall()))"
    $j = & python3 -I -X utf8 -c $code $dbFile $Sql
    if ($LASTEXITCODE -ne 0) { throw "sql failed: $Sql" }
    , @($j | ConvertFrom-Json)
}
function Get-MfScalar([string]$Sql) { $r = Invoke-MfSql $Sql; $r[0][0] }
function Get-MfViewLine($win) {
    # a full listing of the accessibility tree: every such listing makes the window allocate memory that is not returned (control experiment,
    # KNOWN_ISSUES L-167), so this scenario reads the list size only where it must: every 10th switch and after every burst
    foreach ($e in (Get-MfUiAll $win)) { try { if ($e.Current.Name -match '^(\d+) klip\S* w widoku — (.*)$') { return [int]$Matches[1] } } catch { continue } }
    $null
}
function Wait-MfCount($win, [int]$Want, [double]$Seconds = 15) {
    $sw = [Diagnostics.Stopwatch]::StartNew(); $last = $null
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $last = Get-MfViewLine $win; if ($last -eq $Want) { return $true }; Start-Sleep -Milliseconds 100 }
    Write-Host "   last count: $last, wanted $Want"
    $false
}
function Get-MfSample($proc) {
    $proc.Refresh()
    [pscustomobject]@{ private_mib = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1); working_set_mib = [math]::Round($proc.WorkingSet64 / 1MB, 1); handles = $proc.HandleCount; threads = $proc.Threads.Count }
}
$helpersBefore = @(Get-Process -Name 'mf-mediahelper' -ErrorAction SilentlyContinue).Count
$p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', $data, '--no-thumbs', '--no-audio', '--no-watch', '--window-size', '1360x820') -PassThru
$swTotal = [Diagnostics.Stopwatch]::StartNew()
try {
    Start-Sleep -Seconds 6
    $win = Get-MfUiRoot $p.Id
    if (-not $win) { Add-MfResult 'ORG-RES-01' 'BLOCKED' 'the window did not appear'; throw 'no window' }
    $up = Wait-MfCount $win 1000 60
    Start-Sleep -Seconds 6
    $start = Get-MfSample $p
    # the sources to switch between: name pattern, expected count from SQL (the independent source)
    $tags = 1..8 | ForEach-Object { [pscustomobject]@{ name = "Tag $_ (*)"; want = [int](Get-MfScalar "SELECT COUNT(DISTINCT c.id) FROM clips c JOIN clip_tags ct ON ct.identity = c.identity WHERE ct.tag_id = $_") } }
    $cols = 1..6 | ForEach-Object { [pscustomobject]@{ name = "Kolekcja $_ (*)"; want = [int](Get-MfScalar "SELECT COUNT(DISTINCT c.id) FROM clips c JOIN collection_clips m ON m.identity = c.identity WHERE m.collection_id = $_") } }
    $smartWant = [int](Get-MfScalar "SELECT COUNT(*) FROM clips c WHERE EXISTS (SELECT 1 FROM clip_tags ct WHERE ct.identity = c.identity AND ct.tag_id IN (1,2)) AND NOT EXISTS (SELECT 1 FROM user_data u WHERE u.identity = c.identity AND u.favorite = 1)")
    $sources = @($tags) + @($cols) + @([pscustomobject]@{ name = '* Tag 1 lub 2, nie ulubione'; want = $smartWant }, [pscustomobject]@{ name = 'Wszystkie klipy'; want = 1000 })
    # every button is located ONCE (one tree listing) and then only invoked: the scenario must not load the window's accessibility tree per switch
    $all = Get-MfUiAll $win
    $byName = @{}
    foreach ($e in $all) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' -and -not $byName.ContainsKey($e.Current.Name)) { $byName[$e.Current.Name] = $e } } catch { continue } }
    function Resolve-MfButton([string]$Like) { foreach ($k in $byName.Keys) { if ($k -like $Like) { return $byName[$k] } }; $null }
    $reach = @(); $unreach = @()
    foreach ($s in $sources) { $el = Resolve-MfButton $s.name; if ($el) { $s | Add-Member -NotePropertyName el -NotePropertyValue $el -Force; $reach += $s } else { $unreach += $s.name } }
    $sources = $reach
    $groupBtn = @{}; foreach ($g in 'gra', 'miesiąc', 'folder', 'brak') { $groupBtn[$g] = Resolve-MfButton $g }
    $mismatch = 0; $done = 0; $missing = 0; $refound = 0; $checked = 0
    $i = 0
    while ($done -lt $Switches) {
        $s = $sources[$i % $sources.Count]; $i++
        if (-not (Invoke-MfUi $s.el)) { $s.el = Find-MfUi $win $s.name 'Button'; $refound++; if (-not $s.el -or $refound -gt 40) { $missing++; if ($missing -gt 20) { break }; continue }; [void](Invoke-MfUi $s.el) }
        $done++
        Start-Sleep -Milliseconds 250
        if ($done % 10 -eq 0) { $checked++; if (-not (Wait-MfCount $win $s.want 10)) { $mismatch++ } }
        # every 25th switch also changes the grouping (the layout of the list changes, the query too)
        if ($done % 25 -eq 0) { foreach ($g in 'gra', 'miesiąc', 'folder', 'brak') { if ($groupBtn[$g]) { [void](Invoke-MfUi $groupBtn[$g]); Start-Sleep -Milliseconds 120 } } }
    }
    Add-MfResult 'ORG-RES-01a switches match the independent counts' $(if ($done -ge $Switches -and $mismatch -eq 0) { 'PASS' } else { 'FAIL' }) "switches=$done (wanted $Switches), list sizes compared with the SQL count (every 10th switch)=$checked, differing=$mismatch, sources reachable=$($sources.Count) of $($sources.Count + $unreach.Count) (not shown without scrolling: $($unreach -join ', ')), elements located again after a failed invoke=$refound, aborted lookups=$missing"
    # a burst without waiting: the final list must be the last one clicked
    $burstOk = $true; $burstBad = 0; $burstSkipped = 0
    for ($r = 0; $r -lt 10; $r++) {
        $seq = 1..5 | ForEach-Object { $sources[(Get-Random -Maximum $sources.Count)] }
        $last = $null
        foreach ($s in $seq) { if (Invoke-MfUi $s.el) { $last = $s }; Start-Sleep -Milliseconds 60 }   # about four frames apart: faster than any person, slower than one frame (clicks of one frame are handled in one pass)
        if ($last -and -not (Wait-MfCount $win $last.want 10)) { $burstOk = $false; $burstBad++ }
        if (-not $last) { $burstSkipped++ }
    }
    Add-MfResult 'ORG-RES-01b last click wins' $(if ($burstOk) { 'PASS' } else { 'FAIL' }) "10 bursts of 5 switches without waiting; bursts whose list did not settle on the count of the last invoked source=$burstBad, bursts where no source could be found=$burstSkipped"
    [void](Invoke-MfUi (Resolve-MfButton 'Wszystkie klipy')); Wait-MfCount $win 1000 | Out-Null
    Start-Sleep -Seconds 8
    $end = Get-MfSample $p
    $helpersAfter = @(Get-Process -Name 'mf-mediahelper' -ErrorAction SilentlyContinue).Count
    $handleOk = $end.handles -le [math]::Ceiling($start.handles * 1.10)
    $memOk = ($end.private_mib - $start.private_mib) -le 64
    Add-MfResult 'ORG-RES-01c handles and memory' $(if ($handleOk -and $memOk) { 'PASS' } else { 'FAIL' }) "start: $($start | ConvertTo-Json -Compress); end: $($end | ConvertTo-Json -Compress); handles end <= start+10 % = $handleOk; private memory growth <= 64 MiB = $memOk"
    Add-MfResult 'ORG-RES-01d no decoder started' $(if ($helpersAfter -le $helpersBefore) { 'PASS' } else { 'FAIL' }) "media helper processes before=$helpersBefore after=$helpersAfter (thumbnails off, the clip files of the synthetic library do not exist)"
} finally {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
}
[pscustomobject]@{ scenario = 'ORG-RES-01 (Task 023)'; run = $run; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; seconds = [math]::Round($swTotal.Elapsed.TotalSeconds, 1); results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
$bad = @($results | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count
exit $(if ($bad -eq 0) { 0 } else { 1 })
