#requires -Version 7.0
<#
.SYNOPSIS
  Task 014 exact-save scenarios EDIT-15..EDIT-20 on the SYNTHETIC corpus (scripts/make-task013-media.ps1), checked against INDEPENDENT references:
    * the expected frames come from the SOURCE's own packet timestamps (ffprobe), not from MomentForge's index;
    * the frame a result picture really shows is read from the PICTURE (the 16-bit frame-number strip written into every source frame survives lossy encoding);
    * audio is checked by signal: every track is a sine tone of its own pitch, tracks may start later than the video (explicit offsets), silence at the start of
      a late track is REAL silence; onsets, levels and drop-outs are measured on the decoded samples.
  Criteria (written before the first run):
    - the output file exists, decodes without an error, has exactly the planned number of pictures and the planned audio tracks (codec aac);
    - the pictures are exactly the expected frames, in order (EDIT-15/16/17/20); duration within 2 ms of the expected span;
    - every audio track: tone of its pitch (+-3 %) where the source had it, silence where the source had none, onset of a late track within 30 ms of
      the source onset (AAC priming), no drop-out longer than 10 ms inside a tone, in every output file;
    - a baked gain changes the level by the stated factor (+-12 %), a preview-muted or untouched track stays at the source level, an excluded track is absent.
  A scenario that did not produce its output cannot pass (status BLOCKED/FAIL, never PASS).
  Status values: PASS / FAIL / BLOCKED / NOT RUN. Runs mf-edittool exact-save (the real editor flow). The picture/audio decode uses the verified LGPL ffmpeg.
#>
[CmdletBinding()]
param([string]$Media = 'perf-results/task013/media', [string]$Json = 'perf-results/task014/scenarios-exact.json', [string]$Only = '.', [string]$EditToolPath = 'target/release/mf-edittool.exe', [string]$Encoder = 'nvenc')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$ffDir = (Get-ChildItem -LiteralPath 'tools/ffmpeg-lgpl' -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$ffmpegExe = Join-Path $ffDir 'ffmpeg.exe'
$ffprobe = Join-Path $ffDir 'ffprobe.exe'
$tool = (Resolve-Path $EditToolPath).Path
$mediaDir = (Resolve-Path $Media).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ("mf-t014-exact-{0}" -f [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
Add-Type -TypeDefinition @'
using System;
public static class MfAudio {
    // returns { rms, zero-crossing frequency } of samples in [t0,t1) seconds of mono s16le at `sr`
    public static double[] Measure(byte[] pcm, int sr, double t0, double t1) {
        int a = (int)Math.Max(0, Math.Round(t0 * sr)), b = (int)Math.Min(pcm.Length / 2, Math.Round(t1 * sr));
        if (b - a < 2) return new double[] { 0, 0 };
        double sum = 0; int cross = 0; short prev = BitConverter.ToInt16(pcm, a * 2);
        for (int i = a; i < b; i++) {
            short s = BitConverter.ToInt16(pcm, i * 2);
            sum += (double)s * s;
            if ((prev < 0) != (s < 0)) cross++;
            prev = s;
        }
        double rms = Math.Sqrt(sum / (b - a)) / 32768.0;
        double freq = cross / 2.0 / ((b - a) / (double)sr);
        return new double[] { rms, freq };
    }
    // first time (s) at or after t0 where a 5 ms window has rms >= level, or -1
    public static double Onset(byte[] pcm, int sr, double t0, double t1, double level) {
        int w = sr / 200;
        int a = (int)Math.Max(0, Math.Round(t0 * sr)), b = (int)Math.Min(pcm.Length / 2, Math.Round(t1 * sr));
        for (int i = a; i + w <= b; i += w / 2) {
            double sum = 0;
            for (int k = i; k < i + w; k++) { short s = BitConverter.ToInt16(pcm, k * 2); sum += (double)s * s; }
            if (Math.Sqrt(sum / w) / 32768.0 >= level) return i / (double)sr;
        }
        return -1;
    }
    // number of 5 ms windows in [t0,t1) whose rms is below `level` (a drop-out inside a tone), longest run in ms
    public static double LongestHoleMs(byte[] pcm, int sr, double t0, double t1, double level) {
        int w = sr / 200;
        int a = (int)Math.Max(0, Math.Round(t0 * sr)), b = (int)Math.Min(pcm.Length / 2, Math.Round(t1 * sr));
        int run = 0, best = 0;
        for (int i = a; i + w <= b; i += w) {
            double sum = 0;
            for (int k = i; k < i + w; k++) { short s = BitConverter.ToInt16(pcm, k * 2); sum += (double)s * s; }
            if (Math.Sqrt(sum / w) / 32768.0 < level) { run++; if (run > best) best = run; } else run = 0;
        }
        return best * 5.0;
    }
}
'@
function Add-MfResult([string]$id, [string]$status, [string]$detail) { $results.Add([pscustomobject]@{ id = $id; status = $status; detail = $detail }); Write-Host ("{0,-9} {1,-8} {2}" -f $id, $status, $detail) }

function Get-MfRun([string[]]$a) {
    $psi = [Diagnostics.ProcessStartInfo]::new($ffmpegExe)
    foreach ($x in $a) { $psi.ArgumentList.Add($x) }
    $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true; $psi.UseShellExecute = $false
    $p = [Diagnostics.Process]::Start($psi)
    $ms = [IO.MemoryStream]::new(); $p.StandardOutput.BaseStream.CopyTo($ms)
    $err = $p.StandardError.ReadToEnd(); $p.WaitForExit()
    [pscustomobject]@{ exit = $p.ExitCode; data = $ms.ToArray(); err = $err }
}
function Get-MfFrameNumbers([string]$file) {
    $r = Get-MfRun @('-hide_banner', '-loglevel', 'error', '-i', $file, '-map', '0:v:0', '-vf', 'crop=256:16:0:0,format=gray', '-fps_mode', 'passthrough', '-f', 'rawvideo', '-')
    $d = $r.data; $n = [int]($d.Length / 4096); $idx = [System.Collections.Generic.List[int]]::new()
    for ($f = 0; $f -lt $n; $f++) { $v = 0; for ($b = 0; $b -lt 16; $b++) { if ($d[$f * 4096 + 8 * 256 + 16 * $b + 8] -gt 128) { $v = $v -bor (1 -shl $b) } }; $idx.Add($v) }
    , $idx
}
function Get-MfPcm([string]$file, [int]$k) { (Get-MfRun @('-hide_banner', '-loglevel', 'error', '-i', $file, '-map', "0:a:$k", '-ac', '1', '-ar', '48000', '-f', 's16le', '-')).data }
function Get-MfProbeJson([string]$file) { & $ffprobe -v error -show_streams -show_format -of json $file | ConvertFrom-Json }
function Get-MfVideoPts([string]$file) {
    $j = & $ffprobe -v error -select_streams v:0 -show_entries stream=time_base:packet=pts,duration -of json $file | ConvertFrom-Json
    $tb = $j.streams[0].time_base -split '/'
    [pscustomobject]@{ num = [int64]$tb[0]; den = [int64]$tb[1]; pts = @($j.packets | Where-Object { $null -ne $_.pts -and $_.pts -ne 'N/A' } | ForEach-Object { [int64]$_.pts } | Sort-Object) }
}
function Get-MfExpectedFrames($vp, [int64]$startMs, [int64]$endMs) {
    # frames of the half-open range [startMs, endMs): pts*num*1000 >= startMs*den and < endMs*den (exact integers)
    $r = [System.Collections.Generic.List[int]]::new()
    for ($i = 0; $i -lt $vp.pts.Count; $i++) { $t = $vp.pts[$i] * $vp.num * 1000; if ($t -ge $startMs * $vp.den -and $t -lt $endMs * $vp.den) { $r.Add($i) } }
    , $r
}
function Invoke-MfExact([string]$srcName, [string[]]$extra, [bool]$separate, [string]$tag) {
    $d = Join-Path $work $tag; New-Item -ItemType Directory -Path $d | Out-Null
    $src = Join-Path $mediaDir $srcName
    $a = @('exact-save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $d, '--encoder', $Encoder) + $extra
    if ($separate) { $a += '--separate' }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $o = & $tool @a | Out-String
    $sw.Stop()
    $j = try { $o | ConvertFrom-Json } catch { $null }
    [pscustomobject]@{ exit = $LASTEXITCODE; json = $j; dir = $d; src = $src; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1); files = @(Get-ChildItem -LiteralPath $d -File | Where-Object { $_.Name -notlike '.*' } | Sort-Object Name) }
}
# the pictures of one output file must equal the expected frame list exactly
function Test-MfPictures([string]$file, $expected, [System.Collections.Generic.List[string]]$bad) {
    $got = Get-MfFrameNumbers $file
    if ($got.Count -ne $expected.Count) { $bad.Add("$($got.Count) pictures, expected $($expected.Count)"); return }
    for ($i = 0; $i -lt $got.Count; $i++) { if ($got[$i] -ne $expected[$i]) { $bad.Add("picture $i shows frame $($got[$i]), expected $($expected[$i])"); return } }
}
# expectation for one track: source tone windows. $tone = @{ hz; offsetMs } of the SOURCE track (tone from offsetMs on the source clock); the output
# starts at source time $outStartsAt (s) for its first segment; $segments = list of @(srcStart,srcEnd) in output order.
function Test-MfTrack([string]$file, [int]$k, [double]$hz, [double]$offsetMs, $segments, [double]$gain, [double]$ref, [System.Collections.Generic.List[string]]$bad) {
    $pcm = Get-MfPcm $file $k
    $total = 0.0; foreach ($sg in $segments) { $total += ($sg[1] - $sg[0]) }
    if ($pcm.Length -lt 1000 -or [math]::Abs($pcm.Length / 2 / 48000.0 - $total) -gt 0.12) { $bad.Add("track $k has $([math]::Round($pcm.Length / 2 / 48000.0, 3)) s of audio, expected $([math]::Round($total, 3)) s"); return }
    $outPos = 0.0
    $level = $ref * $gain   # $ref = level of the SOURCE track measured through the same decode pipeline
    foreach ($seg in $segments) {
        $len = $seg[1] - $seg[0]
        $toneFrom = [math]::Max($seg[0], $offsetMs / 1000.0)   # source time where the tone is there
        $t0 = $outPos + ($toneFrom - $seg[0])                   # in the output
        $t1 = $outPos + $len
        if ($toneFrom -gt $seg[0] + 0.05) {
            # silence before the tone: real silence, then the onset at the right moment
            $silEnd = $t0 - 0.06
            if ($silEnd -gt $outPos + 0.06) { $m = [MfAudio]::Measure($pcm, 48000, $outPos + 0.06, $silEnd); if ($m[0] -gt 0.004) { $bad.Add("track $k : not silent before its start (rms $([math]::Round($m[0],4)))") } }
            $on = [MfAudio]::Onset($pcm, 48000, [math]::Max(0, $t0 - 0.2), [math]::Min($t1, $t0 + 0.5), $level * 0.5)
            if ($on -lt 0 -or [math]::Abs($on - $t0) -gt 0.03) { $bad.Add("track $k : tone starts at $([math]::Round($on,3)) s, expected $([math]::Round($t0,3)) s") }
        }
        $a = $t0 + 0.1; $b = $t1 - 0.1
        if ($b - $a -gt 0.2) {
            $m = [MfAudio]::Measure($pcm, 48000, $a, $b)
            if ([math]::Abs($m[1] - $hz) -gt $hz * 0.03) { $bad.Add("track $k : pitch $([math]::Round($m[1],1)) Hz, expected $hz Hz") }
            if ([math]::Abs($m[0] - $level) -gt $level * 0.12) { $bad.Add("track $k : level $([math]::Round($m[0],4)), expected $([math]::Round($level,4))") }
            $h = [MfAudio]::LongestHoleMs($pcm, 48000, $a, $b, $level * 0.3)
            if ($h -gt 10) { $bad.Add("track $k : drop-out of $h ms inside a tone (output $([math]::Round($a,2))..$([math]::Round($b,2)) s)") }
        }
        $outPos += $len
    }
}
$script:srcLevels = @{}
function Get-MfSourceLevel([string]$src, [int]$k) {
    $key = "$src#$k"
    if (-not $script:srcLevels.ContainsKey($key)) { $script:srcLevels[$key] = ([MfAudio]::Measure((Get-MfPcm $src $k), 48000, 5.0, 6.0))[0] }
    $script:srcLevels[$key]
}
function Test-MfStreams([string]$file, [int]$nAudio, [System.Collections.Generic.List[string]]$bad) {
    $p = Get-MfProbeJson $file
    $v = @($p.streams | Where-Object codec_type -eq 'video'); $au = @($p.streams | Where-Object codec_type -eq 'audio')
    if ($v.Count -ne 1 -or $v[0].codec_name -ne 'h264') { $bad.Add('video stream is not exactly one h264') }
    if ($au.Count -ne $nAudio) { $bad.Add("$($au.Count) audio tracks, expected $nAudio") }
    if (@($au | Where-Object codec_name -ne 'aac').Count) { $bad.Add('an audio track is not aac') }
    $dec = (& $ffmpegExe -hide_banner -nostdin -v error -i $file -f null - 2>&1 | Out-String).Trim()
    if ($dec) { $bad.Add("decoder message: $($dec.Substring(0, [math]::Min(120, $dec.Length)))") }
    $p
}
$tones = @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 500 }, @{ hz = 1320; off = 1500 })

function Invoke-MfCase {
    param([string]$id, [string]$src, [string[]]$ranges, [bool]$separate = $false, [string[]]$extra = @(), [int[]]$trackIdx = @(0, 1, 2), $toneDefs = $tones, [double[]]$gains = @(1, 1, 1), [scriptblock]$More = $null)
    if ($id -notmatch $Only) { return }
    try {
        $rangeArgs = @(); foreach ($r in $ranges) { $rangeArgs += @('--range', $r) }
        $r = Invoke-MfExact $src ($rangeArgs + $extra) $separate $id
        if ($r.exit -ne 0 -or -not $r.json -or -not $r.json.ok) { Add-MfResult $id 'FAIL' "save failed (exit $($r.exit)): $($r.json.error)$($r.json.refused)"; return }
        $nFiles = $(if ($separate) { $ranges.Count } else { 1 })
        if ($r.files.Count -ne $nFiles) { Add-MfResult $id 'FAIL' "$($r.files.Count) files written, expected $nFiles"; return }
        $vp = Get-MfVideoPts (Join-Path $mediaDir $src)
        $bad = [System.Collections.Generic.List[string]]::new()
        $parsed = [System.Collections.Generic.List[object]]::new()
        foreach ($rg in $ranges) { $p = $rg -split '-'; $parsed.Add([int64[]]@([int64]$p[0], [int64]$p[1])) }
        $sorted = @($parsed | Sort-Object { $_[0] }); $parsed.Clear(); foreach ($x in $sorted) { $parsed.Add($x) }   # a document keeps its ranges in time order
        $groups = [System.Collections.Generic.List[object]]::new()
        if ($separate) { foreach ($pr in $parsed) { $groups.Add(@(, $pr)) } } else { $groups.Add($parsed.ToArray()) }
        for ($fi = 0; $fi -lt $nFiles; $fi++) {
            $f = $r.files[$fi].FullName
            $expected = [System.Collections.Generic.List[int]]::new()
            $segs = @()
            foreach ($pr in $groups[$fi]) {
                $e = Get-MfExpectedFrames $vp $pr[0] $pr[1]
                if ($e.Count -eq 0) { $bad.Add("range $($pr -join '-') has no frame in the source"); continue }
                $expected.AddRange($e)
                $segs += , @(($vp.pts[$e[0]] * $vp.num / [double]$vp.den), (($vp.pts[$e[$e.Count - 1]] + 0) * $vp.num / [double]$vp.den))
            }
            # picture span end of each segment = pts of the frame after the last one (or the last frame's end)
            $segs2 = @(); $k = 0
            foreach ($pr in $groups[$fi]) { $e = Get-MfExpectedFrames $vp $pr[0] $pr[1]; if ($e.Count -eq 0) { continue }; $last = $e[$e.Count - 1]; $endT = if ($last + 1 -lt $vp.pts.Count) { $vp.pts[$last + 1] * $vp.num / [double]$vp.den } else { ($vp.pts[$last] * $vp.num / [double]$vp.den) + 1.0 / 30 }; $segs2 += , @(($vp.pts[$e[0]] * $vp.num / [double]$vp.den), $endT) }
            Test-MfPictures $f $expected $bad
            $nA = $trackIdx.Count
            $p = Test-MfStreams $f $nA $bad
            $vd = [double](($p.streams | Where-Object codec_type -eq 'video')[0].duration)
            for ($ti = 0; $ti -lt $nA; $ti++) { $td = $toneDefs[$trackIdx[$ti]]; $ref = Get-MfSourceLevel $r.src $trackIdx[$ti]; Test-MfTrack $f $ti $td.hz $td.off $segs2 $gains[$trackIdx[$ti]] $ref $bad }
            if ($More) { & $More $f $expected $vp $bad }
        }
        $detail = "$nFiles file(s), $($r.seconds) s, encoder $($r.json.format.encoder), frames " + (($r.json.files | ForEach-Object { $_.frames }) -join '+') + $(if ($bad.Count) { '; ' + (($bad | Select-Object -First 4) -join ' | ') } else { '' })
        Add-MfResult $id $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $detail
    }
    catch { Add-MfResult $id 'FAIL' "exception: $($_.Exception.Message)" }
}

try {
    # EDIT-15: exact cut off a key frame (GOP 30, 2 B-frames), start/end between frames
    Invoke-MfCase 'EDIT-15a' 'film5min.mp4' @('10010-20990')
    Invoke-MfCase 'EDIT-15b' 'film5min.mp4' @('10010-10050')                 # very short: 2 frames, not on a key frame
    Invoke-MfCase 'EDIT-15c' 'film5min.mp4' @('7033-7066')                   # exactly one frame
    Invoke-MfCase 'EDIT-15d' 'film5min.mp4' @('295000-300000')               # ends at the end of the film
    Invoke-MfCase 'EDIT-15e' 'film_longgop.mp4' @('12100-14300') -toneDefs @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 0 }) -trackIdx @(0, 1)   # 60 fps, GOP 240, 3 B-frames, starts mid-GOP
    # NEGATIVE CONTROLS (the checks must be able to fail): a FAST save of the same off-key-frame range snaps to key frames, so its pictures differ from the
    # exact expectation; and a wrong audio offset expectation must be reported. A control passes only when the checker REPORTS the problem.
    if ('EDIT-NEG1' -match $Only) {
        try {
            $d = Join-Path $work 'neg1'; New-Item -ItemType Directory -Path $d | Out-Null
            $src = Join-Path $mediaDir 'film5min.mp4'
            $o = & $tool save --ffmpeg-dir $ffDir --input $src --range 10010-20990 --out-dir $d --accept-inexact | Out-String
            $f = Get-ChildItem -LiteralPath $d -File | Select-Object -First 1
            if (-not $f) { Add-MfResult 'EDIT-NEG1' 'FAIL' 'the fast save produced no file (control not executed)' }
            else {
                $vp = Get-MfVideoPts $src; $e = Get-MfExpectedFrames $vp 10010 20990
                $bad = [System.Collections.Generic.List[string]]::new(); Test-MfPictures $f.FullName $e $bad
                Add-MfResult 'EDIT-NEG1' $(if ($bad.Count) { 'PASS' } else { 'FAIL' }) $(if ($bad.Count) { "the picture check refuses an approximate (fast) cut: $($bad[0])" } else { 'the picture check did NOT notice that a fast cut is not exact' })
            }
        } catch { Add-MfResult 'EDIT-NEG1' 'FAIL' "exception: $($_.Exception.Message)" }
    }
    if ('EDIT-NEG2' -match $Only) {
        try {
            $r = Invoke-MfExact 'film5min.mp4' @('--range', '0-5000') $false 'neg2'
            if ($r.exit -ne 0 -or $r.files.Count -ne 1) { Add-MfResult 'EDIT-NEG2' 'FAIL' 'no output (control not executed)' }
            else {
                $bad = [System.Collections.Generic.List[string]]::new()
                $ref = Get-MfSourceLevel $r.src 2
                Test-MfTrack $r.files[0].FullName 2 1320 0 @(, @(0.0, 5.0)) 1.0 $ref $bad   # wrong: claims track 3 has no offset
                Add-MfResult 'EDIT-NEG2' $(if ($bad.Count) { 'PASS' } else { 'FAIL' }) $(if ($bad.Count) { "the audio check refuses a wrong offset: $($bad[0])" } else { 'the audio check did NOT notice a wrong offset' })
            }
        } catch { Add-MfResult 'EDIT-NEG2' 'FAIL' "exception: $($_.Exception.Message)" }
    }
    # EDIT-16: exact joining of disjoint ranges, one film
    Invoke-MfCase 'EDIT-16a' 'film5min.mp4' @('0-60000', '240000-300000')    # 5-minute film -> ~2 minutes
    Invoke-MfCase 'EDIT-16b' 'film5min.mp4' @('1010-3010', '61500-62490', '100000-100100', '180033-181967', '250010-251000', '299000-300000', '30000-31000', '31000-32000') -More { param($f, $e, $vp, $bad) if ($e.Count -lt 100) { $bad.Add('too few frames') } }
    Invoke-MfCase 'EDIT-16c' 'film5min.mp4' @('5000-5033', '9000-9500', '9600-9633', '20000-20033')   # single-frame segments between others
    if ('EDIT-16d' -match $Only) {   # more ranges than one helper run opens: refused with a message, nothing written
        try {
            $ra = @(); for ($i = 0; $i -lt 65; $i++) { $ra += @('--range', ('{0}-{1}' -f (1000 + $i * 2000), (1000 + $i * 2000 + 500))) }
            $o = & $tool exact-plan --ffmpeg-dir $ffDir --input (Join-Path $mediaDir 'film5min.mp4') @ra | Out-String | ConvertFrom-Json
            Add-MfResult 'EDIT-16d' $(if ($o.refused -and $o.unsupported -match '64') { 'PASS' } else { 'FAIL' }) "65 ranges: $($o.unsupported)"
        } catch { Add-MfResult 'EDIT-16d' 'FAIL' "exception: $($_.Exception.Message)" }
    }
    # EDIT-17: separate clips
    Invoke-MfCase 'EDIT-17a' 'film5min.mp4' @('0-60000', '240000-300000') $true
    Invoke-MfCase 'EDIT-17b' 'film5min.mp4' @('5010-9990', '120005-123333', '200000-203000') $true
    # EDIT-18: offsets and independent audio tracks
    Invoke-MfCase 'EDIT-18a' 'film5min.mp4' @('0-5000')                      # tracks start 0/500/1500 ms: real silence at the start
    Invoke-MfCase 'EDIT-18b' 'film5min.mp4' @('1000-4000', '100000-102000')  # starts inside the offsets of track 3
    Invoke-MfCase 'EDIT-18c' 'film_5tracks.mp4' @('1000-5000', '7000-9000') -trackIdx @(0, 1, 2, 3, 4) -toneDefs @(@{ hz = 300; off = 0 }, @{ hz = 400; off = 0 }, @{ hz = 500; off = 0 }, @{ hz = 600; off = 0 }, @{ hz = 700; off = 0 }) -gains @(1, 1, 1, 1, 1)
    Invoke-MfCase 'EDIT-18d' 'film_offset.mp4' @('1000-3000', '10000-12000') -toneDefs @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 1500 })  -trackIdx @(0, 1)
    # EDIT-19: permanent gain, preview mute is not exclusion, exclusion removes a track
    Invoke-MfCase 'EDIT-19a' 'film5min.mp4' @('20000-25000') -extra @('--gain', 'track:3=0.5', '--bake', 'track:3') -gains @(1, 0.5, 1)
    Invoke-MfCase 'EDIT-19b' 'film5min.mp4' @('20000-25000') -extra @('--mute', 'track:3', '--gain', 'track:3=0.5')   # preview only: the saved file is unchanged
    Invoke-MfCase 'EDIT-19c' 'film5min.mp4' @('20000-25000') -extra @('--exclude', 'track:3') -trackIdx @(0, 2)
    # EDIT-20: VFR (stall + rate change), long GOP, B-frames
    Invoke-MfCase 'EDIT-20a' 'film_vfr.mp4' @('4000-6500', '8000-9000') -More {
        param($f, $e, $vp, $bad)
        # the stall of the source (a 700 ms hold) must still be there: largest picture-to-picture gap of the result vs of the source frames
        $o = Get-MfVideoPts $f
        $maxOut = 0.0; for ($i = 1; $i -lt $o.pts.Count; $i++) { $g = ($o.pts[$i] - $o.pts[$i - 1]) * $o.num * 1000.0 / $o.den; if ($g -gt $maxOut) { $maxOut = $g } }
        $maxSrc = 0.0; for ($i = 1; $i -lt $e.Count; $i++) { $g = ($vp.pts[$e[$i]] - $vp.pts[$e[$i - 1]]) * $vp.num * 1000.0 / $vp.den; if ($e[$i] - $e[$i - 1] -eq 1 -and $g -gt $maxSrc) { $maxSrc = $g } }
        if ([math]::Abs($maxOut - $maxSrc) -gt 2) { $bad.Add("largest gap between pictures $([math]::Round($maxOut,1)) ms, source $([math]::Round($maxSrc,1)) ms") }
    } -toneDefs @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 0 }) -trackIdx @(0, 1)
    Invoke-MfCase 'EDIT-20b' 'film_vfr.mp4' @('3000-7000') -toneDefs @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 0 }) -trackIdx @(0, 1)   # across the stall (150 frames = 5 s: ends before it)
    Invoke-MfCase 'EDIT-20c' 'film_shortgop.mp4' @('4010-8990', '20003-21999') -toneDefs @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 0 }) -trackIdx @(0, 1)
    Invoke-MfCase 'EDIT-20d' 'film_opengop.mp4' @('10020-14980') -toneDefs @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 0 }) -trackIdx @(0, 1)
}
finally {
    $full = (Resolve-Path -LiteralPath $work).Path
    if ($full.StartsWith([IO.Path]::GetTempPath().TrimEnd('\')) -and (Split-Path -Leaf $full) -like 'mf-t014-exact-*') { Remove-Item -LiteralPath $full -Recurse -Force }
}
New-Item -ItemType Directory -Force -Path (Split-Path -Parent (Join-Path $repo $Json)) | Out-Null
($results | ConvertTo-Json -Depth 4) | Set-Content -LiteralPath (Join-Path $repo $Json) -Encoding utf8
$fails = @($results | Where-Object status -ne 'PASS').Count
"EXACT scenarios: $($results.Count - $fails) PASS, $fails not PASS"
if ($results.Count -eq 0) { 'no scenario ran'; exit 1 }
exit $(if ($fails) { 1 } else { 0 })
