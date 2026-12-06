#requires -Version 7.0
<#
.SYNOPSIS
  SYNTHETIC media with identifiable pictures and audio for the Task 017-R regression (L-105, EXP-L105-04). Nothing from a game, from GG or a private recording.
    l105_ids_cfr.mp4  10 s, 1280x720, 30 fps CFR, GOP 30: every picture is a flat colour that CODES ITS NUMBER N (0..299):
                      luma = 16 + (N mod 40) * 5, Cb = 16 + (floor(N / 40) mod 8) * 28, Cr = 128 (decodable after lossy encoding, steps are far above the noise).
                      THREE AAC tracks (330/550/770 Hz), each a 100 ms beep at every whole second (silence between), so that the time of every beep is known.
    l105_ids_vfr.mp4  the same pictures, but every picture with N mod 7 == 3 is REMOVED and the timestamps of the others are kept (variable frame rate, gaps of 2/30 s);
                      ids_vfr.txt lists the numbers N that remain, in presentation order.
  Uses the local ffmpeg ONLY as a development tool (a GPL build, not a product component). Never overwrites.
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task017/l105/source')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) { throw 'ffmpeg (development tool) not found on PATH' }
$cfr = Join-Path $OutDir 'l105_ids_cfr.mp4'; $vfr = Join-Path $OutDir 'l105_ids_vfr.mp4'
if ((Test-Path -LiteralPath $cfr) -or (Test-Path -LiteralPath $vfr)) { throw 'the media exist: not overwritten' }
$video = "color=c=gray:s=1280x720:r=30:d=10,format=yuv420p,geq=lum='16+mod(N\,40)*5':cb='16+mod(floor(N/40)\,8)*28':cr=128"
$tones = 330, 550, 770
$in = @('-f', 'lavfi', '-i', $video)
$maps = @('-map', '0:v'); $meta = @(); $i = 0
foreach ($hz in $tones) {
    $in += @('-f', 'lavfi', '-i', "aevalsrc='sin(2*PI*$hz*t)*0.5*lt(mod(t\,1)\,0.1)|sin(2*PI*$hz*t)*0.5*lt(mod(t\,1)\,0.1)':s=48000:d=10")
    $maps += @('-map', "$($i + 1):a"); $meta += @("-metadata:s:a:$i", "title=beep$hz"); $i++
}
$enc = @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '18', '-g', '30', '-keyint_min', '30', '-sc_threshold', '0', '-bf', '2', '-pix_fmt', 'yuv420p')
& ffmpeg -hide_banner -loglevel error -y @in @maps -t 10 -c:a aac -b:a 96k @enc @meta $cfr
if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (cfr) exit $LASTEXITCODE" }
# the variable-rate version: drop the pictures N mod 7 == 3, keep the others' timestamps
& ffmpeg -hide_banner -loglevel error -y -i $cfr -map 0:v -map 0:a -vf "select='not(eq(mod(n\,7)\,3))'" -fps_mode vfr -c:v libx264 -preset veryfast -crf 18 -g 30 -keyint_min 30 -sc_threshold 0 -bf 2 -pix_fmt yuv420p -c:a copy $vfr
if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (vfr) exit $LASTEXITCODE" }
(0..299 | Where-Object { $_ % 7 -ne 3 }) -join "`n" | Set-Content -LiteralPath (Join-Path $OutDir 'ids_vfr.txt') -Encoding ascii
Get-ChildItem -LiteralPath $OutDir -File | ForEach-Object { [pscustomobject]@{ name = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash } } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
Get-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json')
