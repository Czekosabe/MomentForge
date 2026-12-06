#requires -Version 7.0
<#
.SYNOPSIS
  EXP-UI-R4 + NAV-01 (Task 017-S): ONE continuous real session of the real mf-library window on a SYNTHETIC library created here (private copies of one synthetic clip, an
  isolated data folder, the pinned LGPL FFmpeg folder). Own window only (Windows UI Automation of the program's own accessibility layer + mouse on this window); nothing of
  the owner's is read. Steps (criteria registered in docs/phases/LIBRARY_EDITOR_UX.md §12 before the first official run):
    1 open film A in the editor, draw three disjoint ranges, audio mix, 720p, 30 FPS, MP4+H.264, "maksymalny rozmiar" 25 MB, start the export
    2 watch the progress of the encode AND of the validation (percentage of the full decode), read the final message
    3 the file: independent ffprobe/ffmpeg — pictures decoded = packets = expected, decode clean, <= 25 MB, one audio track
    4 limited queue regression: one job runs, a second one waits, both results verified
    5 unsaved edit + "Otwórz wynik": the question appears; "stay" keeps the edit; "discard and open" opens exactly the verified result file
    6 play the result: start, middle and end (the clock moves, seeks land, the end is reached)
    7 NAV-01: "Otwórz klip" for another clip while a film is open and has no unsaved edit: closes the old film and opens the new one, which plays
    8 cancel during the ENCODE and cancel during the VALIDATION: nothing published, no temporary file left
    9 originals byte-identical, own processes ended
  A step that fails stays FAIL: it is never replaced by a separate run.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Out, [string]$Root = '', [int]$ExportWaitSeconds = 90)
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
if ([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace -lt 25GB) { throw 'less than 25 GiB free: not measuring' }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
Add-Type -AssemblyName System.Windows.Forms
$run = Join-Path $Root ("perf-results/task017s/ui-run-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$clips = Join-Path $run 'clips'; $data = Join-Path $run 'data'; $outDir = $clips
New-Item -ItemType Directory -Path $clips, $data | Out-Null
Copy-Item -LiteralPath $srcA -Destination (Join-Path $clips 'alpha_clip.mp4')
Copy-Item -LiteralPath $srcA -Destination (Join-Path $clips 'bravo_clip.mp4')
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
function Get-MfUiRangeCount($win) {
    $t = Get-MfUiTexts $win | Where-Object { $_ -match '^Zakresy: (\d+)' } | Select-Object -First 1
    if ($t -match '(\d+)') { [int]$Matches[1] } else { 0 }
}
function Get-MfUiTimelineRect($win) {
    $all = Get-MfUiAll $win
    $idx = -1; for ($i = 0; $i -lt $all.Count; $i++) { try { if ($all[$i].Current.Name -eq 'Ponów') { $idx = $i } } catch { continue } }
    if ($idx -lt 0) { return $null }
    for ($j = $idx + 1; $j -lt $all.Count; $j++) {
        try { $r = $all[$j].Current.BoundingRectangle; if ($r.Width -gt 250 -and $r.Height -gt 40 -and $r.Height -lt 140) { return $r } } catch { continue }
    }
    $null
}
function Add-MfUiRanges($win, [double[]]$Fractions) {
    $r = Get-MfUiTimelineRect $win
    if (-not $r) { return }
    $y = [int]($r.Y + 24 + ($r.Height - 30) / 2)
    foreach ($f in $Fractions) {
        $before = Get-MfUiRangeCount $win
        for ($try = 0; $try -lt 3; $try++) {
            [MfInput]::Drag([int]($r.X + $r.Width * $f), $y, [int]($r.X + $r.Width * ($f + 0.08)), $y, 14); Start-Sleep -Milliseconds 500
            if ((Get-MfUiRangeCount $win) -gt $before) { break }
        }
    }
}
function Get-MfUiProbe([string]$File) {
    $j = & $probeExe -v error -select_streams v:0 -count_frames -count_packets -show_streams -show_format -of json $File | ConvertFrom-Json
    $v = $j.streams | Select-Object -First 1
    $a = @(& $probeExe -v error -select_streams a -show_entries stream=codec_name -of csv=p=0 $File).Count
    $dec = (& $ffmpegExe -hide_banner -nostdin -v error -i $File -f null - 2>&1 | Out-String).Trim()
    [pscustomobject]@{ container = $j.format.format_name; codec = $v.codec_name; height = [int]$v.height; decoded = [int]$v.nb_read_frames; packets = [int]$v.nb_read_packets
        audio = $a; bytes = (Get-Item -LiteralPath $File).Length; decode_clean = ($dec -eq '') }
}
function Get-MfUiGrid($win) {
    (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending)[0]).Current.BoundingRectangle
}
function Select-MfUiClip($win, [string]$Name) {
    Set-MfUiTextAfter $win 'Szukaj:' $Name | Out-Null; Start-Sleep -Milliseconds 1100
    $g = Get-MfUiGrid $win
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 800
    [bool](Get-MfUiTexts $win | Where-Object { $_ -like "$Name*" })
}
function Set-MfUiExportChoices($win) {
    $s = [ordered]@{}
    Invoke-MfUi (Find-MfUi $win 'eksport (format*' 'RadioButton') | Out-Null; Start-Sleep -Seconds 1
    $s['720p'] = Invoke-MfUi (Find-MfUi $win 'do 720p' 'RadioButton'); Start-Sleep -Milliseconds 250
    $s['30fps'] = Invoke-MfUi (Find-MfUi $win 'do 30 FPS*' 'RadioButton'); Start-Sleep -Milliseconds 250
    $s['MP4'] = Invoke-MfUi (Find-MfUi $win 'MP4' 'RadioButton')
    $s['H264'] = Invoke-MfUi (Find-MfUi $win 'H.264 + AAC' 'RadioButton')
    $s['max size'] = Invoke-MfUi (Find-MfUi $win 'maksymalny rozmiar pliku*' 'RadioButton'); Start-Sleep -Milliseconds 400
    $s['25 MB'] = Invoke-MfUi (Find-MfUi $win '25 MB' 'Button')
    $s['audio mix'] = Invoke-MfUi (Find-MfUi $win 'jeden miks' 'RadioButton'); Start-Sleep -Milliseconds 400
    $s
}
function Start-MfUiExport($win, [string]$Name, [switch]$Queue) {
    Set-MfUiTextAfter $win 'Nazwa:' $Name | Out-Null
    Set-MfUiTextAfter $win 'Folder:' $outDir | Out-Null
    Invoke-MfUi (Find-MfUi $win 'Wytnij i zapisz*' 'Button') | Out-Null
    $dlg = Wait-MfUi $win 'Eksport — dokładnie*' '' 6
    if (-not $dlg) { $dlg = Wait-MfUi $win 'Co zostanie zapisane*' '' 6 }
    if ($Queue) { Invoke-MfUi (Find-MfUi $win 'Dodaj do kolejki*' 'Button') | Out-Null } else { Invoke-MfUi (Find-MfUi $win 'Zapisz' 'Button') | Out-Null }
    $dlg
}
function Wait-MfUiFinal($win, [double]$Seconds) {
    $sw = [Diagnostics.Stopwatch]::StartNew(); $sawEnc = $false; $sawVal = $false; $maxPct = -1; $final = $null
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
        Start-Sleep -Milliseconds 120
        $t = Get-MfUiTexts $win
        if ($t | Where-Object { $_ -like '*próba*' -or $_ -like 'plik 1 z *' }) { $sawEnc = $true }
        $v = $t | Where-Object { $_ -like '*sprawdzanie zapisanego pliku*' } | Select-Object -First 1
        if ($v) { $sawVal = $true; if ($v -match '(\d+)%') { $maxPct = [math]::Max($maxPct, [int]$Matches[1]) } }
        $final = $t | Where-Object { $_ -like 'Wyeksportowano*' -or $_ -like 'Nic nie opublikowano*' -or $_ -like 'Eksport nie powiódł*' } | Select-Object -First 1
        if ($final) { break }
    }
    [pscustomobject]@{ final = $final; sawEncode = $sawEnc; sawValidation = $sawVal; maxValidationPercent = $maxPct; seconds = [int]$sw.Elapsed.TotalSeconds }
}
function Get-MfUiClock($win) { ($null = $null); $t = Get-MfUiTexts $win | Where-Object { $_ -match '^\d+:\d\d\.\d / \d+:\d\d\.\d' } | Select-Object -First 1; $t }
function Get-MfUiClockSeconds([string]$Clock) { if ($Clock -and $Clock.Trim() -match '^(\d+):(\d\d\.\d)') { [int]$Matches[1] * 60 + [double]$Matches[2] } else { -1 } }
function Click-MfUiSeek($win, [double]$Fraction) {
    $sl = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Slider' -and $_.Current.BoundingRectangle.Width -gt 200 } catch { $false } })[0]
    if (-not $sl) { return $false }
    $r = $sl.Current.BoundingRectangle
    # press, a pause in which the program sees the pointer there (it handles input once per frame), release
    $x = [int]($r.X + 12 + ($r.Width - 24) * $Fraction); $y = [int]($r.Y + $r.Height / 2)
    [MfInput]::Drag($x, $y, $x + 1, $y, 2); Start-Sleep -Milliseconds 1200
    $true
}
$traceDir = Join-Path $run 'trace'; New-Item -ItemType Directory -Path $traceDir | Out-Null
$p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', $data, '--add-folder', $clips, '--ffmpeg-dir', $ffBin) -PassThru
Start-Sleep -Seconds 5
try {
    $win = Get-MfUiRoot $p.Id
    if (-not $win) { Add-MfUiResult 'EXP-UI-R4' 'BLOCKED' 'the window did not appear'; throw 'no window' }
    # 1. film A in the editor, three disjoint ranges, the choices, the export
    $sel = Select-MfUiClip $win 'alpha_clip'
    Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
    $opened = Wait-MfUi $win 'Edytor zakresów' 'Text' 15
    Add-MfUiRanges $win @(0.12, 0.45, 0.8)
    $txt = Get-MfUiTexts $win
    $nRanges = Get-MfUiRangeCount $win
    $totalTxt = ($txt | Where-Object { $_ -like 'łączny czas wyniku*' } | Select-Object -First 1)
    $totalS = if ($totalTxt -match '(\d+):(\d+):(\d+\.\d+)') { [int]$Matches[1] * 3600 + [int]$Matches[2] * 60 + [double]$Matches[3] } else { 0 }
    $expectFrames = [int][math]::Round($totalS * 30)
    Add-MfUiResult 'R4.1 open+ranges' (($sel -and $opened -and $nRanges -ge 3 -and $totalS -ge 3) ? 'PASS' : 'FAIL') "card selected=$sel editor=$([bool]$opened) ranges drawn=$nRanges total=$totalS s expected pictures=$expectFrames"
    $ch = Set-MfUiExportChoices $win
    Add-MfUiResult 'R4.1 choices' (($ch.Values | Where-Object { -not $_ }).Count -eq 0 ? 'PASS' : 'FAIL') (($ch.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; ')
    Start-MfUiExport $win 'r4-main' | Out-Null
    $w1 = Wait-MfUiFinal $win $ExportWaitSeconds
    $fileMain = Join-Path $outDir 'r4-main.mp4'
    $pr = if (Test-Path -LiteralPath $fileMain) { Get-MfUiProbe $fileMain } else { $null }
    $fileOk = $pr -and $pr.container -like '*mp4*' -and $pr.codec -eq 'h264' -and $pr.height -le 720 -and $pr.audio -eq 1 -and $pr.bytes -le 25000000 -and $pr.decode_clean -and $pr.decoded -eq $expectFrames -and $pr.packets -eq $pr.decoded
    Add-MfUiResult 'R4.2 progress' (($w1.sawEncode -and $w1.sawValidation) ? 'PASS' : 'FAIL') "encode progress seen=$($w1.sawEncode); validation (full decode) shown=$($w1.sawValidation) highest percent read=$($w1.maxValidationPercent)"
    Add-MfUiResult 'R4.3 output' (($w1.final -like 'Wyeksportowano*' -and $fileOk) ? 'PASS' : 'FAIL') "message=[$($w1.final)] in $($w1.seconds) s; file: $($pr | ConvertTo-Json -Compress); expected pictures=$expectFrames (packets = decoded pictures required)"
    # 4. limited queue regression: one runs, one waits
    Start-MfUiExport $win 'r4-q1' | Out-Null
    $null = Wait-MfUi $win 'Anuluj zapis' 'Button' 8
    Start-MfUiExport $win 'r4-q2' -Queue | Out-Null
    $maxEnc = 0; $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 90) {
        Start-Sleep -Milliseconds 300
        $maxEnc = [math]::Max($maxEnc, @(Get-Process -Name ffmpeg, mf-mediahelper -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$ffBin*" -or $_.Path -like "$bin*" }).Count)
        if ((Test-Path -LiteralPath (Join-Path $outDir 'r4-q2.mp4')) -and -not (Find-MfUi $win 'Anuluj zapis' 'Button')) { break }
    }
    $qOk = $true; foreach ($qn in 'r4-q1', 'r4-q2') { $qf = Join-Path $outDir "$qn.mp4"; if (Test-Path -LiteralPath $qf) { $qp = Get-MfUiProbe $qf; if (-not ($qp.decoded -eq $expectFrames -and $qp.packets -eq $qp.decoded -and $qp.decode_clean)) { $qOk = $false } } else { $qOk = $false } }
    Add-MfUiResult 'R4.4 queue' ($qOk ? 'PASS' : 'FAIL') "both queue results exist with exactly $expectFrames pictures (decoded = packets) and decode clean=$qOk; most helper/encoder processes at a time=$maxEnc"
    # 5. unsaved edit + "Otwórz wynik"
    $btn = Wait-MfUi $win 'Otwórz wynik: r4-q2.mp4' 'Button' 5
    if (-not $btn) { $btn = Find-MfUi $win 'Otwórz wynik:*' 'Button' }
    $btnName = if ($btn) { $btn.Current.Name } else { '' }
    $nSaved = Get-MfUiRangeCount $win
    Add-MfUiRanges $win @(0.62)
    $editHow = 'a range drawn on the timeline'
    if ((Get-MfUiRangeCount $win) -eq $nSaved) {
        # the drawing did not change the document: undo is an edit as well (focus the ruler strip first, as in the editor checks)
        $r0 = Get-MfUiTimelineRect $win
        if ($r0) { [MfInput]::Click([int]($r0.X + 6), [int]($r0.Y + 8)); Start-Sleep -Milliseconds 300 }
        [System.Windows.Forms.SendKeys]::SendWait('^z'); Start-Sleep -Milliseconds 600
        $editHow = 'undo of the last range'
    }
    $nUnsaved = Get-MfUiRangeCount $win
    $btn = Find-MfUi $win 'Otwórz wynik:*' 'Button'
    $btnName = if ($btn) { $btn.Current.Name } else { $btnName }
    if ($btn) { Invoke-MfUi $btn | Out-Null }
    $dlg = Wait-MfUi $win 'Niezapisane zmiany*' '' 5
    $stayBtn = Find-MfUi $win 'Zostań przy bieżącym filmie' 'Button'
    $dlgShown = [bool]($dlg -and $stayBtn)
    if ($stayBtn) { Invoke-MfUi $stayBtn | Out-Null; Start-Sleep -Milliseconds 600 }
    $stillOpen = [bool](Find-MfUi $win 'Edytor zakresów' 'Text') -and ((Get-MfUiRangeCount $win) -eq $nUnsaved) -and -not (Find-MfUi $win 'Zostań przy bieżącym filmie' 'Button')
    Add-MfUiResult 'R4.5 unsaved-stay' (($dlgShown -and $stillOpen -and $nUnsaved -ne $nSaved) ? 'PASS' : 'FAIL') "result button=[$btnName]; unsaved edit made by: $editHow (ranges $nSaved -> $nUnsaved); question shown=$dlgShown; after 'stay' the editor is still open with $nUnsaved ranges=$stillOpen"
    $btn = Find-MfUi $win 'Otwórz wynik:*' 'Button'
    if ($btn) { Invoke-MfUi $btn | Out-Null }
    $null = Wait-MfUi $win 'Niezapisane zmiany*' '' 5
    $disc = Find-MfUi $win 'Odrzuć zmiany i otwórz' 'Button'
    $discClicked = if ($disc) { Invoke-MfUi $disc } else { $false }
    $swo = [Diagnostics.Stopwatch]::StartNew(); $lenSeen = $false; $edClosed = $false
    while ($swo.Elapsed.TotalSeconds -lt 10 -and -not ($lenSeen -and $edClosed)) {
        Start-Sleep -Milliseconds 400
        $lenSeen = [bool](@(Get-MfUiTexts $win | Where-Object { $_ -match '/ 0:0[89]\.\d' }).Count)
        $edClosed = -not (Find-MfUi $win 'Edytor zakresów' 'Text')
    }
    Add-MfUiResult 'R4.5 unsaved-discard-open-result' (($discClicked -and $lenSeen -and $edClosed) ? 'PASS' : 'FAIL') "'discard and open' clicked=$discClicked; the player shows the verified result (length about 9 s)=$lenSeen; the editor of the old film closed=$edClosed"
    # 6. play the result: start, middle, end
    $pl = Wait-MfUi $win 'Odtwarzaj' 'Button' 5
    $moved = $false; $c0 = Get-MfUiClock $win
    if ($pl) {
        Invoke-MfUi $pl | Out-Null; Start-Sleep -Milliseconds 1500
        $c1 = Get-MfUiClock $win; $moved = (Get-MfUiClockSeconds $c1) -gt 0.3
        $pb = Find-MfUi $win 'Pauza' 'Button'; if ($pb) { Invoke-MfUi $pb | Out-Null }
    }
    $okMid = Click-MfUiSeek $win 0.5; $cm = Get-MfUiClock $win
    $okEnd = Click-MfUiSeek $win 0.985; $ce = Get-MfUiClock $win
    $pl2 = Find-MfUi $win 'Odtwarzaj' 'Button'; if ($pl2 -and $pl2.Current.IsEnabled) { Invoke-MfUi $pl2 | Out-Null }
    $swe = [Diagnostics.Stopwatch]::StartNew(); $ended = $false
    while ($swe.Elapsed.TotalSeconds -lt 6 -and -not $ended) { Start-Sleep -Milliseconds 300; $ended = [bool](Find-MfUi $win 'Od początku' 'Button') }
    $mid = Get-MfUiClockSeconds $cm; $end = Get-MfUiClockSeconds $ce
    Add-MfUiResult 'R4.6 play-start-middle-end' (($pl -and $moved -and $mid -gt 3.5 -and $mid -lt 6 -and $end -gt 8 -and $ended) ? 'PASS' : 'FAIL') "start: clock moved=$moved ($c0 -> $c1); middle seek=$okMid clock=[$cm]; near the end seek=$okEnd clock=[$ce]; the end was reached ('Od początku' shown)=$ended"
    # 7. NAV-01: another clip while a film is open and has no unsaved edit
    $selB = Select-MfUiClip $win 'bravo_clip'
    $ob = Find-MfUi $win 'Otwórz klip' 'Button'
    $obEnabled = [bool]($ob -and $ob.Current.IsEnabled)
    if ($ob) { Invoke-MfUi $ob | Out-Null }
    $swn = [Diagnostics.Stopwatch]::StartNew(); $len45 = $false
    while ($swn.Elapsed.TotalSeconds -lt 10 -and -not $len45) { Start-Sleep -Milliseconds 400; $len45 = [bool](@(Get-MfUiTexts $win | Where-Object { $_ -match '/ 0:4[0-9]\.\d' }).Count) }
    $pl3 = Find-MfUi $win 'Odtwarzaj' 'Button'; $played = $false
    if ($pl3) { Invoke-MfUi $pl3 | Out-Null; Start-Sleep -Milliseconds 1500; $played = (Get-MfUiClockSeconds (Get-MfUiClock $win)) -gt 0.3; $pb3 = Find-MfUi $win 'Pauza' 'Button'; if ($pb3) { Invoke-MfUi $pb3 | Out-Null } }
    Add-MfUiResult 'NAV-01 open-other-clip' (($selB -and $obEnabled -and $len45 -and $played) ? 'PASS' : 'FAIL') "second clip selected=$selB; 'Otwórz klip' enabled while another film was open=$obEnabled; the new film (45 s) replaced the old one=$len45; it plays=$played"
    # 8. cancel during the ENCODE and during the VALIDATION (a longer film: ten ranges)
    $clx = Find-MfUi $win 'Zamknij' 'Button'; if ($clx -and $clx.Current.IsEnabled) { Invoke-MfUi $clx | Out-Null; Start-Sleep -Milliseconds 500 }
    $selA = Select-MfUiClip $win 'alpha_clip'
    Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
    $null = Wait-MfUi $win 'Edytor zakresów' 'Text' 15
    Add-MfUiRanges $win @(0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9)
    $n10 = Get-MfUiRangeCount $win
    $null = Set-MfUiExportChoices $win
    Start-MfUiExport $win 'r4-cancel-enc' | Out-Null
    $cb = Wait-MfUi $win 'Anuluj zapis' 'Button' 8; Start-Sleep -Milliseconds 700
    $clicked = if ($cb) { Invoke-MfUi $cb } else { $false }
    $swc = [Diagnostics.Stopwatch]::StartNew(); $ended = $false
    while ($swc.Elapsed.TotalSeconds -lt 30) { Start-Sleep -Milliseconds 250; if (-not (Find-MfUi $win 'Anuluj zapis' 'Button')) { $ended = $true; break } }
    Start-Sleep -Milliseconds 700
    $left = @(Get-ChildItem -LiteralPath $outDir -Force | Where-Object { $_.Name -like 'r4-cancel-enc*' -or $_.Name -like '*.part*' -or $_.Name -like '*.tmp*' })
    Add-MfUiResult 'R4.8 cancel-encode' (($n10 -ge 8 -and $clicked -and $ended -and $left.Count -eq 0) ? 'PASS' : 'FAIL') "ranges=$n10; cancel clicked during the encode=$clicked; save ended=$ended; published or temporary files left=$($left.Count) [$(($left | ForEach-Object Name) -join ',')]"
    Start-MfUiExport $win 'r4-cancel-val' | Out-Null
    $swv = [Diagnostics.Stopwatch]::StartNew(); $inVal = $false; $pctSeen = -1
    while ($swv.Elapsed.TotalSeconds -lt 60 -and -not $inVal) { Start-Sleep -Milliseconds 120; $vt = Get-MfUiTexts $win | Where-Object { $_ -like '*sprawdzanie zapisanego pliku*' } | Select-Object -First 1; if ($vt) { $inVal = $true; if ($vt -match '(\d+)%') { $pctSeen = [int]$Matches[1] } } }
    $clickedV = $false; if ($inVal) { $cb2 = Find-MfUi $win 'Anuluj zapis' 'Button'; if ($cb2) { $clickedV = Invoke-MfUi $cb2 } }
    $swc = [Diagnostics.Stopwatch]::StartNew(); $ended2 = $false
    while ($swc.Elapsed.TotalSeconds -lt 40) { Start-Sleep -Milliseconds 250; if (-not (Find-MfUi $win 'Anuluj zapis' 'Button')) { $ended2 = $true; break } }
    Start-Sleep -Milliseconds 700
    $msgV = (Get-MfUiTexts $win | Where-Object { $_ -like 'Nic nie opublikowano*' -or $_ -like 'Wyeksportowano*' -or $_ -like 'Eksport nie powiódł*' -or $_ -like '*anulowan*' } | Select-Object -First 1)
    $leftV = @(Get-ChildItem -LiteralPath $outDir -Force | Where-Object { $_.Name -like 'r4-cancel-val*' -or $_.Name -like '*.part*' -or $_.Name -like '*.tmp*' })
    $published = @(Get-ChildItem -LiteralPath $outDir -File | Where-Object { $_.Name -like 'r4-cancel-val*' }).Count
    $msgAll = (Get-MfUiTexts $win | Where-Object { $_ -match 'nul|rzerw|opublik|Zapis|Eksport|zako' } | Select-Object -First 6) -join ' | '
    $msgText = [string]$msgAll
    $cvOk = ($clickedV -eq $true) -and ($ended2 -eq $true) -and ($leftV.Count -eq 0) -and ($published -eq 0) -and -not ($msgText -like '*Wyeksportowano*') -and ($msgText -match 'nul')
    $cvStatus = if (-not $inVal) { 'NOT RUN' } elseif ($cvOk) { 'PASS' } else { 'FAIL' }
    Add-MfUiResult 'R4.8 cancel-validation' $cvStatus "validation phase seen in the window=$inVal ($pctSeen % read); cancel clicked during it=$clickedV; save ended=$ended2; message=[$msgV]; texts=[$msgAll]; published=$published; files left=$($leftV.Count) [$(($leftV | ForEach-Object Name) -join ',')]$(if (-not $inVal) { ' (the validation was not caught by the polling: not counted as PASS)' })"
} catch {
    Add-MfUiResult 'R4.error' 'FAIL' "$($_.Exception.Message) at $($_.InvocationInfo.ScriptLineNumber) [$(($_.ScriptStackTrace -split "`n" | Select-Object -First 3) -join ' <- ')]"
} finally {
    if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); Start-Sleep -Seconds 2; if (-not $p.HasExited) { $p.Kill() } }
    Start-Sleep -Seconds 1
    $left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path -like "$ffBin*" -or $_.Path -like "$bin*") })
    $same = ((Get-FileHash -LiteralPath $srcA -Algorithm SHA256).Hash -eq $srcHash) -and ((Get-FileHash -LiteralPath (Join-Path $clips 'alpha_clip.mp4') -Algorithm SHA256).Hash -eq $srcHash) -and ((Get-FileHash -LiteralPath (Join-Path $clips 'bravo_clip.mp4') -Algorithm SHA256).Hash -eq $srcHash)
    Add-MfUiResult 'R4.9 cleanup' (($left.Count -eq 0 -and $same) ? 'PASS' : 'FAIL') "processes left=$($left.Count); the source and both library copies byte-identical=$same"
    [ordered]@{ task = 'task017s'; group = 'ui'; bin_dir = $bin; generated = (Get-Date).ToString('o'); results = $results } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
    $full = [IO.Path]::GetFullPath($run)
    if ($full.StartsWith([IO.Path]::GetFullPath((Join-Path $Root 'perf-results/task017s'))) -and (Split-Path -Leaf $full).StartsWith('ui-run-') -and -not $env:MF_KEEP_OUTPUTS) {
        Get-ChildItem -LiteralPath $full -Recurse -File -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.IsReadOnly = $false }
        Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue
    }
}
$bad = @($results | Where-Object { $_.status -notin 'PASS', 'N/A' }).Count
Write-Host "GROUP ui : $($results.Count) results, $bad not PASS"
exit $(if ($bad) { 1 } else { 0 })
