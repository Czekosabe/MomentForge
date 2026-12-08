#requires -Version 7.0
<#
.SYNOPSIS
  Task 024 (review remediation, section 6): REAL-WINDOW scenarios of the product (mf-library window), guarded (scripts/ui-guard-lib.ps1), synthetic media only.
.DESCRIPTION
  Scenario Playback (-Container mp4|mkv): HEVC clip in the experimental FFmpeg mode. Criteria (registered before the run):
    HEVC-UX-R/off     mode OFF: the HEVC clip is refused with a visible reason, no decoder line, no silent backend switch.
    HEVC-PLY-R/open   mode ON: "Dekoder: FFmpeg (eksperymentalny)" is shown and the first picture is frame <= 2 (frame number decoded from the PIXELS of the preview).
    HEVC-PLY-R/play   5 s of playback: decoded frame numbers never go backwards, advance 27..33 frames/s (wall clock), and every picture lies inside the bracket of the
                      position text read just before/after the screenshot (+-0.15 s).
    HEVC-PLY-R/pause-resume   pause freezes the picture and the position text (3 samples), resume advances.
    HEVC-AUD-W        audio (objective, own process only): the level meter of this process's Windows audio session shows sound while playing (peak >= 0.02), silence while
                      paused (peak < 0.002 after 1 s) and after Stop; no sound is captured, only the session peak value is read. A/V sync of the PLAYER is not measurable
                      with a level meter: it stays NOT RUN (HEVC-AVSYNC-W) with a manual instruction; A/V sync of the written FILES is verified by run-task024-hevc.ps1.
    HEVC-SEEK-R       11 slider drags while paused + 1 while playing: the window reports a position within 0.1 s of the target and the picture shown belongs to it
                      (picture in [pos - 1 frame, pos + 0.1 s + 1 frame]); targets cross GOP boundaries forward and backward.
    HEVC-UX-R/on      the process answers throughout; every UI call < 1500 ms; Stop and Zamknij work; the decoder line is gone after Zamknij; private memory growth < 200 MiB.
    HEVC-UX-R/cleanup the own process has exited; nothing of this run is left.
    SOURCE-SAFE-R/window   source and library copy have the same SHA-256 before and after.
  Guard: every mouse input is preceded by the foreground/ownership checks of ui-guard-lib.ps1; a failed check ABORTS the scenario (status BLOCKED for the rest, never a pass).
  Statuses: PASS / FAIL / BLOCKED / NOT RUN only.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Run,
    [string]$Container = 'mp4',
    [string]$Exe = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target\release\mf-library.exe'),
    [string]$Media = (Join-Path (Split-Path -Parent $PSScriptRoot) 'perf-results\task024\media-hevc-r2'),
    [string]$Tag = 'run'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
if (Test-Path -LiteralPath $Run) { throw "refusing to reuse $Run" }
. (Join-Path $PSScriptRoot 'ui-guard-lib.ps1')
Assert-MfUiGuardedInvoke
Add-Type -ReferencedAssemblies 'System.Drawing.Common', 'System.Drawing.Primitives', 'System.Runtime.InteropServices', 'System.Linq' -TypeDefinition @'
using System; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices;
public static class MfFrame {
  // Finds the video picture in region (rx,ry,rw,rh) of bmp (bbox of strongly saturated pixels = the colour bars) and decodes the 16-bit number strip.
  public static int[] Decode(Bitmap bmp, int rx, int ry, int rw, int rh) {
    var r = new Rectangle(0, 0, bmp.Width, bmp.Height);
    var d = bmp.LockBits(r, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
    try {
      int stride = d.Stride; byte[] buf = new byte[stride * bmp.Height]; Marshal.Copy(d.Scan0, buf, 0, buf.Length);
      int left = int.MaxValue, right = -1, top = int.MaxValue;
      for (int y = ry; y < ry + rh && y < bmp.Height; y++) for (int x = rx; x < rx + rw && x < bmp.Width; x++) {
        int o = y * stride + x * 4; int R = buf[o + 2], G = buf[o + 1], B = buf[o];
        int mx = Math.Max(R, Math.Max(G, B)), mn = Math.Min(R, Math.Min(G, B));
        if (mx - mn >= 200 && mx >= 200) { if (x < left) left = x; if (x > right) right = x; if (y < top) top = y; }
      }
      if (right < 0 || right - left < 200) return new int[] { -1, 0, 0, 0, 0 };
      double s = (right - left + 1) / 1920.0; int id = 0;
      for (int k = 0; k < 16; k++) {
        int x = (int)Math.Round(left + (16 * k + 8) * s), y = top + 2; int o = y * stride + x * 4;
        double luma = 0.299 * buf[o + 2] + 0.587 * buf[o + 1] + 0.114 * buf[o];
        if (luma > 128) id |= (1 << k);
      }
      return new int[] { id, left, top, right - left + 1, 1 };
    } finally { bmp.UnlockBits(d); }
  }
}
'@
New-Item -ItemType Directory -Force -Path $Run | Out-Null
$clips = Join-Path $Run 'clips'; $data = Join-Path $Run 'data'
New-Item -ItemType Directory -Force -Path $clips, $data | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
function Add-Res([string]$Id, [string]$Status, [string]$Text) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; text = $Text }); Write-Host ("[{0}] {1} {2}" -f $Id, $Status, $Text) }
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$clipName = "hv30_closed.$Container"
$src = Join-Path $Media $clipName
$srcHash = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash
Copy-Item -LiteralPath $src -Destination (Join-Path $clips $clipName)
$exeHash = (Get-FileHash -LiteralPath $Exe -Algorithm SHA256).Hash

function Get-MfVideoRegion($r, $origin) {
    $cap = Find-MfUi $r 'Podgląd' 'Text'; $btn = Find-MfUi $r 'Zamknij' 'Button'
    if (-not $cap -or -not $btn) { return $null }
    $cb = $cap.Current.BoundingRectangle; $bb = $btn.Current.BoundingRectangle
    [pscustomobject]@{ x = [int]($cb.X - $origin.Left); y = [int]($cb.Y + $cb.Height - $origin.Top); w = [int]($origin.Right - $cb.X); h = [int]($bb.Y - ($cb.Y + $cb.Height) - 2) }
}
function Get-MfPos($r) {
    foreach ($e in (Get-MfUiAll $r)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text' -and $e.Current.Name -match '^(\d+):(\d{2})\.(\d) / ') { return [int]$Matches[1] * 60 + [int]$Matches[2] + [int]$Matches[3] / 10.0 } } catch { continue } }
    $null
}
function Get-MfFrameNow($reg) {
    $bmp = Get-MfUiWindowShot
    try { $d = [MfFrame]::Decode($bmp, $reg.x, $reg.y, $reg.w, $reg.h) } finally { $bmp.Dispose() }
    [pscustomobject]@{ id = $d[0]; ok = ($d[4] -eq 1); width = $d[3]; wall = [Diagnostics.Stopwatch]::GetTimestamp() }
}
function Get-MfSecs([long]$a, [long]$b) { ($b - $a) / [Diagnostics.Stopwatch]::Frequency }
function Get-MfOrigin { $h = Get-MfUiOwnHwnd; $rc = New-Object MfWin+RECT; [void][MfWin]::GetWindowRect($h, [ref]$rc); $rc }

$aborted = $null
$p = $null; $mem0 = 0; $memMax = 0; $responding = $true
try {
    $p = Start-MfUiProcess -Exe $Exe -ArgumentList @('--data-dir', "`"$data`"", '--add-folder', "`"$clips`"", '--ffmpeg-dir', "`"$ff`"", '--window-size', '1100x700') -WaitSec 8
    $r = Get-MfUiRoot $p.Id
    Initialize-MfUiGuard
    $mem0 = $p.PrivateMemorySize64 / 1MB
    # ---- HEVC-UX-R/off
    [void](Invoke-MfUi (Find-MfUi $r $clipName 'Button')); Start-Sleep -Milliseconds 400
    [void](Invoke-MfUi (Find-MfUi $r 'Otwórz klip' 'Button')); Start-Sleep -Seconds 1
    $reason = @(Get-MfUiAll $r | Where-Object { try { $_.Current.Name -match 'tryb eksperymentalny|trybie eksperymentalnym|HEVC' -and $_.Current.Name.Length -gt 40 } catch { $false } } | ForEach-Object { $_.Current.Name }) | Select-Object -First 1
    $decoderOff = Find-MfUi $r 'Dekoder:*' 'Text'
    if ($reason -and -not $decoderOff) { Add-Res 'HEVC-UX-R/off' 'PASS' "mode off: refused with a visible reason: [$($reason.Substring(0, [Math]::Min(150, $reason.Length)))]; no decoder line shown" }
    else { Add-Res 'HEVC-UX-R/off' 'FAIL' "mode off: reason=[$reason] decoderLine=$([bool]$decoderOff)" }
    # ---- mode ON, open
    $cb = Find-MfUi $r 'Tryb eksperymentalny*' 'CheckBox'
    $sw = [Diagnostics.Stopwatch]::StartNew(); [void](Invoke-MfUi $cb); $latToggle = $sw.ElapsedMilliseconds; Start-Sleep -Milliseconds 400
    [void](Invoke-MfUi (Find-MfUi $r $clipName 'Button')); Start-Sleep -Milliseconds 300
    $sw.Restart(); [void](Invoke-MfUi (Find-MfUi $r 'Otwórz klip' 'Button')); $latOpen = $sw.ElapsedMilliseconds
    Start-Sleep -Seconds 3
    $origin = Get-MfOrigin
    $reg = Get-MfVideoRegion $r $origin
    $dec = Find-MfUi $r 'Dekoder:*' 'Text'; $decText = if ($dec) { $dec.Current.Name } else { '' }
    $f0 = Get-MfFrameNow $reg; $pos0 = Get-MfPos $r
    $okOpen = $decText -like '*FFmpeg (eksperymentalny)*' -and $f0.ok -and $f0.id -le 2
    Add-Res 'HEVC-PLY-R/open' $(if ($okOpen) { 'PASS' } else { 'FAIL' }) "decoder line [$decText]; first frame id $($f0.id) (picture found=$($f0.ok), width $($f0.width) px), position $pos0 s; toggle ${latToggle} ms, open ${latOpen} ms"
    # ---- play 5 s
    $lat = [System.Collections.Generic.List[long]]::new()
    $sw.Restart(); $okPlay = Invoke-MfUi (Find-MfUi $r 'Odtwarzaj' 'Button'); $lat.Add($sw.ElapsedMilliseconds)
    $t0 = [Diagnostics.Stopwatch]::GetTimestamp(); $samples = @(); $peaks = @()
    while ((Get-MfSecs $t0 ([Diagnostics.Stopwatch]::GetTimestamp())) -lt 5.0) {
        $pb = Get-MfPos $r; $f = Get-MfFrameNow $reg; $pa2 = Get-MfPos $r
        $samples += [pscustomobject]@{ t = (Get-MfSecs $t0 $f.wall); id = $f.id; ok = $f.ok; pos_before = $pb; pos_after = $pa2 }
        $peaks += (Get-MfUiAudioPeak)
        $p.Refresh(); $memMax = [Math]::Max($memMax, $p.PrivateMemorySize64 / 1MB); if (-not $p.Responding) { $responding = $false }
    }
    $good = @($samples | Where-Object { $_.ok })
    $mono = $true; for ($i = 1; $i -lt $good.Count; $i++) { if ($good[$i].id -lt $good[$i - 1].id) { $mono = $false } }
    $rate = if ($good.Count -ge 2 -and ($good[-1].t - $good[0].t) -gt 1) { ($good[-1].id - $good[0].id) / ($good[-1].t - $good[0].t) } else { -1 }
    $agree = @($good | Where-Object { $null -eq $_.pos_before -or $null -eq $_.pos_after -or ($_.id / 30.0) -lt ([Math]::Min($_.pos_before, $_.pos_after) - 0.15) -or ($_.id / 30.0) -gt ([Math]::Max($_.pos_before, $_.pos_after) + 0.15) }).Count
    Add-Res 'HEVC-PLY-R/play' $(if ($okPlay -and $good.Count -ge 8 -and $mono -and $rate -ge 27 -and $rate -le 33 -and $agree -eq 0) { 'PASS' } else { 'FAIL' }) ("samples $($samples.Count) ($($good.Count) decodable), ids $($good[0].id)..$($good[-1].id), monotonic=$mono, advance $([Math]::Round($rate, 1)) frames/s, pictures outside the position bracket: $agree")
    $maxPeakPlay = ($peaks | Measure-Object -Maximum).Maximum
    $samples | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $Run "play-samples-$Tag.json") -Encoding utf8
    # ---- pause / resume + audio silence while paused
    $sw.Restart(); [void](Invoke-MfUi (Find-MfUi $r 'Pauza' 'Button')); $lat.Add($sw.ElapsedMilliseconds)
    Start-Sleep -Milliseconds 1000
    $peakPaused = ((1..3 | ForEach-Object { Get-MfUiAudioPeak; Start-Sleep -Milliseconds 150 }) | Measure-Object -Maximum).Maximum
    $pa = @(1..3 | ForEach-Object { $x = Get-MfFrameNow $reg; $x | Add-Member pos (Get-MfPos $r) -PassThru; Start-Sleep -Milliseconds 400 })
    $frozen = (@($pa.id | Select-Object -Unique).Count -eq 1) -and (@($pa.pos | Select-Object -Unique).Count -eq 1) -and $pa[0].ok
    $sw.Restart(); [void](Invoke-MfUi (Find-MfUi $r 'Odtwarzaj' 'Button')); $lat.Add($sw.ElapsedMilliseconds)
    Start-Sleep -Milliseconds 1200
    $rs = Get-MfFrameNow $reg; $peakResumed = ((1..4 | ForEach-Object { Get-MfUiAudioPeak; Start-Sleep -Milliseconds 150 }) | Measure-Object -Maximum).Maximum
    Add-Res 'HEVC-PLY-R/pause-resume' $(if ($frozen -and $rs.ok -and $rs.id -gt $pa[0].id) { 'PASS' } else { 'FAIL' }) "paused: ids $($pa.id -join ',') positions $($pa.pos -join ','); after resume id $($rs.id)"
    $audioOk = ($maxPeakPlay -ge 0.02) -and ($peakPaused -ge 0 -and $peakPaused -lt 0.002) -and ($peakResumed -ge 0.02)
    Add-Res 'HEVC-AUD-W' $(if ($audioOk) { 'PASS' } elseif ($maxPeakPlay -lt 0) { 'BLOCKED' } else { 'FAIL' }) "audio session level of THIS process (peak 0..1): while playing max $([Math]::Round($maxPeakPlay, 3)) (need >= 0.02), paused $([Math]::Round($peakPaused, 4)) (need < 0.002), after resume $([Math]::Round($peakResumed, 3)); only the level meter of the own session was read, no sound captured"
    Add-Res 'HEVC-AVSYNC-W' 'NOT RUN' 'A/V sync of the PLAYER cannot be measured with a level meter (constant tone amplitude); manual: play hv30_closed (frame counter in the picture, tone pitch steps every 0.1 s) and listen/compare; file-level sync is verified by run-task024-hevc.ps1'
    [void](Invoke-MfUi (Find-MfUi $r 'Pauza' 'Button')); Start-Sleep -Milliseconds 500
    # ---- seek
    $sliders = @(Get-MfUiAll $r | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Slider' -and $_.Current.Name -eq '' } catch { $false } })
    $seekEl = $sliders[0]; $dur = 8.0
    $rows = @(); $badSeek = 0
    foreach ($ts in 0.9, 2.3, 5.1, 3.9, 1.95, 2.04, 7.5, 4.05, 0.3, 6.0, 2.0) {
        $sb = $seekEl.Current.BoundingRectangle
        $x = [int]($sb.X + 10 + ($ts / $dur) * ($sb.Width - 20)); $y = [int]($sb.Y + $sb.Height / 2)
        Send-MfGuardedDrag ($x - 8) $y $x $y 8
        Start-Sleep -Milliseconds 1500
        $f = Get-MfFrameNow $reg; $pp = Get-MfPos $r
        $moved = $null -ne $pp -and $f.ok -and [Math]::Abs($f.id / 30.0 - $ts) -le 0.1
        $match = $f.ok -and $null -ne $pp -and ($f.id / 30.0) -ge ($pp - 0.0334) -and ($f.id / 30.0) -le ($pp + 0.1334)
        if (-not ($moved -and $match)) { $badSeek++ }
        $rows += [pscustomobject]@{ target_s = $ts; reported_pos = $pp; shown_id = $f.id; shown_s = [Math]::Round($f.id / 30.0, 3); moved = $moved; picture_matches_position = $match }
    }
    [void](Invoke-MfUi (Find-MfUi $r 'Odtwarzaj' 'Button')); Start-Sleep -Milliseconds 600
    $sb = $seekEl.Current.BoundingRectangle; $x = [int]($sb.X + 10 + (1.0 / $dur) * ($sb.Width - 20)); $y = [int]($sb.Y + $sb.Height / 2)
    Send-MfGuardedDrag ($x - 8) $y $x $y 8; Start-Sleep -Milliseconds 1200
    $pl1 = Get-MfFrameNow $reg; Start-Sleep -Milliseconds 800; $pl2 = Get-MfFrameNow $reg
    $playSeekOk = $pl1.ok -and $pl2.ok -and $pl1.id -ge 20 -and $pl1.id -le 80 -and $pl2.id -gt $pl1.id
    if (-not $playSeekOk) { $badSeek++ }
    $rows | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $Run "seek-rows-$Tag.json") -Encoding utf8
    Add-Res 'HEVC-SEEK-R' $(if ($badSeek -eq 0) { 'PASS' } else { 'FAIL' }) ("$($rows.Count) paused slider seeks + 1 while playing; failures: $badSeek; while playing: ids $($pl1.id) -> $($pl2.id) ok=$playSeekOk; " + (($rows | ForEach-Object { "$($_.target_s)s->$($_.reported_pos)s/id$($_.shown_id)" }) -join ' '))
    [void](Invoke-MfUi (Find-MfUi $r 'Pauza' 'Button')); Start-Sleep -Milliseconds 300
    $sw.Restart(); [void](Invoke-MfUi (Find-MfUi $r 'Stop' 'Button')); $lat.Add($sw.ElapsedMilliseconds); Start-Sleep -Milliseconds 800
    $peakStopped = Get-MfUiAudioPeak
    $sw.Restart(); [void](Invoke-MfUi (Find-MfUi $r 'Zamknij' 'Button')); $lat.Add($sw.ElapsedMilliseconds); Start-Sleep -Milliseconds 800
    $decAfter = Find-MfUi $r 'Dekoder:*' 'Text'
    $p.Refresh(); $memEnd = $p.PrivateMemorySize64 / 1MB
    $maxLat = ($lat | Measure-Object -Maximum).Maximum
    Add-Res 'HEVC-UX-R/on' $(if ($responding -and $maxLat -lt 1500 -and -not $decAfter -and (($memMax - $mem0) -lt 200) -and $peakStopped -lt 0.002) { 'PASS' } else { 'FAIL' }) ("responded throughout=$responding; invoke latencies ms: $($lat -join ',') (max $maxLat); decoder line gone=$(-not $decAfter); audio peak after Stop $([Math]::Round($peakStopped, 4)); private MiB start $([Math]::Round($mem0, 1)) max $([Math]::Round($memMax, 1)) end $([Math]::Round($memEnd, 1))")
    # ---- HEVC-RES-W: repeated open / play / stop / close cycles: private memory and handles stay BOUNDED (criterion registered after run a showed +262 MiB with audio on
    # the first playback, vs +160 MiB with --no-audio in the review runs: is it a plateau or a leak?). Cycle 1 is the reference; cycles 2-4 must stay within +64 MiB / +60 handles.
    $memCycle = @(); $hndCycle = @()
    foreach ($c in 1..4) {
        [void](Invoke-MfUi (Find-MfUi $r $clipName 'Button')); Start-Sleep -Milliseconds 300
        [void](Invoke-MfUi (Find-MfUi $r 'Otwórz klip' 'Button')); Start-Sleep -Seconds 2
        [void](Invoke-MfUi (Find-MfUi $r 'Odtwarzaj' 'Button')); Start-Sleep -Seconds 3
        [void](Invoke-MfUi (Find-MfUi $r 'Stop' 'Button')); Start-Sleep -Milliseconds 600
        [void](Invoke-MfUi (Find-MfUi $r 'Zamknij' 'Button')); Start-Sleep -Seconds 1
        $p.Refresh(); $memCycle += [Math]::Round($p.PrivateMemorySize64 / 1MB, 1); $hndCycle += $p.HandleCount
    }
    $resOk = (($memCycle[3] - $memCycle[0]) -lt 64) -and (($hndCycle[3] - $hndCycle[0]) -lt 60) -and $p.Responding
    Add-Res 'HEVC-RES-W' $(if ($resOk) { 'PASS' } else { 'FAIL' }) "4 open/play/stop/close cycles: private MiB after each $($memCycle -join ' / ') (cycle 4 - cycle 1 = $([Math]::Round($memCycle[3] - $memCycle[0], 1)), limit < 64), handles $($hndCycle -join ' / ') (limit < +60)"} catch {
    $aborted = $_
    $isGuard = $_.Exception -is [MfUiGuardAbort]
    Add-Res $(if ($isGuard) { 'GUARD-ABORT' } else { 'SCENARIO-ERROR' }) $(if ($isGuard) { 'BLOCKED' } else { 'FAIL' }) "$($_.Exception.Message) (at $($_.InvocationInfo.ScriptLineNumber))"
} finally {
    Stop-MfUiProcess
}
Start-Sleep -Milliseconds 700
$left = if ($p) { @(Get-Process -Id $p.Id -ErrorAction SilentlyContinue).Count } else { 0 }
Add-Res 'HEVC-UX-R/cleanup' $(if ($left -eq 0) { 'PASS' } else { 'FAIL' }) "own process exited (leftovers of this run: $left)"
$srcHash2 = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash; $copyHash = (Get-FileHash -LiteralPath (Join-Path $clips $clipName) -Algorithm SHA256).Hash
Add-Res 'SOURCE-SAFE-R/window' $(if ($srcHash -eq $srcHash2 -and $srcHash -eq $copyHash) { 'PASS' } else { 'FAIL' }) 'source and the library copy unchanged after the window scenario (SHA-256)'
[pscustomobject]@{ stage = 'task024-remediation'; container = $Container; exe_sha256 = $exeHash; clip_sha256 = $srcHash; guard_log = @(Get-MfUiGuardLog); results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $Run "result-$Tag.json") -Encoding utf8
if (@($results | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count) { exit 1 } else { exit 0 }
