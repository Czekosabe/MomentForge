#requires -Version 7.0
<#
.SYNOPSIS
  Additional SYNTHETIC media for the Task 016 regression scenarios (EXP-SIZE-R, EXP-MIX-01, TIME-04, EXP-FMT-01). These files were NOT used while the
  criteria of Task 015 were developed or tuned (the owner's requirement: an independent regression on data the criteria never saw). Nothing from a game,
  from GG or from a private recording.
    reg720_scene.mp4     45 s, 1280x720, 30 fps CFR, GOP 60, 2 B-frames; a moving Mandelbrot zoom (a scene unlike the earlier test patterns) with temporal
                         noise; THREE AAC tracks, distinguishable by their pure tones: 330 Hz (offset 0), 550 Hz (offset 0), 770 Hz (offset 800 ms).
    reg1080p30.mp4       30 s, 1920x1080, 30 fps CFR, GOP 60, 2 B-frames; a test pattern with a different noise and colour treatment than complex1080p60;
                         TWO AAC tracks (260 Hz and 520 Hz, offset 0).
  Uses the local ffmpeg ONLY as a development tool (a GPL build, not a product component). Refuses to run with less than 25 GiB free; never overwrites.
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task016/media')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($repo)).AvailableFreeSpace
if ($free -lt 25GB) { throw "less than 25 GiB free ($([math]::Round($free / 1GB, 1)) GiB): not generating media" }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) { throw 'ffmpeg (development tool) not found on PATH' }
$rows = [System.Collections.Generic.List[object]]::new()

function New-MfT16Film {
    param([string]$Name, [string]$VideoSource, [int]$Fps, [int]$Seconds, [object[]]$Tracks)
    $dest = Join-Path $OutDir $Name
    if (Test-Path -LiteralPath $dest) { throw "$dest exists: not overwritten" }
    $in = @('-f', 'lavfi', '-i', $VideoSource)
    $maps = @('-map', '0:v')
    $meta = @()
    $i = 0
    foreach ($t in $Tracks) {
        if ($t.offset -gt 0) { $in += @('-itsoffset', ('{0:0.###}' -f ($t.offset / 1000.0))) }
        $in += @('-f', 'lavfi', '-i', "sine=frequency=$($t.hz):sample_rate=48000:duration=$Seconds,aformat=channel_layouts=stereo")
        $maps += @('-map', "$($i + 1):a")
        $meta += @("-metadata:s:a:$i", "title=tone$($t.hz)")
        $i++
    }
    $enc = @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '21', '-g', '60', '-keyint_min', '60', '-sc_threshold', '0', '-bf', '2', '-pix_fmt', 'yuv420p')
    $a = @('-hide_banner', '-loglevel', 'error', '-y') + $in + $maps + @('-t', $Seconds, '-c:a', 'aac', '-b:a', '96k') + $enc + $meta + @($dest)
    & ffmpeg @a
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed for $Name (exit $LASTEXITCODE)" }
    $f = Get-Item -LiteralPath $dest
    $rows.Add([pscustomobject]@{ path = $Name; bytes = $f.Length; seconds = $Seconds; mbit_per_s = [math]::Round($f.Length * 8 / $Seconds / 1e6, 2)
            tones = (($Tracks | ForEach-Object { "$($_.hz)@$($_.offset)ms" }) -join ' '); sha256 = (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash })
}

New-MfT16Film 'reg720_scene.mp4' 'mandelbrot=size=1280x720:rate=30:maxiter=400:inner=convergence,format=yuv420p,noise=alls=10:allf=t' 30 45 @(@{ hz = 330; offset = 0 }, @{ hz = 550; offset = 0 }, @{ hz = 770; offset = 800 })
New-MfT16Film 'reg1080p30.mp4' 'testsrc2=size=1920x1080:rate=30,format=yuv420p,hue=h=40:s=1.4,noise=alls=9:allf=t+u' 30 30 @(@{ hz = 260; offset = 0 }, @{ hz = 520; offset = 0 })
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
$rows | Format-Table path, seconds, mbit_per_s, tones | Out-String | Write-Host
