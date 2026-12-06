#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-T, PUB-AUD-R / PUB-OUT-R: where the audio SIGNAL (not only the stream start) and the pictures of an exact save / export really are, measured on the DECODED result and compared
  with the plan of the edit. Criteria are registered in docs/phases/LIBRARY_EDITOR_UX.md section 13.1 BEFORE the measurement. Synthetic sources only (film5min.mp4: tones 440/880/1320 Hz starting at
  0/500/1500 ms, frame number burned into the picture; film_offset.mp4: picture from 400 ms, tones 0/1500 ms).
.DESCRIPTION
  One JSON line per case and per negative control; the exit code is 1 when a case fails or a negative control is NOT detected by the signal measurement.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$OutDir,
    [string]$Media = '',
    [string]$Only = '.',
    [string]$Root = ''
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
if (-not $Media) { $Media = Join-Path $Root 'perf-results/task013/media' }
$tool = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-edittool.exe'
$ffDir = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$ffmpegExe = Join-Path $ffDir 'ffmpeg.exe'; $ffprobe = Join-Path $ffDir 'ffprobe.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
# registered tolerances (docs/phases/LIBRARY_EDITOR_UX.md 13.1)
$OnsetTolMs = 12; $LenTolMs = 30; $TimeTolMs = 1.0; $EndTolMs = 2.0
Add-Type -TypeDefinition @'
using System;
public static class MfSig {
    // amplitude of the tone `hz` in the 10 ms window centred on t (s), mono s16le at sr (Goertzel; 1.0 = full scale sine)
    public static double Amp(byte[] pcm, int sr, double hz, double t) {
        int n = sr / 100, a = (int)Math.Round(t * sr) - n / 2;
        if (a < 0 || a + n > pcm.Length / 2) return 0;
        double w = 2 * Math.PI * hz / sr, c = 2 * Math.Cos(w), s1 = 0, s2 = 0;
        for (int i = 0; i < n; i++) { double x = BitConverter.ToInt16(pcm, (a + i) * 2) / 32768.0; double s = x + c * s1 - s2; s2 = s1; s1 = s; }
        double re = s1 - s2 * Math.Cos(w), im = s2 * Math.Sin(w);
        return 2 * Math.Sqrt(re * re + im * im) / n;
    }
    public static double Median(double[] v) { if (v.Length == 0) return 0; var c = (double[])v.Clone(); Array.Sort(c); return c[c.Length / 2]; }
    // first t in [t0,t1] (1 ms step) where the amplitude reaches `level`, or -1
    public static double Onset(byte[] pcm, int sr, double hz, double t0, double t1, double level) {
        for (double t = Math.Max(0.005, t0); t <= t1; t += 0.001) if (Amp(pcm, sr, hz, t) >= level) return t;
        return -1;
    }
    public static double[] Curve(byte[] pcm, int sr, double hz, double t0, double t1, double step) {
        var l = new System.Collections.Generic.List<double>();
        for (double t = t0; t <= t1; t += step) l.Add(Amp(pcm, sr, hz, t));
        return l.ToArray();
    }
    public static double Max(double[] v) { double m = 0; foreach (var x in v) if (x > m) m = x; return m; }
    public static double Min(double[] v) { double m = double.MaxValue; foreach (var x in v) if (x < m) m = x; return v.Length == 0 ? 0 : m; }
}
'@
function Get-MfRun([string[]]$a) {
    $psi = [Diagnostics.ProcessStartInfo]::new($ffmpegExe)
    foreach ($x in $a) { $psi.ArgumentList.Add($x) }
    $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true; $psi.RedirectStandardInput = $true; $psi.UseShellExecute = $false
    $p = [Diagnostics.Process]::Start($psi); $p.StandardInput.Close()
    $ms = [IO.MemoryStream]::new(); $errTask = $p.StandardError.ReadToEndAsync(); $p.StandardOutput.BaseStream.CopyTo($ms)
    $p.WaitForExit()
    [pscustomobject]@{ exit = $p.ExitCode; data = $ms.ToArray(); err = $errTask.Result }
}
function Get-MfPcm([string]$file, [int]$k) { (Get-MfRun @('-hide_banner', '-nostdin', '-loglevel', 'error', '-i', $file, '-map', "0:a:$k", '-ac', '1', '-ar', '48000', '-f', 's16le', '-')).data }
function Get-MfFrameNumbers([string]$file) {
    $r = Get-MfRun @('-hide_banner', '-nostdin', '-loglevel', 'error', '-i', $file, '-map', '0:v:0', '-vf', 'crop=256:16:0:0,format=gray', '-fps_mode', 'passthrough', '-f', 'rawvideo', '-')
    $d = $r.data; $n = [int]($d.Length / 4096); $idx = [System.Collections.Generic.List[int]]::new()
    for ($f = 0; $f -lt $n; $f++) { $v = 0; for ($b = 0; $b -lt 16; $b++) { if ($d[$f * 4096 + 8 * 256 + 16 * $b + 8] -gt 128) { $v = $v -bor (1 -shl $b) } }; $idx.Add($v) }
    , $idx
}
function Get-MfDecodedTimes([string]$file) {
    # presentation times of the pictures a decoder produces, in presentation order
    $j = & $ffprobe -v error -select_streams v:0 -show_entries frame=best_effort_timestamp_time -of json $file | ConvertFrom-Json
    , @($j.frames | ForEach-Object { [double]$_.best_effort_timestamp_time } | Sort-Object)
}
function Get-MfVideoPts([string]$file) {
    $j = & $ffprobe -v error -select_streams v:0 -show_entries stream=time_base:packet=pts -of json $file | ConvertFrom-Json
    $tb = $j.streams[0].time_base -split '/'
    [pscustomobject]@{ num = [int64]$tb[0]; den = [int64]$tb[1]; pts = @($j.packets | Where-Object { $null -ne $_.pts -and $_.pts -ne 'N/A' } | ForEach-Object { [int64]$_.pts } | Sort-Object) }
}
function Get-MfStreamStarts([string]$file) {
    $j = & $ffprobe -v error -show_entries stream=codec_type,start_time -of json $file | ConvertFrom-Json
    $v = @($j.streams | Where-Object codec_type -eq 'video')[0]
    [pscustomobject]@{ video = [double]$v.start_time; audio = @($j.streams | Where-Object codec_type -eq 'audio' | ForEach-Object { [double]$_.start_time }) }
}
# the plan of a list of ranges (ms, source clock): frames [pts>=start, pts<end), segment picture span [first pts, next frame pts), output start of each segment
function Get-MfPlan($vp, $ranges) {
    $segs = @(); $frames = [System.Collections.Generic.List[int]]::new(); $outPos = 0.0
    $sorted = [System.Collections.Generic.List[object]]::new(); foreach ($x in $ranges) { $sorted.Add($x) }; $sorted.Sort([Comparison[object]]{ param($a, $b) ([int64]$a[0]).CompareTo([int64]$b[0]) })
    foreach ($pr in $sorted) {
        $e = @(); for ($i = 0; $i -lt $vp.pts.Count; $i++) { $t = $vp.pts[$i] * $vp.num * 1000; if ($t -ge $pr[0] * $vp.den -and $t -lt $pr[1] * $vp.den) { $e += $i } }
        if (-not $e.Count) { continue }
        $first = $vp.pts[$e[0]] * $vp.num / [double]$vp.den; $last = $e[$e.Count - 1]
        $end = if ($last + 1 -lt $vp.pts.Count) { $vp.pts[$last + 1] * $vp.num / [double]$vp.den } else { ($vp.pts[$last] * $vp.num / [double]$vp.den) + 1.0 / 30 }
        $times = @($e | ForEach-Object { $outPos + ($vp.pts[$_] * $vp.num / [double]$vp.den - $first) })
        $segs += , [pscustomobject]@{ src0 = $first; src1 = $end; out0 = $outPos; len = $end - $first; frames = $e; outTimes = $times }
        $frames.AddRange([int[]]$e); $outPos += $end - $first
    }
    [pscustomobject]@{ segs = $segs; frames = $frames; total = $outPos }
}
# pictures: identifiers = plan, presentation times = plan (+-1 ms), end = plan (+-2 ms)
function Test-MfPictures([string]$file, $plan, $bad, [hashtable]$m) {
    $got = Get-MfFrameNumbers $file
    $m.pictures = $got.Count; $m.planned = $plan.frames.Count
    if ($got.Count -ne $plan.frames.Count) { $bad.Add("pictures: $($got.Count) decoded, $($plan.frames.Count) planned"); return }
    for ($i = 0; $i -lt $got.Count; $i++) { if ($got[$i] -ne $plan.frames[$i]) { $bad.Add("picture $i shows frame $($got[$i]), plan $($plan.frames[$i])"); break } }
    $dt = Get-MfDecodedTimes $file
    $exp = @($plan.segs | ForEach-Object { $_.outTimes } | ForEach-Object { $_ })
    if ($dt.Count -ne $exp.Count) { $bad.Add("decoded times: $($dt.Count) vs $($exp.Count)"); return }
    $shift = $dt[0] - $exp[0]; $worst = 0.0
    for ($i = 0; $i -lt $dt.Count; $i++) { $d = [math]::Abs(($dt[$i] - $shift) - $exp[$i]) * 1000; if ($d -gt $worst) { $worst = $d } }
    $m.first_picture_s = [math]::Round($dt[0], 4); $m.worst_picture_time_error_ms = [math]::Round($worst, 3)
    if ($worst -gt $TimeTolMs) { $bad.Add("a picture time differs from the plan by $([math]::Round($worst,2)) ms") }
    $fmt = (& $ffprobe -v error -select_streams v:0 -show_entries stream=duration -of csv=p=0 $file | Select-Object -First 1)
    $endGot = $dt[$dt.Count - 1] - $dt[0] + (1.0 / 30)
    $m.picture_span_s = [math]::Round($endGot, 4); $m.planned_span_s = [math]::Round($plan.total, 4)
    if ([math]::Abs($endGot - $plan.total) * 1000 -gt $EndTolMs + 1000.0 / 30 * 0) { $bad.Add("the picture span is $([math]::Round($endGot,4)) s, plan $([math]::Round($plan.total,4)) s") }
}
# one tone in one decoded track against the plan: onsets, silence before, continuity at every segment start and at the end
function Test-MfTone($pcm, [double]$hz, [double]$offsetS, $plan, $bad, [string]$label, [hashtable]$m, [double]$fallback = 0) {
    $segs = $plan.segs
    # reference level: median of the interior of every place the tone should be there
    $present = @()
    foreach ($s in $segs) { $from = [math]::Max($s.src0, $offsetS); $a = $s.out0 + ($from - $s.src0) + 0.2; $b = $s.out0 + $s.len - 0.12; if ($b -gt $a) { $present += [MfSig]::Curve($pcm, 48000, $hz, $a, $b, 0.01) } }
    $ref = if ($present.Count) { [MfSig]::Median([double[]]$present) } else { $fallback }
    if ($ref -lt 0.02) { $bad.Add("$label : no reference level for $hz Hz ($([math]::Round($ref,4)))"); return }
    $worstOnset = 0.0; $k = 0
    foreach ($s in $segs) {
        $k++
        $from = [math]::Max($s.src0, $offsetS); $t0 = $s.out0 + ($from - $s.src0); $t1 = $s.out0 + $s.len
        if ($from -gt $s.src0 + 0.05 -and $from -lt $s.src1 - 0.1) {
            $on = [MfSig]::Onset($pcm, 48000, $hz, [math]::Max(0, $t0 - 0.25), [math]::Min($t1, $t0 + 0.6), 0.5 * $ref)
            if ($on -lt 0) { $bad.Add("$label seg$k : tone $hz Hz never starts (expected $([math]::Round($t0,3)) s)") }
            else {
                $e = ($on - $t0) * 1000; if ([math]::Abs($e) -gt [math]::Abs($worstOnset)) { $worstOnset = $e }
                if ([math]::Abs($e) -gt $OnsetTolMs) { $bad.Add("$label seg$k : tone $hz Hz starts at $([math]::Round($on,4)) s, plan $([math]::Round($t0,4)) s (error $([math]::Round($e,1)) ms)") }
            }
            $sa = $s.out0 + 0.06; $sb = $t0 - 0.03
            if ($sb -gt $sa) { $mx = [MfSig]::Max([MfSig]::Curve($pcm, 48000, $hz, $sa, $sb, 0.01)); if ($mx -gt 0.1 * $ref) { $bad.Add("$label seg$k : $hz Hz not silent before its start (amp $([math]::Round($mx/$ref,2)) of the level)") } }
        }
        elseif ($from -le $s.src0 + 0.05) {
            $med = [MfSig]::Median([MfSig]::Curve($pcm, 48000, $hz, $s.out0 + 0.05, $s.out0 + 0.15, 0.01))
            if ($med -lt 0.5 * $ref) { $bad.Add("$label seg$k : $hz Hz is missing at the start of the segment") }
        }
        else {
            $mx = [MfSig]::Max([MfSig]::Curve($pcm, 48000, $hz, $s.out0 + 0.06, $t1 - 0.06, 0.01))
            if ($mx -gt 0.1 * $ref) { $bad.Add("$label seg$k : $hz Hz is there although the source has none yet") }
        }
        if ($from -lt $s.src1 - 0.3) {
            $tail = [MfSig]::Median([MfSig]::Curve($pcm, 48000, $hz, $t1 - 0.1, $t1 - 0.02, 0.01))
            if ($tail -lt 0.5 * $ref) { $bad.Add("$label seg$k : $hz Hz is missing at the end of the segment") }
            $mn = [MfSig]::Min([MfSig]::Curve($pcm, 48000, $hz, [math]::Max($t0 + 0.15, $s.out0 + 0.1), $t1 - 0.12, 0.005))
            if ($mn -lt 0.3 * $ref -and $t1 - 0.12 - [math]::Max($t0 + 0.15, $s.out0 + 0.1) -gt 0.1) { $bad.Add("$label seg$k : drop-out inside the $hz Hz tone") }
        }
    }
    $m["onset_worst_error_ms_$label"] = [math]::Round($worstOnset, 2)
}
$tones = @(@{ hz = 440; off = 0.0 }, @{ hz = 880; off = 0.5 }, @{ hz = 1320; off = 1.5 })
$tonesOffsetFilm = @(@{ hz = 440; off = 0.0 }, @{ hz = 880; off = 1.5 })
function Add-MfShift([byte[]]$pcm, [int]$samples) {
    if ($samples -gt 0) { $z = New-Object byte[] (2 * $samples); return [byte[]]($z + $pcm) }
    if ($samples -lt 0 -and (-2 * $samples) -lt $pcm.Length) { return [byte[]]($pcm[(-2 * $samples)..($pcm.Length - 1)]) }
    $pcm
}
function Test-MfAudio([string]$file, $plan, $toneDefs, [string]$mode, $bad, [hashtable]$m, $srcLevels = $null) {
    $nA = @((& $ffprobe -v error -select_streams a -show_entries stream=index -of csv=p=0 $file)).Count
    if ($mode -eq 'none') { if ($nA -ne 0) { $bad.Add("$nA audio streams in a no-audio file") }; return }
    $starts = Get-MfStreamStarts $file; $m.stream_start_audio_minus_video_ms = @($starts.audio | ForEach-Object { [math]::Round(($_ - $starts.video) * 1000, 2) })
    # a player puts the samples of a stream at its start time: the decoded samples are shifted by it, so that the signal is measured on the clock of the pictures
    $shiftOf = { param($k) [int][math]::Round(($starts.audio[$k] - $starts.video) * 48000) }
    if ($mode -eq 'mix') {
        if ($nA -ne 1) { $bad.Add("$nA audio streams in a mix, expected 1"); return }
        $pcm = Add-MfShift (Get-MfPcm $file 0) (& $shiftOf 0)
        $len = $pcm.Length / 2 / 48000.0; $m.audio_len_error_ms = [math]::Round(($len - $plan.total) * 1000, 1)
        if ([math]::Abs($len - $plan.total) * 1000 -gt $LenTolMs) { $bad.Add("mix lasts $([math]::Round($len,3)) s, picture $([math]::Round($plan.total,3)) s") }
        foreach ($td in $toneDefs) { Test-MfTone $pcm $td.hz $td.off $plan $bad "mix-$($td.hz)" $m }
    }
    else {
        if ($nA -ne $toneDefs.Count) { $bad.Add("$nA audio streams, expected $($toneDefs.Count)"); return }
        for ($k = 0; $k -lt $nA; $k++) {
            $pcm = Add-MfShift (Get-MfPcm $file $k) (& $shiftOf $k)
            $len = $pcm.Length / 2 / 48000.0; $m["audio_len_error_ms_t$k"] = [math]::Round(($len - $plan.total) * 1000, 1)
            if ([math]::Abs($len - $plan.total) * 1000 -gt $LenTolMs) { $bad.Add("track $k lasts $([math]::Round($len,3)) s, picture $([math]::Round($plan.total,3)) s") }
            Test-MfTone $pcm $toneDefs[$k].hz $toneDefs[$k].off $plan $bad "t$k-$($toneDefs[$k].hz)" $m $(if ($srcLevels) { $srcLevels[$k] } else { 0 })
        }
    }
}
$results = [System.Collections.Generic.List[object]]::new(); $failed = 0
function Add-MfCase([string]$id, [string]$status, $bad, [hashtable]$m) {
    $line = [ordered]@{ case = $id; status = $status; problems = @($bad | Select-Object -First 6) }
    foreach ($k in ($m.Keys | Sort-Object)) { $line[$k] = $m[$k] }
    $results.Add([pscustomobject]$line); ($line | ConvertTo-Json -Compress -Depth 4)
}
$work = Join-Path $OutDir 'work'; New-Item -ItemType Directory -Force -Path $work | Out-Null
function Invoke-MfSave([string]$cmd, [string]$srcName, [string[]]$ranges, [string]$tag, [string[]]$extra = @()) {
    $d = Join-Path $work $tag; New-Item -ItemType Directory -Force -Path $d | Out-Null
    $a = @($cmd, '--ffmpeg-dir', $ffDir, '--input', (Join-Path $Media $srcName), '--out-dir', $d)
    foreach ($r in $ranges) { $a += @('--range', $r) }
    $a += $extra
    $o = & $tool @a 2>$null | Out-String
    $j = try { $o | ConvertFrom-Json } catch { $null }
    $f = @(Get-ChildItem -LiteralPath $d -File | Where-Object { $_.Name -notlike '.*' -and $_.Extension -in '.mp4', '.mkv' } | Sort-Object Name)
    [pscustomobject]@{ json = $j; files = $f; dir = $d; args = $a }
}
$script:lvCache = @{}
function Get-MfSrcLevel([string]$srcName, [int]$k, [double]$hz) {
    $key = "$srcName#$k"
    if (-not $script:lvCache.ContainsKey($key)) { $pc = (Get-MfRun @("-hide_banner", "-nostdin", "-loglevel", "error", "-ss", "4", "-t", "3", "-i", (Join-Path $Media $srcName), "-map", "0:a:$k", "-ac", "1", "-ar", "48000", "-f", "s16le", "-")).data; $script:lvCache[$key] = [MfSig]::Median([MfSig]::Curve($pc, 48000, $hz, 0.5, 2.5, 0.01)) }
    $script:lvCache[$key]
}
function Invoke-MfCase([string]$id, [string]$cmd, [string]$srcName, [string[]]$ranges, [string]$mode, $toneDefs, [string[]]$extra = @()) {
    if ($id -notmatch $Only) { return }
    $bad = [System.Collections.Generic.List[string]]::new(); $m = @{}
    try {
        $r = Invoke-MfSave $cmd $srcName $ranges $id $extra
        if (-not $r.json -or -not $r.json.ok -or $r.files.Count -ne 1) { $bad.Add("save failed: $($r.json.error)$($r.json.refused) files=$($r.files.Count)") }
        else {
            $vp = Get-MfVideoPts (Join-Path $Media $srcName)
            $parsed = @($ranges | ForEach-Object { $p = $_ -split '-'; , [int64[]]@([int64]$p[0], [int64]$p[1]) })
            $plan = Get-MfPlan $vp $parsed
            Test-MfPictures $r.files[0].FullName $plan $bad $m
            $lv = @(0..($toneDefs.Count - 1) | ForEach-Object { Get-MfSrcLevel $srcName $_ $toneDefs[$_].hz })
            Test-MfAudio $r.files[0].FullName $plan $toneDefs $mode $bad $m $lv
            $m.file = $r.files[0].FullName
        }
    }
    catch { $bad.Add("exception: $($_.Exception.Message)") }
    $st = if ($bad.Count) { 'FAIL' } else { 'PASS' }; if ($st -eq 'FAIL') { $script:failed++ }
    Add-MfCase $id $st $bad $m
}
$exp = @('--container', 'mp4', '--codec', 'h264', '--encoder', 'auto', '--resolution', '720', '--fps', '30', '--mode', 'size', '--limit', '60.000000MB', '--audio-kbps', '160', '--max-attempts', '3')
Invoke-MfCase 'A1-exact-0-5000'              'exact-save' 'film5min.mp4' @('0-5000') 'separate' $tones
Invoke-MfCase 'A2-exact-1000-5000'           'exact-save' 'film5min.mp4' @('1000-5000') 'separate' $tones
Invoke-MfCase 'A3-exact-200-400'             'exact-save' 'film5min.mp4' @('200-400') 'separate' $tones
Invoke-MfCase 'A4-exact-0-2000-10000-12000'  'exact-save' 'film5min.mp4' @('0-2000', '10000-12000') 'separate' $tones
Invoke-MfCase 'A5-exact-1000-2500-3000-4000' 'exact-save' 'film5min.mp4' @('1000-2500', '3000-4000') 'separate' $tones
Invoke-MfCase 'A6a-export-separate'          'export' 'film5min.mp4' @('0-2000', '10000-12000') 'separate' $tones ($exp + @('--audio-mode', 'separate'))
Invoke-MfCase 'A6b-export-mix'               'export' 'film5min.mp4' @('0-2000', '10000-12000') 'mix' $tones ($exp + @('--audio-mode', 'mix'))
Invoke-MfCase 'A6c-export-none'              'export' 'film5min.mp4' @('0-2000', '10000-12000') 'none' $tones ($exp + @('--audio-mode', 'none'))
Invoke-MfCase 'A7-exact-offset-film'         'exact-save' 'film_offset.mp4' @('1000-3000', '10000-12000') 'separate' $tonesOffsetFilm
# negative controls: files damaged ON PURPOSE from the good A6a export result (the request that the production check below is given); the measurement of the signal must catch every one of them
if ('K' -match $Only -or $Only -eq '.') {
    $good = @(Get-ChildItem -LiteralPath (Join-Path $work 'A6a-export-separate') -File | Where-Object Extension -eq '.mp4')
    if ($good.Count -eq 1) {
        $va = @('export-verify', '--ffmpeg-dir', $ffDir, '--input', (Join-Path $Media 'film5min.mp4'), '--out-dir', (Join-Path $work 'verify-out'), '--range', '0-2000', '--range', '10000-12000') + $exp + @('--audio-mode', 'separate'); $script:verifyArgs = Join-Path $OutDir 'args-verify.txt'; Set-Content -LiteralPath $script:verifyArgs -Value $va -Encoding utf8
        $g = $good[0].FullName; $vp = Get-MfVideoPts (Join-Path $Media 'film5min.mp4'); $plan = Get-MfPlan $vp @([int64[]]@(0, 2000), [int64[]]@(10000, 12000))
        function Add-MfControl([string]$id, [string]$file, [string]$why, [bool]$expectDetect = $true) {
            $bad = [System.Collections.Generic.List[string]]::new(); $m = @{}
            Test-MfAudio $file $plan $tones 'separate' $bad $m
            $pv = (& $tool --args-file $script:verifyArgs --verify-file $file 2>$null | Out-String); $pj = try { $pv | ConvertFrom-Json } catch { $null }
            $m.production_verdict = if ($pj -and $pj.ok) { 'ACCEPTED' } else { 'REJECTED: ' + $pj.error }
            $st = if ($expectDetect) { if ($bad.Count) { "DETECTED" } else { "MISSED" } } else { if ($bad.Count) { "FALSE-ALARM" } else { "CLEAN" } }; if ($st -in "MISSED", "FALSE-ALARM") { $script:failed++ }
            $m.control_of = $why; $m.file = $file
            Add-MfCase $id $st $bad $m
        }
        Add-MfControl 'K0-good-file-must-be-clean-and-accepted' $g 'the unmodified good export' $false
        $k1 = Join-Path $work 'K1-audio-22ms-late.mp4'; & $ffmpegExe -nostdin -v error -y -i $g -itsoffset 0.022 -i $g -map 0:v -map 1:a -c copy $k1 2>$null
        Add-MfControl 'K1-audio-22ms-late' $k1 'the shift that the withdrawn D-093 introduced (21-23 ms)'
        $k2 = Join-Path $work 'K2-audio-300ms-late.mp4'; & $ffmpegExe -nostdin -v error -y -i $g -itsoffset 0.3 -i $g -map 0:v -map 1:a -c copy $k2 2>$null
        Add-MfControl 'K2-audio-300ms-late' $k2 'large shift'
        $k3b = Join-Path $work 'K3-late-track-normalised-to-zero.mp4'
        & $ffmpegExe -nostdin -v error -y -i $g -map 0:v -map 0:a:0 -map 0:a:1 -map 0:a:2 -c:v copy -c:a aac -b:a 128k -filter:a:2 'atrim=start=1.5,asetpts=PTS-STARTPTS,apad=whole_dur=4' $k3b 2>$null
        if (Test-Path -LiteralPath $k3b) { Add-MfControl 'K3-late-track-normalised-to-common-start' $k3b 'a late track moved to the common start (synchronisation lost)' }
        $k4 = Join-Path $work 'K4-no-edit-list.mp4'; & $ffmpegExe -nostdin -v error -y -i $g -map 0 -c copy -use_editlist 0 $k4 2>$null
        Add-MfControl 'K4-use_editlist-0-of-the-good-file' $k4 'variant of the withdrawn D-093 (no edit list)'
    }
}
$results | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $OutDir 'summary.json') -Encoding utf8
if ($failed) { exit 1 }
