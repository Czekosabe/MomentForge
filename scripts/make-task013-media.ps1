#requires -Version 7.0
<#
.SYNOPSIS
  Deterministic SYNTHETIC media for the editor scenarios (Task 013, Phase 04-A). No private recordings, nothing from a game or from GG.
  Every picture carries a 16-bit frame-number strip (16x16 px blocks, top-left, LSB at x=0) with the INDEX of the frame in presentation order, so the
  frame a cut really starts with can be read from the picture without trusting any timestamp. Audio tracks are sine tones of different pitch (one per
  track) and may start later than the video (explicit offsets).
  Files (written to -OutDir, default perf-results/task013/media):
    film5min.mp4        300 s, 1280x720, 30 fps CFR, GOP 30, 2 B-frames, moov at the END (like the GG recorder), 3 AAC tracks starting at 0/500/1500 ms,
                        stream titles/languages, container tag STEELSERIES_META_TEST (must NOT be copied)
    film_faststart.mp4  30 s, moov at the START, 2 AAC tracks
    film_vfr.mp4        30 s, VFR: 30 fps for 150 frames, a 700 ms stall, then 24 fps (time base 1/90000), 2 tracks
    film_shortgop.mp4   30 s, GOP 5, 1 B-frame
    film_longgop.mp4    30 s, 60 fps, GOP 240, 3 B-frames
    film_opengop.mp4    30 s, OPEN GOP, 4 B-frames (a fast cut must be refused)
    film_offset.mp4     30 s, video starts 400 ms after the container start, audio tracks at 0/1500 ms
    film_mkv.mkv        30 s, Matroska, 3 AAC tracks at 0/500/1500 ms
    film_5tracks.mp4    10 s, FIVE audio tracks (no artificial limit)
    film_hevc.mp4       30 s, HEVC 8-bit (hvc1), 2 tracks         (-Hevc)
    film_hevc10.mkv     10 s, HEVC 10-bit (Main10), 1 track        (-Hevc)
  Uses the local ffmpeg ONLY as a development tool (a GPL build; not a product component). Writes <OutDir>/media-manifest.json with SHA-256 of every file.
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task013/media', [switch]$Hevc, [int]$FilmSeconds = 300)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) { throw 'ffmpeg (development tool) not found on PATH' }
$hide = @('-hide_banner', '-loglevel', 'error', '-y')

# $Tracks: array of @{ hz; offset (ms); title; lang }
function New-Mf13File {
    param([string]$Name, [int]$Fps, [int]$Seconds, $Tracks, [string[]]$Enc, [string]$Post = '', [string[]]$Extra = @(), [string]$PixFmt = 'yuv420p')
    $in = @('-f', 'lavfi', '-i', "testsrc2=size=1280x720:rate=${Fps},format=yuv420p",
        '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=${Fps},format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p")
    $maps = @('-map', '[v0]')
    $meta = @()
    $i = 0
    foreach ($t in $Tracks) {
        if ($t.offset -gt 0) { $in += @('-itsoffset', ('{0:0.###}' -f ($t.offset / 1000.0))) }
        $in += @('-f', 'lavfi', '-i', "sine=frequency=$($t.hz):sample_rate=48000:duration=$Seconds,aformat=channel_layouts=stereo")
        $maps += @('-map', "$($i + 2):a")
        if ($t.title) { $meta += @("-metadata:s:a:$i", "title=$($t.title)") }
        if ($t.lang) { $meta += @("-metadata:s:a:$i", "language=$($t.lang)") }
        $i++
    }
    $chain = if ($Post) { "[0][1]overlay=0:0,$Post[v0]" } else { '[0][1]overlay=0:0[v0]' }
    $a = $hide + $in + @('-filter_complex', $chain) + $maps + @('-t', $Seconds, '-c:a', 'aac', '-b:a', '64k', '-pix_fmt', $PixFmt) + $Enc + $meta + $Extra + @((Join-Path $OutDir $Name))
    & ffmpeg @a
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE) for $Name" }
}

$x264 = { param($g, $b) @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '24', '-g', $g, '-keyint_min', $g, '-sc_threshold', '0', '-bf', $b) }
$t3 = @(@{ hz = 440; offset = 0; title = 'Game'; lang = 'eng' }, @{ hz = 880; offset = 500; title = 'Voice'; lang = 'pol' }, @{ hz = 1320; offset = 1500; title = 'Music'; lang = '' })
$t2 = @(@{ hz = 440; offset = 0; title = 'Game'; lang = 'eng' }, @{ hz = 880; offset = 0; title = 'Voice'; lang = 'pol' })

New-Mf13File 'film5min.mp4' 30 $FilmSeconds $t3 (& $x264 30 2) '' @('-metadata', 'STEELSERIES_META_TEST=synthetic-not-to-be-copied', '-metadata', 'title=Synthetic film')
New-Mf13File 'film_faststart.mp4' 30 30 $t2 (& $x264 30 2) '' @('-movflags', '+faststart')
New-Mf13File 'film_vfr.mp4' 30 30 $t2 (& $x264 30 2) "settb=1/90000,setpts='if(lt(N,150),N*3000,150*3000+63000+(N-150)*3750)'" @('-fps_mode', 'passthrough', '-enc_time_base', '1:90000', '-video_track_timescale', '90000')
New-Mf13File 'film_shortgop.mp4' 30 30 $t2 (& $x264 5 1)
New-Mf13File 'film_longgop.mp4' 60 30 $t2 (& $x264 240 3)
New-Mf13File 'film_opengop.mp4' 30 30 $t2 @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '24', '-x264-params', 'open-gop=1:keyint=60:min-keyint=60:bframes=4:scenecut=0')
New-Mf13File 'film_offset.mp4' 30 30 @(@{ hz = 440; offset = 0; title = 'Game'; lang = 'eng' }, @{ hz = 880; offset = 1500; title = 'Voice'; lang = 'pol' }) (& $x264 30 2) 'setpts=PTS+0.4/TB' @('-fps_mode', 'passthrough')
New-Mf13File 'film_mkv.mkv' 30 30 $t3 (& $x264 30 2)
New-Mf13File 'film_5tracks.mp4' 30 10 @(@{ hz = 300; offset = 0 }, @{ hz = 400; offset = 0 }, @{ hz = 500; offset = 0 }, @{ hz = 600; offset = 0 }, @{ hz = 700; offset = 0 }) (& $x264 30 2)
if ($Hevc) {
    $x265 = @('-c:v', 'libx265', '-preset', 'ultrafast', '-crf', '24', '-tag:v', 'hvc1', '-x265-params', 'keyint=30:min-keyint=30:scenecut=0:bframes=2:open-gop=0:log-level=error')
    New-Mf13File 'film_hevc.mp4' 30 30 $t2 $x265
    $x265_10 = @('-c:v', 'libx265', '-preset', 'ultrafast', '-crf', '24', '-x265-params', 'keyint=30:min-keyint=30:scenecut=0:bframes=2:open-gop=0:log-level=error')
    New-Mf13File 'film_hevc10.mkv' 30 10 @($t2[0]) $x265_10 '' @() 'yuv420p10le'
}

$rows = foreach ($f in Get-ChildItem -LiteralPath $OutDir -File | Where-Object { $_.Extension -in '.mp4', '.mkv' } | Sort-Object Name) {
    [pscustomobject]@{ path = $f.Name; bytes = $f.Length; sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash }
}
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
$rows | Format-Table -AutoSize | Out-String | Write-Host
