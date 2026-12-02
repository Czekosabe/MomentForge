<#
.SYNOPSIS
  Task 010 (Phase 02-B): runs `mf-library --memprofile MODE` and samples EVERY MomentForge process of the run from outside.

.DESCRIPTION
  The profiled process prints its own per-stage counters (JSON, `--out`). This script adds what only an outside observer can see: private bytes,
  working set, handles, threads, CPU time and I/O bytes of the process and of all its descendants, every SampleMs milliseconds, plus the
  process tree total. Shared memory is NOT summed into the "total private" column (private bytes are per process by definition); working sets
  are reported per process because shared pages are counted in each working set that maps them.
  Only processes started by this run (the profiled process and its descendants, found by parent id) are touched; nothing is killed by name.

  Output (in -OutDir): <Tag>.stages.json (from the profiled process), <Tag>.timeline.csv, <Tag>.summary.json.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('cold', 'warm', 'cycles')][string]$Mode,
    [Parameter(Mandatory)][string]$Tag,
    [Parameter(Mandatory)][string]$LibraryDir,
    [Parameter(Mandatory)][string]$OutDir,
    [string]$Binary = 'perf-results\task010\target\release\mf-library.exe',
    [int]$Workers = 2,
    [int]$Thumbs = 200,
    [int]$Cycles = 100,
    [int]$Warmup = 10,
    [int]$SampleMs = 250,
    [int]$TimeoutSec = 900,
    [string[]]$ExtraArgs = @()
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $repo

function Get-MfDescendantIds {
    param([Parameter(Mandatory)][int]$RootId)
    $all = Get-CimInstance -ClassName Win32_Process -Property ProcessId, ParentProcessId
    $ids = [System.Collections.Generic.List[int]]::new()
    $ids.Add($RootId)
    for ($i = 0; $i -lt $ids.Count; $i++) {
        foreach ($c in $all) { if ($c.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$c.ProcessId)) { $ids.Add([int]$c.ProcessId) } }
    }
    return $ids
}

$binPath = (Resolve-Path -LiteralPath $Binary).Path
$libFull = (Resolve-Path -LiteralPath $LibraryDir).Path
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$outFull = (Resolve-Path -LiteralPath $OutDir).Path
$stagesPath = Join-Path $outFull "$Tag.stages.json"
$stdoutPath = Join-Path $outFull "$Tag.stdout.txt"
$stderrPath = Join-Path $outFull "$Tag.stderr.txt"
$argList = @('--memprofile', $Mode, '--library-dir', $libFull, '--workers', "$Workers", '--thumbs', "$Thumbs", '--cycles', "$Cycles", '--warmup', "$Warmup", '--out', $stagesPath) + $ExtraArgs

$sw = [Diagnostics.Stopwatch]::StartNew()
$proc = Start-Process -FilePath $binPath -ArgumentList $argList -PassThru -NoNewWindow -RedirectStandardOutput $stdoutPath -RedirectStandardError $stderrPath
$rows = [System.Collections.Generic.List[object]]::new()
$peak = @{ total_private_mib = 0.0; total_ws_mib = 0.0; max_handles = 0; max_procs = 0; max_threads = 0 }
$ioLast = @{}
while (-not $proc.HasExited) {
    if ($sw.Elapsed.TotalSeconds -gt $TimeoutSec) { Stop-Process -Id $proc.Id -Force; throw "timeout after $TimeoutSec s (process $($proc.Id) stopped)" }
    $ids = Get-MfDescendantIds -RootId $proc.Id
    $cim = @{}
    foreach ($c in (Get-CimInstance -ClassName Win32_Process -Filter ("ProcessId=" + ($ids -join ' OR ProcessId=')) -Property ProcessId, ReadTransferCount, WriteTransferCount -ErrorAction SilentlyContinue)) { $cim[[int]$c.ProcessId] = $c }
    $tp = 0.0; $tw = 0.0; $th = 0; $tt = 0; $cpu = 0.0; $rd = 0.0; $wr = 0.0; $n = 0
    foreach ($id in $ids) {
        $p = Get-Process -Id $id -ErrorAction SilentlyContinue
        if (-not $p) { continue }
        $n++
        $tp += $p.PrivateMemorySize64 / 1MB; $tw += $p.WorkingSet64 / 1MB; $th += $p.HandleCount; $tt += $p.Threads.Count
        $cpu += $p.TotalProcessorTime.TotalSeconds
        if ($cim.ContainsKey($id)) { $rd += [double]$cim[$id].ReadTransferCount / 1MB; $wr += [double]$cim[$id].WriteTransferCount / 1MB }
    }
    $t = [math]::Round($sw.Elapsed.TotalSeconds, 2)
    $rows.Add([pscustomobject]@{ t_s = $t; processes = $n; private_mib = [math]::Round($tp, 1); working_set_mib = [math]::Round($tw, 1); handles = $th; threads = $tt; cpu_s = [math]::Round($cpu, 2); io_read_mib = [math]::Round($rd, 1); io_write_mib = [math]::Round($wr, 1) })
    if ($tp -gt $peak.total_private_mib) { $peak.total_private_mib = [math]::Round($tp, 1) }
    if ($tw -gt $peak.total_ws_mib) { $peak.total_ws_mib = [math]::Round($tw, 1) }
    if ($th -gt $peak.max_handles) { $peak.max_handles = $th }
    if ($tt -gt $peak.max_threads) { $peak.max_threads = $tt }
    if ($n -gt $peak.max_procs) { $peak.max_procs = $n }
    Start-Sleep -Milliseconds $SampleMs
}
$proc.WaitForExit()
$sw.Stop()
$rows | Export-Csv -LiteralPath (Join-Path $outFull "$Tag.timeline.csv") -NoTypeInformation
$summary = [ordered]@{
    tag = $Tag; mode = $Mode; workers = $Workers; thumbs = $Thumbs; cycles = $Cycles
    exit_code = $proc.ExitCode; wall_seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); samples = $rows.Count
    peak_total_private_mib = $peak.total_private_mib; peak_total_working_set_mib = $peak.total_ws_mib
    peak_handles = $peak.max_handles; peak_threads = $peak.max_threads; max_processes = $peak.max_procs
    final_cpu_s = if ($rows.Count) { $rows[-1].cpu_s } else { 0 }
    final_io_read_mib = if ($rows.Count) { $rows[-1].io_read_mib } else { 0 }
    final_io_write_mib = if ($rows.Count) { $rows[-1].io_write_mib } else { 0 }
    left_over_children = @((Get-MfDescendantIds -RootId $proc.Id) | Where-Object { $_ -ne $proc.Id -and (Get-Process -Id $_ -ErrorAction SilentlyContinue) }).Count
}
$summary | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $outFull "$Tag.summary.json") -Encoding UTF8
Add-Content -LiteralPath (Join-Path $repo 'perf-results\task010\budget-log.txt') -Value ("{0}  profile {1} mode={2} workers={3} thumbs={4} cycles={5}: {6:N1} s" -f (Get-Date -Format s), $Tag, $Mode, $Workers, $Thumbs, $Cycles, $sw.Elapsed.TotalSeconds)
Write-Output ($summary | ConvertTo-Json -Compress)
exit $proc.ExitCode
