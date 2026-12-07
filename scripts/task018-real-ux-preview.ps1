#requires -Version 7.0
<#
.SYNOPSIS
  Task 018, second part of the S6c settlement: does the JOINED PREVIEW jump over the skipped middle part? (The first settlement showed that Play at the end of the clip does not restart and that a
  ruler click did not move the playhead; it did not reach the gap.) Same frozen window, one PRIVATE COPY, isolated data folder, own window only; nothing is changed in the application.

  Hypothesis registered BEFORE the run (not changed after seeing results):
   H-PREVIEW  with two disjoint ranges, Stop (playhead to the start) and Play, the clock follows real time inside range 1 (+-15 % of the wall time) and, when range 1 ends, JUMPS to the start
              of range 2 (a step of at least 60 s between two samples taken 4 s apart); afterwards it follows real time again. REJECTED when no such jump is observed within 75 s.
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
    [MfInputFine]::DragFine($x0, $y, [int]($r.X + $r.Width * 0.2), 24, 12); Start-Sleep -Milliseconds 800
    [MfInputFine]::DragFine([int]($r.X + $r.Width * 0.8), $y, [int]($r.X + $r.Width - 2), 24, 12); Start-Sleep -Milliseconds 800
    $texts = Get-MfRangeTexts
    Add-MfStep 'P0-two-ranges' $(if ((Get-MfRangeCount) -eq 2) { 'PASS' } else { 'FAIL' }) ("ranges=$(Get-MfRangeCount); texts: $($texts -join ' | ')")
    $stop = Find-MfUi (Get-MfWin) 'Stop' 'Button'; if ($stop) { Invoke-MfUi $stop | Out-Null }; Start-Sleep -Milliseconds 800
    $c = Get-MfClock; Add-MfStep 'P1-after-stop' 'N/A' "clock after Stop: $($c.text)"
    $play = Find-MfUi (Get-MfWin) 'Odtwarzaj*' 'Button'; Invoke-MfUi $play | Out-Null
    $sw = [Diagnostics.Stopwatch]::StartNew(); $samples = @()
    while ($sw.Elapsed.TotalSeconds -lt 75) { $c = Get-MfClock; if ($c) { $samples += [pscustomobject]@{ wall = [math]::Round($sw.Elapsed.TotalSeconds, 1); clock = $c.sec } }; Start-Sleep -Milliseconds 3500 }
    $stop = Find-MfUi (Get-MfWin) 'Stop' 'Button'; if ($stop) { Invoke-MfUi $stop | Out-Null }
    $jump = $null
    for ($i = 1; $i -lt $samples.Count; $i++) { if ($samples[$i].clock - $samples[$i - 1].clock -ge 60) { $jump = "{0:N1} -> {1:N1} s between wall {2} s and {3} s" -f $samples[$i - 1].clock, $samples[$i].clock, $samples[$i - 1].wall, $samples[$i].wall; break } }
    $first = $samples | Select-Object -First 1; $inside = @($samples | Where-Object { $_.clock -lt 60 -and $_.wall -gt 1 })
    $rate = if ($inside.Count -ge 2) { ($inside[-1].clock - $inside[0].clock) / ($inside[-1].wall - $inside[0].wall) } else { $null }
    Add-MfStep 'H-PREVIEW-joined-preview-jumps-over-the-gap' $(if ($jump -and $rate -and $rate -gt 0.85 -and $rate -lt 1.15) { 'CONFIRMED' } else { 'REJECTED' }) ("clock rate inside range 1 = $([math]::Round($rate, 3)) x real time; jump: $jump; samples (wall s: clock s): $(($samples | ForEach-Object { '{0}:{1:N1}' -f $_.wall, $_.clock }) -join ' ')")
} catch { Add-MfStep 'SESSION' 'FAIL' $_.Exception.Message }
finally { if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
Start-Sleep -Milliseconds 1500
Add-MfStep 'RES-no-own-process-left' $(if (@(Get-Process -Name 'mf-library', 'mf-mediahelper' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" } catch { $false } }).Count -eq 0) { 'PASS' } else { 'FAIL' }) 'own processes after the session'
[pscustomobject]@{ task = 'task018'; id = 'S6c-preview-settlement'; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
