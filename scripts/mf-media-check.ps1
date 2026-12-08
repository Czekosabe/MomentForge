#requires -Version 7.0
<#
.SYNOPSIS
  Task 024: independent CONTENT checks of media written by the editor, for the synthetic Task 024 corpus (scripts/make-task024-hevc-media.ps1).
.DESCRIPTION
  Dot-source this file. The check does not trust any timestamp the editor wrote: it decodes the file with the local development ffmpeg (a separate tool
  from the product's LGPL build) and reads
    * the 16-bit frame-number strip (luma, top-left, 16x16 px blocks) of every decoded picture -> the sequence of source frame numbers;
    * the position-coded tone of an audio track (media second t: 300 + 200*k + 25*(floor(t*10) mod 8) Hz) -> the source time of the audio at the file start.
  Nothing here writes outside the temporary files of the function that created them (named mf-mcheck-*).
#>
if (-not ('MfMediaCheck' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.IO;
public static class MfMediaCheck {
    // runs an executable, returns its stdout bytes (stderr discarded); throws on a non-zero exit code
    public static byte[] Run(string exe, string[] args) {
        var psi = new ProcessStartInfo(exe) { RedirectStandardOutput = true, RedirectStandardError = true, UseShellExecute = false, CreateNoWindow = true };
        foreach (var a in args) psi.ArgumentList.Add(a);
        using (var p = Process.Start(psi)) {
            var ms = new MemoryStream();
            var err = p.StandardError.ReadToEndAsync();
            p.StandardOutput.BaseStream.CopyTo(ms);
            p.WaitForExit();
            if (p.ExitCode != 0) throw new Exception("exit " + p.ExitCode + ": " + err.Result);
            return ms.ToArray();
        }
    }
    // frame numbers from 4096-byte strips (256x16 gray): bit k = pixel (16k+8, 8) > 128; -1 when a block is neither dark nor bright (damaged picture)
    public static int[] FrameIds(byte[] raw) {
        int n = raw.Length / 4096; var ids = new int[n];
        for (int f = 0; f < n; f++) {
            int v = 0; bool ok = true;
            for (int k = 0; k < 16; k++) {
                int px = raw[f * 4096 + 8 * 256 + 16 * k + 8];
                if (px > 200) v |= 1 << k; else if (px >= 60) { ok = false; }
            }
            ids[f] = ok ? v : -1;
        }
        return ids;
    }
    // measured frequency of every hop: rising zero crossings with linear interpolation inside windows of `win` samples; 0 when the window is too quiet or has < 3 crossings
    public static double[] Freqs(float[] s, int rate, int win, int hop) {
        int n = s.Length >= win ? (s.Length - win) / hop + 1 : 0; var r = new double[n];
        for (int w = 0; w < n; w++) {
            int a = w * hop; double first = -1, last = -1; int c = 0; double peak = 0;
            for (int i = a; i < a + win - 1; i++) {
                double x = Math.Abs(s[i]); if (x > peak) peak = x;
                if (s[i] <= 0 && s[i + 1] > 0) { double t = i + (-s[i]) / (s[i + 1] - s[i]); if (c == 0) first = t; last = t; c++; }
            }
            r[w] = (peak > 0.02 && c >= 3) ? (c - 1) * rate / (last - first) : 0;
        }
        return r;
    }
    // times (s, window centres) at which the measured frequency crosses the midpoint between the plateau before and the plateau after a jump of >= 20 Hz,
    // and the plateau frequency after it: [t0, f0, t1, f1, ...]. Windows are `winSec` long and start every `hopSec`.
    public static double[] Transitions(double[] f, double hopSec, double winSec) {
        var res = new System.Collections.Generic.List<double>();
        for (int i = 6; i + 8 < f.Length; i++) {
            double fp = f[i - 6], fn = f[i + 7];
            if (fp <= 0 || fn <= 0 || Math.Abs(fn - fp) < 20) continue;
            double mid = (fp + fn) / 2;
            if (f[i] == f[i + 1] || (f[i] - mid) * (f[i + 1] - mid) > 0) continue;
            double frac = (mid - f[i]) / (f[i + 1] - f[i]);
            res.Add((i + frac) * hopSec + winSec / 2); res.Add(fn);
            i += 8;
        }
        return res.ToArray();
    }
    public static float[] Floats(byte[] raw) { var f = new float[raw.Length / 4]; Buffer.BlockCopy(raw, 0, f, 0, f.Length * 4); return f; }
}
'@
}

function Get-MfDevTool([string]$Name) { (Get-Command $Name -ErrorAction Stop).Source }

function Get-MfFrameIds {
    # frame numbers of the decoded pictures of the first video stream, presentation order, no frame dropped or duplicated by the tool (passthrough)
    param([Parameter(Mandatory)][string]$File)
    $raw = [MfMediaCheck]::Run((Get-MfDevTool ffmpeg), @('-v', 'error', '-i', $File, '-map', '0:v:0', '-fps_mode', 'passthrough', '-vf', 'crop=256:16:0:0,format=gray', '-f', 'rawvideo', '-'))
    , [MfMediaCheck]::FrameIds($raw)
}

function Get-MfFramePts {
    # presentation times (s) of the pictures of the first video stream as the demuxer reports them (presentation order)
    param([Parameter(Mandatory)][string]$File)
    $o = & (Get-MfDevTool ffprobe) -v error -select_streams v:0 -show_entries frame=pts_time -of csv=p=0 $File
    if ($LASTEXITCODE -ne 0) { throw "ffprobe failed for $File" }
    , @($o | Where-Object { $_ -match '^-?[0-9.]+' } | ForEach-Object { [double]::Parse(($_ -split ',')[0], [Globalization.CultureInfo]::InvariantCulture) } | Sort-Object)
}

function Get-MfToneOffset {
    # Estimates the SOURCE time (s) of the first audio sample of an audio stream (a = ordinal of the audio stream in the file, k = the source track number
    # whose tone it carries). Search window +-SearchSec around ExpectedSec; the answer is the offset with the smallest mean frequency error; Residual is that error (Hz).
    param([Parameter(Mandatory)][string]$File, [int]$Audio = 0, [int]$K = 0, [double]$ExpectedSec = 0, [double]$SearchSec = 0.35)
    $raw = [MfMediaCheck]::Run((Get-MfDevTool ffmpeg), @('-v', 'error', '-i', $File, '-map', "0:a:$Audio", '-ac', '1', '-ar', '48000', '-f', 'f32le', '-'))
    $s = [MfMediaCheck]::Floats($raw)
    $win = 2400; $hop = 2400                                  # 50 ms windows, non-overlapping
    $fr = [MfMediaCheck]::Freqs($s, 48000, $win, $hop)
    # (1) the moments at which the tone changes (every 100 ms of source time) give the offset directly, to a few ms: a = 0.1*m - tau, where the new tone
    #     frequency says m modulo 8 and the expected start picks the right multiple of 0.8 s
    $fine = [MfMediaCheck]::Freqs($s, 48000, 960, 240)
    $tr = [MfMediaCheck]::Transitions($fine, 240 / 48000.0, 960 / 48000.0)
    $est = New-Object System.Collections.Generic.List[double]
    for ($j = 0; $j + 1 -lt $tr.Length; $j += 2) {
        $idx = [math]::Round(($tr[$j + 1] - 300 - 200 * $K) / 25.0)
        if ($idx -lt 0 -or $idx -gt 7 -or [math]::Abs($tr[$j + 1] - (300 + 200 * $K + 25 * $idx)) -gt 8) { continue }
        $m = $idx + 8 * [math]::Round((($ExpectedSec + $tr[$j]) * 10 - $idx) / 8.0)
        $est.Add(0.1 * $m - $tr[$j])
    }
    if ($est.Count -ge 3) {
        $sorted = $est | Sort-Object
        $a = $sorted[[int][math]::Floor($sorted.Count / 2)]
        $spread = $sorted[$sorted.Count - 1] - $sorted[0]
        # residual: how far the plateau frequencies are from the code at this offset (windows inside one tone interval only)
        $err = 0.0; $cnt = 0
        for ($w = 0; $w -lt $fr.Length; $w++) {
            if ($fr[$w] -le 0) { continue }
            $t0 = $a + ($w * $hop) / 48000.0; $t1 = $t0 + $win / 48000.0
            if ([math]::Floor(($t0 + 0.004) * 10) -ne [math]::Floor(($t1 - 0.004) * 10)) { continue }
            $tc = $a + ($w * $hop + $win / 2) / 48000.0
            $err += [math]::Abs($fr[$w] - (300 + 200 * $K + 25 * ([math]::Floor($tc * 10) % 8))); $cnt++
        }
        return [pscustomobject]@{ SourceStartSec = [math]::Round($a, 3); Residual = [math]::Round($(if ($cnt) { $err / $cnt } else { 999 }), 2); Windows = $cnt; Seconds = [math]::Round($s.Length / 48000.0, 3); Transitions = $est.Count; SpreadSec = [math]::Round($spread, 3) }
    }
    $best = $null
    for ($d = -$SearchSec; $d -le $SearchSec + 1e-9; $d += 0.005) {
        $a = $ExpectedSec + $d; $err = 0.0; $cnt = 0
        for ($w = 0; $w -lt $fr.Length; $w++) {
            if ($fr[$w] -le 0) { continue }
            # a window that straddles a tone change (every 100 ms of source time) measures a mixture: it carries no information about the offset
            $t0 = $a + ($w * $hop) / 48000.0; $t1 = $t0 + $win / 48000.0
            if ([math]::Floor(($t0 + 0.002) * 10) -ne [math]::Floor(($t1 - 0.002) * 10)) { continue }
            $t = $a + ($w * $hop + $win / 2) / 48000.0
            $f = 300 + 200 * $K + 25 * ([math]::Floor($t * 10) % 8)
            $err += [math]::Abs($fr[$w] - $f); $cnt++
        }
        if ($cnt -gt 0) { $m = $err / $cnt; if ($null -eq $best -or $m -lt $best.Residual) { $best = [pscustomobject]@{ SourceStartSec = [math]::Round($a, 3); Residual = [math]::Round($m, 2); Windows = $cnt; Seconds = [math]::Round($s.Length / 48000.0, 3) } } }
    }
    $best
}

function Get-MfAudioStreamCount { param([string]$File) @(& (Get-MfDevTool ffprobe) -v error -select_streams a -show_entries stream=index -of csv=p=0 $File).Count }

function Test-MfOutputContent {
    <# Content verdict of one output file against its source.
       -SrcFps: frame rate of the source (frame number N is shown at N/SrcFps s).  -First/-Last: the source frame numbers the output must contain exactly (inclusive), or
       -Tolerance frames of slack at each end (cover policy etc.).  Returns an object; Pass is true only when every picture is present once, in order, undamaged. #>
    param([Parameter(Mandatory)][string]$File, [Parameter(Mandatory)][double]$SrcFps, [int]$First = -1, [int]$Last = -1, [int]$SlackFrames = 0, [int[]]$AudioK = @(), [double[]]$AudioDelaySec = @(), [double]$SyncLimitSec = 0.06)
    $ids = Get-MfFrameIds -File $File
    $damaged = @($ids | Where-Object { $_ -lt 0 }).Count
    $problems = New-Object System.Collections.Generic.List[string]
    if ($ids.Count -eq 0) { $problems.Add('no picture decoded') }
    if ($damaged) { $problems.Add("$damaged damaged pictures") }
    $seqOk = $true
    for ($i = 1; $i -lt $ids.Count; $i++) { if ($ids[$i] -ne $ids[$i - 1] + 1) { $seqOk = $false; $problems.Add("sequence break at output picture ${i}: $($ids[$i - 1]) -> $($ids[$i])"); break } }
    $firstId = if ($ids.Count) { $ids[0] } else { -1 }; $lastId = if ($ids.Count) { $ids[$ids.Count - 1] } else { -1 }
    if ($First -ge 0 -and ($firstId -lt $First - $SlackFrames -or $firstId -gt $First + $SlackFrames)) { $problems.Add("first picture is source frame $firstId, wanted $First (+-$SlackFrames)") }
    if ($Last -ge 0 -and ($lastId -lt $Last - $SlackFrames -or $lastId -gt $Last + $SlackFrames)) { $problems.Add("last picture is source frame $lastId, wanted $Last (+-$SlackFrames)") }
    # picture times: output frame i must be shown at pts0 + (id_i - id_0)/fps (1 ms slack: Matroska rounds to ms)
    $pts = Get-MfFramePts -File $File
    $timeOk = $true
    if ($pts.Count -eq $ids.Count -and $ids.Count -gt 1 -and $seqOk) {
        for ($i = 0; $i -lt $pts.Count; $i++) { $exp = $pts[0] + ($ids[$i] - $ids[0]) / $SrcFps; if ([math]::Abs($pts[$i] - $exp) -gt 0.0011) { $timeOk = $false; $problems.Add("picture $i is shown at $($pts[$i]) s, expected $exp s"); break } }
    } elseif ($pts.Count -ne $ids.Count) { $timeOk = $false; $problems.Add("demuxer reports $($pts.Count) pictures, decoder delivered $($ids.Count)") }
    $audio = @()
    for ($a = 0; $a -lt $AudioK.Count; $a++) {
        # the audio sample at output time 0 must carry the source time  videoStartSource + (audioStart - videoStart): here the output's first video picture shows source
        # time id_0/fps, and the output's audio starts audioDelay seconds after its first picture (0 for a clean start).
        $expected = if ($firstId -ge 0) { $firstId / $SrcFps } else { 0 }
        $tone = Get-MfToneOffset -File $File -Audio $a -K $AudioK[$a] -ExpectedSec $expected
        $delay = if ($a -lt $AudioDelaySec.Count) { $AudioDelaySec[$a] } else { 0 }
        $syncErr = if ($tone) { [math]::Abs($tone.SourceStartSec - ($expected + 0)) } else { [double]::NaN }
        $audio += [pscustomobject]@{ track = $a; k = $AudioK[$a]; sourceStartSec = $tone.SourceStartSec; wantSec = [math]::Round($expected, 3); residualHz = $tone.Residual; syncErrorSec = [math]::Round($syncErr, 3); seconds = $tone.Seconds }
        if (-not $tone -or $tone.Residual -gt 6) { $problems.Add("audio $a ($($AudioK[$a])): tone does not match the position code (residual $($tone.Residual) Hz)") }
        elseif ($syncErr -gt $SyncLimitSec) { $problems.Add("audio ${a}: starts at source $($tone.SourceStartSec) s, the picture at $([math]::Round($expected,3)) s (difference $([math]::Round($syncErr,3)) s > $SyncLimitSec)") }
    }
    [pscustomobject]@{ file = (Split-Path -Leaf $File); pictures = $ids.Count; firstSourceFrame = $firstId; lastSourceFrame = $lastId; sequenceOk = $seqOk; timesOk = $timeOk; damaged = $damaged; audio = $audio; problems = @($problems); Pass = ($problems.Count -eq 0) }
}
