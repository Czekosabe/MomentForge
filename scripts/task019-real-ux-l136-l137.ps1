#requires -Version 7.0
<#
.SYNOPSIS
  Task 019, verification of the two fixes in the REAL window on a PRIVATE COPY of a real recording (authorised R01-R05 copies only; own window only; nothing private leaves the machine):
    L-136  a new range / a boundary drag starts at the PRESS position (before the fix it started where egui recognised the drag, several pixels later);
    L-137  Play after the end of the preview restarts it from the first range, a pause is resumed in place, and the joined preview still jumps over the gap.

  CRITERIA, registered BEFORE the run and not changed after seeing results (timeline = DurationS over the measured pixel width; px = DurationS / width):
    C1  coarse drag left->right (20 steps), pressed at +4 px:    the range START is within 2 px of the press time.
    C2  fine drag left->right (1 px steps for 24 px), pressed at +4 px: START within 2 px of the press time.
    C3  reverse drag right->left, pressed at 60 % of the width and released at 40 %: END within 2 px of the press time, START within 2 px of the release time.
    C4  last minute: pressed 4 px from the right end, dragged left to 94 %: END within 2 px of the press time (clamped to the duration), START within 2 px of the release time.
    C5  undo (Cofnij) removes exactly the last range, redo (Ponow) restores the identical text.
    C6  joined preview (range 1 ~ first 5 %, last range ~ last 6 %): the clock follows real time inside range 1 (0.85-1.15x) and JUMPS by >= 60 s to the start of the last range.
    C7  after the preview reached its end, Play restarts from the first range: within 5 s of pressing it the clock reads below the END of range 1 and has advanced by >= 0.5 s.
    C8  Pause in the restarted preview, then Play: after 2.5 s the clock is >= the paused value - 0.3 s (no rewind).
  NOT RUN here (covered by the unit tests `editor_ui::tests`): zoom/scroll, cancel of a drag, overlap refusal while dragging.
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
  // press, then 1 px per step for the first `fine` pixels (towards x2), then the rest in `steps` steps, then release
  public static void DragFine(int x1, int y, int x2, int fine, int steps) {
    int dir = x2 >= x1 ? 1 : -1;
    SetCursorPos(x1, y); System.Threading.Thread.Sleep(150); mouse_event(2, 0, 0, 0, UIntPtr.Zero);
    for (int i = 1; i <= fine; i++) { SetCursorPos(x1 + dir * i, y); System.Threading.Thread.Sleep(40); }
    for (int i = 1; i <= steps; i++) { SetCursorPos(x1 + dir * fine + (x2 - x1 - dir * fine) * i / steps, y); System.Threading.Thread.Sleep(30); }
    System.Threading.Thread.Sleep(150); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
  }
}
'@
$bin = (Resolve-Path -LiteralPath $BinDir).Path; $exe = Join-Path $bin 'mf-library.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$work = Join-Path $Priv ('ui-L136-' + (Get-Date -Format 'yyyyMMdd-HHmmss')); $rec = Join-Path $work 'rec'; $data = Join-Path $work 'data'
New-Item -ItemType Directory -Path $rec, $data | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfStep([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host "$Status $Id - $Detail" }
function Get-MfUiTexts($Win) { @(foreach ($e in (Get-MfUiAll $Win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
function Get-MfWin { Get-MfUiRoot $script:p.Id }
function Wait-MfUi([string]$Like, [string]$Type = '', [double]$Seconds = 10) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfUi (Get-MfWin) $Like $Type; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }; $null }
function Get-MfRangeCount { foreach ($t in (Get-MfUiTexts (Get-MfWin))) { if ($t -match '^Zakresy: (\d+)') { return [int]$Matches[1] } }; -1 }
function Get-MfRangeTexts { @(Get-MfUiAll (Get-MfWin) | ForEach-Object { try { $_.Current.Name } catch { '' } } | Where-Object { $_ -match '#\d+\s+\d+:\d\d:\d\d\.\d{3}' -and $_ -notmatch ' / ' } | Sort-Object { [int](($_ -replace '^\D*#(\d+).*', '$1')) }) }
function Get-MfTimelineRect { $win = Get-MfWin; $all = Get-MfUiAll $win; $idx = -1
    for ($i = 0; $i -lt $all.Count; $i++) { try { if ($all[$i].Current.Name -eq 'Ponów') { $idx = $i } } catch { continue } }
    if ($idx -lt 0) { return $null }
    for ($j = $idx + 1; $j -lt $all.Count; $j++) { try { $r = $all[$j].Current.BoundingRectangle; if ($r.Width -gt 250 -and $r.Height -gt 40 -and $r.Height -lt 140) { return $r } } catch { continue } }
    $null }
function ConvertTo-MfSec([string]$s) { $sec = 0.0; foreach ($q in ($s -split ':')) { $sec = $sec * 60 + [double]::Parse($q, [cultureinfo]::InvariantCulture) }; $sec }
function Get-MfClock { $m = @(Get-MfUiTexts (Get-MfWin) | Where-Object { $_ -match '^\d+:\d\d(:\d\d)?(\.\d+)? / \d' } | Select-Object -First 1); if ($m) { $s = ($m[0] -split ' / ')[0]; [pscustomobject]@{ text = $s; sec = (ConvertTo-MfSec $s) } } }
# "#2 0:00:05.000 -> 0:00:08.000 (…)" -> start/end seconds of range #n (the text carries the arrow as a single character)
function Get-MfRange([string]$t) { if ($t -match '#(\d+)\s+(\d+:\d\d:\d\d\.\d{3})\D+(\d+:\d\d:\d\d\.\d{3})') { [pscustomobject]@{ n = [int]$Matches[1]; start = (ConvertTo-MfSec $Matches[2]); end = (ConvertTo-MfSec $Matches[3]) } } }
function Get-MfRanges { @(Get-MfRangeTexts | ForEach-Object { Get-MfRange $_ } | Where-Object { $_ } | Sort-Object start) }
function Click-MfBtn([string]$Like) { $b = Find-MfUi (Get-MfWin) $Like 'Button'; if ($b) { Invoke-MfUi $b | Out-Null; $true } else { $false } }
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
    $y = [int]($r.Y + 24 + ($r.Height - 30) / 2); $pxS = $DurationS / $r.Width
    $tAt = { param($x) ($x - $r.X) * $pxS }       # time under screen x (full view, no zoom)
    $tol = 2 * $pxS
    # C1 coarse drag
    $x0 = [int]($r.X + 4); $press = & $tAt $x0
    [MfInput]::Drag($x0, $y, [int]($r.X + $r.Width * 0.2), $y, 20); Start-Sleep -Milliseconds 800
    $a = @(Get-MfRanges | Select-Object -First 1)
    $d1 = if ($a) { [math]::Abs($a[0].start - $press) / $pxS } else { $null }
    Add-MfStep 'C1-coarse-drag-starts-at-the-press' $(if ($null -ne $d1 -and $d1 -le 2) { 'PASS' } else { 'FAIL' }) ("timeline {0} px = {1} s/px; press +4 px = {2:N2} s; range start {3:N2} s = {4:N1} px from the press (criterion <= 2 px)" -f [int]$r.Width, $pxS, $press, $a[0].start, $d1)
    [void](Click-MfBtn 'Cofnij'); Start-Sleep -Milliseconds 700
    # C2 fine drag
    [MfInputFine]::DragFine($x0, $y, [int]($r.X + $r.Width * 0.2), 24, 12); Start-Sleep -Milliseconds 800
    $a = @(Get-MfRanges | Select-Object -First 1)
    $d2 = if ($a) { [math]::Abs($a[0].start - $press) / $pxS } else { $null }
    Add-MfStep 'C2-fine-drag-starts-at-the-press' $(if ($null -ne $d2 -and $d2 -le 2) { 'PASS' } else { 'FAIL' }) ("range start {0:N2} s = {1:N1} px from the press (criterion <= 2 px)" -f $a[0].start, $d2)
    # shrink range 1 to ~5 % later is not possible by dragging only the end; instead undo and draw a short first range for the preview test below
    [void](Click-MfBtn 'Cofnij'); Start-Sleep -Milliseconds 700
    # C3 reverse drag (right -> left), in the middle
    $xp = [int]($r.X + $r.Width * 0.6); $xr = [int]($r.X + $r.Width * 0.4)
    [MfInputFine]::DragFine($xp, $y, $xr, 24, 12); Start-Sleep -Milliseconds 800
    $a = @(Get-MfRanges | Select-Object -First 1)
    $pe = if ($a) { [math]::Abs($a[0].end - (& $tAt $xp)) / $pxS } else { $null }; $ps = if ($a) { [math]::Abs($a[0].start - (& $tAt $xr)) / $pxS } else { $null }
    Add-MfStep 'C3-reverse-drag-anchored-at-the-press' $(if ($null -ne $pe -and $pe -le 2 -and $ps -le 2) { 'PASS' } else { 'FAIL' }) ("range {0:N2}..{1:N2} s; press at {2:N2} s (end off by {3:N1} px), release at {4:N2} s (start off by {5:N1} px); criterion <= 2 px each" -f $a[0].start, $a[0].end, (& $tAt $xp), $pe, (& $tAt $xr), $ps)
    # C5 undo / redo of that range
    $txt0 = @(Get-MfRangeTexts) -join '|'
    [void](Click-MfBtn 'Cofnij'); Start-Sleep -Milliseconds 700; $n1 = Get-MfRangeCount
    [void](Click-MfBtn 'Ponów'); Start-Sleep -Milliseconds 700; $n2 = Get-MfRangeCount; $txt2 = @(Get-MfRangeTexts) -join '|'
    Add-MfStep 'C5-undo-removes-redo-restores-the-same-range' $(if ($n1 -eq 0 -and $n2 -eq 1 -and $txt0 -eq $txt2) { 'PASS' } else { 'FAIL' }) ("ranges after undo={0}, after redo={1}; text identical={2}" -f $n1, $n2, ($txt0 -eq $txt2))
    [void](Click-MfBtn 'Cofnij'); Start-Sleep -Milliseconds 700
    # preview ranges: a short first range (first ~5 %) and a short last range (last ~6 %)
    [MfInputFine]::DragFine([int]($r.X + 4), $y, [int]($r.X + $r.Width * 0.05), 24, 12); Start-Sleep -Milliseconds 800
    # C4 last minute: press 4 px from the right end, drag left to 94 %
    $xl = [int]($r.X + $r.Width - 4); $xr2 = [int]($r.X + $r.Width * 0.94)
    [MfInputFine]::DragFine($xl, $y, $xr2, 24, 12); Start-Sleep -Milliseconds 800
    $rs = @(Get-MfRanges); $lastR = $rs | Select-Object -Last 1
    $pe = if ($lastR) { [math]::Abs([math]::Min($lastR.end, $DurationS) - [math]::Min((& $tAt $xl), $DurationS)) / $pxS } else { $null }; $ps = if ($lastR) { [math]::Abs($lastR.start - (& $tAt $xr2)) / $pxS } else { $null }
    Add-MfStep 'C4-last-minute-reverse-drag-anchored-at-the-press' $(if ($rs.Count -eq 2 -and $pe -le 2 -and $ps -le 2) { 'PASS' } else { 'FAIL' }) ("ranges={0}; last range {1:N2}..{2:N2} s; press at {3:N2} s (end off by {4:N1} px), release at {5:N2} s (start off by {6:N1} px)" -f $rs.Count, $lastR.start, $lastR.end, (& $tAt $xl), $pe, (& $tAt $xr2), $ps)
    # C6 joined preview jumps over the gap
    $first = $rs | Select-Object -First 1; $secondStart = ($rs | Select-Object -Last 1).start
    [void](Click-MfBtn 'Stop'); Start-Sleep -Milliseconds 800
    $null = Click-MfBtn 'Odtwarzaj*'
    $sw = [Diagnostics.Stopwatch]::StartNew(); $samples = @()
    while ($sw.Elapsed.TotalSeconds -lt ([math]::Min(60, $first.end - $first.start + 40))) { $c = Get-MfClock; if ($c) { $samples += [pscustomobject]@{ wall = [math]::Round($sw.Elapsed.TotalSeconds, 1); clock = $c.sec } }; Start-Sleep -Milliseconds 2500 }
    $jump = $null
    for ($i = 1; $i -lt $samples.Count; $i++) { if ($samples[$i].clock - $samples[$i - 1].clock -ge 60) { $jump = $i; break } }
    $inside = @($samples | Where-Object { $_.clock -lt $first.end - 1 -and $_.wall -gt 1 })
    $rate = if ($inside.Count -ge 2) { ($inside[-1].clock - $inside[0].clock) / ($inside[-1].wall - $inside[0].wall) } else { $null }
    Add-MfStep 'C6-joined-preview-jumps-over-the-gap' $(if ($null -ne $jump -and $rate -gt 0.85 -and $rate -lt 1.15 -and $samples[$jump].clock -ge $secondStart - 1) { 'PASS' } else { 'FAIL' }) ("rate inside range 1 = {0:N3}; jump at sample {1}; last range starts {2:N2} s; samples (wall:clock) {3}" -f $rate, $jump, $secondStart, (($samples | ForEach-Object { '{0}:{1:N1}' -f $_.wall, $_.clock }) -join ' '))
    # wait until the preview has reached its end (clock stops changing), at most 40 s
    $lastC = -1; $still = 0; $sw2 = [Diagnostics.Stopwatch]::StartNew()
    while ($sw2.Elapsed.TotalSeconds -lt 40 -and $still -lt 3) { $c = Get-MfClock; if ($c -and [math]::Abs($c.sec - $lastC) -lt 0.05) { $still++ } else { $still = 0 }; if ($c) { $lastC = $c.sec }; Start-Sleep -Milliseconds 1200 }
    $atEnd = Get-MfClock
    # C7 Play after the end restarts from the first range
    $null = Click-MfBtn 'Odtwarzaj*'; Start-Sleep -Milliseconds 1500; $c1 = Get-MfClock; Start-Sleep -Milliseconds 3500; $c2 = Get-MfClock
    Add-MfStep 'C7-play-after-the-end-restarts-the-preview' $(if ($c1 -and $c2 -and $c2.sec -lt $first.end + 1 -and ($c2.sec - $c1.sec) -ge 0.5 -and $c2.sec -lt $secondStart - 1) { 'PASS' } else { 'FAIL' }) ("clock at the end {0}; 1.5 s after Play {1}; 5 s after Play {2}; range 1 ends at {3:N2} s (criterion: restarted inside range 1 and advancing)" -f $atEnd.text, $c1.text, $c2.text, $first.end)
    # C8 pause, then play: no rewind
    $okP = Click-MfBtn 'Pauza'; Start-Sleep -Milliseconds 900; $cp = Get-MfClock
    $null = Click-MfBtn 'Odtwarzaj*'; Start-Sleep -Milliseconds 2500; $cr = Get-MfClock
    Add-MfStep 'C8-pause-and-resume-does-not-rewind' $(if ($okP -and $cp -and $cr -and $cr.sec -ge $cp.sec - 0.3) { 'PASS' } else { 'FAIL' }) ("pause button found={0}; clock when paused {1}; 2.5 s after Play {2}" -f $okP, $cp.text, $cr.text)
    [void](Click-MfBtn 'Stop')
} catch { Add-MfStep 'SESSION' 'FAIL' $_.Exception.Message }
finally { if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
Start-Sleep -Milliseconds 1500
Add-MfStep 'RES-no-own-process-left' $(if (@(Get-Process -Name 'mf-library', 'mf-mediahelper' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" } catch { $false } }).Count -eq 0) { 'PASS' } else { 'FAIL' }) 'own processes after the session'
Add-MfStep 'zoom-scroll-cancel-in-the-real-window' 'NOT RUN' 'covered by the unit tests of the timeline (editor_ui::tests); not driven through the real window'
[pscustomobject]@{ task = 'task019'; id = 'L136-L137-real-window'; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
