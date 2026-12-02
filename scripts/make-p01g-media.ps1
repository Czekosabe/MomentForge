#requires -Version 7.0
<#
.SYNOPSIS
  Deterministic SYNTHETIC test media for P01-G (Task 007): 1080p60 video with the frame number encoded in a 16-bit strip (16x16 px blocks,
  top-left, readable from the decoded luma plane), keyframes every 60 frames (GOP 60), 1/2/4/8 audio tracks where track i is a sine of a
  distinct frequency, MP4 / MKV / WebM variants, HEVC, optional AV1 and 4K, and deliberately broken files. Uses the local ffmpeg ONLY as a
  development tool (it is a GPL build; it is not a product component). No microphone, no real applications, no private clips.
  Writes <OutDir>/media-manifest.json (name, bytes, SHA-256, ffprobe facts).
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task007/media', [int]$MainSeconds = 180, [switch]$Include4K, [switch]$IncludeAv1, [int]$LongSeconds = 0, [switch]$OnlyLong)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$freqs = 300, 500, 700, 900, 1100, 1300, 1500, 1700
function New-MfMediaArgs([int]$seconds, [string]$size, [int]$tracks) {
    # video: gray testsrc2 + id strip overlay; audio: one sine per track
    $a = @('-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', "testsrc2=size=${size}:rate=60,format=yuv420p",
        '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=60,format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p")
    for ($i = 0; $i -lt $tracks; $i++) { $a += @('-f', 'lavfi', '-i', "sine=frequency=$($freqs[$i]):sample_rate=48000,aformat=channel_layouts=stereo") }
    $a
}
function Invoke-MfFfmpeg([string[]]$ffArgs) { & ffmpeg @ffArgs; if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE): $($ffArgs -join ' ')" } }
$mainMp4 = Join-Path $OutDir 'main_h264_8a.mp4'
$vf = '[0][1]overlay=0:0[v]'
if ($LongSeconds -gt 0) {
    Invoke-MfFfmpeg ((New-MfMediaArgs $LongSeconds '1920x1080' 2) + @('-filter_complex', $vf, '-map', '[v]', '-map', '2:a', '-map', '3:a', '-t', $LongSeconds, '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '22', '-g', '60', '-keyint_min', '60', '-sc_threshold', '0', '-bf', '2', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '96k', '-movflags', '+faststart', (Join-Path $OutDir 'long_h264_2a.mp4')))
}
if (-not $OnlyLong) {
$vf = '[0][1]overlay=0:0[v]'
$maps = @('-map', '[v]'); for ($i = 0; $i -lt 8; $i++) { $maps += @('-map', "$($i + 2):a") }
Invoke-MfFfmpeg ((New-MfMediaArgs $MainSeconds '1920x1080' 8) + @('-filter_complex', $vf) + $maps + @('-t', $MainSeconds, '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '20', '-g', '60', '-keyint_min', '60', '-sc_threshold', '0', '-bf', '2', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '96k', '-movflags', '+faststart', $mainMp4))
# subsets by stream copy (1, 2, 4 audio tracks) and the MKV variant
foreach ($n in 1, 2, 4) {
    $m = @('-map', '0:v'); for ($i = 0; $i -lt $n; $i++) { $m += @('-map', "0:a:$i") }
    Invoke-MfFfmpeg (@('-hide_banner', '-loglevel', 'error', '-y', '-i', $mainMp4) + $m + @('-c', 'copy', (Join-Path $OutDir "main_h264_${n}a.mp4")))
}
Invoke-MfFfmpeg @('-hide_banner', '-loglevel', 'error', '-y', '-i', $mainMp4, '-map', '0', '-c', 'copy', (Join-Path $OutDir 'main_h264_8a.mkv'))
# second, shorter file for file-switching (different content)
$vf2 = '[0][1]overlay=0:0[v]'
Invoke-MfFfmpeg ((New-MfMediaArgs 30 '1920x1080' 2) + @('-filter_complex', $vf2, '-map', '[v]', '-map', '2:a', '-map', '3:a', '-t', 30, '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '24', '-g', '60', '-keyint_min', '60', '-sc_threshold', '0', '-bf', '2', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '96k', (Join-Path $OutDir 'second_h264_2a.mp4')))
# HEVC 60 s (2 tracks)
Invoke-MfFfmpeg ((New-MfMediaArgs 60 '1920x1080' 2) + @('-filter_complex', $vf2, '-map', '[v]', '-map', '2:a', '-map', '3:a', '-t', 60, '-c:v', 'libx265', '-preset', 'ultrafast', '-crf', '24', '-x265-params', 'keyint=60:min-keyint=60:scenecut=0:log-level=error', '-pix_fmt', 'yuv420p', '-tag:v', 'hvc1', '-c:a', 'aac', '-b:a', '96k', (Join-Path $OutDir 'hevc_2a.mp4')))
# WebM VP9 + Opus 30 s (2 tracks)
Invoke-MfFfmpeg ((New-MfMediaArgs 30 '1920x1080' 2) + @('-filter_complex', $vf2, '-map', '[v]', '-map', '2:a', '-map', '3:a', '-t', 30, '-c:v', 'libvpx-vp9', '-deadline', 'realtime', '-cpu-used', '8', '-b:v', '8M', '-g', '60', '-pix_fmt', 'yuv420p', '-c:a', 'libopus', '-b:a', '96k', (Join-Path $OutDir 'vp9_opus_2a.webm')))
if ($Include4K) { Invoke-MfFfmpeg ((New-MfMediaArgs 30 '3840x2160' 1) + @('-filter_complex', $vf2, '-map', '[v]', '-map', '2:a', '-t', 30, '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '24', '-g', '60', '-keyint_min', '60', '-sc_threshold', '0', '-bf', '2', '-pix_fmt', 'yuv420p', '-c:a', 'aac', (Join-Path $OutDir 'main_4k60_1a.mp4'))) }
# deliberately broken inputs
$bad = Join-Path $OutDir 'bad'; New-Item -ItemType Directory -Force -Path $bad | Out-Null
$srcBytes = [IO.File]::ReadAllBytes((Join-Path $OutDir 'second_h264_2a.mp4'))
[IO.File]::WriteAllBytes((Join-Path $bad 'truncated_half.mp4'), $srcBytes[0..([int]($srcBytes.Length / 2))])
[IO.File]::WriteAllBytes((Join-Path $bad 'truncated_header.mp4'), $srcBytes[0..2047])
[IO.File]::WriteAllBytes((Join-Path $bad 'empty.mp4'), [byte[]]@())
$rnd = [byte[]]::new(200000); [Random]::new(7).NextBytes($rnd); [IO.File]::WriteAllBytes((Join-Path $bad 'garbage.mp4'), $rnd)
$mid = $srcBytes.Clone(); $r2 = [Random]::new(11); for ($i = 0; $i -lt 400; $i++) { $mid[[int]($srcBytes.Length * 0.4) + $i * 37] = [byte]$r2.Next(256) }
[IO.File]::WriteAllBytes((Join-Path $bad 'corrupt_middle.mp4'), $mid)
}
$vf2 = '[0][1]overlay=0:0[v]'
if ($IncludeAv1) { Invoke-MfFfmpeg ((New-MfMediaArgs 20 '1920x1080' 1) + @('-filter_complex', $vf2, '-map', '[v]', '-map', '2:a', '-t', 20, '-c:v', 'libsvtav1', '-preset', '10', '-g', '60', '-pix_fmt', 'yuv420p', '-c:a', 'aac', (Join-Path $OutDir 'av1_1a.mp4'))) }
# manifest
$rows = foreach ($f in Get-ChildItem -LiteralPath $OutDir -Recurse -File | Where-Object { $_.Extension -in '.mp4', '.mkv', '.webm' }) {
    $probe = if ($f.Length -gt 0) { (& ffprobe -v error -show_entries stream=index,codec_type,codec_name,width,height,r_frame_rate,sample_rate,channels:format=duration,format_name -of json $f.FullName 2>$null | Out-String | ConvertFrom-Json -ErrorAction SilentlyContinue) } else { $null }
    [pscustomobject]@{ path = [IO.Path]::GetRelativePath($OutDir, $f.FullName).Replace('\', '/'); bytes = $f.Length; sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash; ffprobe = $probe }
}
[pscustomobject]@{ generated = (Get-Date -Format 'o'); tool = (& ffmpeg -version | Select-Object -First 1); tones_hz = $freqs; id_strip = '16 bits, 16x16 px blocks, LSB at x=0, luma > 125 = 1'; gop = 60; files = @($rows) } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
Write-Host ("media: {0} files, {1:N1} MiB" -f @($rows).Count, ((@($rows) | Measure-Object bytes -Sum).Sum / 1MB))
exit 0
