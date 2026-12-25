#requires -Version 7.0
<#
.SYNOPSIS
  The sampler child process of the timing gate (Task 038, L-281). Started by Start-MfSampler (scripts/mf-supervise-lib.ps1) in its OWN job; the supervisor of the
  measured command never runs this code, so a hang here cannot delay that supervision, and the supervisor ends this process whatever it is doing.
.DESCRIPTION
  Appends one CSV row per interval (header first), flushed per row, until -MaxSeconds have passed (its own bound; the supervisor's kill is the independent one).
  -MarkerFile (057H): the file in which the test process names itself; without it test_cpu_s is NaN. -DiagFile: one extra row per sample with the counters of that process
  (written after the CSV row, errors ignored). -CounterDll: the compiled counter calls (New-MfCounterLibrary); without it only the CPU time is read.
#>
param([Parameter(Mandatory)][string]$OutFile, [int]$IntervalMs = 500, [Parameter(Mandatory)][int]$MaxSeconds, [string]$MarkerFile = '', [string]$DiagFile = '', [string]$CounterDll = '')
$ErrorActionPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'mf-sampler-lib.ps1')
$sampler = New-MfSampler
$probe = if ($MarkerFile) { New-MfProcProbe -MarkerFile $MarkerFile -CounterDll $CounterDll } else { $null }
Set-Content -LiteralPath $OutFile -Value 'unix_ms,cpu_pct,disk_busy_pct,disk_queue,disk_bytes_s,pages_s,avail_mb,test_cpu_s,bg_cpu_pct'
if ($DiagFile) { try { Set-Content -LiteralPath $DiagFile -Value $script:MfProcHeader -ErrorAction Stop } catch { } }
$end = [DateTime]::UtcNow.AddSeconds($MaxSeconds)
while ([DateTime]::UtcNow -lt $end) {
    Start-Sleep -Milliseconds $IntervalMs
    $x = Get-MfSample $sampler $probe
    Add-Content -LiteralPath $OutFile -Value (Format-MfSampleRow $x)
    if ($DiagFile -and $x.Proc) { try { [IO.File]::AppendAllText($DiagFile, (Format-MfProcRow $x.Proc) + "`r`n") } catch { } }
}
