#requires -Version 7.0
<#
.SYNOPSIS
  Independent reference for the seek scenarios (Task 012): for every .mp4 in -MediaDir the presentation timestamps of the video packets as read by the
  LOCAL LGPL ffprobe (tools/ffmpeg-lgpl, a different demuxer than Media Foundation). Writes next to each file:
    <name>.pts.txt   one PTS per line in microseconds, ascending (presentation order)
    <name>.key.txt   the PTS (microseconds) of the key frames, ascending
  Nothing is decoded and nothing is played; no audio is touched.
#>
[CmdletBinding()]
param([string]$MediaDir = 'perf-results/task012/media-seek', [string]$Probe = '')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
if (-not $Probe) {
    $found = Get-ChildItem -LiteralPath (Join-Path $repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffprobe.exe | Select-Object -First 1
    if (-not $found) { throw 'ffprobe.exe not found under tools/ffmpeg-lgpl' }
    $Probe = $found.FullName
}
foreach ($f in Get-ChildItem -LiteralPath $MediaDir -File | Where-Object { $_.Extension -eq '.mp4' }) {
    $lines = & $Probe -v error -select_streams v:0 -show_entries 'packet=pts_time,flags' -of csv=p=0 $f.FullName
    if ($LASTEXITCODE -ne 0) { throw "ffprobe failed for $($f.Name)" }
    $all = foreach ($ln in $lines) {
        $p = $ln.Split(',')
        if ($p[0] -eq 'N/A' -or -not $p[0]) { continue }
        [pscustomobject]@{ us = [int64][math]::Round([double]::Parse($p[0], [Globalization.CultureInfo]::InvariantCulture) * 1e6); key = $p[1].StartsWith('K') }
    }
    $sorted = @($all | Sort-Object us)
    ($sorted | ForEach-Object { $_.us }) | Set-Content -LiteralPath (Join-Path $MediaDir "$($f.Name).pts.txt") -Encoding ascii
    ($sorted | Where-Object { $_.key } | ForEach-Object { $_.us }) | Set-Content -LiteralPath (Join-Path $MediaDir "$($f.Name).key.txt") -Encoding ascii
    Write-Host ("{0}: {1} packets, {2} key frames, first {3} us, last {4} us" -f $f.Name, $sorted.Count, @($sorted | Where-Object { $_.key }).Count, $sorted[0].us, $sorted[-1].us)
}
