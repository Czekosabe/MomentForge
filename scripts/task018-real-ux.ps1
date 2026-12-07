#requires -Version 7.0
<#
.SYNOPSIS
  Task 018, REAL-LIB-01 / REAL-UX-01 / REAL-EDIT-01 / REAL-RES-01: the real mf-library window of the frozen build on PRIVATE COPIES of real recordings, with an isolated database,
  data folder and caches. Real mouse / UI Automation actions on the program's OWN window only. Nothing is read from the owner's library or database.
  The result file lists numbers and statuses; screenshots (which show private content) go to the private run folder only and are never opened by the agent.

  Phase Lib  (REAL-LIB-01): the folder of the five copies is added at start; time from process start to the full count and to the full set of cached thumbnails,
                           database read-back (duration/size/resolution/fps/tracks against ffprobe), a text filter and the favourites filter, resources.
  Phase Edit (REAL-UX-01 + REAL-EDIT-01 + REAL-RES-01) on ONE copy (-Clip, -DurationS): copy appears without a rescan -> open -> editor -> thumbnails and waveforms -> first and
                           last minute selected with the mouse (the middle skipped) -> total length checked -> undo / redo -> joined preview played -> track setting changed ->
                           abrupt kill -> restart -> recovery offer -> same ranges and settings back -> export with a size limit -> verified result opened and played ->
                           close -> resources recovered. Resources of the whole process tree are sampled at every step (private bytes, working set, handles, threads, CPU time,
                           logical read bytes, helper processes, GPU dedicated memory of the window process).

  CRITERIA (registered before the official run; statuses PASS / FAIL / BLOCKED / NOT RUN / N/A only):
   LIB-1  five clips counted in the view <= 60 s after the start; LIB-2 five thumbnails cached <= 120 s; LIB-3 database values equal ffprobe (duration +-2 ms... see script), size exact;
   LIB-4  text filter shows exactly the matching clip and the full view returns; LIB-5 favourites filter on an empty favourite set shows 0 and returns to 5; LIB-6 originals unchanged.
   UX-1.. as UX-FINAL-01 steps S1..S14, with: two disjoint ranges that cover the first and the last minute (total shown within +-3 s of 120 s), undo -> 1 range, redo -> same 2 ranges,
          export with the 100 MB limit button (bytes <= 100000000), result decodes without errors outside the program, duration within +-3 s of the shown total.
   RES-1  after the last own window is closed no own process remains; RES-2 helper processes do not outlive the window. Memory/handle values are REPORTED (no pass threshold here:
          the historical UX-RES-01 FAIL and its thresholds are kept untouched; a short run is not a proof of the absence of a leak).
  Never overwrites its result file.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Lib', 'Edit')][string]$Phase,
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Priv,
    [Parameter(Mandatory)][string]$Out,
    [string]$Clip = '', [double]$DurationS = 0, [string]$LimitButton = '100 MB', [int64]$LimitBytes = 100000000, [switch]$NoAudio
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
if ([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($root)).AvailableFreeSpace -lt 25GB) { throw 'less than 25 GiB free: not running' }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$exe = Join-Path $bin 'mf-library.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$ffprobe = Join-Path $ffBin 'ffprobe.exe'; $ffmpeg = Join-Path $ffBin 'ffmpeg.exe'
$work = Join-Path $Priv ("ui-$Phase-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$data = Join-Path $work 'data'; $shots = Join-Path $work 'shots'; $rec = Join-Path $work 'rec'
New-Item -ItemType Directory -Path $data, $shots | Out-Null
$results = [System.Collections.Generic.List[object]]::new(); $samples = [System.Collections.Generic.List[object]]::new()
function Add-MfStep([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host "$Status $Id - $Detail" }
function Get-MfUiTexts($Win) { @(foreach ($e in (Get-MfUiAll $Win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
function Wait-MfUi($win, [string]$Like, [string]$Type = '', [double]$Seconds = 10) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfUi $win $Like $Type; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }
    $null
}
function Get-MfClipCount($Win) { foreach ($t in (Get-MfUiTexts $Win)) { if ($t -match '^(\d+) klip.w w widoku') { return [int]$Matches[1] } }; -1 }
function Wait-MfCount($Win, [int]$Want, [double]$Seconds) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $Win = Get-MfUiRoot $script:p.Id; if ($Win -and (Get-MfClipCount $Win) -eq $Want) { return $sw.Elapsed.TotalMilliseconds }; Start-Sleep -Milliseconds 120 }; -1 }
function Get-MfRangeCount($Win) { foreach ($t in (Get-MfUiTexts $Win)) { if ($t -match '^Zakresy: (\d+)') { return [int]$Matches[1] } }; -1 }
function Wait-MfRanges($Win, [int]$Want, [double]$Seconds) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $Win = Get-MfUiRoot $script:p.Id; if ($Win -and (Get-MfRangeCount $Win) -eq $Want) { return $true }; Start-Sleep -Milliseconds 150 }; $false }
function Get-MfUiTimelineRect($win) {
    $all = Get-MfUiAll $win; $idx = -1
    for ($i = 0; $i -lt $all.Count; $i++) { try { if ($all[$i].Current.Name -eq 'Ponów') { $idx = $i } } catch { continue } }
    if ($idx -lt 0) { return $null }
    for ($j = $idx + 1; $j -lt $all.Count; $j++) { try { $r = $all[$j].Current.BoundingRectangle; if ($r.Width -gt 250 -and $r.Height -gt 40 -and $r.Height -lt 140) { return $r } } catch { continue } }
    $null
}
function Get-MfRangeTexts($Win) { @(Get-MfUiAll $Win | ForEach-Object { try { $_.Current.Name } catch { '' } } | Where-Object { $_ -match '\d:\d\d:\d\d\.\d{3}' -and $_ -notmatch ' / ' -and $_ -notmatch '^zaznaczony zakres' } | Sort-Object) }
function Get-MfMuteStates($Win) {
    @(Get-MfUiAll $Win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.CheckBox' -and $_.Current.Name -ceq 'wycisz' } catch { $false } } | ForEach-Object {
        $pat = $null; if ($_.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { [string]$pat.Current.ToggleState } else { '?' } })
}
function Save-MfShot($Win, [string]$Name) {
    try { $wr = $Win.Current.BoundingRectangle; $bmp = New-Object System.Drawing.Bitmap ([int]$wr.Width), ([int]$wr.Height)
        $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen([int]$wr.X, [int]$wr.Y, 0, 0, $bmp.Size); $g.Dispose()
        $bmp.Save((Join-Path $shots $Name), [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose() } catch { }
}
function Get-MfOwn { @(Get-Process -Name 'mf-library', 'mf-mediahelper', 'ffmpeg' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" -or $_.Path -like "$ffBin*" } catch { $false } }) }
function Get-MfT18Res([string]$Tag, [int]$MainPid, [switch]$Gpu) {
    $own = @(Get-MfOwn); $priv = 0; $ws = 0; $h = 0; $th = 0; $cpu = 0.0; $io = 0.0
    foreach ($q in $own) { try { $q.Refresh(); $priv += $q.PrivateMemorySize64; $ws += $q.WorkingSet64; $h += $q.HandleCount; $th += $q.Threads.Count; $cpu += $q.TotalProcessorTime.TotalSeconds
            $c = Get-CimInstance Win32_Process -Filter "ProcessId=$($q.Id)" -ErrorAction SilentlyContinue; if ($c) { $io += [double]$c.ReadTransferCount } } catch { } }
    $win = $null; $mainP = $own | Where-Object Id -eq $MainPid | Select-Object -First 1
    $vram = $null; $gpuU = $null
    try { $c = Get-Counter "\GPU Process Memory(pid_${MainPid}*)\Dedicated Usage" -ErrorAction Stop; $vram = [math]::Round((($c.CounterSamples | Measure-Object CookedValue -Sum).Sum) / 1MB, 1) } catch { }
    if ($Gpu) { try { $c = Get-Counter "\GPU Engine(pid_${MainPid}*)\Utilization Percentage" -ErrorAction Stop; $gpuU = [math]::Round((($c.CounterSamples | Measure-Object CookedValue -Sum).Sum), 1) } catch { } }
    $row = [pscustomobject]@{ tag = $Tag; t = (Get-Date).ToString('HH:mm:ss'); processes = $own.Count
        window_private_mib = if ($mainP) { [math]::Round($mainP.PrivateMemorySize64 / 1MB, 1) } else { $null }; window_ws_mib = if ($mainP) { [math]::Round($mainP.WorkingSet64 / 1MB, 1) } else { $null }
        tree_private_mib = [math]::Round($priv / 1MB, 1); tree_ws_mib = [math]::Round($ws / 1MB, 1); handles = $h; threads = $th; cpu_s = [math]::Round($cpu, 2); logical_read_mib = [math]::Round($io / 1MB, 1)
        vram_mib = $vram; gpu_util_pct = $gpuU }
    $samples.Add($row); $row
}
function Start-MfWindow([string]$Folder, [string]$DataDir, [switch]$Mute) {
    $a = @('--data-dir', $DataDir, '--add-folder', $Folder, '--ffmpeg-dir', $ffBin); if ($Mute) { $a += '--no-audio' }
    Start-Process -FilePath $exe -ArgumentList ($a | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -PassThru
}
function Get-MfSha([string]$F) { (Get-FileHash -LiteralPath $F -Algorithm SHA256).Hash }
$p = $null
try {
    if ($Phase -eq 'Lib') {
        $folder = Join-Path $Priv 'corpus'
        $map = Get-Content -LiteralPath (Join-Path $Priv 'corpus-map-private.json') -Raw | ConvertFrom-Json
        $hash0 = @{}; foreach ($m in $map) { $hash0[$m.id] = Get-MfSha (Join-Path $folder ($m.id + '.mp4')) }
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $p = Start-MfWindow $folder $data -Mute
        $win = $null; while (-not $win -and $sw.Elapsed.TotalSeconds -lt 30) { Start-Sleep -Milliseconds 100; $win = Get-MfUiRoot $p.Id }
        $tWin = $sw.Elapsed.TotalMilliseconds
        Start-Sleep -Milliseconds 1500
        $null = Get-MfT18Res 'lib-start' $p.Id
        $ms5 = Wait-MfCount $win 5 60; $tCount = $sw.Elapsed.TotalMilliseconds
        $null = Get-MfT18Res 'lib-counted' $p.Id
        Add-MfStep 'LIB-1-five-clips-in-view' $(if ($ms5 -ge 0 -and $tCount -le 60000) { 'PASS' } else { 'FAIL' }) ("window visible after {0} ms; five clips counted after {1} ms from the process start (folder given at start; native folder picker not automated)" -f [math]::Round($tWin), [math]::Round($tCount))
        $thumbDir = Join-Path $data 'thumbs'; $nth = 0
        while ($sw.Elapsed.TotalSeconds -lt 120) { $nth = @(Get-ChildItem -LiteralPath $thumbDir -File -ErrorAction SilentlyContinue).Count; if ($nth -ge 5) { break }; Start-Sleep -Milliseconds 200 }
        $tThumb = $sw.Elapsed.TotalMilliseconds
        $null = Get-MfT18Res 'lib-thumbs' $p.Id
        Add-MfStep 'LIB-2-thumbnails-cached' $(if ($nth -ge 5) { 'PASS' } else { 'FAIL' }) ("{0} thumbnail files in the cache {1} ms after the process start (the first existed no later than the count check; per-tile on-screen order not observed)" -f $nth, [math]::Round($tThumb))
        $win = Get-MfUiRoot $p.Id; Save-MfShot $win 'lib-1.png'
        # database read-back (read-only) against ffprobe
        Start-Sleep -Milliseconds 1500
        $dbq = @'
import sqlite3, json, sys
c = sqlite3.connect('file:' + sys.argv[1] + '?mode=ro', uri=True)
rows = c.execute('select file_name,size_bytes,duration_ms,width,height,fps_milli,audio_tracks,video_codec,container from clips order by file_name').fetchall()
print(json.dumps(rows))
'@
        $dbScript = Join-Path $work 'dbq.py'; Set-Content -LiteralPath $dbScript -Value $dbq -Encoding utf8
        $rows = (& python3 -I $dbScript (Join-Path $data 'db/library.db') | ConvertFrom-Json)
        $bad = @(); $lines = @()
        foreach ($r in $rows) {
            $id = [IO.Path]::GetFileNameWithoutExtension($r[0]); $f = Join-Path $folder $r[0]
            $j = & $ffprobe -v error -print_format json -show_format -show_streams $f | Out-String | ConvertFrom-Json
            $v = $j.streams | Where-Object codec_type -eq 'video' | Select-Object -First 1
            $durMs = [math]::Round([double]$j.format.duration * 1000)
            $fpsTrue = [math]::Round(([double]($v.avg_frame_rate.Split('/')[0]) / [double]($v.avg_frame_rate.Split('/')[1])) * 1000)
            $okRow = ($r[1] -eq (Get-Item -LiteralPath $f).Length) -and ([math]::Abs($r[2] - $durMs) -le 2) -and $r[3] -eq $v.width -and $r[4] -eq $v.height -and ([math]::Abs($r[5] - $fpsTrue) -le 1) -and $r[6] -eq @($j.streams | Where-Object codec_type -eq 'audio').Count -and $r[7] -eq $v.codec_name
            if (-not $okRow) { $bad += $id }
            $lines += ("{0}: size_eq={1} dur_db={2} dur_probe={3} {4}x{5} fps_db={6} audio_db={7}" -f $id, ($r[1] -eq (Get-Item -LiteralPath $f).Length), $r[2], $durMs, $r[3], $r[4], $r[5], $r[6])
        }
        Add-MfStep 'LIB-3-database-equals-probe' $(if ($rows.Count -eq 5 -and $bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) ("rows=$($rows.Count); mismatches=$($bad -join ','); " + ($lines -join ' | '))
        # text filter
        $win = Get-MfUiRoot $p.Id
        $edit = (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit' } catch { $false } }))[0]
        $vp = $null; $okSet = $edit.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$vp)
        $n1 = -2; $n2 = -2
        if ($okSet) { $vp.SetValue('R03'); $null = Wait-MfCount $win 1 6; $n1 = Get-MfClipCount (Get-MfUiRoot $p.Id); $vp.SetValue(''); $null = Wait-MfCount $win 5 6; $n2 = Get-MfClipCount (Get-MfUiRoot $p.Id) }
        Add-MfStep 'LIB-4-text-filter' $(if ($okSet -and $n1 -eq 1 -and $n2 -eq 5) { 'PASS' } else { 'FAIL' }) "value pattern available=$okSet; clips after the text 'R03'=$n1 (want 1); after clearing=$n2 (want 5)"
        $fav = Find-MfUi $win 'tylko ulubione' 'CheckBox'
        $n3 = -2; $n4 = -2
        if ($fav) { Invoke-MfUi $fav | Out-Null; $null = Wait-MfCount $win 0 6; $n3 = Get-MfClipCount (Get-MfUiRoot $p.Id); $fav = Find-MfUi (Get-MfUiRoot $p.Id) 'tylko ulubione' 'CheckBox'; Invoke-MfUi $fav | Out-Null; $null = Wait-MfCount $win 5 6; $n4 = Get-MfClipCount (Get-MfUiRoot $p.Id) }
        Add-MfStep 'LIB-5-favourites-filter-empty-set' $(if ($n3 -eq 0 -and $n4 -eq 5) { 'PASS' } else { 'FAIL' }) "favourites-only with no favourite set: clips=$n3 (want 0); filter off again: $n4 (want 5)"
        Add-MfStep 'LIB-sort-favourite-set-saved-views' 'NOT RUN' 'sorting direction, setting a favourite on a tile and saved views are covered on synthetic libraries (LIB-UI-01..10, Task 017); not repeated on the real copies in this task'
        Start-Sleep -Seconds 5; $null = Get-MfT18Res 'lib-idle-5s' $p.Id
        $null = $p.CloseMainWindow(); $null = $p.WaitForExit(8000)
        if (-not $p.HasExited) { $p.Kill($true) }
        Start-Sleep -Milliseconds 1500
        $left = @(Get-MfOwn).Count
        Add-MfStep 'LIB-RES-close' $(if ($left -eq 0) { 'PASS' } else { 'FAIL' }) "own processes left after closing the window: $left"
        $same = $true; foreach ($m in $map) { if ((Get-MfSha (Join-Path $folder ($m.id + '.mp4'))) -ne $hash0[$m.id]) { $same = $false } }
        Add-MfStep 'LIB-6-copies-unchanged' $(if ($same) { 'PASS' } else { 'FAIL' }) "SHA-256 of the five copies equal before and after the window session (the library never writes into the folder): $same"
    }
    else {
        if (-not $Clip -or $DurationS -le 0) { throw '-Clip and -DurationS are required for the Edit phase' }
        New-Item -ItemType Directory -Path $rec | Out-Null
        $hashSrc = Get-MfSha $Clip; $srcCopy = Join-Path $rec 'ux_clip.mp4'
        $mute = [bool]$NoAudio
        $p = Start-MfWindow $rec $data -Mute:$mute; Start-Sleep -Seconds 6; $win = Get-MfUiRoot $p.Id
        if (-not $win) { Add-MfStep 'S1-window' 'BLOCKED' 'no window'; throw 'no window' }
        $r0 = Get-MfT18Res 'edit-idle-empty-library' $p.Id
        Add-MfStep 'S1-isolated-database' $(if ((Test-Path -LiteralPath (Join-Path $data 'db/library.db')) -and $data.StartsWith($work)) { 'PASS' } else { 'FAIL' }) "database under the task's own private work folder; audio=$(-not $mute)"
        Copy-Item -LiteralPath $Clip -Destination $srcCopy
        $ms = Wait-MfCount $win 1 60
        $null = Get-MfT18Res 'edit-clip-indexed' $p.Id
        Add-MfStep 'S3-new-clip-appears-without-rescan' $(if ($ms -ge 0) { 'PASS' } else { 'FAIL' }) "the window showed the copied clip $([math]::Round($ms)) ms after the end of the copy"
        # open the editor
        $g = (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)).Current.BoundingRectangle
        $swE = [Diagnostics.Stopwatch]::StartNew()
        [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 900
        Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
        $opened = [bool](Wait-MfUi $win 'Zakresy: *' 'Text' 20); $tOpen = $swE.Elapsed.TotalMilliseconds
        $null = Get-MfT18Res 'edit-editor-opened' $p.Id -Gpu
        Add-MfStep 'S4-editor-opened' $(if ($opened) { 'PASS' } else { 'FAIL' }) "editor opened=$opened, $([math]::Round($tOpen)) ms from the click on the clip tile (includes the 900 ms wait after selecting)"
        # thumbnails + waveforms (pixel counting of the program's own window; never stored in the result)
        $sw = [Diagnostics.Stopwatch]::StartNew(); $thumbPx = 0; $wavePx = 0; $tFirst = $null
        while ($sw.Elapsed.TotalSeconds -lt 40 -and ($thumbPx -lt 1500 -or $wavePx -lt 300)) {
            Start-Sleep -Milliseconds 700; $win = Get-MfUiRoot $p.Id; $wr = $win.Current.BoundingRectangle
            $bmp = New-Object System.Drawing.Bitmap ([int]$wr.Width), ([int]$wr.Height)
            $gr = [System.Drawing.Graphics]::FromImage($bmp); $gr.CopyFromScreen([int]$wr.X, [int]$wr.Y, 0, 0, $bmp.Size); $gr.Dispose()
            $tr = Get-MfUiTimelineRect $win; $thumbPx = 0; $wavePx = 0
            if ($tr) {
                $x0 = [math]::Max(0, [int]($tr.X - $wr.X)); $y0 = [math]::Max(0, [int]($tr.Y - $wr.Y))
                for ($y = 0; $y -lt [int]$wr.Height; $y++) { for ($x = $x0; $x -lt [math]::Min([int]$wr.Width, $x0 + [int]$tr.Width); $x += 2) {
                    $c = $bmp.GetPixel($x, $y)
                    if ($y -ge $y0 -and $y -lt $y0 + [int]$tr.Height -and [math]::Abs($c.R - $c.B) -gt 60 -and -not ($c.R -lt 80 -and $c.G -gt 100 -and $c.B -gt 170)) { $thumbPx++ }
                    elseif ($y -ge $y0 + [int]$tr.Height -and [math]::Abs($c.R - 110) -le 12 -and [math]::Abs($c.G - 190) -le 12 -and [math]::Abs($c.B - 150) -le 12) { $wavePx++ } } }
            }
            $bmp.Dispose()
            if ($null -eq $tFirst -and ($thumbPx -gt 100 -or $wavePx -gt 50)) { $tFirst = $sw.Elapsed.TotalSeconds }
        }
        Add-MfStep 'S5-thumbnails-and-waveforms' $(if ($thumbPx -ge 1500 -and $wavePx -ge 300) { 'PASS' } else { 'FAIL' }) ("thumbnail pixels=$thumbPx (>=1500), waveform pixels=$wavePx (>=300); first visible after {0} s, complete after {1} s from the editor opening (heuristic colour counting: a presence check, not a correctness check)" -f $(if ($null -ne $tFirst) { [math]::Round($tFirst, 1) } else { 'n/a' }), [math]::Round($sw.Elapsed.TotalSeconds, 1))
        $null = Get-MfT18Res 'edit-thumbs-waves-ready' $p.Id; Save-MfShot $win 'edit-assets.png'
        # first and last minute with the mouse (the middle skipped)
        $win = Get-MfUiRoot $p.Id; $r = Get-MfUiTimelineRect $win
        $frac = [math]::Min(0.45, 60.0 / $DurationS)
        if ($r) {
            $y = [int]($r.Y + 24 + ($r.Height - 30) / 2)
            $spans = @(@(($r.X + 4), ($r.X + $r.Width * $frac)), @(($r.X + $r.Width * (1 - $frac)), ($r.X + $r.Width - 4)))
            foreach ($s in $spans) {
                $before = Get-MfRangeCount $win
                for ($try = 0; $try -lt 3; $try++) { [MfInput]::Drag([int]$s[0], $y, [int]$s[1], $y, 20); Start-Sleep -Milliseconds 700; if ((Get-MfRangeCount $win) -gt $before) { break } }
            }
        }
        $n = Get-MfRangeCount $win; $rt1 = Get-MfRangeTexts $win
        $total = $null; foreach ($t in $rt1) { if ($t -match 'czny czas wyniku.*?(\d+):(\d\d):(\d\d)\.(\d{3})') { $total = [int]$Matches[1] * 3600 + [int]$Matches[2] * 60 + [int]$Matches[3] + [int]$Matches[4] / 1000.0 } }
        $expTotal = 2 * $frac * $DurationS
        Add-MfStep 'S6-first-and-last-minute-two-ranges' $(if ($n -eq 2 -and $null -ne $total -and [math]::Abs($total - $expTotal) -le 3.0) { 'PASS' } else { 'FAIL' }) ("ranges=$n; total shown=$total s (want $([math]::Round($expTotal, 1)) +-3 s: mouse resolution about $([math]::Round($DurationS / [math]::Max(1, $r.Width), 2)) s per pixel); texts: $($rt1 -join ' | ')")
        $null = Get-MfT18Res 'edit-two-ranges' $p.Id
        # undo / redo
        Invoke-MfUi (Find-MfUi $win 'Cofnij' 'Button') | Out-Null; Start-Sleep -Milliseconds 700; $nU = Get-MfRangeCount $win
        Invoke-MfUi (Find-MfUi $win 'Ponów' 'Button') | Out-Null; Start-Sleep -Milliseconds 700; $nR = Get-MfRangeCount $win; $rtR = Get-MfRangeTexts $win
        Add-MfStep 'S6b-undo-redo' $(if ($nU -eq 1 -and $nR -eq 2 -and (($rtR -join '|') -eq ($rt1 -join '|'))) { 'PASS' } else { 'FAIL' }) "ranges after undo=$nU (want 1), after redo=$nR (want 2), range texts equal to the pre-undo state=$(($rtR -join '|') -eq ($rt1 -join '|'))"
        # joined preview
        $clockRx = '^\d+:\d\d(:\d\d)?(\.\d+)? / \d'
        $play = Find-MfUi $win 'Odtwarzaj*' 'Button'
        if ($play) {
            $c0 = @(Get-MfUiTexts $win | Where-Object { $_ -match $clockRx } | Select-Object -First 1); Invoke-MfUi $play | Out-Null; Start-Sleep -Seconds 4
            $rg = Get-MfT18Res 'edit-preview-playing' $p.Id -Gpu
            $c1 = @(Get-MfUiTexts $win | Where-Object { $_ -match $clockRx } | Select-Object -First 1)
            $stop = Find-MfUi $win 'Stop' 'Button'; if ($stop) { Invoke-MfUi $stop | Out-Null }
            Add-MfStep 'S6c-joined-preview-plays' $(if ($c0 -and $c1 -and $c0[0] -ne $c1[0]) { 'PASS' } else { 'FAIL' }) "clock '$($c0 -join '')' -> '$($c1 -join '')' after 4 s; GPU utilisation of the window process during the preview: $($rg.gpu_util_pct) %; whether the joined preview jumps over the skipped middle part is NOT observed by this check (clock only)"
        } else { Add-MfStep 'S6c-joined-preview-plays' 'BLOCKED' 'no Odtwarzaj button found in the editor' }
        # track setting (mute the second track)
        $mutes0 = Get-MfMuteStates $win
        $cb = @(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.CheckBox' -and $_.Current.Name -ceq 'wycisz' } catch { $false } })
        if ($cb.Count -ge 2) { Invoke-MfUi $cb[1] | Out-Null }
        Start-Sleep -Milliseconds 700; $mutes1 = Get-MfMuteStates $win
        Add-MfStep 'S7-track-setting-changed' $(if (($mutes0 -join ',') -ne ($mutes1 -join ',') -and $mutes1[1] -eq 'On') { 'PASS' } else { 'FAIL' }) "mute states before=$($mutes0 -join ',') after=$($mutes1 -join ',')"
        Start-Sleep -Seconds 6
        $own = Get-MfOwn; $p.Kill($true); Start-Sleep -Milliseconds 1500; $left = @(Get-MfOwn)
        Add-MfStep 'S8-own-process-killed' $(if ($p.HasExited -and $left.Count -eq 0) { 'PASS' } else { 'FAIL' }) "killed abruptly; exited=$($p.HasExited); own processes left=$($left.Count) (had $($own.Count))"
        $p = Start-MfWindow $rec $data -Mute:$mute; Start-Sleep -Seconds 6; $win = Get-MfUiRoot $p.Id
        $resume = Wait-MfUi $win 'Wznów*' 'Button' 15
        Add-MfStep 'S9-restart-offers-recovery' $(if ($resume) { 'PASS' } else { 'FAIL' }) "resume button present=$([bool]$resume)"
        if ($resume) { Invoke-MfUi $resume | Out-Null }
        $okr = Wait-MfRanges $win 2 25; Start-Sleep -Seconds 2; $rt2 = Get-MfRangeTexts $win; $mutes2 = Get-MfMuteStates $win
        Add-MfStep 'S10-edit-recovered-exactly' $(if ($okr -and (($rt1 -join '|') -eq ($rt2 -join '|')) -and (($mutes1 -join ',') -eq ($mutes2 -join ','))) { 'PASS' } else { 'FAIL' }) "ranges back=$okr; range texts equal=$(($rt1 -join '|') -eq ($rt2 -join '|')); mute states before=$($mutes1 -join ',') after=$($mutes2 -join ',')"
        $null = Get-MfT18Res 'edit-recovered' $p.Id
        # export with a size limit, sampling the tree while it runs
        $files0 = @(Get-ChildItem -LiteralPath $rec -File | ForEach-Object Name)
        Invoke-MfUi (Find-MfUi $win 'eksport*' 'RadioButton') | Out-Null; Start-Sleep -Milliseconds 800
        Invoke-MfUi (Find-MfUi $win 'maksymalny rozmiar*' 'RadioButton') | Out-Null; Start-Sleep -Milliseconds 600
        $bl = Find-MfUi $win $LimitButton 'Button'; if ($bl) { Invoke-MfUi $bl | Out-Null }; Start-Sleep -Milliseconds 400
        $swX = [Diagnostics.Stopwatch]::StartNew()
        Invoke-MfUi (Find-MfUi $win 'Wytnij i zapisz*' 'Button') | Out-Null
        $dlg = Wait-MfUi $win 'Co zostanie zapisane*' 'Text' 10
        if ($dlg -or (Find-MfUi $win 'Zapisz' 'Button')) { Invoke-MfUi (Wait-MfUi $win 'Zapisz' 'Button' 10) | Out-Null }
        $swX.Restart(); $peak = @{ priv = 0; ws = 0; h = 0; proc = 0; cpu0 = (Get-MfT18Res 'edit-export-start' $p.Id).cpu_s }; $resBtn = $null
        while ($swX.Elapsed.TotalSeconds -lt 600) {
            $resBtn = Find-MfUi $win 'Otwórz wynik*' 'Button'; if ($resBtn) { break }
            $o = @(Get-MfOwn); $pv = ($o | ForEach-Object { try { $_.PrivateMemorySize64 } catch { 0 } } | Measure-Object -Sum).Sum
            if ($pv -gt $peak.priv) { $peak.priv = $pv }; if ($o.Count -gt $peak.proc) { $peak.proc = $o.Count }
            Start-Sleep -Milliseconds 1500
        }
        $tExport = $swX.Elapsed.TotalSeconds
        $rx = Get-MfT18Res 'edit-export-done' $p.Id -Gpu
        $new = @(Get-ChildItem -LiteralPath $rec -File | Where-Object { $files0 -notcontains $_.Name -and $_.Name -notlike '*.tmp' -and $_.Name -notlike '*.part*' }); $outFile = $new | Select-Object -First 1
        $okExp = [bool]$resBtn -and $outFile -and $outFile.Length -le $LimitBytes
        Add-MfStep 'S11-export-with-size-limit' $(if ($okExp) { 'PASS' } else { 'FAIL' }) ("result button=$([bool]$resBtn); {0} bytes (limit {1} bytes); export wall time {2} s; peak private memory of the tree while exporting {3} MiB with up to {4} processes; CPU of the tree during the export {5} s" -f $outFile.Length, $LimitBytes, [math]::Round($tExport, 1), [math]::Round($peak.priv / 1MB, 1), $peak.proc, [math]::Round($rx.cpu_s - $peak.cpu0, 1))
        $msx = Wait-MfCount $win 2 60
        Add-MfStep 'S11b-export-appears-in-the-library-by-the-watcher' $(if ($msx -ge 0) { 'PASS' } else { 'FAIL' }) "2 clips shown $([math]::Round($msx)) ms after the check started"
        if ($resBtn) { Invoke-MfUi $resBtn | Out-Null }
        Start-Sleep -Seconds 3; $win = Get-MfUiRoot $p.Id
        $c0t = @(Get-MfUiTexts $win | Where-Object { $_ -match $clockRx } | Select-Object -First 1)
        $play = Find-MfUi $win 'Odtwarzaj*' 'Button'; if ($play) { Invoke-MfUi $play | Out-Null }
        Start-Sleep -Seconds 4; $rp = Get-MfT18Res 'result-playing' $p.Id -Gpu
        $c1t = @(Get-MfUiTexts $win | Where-Object { $_ -match $clockRx } | Select-Object -First 1)
        Add-MfStep 'S12-result-opened-and-played' $(if ($play -and $c1t -and $c0t -and $c1t[0] -ne $c0t[0]) { 'PASS' } else { 'FAIL' }) "play button=$([bool]$play); clock '$($c0t -join '')' -> '$($c1t -join '')'; GPU utilisation of the window process during playback $($rp.gpu_util_pct) %; VRAM $($rp.vram_mib) MiB"
        if ($outFile) {
            $dec = (& $ffmpeg -hide_banner -nostdin -v error -i $outFile.FullName -f null - 2>&1 | Out-String).Trim()
            $info = (& $ffprobe -v error -show_entries format=duration:stream=codec_type,codec_name -of json $outFile.FullName | ConvertFrom-Json)
            $dOk = ($null -ne $total) -and [math]::Abs([double]$info.format.duration - $total) -le 3.0
            Add-MfStep 'S12b-result-checked-outside-the-program' $(if ($dec -eq '' -and $dOk) { 'PASS' } else { 'FAIL' }) "duration=$($info.format.duration) s vs the shown total $total s (+-3 s); streams=$(($info.streams | ForEach-Object { $_.codec_type + ':' + $_.codec_name }) -join ','); decode errors=$(if ($dec) { $dec.Substring(0, [math]::Min(120, $dec.Length)) } else { 'none' })"
        }
        # close the editor and the player, then watch the resources return
        foreach ($nm in 'Zamknij*') { $cl = Find-MfUi $win $nm 'Button'; if ($cl) { Invoke-MfUi $cl | Out-Null; Start-Sleep -Milliseconds 600 } }
        $null = Get-MfT18Res 'closed+1s' $p.Id; Start-Sleep -Seconds 4; $null = Get-MfT18Res 'closed+5s' $p.Id; Start-Sleep -Seconds 10; $null = Get-MfT18Res 'closed+15s' $p.Id
    }
} catch { Add-MfStep 'SESSION' 'FAIL' $_.Exception.Message }
finally { if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
Start-Sleep -Milliseconds 1500
$leftover = @(Get-MfOwn)
Add-MfStep 'RES-no-own-process-left' $(if ($leftover.Count -eq 0) { 'PASS' } else { 'FAIL' }) "own processes left after the session: $($leftover.Count)"
if ($Phase -eq 'Edit') {
    $hashNow = if (Test-Path -LiteralPath $srcCopy) { Get-MfSha $srcCopy } else { '(missing)' }
    Add-MfStep 'S13-source-integrity' $(if ($hashNow -eq $hashSrc) { 'PASS' } else { 'FAIL' }) "SHA-256 of the clip copy used in the library folder equals the private copy it was made from: $($hashNow -eq $hashSrc)"
}
$bad = @($results | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count
[pscustomobject]@{ task = 'task018'; phase = $Phase; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; summary = "$(@($results | Where-Object { $_.status -eq 'PASS' }).Count) of $($results.Count) steps PASS"; results = $results; resource_samples = $samples } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
if ($bad) { exit 1 }
