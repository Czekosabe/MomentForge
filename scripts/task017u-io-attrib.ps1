#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-U diagnostics: where do the ~345 MiB of reads per editor open come from (logical reads by ReadFile as counted by the OS for the process,
  not physical disk reads)? Time series of the process read counters (bytes and operations) of ONE window session on a synthetic library:
  idle -> clip selected (preview opened) -> editor opened -> assets complete -> editor closed. Own window only. Diagnostic, not a pass/fail check.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Clip, [Parameter(Mandatory)][string]$Out, [switch]$NoFfmpegDir, [switch]$AudioOn)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$run = Join-Path $root ('perf-results/task017u/io-' + (Get-Date -Format 'yyyyMMdd-HHmmss')); $clips = Join-Path $run 'clips'
New-Item -ItemType Directory -Path $clips | Out-Null; Copy-Item -LiteralPath $Clip -Destination (Join-Path $clips 'io_clip.mp4')
function Get-MfUiTexts($Win) { @(foreach ($e in (Get-MfUiAll $Win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
function Get-MfIo([int]$ProcId) { $c = Get-CimInstance Win32_Process -Filter "ProcessId=$ProcId" -ErrorAction SilentlyContinue; if ($c) { [pscustomobject]@{ b = [double]$c.ReadTransferCount; o = [double]$c.ReadOperationCount } } }
$al = @('--data-dir', (Join-Path $run 'data'), '--add-folder', $clips, '--no-watch'); if (-not $NoFfmpegDir) { $al += @('--ffmpeg-dir', $ffBin) }; if (-not $AudioOn) { $al += '--no-audio' }
$p = Start-Process -FilePath $exe -ArgumentList $al -PassThru
$series = [System.Collections.Generic.List[object]]::new(); $sw = [Diagnostics.Stopwatch]::StartNew(); $phase = 'start'
function Add-MfPt { $io = Get-MfIo $p.Id; if ($io) { $series.Add([pscustomobject]@{ t = [math]::Round($sw.Elapsed.TotalSeconds, 2); phase = $phase; read_mib = [math]::Round($io.b / 1MB, 1); read_ops = $io.o }) } }
try {
    Start-Sleep -Seconds 6; $win = Get-MfUiRoot $p.Id
    $phase = 'library idle'; 1..3 | ForEach-Object { Add-MfPt; Start-Sleep -Milliseconds 400 }
    $phase = 'select clip'
    $g = (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)).Current.BoundingRectangle
    [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); 1..6 | ForEach-Object { Add-MfPt; Start-Sleep -Milliseconds 500 }
    $phase = 'editor open'; Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
    1..24 | ForEach-Object { Add-MfPt; Start-Sleep -Milliseconds 500 }
    $phase = 'editor settled'; 1..6 | ForEach-Object { Add-MfPt; Start-Sleep -Milliseconds 500 }
} finally { if (-not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
$sum = $series | Group-Object phase | ForEach-Object { $f = $_.Group[0]; $l = $_.Group[-1]; [pscustomobject]@{ phase = $_.Name; read_mib_at_start = $f.read_mib; read_mib_at_end = $l.read_mib; ops_at_start = $f.read_ops; ops_at_end = $l.read_ops } }
[pscustomobject]@{ clip_bytes = (Get-Item -LiteralPath $Clip).Length; phases = $sum; series = $series } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
$sum | Format-Table | Out-String | Write-Host
