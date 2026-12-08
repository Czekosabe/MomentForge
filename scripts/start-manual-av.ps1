#requires -Version 7.0
<#
.SYNOPSIS
  Starts MomentForge ready for the MANUAL A/V sync check of the experimental HEVC player (Task 024, report section 19). Nothing is automated: you look and listen.
  Copies the synthetic clip hv30_syncflash.mp4 (8 s: every whole second one fully WHITE frame and, at the same instant, a 60 ms 1 kHz beep) into a fresh data
  folder inside the repository (perf-results/task024/manual-av, ignored by Git) and starts the program on it. Sends no input, records no screen and no sound.
.PARAMETER Exe    mf-library.exe to start (default: the frozen final candidate generation)
.PARAMETER Media  folder that holds hv30_syncflash.mp4 (default: the corpus produced by scripts/make-task024-hevc-media.ps1)
#>
[CmdletBinding()]
param(
    [string]$Exe = 'perf-results/task024/frozen-final-g4/mf-library.exe',
    [string]$Media = 'perf-results/task024/final/clean-checkout/perf-results/task024/media-hevc'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$work = Join-Path $root 'perf-results/task024/manual-av'
$clips = Join-Path $work 'clips'; $data = Join-Path $work ("data-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$src = Join-Path (Join-Path $root $Media) 'hv30_syncflash.mp4'
if (-not (Test-Path -LiteralPath $src)) { throw "missing $src (generate it: pwsh -File scripts/make-task024-hevc-media.ps1)" }
$exePath = Join-Path $root $Exe
if (-not (Test-Path -LiteralPath $exePath)) { throw "missing $exePath" }
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
New-Item -ItemType Directory -Force -Path $clips, $data | Out-Null
Copy-Item -LiteralPath $src -Destination (Join-Path $clips 'hv30_syncflash.mp4') -Force
Write-Host "Starting $exePath"
Write-Host 'In the window: select the clip hv30_syncflash, tick "Tryb eksperymentalny ..." (FFmpeg), press "Otworz klip", then "Odtwarzaj"; see section 19 of docs/phases/EXTENDED_MEDIA_COMPATIBILITY.md.'
Start-Process -FilePath $exePath -ArgumentList '--data-dir', "`"$data`"", '--add-folder', "`"$clips`"", '--ffmpeg-dir', "`"$ff`"", '--window-size', '1100x700'
