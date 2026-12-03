#requires -Version 7.0
<#
.SYNOPSIS
  Deterministic SYNTHETIC media for the seek-accuracy scenarios (Task 012, PLY-03R). No private recordings.
  Every file: 1280x720, H.264 + one AAC sine track, 12 s, a 16-bit frame-number strip (16x16 px blocks, top-left, LSB at x=0) that carries the INDEX of
  the frame in presentation order (so the delivered frame can be identified without trusting any timestamp).
  Files:
    sk_cfr30_gop30.mp4      CFR 30 fps, GOP 30, 2 B-frames, index at the END (like the GG recorder)
    sk_cfr30_faststart.mp4  the same with the index at the START
    sk_cfr60_longgop.mp4    CFR 60 fps, GOP 240, 3 B-frames
    sk_short_gop5.mp4       CFR 30 fps, GOP 5, 1 B-frame
    sk_open_gop.mp4         CFR 30 fps, open GOP, 4 B-frames
    sk_vfr.mp4              VFR: PTS = N/30 + 4 ms * (N mod 3), plus a 700 ms stall from frame 150 (time base 1/90000)
    sk_offset.mp4           video starts 400 ms after the clip start (PTS offset)
  -Codec hevc writes the same shapes as HEVC (libx265) into media-seek-hevc (Task 012, HEVC-03).
  Uses the local ffmpeg ONLY as a development tool (a GPL build; not a product component). Writes <OutDir>/media-manifest.json.
#>
[CmdletBinding()]
param([string]$OutDir = '', [int]$Seconds = 12, [ValidateSet('h264', 'hevc')][string]$Codec = 'h264')
$ErrorActionPreference = 'Stop'
if (-not $OutDir) { $OutDir = if ($Codec -eq 'hevc') { 'perf-results/task012/media-seek-hevc' } else { 'perf-results/task012/media-seek' } }
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
function Invoke-MfFfmpeg([string[]]$ffArgs) { & ffmpeg @ffArgs; if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE): $($ffArgs -join ' ')" } }
$hide = @('-hide_banner', '-loglevel', 'error', '-y')

function Get-MfSeekInputs([int]$fps, [int]$seconds) {
    @('-f', 'lavfi', '-i', "testsrc2=size=1280x720:rate=${fps},format=yuv420p",
        '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=${fps},format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p",
        '-f', 'lavfi', '-i', "sine=frequency=440:sample_rate=48000:duration=$seconds,aformat=channel_layouts=stereo")
}

function New-MfSeekFile([string]$name, [int]$fps, [string[]]$enc, [string]$post = '', [string[]]$extra = @()) {
    $chain = '[0][1]overlay=0:0[v0]'
    $map = '[v0]'
    if ($post) { $chain = "[0][1]overlay=0:0,$post[v0]" }
    $a = $hide + (Get-MfSeekInputs $fps $Seconds) + @('-filter_complex', $chain, '-map', $map, '-map', '2:a', '-t', $Seconds,
        '-c:a', 'aac', '-b:a', '64k', '-pix_fmt', 'yuv420p') + (Get-MfVideoEncoder) + $enc + $extra + @((Join-Path $OutDir $name))
    Invoke-MfFfmpeg $a
}

function Get-MfVideoEncoder() {
    if ($Codec -eq 'hevc') { return @('-c:v', 'libx265', '-preset', 'ultrafast', '-crf', '24', '-tag:v', 'hvc1') }
    return @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '24')
}
# closed GOP of `$g` frames with `$b` B-frames, for either codec (x265 takes its GOP settings through -x265-params)
$gop = {
    param($g, $b)
    if ($Codec -eq 'hevc') { return @('-x265-params', "keyint=${g}:min-keyint=${g}:scenecut=0:bframes=${b}:open-gop=0:log-level=error") }
    @('-g', $g, '-keyint_min', $g, '-sc_threshold', '0', '-bf', $b)
}
New-MfSeekFile 'sk_cfr30_gop30.mp4' 30 (& $gop 30 2)
New-MfSeekFile 'sk_cfr30_faststart.mp4' 30 (& $gop 30 2) '' @('-movflags', '+faststart')
New-MfSeekFile 'sk_cfr60_longgop.mp4' 60 (& $gop 240 3)
New-MfSeekFile 'sk_short_gop5.mp4' 30 (& $gop 5 1)
$openGop = if ($Codec -eq 'hevc') { @('-x265-params', 'open-gop=1:keyint=60:min-keyint=60:bframes=4:scenecut=0:log-level=error') } else { @('-x264-params', 'open-gop=1:keyint=60:min-keyint=60:bframes=4:scenecut=0') }
New-MfSeekFile 'sk_open_gop.mp4' 30 $openGop
New-MfSeekFile 'sk_vfr.mp4' 30 (& $gop 30 2) "setpts='(N/30+0.004*mod(N,3)+if(gte(N,150),0.7,0))/TB'" @('-fps_mode', 'passthrough', '-video_track_timescale', '90000')
New-MfSeekFile 'sk_offset.mp4' 30 (& $gop 30 2) "setpts=PTS+0.4/TB" @('-fps_mode', 'passthrough')

$rows = foreach ($f in Get-ChildItem -LiteralPath $OutDir -File | Where-Object { $_.Extension -eq '.mp4' }) {
    [pscustomobject]@{ path = $f.Name; bytes = $f.Length; sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash }
}
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
$rows | Format-Table -AutoSize | Out-String | Write-Host
