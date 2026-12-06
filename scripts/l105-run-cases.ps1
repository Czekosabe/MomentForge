<#
.SYNOPSIS
  L-105 (Task 017-R): runs the export cases of a generation (before/after the fix) and writes one JSON line per case to -OutFile.
  Each case: exact ranges, target FPS, independent decode of the written file (scripts/l105-export-case.ps1).
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Generation, [string]$Source = 'perf-results/task017/ui-run-f6637325/clips/reg720_scene.mp4',
      [string]$Root = (Split-Path -Parent $PSScriptRoot), [string[]]$FpsList = @('30', '24', '20', '15'), [string]$Codec = 'hevc', [string]$Container = 'mkv')
$ErrorActionPreference = 'Stop'
$base = Join-Path $Root "perf-results/task017/l105/cases-$Generation"
New-Item -ItemType Directory -Force -Path $base | Out-Null
$sets = [ordered]@{
    'S1-window-shape' = '3133/1000-5917/1000+8251/1000-10003/1000+12417/1000-14293/1000'
    'S2-grid-aligned' = '7/3-19/3+23/3-31/3'
    'S3-sevenths'     = '1/7-9/7+10/7-30/7+31/7-60/7'
    'S4-whole-secs'   = '1/1-3/1+5/1-7/1+9/1-11/1'
}
$outFile = Join-Path $base 'summary.jsonl'
Remove-Item -LiteralPath $outFile -ErrorAction SilentlyContinue
foreach ($name in $sets.Keys) {
    foreach ($fps in $FpsList) {
        $dir = Join-Path $base "$name-fps$fps"
        $line = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'l105-export-case.ps1') -Source $Source -CaseDir $dir -Ranges $sets[$name] -Fps $fps -Codec $Codec -Container $Container -Mode quality -AudioMode mix
        ($line | Select-Object -Last 1) | Add-Content -LiteralPath $outFile
    }
}
Get-Content -LiteralPath $outFile
