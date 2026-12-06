#requires -Version 7.0
<#
.SYNOPSIS
  LIB-UI (Task 017): a REAL interaction with the folder panel and the saved views of the real mf-library window, on a SYNTHETIC library created here
  (private copies of corpus clips in two folders, one of them with a sub-folder; an isolated data folder; the pinned LGPL FFmpeg folder).
  Own window only (Windows UI Automation of the program's own accessibility tree); no other application is touched; nothing is read from the owner's library.
  Criteria: docs/phases/LIBRARY_EDITOR_UX.md §7 / §8. The result of each step is read from the window's accessibility tree (the line "N klipów w widoku — ...").
  This is a functional scenario, not a performance measurement: no timing is reported as a result.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Out,
    [string]$Root = ''
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$exe = Join-Path $bin 'mf-library.exe'
foreach ($f in 'mf-library.exe', 'mf-mediahelper.exe', 'mf-artifacts.txt') { if (-not (Test-Path -LiteralPath (Join-Path $bin $f))) { throw "$f missing in $bin" } }
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$media = Join-Path $Root 'perf-results/task013/media'
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace
if ($free -lt 25GB) { throw 'less than 25 GiB free: not running' }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$run = Join-Path $Root ("perf-results/task017/ui-run-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$dirA = Join-Path $run 'clips/A'; $dirSub = Join-Path $dirA 'Sub'; $dirB = Join-Path $run 'clips/B'; $data = Join-Path $run 'data'
New-Item -ItemType Directory -Path $dirA, $dirSub, $dirB, $data | Out-Null
$layout = @(@('film_faststart.mp4', $dirA), @('film_vfr.mp4', $dirA), @('film_5tracks.mp4', $dirSub), @('film_hevc.mp4', $dirB), @('film5min.mp4', $dirB))
foreach ($l in $layout) { Copy-Item -LiteralPath (Join-Path $media $l[0]) -Destination (Join-Path $l[1] $l[0]) }
$hashesBefore = @(Get-ChildItem -LiteralPath (Join-Path $run 'clips') -Recurse -File | Sort-Object FullName | ForEach-Object { '{0}={1}' -f $_.FullName.Substring($run.Length), (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash })
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfUiResult([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host ("[{0}] {1} {2}" -f $Id, $Status, $Detail) }
function Wait-MfUi($win, [string]$Like, [string]$Type = '', [double]$Seconds = 10) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfUi $win $Like $Type; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }
    $null
}
function Get-MfViewLine($win) {
    foreach ($e in (Get-MfUiAll $win)) { try { if ($e.Current.Name -match '^(\d+) klip\S* w widoku — (.*)$') { return [pscustomobject]@{ Count = [int]$Matches[1]; Text = $Matches[2] } } } catch { continue } }
    $null
}
function Wait-MfCount($win, [int]$Want, [string]$Contains = '', [double]$Seconds = 12) {
    $sw = [Diagnostics.Stopwatch]::StartNew(); $last = $null
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
        $last = Get-MfViewLine $win
        if ($last -and $last.Count -eq $Want -and ($Contains -eq '' -or $last.Text -like "*$Contains*")) { return $true }
        Start-Sleep -Milliseconds 200
    }
    Write-Host ("   last line: {0}" -f $(if ($last) { "$($last.Count) | $($last.Text)" } else { '<none>' }))
    $false
}
function Start-MfWindow { Start-Process -FilePath $exe -ArgumentList @('--data-dir', $data, '--add-folder', $dirA, '--add-folder', $dirB, '--ffmpeg-dir', $ffBin) -PassThru }
$p = Start-MfWindow
Start-Sleep -Seconds 6
try {
    $win = Get-MfUiRoot $p.Id
    if (-not $win) { Add-MfUiResult 'LIB-UI' 'BLOCKED' 'the window did not appear'; throw 'no window' }
    # 1. all folders (the five clips; the scan of the synthetic folders must have finished)
    Add-MfUiResult 'LIB-UI-01 all folders' $(if (Wait-MfCount $win 5 'wszystkie foldery' 60) { 'PASS' } else { 'FAIL' }) 'expected 5 clips under "wszystkie foldery"'
    # 2. choosing "Wybrane foldery" ticks every folder first: still five clips, said in words
    Invoke-MfUi (Find-MfUi $win 'Wybrane foldery' '') | Out-Null
    Add-MfUiResult 'LIB-UI-02 selected mode' $(if (Wait-MfCount $win 5 'wybrane foldery: 2 z 2') { 'PASS' } else { 'FAIL' }) 'mode switch lists the ticked folders, not a silent change'
    # 3. nothing ticked is an EMPTY list with a visible explanation (never "all")
    Invoke-MfUi (Find-MfUi $win 'Odznacz wszystkie' 'Button') | Out-Null
    $empty = Wait-MfCount $win 0 'nie zaznaczono żadnego folderu'
    $heading = [bool](Wait-MfUi $win 'Brak klipów w tym widoku*' '' 4)
    Add-MfUiResult 'LIB-UI-03 nothing selected' $(if ($empty -and $heading) { 'PASS' } else { 'FAIL' }) "count 0 with explanation=$empty, empty-state heading=$heading"
    # 4. one folder with its sub-folders: A has two clips plus one in Sub
    Invoke-MfUi (Find-MfUi $win 'A (*' 'CheckBox') | Out-Null
    $a3 = Wait-MfCount $win 3 'z podfolderami'
    # 5. without sub-folders only the files lying directly in A
    Invoke-MfUi (Find-MfUi $win 'Z podfolderami' 'CheckBox') | Out-Null
    $a2 = Wait-MfCount $win 2 'bez podfolderów'
    Add-MfUiResult 'LIB-UI-04 one folder, sub-folders on/off' $(if ($a3 -and $a2) { 'PASS' } else { 'FAIL' }) "with sub-folders (3)=$a3, direct only (2)=$a2"
    # 6. several folders: A (direct only) + B
    Invoke-MfUi (Find-MfUi $win 'B (*' 'CheckBox') | Out-Null
    Add-MfUiResult 'LIB-UI-05 several folders' $(if (Wait-MfCount $win 4 'wybrane foldery: 2 z 2') { 'PASS' } else { 'FAIL' }) 'A direct (2) + B (2) = 4'
    # 7. save the view under a name
    $save = Wait-MfUi $win 'Zapisz bieżący widok' 'Button' 4
    $saveY = $save.Current.BoundingRectangle.Y
    $edit = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit' -and $_.Current.BoundingRectangle.Y -lt $saveY } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Y } -Descending)[0]
    $pat = $null; $named = $false
    if ($edit -and $edit.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pat)) { $pat.SetValue('Mój widok'); $named = $true }
    Start-Sleep -Milliseconds 500
    Invoke-MfUi (Find-MfUi $win 'Zapisz bieżący widok' 'Button') | Out-Null
    $saved = [bool](Wait-MfUi $win 'Mój widok' '' 5)
    Add-MfUiResult 'LIB-UI-06 save a view' $(if ($named -and $saved) { 'PASS' } else { 'FAIL' }) "name entered=$named, view listed=$saved"
    # 8. other state, then apply the saved view: it restores folders and the sub-folder rule
    Invoke-MfUi (Find-MfUi $win 'Wszystkie foldery' '') | Out-Null
    $back = Wait-MfCount $win 5 'wszystkie foldery'
    Invoke-MfUi (Find-MfUi $win 'Mój widok' '') | Out-Null
    $applied = Wait-MfCount $win 4 'bez podfolderów'
    Add-MfUiResult 'LIB-UI-07 apply a saved view' $(if ($back -and $applied) { 'PASS' } else { 'FAIL' }) "all=5 first=$back, saved view applied (4, direct only)=$applied"
    # 9. rename
    $ren = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit' } catch { $false } } | Where-Object {
        $v = $null; $pt = $null; try { if ($_.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pt)) { $pt.Current.Value -eq 'Mój widok' } else { $false } } catch { $false } })[0]
    $renamed = $false
    if ($ren) {
        $pt = $null; $null = $ren.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pt); $pt.SetValue('Inny widok'); Start-Sleep -Milliseconds 400
        Invoke-MfUi (Find-MfUi $win 'Zmień nazwę' 'Button') | Out-Null
        $renamed = [bool](Wait-MfUi $win 'Inny widok' '' 5)
    }
    Add-MfUiResult 'LIB-UI-08 rename a view' $(if ($renamed) { 'PASS' } else { 'FAIL' }) "listed under the new name=$renamed"
    # 10. the last used view survives a restart (own process only): ends this window and starts a new one on the same data folder
    Start-Sleep -Milliseconds 1500   # the last view is written ~0.5 s after the last change
    Stop-Process -Id $p.Id -Force; $p.WaitForExit()
    $p = Start-MfWindow; Start-Sleep -Seconds 6
    $win = Get-MfUiRoot $p.Id
    $restored = if ($win) { Wait-MfCount $win 4 'bez podfolderów' 40 } else { $false }
    $listed = if ($win) { [bool](Wait-MfUi $win 'Inny widok' '' 5) } else { $false }
    Add-MfUiResult 'LIB-UI-09 last view and saved views after restart' $(if ($restored -and $listed) { 'PASS' } else { 'FAIL' }) "last state restored (4, direct only)=$restored, saved view still listed=$listed"
    # 11. delete the view (two clicks: the second confirms); the clips are untouched
    Invoke-MfUi (Find-MfUi $win 'Inny widok' '') | Out-Null; Start-Sleep -Milliseconds 400
    Invoke-MfUi (Find-MfUi $win 'Usuń widok' 'Button') | Out-Null; Start-Sleep -Milliseconds 400
    Invoke-MfUi (Find-MfUi $win 'Potwierdź usunięcie widoku' 'Button') | Out-Null; Start-Sleep -Milliseconds 800
    $gone = -not (Find-MfUi $win 'Inny widok' 'Button') -and -not [bool](Find-MfUi $win 'Wybrany: Inny widok*' '')
    $still = Wait-MfCount $win 4 'bez podfolderów' 5
    Add-MfUiResult 'LIB-UI-10 delete a view' $(if ($gone -and $still) { 'PASS' } else { 'FAIL' }) "view gone=$gone, list unchanged (4)=$still"
    # 12. the Explorer button exists (its effect opens Windows Explorer, an application of the owner: NOT exercised)
    Add-MfUiResult 'LIB-UI-11 show in Explorer' 'NOT RUN' 'effect not exercised (it opens Windows Explorer); the argument builder and the refusal of unsafe paths are unit-tested'
    Add-MfUiResult 'LIB-UI-12 sort and favourites in the window' 'NOT RUN' 'drop-down lists are not exposed in the accessibility tree (L-98); the sort keys and the favourites filter are covered by tests/views.rs'
} finally {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
}
$hashesAfter = @(Get-ChildItem -LiteralPath (Join-Path $run 'clips') -Recurse -File | Where-Object { $_.Length -gt 0 } | Sort-Object FullName | ForEach-Object { '{0}={1}' -f $_.FullName.Substring($run.Length), (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash })
$same = ($hashesBefore -join '|') -eq ($hashesAfter -join '|')
Add-MfUiResult 'UX-SAFE-01 originals unchanged' $(if ($same) { 'PASS' } else { 'FAIL' }) "SHA-256 of all $($hashesBefore.Count) synthetic clips before/after the whole scenario identical=$same"
[pscustomobject]@{ scenario = 'LIB-UI (Task 017)'; run = $run; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
$bad = @($results | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count
exit $(if ($bad -eq 0) { 0 } else { 1 })
