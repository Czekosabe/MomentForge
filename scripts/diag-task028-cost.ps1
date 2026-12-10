#requires -Version 7.0
<#
.SYNOPSIS
  Development tool (Task 028 round 3, L-220): the cost of the exact duplicate comparison. Runs `mf-cap-run record` against OUR OWN numbered D3D test window
  alternately with two binary directories (A = before, B = after; order A B B A A B ...), reads the CPU time and private bytes of the recorder's worker and of
  the encoder helper from the process table about every 500 ms, and prints one row per run: percent of one core over the steady part (from -SkipSeconds until
  the last sample), peak private bytes, and the worker's own duplicate counters. It measures; it does not judge. Not an official measurement.
.EXAMPLE
  pwsh -File scripts/diag-task028-cost.ps1 -BinDirA perf-results/task028/frozen-cap-g4 -BinDirB perf-results/task028/bin-r3a -Out perf-results/task028/diag/r3-cost1
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDirA,
    [Parameter(Mandatory)][string]$BinDirB,
    [Parameter(Mandatory)][string]$Out,
    [int]$Seconds = 20,
    [int]$Pairs = 3,
    [int]$SkipSeconds = 6,
    [int]$Kbps = 8000,
    [string]$Pattern = '',
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
if (Test-Path -LiteralPath $Out) { throw "refusing to reuse $Out" }
$binA = (Resolve-Path -LiteralPath $BinDirA).Path
$binB = (Resolve-Path -LiteralPath $BinDirB).Path
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path -LiteralPath $Out).Path
$order = New-Object System.Collections.Generic.List[string]
for ($i = 0; $i -lt $Pairs; $i++) { if ($i % 2 -eq 0) { $order.Add('A'); $order.Add('B') } else { $order.Add('B'); $order.Add('A') } }
$rows = New-Object System.Collections.Generic.List[object]
$n = 0
foreach ($side in $order) {
    $n++
    $dir = Join-Path $Out ("run$n-$side"); New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $bin = if ($side -eq 'A') { $binA } else { $binB }
    $argv = @('record', '--ffmpeg', $ffmpeg, '--ffprobe', $ffprobe, '--out', (Join-Path $dir 'rec'), '--w', '1920', '--h', '1080', '--fps', '60', '--hz', '60', '--render', 'd3d', '--seconds', $Seconds, '--encoder', 'nvenc', '--kbps', $Kbps)
    if ($Pattern) { $argv += @('--pattern', $Pattern) }
    $so = Join-Path $dir 'stdout.txt'
    $p = Start-Process -FilePath (Join-Path $bin 'mf-cap-run.exe') -ArgumentList $argv -PassThru -NoNewWindow -RedirectStandardOutput $so -RedirectStandardError (Join-Path $dir 'stderr.txt')
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $samples = New-Object System.Collections.Generic.List[object]
    $wpid = 0; $epid = 0
    while (-not $p.HasExited) {
        # the worker and the encoder helper are pinned by process id at their first sighting: a changing id would mix the CPU time of different processes
        if ($wpid -eq 0) { $w0 = Get-Process -Name 'mf-rec-worker' -ErrorAction SilentlyContinue | Select-Object -First 1; if ($w0) { $wpid = $w0.Id } }
        if ($epid -eq 0 -and $wpid -ne 0) { $e0 = Get-Process -Name 'ffmpeg' -ErrorAction SilentlyContinue | Select-Object -First 1; if ($e0) { $epid = $e0.Id } }
        $w = if ($wpid) { Get-Process -Id $wpid -ErrorAction SilentlyContinue } else { $null }
        $e = if ($epid) { Get-Process -Id $epid -ErrorAction SilentlyContinue } else { $null }
        if ($w -and $e) {
            $samples.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; wcpu = $w.TotalProcessorTime.TotalSeconds; ecpu = $e.TotalProcessorTime.TotalSeconds; wpriv = $w.PrivateMemorySize64; wws = $w.WorkingSet64 })
        }
        Start-Sleep -Milliseconds 500
    }
    $p.WaitForExit()
    $json = Get-Content -LiteralPath $so -Raw -ErrorAction SilentlyContinue
    $line = ($json -split "`n" | Where-Object { $_.StartsWith('{') } | Select-Object -Last 1)
    $r = if ($line) { $line | ConvertFrom-Json } else { $null }
    if ($line) { Set-Content -LiteralPath (Join-Path $dir 'report.json') -Value $line -Encoding utf8 }
    $s = @($samples | Where-Object { $_.t -ge $SkipSeconds })
    $wpct = $null; $epct = $null
    if ($s.Count -ge 4) {
        $f = $s[0]; $l = $s[-1]; $dt = $l.t - $f.t
        if ($dt -gt 3) { $wpct = [math]::Round(100 * ($l.wcpu - $f.wcpu) / $dt, 1); $epct = [math]::Round(100 * ($l.ecpu - $f.ecpu) / $dt, 1) }
    }
    $rows.Add([pscustomobject]@{
            run = $n; side = $side; exit = $p.ExitCode
            worker_cpu_pct = $wpct; encoder_cpu_pct = $epct; pipeline_cpu_pct = $(if ($null -ne $wpct) { [math]::Round($wpct + $epct, 1) } else { $null })
            worker_priv_peak_mib = $(if ($samples.Count) { [math]::Round(($samples | Measure-Object wpriv -Maximum).Maximum / 1MB, 1) } else { $null })
            frames = $r.file.frames; distinct = $r.file.distinct_ids; repeated = $r.file.repeated_pictures
            offered = $r.worker.frames_offered; superseded = $r.worker.frames_superseded; merged = $r.worker.frames_identical_merged
            cmp = $r.worker.dedup_compares; cmp_ms = $(if ($r.worker.dedup_compare_us_sum) { [math]::Round($r.worker.dedup_compare_us_sum / 1000) } else { $null }); cmp_max_us = $r.worker.dedup_compare_us_max
            ret_ms = $(if ($r.worker.dedup_retain_us_sum) { [math]::Round($r.worker.dedup_retain_us_sum / 1000) } else { $null }); ret_max_us = $r.worker.dedup_retain_us_max
            copy_us_mean = $(if ($r.worker) { [math]::Round($r.worker.feed_copy_us_sum / [math]::Max(1, $r.worker.feed_copies)) } else { $null })
        })
}
$rows | Format-Table -AutoSize | Out-String -Width 250 | Write-Host
$rows | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Out 'summary.json') -Encoding utf8
foreach ($side in 'A', 'B') {
    $g = @($rows | Where-Object { $_.side -eq $side -and $null -ne $_.pipeline_cpu_pct })
    if ($g.Count) { Write-Host ("side {0}: runs {1}, pipeline CPU mean {2:N1} % of one core (worker {3:N1}, encoder {4:N1}), worker private peak mean {5:N1} MiB" -f $side, $g.Count, ($g | Measure-Object pipeline_cpu_pct -Average).Average, ($g | Measure-Object worker_cpu_pct -Average).Average, ($g | Measure-Object encoder_cpu_pct -Average).Average, ($g | Measure-Object worker_priv_peak_mib -Average).Average) }
}
