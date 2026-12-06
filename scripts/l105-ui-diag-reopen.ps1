#requires -Version 7.0
# Diagnostic (Task 017-R, not a measurement): does the FIRST "Otwórz klip" after closing the range editor load the clicked clip? (EXP-UI-R3 reopen step failed after the editor session)
#  B. an HEVC source in the editor after the export button was pressed (the message the window shows)
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$KeptClips, [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$probeExe = Join-Path $ffBin 'ffprobe.exe'; $ffmpegExe = Join-Path $ffBin 'ffmpeg.exe'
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
$run = Join-Path $Root ("perf-results/task017/ui-diag-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
function Show-MfTexts($win, [string]$Rx, [string]$Title) { "--- $Title"; (Get-MfUiTexts $win | Where-Object { $_ -match $Rx } | Select-Object -First 40) -join ' | ' }
$clipsA = Join-Path $run 'a/clips'; $dataA = Join-Path $run 'a/data'; New-Item -ItemType Directory -Path $clipsA, $dataA | Out-Null
Get-ChildItem -LiteralPath $KeptClips -File | Where-Object { $_.Name -in 'reg720_scene.mp4', 'ui-h264.mp4' } | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $clipsA }
$p = Start-Process -FilePath (Join-Path $bin 'mf-library.exe') -ArgumentList @('--data-dir', $dataA, '--add-folder', $clipsA, '--ffmpeg-dir', $ffBin) -PassThru
function Get-MfGridRect($win) { $grid = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1); $grid[0].Current.BoundingRectangle }
function Wait-MfLen($win, [string]$Rx, [int]$Sec) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Sec) { if (@(Get-MfUiTexts $win | Where-Object { $_ -match $Rx }).Count) { return [math]::Round($sw.Elapsed.TotalSeconds, 1) }; Start-Sleep -Milliseconds 300 }; -1 }
try {
    Start-Sleep -Seconds 7
    $win = Get-MfUiRoot $p.Id; $g = Get-MfGridRect $win
    # the editor on the ORIGINAL (search narrows the view to it), then close it
    Set-MfUiTextAfter $win 'Szukaj:' 'reg720' | Out-Null; Start-Sleep -Milliseconds 1000
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 800
    Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
    "editor open: $([bool](Wait-MfUi $win 'Edytor zakresów' 'Text' 15))"; Start-Sleep -Seconds 2
    "editor closed: $(Invoke-MfUi (Find-MfUi $win 'Zamknij edytor' 'Button'))"; Start-Sleep -Milliseconds 900
    Show-MfTexts $win '^\d:\d\d|Odtwarzaj|Pauza|reg720|ui-h264|Otwórz|klip' 'after closing the editor'
    $g = Get-MfGridRect $win
    Set-MfUiTextAfter $win 'Szukaj:' 'ui-h264' | Out-Null; Start-Sleep -Milliseconds 1200
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 900
    Show-MfTexts $win 'ui-h264|reg720|Otwórz|Edytuj|klip' 'after selecting the card'
    for ($k = 1; $k -le 2; $k++) {
        $ob = Find-MfUi $win 'Otwórz klip' 'Button'; "open click #$k : button=$([bool]$ob) enabled=$($ob.Current.IsEnabled) -> $(Invoke-MfUi $ob)"
        $t = Wait-MfLen $win '/ 0:0[89]\.\d' 8; "length of the new clip shown after $t s (-1 = never)"
        Show-MfTexts $win '^\d:\d\d|Odtwarzaj|Pauza|Kodek|Stop' "after open click #$k"
        if ($t -ge 0) { break }
    }
} finally { if (-not $p.HasExited) { $null = $p.CloseMainWindow(); Start-Sleep -Seconds 2; if (-not $p.HasExited) { $p.Kill() } } }
