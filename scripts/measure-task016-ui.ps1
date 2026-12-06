#requires -Version 7.0
<#
.SYNOPSIS
  EXP-UI-R (Task 016, Phase 05-B): a REAL interaction with the export panel of the real mf-library window, on a SYNTHETIC library created here (a private copy of one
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
$probeExe = Join-Path $ffBin 'ffprobe.exe'; $ffmpegExe = Join-Path $ffBin 'ffmpeg.exe'
$srcA = Join-Path $Root 'perf-results/task016/media/reg720_scene.mp4'
if (-not (Test-Path -LiteralPath $srcA)) { throw "missing synthetic input: $srcA" }
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace
if ($free -lt 25GB) { throw 'less than 25 GiB free: not measuring' }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$run = Join-Path $Root ("perf-results/task016/ui-run-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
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
function Add-MfUiRanges($win, [double[]]$Fractions) {
    $all = Get-MfUiAll $win
    $idx = 0; for ($i = 0; $i -lt $all.Count; $i++) { if ($all[$i].Current.Name -eq 'Ponów') { $idx = $i } }
    $r = $all[$idx + 1].Current.BoundingRectangle
    foreach ($f in $Fractions) {
        # a click on the timeline moves the cursor; the range is added at the cursor. Retried until the count of ranges really grows.
        $before = Get-MfUiRangeCount $win
        for ($try = 0; $try -lt 4; $try++) {
            [MfInput]::Click([int]($r.X + $r.Width * $f), [int]($r.Y + $r.Height / 2)); Start-Sleep -Milliseconds 500
            Invoke-MfUi (Find-MfUi $win 'Dodaj zakres w kursorze*' 'Button') | Out-Null; Start-Sleep -Milliseconds 600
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
$p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', $data, '--add-folder', $clips, '--ffmpeg-dir', $ffBin) -PassThru
Start-Sleep -Seconds 5
try {
    $win = Get-MfUiRoot $p.Id
    if (-not $win) { Add-MfUiResult 'EXP-UI-R' 'BLOCKED' 'the window did not appear'; throw 'no window' }
    # 1. open the film in the editor
    $grid = @(Get-MfUiAll $win | Where-Object { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' })[0]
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
    Add-MfUiResult 'UI.ranges' (($nRanges -ge 2 -and $totalS -ge 9) ? 'PASS' : 'FAIL') "ranges=$nRanges total=$totalS s ($totalTxt)"
    $expectFrames = [int][math]::Round($totalS * 30)
    # 3. export panel and the choices of the scenario
    Invoke-MfUi (Find-MfUi $win 'eksport (format*' 'RadioButton') | Out-Null; Start-Sleep -Seconds 2
    $steps = [ordered]@{}
    # the drop-down lists of the toolkit's combo boxes are not exposed in the accessibility tree (probed): the resolution and the rate are chosen with a preset button,
    # which fills the form (and must NOT start anything); the manual choices that follow then make the settings "własne"
    $steps['preset 720p30'] = Invoke-MfUi (Find-MfUi $win '720p30' 'Button'); Start-Sleep -Milliseconds 500
    $labelAfterPreset = (Get-MfUiTexts $win | Where-Object { $_ -like 'Ustawienia:*' } | Select-Object -First 1)
    $startedByPreset = [bool](Find-MfUi $win 'Anuluj zapis' 'Button')
    $steps['preset only fills the form'] = ($labelAfterPreset -like '*720p30*') -and -not $startedByPreset
    $steps['MKV'] = Invoke-MfUi (Find-MfUi $win 'MKV' 'RadioButton')
    $steps['HEVC'] = Invoke-MfUi (Find-MfUi $win 'HEVC + AAC' 'RadioButton')
    $steps['max size mode'] = Invoke-MfUi (Find-MfUi $win 'maksymalny rozmiar pliku*' 'RadioButton'); Start-Sleep -Milliseconds 500
    $steps['25 MB button'] = Invoke-MfUi (Find-MfUi $win '25 MB' 'Button')
    $steps['audio mix'] = Invoke-MfUi (Find-MfUi $win 'jeden miks' 'RadioButton')
    Start-Sleep -Milliseconds 500
    $steps['own settings after a manual change'] = ((Get-MfUiTexts $win | Where-Object { $_ -like 'Ustawienia:*' } | Select-Object -First 1) -like '*własne*')
    Add-MfUiResult 'UI.choices' (($steps.Values | Where-Object { -not $_ }).Count -eq 0 ? 'PASS' : 'FAIL') (($steps.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; ')
    # 4. start: the confirmation lists exactly what will be written
    $dlg = Start-MfUiExport $win 'ui-export'
    $dialogTexts = Get-MfUiTexts $win | Where-Object { $_ -match 'Format|Kodek|Rozdzielczość|Ścieżki audio|Tryb jakości|FPS|ui-export' }
    $dlgOk = $dlg -and (($dialogTexts -join ' ') -match 'MKV') -and (($dialogTexts -join ' ') -match 'HEVC') -and (($dialogTexts -join ' ') -match 'ui-export')
    Add-MfUiResult 'UI.confirm-dialog' ($dlgOk ? 'PASS' : 'FAIL') (($dialogTexts | Select-Object -First 8) -join ' | ')
    Invoke-MfUi (Find-MfUi $win 'Zapisz' 'Button') | Out-Null
    # 5. progress and the final message
    $sawProgress = $false; $final = $null
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 120) {
        Start-Sleep -Milliseconds 250
        $t = Get-MfUiTexts $win
        if ($t | Where-Object { $_ -like 'plik 1 z *' }) { $sawProgress = $true }
        if (Find-MfUi $win 'Anuluj zapis' 'Button') { $sawProgress = $true }
        $final = $t | Where-Object { $_ -like 'Wyeksportowano*' -or $_ -like 'Nic nie opublikowano*' -or $_ -like 'Eksport nie powiódł*' } | Select-Object -First 1
        if ($final) { break }
    }
    $file = Join-Path $outDir 'ui-export.mkv'
    $okFile = Test-Path -LiteralPath $file
    $pr = if ($okFile) { Get-MfUiProbe $file } else { $null }
    $fileOk = $okFile -and $pr.container -like '*matroska*' -and $pr.codec -eq 'hevc' -and $pr.height -le 720 -and $pr.audio -eq 1 -and $pr.bytes -le 25000000 -and $pr.decode_clean -and [math]::Abs($pr.frames - $expectFrames) -le 1
    Add-MfUiResult 'UI.export-result' (($final -like 'Wyeksportowano*' -and $fileOk) ? 'PASS' : 'FAIL') "message=[$final] progress seen=$sawProgress file: $($pr | ConvertTo-Json -Compress) expected frames=$expectFrames"
    # 6. the result is in the library and opens
    Start-Sleep -Seconds 2
    $count = (Get-MfUiTexts $win | Where-Object { $_ -match 'klip.* w widoku' } | Select-Object -First 1)
    # select the new clip (its card is one of the first two) and read its facts from the detail panel
    $detail = $null
    # the library's own search box narrows the view to the new clip, whose card is then the first one (same place as the first click of this run)
    $diag = "search set=$(Set-MfUiTextAfter $win 'Szukaj:' 'ui-export')"; Start-Sleep -Milliseconds 900
    foreach ($dx in 90) {
        [MfInput]::Click([int]($g.X + $dx), [int]($g.Y + 70)); Start-Sleep -Milliseconds 700
        $tt = Get-MfUiTexts $win
        if ($tt | Where-Object { $_ -like 'ui-export*' }) {
            $iv = [array]::IndexOf($tt, 'Wideo')
            $ik = [array]::IndexOf($tt, 'Kontener')
            $detail = "Wideo: $(if ($iv -ge 0) { $tt[$iv + 1] }); Kontener: $(if ($ik -ge 0) { $tt[$ik + 1] })"
            break
        }
    }
    if ($detail) { Invoke-MfUi (Find-MfUi $win 'Otwórz klip' 'Button') | Out-Null; Start-Sleep -Seconds 2 }
    # the player shows the length of the result (15 s of ranges), not of the 45 s original
    $opened2 = [bool](@(Get-MfUiTexts $win | Where-Object { $_ -match '/ 0:15' }).Count)
    # PASS only when the result was listed AND selected AND opened in the player through the window; "listed" alone is reported as NOT RUN (partial), never as PASS
    $reopenStatus = if ($count -match '^2 ' -and $detail -match 'hevc' -and $opened2) { 'PASS' } elseif ($count -match '^2 ') { 'NOT RUN' } else { 'FAIL' }
    Add-MfUiResult 'UI.reopen-result' $reopenStatus "library says: [$count]; new clip selected, detail=[$detail] ($diag; names seen: $((Get-MfUiTexts $win | Where-Object { $_ -like '*.mp4' -or $_ -like '*.mkv' }) -join ', ')); opened in the player=$opened2"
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
    $sw = [Diagnostics.Stopwatch]::StartNew(); $sawQueue = $false; $done2 = $false
    while ($sw.Elapsed.TotalSeconds -lt 150) {
        Start-Sleep -Milliseconds 400
        $t = Get-MfUiTexts $win
        if ($t | Where-Object { $_ -like 'Kolejka eksportu*' }) { $sawQueue = $true }
        if ((Test-Path -LiteralPath (Join-Path $outDir 'ui-q2.mkv')) -and -not (Find-MfUi $win 'Anuluj zapis' 'Button')) { $done2 = $true; break }
    }
    $q1 = Test-Path -LiteralPath (Join-Path $outDir 'ui-q1.mkv'); $q2 = Test-Path -LiteralPath (Join-Path $outDir 'ui-q2.mkv')
    $labels = @(Get-MfUiTexts $win | Where-Object { $_ -match '^\[(gotowe|w toku|oczekuje|błąd|anulowano)\]$' })
    Add-MfUiResult 'UI.queue' (($queued -and $sawQueue -and $q1 -and $q2 -and $done2) ? 'PASS' : 'FAIL') "queued while running=$queued queue list seen=$sawQueue first file=$q1 second file=$q2 statuses=[$($labels -join ',')]"
} catch {
    Add-MfUiResult 'EXP-UI-R.error' 'FAIL' "$($_.Exception.Message) at $($_.InvocationInfo.ScriptLineNumber)"
} finally {
    if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); Start-Sleep -Seconds 2; if (-not $p.HasExited) { $p.Kill() } }
    Start-Sleep -Seconds 1
    $left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path -like "$ffBin*" -or $_.Path -like "$bin*") })
    $same = ((Get-FileHash -LiteralPath $srcA -Algorithm SHA256).Hash -eq $srcHash)
    Add-MfUiResult 'UI.cleanup' (($left.Count -eq 0 -and $same) ? 'PASS' : 'FAIL') "processes left=$($left.Count); source byte-identical=$same"
    [ordered]@{ task = 'task016'; group = 'ui'; bin_dir = $bin; generated = (Get-Date).ToString('o'); results = $results } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
    $full = [IO.Path]::GetFullPath($run)
    if ($full.StartsWith([IO.Path]::GetFullPath((Join-Path $Root 'perf-results/task016'))) -and (Split-Path -Leaf $full).StartsWith('ui-run-') -and -not $env:MF_KEEP_OUTPUTS) {
        Get-ChildItem -LiteralPath $full -Recurse -File -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.IsReadOnly = $false }
        Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue
    }
}
$bad = @($results | Where-Object { $_.status -notin 'PASS', 'N/A' }).Count
Write-Host "GROUP ui : $($results.Count) results, $bad not PASS"
exit $(if ($bad) { 1 } else { 0 })
