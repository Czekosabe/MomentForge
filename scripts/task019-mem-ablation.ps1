#requires -Version 7.0
<#
.SYNOPSIS
  L-135 ablation (Task 019): which part of ONE FFmpeg encode process holds the ~0.7 GiB private memory seen during an export.
  Registered before the runs: the same 10 s of the same private copy is encoded with the SAME NVENC settings as the exact save (h264_nvenc p5 hq vbr cq 21,
  AAC) and only ONE factor changes per run; the metric is the peak PrivateMemorySize64 of the ffmpeg process sampled every 100 ms (a single process, so the peak is
  simultaneous by construction). Variants: baseline | decoder threads 2 | no audio | NVENC lookahead 0 | threads 2 + lookahead 0 | NVENC surfaces 4 | surfaces 4 + delay 0 | preset p1 | decode only (null encoder). (The first 6 were run first; the surfaces/delay/preset variants were added after seeing that lookahead changed nothing.)
  Nothing is written outside the work folder this script creates (removed at the end after a path check). Source read only.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$FfmpegDir,
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$Work,
    [double]$Seconds = 10,
    [double]$Start = 30
)
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$exe = Join-Path $FfmpegDir 'ffmpeg.exe'
$tmp = Join-Path $Work ('abl-' + (Get-Date -Format 'HHmmss')); New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$enc = @('-pix_fmt', 'yuv420p', '-c:v', 'h264_nvenc', '-preset', 'p5', '-tune', 'hq', '-rc', 'vbr', '-profile:v', 'high', '-cq', '21', '-b:v', '0', '-maxrate', '40M', '-bufsize', '80M')
$aud = @('-c:a', 'aac', '-b:a', '160k')
function Get-MfT19Args([string]$Name, [string]$OutFile) {
    $thr = @(); $encv = @($enc); $a = @('-map', '0:v:0', '-map', '0:a') + $aud
    switch ($Name) {
        'baseline' { }
        'decoder-threads-2' { $thr = @('-threads', '2') }
        'no-audio' { $a = @('-map', '0:v:0', '-an') }
        'nvenc-lookahead-0' { $encv += @('-rc-lookahead', '0') }
        'threads-2+lookahead-0' { $thr = @('-threads', '2'); $encv += @('-rc-lookahead', '0') }
        'nvenc-surfaces-4' { $encv += @('-surfaces', '4') }
        'nvenc-surfaces-4+delay-0' { $encv += @('-surfaces', '4', '-delay', '0') }
        'nvenc-preset-p1' { $encv = @($enc | ForEach-Object { if ($_ -eq 'p5') { 'p1' } else { $_ } }) }
        'decode-only' { return @('-hide_banner', '-nostdin', '-v', 'error', '-y', '-ss', "$Start", '-t', "$Seconds", '-i', $Source, '-map', '0:v:0', '-f', 'null', '-') }
    }
    @('-hide_banner', '-nostdin', '-v', 'error', '-y', '-ss', "$Start") + $thr + @('-t', "$Seconds", '-i', $Source) + $a + $encv + @('-fps_mode:v', 'passthrough', '-f', 'mp4', $OutFile)
}
$results = foreach ($name in 'baseline', 'decoder-threads-2', 'no-audio', 'nvenc-lookahead-0', 'threads-2+lookahead-0', 'nvenc-surfaces-4', 'nvenc-surfaces-4+delay-0', 'nvenc-preset-p1', 'decode-only') {
    $of = Join-Path $tmp "$($name -replace '[^a-z0-9]', '_').mp4"
    $al = (Get-MfT19Args $name $of | ForEach-Object { if ($_ -match '\s') { "`"$_`"" } else { $_ } })
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $exe -ArgumentList $al -PassThru -WindowStyle Hidden
    $peak = 0.0; $peakWs = 0.0
    while (-not $p.HasExited) { try { $p.Refresh(); $peak = [math]::Max($peak, $p.PrivateMemorySize64 / 1MB); $peakWs = [math]::Max($peakWs, $p.WorkingSet64 / 1MB) } catch { }; Start-Sleep -Milliseconds 100 }
    $p.WaitForExit(); $sw.Stop()
    $row = [pscustomobject]@{ variant = $name; exit_code = $p.ExitCode; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1); peak_private_mib = [math]::Round($peak, 1); peak_working_set_mib = [math]::Round($peakWs, 1); output_bytes = $(if (Test-Path -LiteralPath $of) { (Get-Item -LiteralPath $of).Length } else { 0 }) }
    Write-Host ("{0,-24} rc={1} {2,5}s  private {3,7} MiB  working set {4,7} MiB  out {5}" -f $row.variant, $row.exit_code, $row.seconds, $row.peak_private_mib, $row.peak_working_set_mib, $row.output_bytes)
    $row
}
[pscustomobject]@{ task = 'task019'; id = 'L135-ablation'; start_s = $Start; seconds = $Seconds; results = @($results) } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
$full = (Resolve-Path -LiteralPath $tmp).Path
if ($full.StartsWith((Resolve-Path -LiteralPath $Work).Path) -and (Split-Path -Leaf $full) -like 'abl-*') { Remove-Item -LiteralPath $full -Recurse -Force }
