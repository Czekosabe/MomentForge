<#
.SYNOPSIS
  L-105 (Task 017-R): one export case through mf-edittool plus an INDEPENDENT check of the result by decoding (ffprobe), not by the container header.
.DESCRIPTION
  Ranges are exact fractions (--range-exact). The case folder gets: the tool's JSON (result.json), the trace of the encoder attempts (trace/), the replayable
  argument file (args.txt) and, when a file was written, the decoded frame list summary (decoded.json): picture count, first presentation time, end of the last
  picture, whether times strictly increase, the audio duration. Reads the source only; writes only inside -CaseDir.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$CaseDir,
    [Parameter(Mandatory)][string[]]$Ranges,
    [string]$Fps = '30', [string]$Resolution = '720', [string]$Container = 'mkv', [string]$Codec = 'hevc',
    [string]$Mode = 'size', [string]$Limit = '25MB', [string]$AudioMode = 'mix', [string]$Encoder = 'auto',
    [string]$Root = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
$Source = (Resolve-Path -LiteralPath $Source).Path
$Ranges = @($Ranges | ForEach-Object { $_ -split '[+,]' } | Where-Object { $_ })
New-Item -ItemType Directory -Force -Path $CaseDir | Out-Null
$CaseDir = (Resolve-Path -LiteralPath $CaseDir).Path
$out = Join-Path $CaseDir 'out'; $trace = Join-Path $CaseDir 'trace'
New-Item -ItemType Directory -Force -Path $out, $trace | Out-Null
$exe = Join-Path $Root 'target/release/mf-edittool.exe'
$bin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$a = @('export', '--ffmpeg-dir', $bin, '--input', $Source, '--out-dir', $out, '--container', $Container, '--codec', $Codec, '--encoder', $Encoder,
    '--resolution', $Resolution, '--fps', $Fps, '--mode', $Mode, '--audio-mode', $AudioMode)
if ($Mode -eq 'size') { $a += @('--limit', $Limit) }
foreach ($r in $Ranges) { $a += @('--range-exact', $r) }
Set-Content -LiteralPath (Join-Path $CaseDir 'args.txt') -Value $a -Encoding utf8
$env:MF_EXPORT_TRACE_DIR = $trace
try { $json = (& $exe @a 2>&1 | Out-String) } finally { Remove-Item Env:\MF_EXPORT_TRACE_DIR -ErrorAction SilentlyContinue }
Set-Content -LiteralPath (Join-Path $CaseDir 'result.json') -Value $json -Encoding utf8
$res = $null; try { $res = $json | ConvertFrom-Json } catch { }
$line = [ordered]@{ case = (Split-Path -Leaf $CaseDir); ranges = ($Ranges -join ' '); fps = $Fps; ok = $null; error = $null; segment_frames = $null; planned_frames = $null }
if ($res) {
    $line.ok = $res.ok; $line.error = $res.error
    $line.segment_frames = $res.segment_frames_total
    $line.planned_frames = ($res.plan_files | ForEach-Object { $_.video_frames } | Measure-Object -Sum).Sum
}
$written = @(Get-ChildItem -LiteralPath $out -File -ErrorAction SilentlyContinue)
$line.files = $written.Count
if ($written.Count -ge 1) {
    $f = $written[0].FullName
    $probe = Join-Path $bin 'ffprobe.exe'
    $v = & $probe -v error -select_streams v:0 -show_entries frame=pts_time,duration_time -of json $f | ConvertFrom-Json
    $pts = @($v.frames | ForEach-Object { [double]$_.pts_time })
    $dur = @($v.frames | ForEach-Object { if ($_.duration_time) { [double]$_.duration_time } else { 0.0 } })
    $inc = $true; for ($i = 1; $i -lt $pts.Count; $i++) { if ($pts[$i] -le $pts[$i - 1]) { $inc = $false; break } }
    $fmt = & $probe -v error -show_entries stream=codec_type,codec_name,duration,nb_frames,r_frame_rate -of json $f | ConvertFrom-Json
    $d = [ordered]@{
        decoded_pictures = $pts.Count
        first_pts_s = if ($pts.Count) { $pts[0] } else { $null }
        end_of_last_s = if ($pts.Count) { $pts[-1] + $dur[-1] } else { $null }
        strictly_increasing = $inc
        streams = $fmt.streams
        bytes = $written[0].Length
    }
    ($d | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath (Join-Path $CaseDir 'decoded.json') -Encoding utf8
    $line.decoded_pictures = $pts.Count; $line.strictly_increasing = $inc; $line.first_pts_s = $d.first_pts_s; $line.end_of_last_s = $d.end_of_last_s
}
($line | ConvertTo-Json -Compress)
