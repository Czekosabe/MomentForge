#requires -Version 7.0
<#
.SYNOPSIS
  Development tool (Task 028 round 2): reproduces the LOAD the resource sampler of scripts/measure-task028-capture.ps1 puts on the machine while a recording runs
  (a process list through CIM, per-process counters, and every second tick the GPU-engine and GPU-memory performance counters of the worker and the encoder), without
  collecting anything. Run next to a sampler-free diagnostic series to find out whether the SAMPLER disturbs the recording (producer lateness, stalls of the encoder input).
  Ends after -Seconds or when the stop file appears.
.EXAMPLE
  Start-Process pwsh -ArgumentList '-NoProfile','-File','scripts/diag-task028-sampler-load.ps1','-Seconds','400','-StopFile','x.stop'
#>
[CmdletBinding()]
param([int]$Seconds = 400, [string]$StopFile = '')
$ErrorActionPreference = 'SilentlyContinue'
$sw = [Diagnostics.Stopwatch]::StartNew(); $tick = 0
while ($sw.Elapsed.TotalSeconds -lt $Seconds -and -not ($StopFile -and (Test-Path -LiteralPath $StopFile))) {
    $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name)
    $wrk = @($all | Where-Object { $_.Name -eq 'mf-rec-worker.exe' })
    $enc = @($all | Where-Object { $_.Name -eq 'ffmpeg.exe' })
    $fix = @($all | Where-Object { $_.Name -eq 'mf-capwin.exe' })
    foreach ($p in @($wrk) + @($enc) + @($fix)) { $null = Get-Process -Id $p.ProcessId }
    if ($tick % 2 -eq 0) {
        foreach ($p in @($wrk) + @($enc)) {
            $null = Get-Counter -Counter "\GPU Engine(pid_$($p.ProcessId)_*)\Utilization Percentage"
            $null = Get-Counter -Counter "\GPU Process Memory(pid_$($p.ProcessId)_*)\Dedicated Usage"
        }
    }
    $tick++
    Start-Sleep -Milliseconds 700
}
