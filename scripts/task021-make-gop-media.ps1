#requires -Version 7.0
<#
.SYNOPSIS
  Task 021 (GOP-NEG-01, SEEK-SAFE-R): controlled SYNTHETIC H.264 material for the safe-access-point tests. Development tool only: uses the GPL ffmpeg found in
  PATH (libx264) exactly as scripts/make-task012-media.ps1 does; the product never uses it. No private recordings are involved.
  Every file: 1280x720, 30 fps, 12 s, H.264 + one AAC sine track, with the 16-bit frame-number strip of Task 012 (so a delivered frame is identified by
  its pixels, not by a timestamp). Written to -OutDir (default perf-results/task021/synth, ignored by Git); an existing file is never overwritten.
    g_idr_closed      keyint 60, closed GOP, 2 B-frames, every key frame an IDR                         (control: must be proven)
    g_intra_refresh   periodic intra refresh, no B-frames: key frames are NON-IDR recovery points, no ctts  (the L-146 case: the old proof accepted it)
    g_open_gop        open GOP, 4 B-frames: key frames with leading pictures
    g_frag            fragmented MP4 (moof) of the closed-GOP file
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task021/synth', [int]$Seconds = 12)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$ff = (Get-Command ffmpeg.exe -ErrorAction Stop).Source
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$hide = @('-hide_banner', '-loglevel', 'error', '-nostdin')
function Invoke-MfFfmpeg([string[]]$a) { & $ff @a; if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE)" } }
function New-MfGopFile([string]$name, [string[]]$x264) {
    $out = Join-Path $OutDir "$name.mp4"
    if (Test-Path -LiteralPath $out) { throw "refusing to overwrite $out" }
    Invoke-MfFfmpeg ($hide + @('-f', 'lavfi', '-i', "testsrc2=size=1280x720:rate=30,format=yuv420p",
        '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=30,format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p",
        '-f', 'lavfi', '-i', "sine=frequency=440:sample_rate=48000:duration=$Seconds,aformat=channel_layouts=stereo",
        '-filter_complex', '[0][1]overlay=0:0[v0]', '-map', '[v0]', '-map', '2:a', '-t', "$Seconds", '-c:a', 'aac', '-b:a', '64k', '-pix_fmt', 'yuv420p',
        '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '24', '-x264-params', ($x264 -join ':'), $out))
}
New-MfGopFile 'g_idr_closed' @('keyint=60', 'min-keyint=60', 'scenecut=0', 'bframes=2', 'open-gop=0')
New-MfGopFile 'g_intra_refresh' @('keyint=60', 'scenecut=0', 'bframes=0', 'intra-refresh=1')
New-MfGopFile 'g_open_gop' @('keyint=60', 'min-keyint=60', 'scenecut=0', 'bframes=4', 'open-gop=1')
$frag = Join-Path $OutDir 'g_frag.mp4'
if (Test-Path -LiteralPath $frag) { throw "refusing to overwrite $frag" }
Invoke-MfFfmpeg ($hide + @('-i', (Join-Path $OutDir 'g_idr_closed.mp4'), '-c', 'copy', '-movflags', '+frag_keyframe+empty_moov+default_base_moof', $frag))
Get-ChildItem -LiteralPath $OutDir -Filter 'g_*.mp4' | ForEach-Object { '{0} {1} bytes' -f $_.Name, $_.Length }
