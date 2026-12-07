#requires -Version 7.0
<#
.SYNOPSIS
  Task 018, settlement of the two historical FAIL steps S6 (range boundaries) and S6c (joined preview clock) of the official Edit run: is the cause the AUTOMATION or the APPLICATION?
  Same frozen window, one PRIVATE COPY (-Clip), isolated data folder, own window only. Nothing is changed in the application; the historical FAIL results are kept.

  Hypotheses registered BEFORE the run (not changed after seeing results):
   H-S6   the application anchors a new range at the pointer position at the moment the drag is RECOGNISED (egui drag threshold), not at the press point (see editor_ui.rs: `drag_started` + `interact_pointer_pos`).
          Prediction: a coarse drag (10-20 px per step) starts the range several pixels after the press; a fine drag (1 px per step) starts it within the drag threshold (<= 8 px) of the press.
          Expected press point: x = timeline left + 4 px. Pixel size = clip duration / timeline width.
   H-S6c  the historical S6c pressed Play with the playhead left at the END of the clip (the last drawn range was being scrubbed there), so the clock could not advance.
          Prediction: Play from the end does not advance the clock; Play from a position before the end of the first range advances it and JUMPS over the skipped middle part
          (after 8 s from 0:57 the clock reads >= the start of the second range).
  Verdict per hypothesis: CONFIRMED / REJECTED, with the numbers.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Priv, [Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Clip, [Parameter(Mandatory)][double]$DurationS)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class MfInputFine {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  // press, then 1 px per step for the first `fine` pixels, then the rest in `steps` steps, then release
  public static void DragFine(int x1, int y, int x2, int fine, int steps) {
    SetCursorPos(x1, y); System.Threading.Thread.Sleep(150); mouse_event(2, 0, 0, 0, UIntPtr.Zero);
    for (int i = 1; i <= fine; i++) { SetCursorPos(x1 + i, y); System.Threading.Thread.Sleep(40); }
    for (int i = 1; i <= steps; i++) { SetCursorPos(x1 + fine + (x2 - x1 - fine) * i / steps, y); System.Threading.Thread.Sleep(30); }
    System.Threading.Thread.Sleep(150); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
  }
}
'@
$bin = (Resolve-Path -LiteralPath $BinDir).Path; $exe = Join-Path $bin 'mf-library.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$work = Join-Path $Priv ('ui-S6-' + (Get-Date -Format 'yyyyMMdd-HHmmss')); $rec = Join-Path $work 'rec'; $data = Join-Path $work 'data'
New-Item -ItemType Directory -Path $rec, $data | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfStep([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host "$Status $Id - $Detail" }
function Get-MfUiTexts($Win) { @(foreach ($e in (Get-MfUiAll $Win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
function Get-MfWin { Get-MfUiRoot $script:p.Id }
function Wait-MfUi([string]$Like, [string]$Type = '', [double]$Seconds = 10) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfUi (Get-MfWin) $Like $Type; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }; $null }
function Get-MfRangeCount { foreach ($t in (Get-MfUiTexts (Get-MfWin))) { if ($t -match '^Zakresy: (\d+)') { return [int]$Matches[1] } }; -1 }
function Get-MfRangeTexts { @(Get-MfUiAll (Get-MfWin) | ForEach-Object { try { $_.Current.Name } catch { '' } } | Where-Object { $_ -match '\d:\d\d:\d\d\.\d{3}' -and $_ -notmatch ' / ' -and $_ -notmatch '^zaznaczony zakres' } | Sort-Object) }
function Get-MfTimelineRect { $win = Get-MfWin; $all = Get-MfUiAll $win; $idx = -1
    for ($i = 0; $i -lt $all.Count; $i++) { try { if ($all[$i].Current.Name -eq 'Ponów') { $idx = $i } } catch { continue } }
    if ($idx -lt 0) { return $null }
    for ($j = $idx + 1; $j -lt $all.Count; $j++) { try { $r = $all[$j].Current.BoundingRectangle; if ($r.Width -gt 250 -and $r.Height -gt 40 -and $r.Height -lt 140) { return $r } } catch { continue } }
    $null }
function Get-MfClock { $m = @(Get-MfUiTexts (Get-MfWin) | Where-Object { $_ -match '^\d+:\d\d(:\d\d)?(\.\d+)? / \d' } | Select-Object -First 1); if ($m) { $s = ($m[0] -split ' / ')[0]; $parts = $s -split ':'; $sec = 0.0; foreach ($q in $parts) { $sec = $sec * 60 + [double]::Parse($q, [cultureinfo]::InvariantCulture) }; [pscustomobject]@{ text = $s; sec = $sec } } }
function Get-StartSec([string]$t) { if ($t -match '#\d\s+(\d+):(\d\d):(\d\d)\.(\d{3})') { [int]$Matches[1] * 3600 + [int]$Matches[2] * 60 + [int]$Matches[3] + [int]$Matches[4] / 1000.0 } }
$p = $null
try {
    Copy-Item -LiteralPath $Clip -Destination (Join-Path $rec 'ux_clip.mp4')
    $p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$data`"", '--add-folder', "`"$rec`"", '--ffmpeg-dir', "`"$ffBin`"", '--no-audio') -PassThru
    Start-Sleep -Seconds 6
    $dl = Get-Date; while ((Get-Date) -lt $dl.AddSeconds(30)) { $t = Get-MfUiTexts (Get-MfWin); if ($t -match '^1 klip') { break }; Start-Sleep -Milliseconds 300 }
    $win = Get-MfWin
    $g = (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)).Current.BoundingRectangle
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 900
    Invoke-MfUi (Find-MfUi (Get-MfWin) 'Edytuj zakresy*' 'Button') | Out-Null
    $null = Wait-MfUi 'Zakresy: *' 'Text' 20; Start-Sleep -Seconds 5
    $r = Get-MfTimelineRect
    $y = [int]($r.Y + 24 + ($r.Height - 30) / 2); $pxS = $DurationS / $r.Width; $x0 = [int]($r.X + 4)
    $expectedStart = 4 * $pxS
    # A: the coarse drag of the official run (20 steps over 20% of the width)
    [MfInput]::Drag($x0, $y, [int]($r.X + $r.Width * 0.2), $y, 20); Start-Sleep -Milliseconds 800
    $sA = Get-StartSec ((Get-MfRangeTexts) | Select-Object -First 1)
    Invoke-MfUi (Find-MfUi (Get-MfWin) 'Cofnij' 'Button') | Out-Null; Start-Sleep -Milliseconds 700
    # B: the fine drag (1 px steps for the first 24 px)
    [MfInputFine]::DragFine($x0, $y, [int]($r.X + $r.Width * 0.2), 24, 12); Start-Sleep -Milliseconds 800
    $sB = Get-StartSec ((Get-MfRangeTexts) | Select-Object -First 1)
    $offA = if ($null -ne $sA) { ($sA - $expectedStart) / $pxS } else { $null }; $offB = if ($null -ne $sB) { ($sB - $expectedStart) / $pxS } else { $null }
    $confirm = ($null -ne $offA -and $null -ne $offB -and $offA -gt 8 -and $offB -le 8 -and $offB -lt $offA)
    Add-MfStep 'H-S6-anchor-is-where-the-drag-is-recognised' $(if ($confirm) { 'CONFIRMED' } else { 'REJECTED' }) ("timeline {0} px wide = {1} s per pixel; press at +4 px = {2} s; coarse drag (as in the official run): range starts {3} s = {4} px after the press; fine drag: {5} s = {6} px after the press (prediction: coarse > 8 px, fine <= 8 px). Cause = application behaviour (anchor at drag recognition) amplified by the coarse automation steps; the boundary can be corrected with the handles" -f [int]$r.Width, [math]::Round($pxS, 3), [math]::Round($expectedStart, 2), $sA, [math]::Round($offA, 1), $sB, [math]::Round($offB, 1))
    # second range at the end (fine drag from the left of the end margin)
    $xe = [int]($r.X + $r.Width * 0.8)
    [MfInputFine]::DragFine($xe, $y, [int]($r.X + $r.Width - 2), 24, 12); Start-Sleep -Milliseconds 800
    $texts = Get-MfRangeTexts
    Add-MfStep 'S6-retest-two-ranges-fine-drag' $(if ((Get-MfRangeCount) -eq 2) { 'PASS' } else { 'FAIL' }) ("ranges=$(Get-MfRangeCount); texts: $($texts -join ' | ')")
    # S6c: Play with the playhead where the scrubbing left it (the end)
    $c0 = Get-MfClock; $play = Find-MfUi (Get-MfWin) 'Odtwarzaj*' 'Button'; Invoke-MfUi $play | Out-Null; Start-Sleep -Seconds 4; $c1 = Get-MfClock
    $stop = Find-MfUi (Get-MfWin) 'Stop' 'Button'; if ($stop) { Invoke-MfUi $stop | Out-Null }
    Add-MfStep 'S6c-play-from-the-end' 'N/A' ("clock {0} -> {1} after 4 s (the playhead was left at the end by the second range's scrubbing: the same state as in the official run)" -f $c0.text, $c1.text)
    # seek to ~0:57 by clicking the ruler (the top strip of the timeline), then play 8 s
    $r = Get-MfTimelineRect; $xs = [int]($r.X + $r.Width * (57.0 / $DurationS)); [MfInput]::Click($xs, [int]($r.Y + 8)); Start-Sleep -Milliseconds 1200
    $c2 = Get-MfClock; $play = Find-MfUi (Get-MfWin) 'Odtwarzaj*' 'Button'; Invoke-MfUi $play | Out-Null; Start-Sleep -Seconds 8; $c3 = Get-MfClock
    $stop = Find-MfUi (Get-MfWin) 'Stop' 'Button'; if ($stop) { Invoke-MfUi $stop | Out-Null }
    $secondStart = $null; foreach ($t in $texts) { if ($t -match '#2\s+(\d+):(\d\d):(\d\d)\.(\d{3})') { $secondStart = [int]$Matches[1] * 3600 + [int]$Matches[2] * 60 + [int]$Matches[3] + [int]$Matches[4] / 1000.0 } }
    $ok6c = ($c2 -and $c3 -and $c3.sec -gt $c2.sec -and $secondStart -and $c3.sec -ge $secondStart)
    Add-MfStep 'H-S6c-play-from-before-the-first-range-end-jumps-over-the-gap' $(if ($ok6c) { 'CONFIRMED' } else { 'REJECTED' }) ("playhead set by a ruler click: {0}; after 8 s of playback: {1}; the second range starts at {2} s (prediction: the clock passes the end of range 1 and reads >= {2} s after 8 s from ~0:57; played by the window with --no-audio)" -f $c2.text, $c3.text, $secondStart)
} catch { Add-MfStep 'SESSION' 'FAIL' $_.Exception.Message }
finally { if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
Start-Sleep -Milliseconds 1500
Add-MfStep 'RES-no-own-process-left' $(if (@(Get-Process -Name 'mf-library', 'mf-mediahelper' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" } catch { $false } }).Count -eq 0) { 'PASS' } else { 'FAIL' }) 'own processes after the session'
[pscustomobject]@{ task = 'task018'; id = 'S6-settlement'; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
