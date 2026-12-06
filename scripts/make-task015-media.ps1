#requires -Version 7.0
<#
.SYNOPSIS
  Additional SYNTHETIC media for the export scenarios (Task 015, Phase 05-A). Nothing from a game, from GG or from a private recording.
  The simple scenes (film5min.mp4 720p30 CFR, film_vfr.mp4, film_5tracks.mp4, film_offset.mp4) come from scripts/make-task013-media.ps1 and the large
  source (film_large.mp4, 1080p30, ~80 Mbit/s) from scripts/make-task014-large.ps1; this script adds what they lack:
    complex1080p60.mp4   60 s, 1920x1080, 60 fps CFR, GOP 60, 2 B-frames, a DYNAMIC and detailed scene (test pattern with moving elements + temporal
                         noise, so that it does not compress like a flat animation), the 16-bit frame-number strip, 3 AAC tracks at 0/500/1500 ms.
    complex1080p60_5min.mp4 is NOT created (time budget); a 5-minute film is film5min.mp4.
  The achieved bit rate of the source is written to the manifest (a realistic source is tens of Mbit/s).
  Uses the local ffmpeg ONLY as a development tool (a GPL build; not a product component). Disk guard: refuses to run with less than 25 GiB free.
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task015/media', [int]$Seconds = 60)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($repo)).AvailableFreeSpace
if ($free -lt 25GB) { throw "less than 25 GiB free ($([math]::Round($free / 1GB, 1)) GiB): not generating media" }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) { throw 'ffmpeg (development tool) not found on PATH' }
$name = 'complex1080p60.mp4'
$dest = Join-Path $OutDir $name
if (Test-Path -LiteralPath $dest) { throw "$dest exists: not overwritten" }
$fps = 60
$in = @('-f', 'lavfi', '-i', "testsrc2=size=1920x1080:rate=${fps},format=yuv420p,noise=alls=14:allf=t",
    '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=${fps},format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p")
$tracks = @(@{ hz = 440; offset = 0; title = 'Game'; lang = 'eng' }, @{ hz = 880; offset = 500; title = 'Voice'; lang = 'pol' }, @{ hz = 1320; offset = 1500; title = 'Music'; lang = '' })
$maps = @('-map', '[v0]')
$meta = @()
$i = 0
foreach ($t in $tracks) {
    if ($t.offset -gt 0) { $in += @('-itsoffset', ('{0:0.###}' -f ($t.offset / 1000.0))) }
    $in += @('-f', 'lavfi', '-i', "sine=frequency=$($t.hz):sample_rate=48000:duration=$Seconds,aformat=channel_layouts=stereo")
    $maps += @('-map', "$($i + 2):a")
    if ($t.title) { $meta += @("-metadata:s:a:$i", "title=$($t.title)") }
    if ($t.lang) { $meta += @("-metadata:s:a:$i", "language=$($t.lang)") }
    $i++
}
$enc = @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '20', '-g', '60', '-keyint_min', '60', '-sc_threshold', '0', '-bf', '2')
$a = @('-hide_banner', '-loglevel', 'error', '-y') + $in + @('-filter_complex', '[0][1]overlay=0:0[v0]') + $maps + @('-t', $Seconds, '-c:a', 'aac', '-b:a', '64k', '-pix_fmt', 'yuv420p') + $enc + $meta + @($dest)
& ffmpeg @a
if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE)" }
$f = Get-Item -LiteralPath $dest
$row = [pscustomobject]@{ path = $name; bytes = $f.Length; seconds = $Seconds; mbit_per_s = [math]::Round($f.Length * 8 / $Seconds / 1e6, 2); sha256 = (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash }
@($row) | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
$row | Format-List | Out-String | Write-Host
