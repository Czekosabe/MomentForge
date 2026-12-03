#requires -Version 7.0
<#
.SYNOPSIS
  Independent reference for the real-clip diagnosis (Task 012, PLY-13R-V / PLY-13R-A). Uses the LOCAL LGPL ffprobe/ffmpeg (tools/ffmpeg-lgpl), a different
  demuxer and decoder than Media Foundation. Reads at most 5 clips from the local list; NEVER writes or prints a path or a file name (labels gg-1..gg-5);
  keeps only timestamps and levels, no PCM and no frames; plays nothing (ffmpeg writes to the null muxer).
  -Phase Static   : <OutDir>/gg-N.pts.txt (video packet PTS, microseconds, ascending) and <OutDir>/gg-N.audio.json (per audio track: stream facts,
                    packet count, first/last packet time, bytes, silence map at -80 dBFS over the whole track).
  -Phase Windows  : needs -PlaytoolJson (the output of mf-playtool ply13ra); for the SAME clips, tracks and windows it writes <OutDir>/gg-N.windows.json
                    (RMS and peak in dBFS and the number of samples, from ffmpeg astats).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Static', 'Windows')][string]$Phase,
    [Parameter(Mandatory)][string]$List,
    [string]$OutDir = 'perf-results/task012/gg-ref',
    [string]$PlaytoolJson = '',
    [double]$WindowSeconds = 1.5
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$inv = [Globalization.CultureInfo]::InvariantCulture
$ffDir = Get-ChildItem -LiteralPath (Join-Path $repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffprobe.exe | Select-Object -First 1
if (-not $ffDir) { throw 'ffprobe.exe not found under tools/ffmpeg-lgpl' }
$probe = $ffDir.FullName
$ffmpeg = Join-Path $ffDir.DirectoryName 'ffmpeg.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$clips = @(Get-Content -LiteralPath $List | Where-Object { $_.Trim() } | Select-Object -First 5)

function ConvertTo-MfDb([string]$text) {
    if ($text -match '-inf' -or $text -eq 'nan') { return -200.0 }
    return [double]::Parse($text, $inv)
}

function Invoke-MfFfmpegText([string[]]$ffArgs) {
    # stderr carries the filter report; the path is only in the argument list of the local process and is never echoed
    $out = & $ffmpeg -nostdin -hide_banner -nostats -loglevel info @ffArgs 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg exited with $LASTEXITCODE" }
    return $out
}

function Get-MfAudioStreams([string]$path) {
    $rows = & $probe -v error -select_streams a -show_entries 'stream=index,id,codec_name,channels,sample_rate,start_time' -of csv=p=0 $path
    if ($LASTEXITCODE -ne 0) { throw 'ffprobe (streams) failed' }
    $k = 0
    foreach ($row in @($rows | Where-Object { $_ })) {
        $p = $row.Split(',')
        # csv field order follows the entries: codec_name,channels,sample_rate,start_time,index,id may be reordered by ffprobe: parse by shape
        [pscustomobject]@{ k = $k; raw = $row }
        $k++
    }
}

if ($Phase -eq 'Static') {
    for ($i = 0; $i -lt $clips.Count; $i++) {
        $label = "gg-$($i + 1)"
        $path = $clips[$i]
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { Write-Host "$label : missing"; continue }
        # video packet PTS
        $lines = & $probe -v error -select_streams v:0 -show_entries 'packet=pts_time' -of csv=p=0 $path
        if ($LASTEXITCODE -ne 0) { throw "$label : ffprobe (video) failed" }
        $us = foreach ($ln in $lines) {
            if (-not $ln -or $ln -eq 'N/A') { continue }
            [int64][math]::Round([double]::Parse($ln.Trim(','), $inv) * 1e6)
        }
        ($us | Sort-Object) | Set-Content -LiteralPath (Join-Path $OutDir "$label.pts.txt") -Encoding ascii
        # audio tracks
        $streams = @(Get-MfAudioStreams $path)
        $tracks = foreach ($st in $streams) {
            $k = $st.k
            $pk = & $probe -v error -select_streams "a:$k" -show_entries 'packet=pts_time,size' -of csv=p=0 $path
            $times = @(); $bytes = 0L; $n = 0
            foreach ($ln in $pk) {
                $f = $ln.Split(',')
                if ($f.Count -lt 2 -or $f[0] -eq 'N/A' -or -not $f[0]) { continue }
                $times += [double]::Parse($f[0], $inv); $bytes += [int64]$f[1]; $n++
            }
            $rep = Invoke-MfFfmpegText @('-i', $path, '-map', "0:a:$k", '-af', 'silencedetect=noise=-80dB:d=0.1', '-f', 'null', '-')
            $sil = @()
            foreach ($ln in $rep) {
                if ($ln -match 'silence_start:\s*(-?[0-9.e+-]+)') { $sil += [pscustomobject]@{ start = [double]::Parse($Matches[1], $inv); end = $null } }
                elseif ($ln -match 'silence_end:\s*([0-9.e+-]+)\s*\|\s*silence_duration:\s*([0-9.e+-]+)') {
                    if ($sil.Count -gt 0) { $sil[-1].end = [double]::Parse($Matches[1], $inv) }
                }
            }
            $sorted = @($times | Sort-Object)
            [pscustomobject]@{
                k = $k; stream = $st.raw; packets = $n; bytes = $bytes
                first_packet_s = $(if ($sorted.Count) { $sorted[0] } else { $null }); last_packet_s = $(if ($sorted.Count) { $sorted[-1] } else { $null })
                silence_intervals = $sil.Count
                silence_first = @($sil | Select-Object -First 3)
                silent_seconds = [math]::Round((($sil | ForEach-Object { if ($null -ne $_.end) { $_.end - $_.start } else { 0 } } | Measure-Object -Sum).Sum), 3)
                silent_to_end_from = $(if ($sil.Count -and $null -eq $sil[-1].end) { $sil[-1].start } else { $null })
            }
        }
        [pscustomobject]@{ clip = $label; video_packets = @($us).Count; audio_tracks = @($tracks) } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $OutDir "$label.audio.json") -Encoding utf8
        Write-Host ("{0}: {1} video packets, {2} audio tracks" -f $label, @($us).Count, @($tracks).Count)
    }
    return
}

# ---- Windows ----
if (-not $PlaytoolJson) { throw '-PlaytoolJson is required for -Phase Windows' }
$pt = Get-Content -LiteralPath $PlaytoolJson -Raw | ConvertFrom-Json
$scn = @($pt.scenarios | Where-Object { $_.id -eq 'PLY-13R-A' })[0]
if (-not $scn) { throw 'PLY-13R-A not found in the playtool output' }
foreach ($clip in @($scn.measured.clips)) {
    $label = $clip.clip
    $idx = [int]($label -replace 'gg-', '') - 1
    $path = $clips[$idx]
    $rows = @()
    foreach ($g in @($clip.groups)) {
        for ($w = 0; $w -lt 2; $w++) {
            $start = [double]$g.target_s + $w * $WindowSeconds
            foreach ($tr in @($g.tracks)) {
                $k = [int]$tr.track
                $rep = Invoke-MfFfmpegText @('-ss', $start.ToString('R', $inv), '-t', $WindowSeconds.ToString('R', $inv), '-i', $path, '-map', "0:a:$k", '-af', 'astats=metadata=0', '-f', 'null', '-')
                $inOverall = $false; $rms = $null; $peak = $null; $samples = $null
                foreach ($ln in $rep) {
                    if ($ln -match '\]\s+Overall\s*$') { $inOverall = $true; continue }
                    if (-not $inOverall) { continue }
                    if ($ln -match 'RMS level dB:\s*(\S+)') { $rms = ConvertTo-MfDb $Matches[1] }
                    elseif ($ln -match 'Peak level dB:\s*(\S+)') { $peak = ConvertTo-MfDb $Matches[1] }
                    elseif ($ln -match 'Number of samples:\s*(\d+)') { $samples = [int64]$Matches[1] }
                }
                $rows += [pscustomobject]@{ group = $g.group; window = $w; track = $k; start_s = $start; rms_dbfs = $rms; peak_dbfs = $peak; samples = $samples }
            }
        }
    }
    [pscustomobject]@{ clip = $label; windows = $rows } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $OutDir "$label.windows.json") -Encoding utf8
    Write-Host ("{0}: {1} reference windows" -f $label, $rows.Count)
}
