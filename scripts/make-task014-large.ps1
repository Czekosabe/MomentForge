#requires -Version 7.0
<#
.SYNOPSIS
  Task 014, EDIT-25: ONE larger SYNTHETIC source (default 510 s, 1920x1080, 30 fps, ~80 Mbit/s, GOP 30, 2 B-frames, moov at the END, 3 AAC tracks starting at
  0/500/1500 ms, 16-bit frame-number strip like the Task 013 corpus) -> about 5 GB. Written to perf-results/task014/large/film_large.mp4 (ignored by Git).
  Refuses to start when the free space of the target drive would drop below 25 GiB + the expected size. Uses the verified LGPL ffmpeg build (NVENC) as a
  GENERATOR only; nothing private is read.
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task014/large', [int]$Seconds = 510, [int]$Mbit = 80)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$ff = (Get-ChildItem -LiteralPath 'tools/ffmpeg-lgpl' -Recurse -Filter ffmpeg.exe | Select-Object -First 1).FullName
if (-not $ff) { Write-Host 'BLOCKED: tools/ffmpeg-lgpl not found'; exit 2 }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$target = Join-Path (Resolve-Path -LiteralPath $OutDir).Path 'film_large.mp4'
if (Test-Path -LiteralPath $target) { Write-Host "BLOCKED: $target exists (never overwritten)"; exit 2 }
$expected = [int64]$Seconds * $Mbit * 1000000 / 8
$free = (Get-PSDrive -Name ([IO.Path]::GetPathRoot($target).Substring(0, 1))).Free
$need = 25GB + $expected
if ($free -lt $need) { Write-Host ("BLOCKED: free {0:N1} GiB < required {1:N1} GiB" -f ($free / 1GB), ($need / 1GB)); exit 2 }
$tones = @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 500 }, @{ hz = 1320; off = 1500 })
$in = @('-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=30,format=yuv420p',
    '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=30,format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p")
$maps = @('-map', '[v0]'); $i = 0
foreach ($t in $tones) {
    if ($t.off -gt 0) { $in += @('-itsoffset', ('{0:0.###}' -f ($t.off / 1000.0))) }
    $in += @('-f', 'lavfi', '-i', "sine=frequency=$($t.hz):sample_rate=48000:duration=$Seconds,aformat=channel_layouts=stereo")
    $maps += @('-map', "$($i + 2):a"); $i++
}
$a = @('-hide_banner', '-loglevel', 'error', '-y') + $in + @('-filter_complex', '[0][1]overlay=0:0[v0]') + $maps +
    @('-t', $Seconds, '-c:a', 'aac', '-b:a', '64k', '-c:v', 'h264_nvenc', '-preset', 'p1', '-rc', 'cbr', '-b:v', "${Mbit}M", '-maxrate', "${Mbit}M", '-bufsize', "$($Mbit * 2)M",
        '-g', 30, '-bf', 2, '-no-scenecut', 1, '-pix_fmt', 'yuv420p', '-metadata', 'title=Synthetic large film', $target)
$sw = [Diagnostics.Stopwatch]::StartNew()
& $ff @a
if ($LASTEXITCODE -ne 0) { Write-Host "FAIL: ffmpeg exit $LASTEXITCODE"; exit 1 }
$h = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash
$len = (Get-Item -LiteralPath $target).Length
"{0}: {1:N2} GiB, {2:N0} s to make, SHA-256 {3}" -f $target, ($len / 1GB), $sw.Elapsed.TotalSeconds, $h
([pscustomobject]@{ path = 'film_large.mp4'; bytes = $len; sha256 = $h; seconds = $Seconds; mbit = $Mbit }) | ConvertTo-Json | Set-Content -LiteralPath (Join-Path (Split-Path $target) 'large-manifest.json') -Encoding utf8
