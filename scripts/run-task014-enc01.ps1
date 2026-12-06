<#
.SYNOPSIS
  ENC-01 (Task 014): are the candidate encoders really usable on THIS machine, and is the hardware engine really used?
  Candidates (at most two, from the verified local LGPL FFmpeg build): h264_nvenc and h264_mf, both with the FFmpeg `aac` encoder for audio.
  Criteria written BEFORE the first run:
    - the encode ends with exit 0 and an output file with the expected video codec (h264), resolution and pixel format of the source, the same number
      of audio tracks (aac) and a VIDEO STREAM duration within 2 frames of the requested one (the container duration also contains the audio start offsets of the corpus);
    - a full decode of the output (-f null) reports no error;
    - hardware use is claimed ONLY if the `Video Encode` engine of the encoding process shows utilization > 0 in at least 3 samples (PDH counter
      \GPU Engine(pid_<pid>*engtype_VideoEncode)\Utilization Percentage); otherwise the encoder is reported as "hardware use NOT demonstrated";
    - quality versus the matching source segment: PSNR (average) and SSIM (All) of the video, reported, no threshold (lossy re-encoding).
  Everything in a task-created temp folder; nothing but own processes is started; the source is the synthetic corpus.
#>
param(
    [string]$Source = 'perf-results/task013/media/film5min.mp4',
    [double]$Seconds = 120,
    [string]$Out = 'perf-results/task014/enc01.json',
    [string]$Root = ''
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$bin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$ff = Join-Path $bin 'ffmpeg.exe'; $fp = Join-Path $bin 'ffprobe.exe'
$src = Join-Path $Root $Source
$work = Join-Path ([IO.Path]::GetTempPath()) ("mf-t014-enc01-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$res = [ordered]@{ started = (Get-Date).ToString('o'); source = $Source; seconds = $Seconds; candidates = @() }
function Get-MfProbe([string]$File) { & $fp -v error -show_streams -show_format -of json $File | ConvertFrom-Json }
try {
    $sp = Get-MfProbe $src
    $sv = $sp.streams | Where-Object codec_type -eq 'video' | Select-Object -First 1
    $sa = @($sp.streams | Where-Object codec_type -eq 'audio')
    $res.source_video = "$($sv.codec_name) $($sv.width)x$($sv.height) $($sv.r_frame_rate) $($sv.pix_fmt) $($sv.bit_rate) bit/s; audio tracks $($sa.Count)"
    $cands = @(
        @{ name = 'h264_nvenc'; args = @('-c:v', 'h264_nvenc', '-preset', 'p5', '-tune', 'hq', '-rc', 'vbr', '-cq', '21', '-b:v', '0', '-maxrate', '40M', '-bufsize', '80M', '-pix_fmt', 'yuv420p'); rc = 'VBR, constant quality (cq 21), no target bitrate, maxrate 40 Mbit/s' },
        @{ name = 'h264_mf'; args = @('-c:v', 'h264_mf', '-hw_encoding', '1', '-rate_control', 'quality', '-quality', '75', '-pix_fmt', 'nv12'); rc = 'Media Foundation quality mode (quality 75), hardware forced' }
    )
    foreach ($c in $cands) {
        $o = Join-Path $work "$($c.name).mp4"
        $maps = @('-map', '0:v:0') + @(0..($sa.Count - 1) | ForEach-Object { '-map'; "0:a:$_" })
        $a = @('-hide_banner', '-nostdin', '-v', 'error', '-protocol_whitelist', 'file', '-t', "$Seconds", '-i', "file:$src") + $maps + $c.args + @('-c:a', 'aac', '-b:a', '160k', '-f', 'mp4', '-n', $o)
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $ff -ArgumentList $a -PassThru -WindowStyle Hidden -RedirectStandardError (Join-Path $work "$($c.name).err")
        $samples = @()
        while (-not $p.HasExited) {
            try { $s = Get-Counter -Counter "\GPU Engine(pid_$($p.Id)*engtype_VideoEncode)\Utilization Percentage" -ErrorAction Stop; $samples += ($s.CounterSamples | Measure-Object CookedValue -Sum).Sum } catch { $samples += $null }
            Start-Sleep -Milliseconds 200
        }
        $p.WaitForExit(); $sw.Stop()
        $r = [ordered]@{ encoder = $c.name; rate_control = $c.rc; exit_code = $p.ExitCode; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); realtime_factor = [math]::Round($Seconds / [math]::Max(0.001, $sw.Elapsed.TotalSeconds), 2) }
        $err = if (Test-Path -LiteralPath (Join-Path $work "$($c.name).err")) { (Get-Content -LiteralPath (Join-Path $work "$($c.name).err") -Raw) } else { '' }
        $r.stderr_first_line = ($err -split "`n" | Select-Object -First 1)
        if ($p.ExitCode -eq 0 -and (Test-Path -LiteralPath $o)) {
            $pr = Get-MfProbe $o
            $v = $pr.streams | Where-Object codec_type -eq 'video' | Select-Object -First 1
            $au = @($pr.streams | Where-Object codec_type -eq 'audio')
            $r.size_mib = [math]::Round((Get-Item -LiteralPath $o).Length / 1MB, 2)
            $r.video = "$($v.codec_name) $($v.profile) $($v.width)x$($v.height) $($v.r_frame_rate) $($v.pix_fmt) $([math]::Round([double]$v.bit_rate/1e6,2)) Mbit/s"
            $r.audio = "$($au.Count) track(s): " + (($au | ForEach-Object { "$($_.codec_name) $($_.sample_rate) Hz $($_.channels) ch" }) -join '; ')
            $r.duration_s = [math]::Round([double]$pr.format.duration, 3); $r.video_duration_s = [math]::Round([double]$v.duration, 3)
            $dec = (& $ff -hide_banner -nostdin -v error -i $o -f null - 2>&1 | Out-String).Trim()
            $r.decode_errors = if ($dec) { $dec.Substring(0, [math]::Min(200, $dec.Length)) } else { 'none' }
            $q = (& $ff -hide_banner -nostdin -t $Seconds -i "file:$src" -i $o -lavfi "[0:v]setpts=PTS-STARTPTS[a];[1:v]setpts=PTS-STARTPTS[b];[a]split[a1][a2];[b]split[b1][b2];[a1][b1]psnr;[a2][b2]ssim" -f null - 2>&1 | Out-String)
            $r.psnr_avg = ([regex]::Match($q, 'PSNR.*average:([0-9.inf]+)')).Groups[1].Value
            $r.ssim_all = ([regex]::Match($q, 'SSIM.*All:([0-9.]+)')).Groups[1].Value
            $r.format_ok = ($v.codec_name -eq 'h264' -and $v.width -eq $sv.width -and $v.height -eq $sv.height -and $au.Count -eq $sa.Count -and ($au | Where-Object codec_name -ne 'aac').Count -eq 0 -and [math]::Abs([double]$v.duration - $Seconds) -lt 0.07)
        }
        $nz = @($samples | Where-Object { $_ -gt 0 }).Count
        $r.engine_samples = $samples.Count; $r.engine_nonzero_samples = $nz
        $r.engine_max_percent = if ($samples.Count) { [math]::Round((($samples | Where-Object { $null -ne $_ } | Measure-Object -Maximum).Maximum), 1) } else { 0 }
        $r.hardware_demonstrated = ($nz -ge 3)
        $r.verdict = if ($r.exit_code -eq 0 -and $r.format_ok -and $r.decode_errors -eq 'none') { if ($r.hardware_demonstrated) { 'USABLE, hardware engine used' } else { 'USABLE, hardware use NOT demonstrated' } } else { 'NOT USABLE' }
        $res.candidates += $r
        Write-Host ("{0}: {1}; {2}s ({3}x realtime); {4} MiB; PSNR {5} SSIM {6}; engine samples >0: {7}/{8} (max {9}%)" -f $c.name, $r.verdict, $r.seconds, $r.realtime_factor, $r.size_mib, $r.psnr_avg, $r.ssim_all, $nz, $samples.Count, $r.engine_max_percent)
    }
}
finally {
    $full = (Resolve-Path -LiteralPath $work).Path
    if ($full.StartsWith([IO.Path]::GetTempPath().TrimEnd('\')) -and (Split-Path -Leaf $full) -like 'mf-t014-enc01-*') { Remove-Item -LiteralPath $full -Recurse -Force }
}
$res.finished = (Get-Date).ToString('o')
$outFull = Join-Path $Root $Out
New-Item -ItemType Directory -Path (Split-Path -Parent $outFull) -Force | Out-Null
($res | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath $outFull -Encoding utf8
Write-Host "result: $Out"
