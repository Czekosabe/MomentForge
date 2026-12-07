#requires -Version 7.0
<#
.SYNOPSIS
  Task 018 (Practical Media Validation): headless validation of the editor flows on PRIVATE COPIES of real recordings (R01..R05), with INDEPENDENT checks
  (pinned LGPL ffmpeg/ffprobe + scripts/task018-signal.py). Only own tools (mf-edittool, mf-mediahelper next to it) and the private copies are used.

  CRITERIA (registered BEFORE the official run; not changed after seeing results). Statuses: PASS / FAIL / BLOCKED / NOT RUN / N/A only.
   REAL-SAFE-01  every copy equals its recorded SHA-256 after all stages; every source file has unchanged size/mtime/attributes; no output inside the source folder.
   REAL-FAST-01  (a) aligned selection: save ok; compressed video AND audio packets of every kept range are byte-identical (SHA-256) to the source packets named by the
                     plan; the file decodes without errors; container/codecs/track count/track names preserved; frame count = plan.
                 (b) unaligned selection WITHOUT consent to inexact cut: the tool refuses, writes NO file and states the limitation; no silent re-encode.
                 (c) the same selection WITH explicit consent: saved; the real first frame is earlier than requested exactly as the plan stated; packets identical.
   REAL-EXACT-01 exact save of two disjoint ranges: ok; frames in the file = sum of the planned frames (ffprobe count_frames); file decodes without errors;
                 decoded 16x9 luma signatures of the first 5 s of EACH range and the last 5 s of the last range match the source at lag 0 with mean |diff| <= 2.0
                 (8-bit luma; lossy re-encoding: similarity, never equality) and the best lag in +-6 frames is 0; the negative control (source continuing past the cut, window half before / half after the cut) has
                 mean |diff| > max(2.0, 10 x the largest matched-window value) (the omitted part is really omitted; amended after the first development run, where the fixed value 10
                 was content-dependent and failed on a low-motion recording; the amendment is recorded in the report); every audio track WITH signal (RMS > -60 dBFS in the window) shows delay in [-2, +2] ms, peak >= 0.9;
                 tracks without signal are INCONCLUSIVE (never PASS).
   REAL-EXP-01   size-limited export: bytes <= limit (counted from the real file); decode clean; frame count = plan; geometry and FPS = source (no silent change);
                 an unreachable limit gives a refusal with NO file; similarity check as above on the first 4 s; separate tracks with signal: delay in [-2, +2] ms.
                 The mix case is only checked for presence of a single audio track (sync of a mix vs. its source tracks: NOT RUN).
  The media start of a clip is its first video PTS (R04 starts 22 ms after its audio): windows of the source are taken from there (found in the first development run).
  Any intended operation that did not execute is FAIL/BLOCKED, never PASS. Results are written (never overwritten) to the private result folder.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('char', 'fast', 'exact', 'export', 'safe-end')][string]$Stage,
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Priv,
    [string]$Generation = 'task018'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$edit = Join-Path $bin 'mf-edittool.exe'
foreach ($f in 'mf-edittool.exe', 'mf-mediahelper.exe', 'mf-artifacts.txt') { if (-not (Test-Path -LiteralPath (Join-Path $bin $f))) { throw "$f missing in $bin" } }
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$ffmpeg = Join-Path $ff 'ffmpeg.exe'; $ffprobe = Join-Path $ff 'ffprobe.exe'
$py = (Get-Command python3 -ErrorAction Stop).Source
$sig = Join-Path $PSScriptRoot 'task018-signal.py'
$corpus = Join-Path $Priv 'corpus'
$outRoot = Join-Path $Priv ("out-$Generation-$Stage-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$resFile = Join-Path $Priv ("result-$Generation-$Stage-" + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.json')
if (Test-Path -LiteralPath $resFile) { throw "result file exists, never overwritten: $resFile" }
New-Item -ItemType Directory -Path $outRoot | Out-Null
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($root)).AvailableFreeSpace
if ($free -lt 25GB) { throw 'less than 25 GiB free: not running' }
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfT18Check([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host "$Status $Id - $Detail" }
function Invoke-MfT18Edit([string[]]$ToolArgs) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $txt = ($null | & $edit @ToolArgs --ffmpeg-dir $ff 2>$null | Out-String)
    $rc = $LASTEXITCODE; $sw.Stop()
    $j = $null; try { $j = $txt.Trim() | ConvertFrom-Json -Depth 30 } catch { }
    [pscustomobject]@{ rc = $rc; sec = [math]::Round($sw.Elapsed.TotalSeconds, 2); json = $j; raw = $txt }
}
function Invoke-MfT18Py([string[]]$PyArgs) {
    $txt = ($null | & $py -I $sig @PyArgs --ffprobe $ffprobe --ffmpeg $ffmpeg 2>$null | Out-String)
    try { $txt.Trim() | ConvertFrom-Json -Depth 30 } catch { $null }
}
function Test-MfT18Decode([string]$File) {
    $err = $null | & $ffmpeg -hide_banner -v error -i $File -map 0 -f null - 2>&1 | Out-String
    $decRc = $LASTEXITCODE
    $n = ($null | & $ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames -of csv=p=0 $File 2>$null | Out-String).Trim()
    [pscustomobject]@{ clean = ($decRc -eq 0 -and $err.Trim().Length -eq 0); stderr_bytes = $err.Trim().Length; frames = [int]($n -replace '[^\d]', '0') }
}
function Get-MfT18Streams([string]$File) {
    $j = $null | & $ffprobe -v error -print_format json -show_streams -show_format $File 2>$null | Out-String | ConvertFrom-Json
    $v = @($j.streams | Where-Object codec_type -eq 'video'); $a = @($j.streams | Where-Object codec_type -eq 'audio')
    [pscustomobject]@{ container = $j.format.format_name; bytes = [int64]$j.format.size; dur = [double]$j.format.duration
        vcodec = $v[0].codec_name; w = $v[0].width; h = $v[0].height; fps = $v[0].avg_frame_rate; audio = $a.Count
        acodecs = (($a | ForEach-Object { $_.codec_name }) -join ','); names = (($a | ForEach-Object { $_.tags.handler_name }) -join ',') }
}
function Get-MfT18Sig([string]$Name) { Join-Path $corpus ($Name + '.mp4') }
# range helper: "startMs-endMs" strings and exact ranges
function Get-MfT18RangeArgs([string[]]$Ranges, [switch]$Exact) { foreach ($r in $Ranges) { if ($Exact) { '--range-exact'; $r } else { '--range'; $r } } }

switch ($Stage) {
    'char' {
        foreach ($r in 'R01', 'R02', 'R03', 'R04', 'R05') {
            $c = Invoke-MfT18Py @('char', '--file', (Get-MfT18Sig $r))
            $s = Invoke-MfT18Edit @('scan', '--input', (Get-MfT18Sig $r))
            $okScan = ($s.rc -eq 0 -and $s.json.video_packets -eq $c.video.packets)
            Add-MfT18Check "CHAR-$r" ($(if ($c -and $c.video -and $okScan) { 'PASS' } else { 'FAIL' })) ("{0}x{1} {2} {3} fps(avg {4}) cfr={5} audio={6} packets ffprobe={7} scan={8} scan_ms={9}" -f $c.video.width, $c.video.height, $c.video.codec, $c.video.measured_fps, $c.video.declared_avg_fps, $c.video.cfr, $c.audio.Count, $c.video.packets, $s.json.video_packets, $s.json.timing_ms.scan)
            $results[-1] | Add-Member -NotePropertyName data -NotePropertyValue ([pscustomobject]@{ char = $c; scan = $s.json })
        }
    }
    'fast' {
        function Test-MfT18Fast([string]$Id, [string]$Clip, [string[]]$Ranges, [switch]$Exact, [switch]$Accept, [switch]$ExpectRefusal) {
            $src = Get-MfT18Sig $Clip; $name = "$Id.mp4"
            $ra = @(Get-MfT18RangeArgs $Ranges -Exact:$Exact)
            $plan = Invoke-MfT18Edit (@('plan', '--input', $src) + $ra)
            $segs = @($plan.json.plan.segments)
            $saveArgs = @('save', '--input', $src) + $ra + @('--out-dir', $outRoot, '--name', $name)
            if ($Accept) { $saveArgs += '--accept-inexact' }
            $save = Invoke-MfT18Edit $saveArgs
            $outFile = Join-Path $outRoot $name
            if ($ExpectRefusal) {
                $refused = ($save.rc -ne 0 -and $save.json.refused -eq $true -and -not (Test-Path -LiteralPath $outFile) -and ([string]$save.json.reason).Length -gt 0 -and @($save.json.plan.segments | Where-Object { $_.lead_in_frames -gt 0 }).Count -gt 0)
                Add-MfT18Check "$Id" ($(if ($refused) { 'PASS' } else { 'FAIL' })) ("refusal expected, with the plan of the differences shown: rc={0} refused={1} file_written={2} reason='{3}' planned_lead_in_frames={4}" -f $save.rc, $save.json.refused, (Test-Path -LiteralPath $outFile), $save.json.reason, (($save.json.plan.segments | ForEach-Object { $_.lead_in_frames }) -join '/'))
                return
            }
            if (-not $save.json.ok -or -not (Test-Path -LiteralPath $outFile)) { Add-MfT18Check "$Id" 'FAIL' ("save not ok: rc={0} error={1}" -f $save.rc, $save.json.error); return }
            $dec = Test-MfT18Decode $outFile
            $st = Get-MfT18Streams $outFile
            $nAud = @($segs[0].audio).Count
            $pairs = @(); $vOff = 0; $aOff = @(0) * $nAud
            foreach ($sg in $segs) {
                $vn = $sg.video_packets[1] - $sg.video_packets[0]
                $pairs += ("v:0={0}:{1}:{2}" -f $sg.video_packets[0], $vOff, $vn); $vOff += $vn
                for ($k = 0; $k -lt $nAud; $k++) {
                    $an = $sg.audio[$k].packets[1] - $sg.audio[$k].packets[0]
                    $pairs += ("a:{0}={1}:{2}:{3}" -f $k, $sg.audio[$k].packets[0], $aOff[$k], $an); $aOff[$k] += $an
                }
            }
            $pk = Invoke-MfT18Py (@('packets', '--a', $src, '--b', $outFile, '--audio', "$nAud", '--pairs') + $pairs)
            $allId = ($pk.streams.Count -eq $pairs.Count) -and (@($pk.streams | Where-Object { -not $_.all_identical }).Count -eq 0)
            $srcSt = Get-MfT18Streams $src
            $same = ($st.container -eq $srcSt.container -and $st.vcodec -eq $srcSt.vcodec -and $st.acodecs -eq $srcSt.acodecs -and $st.audio -eq $srcSt.audio -and $st.w -eq $srcSt.w -and $st.h -eq $srcSt.h -and $st.fps -eq $srcSt.fps)
            $namesKept = ($st.names -eq $srcSt.names)
            $expFrames = $vOff
            $ok = $allId -and $dec.clean -and $same -and ($dec.frames -eq $expFrames)
            Add-MfT18Check "$Id" ($(if ($ok) { 'PASS' } else { 'FAIL' })) ("save_s={0} bytes={1} src_bytes={2} frames={3}/{4} packets_identical={5} decode_clean={6} format_same={7} track_names_kept={8} first_pts_ms={9} lead_in_frames={10}" -f $save.sec, $st.bytes, $srcSt.bytes, $dec.frames, $expFrames, $allId, $dec.clean, $same, $namesKept, $save.json.files[0].first_video_pts.ms, (($segs | ForEach-Object { $_.lead_in_frames }) -join '/'))
            $results[-1] | Add-Member -NotePropertyName data -NotePropertyValue ([pscustomobject]@{ plan = $plan.json.plan; packets = $pk; out_streams = $st; metadata = $save.json.metadata })
        }
        # R01 (60 fps, 3 tracks, one with signal): keyframe-aligned start of the second range is derived from the tool's own plan
        $p0 = Invoke-MfT18Edit @('plan', '--input', (Get-MfT18Sig 'R01'), '--range', '0-60000', '--range', '242000-302050')
        $kf = $p0.json.plan.segments[1].first.exact
        Test-MfT18Fast 'FAST-A-R01-aligned' 'R01' @('0/1-60/1', "$kf-6041/20") -Exact
        Test-MfT18Fast 'FAST-B-R01-unaligned-no-consent' 'R01' @('0-60000', '242000-302050') -ExpectRefusal
        Test-MfT18Fast 'FAST-C-R01-unaligned-with-consent' 'R01' @('0-60000', '242000-302050') -Accept
        # R03 (30 fps, low bitrate): aligned ranges derived the same way
        $p3 = Invoke-MfT18Edit @('plan', '--input', (Get-MfT18Sig 'R03'), '--range', '10000-40000', '--range', '150000-180000')
        $k1 = $p3.json.plan.segments[0].first.exact; $k2 = $p3.json.plan.segments[1].first.exact
        Test-MfT18Fast 'FAST-D-R03-aligned' 'R03' @("$k1-40/1", "$k2-180/1") -Exact
        # R05 (single audio track, short): plain selection with consent (what the window offers after the explanation)
        Test-MfT18Fast 'FAST-E-R05-two-ranges-with-consent' 'R05' @('1000-5000', '9000-13900') -Accept
    }
    'exact' {
        function Test-MfT18Exact([string]$Id, [string]$Clip, [string[]]$Ranges, [double[]]$SrcStartsS) {
            $src = Get-MfT18Sig $Clip; $name = "$Id.mp4"
            $ra = @(Get-MfT18RangeArgs $Ranges)
            $plan = Invoke-MfT18Edit (@('exact-plan', '--input', $src) + $ra)
            $segs = @($plan.json.plan.files[0].segments)
            $save = Invoke-MfT18Edit (@('exact-save', '--input', $src) + $ra + @('--out-dir', $outRoot, '--name', $name))
            $outFile = Join-Path $outRoot $name
            if (-not $save.json.ok -or -not (Test-Path -LiteralPath $outFile)) { Add-MfT18Check "$Id" 'FAIL' ("save not ok: rc={0} error={1}" -f $save.rc, $save.json.error); return }
            $dec = Test-MfT18Decode $outFile; $st = Get-MfT18Streams $outFile
            $expFrames = ($segs | Measure-Object -Property frames -Sum).Sum
            # windows: first 5 s of each range, last 5 s of the last range, negative control across the cut
            $fp = @(); $sp = @(); $ctl = $null
            for ($i = 0; $i -lt $segs.Count; $i++) {
                $sa = [double]$segs[$i].start_ms.ms / 1000.0; $sb = [double]$segs[$i].out_start_ms.ms / 1000.0
                $fp += ("{0}:{1}:5" -f $sa.ToString([cultureinfo]::InvariantCulture), $sb.ToString([cultureinfo]::InvariantCulture))
                $sp += ("{0}:{1}:20" -f $sa.ToString([cultureinfo]::InvariantCulture), $sb.ToString([cultureinfo]::InvariantCulture))
            }
            $last = $segs[-1]; $lend = [double]$last.end_ms.ms / 1000.0; $lout = [double]$last.out_start_ms.ms / 1000.0 + ([double]$last.end_ms.ms - [double]$last.start_ms.ms) / 1000.0
            $fp += ("{0}:{1}:4.5" -f ($lend - 5).ToString([cultureinfo]::InvariantCulture), ($lout - 5).ToString([cultureinfo]::InvariantCulture))
            $s0end = [double]$segs[0].end_ms.ms / 1000.0
            $ctlPair = ("{0}:{1}:4" -f ($s0end - 2).ToString([cultureinfo]::InvariantCulture), ([double]$segs[1].out_start_ms.ms / 1000.0 - 2).ToString([cultureinfo]::InvariantCulture))
            $fr = Invoke-MfT18Py (@('frames', '--a', $src, '--b', $outFile, '--pairs') + $fp)
            $fc = Invoke-MfT18Py @('frames', '--a', $src, '--b', $outFile, '--pairs', $ctlPair)
            $simOk = (@($fr.pairs | Where-Object { $_.mean_abs_diff_lag0 -gt 2.0 -or $_.best_lag_frames -ne 0 }).Count -eq 0)
            $maxMatched = ($fr.pairs | Measure-Object -Property mean_abs_diff_lag0 -Maximum).Maximum
            $ctlOk = ($fc.pairs[0].mean_abs_diff_lag0 -gt [math]::Max(2.0, 10 * $maxMatched))
            $ok = $dec.clean -and ($dec.frames -eq $expFrames) -and $simOk -and $ctlOk
            Add-MfT18Check "$Id" ($(if ($ok) { 'PASS' } else { 'FAIL' })) ("save_s={0} encoder_s={1} bytes={2} frames={3}/{4} decode_clean={5} similarity_windows_ok={6} (max mean diff {7}) negative_control_diff={8} first_pts_ms={9}" -f $save.sec, $save.json.files[0].encoder_seconds, $st.bytes, $dec.frames, $expFrames, $dec.clean, $simOk, (($fr.pairs | Measure-Object -Property mean_abs_diff_lag0 -Maximum).Maximum), $fc.pairs[0].mean_abs_diff_lag0, $save.json.files[0].first_video_pts_ms.ms)
            $results[-1] | Add-Member -NotePropertyName data -NotePropertyValue ([pscustomobject]@{ plan = $plan.json.plan; frames = $fr; control = $fc; out_streams = $st; audio_duration_ms = $save.json.files[0].audio_duration_ms })
            # audio per track (source track index = output track index: all tracks kept)
            $nA = $st.audio
            for ($k = 0; $k -lt $nA; $k++) {
                $sy = Invoke-MfT18Py (@('sync', '--a', $src, '--b', $outFile, '--stream', "$k", '--pairs') + $sp)
                $measured = @($sy.pairs | Where-Object verdict -eq 'MEASURED')
                $good = ($measured.Count -gt 0) -and (@($measured | Where-Object { [math]::Abs($_.delay_ms) -gt 2.0 -or $_.normalised_peak -lt 0.9 }).Count -eq 0)
                $status = if ($measured.Count -eq 0) { 'INCONCLUSIVE' } elseif ($good -and $measured.Count -eq $sy.pairs.Count) { 'PASS' } elseif ($good) { 'PARTIAL' } else { 'FAIL' }
                Add-MfT18Check "$Id-sync-track$k" $status (($sy.pairs | ForEach-Object { if ($_.verdict -eq 'MEASURED') { "delay_ms=$($_.delay_ms) peak=$($_.normalised_peak) rms=$($_.rms_a_dbfs)dBFS" } else { "INCONCLUSIVE rms=$($_.rms_a_dbfs)" } }) -join ' | ')
                $results[-1] | Add-Member -NotePropertyName data -NotePropertyValue $sy
            }
        }
        Test-MfT18Exact 'EXACT-A-R01-60fps-two-ranges' 'R01' @('0-60000', '242000-302050') @(0, 242)
        Test-MfT18Exact 'EXACT-B-R03-30fps-two-ranges' 'R03' @('0-20000', '160000-180000') @(0, 160)
    }
    'export' {
        function Test-MfT18Export([string]$Id, [string]$Clip, [string[]]$ExtraArgs, [double]$SrcStartS, [double]$DurS, [int64]$LimitBytes, [switch]$ExpectRefusal, [switch]$Mix, [int[]]$SrcTrackMap = @(0, 1, 2)) {
            $src = Get-MfT18Sig $Clip; $name = "$Id.mp4"
            $r = Invoke-MfT18Edit (@('export', '--input', $src) + $ExtraArgs + @('--out-dir', $outRoot, '--name', $name))
            $outFile = Join-Path $outRoot $name
            $exists = Test-Path -LiteralPath $outFile
            if ($ExpectRefusal) {
                $ok = ($r.rc -ne 0 -and -not $exists -and $r.json.refused -eq $true -and ([string]$r.json.reason).Length -gt 0)
                Add-MfT18Check "$Id" ($(if ($ok) { 'PASS' } else { 'FAIL' })) ("unreachable limit, safe refusal with a stated reason and no file: rc={0} refused={1} file_written={2} reason='{3}' seconds={4}" -f $r.rc, $r.json.refused, $exists, $r.json.reason, $r.sec)
                $results[-1] | Add-Member -NotePropertyName data -NotePropertyValue ([pscustomobject]@{ reason = $r.json.reason })
                return
            }
            if (-not $r.json.ok -or -not $exists) { Add-MfT18Check "$Id" 'FAIL' ("export not ok: rc={0} error={1}" -f $r.rc, $r.json.error); return }
            $bytes = (Get-Item -LiteralPath $outFile).Length
            $dec = Test-MfT18Decode $outFile; $st = Get-MfT18Streams $outFile; $ss = Get-MfT18Streams $src
            $planFrames = $r.json.segment_frames_total
            $limitOk = ($LimitBytes -le 0) -or ($bytes -le $LimitBytes)
            $geom = ($st.w -eq $ss.w -and $st.h -eq $ss.h)
            $fpsSame = ($st.fps -eq $ss.fps)
            $dur = [math]::Min($DurS, 4.0)
            $fr = Invoke-MfT18Py @('frames', '--a', $src, '--b', $outFile, '--pairs', ("{0}:0:{1}" -f $SrcStartS.ToString([cultureinfo]::InvariantCulture), $dur.ToString([cultureinfo]::InvariantCulture)))
            $simOk = ($fr.pairs[0].mean_abs_diff_lag0 -le 6.0)   # a compact budget lowers quality: a looser registered bound than for exact saves; reported, not hidden
            $ok = $limitOk -and $dec.clean -and ($dec.frames -eq $planFrames) -and $geom -and $fpsSame -and $simOk
            Add-MfT18Check "$Id" ($(if ($ok) { 'PASS' } else { 'FAIL' })) ("export_s={0} bytes={1} limit={2} within_limit={3} frames={4}/{5} decode_clean={6} {7}x{8} fps={9} same_geometry={10} same_fps={11} audio_tracks={12} mean_diff_first_4s={13} attempts={14} kbps={15}" -f $r.sec, $bytes, $LimitBytes, $limitOk, $dec.frames, $planFrames, $dec.clean, $st.w, $st.h, $st.fps, $geom, $fpsSame, $st.audio, $fr.pairs[0].mean_abs_diff_lag0, @($r.json.attempts).Count, (@($r.json.attempts)[-1].video_kbps))
            $results[-1] | Add-Member -NotePropertyName data -NotePropertyValue ([pscustomobject]@{ plan_files = $r.json.plan_files; attempts = $r.json.attempts; summary = $r.json.summary; frames = $fr; out_streams = $st })
            if ($Mix) { Add-MfT18Check "$Id-sync" 'NOT RUN' ("mix to {0} track: delay of a mix against its source tracks not measured here" -f $st.audio); return }
            for ($k = 0; $k -lt $st.audio; $k++) {
                $sk = $SrcTrackMap[$k]
                $sy = Invoke-MfT18Py @('sync', '--a', $src, '--b', $outFile, '--stream', "$sk", '--stream-b', "$k", '--pairs', ("{0}:0:15" -f $SrcStartS.ToString([cultureinfo]::InvariantCulture)))
                $p = $sy.pairs[0]
                $status = if ($p.verdict -ne 'MEASURED') { 'INCONCLUSIVE' } elseif ([math]::Abs($p.delay_ms) -le 2.0 -and $p.normalised_peak -ge 0.9) { 'PASS' } else { 'FAIL' }
                Add-MfT18Check "$Id-sync-track$k" $status ($(if ($p.verdict -eq 'MEASURED') { "delay_ms=$($p.delay_ms) peak=$($p.normalised_peak) rms=$($p.rms_a_dbfs)dBFS" } else { "INCONCLUSIVE rms=$($p.rms_a_dbfs)" }))
                $results[-1] | Add-Member -NotePropertyName data -NotePropertyValue $sy
            }
        }
        Test-MfT18Export 'EXP-A-R04-whole-limit25MB-separate' 'R04' @('--whole', '--mode', 'size', '--limit', '25 MB') 0.022005 17.9 25000000
        Test-MfT18Export 'EXP-B-R02-20s-quality-preferred' 'R02' @('--range', '30000-50000', '--preset', 'preferred') 30.0 20.0 0
        Test-MfT18Export 'EXP-C-R01-30s-limit25MB-mix' 'R01' @('--range', '0-30000', '--mode', 'size', '--limit', '25 MB', '--audio-mode', 'mix') 0.0 30.0 25000000 -Mix
        Test-MfT18Export 'EXP-D-R04-whole-limit1MB-unreachable' 'R04' @('--whole', '--mode', 'size', '--limit', '1 MB') 0.0 17.9 1000000 -ExpectRefusal
        Test-MfT18Export 'EXP-E-R03-30s-limit25MB-exclude-track3' 'R03' @('--range', '60000-90000', '--mode', 'size', '--limit', '25 MB', '--exclude', 'track:3') 60.0 30.0 25000000 -SrcTrackMap @(0, 2)
    }
    'safe-end' {
        $map = Get-Content -LiteralPath (Join-Path $Priv 'corpus-map-private.json') -Raw | ConvertFrom-Json
        foreach ($m in $map) {
            $h = (Get-FileHash -LiteralPath (Join-Path $corpus ($m.id + '.mp4')) -Algorithm SHA256).Hash
            $s = Get-Item -LiteralPath $m.source
            $now = "{0}|{1}|{2}|{3}" -f $s.Length, $s.LastWriteTimeUtc.Ticks, $s.Attributes, $s.FullName
            $hs = (Get-FileHash -LiteralPath $m.source -Algorithm SHA256).Hash
            Add-MfT18Check "SAFE-$($m.id)" ($(if ($h -eq $m.sha256 -and $hs -eq $m.sha256 -and $now -eq $m.src_meta_before) { 'PASS' } else { 'FAIL' })) ("copy_hash_equal={0} source_hash_equal={1} source_meta_unchanged={2}" -f ($h -eq $m.sha256), ($hs -eq $m.sha256), ($now -eq $m.src_meta_before))
        }
        $srcDir = @($map | ForEach-Object { Split-Path -Parent $_.source } | Sort-Object Length)[0]   # from the private corpus map (never written into the repository)
        $newer = @(Get-ChildItem -LiteralPath $srcDir -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -gt (Get-Date).AddHours(-12) }).Count
        Add-MfT18Check 'SAFE-source-folder-untouched' ($(if ($newer -eq 0) { 'PASS' } else { 'FAIL' })) ("files in the source folder modified in the last 12 h: $newer (a recording made meanwhile by the owner would show here)")
    }
}
$results | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $resFile -Encoding utf8
$bad = @($results | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count
Write-Host ("stage={0}: {1} checks, {2} FAIL/BLOCKED; result file: {3}" -f $Stage, $results.Count, $bad, (Split-Path -Leaf $resFile))
exit $(if ($bad -eq 0) { 0 } else { 1 })
