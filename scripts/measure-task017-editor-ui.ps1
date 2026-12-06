#requires -Version 7.0
<#
.SYNOPSIS
  EDT-UX / EXP-UI-R2 / EXP-QUEUE-R (Task 017; derived from the Task 016 scenario EXP-UI-R): a REAL interaction with the export panel of the real mf-library window, on a SYNTHETIC library created here (a private copy of one
  synthetic clip, an isolated data folder, the pinned LGPL FFmpeg folder). Own window only (Windows UI Automation exposed by the program's own accessibility layer
  plus plain mouse clicks on this window's own timeline/grid); no other application is touched, nothing is read from the owner's library.
  Scenario (criteria: docs/phases/PHASE_05_B_EXPORT_COMPLETION.md §3): open a film, select disjoint ranges on the timeline, open the export panel, choose container, codec,
  quality mode with the 25 MB limit and the audio mode, set the folder and name, start, watch the progress, read the final message, reopen the result in the library;
  separately cancel a running export; separately queue a second export while the first runs.
  The result of every step is read from the window's own accessibility tree AND from the files (independent ffprobe/ffmpeg), never from the title.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Out,
    [string]$Root = '',
    # stops after the editor checks and the choice of the export form (nothing is exported): used when the budget of the UI category does not allow the whole flow
    [switch]$EditorOnly,
    # stops right after the first export (diagnosis of an export that does not finish)
    [switch]$StopAfterExport,
    # prints the start/end fields of the ranges table after drawing and stops (nothing is exported)
    [switch]$DumpRanges,
    [int]$ExportWaitSeconds = 120
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$exe = Join-Path $bin 'mf-library.exe'
foreach ($f in 'mf-library.exe', 'mf-mediahelper.exe', 'mf-artifacts.txt') { if (-not (Test-Path -LiteralPath (Join-Path $bin $f))) { throw "$f missing in $bin" } }
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$probeExe = Join-Path $ffBin 'ffprobe.exe'; $ffmpegExe = Join-Path $ffBin 'ffmpeg.exe'
$srcA = Join-Path $Root 'perf-results/task016/media/reg720_scene.mp4'

if (-not (Test-Path -LiteralPath $srcA)) { throw "missing synthetic input: $srcA" }
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace
if ($free -lt 25GB) { throw 'less than 25 GiB free: not measuring' }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$run = Join-Path $Root ("perf-results/task017/ui-run-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$clips = Join-Path $run 'clips'; $data = Join-Path $run 'data'; $outDir = $clips   # results go into the library folder: the library lists them after the save
New-Item -ItemType Directory -Path $clips, $data | Out-Null
Copy-Item -LiteralPath $srcA -Destination (Join-Path $clips 'reg720_scene.mp4')
$srcHash = (Get-FileHash -LiteralPath $srcA -Algorithm SHA256).Hash
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfUiResult([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host ("[{0}] {1} {2}" -f $Id, $Status, $Detail) }
function Wait-MfUi($win, [string]$Like, [string]$Type = '', [double]$Seconds = 10) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfUi $win $Like $Type; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }
    $null
}
function Get-MfUiTexts($win) {
    $names = foreach ($e in (Get-MfUiAll $win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }
    @($names)
}
function Set-MfUiTextAfter($win, [string]$Label, [string]$Value) {
    # the Edit node that follows the Text node named $Label
    $all = Get-MfUiAll $win
    for ($i = 0; $i -lt $all.Count - 1; $i++) {
        if ($all[$i].Current.Name -eq $Label) {
            for ($j = $i + 1; $j -lt [math]::Min($i + 4, $all.Count); $j++) {
                if ($all[$j].Current.ControlType.ProgrammaticName -eq 'ControlType.Edit') {
                    $pat = $null
                    if ($all[$j].TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pat)) { $pat.SetValue($Value); return $true }
                    $r = $all[$j].Current.BoundingRectangle
                    [MfInput]::Click([int]($r.X + 10), [int]($r.Y + $r.Height / 2)); Start-Sleep -Milliseconds 150
                    [System.Windows.Forms.SendKeys]::SendWait('^a'); [System.Windows.Forms.SendKeys]::SendWait($Value); return $true
                }
            }
        }
    }
    $false
}
function Select-MfUiCombo($win, [string]$AfterLabel, [string]$Item) {
    $all = Get-MfUiAll $win
    for ($i = 0; $i -lt $all.Count - 1; $i++) {
        if ($all[$i].Current.Name -eq $AfterLabel) {
            for ($j = $i + 1; $j -lt [math]::Min($i + 3, $all.Count); $j++) {
                if ($all[$j].Current.ControlType.ProgrammaticName -eq 'ControlType.ComboBox') {
                    $r = $all[$j].Current.BoundingRectangle
                    [MfInput]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)); Start-Sleep -Milliseconds 500
                    $it = Wait-MfUi $win "$Item*" '' 3
                    if ($it) { Invoke-MfUi $it | Out-Null; Start-Sleep -Milliseconds 400; return $true }
                    return $false
                }
            }
        }
    }
    $false
}
function Get-MfUiRangeCount($win) {
    $t = Get-MfUiTexts $win | Where-Object { $_ -match '^Zakresy: (\d+)' } | Select-Object -First 1
    if ($t -match '(\d+)') { [int]$Matches[1] } else { 0 }
}
function Get-MfUiTimelineRect($win) {
    # the timeline is the first element after the "Ponów" button that is wide and about 78 points tall
    $all = Get-MfUiAll $win
    $idx = -1; for ($i = 0; $i -lt $all.Count; $i++) { try { if ($all[$i].Current.Name -eq 'Ponów') { $idx = $i } } catch { continue } }
    if ($idx -lt 0) { return $null }
    for ($j = $idx + 1; $j -lt $all.Count; $j++) {
        try { $r = $all[$j].Current.BoundingRectangle; if ($r.Width -gt 250 -and $r.Height -gt 40 -and $r.Height -lt 140) { return $r } } catch { continue }
    }
    $null
}
function Add-MfUiRanges($win, [double[]]$Fractions) {
    # each range is DRAWN: press on an empty part of the band, drag to the right, release (Task 017; width 8 % of the timeline)
    $r = Get-MfUiTimelineRect $win
    if (-not $r) { return }
    $y = [int]($r.Y + 24 + ($r.Height - 30) / 2)
    foreach ($f in $Fractions) {
        $before = Get-MfUiRangeCount $win
        for ($try = 0; $try -lt 3; $try++) {
            [MfInput]::Drag([int]($r.X + $r.Width * $f), $y, [int]($r.X + $r.Width * ($f + 0.08)), $y, 14); Start-Sleep -Milliseconds 600
            if ((Get-MfUiRangeCount $win) -gt $before) { break }
        }
    }
}
function Get-MfUiProbe([string]$File) {
    $j = & $probeExe -v error -count_frames -show_streams -show_format -of json $File | ConvertFrom-Json
    $v = $j.streams | Where-Object codec_type -eq 'video' | Select-Object -First 1
    $dec = (& $ffmpegExe -hide_banner -nostdin -v error -i $File -f null - 2>&1 | Out-String).Trim()
    [pscustomobject]@{ container = $j.format.format_name; codec = $v.codec_name; width = [int]$v.width; height = [int]$v.height; frames = [int]$v.nb_read_frames
        audio = @($j.streams | Where-Object codec_type -eq 'audio').Count; bytes = (Get-Item -LiteralPath $File).Length; decode_clean = ($dec -eq '') }
}
function Start-MfUiExport($win, [string]$Name) {
    Set-MfUiTextAfter $win 'Nazwa:' $Name | Out-Null
    Set-MfUiTextAfter $win 'Folder:' $outDir | Out-Null
    Invoke-MfUi (Find-MfUi $win 'Wytnij i zapisz*' 'Button') | Out-Null
    $dlg = Wait-MfUi $win 'Co zostanie zapisane*' '' 6
    if (-not $dlg) { $dlg = Wait-MfUi $win 'Eksport — dokładnie*' '' 6 }
    $dlg
}
Add-Type -AssemblyName System.Windows.Forms
# Task 017-R: the window writes the exact request and the encoder command of every export here (MF_EXPORT_TRACE_DIR); replayed afterwards through mf-edittool
$traceDir = Join-Path $run 'trace'; New-Item -ItemType Directory -Path $traceDir | Out-Null
$env:MF_EXPORT_TRACE_DIR = $traceDir
$p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', $data, '--add-folder', $clips, '--ffmpeg-dir', $ffBin) -PassThru
Remove-Item Env:\MF_EXPORT_TRACE_DIR -ErrorAction SilentlyContinue
Start-Sleep -Seconds 5
try {
    $win = Get-MfUiRoot $p.Id
    if (-not $win) { Add-MfUiResult 'EXP-UI-R' 'BLOCKED' 'the window did not appear'; throw 'no window' }
    # 1. open the film in the editor
    # the grid is the LARGEST custom node (the folder tree arrows are small custom nodes too)
    $grid = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending)[0]
    $g = $grid.Current.BoundingRectangle
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 700
    Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
    $opened = Wait-MfUi $win 'Edytor zakresów' 'Text' 15
    $scanErr = Get-MfUiTexts $win | Where-Object { $_ -like 'Nie można otworzyć*' }
    Add-MfUiResult 'UI.open-editor' ($opened -and -not $scanErr ? 'PASS' : 'FAIL') "editor opened=$([bool]$opened) $($scanErr -join ' ')"
    # 2. disjoint ranges on the timeline
    Add-MfUiRanges $win @(0.12, 0.45, 0.8)
    $txt = Get-MfUiTexts $win
    $nRanges = if (($txt | Where-Object { $_ -match '^Zakresy: (\d+)' }) -match '(\d+)') { [int]$Matches[1] } else { 0 }
    $totalTxt = ($txt | Where-Object { $_ -like 'łączny czas wyniku*' } | Select-Object -First 1)
    $totalS = if ($totalTxt -match '(\d+):(\d+):(\d+\.\d+)') { [int]$Matches[1] * 3600 + [int]$Matches[2] * 60 + [double]$Matches[3] } else { 0 }
    Add-MfUiResult 'UI.ranges' (($nRanges -ge 2 -and $totalS -ge 3) ? 'PASS' : 'FAIL') "ranges DRAWN by dragging on the empty timeline=$nRanges total=$totalS s ($totalTxt)"
    if ($DumpRanges) {
        $vals = foreach ($e in (Get-MfUiAll $win)) {
            try {
                if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit') {
                    $pt = $null; if ($e.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pt) -and $pt.Current.Value -match '^\d+:\d\d:\d\d\.\d{3}$') { $pt.Current.Value }
                }
            } catch { continue }
        }
        Add-MfUiResult 'DUMP ranges' 'N/A' ("fields: " + (@($vals) -join ' '))
        throw [System.OperationCanceledException]::new('dump-ranges')
    }
    # EDT-UX: undo / redo of the real flow, zoom, fit
    Add-Type -AssemblyName System.Windows.Forms
    $r0 = Get-MfUiTimelineRect $win
    if ($r0) { [MfInput]::Click([int]($r0.X + 6), [int]($r0.Y + 8)); Start-Sleep -Milliseconds 300 }   # focus the timeline ruler strip (moves the playhead only)
    $nBefore = Get-MfUiRangeCount $win
    [System.Windows.Forms.SendKeys]::SendWait('^z'); Start-Sleep -Milliseconds 500
    $nUndo = Get-MfUiRangeCount $win
    [System.Windows.Forms.SendKeys]::SendWait('^y'); Start-Sleep -Milliseconds 500
    $nRedo = Get-MfUiRangeCount $win
    Add-MfUiResult 'EDT-UX undo-redo' (($nUndo -eq $nBefore - 1 -and $nRedo -eq $nBefore) ? 'PASS' : 'FAIL') "ranges before=$nBefore after undo=$nUndo after redo=$nRedo"
    Invoke-MfUi (Find-MfUi $win '＋' 'Button') | Out-Null; Start-Sleep -Milliseconds 500
    $zoomIn = [bool](Get-MfUiTexts $win | Where-Object { $_ -match '^×(?!1\.0$)\d' })
    Invoke-MfUi (Find-MfUi $win 'Dopasuj' 'Button') | Out-Null; Start-Sleep -Milliseconds 500
    $fit = [bool](Get-MfUiTexts $win | Where-Object { $_ -eq '×1.0' })
    $lenShown = [bool](Get-MfUiTexts $win | Where-Object { $_ -like 'długość klipu: *' })
    Add-MfUiResult 'EDT-UX zoom-fit' (($zoomIn -and $fit -and $lenShown) ? 'PASS' : 'FAIL') "zoomed in (x != 1.0)=$zoomIn, fit back to x1.0=$fit, clip length shown=$lenShown"
    # the track panel groups: preview (mute / solo / gain) apart from the result (include / bake gain)
    $solo = @(Get-MfUiAll $win | Where-Object { try { $_.Current.Name -eq 'solo' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.CheckBox' } catch { $false } }).Count
    $inc = @(Get-MfUiAll $win | Where-Object { try { $_.Current.Name -eq 'dołącz do pliku' } catch { $false } }).Count
    Add-MfUiResult 'EDT-UX track-panel' (($solo -ge 1 -and $inc -eq $solo) ? 'PASS' : 'FAIL') "tracks with solo=$solo, with 'include in the file'=$inc (names are never invented: 'Ścieżka N' only)"
    $expectFrames = [int][math]::Round($totalS * 30)
    # 3. export panel and the choices of the scenario
    Invoke-MfUi (Find-MfUi $win 'eksport (format*' 'RadioButton') | Out-Null; Start-Sleep -Seconds 2
    $steps = [ordered]@{}
    # the drop-down lists of the toolkit's combo boxes are not exposed in the accessibility tree (probed): the resolution and the rate are chosen with a preset button,
    # which fills the form (and must NOT start anything); the manual choices that follow then make the settings "własne"
    # Task 017: resolution and rate are radio groups (named controls), chosen one by one as a user does
    $steps['resolution radio 720p'] = Invoke-MfUi (Find-MfUi $win 'do 720p' 'RadioButton'); Start-Sleep -Milliseconds 300
    $steps['fps radio 30'] = Invoke-MfUi (Find-MfUi $win 'do 30 FPS*' 'RadioButton'); Start-Sleep -Milliseconds 300
    $steps['choosing does not start anything'] = -not [bool](Find-MfUi $win 'Anuluj zapis' 'Button')
    $steps['MKV'] = Invoke-MfUi (Find-MfUi $win 'MKV' 'RadioButton')
    $steps['HEVC'] = Invoke-MfUi (Find-MfUi $win 'HEVC + AAC' 'RadioButton')
    $steps['max size mode'] = Invoke-MfUi (Find-MfUi $win 'maksymalny rozmiar pliku*' 'RadioButton'); Start-Sleep -Milliseconds 500
    $steps['25 MB button'] = Invoke-MfUi (Find-MfUi $win '25 MB' 'Button')
    $steps['audio mix'] = Invoke-MfUi (Find-MfUi $win 'jeden miks' 'RadioButton')
    Start-Sleep -Milliseconds 500
    $steps['own settings after a manual change'] = ((Get-MfUiTexts $win | Where-Object { $_ -like 'Ustawienia:*' } | Select-Object -First 1) -like '*własne*')
    Add-MfUiResult 'UI.choices' (($steps.Values | Where-Object { -not $_ }).Count -eq 0 ? 'PASS' : 'FAIL') (($steps.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; ')
    if ($EditorOnly) { throw [System.OperationCanceledException]::new('editor-only') }
    # 4. start: the confirmation lists exactly what will be written
    $dlg = Start-MfUiExport $win 'ui-export'
    $dialogTexts = Get-MfUiTexts $win | Where-Object { $_ -match 'Format|Kodek|Rozdzielczość|Ścieżki audio|Tryb jakości|FPS|ui-export' }
    $dlgOk = $dlg -and (($dialogTexts -join ' ') -match 'MKV') -and (($dialogTexts -join ' ') -match 'HEVC') -and (($dialogTexts -join ' ') -match 'ui-export')
    Add-MfUiResult 'UI.confirm-dialog' ($dlgOk ? 'PASS' : 'FAIL') (($dialogTexts | Select-Object -First 8) -join ' | ')
    Invoke-MfUi (Find-MfUi $win 'Zapisz' 'Button') | Out-Null
    # 5. progress and the final message
    $sawProgress = $false; $final = $null
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $ExportWaitSeconds) {
        Start-Sleep -Milliseconds 250
        $t = Get-MfUiTexts $win
        if ($t | Where-Object { $_ -like 'plik 1 z *' }) { $sawProgress = $true }
        if (Find-MfUi $win 'Anuluj zapis' 'Button') { $sawProgress = $true }
        $final = $t | Where-Object { $_ -like 'Wyeksportowano*' -or $_ -like 'Nic nie opublikowano*' -or $_ -like 'Eksport nie powiódł*' } | Select-Object -First 1
        if ($final) { break }
    }
    $diagTexts = if ($final) { '' } else { (Get-MfUiTexts $win | Where-Object { $_ -match 'plik|Eksport|eksport|błąd|Błąd|nie |Kolejka|próba|Próba|MB' } | Select-Object -First 14) -join ' | ' }
    $file = Join-Path $outDir 'ui-export.mkv'
    $okFile = Test-Path -LiteralPath $file
    $pr = if ($okFile) { Get-MfUiProbe $file } else { $null }
    $fileOk = $okFile -and $pr.container -like '*matroska*' -and $pr.codec -eq 'hevc' -and $pr.height -le 720 -and $pr.audio -eq 1 -and $pr.bytes -le 25000000 -and $pr.decode_clean -and ($pr.frames -eq $expectFrames)
    Add-MfUiResult 'UI.export-result' (($final -like 'Wyeksportowano*' -and $fileOk) ? 'PASS' : 'FAIL') "waited=$([int]$sw.Elapsed.TotalSeconds) s; window texts without a final message: [$diagTexts]; message=[$final] progress seen=$sawProgress file: $($pr | ConvertTo-Json -Compress) expected frames=$expectFrames"
    # what the window PLANNED (trace of the first encoder attempt) against what the file contains
    $att = @(Get-ChildItem -LiteralPath $traceDir -Filter '*attempt-file0-*.txt' -ErrorAction SilentlyContinue | Sort-Object Name | Select-Object -First 1)
    $planned = if ($att.Count) { [int]((Get-Content -LiteralPath $att[0].FullName | Where-Object { $_ -like 'planned_video_frames=*' } | Select-Object -First 1) -replace 'planned_video_frames=', '') } else { -1 }
    Add-MfUiResult 'UI.plan-vs-file' (($planned -eq $expectFrames -and $pr -and $pr.frames -eq $planned) ? 'PASS' : 'FAIL') "frames: range table (window)=$expectFrames, plan handed to the encoder (trace)=$planned, decoded in the file=$($pr.frames); trace files=$(@(Get-ChildItem -LiteralPath $traceDir).Count)"
    if ($StopAfterExport) { throw [System.OperationCanceledException]::new('stop-after-export') }
    # 6. (moved to the end of the run: the library grid is behind the editor while it is open; see step 11)
    # 7. cancel a running export
    $dlg = Start-MfUiExport $win 'ui-cancel'
    Invoke-MfUi (Find-MfUi $win 'Zapisz' 'Button') | Out-Null
    $cancelBtn = Wait-MfUi $win 'Anuluj zapis' 'Button' 8
    $clicked = $false
    if ($cancelBtn) { $clicked = Invoke-MfUi $cancelBtn }
    $sw = [Diagnostics.Stopwatch]::StartNew(); $ended = $false
    while ($sw.Elapsed.TotalSeconds -lt 30) { Start-Sleep -Milliseconds 250; if (-not (Find-MfUi $win 'Anuluj zapis' 'Button')) { $ended = $true; break } }
    Start-Sleep -Milliseconds 800
    $msgs = Get-MfUiTexts $win | Where-Object { $_ -like 'Nic nie opublikowano*' -or $_ -like 'Wyeksportowano*' -or $_ -like 'Eksport nie powiódł*' -or $_ -like '*anulowan*' -or $_ -like '*przerwan*' }
    $leftNames = @(Get-ChildItem -LiteralPath $outDir -File | Where-Object { $_.Name -like 'ui-cancel*' })
    $tmp = @(Get-ChildItem -LiteralPath $outDir -Force | Where-Object { $_.Name -like '*.tmp*' -or $_.Name -like '*partial*' })
    $wasFast = ($msgs -join ' ') -like '*Wyeksportowano*'
    Add-MfUiResult 'UI.cancel' (($clicked -and $ended -and ($leftNames.Count -eq 0 -or $wasFast) -and $tmp.Count -eq 0) ? ($wasFast ? 'FAIL' : 'PASS') : 'FAIL') "cancel clicked=$clicked ended=$ended finished-before-cancel=$wasFast published files=$($leftNames.Count) temp files=$($tmp.Count) message=[$($msgs -join ' / ')]"
    # 8. the queue: a second export prepared while the first runs
    $dlg = Start-MfUiExport $win 'ui-q1'
    Invoke-MfUi (Find-MfUi $win 'Zapisz' 'Button') | Out-Null
    $null = Wait-MfUi $win 'Anuluj zapis' 'Button' 8
    $dlg2 = Start-MfUiExport $win 'ui-q2'
    $queueBtn = Find-MfUi $win 'Dodaj do kolejki*' 'Button'
    $queued = $false
    if ($queueBtn) { $queued = Invoke-MfUi $queueBtn }
    $sw = [Diagnostics.Stopwatch]::StartNew(); $sawQueue = $false; $done2 = $false; $maxEnc = 0
    while ($sw.Elapsed.TotalSeconds -lt 150) {
        Start-Sleep -Milliseconds 400
        $maxEnc = [math]::Max($maxEnc, @(Get-Process -Name ffmpeg -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$ffBin*" }).Count)
        $t = Get-MfUiTexts $win
        if ($t | Where-Object { $_ -like 'Kolejka eksportu*' }) { $sawQueue = $true }
        if ((Test-Path -LiteralPath (Join-Path $outDir 'ui-q2.mkv')) -and -not (Find-MfUi $win 'Anuluj zapis' 'Button')) { $done2 = $true; break }
    }
    $q1 = Test-Path -LiteralPath (Join-Path $outDir 'ui-q1.mkv'); $q2 = Test-Path -LiteralPath (Join-Path $outDir 'ui-q2.mkv')
    $labels = @(Get-MfUiTexts $win | Where-Object { $_ -match '^\[(gotowe|w toku|oczekuje|błąd|anulowano)\]$' })
    $qFramesOk = $true; foreach ($qn in 'ui-q1', 'ui-q2') { $qf = Join-Path $outDir "$qn.mkv"; if (Test-Path -LiteralPath $qf) { $qp = Get-MfUiProbe $qf; if (-not ($qp.frames -eq $expectFrames -and $qp.decode_clean)) { $qFramesOk = $false } } else { $qFramesOk = $false } }
    Add-MfUiResult 'UI.queue-one-active' (($maxEnc -le 1 -and $maxEnc -ge 1) ? 'PASS' : 'FAIL') "most encoder processes (ffmpeg of the pinned folder) at one time during the queue=$maxEnc (must be exactly one at a time)"
    Add-MfUiResult 'UI.queue-results' ($qFramesOk ? 'PASS' : 'FAIL') "both queued/running results have exactly $expectFrames pictures and decode without errors=$qFramesOk"
    Add-MfUiResult 'UI.queue' (($queued -and $sawQueue -and $q1 -and $q2 -and $done2) ? 'PASS' : 'FAIL') "queued while running=$queued queue list seen=$sawQueue first file=$q1 second file=$q2 statuses=[$($labels -join ',')]"
    # 9. a queue of three: cancel the PENDING job, then the ACTIVE one; whatever remains finishes. No false success, no unverified file.
    Start-Sleep -Seconds 1
    $clr = Find-MfUi $win 'Wyczyść zakończone' 'Button'; if ($clr) { Invoke-MfUi $clr | Out-Null; Start-Sleep -Milliseconds 500 }   # the finished jobs of the previous step are not part of this one
    Start-MfUiExport $win 'ui-q3' | Out-Null
    Invoke-MfUi (Find-MfUi $win 'Zapisz' 'Button') | Out-Null
    $null = Wait-MfUi $win 'Anuluj zapis' 'Button' 8
    foreach ($qn in 'ui-q4', 'ui-q5') { Start-MfUiExport $win $qn | Out-Null; $qb = Find-MfUi $win 'Dodaj do kolejki*' 'Button'; if ($qb) { Invoke-MfUi $qb | Out-Null }; Start-Sleep -Milliseconds 500 }
    $maxEnc3 = @(Get-Process -Name ffmpeg -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$ffBin*" }).Count
    $cancelBtns = @(Get-MfUiAll $win | Where-Object { try { $_.Current.Name -eq 'Anuluj' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Y })
    $pendingCancelled = $false
    if ($cancelBtns.Count -ge 2) { $pendingCancelled = Invoke-MfUi $cancelBtns[-1] }
    Start-Sleep -Milliseconds 800
    $activeBtn = Find-MfUi $win 'Anuluj zapis' 'Button'; $activeCancelled = $false
    if ($activeBtn) { $activeCancelled = Invoke-MfUi $activeBtn }
    $sw = [Diagnostics.Stopwatch]::StartNew(); $idle = $false
    while ($sw.Elapsed.TotalSeconds -lt 100) {
        Start-Sleep -Milliseconds 500
        $maxEnc3 = [math]::Max($maxEnc3, @(Get-Process -Name ffmpeg -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$ffBin*" }).Count)
        if (-not (Find-MfUi $win 'Anuluj zapis' 'Button') -and -not (Find-MfUi $win 'Anuluj' 'Button')) { Start-Sleep -Seconds 2; if (-not (Find-MfUi $win 'Anuluj zapis' 'Button')) { $idle = $true; break } }
    }
    Start-Sleep -Milliseconds 800
    $finalLabels = @(Get-MfUiTexts $win | Where-Object { $_ -match '^\[(gotowe|w toku|oczekuje|błąd|anulowano)\]$' })
    $pub = @('ui-q3', 'ui-q4', 'ui-q5' | Where-Object { Test-Path -LiteralPath (Join-Path $outDir "$_.mkv") })
    $pubOk = $true; foreach ($n3 in $pub) { $pp = Get-MfUiProbe (Join-Path $outDir "$n3.mkv"); if (-not ($pp.frames -eq $expectFrames -and $pp.decode_clean -and $pp.codec -eq 'hevc')) { $pubOk = $false } }
    $tmp3 = @(Get-ChildItem -LiteralPath $outDir -Force | Where-Object { $_.Name -like '*.tmp*' -or $_.Name -like '*.part*' -or $_.Name -like '*partial*' })
    # the queue list shows the QUEUED jobs (q4, q5); q3 was started directly with "Zapisz" and has its own message, so it is checked by its file only
    $nCancelled = @($finalLabels | Where-Object { $_ -eq '[anulowano]' }).Count; $nReady = @($finalLabels | Where-Object { $_ -eq '[gotowe]' }).Count
    $pub = @($pub | Where-Object { $_ -ne 'ui-q3' }); $q3File = Test-Path -LiteralPath (Join-Path $outDir 'ui-q3.mkv')
    $q5absent = -not (Test-Path -LiteralPath (Join-Path $outDir 'ui-q5.mkv'))
    # encoding takes ~3 s, so the active job may finish before the click lands (then the next job is the active one): the invariants are what is checked, not the race:
    # every [gotowe] has exactly one verified published file, every file belongs to a [gotowe] job, the cancelled pending job published nothing
    $noFalseSuccess = ($nReady -eq $pub.Count)
    Add-MfUiResult 'UI.queue-cancel' (($pendingCancelled -and $activeCancelled -and $idle -and $q5absent -and $pubOk -and $tmp3.Count -eq 0 -and $nCancelled -ge 1 -and $noFalseSuccess -and ($nReady + $nCancelled) -eq 2 -and $maxEnc3 -le 1) ? 'PASS' : 'FAIL') "pending cancelled=$pendingCancelled (its file absent=$q5absent); active cancelled=$activeCancelled; queue idle=$idle; statuses=[$($finalLabels -join ',')]; direct job ui-q3 published=$q3File; queued jobs published=[$($pub -join ',')] each exactly $expectFrames pictures and clean=$pubOk; temp files left=$($tmp3.Count); most encoders at once=$maxEnc3; no [gotowe] without a verified file=$noFalseSuccess"
    # 10. the stable playback path: an H.264 / MP4 export, then (11) both results are found in the library, opened and played
    $steps10 = [ordered]@{}
    $steps10['MP4'] = Invoke-MfUi (Find-MfUi $win 'MP4' 'RadioButton')
    $steps10['H.264'] = Invoke-MfUi (Find-MfUi $win 'H.264 + AAC' 'RadioButton'); Start-Sleep -Milliseconds 400
    $dlg = Start-MfUiExport $win 'ui-h264'
    Invoke-MfUi (Find-MfUi $win 'Zapisz' 'Button') | Out-Null
    $fin = $null; $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 120 -and -not $fin) { Start-Sleep -Milliseconds 400; $fin = Get-MfUiTexts $win | Where-Object { $_ -like 'Wyeksportowano*' -or $_ -like 'Nic nie opublikowano*' -or $_ -like 'Eksport nie powiódł*' } | Select-Object -First 1 }
    $h264File = Join-Path $outDir 'ui-h264.mp4'
    $ph = if (Test-Path -LiteralPath $h264File) { Get-MfUiProbe $h264File } else { $null }
    Add-MfUiResult 'UI.export-h264' (($fin -like 'Wyeksportowano*' -and $ph -and $ph.codec -eq 'h264' -and $ph.container -like '*mp4*' -and $ph.frames -eq $expectFrames -and $ph.decode_clean -and $ph.bytes -le 25000000) ? 'PASS' : 'FAIL') "choices=$(($steps10.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; '); message=[$fin]; file: $($ph | ConvertTo-Json -Compress); expected frames=$expectFrames"
    # 11. back to the library: find, select, open and play each result
    $closeEd = Find-MfUi $win 'Zamknij edytor' 'Button'; $edClosed = Invoke-MfUi $closeEd; Start-Sleep -Milliseconds 900
    $gridL = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)
    $gL = $gridL[0].Current.BoundingRectangle
    foreach ($item in @(@{ name = 'ui-h264'; id = 'UI.reopen-play-h264'; codec = 'h264'; experimental = $false }, @{ name = 'ui-export'; id = 'UI.reopen-play-hevc-experimental'; codec = 'hevc'; experimental = $true })) {
        $found = Set-MfUiTextAfter $win 'Szukaj:' $item.name; Start-Sleep -Milliseconds 1200
        $cnt = (Get-MfUiTexts $win | Where-Object { $_ -match 'klip.* w widoku' } | Select-Object -First 1)
        if ($item.experimental) { $cb = Find-MfUi $win 'Tryb eksperymentalny FFmpeg*' 'CheckBox'; if ($cb) { Invoke-MfUi $cb | Out-Null; Start-Sleep -Milliseconds 400 } }
        [MfInput]::Click([int]($gL.X + 90), [int]($gL.Y + 70)); Start-Sleep -Milliseconds 900
        $tt = Get-MfUiTexts $win
        $selected = [bool]($tt | Where-Object { $_ -like "$($item.name)*" })
        # "Otwórz klip" is disabled while a film is open (the film of the editor stays open in the player): close it first, as a user does
        $clx = Find-MfUi $win 'Zamknij' 'Button'; if ($clx -and $clx.Current.IsEnabled) { Invoke-MfUi $clx | Out-Null; Start-Sleep -Milliseconds 600 }
        $ob = Find-MfUi $win 'Otwórz klip' 'Button'; $openedP = $false; $playing = $false; $unsupported = $false; $playDiag = ""; $lenSeen = $false
        if ($ob) {
            Invoke-MfUi $ob | Out-Null
            # the player may still show the clip of the editor (45 s original) until the new file (9.2 s) is open: wait for its length
            $swo = [Diagnostics.Stopwatch]::StartNew(); $lenSeen = $false
            while ($swo.Elapsed.TotalSeconds -lt 10 -and -not $lenSeen) { Start-Sleep -Milliseconds 400; $lenSeen = [bool](@(Get-MfUiTexts $win | Where-Object { $_ -match "/ 0:0[89]\.\d" }).Count) }
            $unsupported = [bool](Get-MfUiTexts $win | Where-Object { $_ -like 'Kodek wideo*nie jest obsługiwany*' })
            $pl = Find-MfUi $win 'Odtwarzaj' 'Button'; $openedP = [bool]$pl -and -not $unsupported -and $lenSeen
            if ($openedP) {
                Invoke-MfUi $pl | Out-Null
                # the picture and the clock start after the first decoded pictures: wait up to 6 s for the button to turn into "Pauza" AND for the clock to move
                $swp = [Diagnostics.Stopwatch]::StartNew(); $pb = $null; $clockMoved = $false
                while ($swp.Elapsed.TotalSeconds -lt 6 -and -not ($pb -and $clockMoved)) {
                    Start-Sleep -Milliseconds 300
                    $pb = Find-MfUi $win 'Pauza' 'Button'
                    $clockMoved = [bool](@(Get-MfUiTexts $win | Where-Object { $_ -match '^0:0[1-9]\.\d / 0:' }).Count)
                }
                $playing = [bool]$pb -and $clockMoved
                $playDiag = "new clip length shown=$lenSeen; " + (Get-MfUiTexts $win | Where-Object { $_ -match '^\d:\d\d|^Odtwarzaj|^Pauza|koniec|Kodek|odtwarz|rror|łąd|^Stop$|FFmpeg|backend|podgląd' } | Select-Object -First 14) -join ' | '
                if ($pb) { Invoke-MfUi $pb | Out-Null }
            }
            $cl = Find-MfUi $win 'Zamknij' 'Button'; if ($cl) { Invoke-MfUi $cl | Out-Null; Start-Sleep -Milliseconds 500 }
        }
        Add-MfUiResult $item.id (($cnt -match '^1 ' -and $selected -and $openedP -and $playing) ? 'PASS' : 'FAIL') "editor closed=$edClosed; search found=$found; library says [$cnt] (the new clip is in the 'all folders' view); card selected=$selected; opened in the player=$openedP (codec message shown=$unsupported); playing (Pauza shown and the clock moved)=$playing [$playDiag]; experimental FFmpeg HEVC mode used=$($item.experimental)"
    }
    # 12. an HEVC SOURCE: the export is refused with a readable reason (second window, own data folder, one synthetic HEVC clip)
    if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); Start-Sleep -Seconds 2; if (-not $p.HasExited) { $p.Kill() } }
    $clips2 = Join-Path $run 'clips-hevc'; $data2 = Join-Path $run 'data-hevc'; New-Item -ItemType Directory -Path $clips2, $data2 | Out-Null
    $hevcSrc = Join-Path $Root 'perf-results/task017/l105/source/l105_hevc_src.mp4'
    Copy-Item -LiteralPath $hevcSrc -Destination $clips2
    $p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', $data2, '--add-folder', $clips2, '--ffmpeg-dir', $ffBin) -PassThru
    Start-Sleep -Seconds 5
    $win = Get-MfUiRoot $p.Id
    $grid2 = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)
    $g2 = $grid2[0].Current.BoundingRectangle
    [MfInput]::Click([int]($g2.X + 90), [int]($g2.Y + 70)); Start-Sleep -Milliseconds 700
    Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
    $openedH = Wait-MfUi $win 'Edytor zakresów' 'Text' 15
    Add-MfUiRanges $win @(0.2, 0.6)
    Invoke-MfUi (Find-MfUi $win 'eksport (format*' 'RadioButton') | Out-Null; Start-Sleep -Seconds 1
    # the parameters of the source file are probed in the background: until they are known the window says so ("poczekaj chwilę"); press again until it answers
    $msgH = $null; $sw = [Diagnostics.Stopwatch]::StartNew(); $sawWait = $false
    while ($sw.Elapsed.TotalSeconds -lt 20 -and -not $msgH) {
        Invoke-MfUi (Find-MfUi $win 'Wytnij i zapisz*' 'Button') | Out-Null; Start-Sleep -Milliseconds 1500
        $tH = Get-MfUiTexts $win
        if ($tH | Where-Object { $_ -like '*poczekaj chwilę*' }) { $sawWait = $true }
        $msgH = $tH | Where-Object { $_ -like 'Źródło nieobsługiwane*' } | Select-Object -First 1
    }
    $startedH = [bool](Find-MfUi $win 'Anuluj zapis' 'Button')
    Add-MfUiResult 'UI.hevc-source-message' (($openedH -and $msgH -and $msgH -like '*hevc*' -and $msgH -like '*H.264*' -and -not $startedH) ? 'PASS' : 'FAIL') "editor opened=$([bool]$openedH); first answer was 'wait a moment'=$sawWait; message=[$msgH]; an export started anyway=$startedH; files in the library folder=$(@(Get-ChildItem -LiteralPath $clips2 -File).Count) (must stay 1)"
} catch [System.OperationCanceledException] {
    Add-MfUiResult 'UI.export-flow' 'NOT RUN' 'not run in this pass (-EditorOnly): export, progress, cancel, queue and reopening the result need more of the UI time budget'
} catch {
    Add-MfUiResult 'EXP-UI-R.error' 'FAIL' "$($_.Exception.Message) at $($_.InvocationInfo.ScriptLineNumber) [$(($_.ScriptStackTrace -split "`n" | Select-Object -First 3) -join ' <- ')]"
} finally {
    if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); Start-Sleep -Seconds 2; if (-not $p.HasExited) { $p.Kill() } }
    Start-Sleep -Seconds 1
    $left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path -like "$ffBin*" -or $_.Path -like "$bin*") })
    $same = ((Get-FileHash -LiteralPath $srcA -Algorithm SHA256).Hash -eq $srcHash)
    Add-MfUiResult 'UI.cleanup' (($left.Count -eq 0 -and $same) ? 'PASS' : 'FAIL') "processes left=$($left.Count); source byte-identical=$same"
    [ordered]@{ task = 'task017'; group = 'ui'; bin_dir = $bin; generated = (Get-Date).ToString('o'); results = $results } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
    $full = [IO.Path]::GetFullPath($run)
    if ($full.StartsWith([IO.Path]::GetFullPath((Join-Path $Root 'perf-results/task017'))) -and (Split-Path -Leaf $full).StartsWith('ui-run-') -and -not $env:MF_KEEP_OUTPUTS) {
        Get-ChildItem -LiteralPath $full -Recurse -File -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.IsReadOnly = $false }
        Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue
    }
}
$bad = @($results | Where-Object { $_.status -notin 'PASS', 'N/A' }).Count
Write-Host "GROUP ui : $($results.Count) results, $bad not PASS"
exit $(if ($bad) { 1 } else { 0 })
