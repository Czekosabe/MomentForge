#requires -Version 7.0
<#
.SYNOPSIS
  UX-UI-R-T + UX-RES-01 (Task 017-T): ONE continuous real session of the real mf-library window on a SYNTHETIC library created here: timeline thumbnails and
  per-track waveforms of the open clip, zoom/scroll, player priority, resources before/after. Criteria: docs/phases/LIBRARY_EDITOR_UX.md section 13.5 (registered before the
  official run). Own window only (UI Automation + mouse on this window); nothing of the owner's is read.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Out, [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$exe = Join-Path $bin 'mf-library.exe'
foreach ($f in 'mf-library.exe', 'mf-mediahelper.exe', 'mf-artifacts.txt') { if (-not (Test-Path -LiteralPath (Join-Path $bin $f))) { throw "$f missing in $bin" } }
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$media = Join-Path $Root 'perf-results/task017t/media'
if ([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace -lt 25GB) { throw 'less than 25 GiB free: not measuring' }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class MfWheel {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, int d, UIntPtr e);
  public static void Vertical(int x, int y, int delta) { SetCursorPos(x, y); System.Threading.Thread.Sleep(60); mouse_event(0x0800, 0, 0, delta, UIntPtr.Zero); }
  public static void Horizontal(int x, int y, int delta) { SetCursorPos(x, y); System.Threading.Thread.Sleep(60); mouse_event(0x1000, 0, 0, delta, UIntPtr.Zero); }
}
'@
$run = Join-Path $Root ("perf-results/task017t/ui-run-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$clips = Join-Path $run 'clips'; $data = Join-Path $run 'data'
New-Item -ItemType Directory -Path $clips, $data | Out-Null
Copy-Item -LiteralPath (Join-Path $media 'tl_waves300.mp4') -Destination (Join-Path $clips 'wave_clip.mp4')
Copy-Item -LiteralPath (Join-Path $media 'tl_color300.mp4') -Destination (Join-Path $clips 'color_clip.mp4')
$srcHashes = Get-ChildItem -LiteralPath $clips -File | ForEach-Object { (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash }
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfUiResult([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host ("[{0}] {1} {2}" -f $Id, $Status, $Detail) }
function Wait-MfUi($win, [string]$Like, [string]$Type = '', [double]$Seconds = 10) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfUi $win $Like $Type; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }
    $null
}
function Get-MfUiTexts($win) { @(foreach ($e in (Get-MfUiAll $win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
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
function Get-MfUiTimelineRect($win) {
    $all = Get-MfUiAll $win
    $idx = -1; for ($i = 0; $i -lt $all.Count; $i++) { try { if ($all[$i].Current.Name -eq 'Ponów') { $idx = $i } } catch { continue } }
    if ($idx -lt 0) { return $null }
    for ($j = $idx + 1; $j -lt $all.Count; $j++) { try { $r = $all[$j].Current.BoundingRectangle; if ($r.Width -gt 250 -and $r.Height -gt 40 -and $r.Height -lt 140) { return $r } } catch { continue } }
    $null
}
function Get-MfUiGrid($win) {
    (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)).Current.BoundingRectangle
}
function Select-MfUiClip($win, [string]$Name) {
    Set-MfUiTextAfter $win 'Szukaj:' $Name | Out-Null; Start-Sleep -Milliseconds 1100
    $g = Get-MfUiGrid $win
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 800
    [bool](Get-MfUiTexts $win | Where-Object { $_ -like "$Name*" })
}
$pidCim = 0
function Get-MfSample([System.Diagnostics.Process]$P, [string]$Tag) {
    $P.Refresh()
    $io = Get-CimInstance Win32_Process -Filter "ProcessId=$($P.Id)" -ErrorAction SilentlyContinue
    $vram = $null
    try { $c = Get-Counter "\GPU Process Memory(pid_$($P.Id)*)\Dedicated Usage" -ErrorAction Stop; $vram = [math]::Round((($c.CounterSamples | Measure-Object CookedValue -Sum).Sum) / 1MB, 1) } catch { }
    [pscustomobject]@{ tag = $Tag; private_mib = [math]::Round($P.PrivateMemorySize64 / 1MB, 1); working_set_mib = [math]::Round($P.WorkingSet64 / 1MB, 1); vram_mib = $vram
        cpu_s = [math]::Round($P.TotalProcessorTime.TotalSeconds, 2); io_read_mib = [math]::Round($io.ReadTransferCount / 1MB, 1); io_write_mib = [math]::Round($io.WriteTransferCount / 1MB, 1); handles = $P.HandleCount; threads = $P.Threads.Count }
}
function Get-MfRunFfmpeg { @(Get-Process -Name ffmpeg -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$ffBin*" } catch { $false } }).Count }
$samples = [System.Collections.Generic.List[object]]::new()
$p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', $data, '--add-folder', $clips, '--ffmpeg-dir', $ffBin) -PassThru
Start-Sleep -Seconds 5
$shotPath = Join-Path $run 'editor-with-thumbs-and-waves.png'
try {
    $win = Get-MfUiRoot $p.Id
    if (-not $win) { Add-MfUiResult 'UI-T1' 'BLOCKED' 'the window did not appear'; throw 'no window' }
    $samples.Add((Get-MfSample $p 'library, before the editor'))
    $sel = Select-MfUiClip $win 'wave_clip'
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
    $opened = Wait-MfUi $win 'Edytor zakresów' 'Text' 15
    $tOpen = $sw.Elapsed.TotalSeconds
    Add-MfUiResult 'UI-T1 open' (($sel -and $opened -and $tOpen -le 15) ? 'PASS' : 'FAIL') "selected=$sel editor=$([bool]$opened) after $([math]::Round($tOpen, 1)) s"
    # UI-T2: assets visible
    $deadline = [Diagnostics.Stopwatch]::StartNew(); $thumbPx = 0; $wavePx = 0; $maxFf = 0; $notResp = 0
    while ($deadline.Elapsed.TotalSeconds -lt 20 -and ($thumbPx -lt 1500 -or $wavePx -lt 300)) {
        $maxFf = [math]::Max($maxFf, (Get-MfRunFfmpeg)); $p.Refresh(); if (-not $p.Responding) { $notResp++ }
        Start-Sleep -Milliseconds 700
        $win = Get-MfUiRoot $p.Id; $wr = $win.Current.BoundingRectangle
        $bmp = New-Object System.Drawing.Bitmap ([int]$wr.Width), ([int]$wr.Height)
        $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen([int]$wr.X, [int]$wr.Y, 0, 0, $bmp.Size); $g.Dispose()
        $tr = Get-MfUiTimelineRect $win
        $thumbPx = 0; $wavePx = 0
        if ($tr) {
            $x0 = [math]::Max(0, [int]($tr.X - $wr.X)); $y0 = [math]::Max(0, [int]($tr.Y - $wr.Y))
            for ($y = 0; $y -lt [int]$wr.Height; $y += 1) {
                for ($x = $x0; $x -lt [math]::Min([int]$wr.Width, $x0 + [int]$tr.Width); $x += 2) {
                    $c = $bmp.GetPixel($x, $y)
                    if ($y -ge $y0 -and $y -lt $y0 + [int]$tr.Height -and [math]::Abs($c.R - $c.B) -gt 60 -and -not ($c.R -lt 80 -and $c.G -gt 100 -and $c.B -gt 170)) { $thumbPx++ }
                    elseif ($y -ge $y0 + [int]$tr.Height -and [math]::Abs($c.R - 110) -le 12 -and [math]::Abs($c.G - 190) -le 12 -and [math]::Abs($c.B - 150) -le 12) { $wavePx++ }
                }
            }
        }
        if ($thumbPx -ge 1500 -and $wavePx -ge 300) { $bmp.Save($shotPath, [System.Drawing.Imaging.ImageFormat]::Png) }
        $bmp.Dispose()
    }
    $tAssets = $deadline.Elapsed.TotalSeconds
    Add-MfUiResult 'UI-T2 thumbnails and waveforms visible' (($thumbPx -ge 1500 -and $wavePx -ge 300) ? 'PASS' : 'FAIL') "colourful thumbnail pixels=$thumbPx (>=1500), waveform pixels=$wavePx (>=300) after $([math]::Round($tAssets, 1)) s; screenshot=$(if (Test-Path -LiteralPath $shotPath) { $shotPath } else { 'none' }); most ffmpeg at a time during the wait=$maxFf"
    $lbl = [bool](Find-MfUi $win 'Ścieżka 1*' '')
    Add-MfUiResult 'UI-T2b lane labels in the accessibility tree' ($lbl ? 'PASS' : 'NOT RUN') "lane labels are painted text; accessibility-tree presence=$lbl (not a failure when egui does not expose painter text)"
    Start-Sleep -Seconds 2
    $samples.Add((Get-MfSample $p 'editor open, thumbnails and waves complete'))
    # UI-T3: zoom + scroll with the wheel over the timeline
    $tr = Get-MfUiTimelineRect $win
    if ($tr) {
        $cx = [int]($tr.X + $tr.Width / 2); $cy = [int]($tr.Y + 40); $maxFf2 = 0; $notResp2 = 0; $pollSw = [Diagnostics.Stopwatch]::StartNew(); $respSw = [Diagnostics.Stopwatch]::StartNew()
        $steps = @(1..8 | ForEach-Object { , @('v', 120) }) + @(1..8 | ForEach-Object { , @('v', -120) }) + @(1..6 | ForEach-Object { , @('h', 120) })
        foreach ($s in $steps) {
            if ($s[0] -eq 'v') { [MfWheel]::Vertical($cx, $cy, $s[1]) } else { [MfWheel]::Horizontal($cx, $cy, $s[1]) }
            for ($k = 0; $k -lt 5; $k++) { Start-Sleep -Milliseconds 100; $maxFf2 = [math]::Max($maxFf2, (Get-MfRunFfmpeg)); $p.Refresh(); if (-not $p.Responding) { $notResp2++ } }
        }
        Start-Sleep -Seconds 3
        $old = @(Get-ChildItem -Path (Join-Path $env:TEMP 'MomentForge-timeline-*') -File -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -lt (Get-Date).AddSeconds(-30) }).Count
        Add-MfUiResult 'UI-T3 zoom and scroll' (($notResp2 -eq 0 -and $notResp -eq 0 -and $maxFf2 -le 1 -and $old -eq 0) ? 'PASS' : 'FAIL') "22 wheel steps; not-responding samples=$($notResp2 + $notResp); most ffmpeg at a time=$maxFf2; stale work files=$old"
    } else { Add-MfUiResult 'UI-T3 zoom and scroll' 'BLOCKED' 'timeline not found' }
    $samples.Add((Get-MfSample $p 'after the zoom and scroll sequence'))
    # UI-T4: playing has priority (more thumbnails/waves wished after a zoom while playing)
    $play = Find-MfUi $win 'Odtwarzaj*' 'Button'; if (-not $play) { $play = Find-MfUi $win '*Odtwórz*' 'Button' }; if (-not $play) { $play = Find-MfUi $win '▶*' 'Button' }
    if ($play) {
        $nameBefore = $play.Current.Name
        $clock = { (Get-MfUiTexts $win | Where-Object { $_ -match '^\d+:\d\d:\d\d\.\d{3} / ' } | Select-Object -First 1) }
        $c0 = & $clock
        Invoke-MfUi $play | Out-Null; Start-Sleep -Milliseconds 400
        [MfWheel]::Vertical($cx, $cy, 120); Start-Sleep -Seconds 3
        $ffPlaying = Get-MfRunFfmpeg
        $c1 = & $clock
        Add-MfUiResult 'UI-T4 player priority' (($ffPlaying -eq 0 -and $c1 -and $c1 -ne $c0) ? 'PASS' : 'FAIL') "play button '$nameBefore'; ffmpeg processes of this run while playing and zoomed=$ffPlaying; clock '$c0' -> '$c1'"
        Invoke-MfUi (Find-MfUi $win 'Pauza*' 'Button') | Out-Null
    } else { Add-MfUiResult 'UI-T4 player priority' 'BLOCKED' 'play button not found by name' }
    # close the editor
    $closeBtn = Find-MfUi $win 'Zamknij edytor*' 'Button'; if (-not $closeBtn) { $closeBtn = Find-MfUi $win 'Zamknij*' 'Button' }
    $closed = Invoke-MfUi $closeBtn
    Start-Sleep -Seconds 6
    $samples.Add((Get-MfSample $p 'editor closed +6 s (preview still open)'))
    $leftWork = @(Get-ChildItem -Path (Join-Path $env:TEMP 'MomentForge-timeline-*') -File -ErrorAction SilentlyContinue).Count
    $ffLeft = Get-MfRunFfmpeg
    $b = $samples[0]; $o = $samples[1]; $z = $samples[2]; $c = $samples[$samples.Count - 1]
    $resOk = ($c.private_mib - $b.private_mib) -le 20 -and ($o.private_mib - $b.private_mib) -le 120 -and ($z.private_mib - $b.private_mib) -le 120 -and $ffLeft -eq 0 -and $leftWork -eq 0 -and $closed
    Add-MfUiResult 'UX-RES-01 resources' ($resOk ? 'PASS' : 'FAIL') ("private: before=$($b.private_mib) open=$($o.private_mib) zoomed=$($z.private_mib) closed=$($c.private_mib) MiB (delta closed-before=$([math]::Round($c.private_mib - $b.private_mib, 1)), limit 20; open/zoomed limit 120); ffmpeg left=$ffLeft work files left=$leftWork; closed-click=$closed")
    # UX-RES-02 / UX-RES-03: close the preview too, then two more full cycles
    function Close-MfAll { $w = Get-MfUiRoot $p.Id; Invoke-MfUi (Find-MfUi $w 'Zamknij edytor*' 'Button') | Out-Null; Start-Sleep -Milliseconds 800; $w = Get-MfUiRoot $p.Id; Invoke-MfUi (Find-MfUi $w 'Zamknij' 'Button') | Out-Null; Start-Sleep -Seconds 6 }
    Close-MfAll
    $s2 = Get-MfSample $p 'cycle 1: editor and preview closed +6 s'; $samples.Add($s2)
    $res2 = (($s2.private_mib - $b.private_mib) -le 20 -and (Get-MfRunFfmpeg) -eq 0 -and @(Get-ChildItem -Path (Join-Path $env:TEMP 'MomentForge-timeline-*') -File -ErrorAction SilentlyContinue).Count -eq 0)
    Add-MfUiResult 'UX-RES-02 resources after closing editor and preview' ($res2 ? 'PASS' : 'FAIL') "private before=$($b.private_mib) -> closed all=$($s2.private_mib) MiB (delta $([math]::Round($s2.private_mib - $b.private_mib, 1)), limit 20)"
    $cyc = @($s2)
    foreach ($n in 2, 3) {
        $win = Get-MfUiRoot $p.Id
        [void](Select-MfUiClip $win 'wave_clip'); Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
        [void](Wait-MfUi $win 'Edytor zakresów' 'Text' 15); Start-Sleep -Seconds 4
        Close-MfAll
        $sx = Get-MfSample $p "cycle ${n}: editor and preview closed +6 s"; $samples.Add($sx); $cyc += $sx
    }
    $growth = $cyc[2].private_mib - $cyc[0].private_mib
    Add-MfUiResult 'UX-RES-03 growth over repeated cycles' (($growth -le 20) ? 'PASS' : 'FAIL') "private after cycle 1/2/3 = $($cyc[0].private_mib) / $($cyc[1].private_mib) / $($cyc[2].private_mib) MiB; growth cycle1->3 = $([math]::Round($growth, 1)) MiB (limit 20); handles $($cyc[0].handles) / $($cyc[1].handles) / $($cyc[2].handles)"
} catch { Add-MfUiResult 'SESSION' 'FAIL' $_.Exception.Message }
finally {
    $p.Refresh(); if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit(10000) | Out-Null }
    Start-Sleep -Seconds 1
    $after = Get-ChildItem -LiteralPath $clips -File | ForEach-Object { (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash }
    $same = (@($srcHashes) -join ',') -eq (@($after) -join ',')
    $procLeft = @(Get-Process -Id $p.Id -ErrorAction SilentlyContinue).Count + (Get-MfRunFfmpeg) + @(Get-Process -Name mf-mediahelper -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" } catch { $false } }).Count
    Add-MfUiResult 'UI-T5 originals and processes' (($same -and $procLeft -eq 0) ? 'PASS' : 'FAIL') "library copies byte-identical=$same; own processes left=$procLeft"
    [pscustomobject]@{ task = '017-T'; run_dir = $run; results = $results; samples = $samples } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
}
if (@($results | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count) { exit 1 }
