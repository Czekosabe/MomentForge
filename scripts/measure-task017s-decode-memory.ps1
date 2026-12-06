#requires -Version 7.0
<#
.SYNOPSIS
  OUT-RES-01 supplement (Task 017-S): does the memory of the validation decode grow with the length of the film? Runs EXACTLY the argument list of the production check
  (`-v error -progress pipe:1 -stats_period 1 ... -map 0 -fps_mode:v passthrough -f null -`) with the pinned FFmpeg on synthetic corpus films of different lengths and samples the
  private memory of that process every ~25 ms (the first measurement sampled every 200 ms and a 0.4 s decode of the 10 s film was seen by one sample only).
  Output: per film the peak, the value after 1 s / 2 s / 3 s and at the end, from the samples.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutFile, [string[]]$Films = @(), [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
if (Test-Path -LiteralPath $OutFile) { throw "result file exists, never overwritten: $OutFile" }
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$ffm = Join-Path $ffBin 'ffmpeg.exe'
$filmList = @($Films | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
if (-not $filmList.Count) { $filmList = 'film_5tracks.mp4', 'film_longgop.mp4', 'film5min.mp4' }
$rows = [System.Collections.Generic.List[object]]::new()
foreach ($f in $filmList) {
    $src = Join-Path $Root "perf-results/task013/media/$f"
    $args = @('-hide_banner', '-nostdin', '-nostats', '-v', 'error', '-progress', 'pipe:1', '-stats_period', '1', '-protocol_whitelist', 'file', '-i', "file:$src", '-map', '0', '-fps_mode:v', 'passthrough', '-f', 'null', '-')
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $ffm -ArgumentList $args -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $env:TEMP "mf-dm-$PID.txt") -RedirectStandardError (Join-Path $env:TEMP "mf-dm-err-$PID.txt")
    $s = [System.Collections.Generic.List[object]]::new()
    while (-not $p.HasExited) { try { $p.Refresh(); $s.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; mib = $p.PrivateMemorySize64 / 1MB }) } catch { }; Start-Sleep -Milliseconds 25 }
    $p.WaitForExit(); $wall = $sw.Elapsed.TotalSeconds
    $dur = [double]((& (Join-Path $ffBin 'ffprobe.exe') -v error -show_entries format=duration -of csv=p=0 $src) | Select-Object -First 1)
    $at = { param($sec) $x = @($s | Where-Object { $_.t -le $sec }); if ($x.Count) { [math]::Round(($x | Measure-Object mib -Maximum).Maximum, 1) } else { $null } }
    $rows.Add([ordered]@{ film = $f; film_seconds = [math]::Round($dur, 1); decode_wall_seconds = [math]::Round($wall, 2); samples = $s.Count; exit_code = $p.ExitCode
        peak_mib = [math]::Round(($s | Measure-Object mib -Maximum).Maximum, 1); peak_by_1s = (& $at 1); peak_by_2s = (& $at 2); peak_by_3s = (& $at 3); peak_by_end = (& $at 1e9)
        last_sample_mib = [math]::Round($s[$s.Count - 1].mib, 1); stderr_empty = ((Get-Item -LiteralPath (Join-Path $env:TEMP "mf-dm-err-$PID.txt")).Length -eq 0) })
    Write-Host (($rows[-1] | ConvertTo-Json -Compress))
}
Remove-Item -LiteralPath (Join-Path $env:TEMP "mf-dm-$PID.txt"), (Join-Path $env:TEMP "mf-dm-err-$PID.txt") -Force -ErrorAction SilentlyContinue
$rows | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $OutFile -Encoding utf8
