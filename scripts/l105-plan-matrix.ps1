<#
.SYNOPSIS
  L-105 (Task 017-R): compares the frames of the exact-save segments with the frames of the export plan for many range sets (planning only, nothing is encoded).
.DESCRIPTION
  Ranges are exact fractions of a second (what the window's model holds). For every set and every target frame rate the script prints
  `segment_frames_total` (frames the cut really contains) and `video_frames` of the export plan (what the verification expects).
  Output: JSONL in -OutFile. Reads the source only.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$OutFile,
    [string]$Root = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
$Source = (Resolve-Path -LiteralPath $Source).Path
$exe = Join-Path $Root 'target/release/mf-edittool.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
# range sets: each is a list of 'N/D-N/D' (seconds). The first reproduces the shape of the window run (3 ranges, 278 frames).
$sets = @(
    @('3133/1000-5917/1000', '8251/1000-10003/1000', '12417/1000-14293/1000'),
    @('1/1-3/1', '5/1-7/1', '9/1-11/1'),
    @('1001/1000-2003/1000'),
    @('7/3-19/3', '23/3-31/3'),
    @('1/7-9/7', '10/7-30/7', '31/7-60/7')
)
$fpsList = @('source', '30', '24', '20', '15')
Remove-Item -LiteralPath $OutFile -ErrorAction SilentlyContinue
foreach ($set in $sets) {
    foreach ($fps in $fpsList) {
        $argList = @('export-plan', '--ffmpeg-dir', $ff, '--input', $Source, '--container', 'mkv', '--codec', 'hevc', '--resolution', '720', '--fps', $fps, '--mode', 'size', '--limit', '25MB', '--audio-mode', 'mix')
        foreach ($r in $set) { $argList += @('--range-exact', $r) }
        $json = & $exe @argList 2>&1 | Out-String
        $o = $null
        try { $o = $json | ConvertFrom-Json } catch { }
        $line = [ordered]@{ ranges = ($set -join ' '); fps = $fps }
        if ($o -and $o.plan_files) {
            $line.segment_frames_total = $o.segment_frames_total
            $line.plan_video_frames = ($o.plan_files | ForEach-Object { $_.video_frames } | Measure-Object -Sum).Sum
            $line.plan_duration_us = ($o.plan_files | ForEach-Object { $_.duration_us } | Measure-Object -Sum).Sum
            $line.diff = $line.plan_video_frames - $line.segment_frames_total
        } else { $line.error = $json.Trim().Substring(0, [math]::Min(300, $json.Trim().Length)) }
        ($line | ConvertTo-Json -Compress) | Add-Content -LiteralPath $OutFile
    }
}
Get-Content -LiteralPath $OutFile
