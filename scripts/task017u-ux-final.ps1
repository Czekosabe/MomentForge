#requires -Version 7.0
<#
.SYNOPSIS
  UX-FINAL-01 (Task 017-U): the whole user path in the REAL window of the frozen build, on an ISOLATED database and SYNTHETIC material, with real mouse/UI Automation
  actions on the program's own window only:
   1 isolated database + folder given at start (the native Windows folder picker is NOT automated: stated limit) | 2 the window shows the empty watched folder |
   3 a new clip is copied into the folder: it appears WITHOUT a rescan | 4 select + open the editor | 5 thumbnails and waveforms visible |
   6 two disjoint ranges drawn with the mouse | 7 a track setting changed (mute) | 8 the own process is killed (abrupt, no clean close) |
   9 restart on the same database | 10 the recovery offer is used: the SAME ranges and settings are back | 11 export with a hard size limit |
   12 the verified result is opened and played | 13 the source recording is byte-identical | 14 no own process is left.
  Never overwrites its result file. No private recording or database is touched.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Clip, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$exe = Join-Path $bin 'mf-library.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$work = Join-Path $root ('perf-results/task017u/uxfinal-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$rec = Join-Path $work 'rec'; $data = Join-Path $work 'data'; $shots = Join-Path $work 'shots'
New-Item -ItemType Directory -Path $rec, $shots | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfStep([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host "$Status $Id - $Detail" }
function Get-MfUiTexts($Win) { @(foreach ($e in (Get-MfUiAll $Win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
function Wait-MfUi($win, [string]$Like, [string]$Type = '', [double]$Seconds = 10) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfUi $win $Like $Type; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }
    $null
}
function Get-MfClipCount($Win) { foreach ($t in (Get-MfUiTexts $Win)) { if ($t -match '^(\d+) klip.w w widoku') { return [int]$Matches[1] } }; -1 }
function Wait-MfCount($Win, [int]$Want, [double]$Seconds) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { if ((Get-MfClipCount $Win) -eq $Want) { return $sw.Elapsed.TotalMilliseconds }; Start-Sleep -Milliseconds 120 }; -1 }
function Get-MfRangeCount($Win) { foreach ($t in (Get-MfUiTexts $Win)) { if ($t -match '^Zakresy: (\d+)') { return [int]$Matches[1] } }; -1 }
function Wait-MfRanges($Win, [int]$Want, [double]$Seconds) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { if ((Get-MfRangeCount $Win) -eq $Want) { return $true }; Start-Sleep -Milliseconds 150 }; $false }
function Get-MfUiTimelineRect($win) {
    $all = Get-MfUiAll $win; $idx = -1
    for ($i = 0; $i -lt $all.Count; $i++) { try { if ($all[$i].Current.Name -eq 'Ponów') { $idx = $i } } catch { continue } }
    if ($idx -lt 0) { return $null }
    for ($j = $idx + 1; $j -lt $all.Count; $j++) { try { $r = $all[$j].Current.BoundingRectangle; if ($r.Width -gt 250 -and $r.Height -gt 40 -and $r.Height -lt 140) { return $r } } catch { continue } }
    $null
}
# the edit itself: length of the clip, total result time and the range table rows; NOT the selection (a UI state that is not part of a stored edit)
function Get-MfRangeTexts($Win) { @(Get-MfUiAll $Win | ForEach-Object { try { $_.Current.Name } catch { '' } } | Where-Object { $_ -match '\d:\d\d:\d\d\.\d{3}' -and $_ -notmatch ' / ' -and $_ -notmatch '^zaznaczony zakres' } | Sort-Object) }
function Get-MfMuteStates($Win) {
    @(Get-MfUiAll $Win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.CheckBox' -and $_.Current.Name -ceq 'wycisz' } catch { $false } } | ForEach-Object {
        $pat = $null; if ($_.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { [string]$pat.Current.ToggleState } else { '?' } })
}
function Save-MfShot($Win, [string]$Name) {
    $wr = $Win.Current.BoundingRectangle; $bmp = New-Object System.Drawing.Bitmap ([int]$wr.Width), ([int]$wr.Height)
    $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen([int]$wr.X, [int]$wr.Y, 0, 0, $bmp.Size); $g.Dispose()
    $path = Join-Path $shots $Name; $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); $path
}
function Get-MfOwn { @(Get-Process -Name 'mf-library', 'mf-mediahelper', 'ffmpeg' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" -or $_.Path -like "$ffBin*" } catch { $false } }) }
function Start-MfWindow { Start-Process -FilePath $exe -ArgumentList @('--data-dir', $data, '--add-folder', $rec, '--ffmpeg-dir', $ffBin, '--no-audio') -PassThru }
function Open-MfEditor($Win) {
    $g = (@(Get-MfUiAll $Win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)).Current.BoundingRectangle
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 900
    Invoke-MfUi (Find-MfUi $Win 'Edytuj zakresy*' 'Button') | Out-Null
    [bool](Wait-MfUi $Win 'Zakresy: *' 'Text' 15)
}
$srcCopy = Join-Path $rec 'ux_clip.mp4'
$p = $null; $srcHash = $null; $hashBeforeCopy = (Get-FileHash -LiteralPath $Clip -Algorithm SHA256).Hash
try {
    # 1-2
    $p = Start-MfWindow; Start-Sleep -Seconds 6; $win = Get-MfUiRoot $p.Id
    if (-not $win) { Add-MfStep 'S1-window' 'BLOCKED' 'no window'; throw 'no window' }
    $dbRel = @(Get-ChildItem -LiteralPath (Join-Path $data 'db') -File -ErrorAction SilentlyContinue | Where-Object { $_.Extension -in '.db', '.sqlite', '.sqlite3' }).Count -gt 0
    Add-MfStep 'S1-isolated-database' $(if ($dbRel -and $data.StartsWith($work)) { 'PASS' } else { 'FAIL' }) "database under the task's own work folder: $data; the native folder picker is not automated (folder given with --add-folder)"
    $c0 = Get-MfClipCount $win; $chk = Find-MfUi $win 'Obserwuj foldery*' 'CheckBox'; $tg = $null; $pat = $null; if ($chk -and $chk.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $tg = [string]$pat.Current.ToggleState }
    Add-MfStep 'S2-empty-watched-folder' $(if ($c0 -le 0 -and $tg -eq 'On') { 'PASS' } else { 'FAIL' }) "clips shown=$c0, watcher checkbox=$tg"
    # 3
    Copy-Item -LiteralPath $Clip -Destination $srcCopy
    $srcHash = (Get-FileHash -LiteralPath $srcCopy -Algorithm SHA256).Hash
    $ms = Wait-MfCount $win 1 60
    Add-MfStep 'S3-new-clip-appears-without-rescan' $(if ($ms -ge 0) { 'PASS' } else { 'FAIL' }) "the window showed the new clip $([math]::Round($ms)) ms after the copy (measured from the end of the copy; no scan button used)"
    # 4
    $opened = Open-MfEditor $win
    Add-MfStep 'S4-editor-opened' $(if ($opened) { 'PASS' } else { 'FAIL' }) "editor opened=$opened"
    # 5 thumbnails + waveforms
    $sw = [Diagnostics.Stopwatch]::StartNew(); $thumbPx = 0; $wavePx = 0
    while ($sw.Elapsed.TotalSeconds -lt 25 -and ($thumbPx -lt 1500 -or $wavePx -lt 300)) {
        Start-Sleep -Milliseconds 700; $win = Get-MfUiRoot $p.Id; $wr = $win.Current.BoundingRectangle
        $bmp = New-Object System.Drawing.Bitmap ([int]$wr.Width), ([int]$wr.Height)
        $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen([int]$wr.X, [int]$wr.Y, 0, 0, $bmp.Size); $g.Dispose()
        $tr = Get-MfUiTimelineRect $win; $thumbPx = 0; $wavePx = 0
        if ($tr) {
            $x0 = [math]::Max(0, [int]($tr.X - $wr.X)); $y0 = [math]::Max(0, [int]($tr.Y - $wr.Y))
            for ($y = 0; $y -lt [int]$wr.Height; $y++) { for ($x = $x0; $x -lt [math]::Min([int]$wr.Width, $x0 + [int]$tr.Width); $x += 2) {
                $c = $bmp.GetPixel($x, $y)
                if ($y -ge $y0 -and $y -lt $y0 + [int]$tr.Height -and [math]::Abs($c.R - $c.B) -gt 60 -and -not ($c.R -lt 80 -and $c.G -gt 100 -and $c.B -gt 170)) { $thumbPx++ }
                elseif ($y -ge $y0 + [int]$tr.Height -and [math]::Abs($c.R - 110) -le 12 -and [math]::Abs($c.G - 190) -le 12 -and [math]::Abs($c.B - 150) -le 12) { $wavePx++ } } }
        }
        $bmp.Dispose()
    }
    Add-MfStep 'S5-thumbnails-and-waveforms' $(if ($thumbPx -ge 1500 -and $wavePx -ge 300) { 'PASS' } else { 'FAIL' }) "thumbnail pixels=$thumbPx (>=1500), waveform pixels=$wavePx (>=300) after $([math]::Round($sw.Elapsed.TotalSeconds, 1)) s"
    $null = Save-MfShot $win '05-editor-assets.png'
    # 6 two disjoint ranges
    $win = Get-MfUiRoot $p.Id; $r = Get-MfUiTimelineRect $win
    if ($r) {
        $y = [int]($r.Y + 24 + ($r.Height - 30) / 2)
        foreach ($f in 0.15, 0.55) {
            $before = Get-MfRangeCount $win
            for ($try = 0; $try -lt 3; $try++) { [MfInput]::Drag([int]($r.X + $r.Width * $f), $y, [int]($r.X + $r.Width * ($f + 0.08)), $y, 14); Start-Sleep -Milliseconds 600; if ((Get-MfRangeCount $win) -gt $before) { break } }
        }
    }
    $n = Get-MfRangeCount $win; $rt1 = Get-MfRangeTexts $win
    Add-MfStep 'S6-two-disjoint-ranges' $(if ($n -eq 2 -and @($rt1 | Where-Object { $_ -match 'czny czas wyniku' }).Count -eq 1) { 'PASS' } else { 'FAIL' }) "ranges=$n; texts with times: $($rt1 -join ' | ')"
    # 7 track setting: mute the second track
    $mutes0 = Get-MfMuteStates $win
    $cb = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.CheckBox' -and $_.Current.Name -ceq 'wycisz' } catch { $false } })
    if ($cb.Count -ge 2) { Invoke-MfUi $cb[1] | Out-Null }
    Start-Sleep -Milliseconds 700
    $mutes1 = Get-MfMuteStates $win
    Add-MfStep 'S7-track-setting-changed' $(if (($mutes0 -join ',') -ne ($mutes1 -join ',') -and $mutes1[1] -eq 'On') { 'PASS' } else { 'FAIL' }) "mute states before=$($mutes0 -join ',') after=$($mutes1 -join ',')"
    # autosave window: longer than the maximum unsaved period (3 s) + the writer's debounce
    Start-Sleep -Seconds 6
    # 8 crash
    $own = Get-MfOwn; $p.Kill($true); Start-Sleep -Milliseconds 1500
    $left = @(Get-MfOwn)
    Add-MfStep 'S8-own-process-killed' $(if ($p.HasExited -and $left.Count -eq 0) { 'PASS' } else { 'FAIL' }) "killed abruptly (no clean close); exited=$($p.HasExited); own processes left=$($left.Count) (had $($own.Count))"
    # 9 restart
    $p = Start-MfWindow; Start-Sleep -Seconds 6; $win = Get-MfUiRoot $p.Id
    $resume = Wait-MfUi $win 'Wznów*' 'Button' 15
    $banner = @(Get-MfUiTexts $win | Where-Object { $_ -match 'niedokończon|Odzysk|edycj' })
    Add-MfStep 'S9-restart-offers-recovery' $(if ($resume) { 'PASS' } else { 'FAIL' }) "resume button present=$([bool]$resume); texts: $(($banner | Select-Object -First 3) -join ' | ')"
    $null = Save-MfShot $win '09-recovery-offer.png'
    # 10 resume
    if ($resume) { Invoke-MfUi $resume | Out-Null }
    $okr = Wait-MfRanges $win 2 20
    Start-Sleep -Seconds 2; $rt2 = Get-MfRangeTexts $win; $mutes2 = Get-MfMuteStates $win
    $offerGone = -not (Find-MfUi $win 'Wznów*' 'Button')
    Add-MfStep 'S10b-offer-gone-after-resume' $(if ($offerGone) { 'PASS' } else { 'FAIL' }) "the recovery offer for the resumed edit is no longer shown: $offerGone"
    Add-MfStep 'S10-edit-recovered-exactly' $(if ($okr -and (($rt1 -join '|') -eq ($rt2 -join '|')) -and (($mutes1 -join ',') -eq ($mutes2 -join ','))) { 'PASS' } else { 'FAIL' }) "ranges back=$okr; range texts equal=$(($rt1 -join '|') -eq ($rt2 -join '|')) [$($rt2.Count) texts: $($rt2 -join ' | ')]; mute states before=$($mutes1 -join ',') after=$($mutes2 -join ',')"
    $null = Save-MfShot $win '10-recovered.png'
    # 11 export with a hard size limit
    $files0 = @(Get-ChildItem -LiteralPath $rec -File | ForEach-Object Name)
    Invoke-MfUi (Find-MfUi $win 'eksport*' 'RadioButton') | Out-Null; Start-Sleep -Milliseconds 800
    Invoke-MfUi (Find-MfUi $win 'maksymalny rozmiar*' 'RadioButton') | Out-Null; Start-Sleep -Milliseconds 600
    $b10 = Find-MfUi $win '10 MB' 'Button'; if ($b10) { Invoke-MfUi $b10 | Out-Null }; Start-Sleep -Milliseconds 400
    Invoke-MfUi (Find-MfUi $win 'Wytnij i zapisz*' 'Button') | Out-Null
    $dlg = Wait-MfUi $win 'Co zostanie zapisane*' 'Text' 10
    if ($dlg -or (Find-MfUi $win 'Zapisz' 'Button')) { Invoke-MfUi (Wait-MfUi $win 'Zapisz' 'Button' 10) | Out-Null }
    $resBtn = Wait-MfUi $win 'Otwórz wynik*' 'Button' 90
    $resTexts = @(Get-MfUiTexts $win | Where-Object { $_ -match 'Wyeksportowano|limit|zweryfikowan|Oryginał' })
    $new = @(Get-ChildItem -LiteralPath $rec -File | Where-Object { $files0 -notcontains $_.Name -and $_.Name -notlike '*.tmp' -and $_.Name -notlike '*.part*' })
    $outFile = $new | Select-Object -First 1
    $okExp = [bool]$resBtn -and $outFile -and $outFile.Length -le 10000000
    Add-MfStep 'S11-export-with-size-limit' $(if ($okExp) { 'PASS' } else { 'FAIL' }) "result button=$([bool]$resBtn); file=$($outFile.Name) $($outFile.Length) bytes (limit 10 MB = 10000000); texts: $(($resTexts | Select-Object -First 3) -join ' | ')"
    $null = Save-MfShot $win '11-exported.png'
    # the watcher sees the exported file as a new clip, never the temporary one
    $msx = Wait-MfCount $win 2 60
    Add-MfStep 'S11b-export-appears-in-the-library-by-the-watcher' $(if ($msx -ge 0) { 'PASS' } else { 'FAIL' }) "2 clips shown $([math]::Round($msx)) ms after the check started (the export is written into the watched folder)"
    # 12 open + play the verified result
    if ($resBtn) { Invoke-MfUi $resBtn | Out-Null }
    Start-Sleep -Seconds 3
    $win = Get-MfUiRoot $p.Id
    $clockRx = '^\d+:\d\d(:\d\d)?(\.\d+)? / \d'
    $c0t = @(Get-MfUiTexts $win | Where-Object { $_ -match $clockRx } | Select-Object -First 1)
    $play = Find-MfUi $win 'Odtwarzaj*' 'Button'; if ($play) { Invoke-MfUi $play | Out-Null }
    Start-Sleep -Seconds 3
    $c1t = @(Get-MfUiTexts $win | Where-Object { $_ -match $clockRx } | Select-Object -First 1)
    Add-MfStep 'S12-result-opened-and-played' $(if ($play -and $c1t -and $c0t -and $c1t[0] -ne $c0t[0]) { 'PASS' } else { 'FAIL' }) "play button=$([bool]$play); clock '$($c0t -join '')' -> '$($c1t -join '')'"
    $null = Save-MfShot $win '12-result-playing.png'
    # result file checks done outside the program
    if ($outFile) {
        $fp = Join-Path $ffBin 'ffprobe.exe'; $fm = Join-Path $ffBin 'ffmpeg.exe'
        $info = (& $fp -v error -show_entries format=duration:stream=codec_type,codec_name -of json $outFile.FullName | ConvertFrom-Json)
        $dec = (& $fm -hide_banner -nostdin -v error -i $outFile.FullName -f null - 2>&1 | Out-String).Trim()
        Add-MfStep 'S12b-result-checked-outside-the-program' $(if ($dec -eq '' -and [double]$info.format.duration -gt 5) { 'PASS' } else { 'FAIL' }) "duration=$($info.format.duration) s; streams=$(($info.streams | ForEach-Object { $_.codec_type + ':' + $_.codec_name }) -join ','); decode errors=$(if ($dec) { $dec.Substring(0, [math]::Min(120, $dec.Length)) } else { 'none' })"
    }
} catch { Add-MfStep 'SESSION' 'FAIL' $_.Exception.Message }
finally { if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
Start-Sleep -Milliseconds 1500
# 13 + 14
$hashNow = if (Test-Path -LiteralPath $srcCopy) { (Get-FileHash -LiteralPath $srcCopy -Algorithm SHA256).Hash } else { '(missing)' }
Add-MfStep 'S13-source-integrity' $(if ($srcHash -and $hashNow -eq $srcHash -and $hashNow -eq $hashBeforeCopy) { 'PASS' } else { 'FAIL' }) "SHA-256 of the clip in the library folder equals the input synthetic material: $($hashNow -eq $hashBeforeCopy)"
$leftover = @(Get-MfOwn); $tmp = @(Get-ChildItem -LiteralPath $rec -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '\.(tmp|part)|~' })
Add-MfStep 'S14-nothing-left' $(if ($leftover.Count -eq 0 -and $tmp.Count -eq 0) { 'PASS' } else { 'FAIL' }) "own processes left=$($leftover.Count); temporary files in the library folder=$($tmp.Count)"
$bad = @($results | Where-Object { $_.status -ne 'PASS' }).Count
[pscustomobject]@{ task = 'task017u'; id = 'UX-FINAL-01'; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; work = $work; summary = "$(@($results | Where-Object { $_.status -eq 'PASS' }).Count) of $($results.Count) steps PASS"; results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
if ($bad) { exit 1 }
