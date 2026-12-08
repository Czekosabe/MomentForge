#requires -Version 7.0
<#
.SYNOPSIS
  Deterministic SYNTHETIC HEVC media for Task 024 (HEVC as a source: playback, editing, saving, export). No private recordings. Never overwrites.
.DESCRIPTION
  Every video carries the 16-bit frame-number strip (luma, top-left, 16x16 px blocks, bit k of the display number N in block k) so that the CONTENT of a
  picture, not only its timestamp, identifies it; every audio track k carries position-coded tones (media second t: frequency = 300 + 200*k + 25*(floor(t*10) mod 8) Hz,
  amplitude 0.125), so that the content of the sound identifies its position. Files:
    hv30_closed.mp4     HEVC Main 8-bit 4:2:0, 1920x1080, 30 fps CFR, GOP 30 (IDR), 3 B-frames (pyramid), open-gop=0, 2 AAC tracks, 8 s
    hv30_closed.mkv     the same stream remuxed (-c copy) into Matroska
    hv60_closed.mp4     1920x1080, 60 fps CFR, GOP 60 (IDR), 3 B-frames, 1 AAC track, 6 s
    hv30_opengop.mp4    1920x1080, 30 fps, open-gop=1 (CRA with leading pictures at every GOP start), 3 B-frames, 2 AAC tracks, 8 s  (an UNSAFE cut boundary)
    hv30_offsets.mp4    1920x1080, 30 fps, GOP 30, 3 AAC tracks, track 1 carries 0.5 s, track 2 1.5 s of SILENCE in front (the stream itself starts at 0)
    hv30_cofs.mp4       the same picture, 3 AAC tracks whose STREAMS start late at CONTAINER level (ffmpeg -itsoffset: edit list / start_time 0.5 s and 1.5 s); the tone code equals the container time
    hv30_cofs.mkv       the same with Matroska track start timestamps
    hv30_opengop.mkv    hv30_opengop.mp4 remuxed (-c copy) into Matroska
    hv30_vfr.mp4        variable-frame-rate HEVC (frames dropped from hv30_closed.mp4 with a fixed pseudo random sequence), 1 AAC track
    hv30_h264_ref.mkv   hv30_h264_ref.mp4 remuxed (-c copy) into Matroska (regression source of the Matroska audio-cut fix)
    hv30_hev1.mp4 / hv30_ts1000.mp4 / hv30_ts90k.mp4 / hv30_negts.mkv   hv30_closed.mp4 repackaged: sample entry hev1, video time base 1/1000, 1/90000, Matroska with negative stream timestamps
    hv30_syncflash.mp4  640x360, 30 fps, HEVC, 1 AAC track, 8 s: a full-frame WHITE FLASH (exactly one picture) and a 60 ms 1 kHz BEEP start together at every whole second (manual A/V sync check of the player)
    hv30_main10.mkv     HEVC Main10 (10-bit), 1080p30, 1 AAC track, 4 s   (must be REFUSED by the export and the exact save: not verified)
    hv30_h264_ref.mp4   the SAME picture content as H.264 (regression reference), 2 AAC tracks, 8 s
    bad/                truncated / empty / garbage HEVC files
  Uses the local ffmpeg ONLY as a development tool (a GPL build with libx265; not a product component, never shipped). Writes <OutDir>/media-manifest.json.
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task024/media-hevc')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
function Invoke-MfFfmpeg([string[]]$ffArgs) { & ffmpeg @ffArgs; if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE): $($ffArgs -join ' ')" } }
function Get-MfToneInput([int]$k, [int]$seconds, [int]$delayMs, [bool]$containerOffset = $false) {
    $f = "(300+200*$k+25*mod(floor(t*10),8))"
    $e = "0.125*sin(2*PI*$f*t)"
    $src = "aevalsrc=exprs='${e}|${e}':c=stereo:s=48000:d=$seconds"
    if ($delayMs -gt 0 -and $containerOffset) {
        # the stream starts at delay (container level, -itsoffset): its first sample carries the code of container time delay; NO silence is inserted
        $src = "aevalsrc=exprs='${e}|${e}':c=stereo:s=48000:d=$seconds,atrim=start=$($delayMs / 1000.0),asetpts=PTS-STARTPTS"
    } elseif ($delayMs -gt 0) {
        $src = "aevalsrc=exprs='${e}|${e}':c=stereo:s=48000:d=$seconds,atrim=start=$($delayMs / 1000.0),asetpts=PTS-STARTPTS,adelay=${delayMs}|${delayMs}"
    }
    $src
}
$hide = @('-hide_banner', '-loglevel', 'error', '-y')
function New-MfFile([string]$name, [string]$codec, [int]$w, [int]$h, [int]$fps, [int]$seconds, [int]$gopLen, [int]$bf, [string]$pix, [int[]]$delays, [bool]$openGop = $false, [bool]$containerOffset = $false) {
    $target = Join-Path $OutDir $name
    if (Test-Path -LiteralPath $target) { Write-Host "exists, kept: $name"; return }
    $inputs = @('-f', 'lavfi', '-i', "testsrc2=size=${w}x${h}:rate=${fps},format=yuv420p",
        '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=${fps},format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p")
    $maps = @('-map', '[v]')
    for ($k = 0; $k -lt $delays.Count; $k++) {
        if ($containerOffset -and $delays[$k] -gt 0) { $inputs += @('-itsoffset', ($delays[$k] / 1000.0).ToString([Globalization.CultureInfo]::InvariantCulture)) }
        $inputs += @('-f', 'lavfi', '-i', (Get-MfToneInput $k $seconds $delays[$k] $containerOffset)); $maps += @('-map', "$($k + 2):a")
    }
    $venc = if ($codec -eq 'h264') {
        @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '20', '-pix_fmt', $pix, '-x264-params', "keyint=${gopLen}:min-keyint=${gopLen}:scenecut=0:bframes=${bf}:open-gop=0")
    } else {
        $profile = if ($pix -eq 'yuv420p10le') { 'main10' } else { 'main' }
        $og = if ($openGop) { 1 } else { 0 }
        @('-c:v', 'libx265', '-preset', 'veryfast', '-crf', '22', '-pix_fmt', $pix, '-x265-params', "keyint=${gopLen}:min-keyint=${gopLen}:scenecut=0:bframes=${bf}:b-pyramid=1:open-gop=${og}:profile=${profile}:log-level=error", '-tag:v', 'hvc1')
    }
    $ext = [IO.Path]::GetExtension($name)
    $muxTarget = if ($ext -eq '.mkv') { $target } else { $target }
    Invoke-MfFfmpeg ($hide + $inputs + @('-filter_complex', "[0][1]overlay=0:0,format=${pix}[v]") + $maps + @('-t', $seconds) + $venc + @('-c:a', 'aac', '-b:a', '96k', $muxTarget))
}
New-MfFile 'hv30_closed.mp4' 'hevc' 1920 1080 30 8 30 3 'yuv420p' @(0, 0)
New-MfFile 'hv60_closed.mp4' 'hevc' 1920 1080 60 6 60 3 'yuv420p' @(0)
New-MfFile 'hv30_opengop.mp4' 'hevc' 1920 1080 30 8 30 3 'yuv420p' @(0, 0) $true
New-MfFile 'hv30_offsets.mp4' 'hevc' 1920 1080 30 8 30 2 'yuv420p' @(0, 500, 1500)
New-MfFile 'hv30_cofs.mp4' 'hevc' 1920 1080 30 8 30 2 'yuv420p' @(0, 500, 1500) $false $true
New-MfFile 'hv30_cofs.mkv' 'hevc' 1920 1080 30 8 30 2 'yuv420p' @(0, 500, 1500) $false $true
New-MfFile 'hv30_main10.mkv' 'hevc' 1920 1080 30 4 30 2 'yuv420p10le' @(0)
New-MfFile 'hv30_h264_ref.mp4' 'h264' 1920 1080 30 8 30 3 'yuv420p' @(0, 0)
if (-not (Test-Path -LiteralPath (Join-Path $OutDir 'hv30_closed.mkv'))) {
    Invoke-MfFfmpeg ($hide + @('-i', (Join-Path $OutDir 'hv30_closed.mp4'), '-map', '0', '-c', 'copy', (Join-Path $OutDir 'hv30_closed.mkv')))
}
function Copy-MfRemux([string]$from, [string]$to) {
    $dst = Join-Path $OutDir $to
    if (Test-Path -LiteralPath $dst) { Write-Host "exists, kept: $to"; return }
    Invoke-MfFfmpeg ($hide + @('-i', (Join-Path $OutDir $from), '-map', '0', '-c', 'copy', $dst))
}
Copy-MfRemux 'hv30_opengop.mp4' 'hv30_opengop.mkv'
Copy-MfRemux 'hv30_h264_ref.mp4' 'hv30_h264_ref.mkv'
# edge cases of the container layer (review R-09): same pictures and tones, different packaging. A product that does not support one of them must REFUSE it explicitly.
function New-MfRemux([string]$from, [string]$to, [string[]]$extra) {
    $dst = Join-Path $OutDir $to
    if (Test-Path -LiteralPath $dst) { Write-Host "exists, kept: $to"; return }
    Invoke-MfFfmpeg ($hide + @('-i', (Join-Path $OutDir $from), '-map', '0', '-c', 'copy') + $extra + @($dst))
}
New-MfRemux 'hv30_closed.mp4' 'hv30_hev1.mp4' @('-tag:v', 'hev1')                             # parameter sets in the stream (hev1), not only in hvcC
New-MfRemux 'hv30_closed.mp4' 'hv30_ts1000.mp4' @('-video_track_timescale', '1000')           # video time base 1/1000
New-MfRemux 'hv30_closed.mp4' 'hv30_ts90k.mp4' @('-video_track_timescale', '90000')           # video time base 1/90000
if (-not (Test-Path -LiteralPath (Join-Path $OutDir 'hv30_negts.mkv'))) {                      # Matroska with negative stream timestamps (everything shifted by -0.4 s)
    Invoke-MfFfmpeg ($hide + @('-itsoffset', '-0.4', '-i', (Join-Path $OutDir 'hv30_closed.mp4'), '-map', '0', '-c', 'copy', '-avoid_negative_ts', 'disabled', (Join-Path $OutDir 'hv30_negts.mkv')))
}
if (-not (Test-Path -LiteralPath (Join-Path $OutDir 'hv30_syncflash.mp4'))) {                    # the owner's manual A/V sync check: a white flash and a 1 kHz beep start together every second
    Invoke-MfFfmpeg ($hide + @('-f', 'lavfi', '-i', "color=c=black:s=640x360:r=30:d=8,drawbox=x=0:y=0:w=640:h=360:color=white:t=fill:enable='lt(mod(t,1),0.02)',format=yuv420p",
            '-f', 'lavfi', '-i', "aevalsrc=exprs='if(lt(mod(t,1),0.06),0.6*sin(2*PI*1000*t),0)|if(lt(mod(t,1),0.06),0.6*sin(2*PI*1000*t),0)':c=stereo:s=48000:d=8",
            '-map', '0:v', '-map', '1:a', '-c:v', 'libx265', '-preset', 'veryfast', '-crf', '22', '-pix_fmt', 'yuv420p', '-x265-params', 'keyint=30:min-keyint=30:scenecut=0:bframes=0:open-gop=0:log-level=error',
            '-tag:v', 'hvc1', '-c:a', 'aac', '-b:a', '128k', (Join-Path $OutDir 'hv30_syncflash.mp4')))
}if (-not (Test-Path -LiteralPath (Join-Path $OutDir 'hv30_vfr.mp4'))) {
    # fixed pseudo random frame drops (the seed of random() is fixed by -seed; the result is recorded in media-manifest.json)
    Invoke-MfFfmpeg ($hide + @('-i', (Join-Path $OutDir 'hv30_closed.mp4'), '-map', '0:v:0', '-map', '0:a:0', '-vf', "select='not(mod(n,5))+not(mod(n,3))*gt(random(1),0.5)',setpts=PTS-STARTPTS", '-fps_mode', 'vfr', '-c:v', 'libx265', '-preset', 'veryfast', '-crf', '20', '-x265-params', 'open-gop=0:keyint=30:min-keyint=30:bframes=3:log-level=error', '-pix_fmt', 'yuv420p', '-tag:v', 'hvc1', '-c:a', 'copy', (Join-Path $OutDir 'hv30_vfr.mp4')))
}
$bad = Join-Path $OutDir 'bad'; New-Item -ItemType Directory -Force -Path $bad | Out-Null
$src = [IO.File]::ReadAllBytes((Join-Path $OutDir 'hv30_closed.mp4'))
if (-not (Test-Path -LiteralPath (Join-Path $bad 'hevc_truncated_half.mp4'))) {
    [IO.File]::WriteAllBytes((Join-Path $bad 'hevc_truncated_half.mp4'), $src[0..([int]($src.Length / 2))])
    [IO.File]::WriteAllBytes((Join-Path $bad 'hevc_truncated_header.mp4'), $src[0..2047])
    [IO.File]::WriteAllBytes((Join-Path $bad 'empty.mp4'), [byte[]]@())
    $rnd = [byte[]]::new(200000); [Random]::new(11).NextBytes($rnd); [IO.File]::WriteAllBytes((Join-Path $bad 'garbage.mp4'), $rnd)
    # damaged in the middle: a run of bytes inside the video samples is overwritten (the structure stays valid, the decoding is not)
    $dmg = [byte[]]$src.Clone(); $junk = [byte[]]::new(4096); [Random]::new(5).NextBytes($junk); [Array]::Copy($junk, 0, $dmg, [int]($dmg.Length * 0.6), 4096); [IO.File]::WriteAllBytes((Join-Path $bad 'hevc_damaged_middle.mp4'), $dmg)
}
$rows = foreach ($f in Get-ChildItem -LiteralPath $OutDir -Recurse -File | Where-Object { $_.Name -ne 'media-manifest.json' }) {
    [pscustomobject]@{ path = [IO.Path]::GetRelativePath($OutDir, $f.FullName).Replace('\', '/'); bytes = $f.Length; sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash }
}
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
$rows | Format-Table -AutoSize | Out-String | Write-Host
