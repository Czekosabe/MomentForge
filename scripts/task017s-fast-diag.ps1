#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-S, OUT-FAST-R / L-108 class in the FAST save (stream copy): saves two ranges of each corpus film with `mf-edittool save`, then counts, independently, the video packets
  and the pictures a decoder produces from the result. In a stream copy every sample keeps the duration it had in the source, so the edit list is expected to be complete; this
  checks it instead of assuming it. One JSON line per film; exit code 1 when any film has fewer decoded pictures than packets.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$OutDir, [string[]]$Films = @(), [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-edittool.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$probe = Join-Path $ffBin 'ffprobe.exe'; $ffm = Join-Path $ffBin 'ffmpeg.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$filmList = @($Films | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
if (-not $filmList.Count) { $filmList = 'film_faststart.mp4', 'film_opengop.mp4', 'film_longgop.mp4', 'film_shortgop.mp4', 'film_offset.mp4', 'film_5tracks.mp4', 'film_mkv.mkv', 'film_vfr.mp4' }
$bad = 0
foreach ($f in $filmList) {
    $src = Join-Path $Root "perf-results/task013/media/$f"
    if (-not (Test-Path -LiteralPath $src)) { continue }
    $d = Join-Path $OutDir ([IO.Path]::GetFileNameWithoutExtension($f)); New-Item -ItemType Directory -Force -Path $d | Out-Null
    $j = (& $exe save --ffmpeg-dir $ffBin --input $src --range 2010-6000 --range 8200-12100 --out-dir $d --accept-inexact 2>$null | Out-String) | ConvertFrom-Json
    $o = @(Get-ChildItem -LiteralPath $d -File | Select-Object -First 1)
    if (-not $o.Count) { Write-Host (@{ film = $f; saved = $false; error = $j.error } | ConvertTo-Json -Compress); continue }
    $pk = (& $probe -v error -select_streams v:0 -count_packets -show_entries stream=nb_read_packets -of csv=p=0 $o[0].FullName | Select-Object -First 1)
    $fr = (& $probe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames -of csv=p=0 $o[0].FullName | Select-Object -First 1)
    $dec = (& $ffm -hide_banner -nostdin -v error -i $o[0].FullName -f null - 2>&1 | Out-String).Trim()
    $pkI = [int]($pk -replace ',', ''); $frI = [int]($fr -replace ',', '')
    $status = if ($pkI -eq $frI -and $dec -eq '') { 'EQUAL' } else { 'DIFFERENT' }
    if ($status -ne 'EQUAL') { $bad++ }
    $line = [ordered]@{ film = $f; saved = $true; ok = $j.ok; packets = $pkI; decoded = $frI; decode_messages = $dec; status = $status }
    ($line | ConvertTo-Json -Compress)
}
if ($bad) { exit 1 }
