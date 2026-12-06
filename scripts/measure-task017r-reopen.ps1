#requires -Version 7.0
<#
.SYNOPSIS
  EXP-UI-R3, step "reopen and play the result" (Task 017-R): separate from the export scenario because the full scenario's own ordering (the player's "Otwórz klip" is disabled
  while a clip is open, and closing the range editor leaves the edited film open in the player) made that step FAIL in the official run task017r-g5 (kept as evidence).
  Real window, SYNTHETIC library: the original film, the H.264/MP4 and the HEVC/MKV result of a kept run of measure-task017-editor-ui.ps1 (-KeptClips = its `clips` folder).
  Flow of a user: edit the original, close the editor, close the film in the player, find the result with the library's search box, select its card, open it, play it
  (H.264 in the built-in player; HEVC in the experimental FFmpeg mode that the window itself offers for HEVC). Own window only.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$KeptClips, [Parameter(Mandatory)][string]$Out, [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
Add-Type -AssemblyName System.Windows.Forms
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
function Get-MfGridRect($win) { $grid = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1); $grid[0].Current.BoundingRectangle }
function Wait-MfLen($win, [string]$Rx, [int]$Sec) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Sec) { if (@(Get-MfUiTexts $win | Where-Object { $_ -match $Rx }).Count) { return $true }; Start-Sleep -Milliseconds 300 }; $false }
$run = Join-Path $Root ("perf-results/task017/ui-reopen-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$clips = Join-Path $run 'clips'; $data = Join-Path $run 'data'; New-Item -ItemType Directory -Path $clips, $data | Out-Null
foreach ($n in 'reg720_scene.mp4', 'ui-h264.mp4', 'ui-export.mkv') { Copy-Item -LiteralPath (Join-Path $KeptClips $n) -Destination $clips }
$srcHash = (Get-FileHash -LiteralPath (Join-Path $KeptClips 'reg720_scene.mp4') -Algorithm SHA256).Hash
$p = Start-Process -FilePath (Join-Path $bin 'mf-library.exe') -ArgumentList @('--data-dir', $data, '--add-folder', $clips, '--ffmpeg-dir', $ffBin) -PassThru
try {
    Start-Sleep -Seconds 7
    $win = Get-MfUiRoot $p.Id; $g = Get-MfGridRect $win
    Set-MfUiTextAfter $win 'Szukaj:' 'reg720' | Out-Null; Start-Sleep -Milliseconds 1000
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 800
    Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
    $edOpen = [bool](Wait-MfUi $win 'Edytor zakresów' 'Text' 15); Start-Sleep -Seconds 2
    $edClosed = Invoke-MfUi (Find-MfUi $win 'Zamknij edytor' 'Button'); Start-Sleep -Milliseconds 900
    $openBtnDisabledWhileFilmOpen = -not (Find-MfUi $win 'Otwórz klip' 'Button').Current.IsEnabled
    Add-MfUiResult 'UI.editor-roundtrip' (($edOpen -and $edClosed) ? 'PASS' : 'FAIL') "editor opened=$edOpen closed=$edClosed; the film of the editor stays open in the player; 'Otwórz klip' disabled while a film is open=$openBtnDisabledWhileFilmOpen (the film is closed with 'Zamknij' first)"
    foreach ($item in @(@{ name = 'ui-h264'; id = 'UI.reopen-play-h264'; len = '/ 0:0[89]\.\d'; experimental = $false; file = 'ui-h264.mp4' }, @{ name = 'ui-export'; id = 'UI.reopen-play-hevc-experimental'; len = '/ 0:0[89]\.\d'; experimental = $true; file = 'ui-export.mkv' })) {
        $cl = Find-MfUi $win 'Zamknij' 'Button'; if ($cl -and $cl.Current.IsEnabled) { Invoke-MfUi $cl | Out-Null; Start-Sleep -Milliseconds 600 }
        $g = Get-MfGridRect $win
        $found = Set-MfUiTextAfter $win 'Szukaj:' $item.name; Start-Sleep -Milliseconds 1200
        $cnt = (Get-MfUiTexts $win | Where-Object { $_ -match 'klip.* w widoku' } | Select-Object -First 1)
        if ($item.experimental) { $cb = Find-MfUi $win 'Tryb eksperymentalny FFmpeg*' 'CheckBox'; if ($cb) { Invoke-MfUi $cb | Out-Null; Start-Sleep -Milliseconds 400 } }
        [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 900
        $selected = [bool](Get-MfUiTexts $win | Where-Object { $_ -like "$($item.name)*" })
        $ob = Find-MfUi $win 'Otwórz klip' 'Button'; $enabled = [bool]($ob -and $ob.Current.IsEnabled); $loaded = $false; $unsupported = $false; $playing = $false; $diag = ''
        if ($enabled) {
            Invoke-MfUi $ob | Out-Null
            $loaded = Wait-MfLen $win $item.len 10
            $unsupported = [bool](Get-MfUiTexts $win | Where-Object { $_ -like 'Kodek wideo*nie jest obsługiwany*' })
            $pl = Find-MfUi $win 'Odtwarzaj' 'Button'
            if ($loaded -and $pl) {
                Invoke-MfUi $pl | Out-Null
                $swp = [Diagnostics.Stopwatch]::StartNew(); $pb = $null; $moved = $false
                while ($swp.Elapsed.TotalSeconds -lt 6 -and -not ($pb -and $moved)) { Start-Sleep -Milliseconds 300; $pb = Find-MfUi $win 'Pauza' 'Button'; $moved = [bool](@(Get-MfUiTexts $win | Where-Object { $_ -match '^0:0[1-9]\.\d / 0:' }).Count) }
                $playing = [bool]$pb -and $moved
                $diag = (Get-MfUiTexts $win | Where-Object { $_ -match '^\d:\d\d|Dekoder|Kodek' } | Select-Object -First 6) -join ' | '
                if ($pb) { Invoke-MfUi $pb | Out-Null }
            }
        }
        Add-MfUiResult $item.id (($cnt -match '^1 ' -and $selected -and $enabled -and $loaded -and -not $unsupported -and $playing) ? 'PASS' : 'FAIL') "search found=$found; library says [$cnt] (new clip in the 'all folders' view); card selected=$selected; 'Otwórz klip' enabled=$enabled; the 9.2 s result loaded=$loaded; codec refusal shown=$unsupported; playing (Pauza shown and the clock moved)=$playing [$diag]; experimental FFmpeg HEVC mode=$($item.experimental)"
    }
} finally {
    if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); Start-Sleep -Seconds 2; if (-not $p.HasExited) { $p.Kill() } }
}
$same = (Get-FileHash -LiteralPath (Join-Path $KeptClips 'reg720_scene.mp4') -Algorithm SHA256).Hash -eq $srcHash -and (Get-FileHash -LiteralPath (Join-Path $clips 'reg720_scene.mp4') -Algorithm SHA256).Hash -eq $srcHash
$left = @(Get-Process -Name mf-library -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$bin*" }).Count
Add-MfUiResult 'UI.cleanup' (($left -eq 0 -and $same) ? 'PASS' : 'FAIL') "processes left=$left; original byte-identical=$same"
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Out) | Out-Null
([ordered]@{ scenario = 'EXP-UI-R3 reopen-and-play'; results = $results } | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath $Out -Encoding utf8
$results | ForEach-Object { '[{0}] {1} {2}' -f $_.id, $_.status, $_.detail }
if (@($results | Where-Object { $_.status -ne 'PASS' }).Count) { exit 1 }
