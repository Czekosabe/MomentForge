#requires -Version 7.0
<#
.SYNOPSIS
  The sampler child process of the timing gate (Task 038, L-281). Started by Start-MfSampler (scripts/mf-supervise-lib.ps1) in its OWN job; the supervisor of the
  measured command never runs this code, so a hang here cannot delay that supervision, and the supervisor ends this process whatever it is doing.
.DESCRIPTION
  Appends one CSV row per interval (header first), flushed per row, until -MaxSeconds have passed (its own bound; the supervisor's kill is the independent one).
#>
param([Parameter(Mandatory)][string]$OutFile, [int]$IntervalMs = 500, [Parameter(Mandatory)][int]$MaxSeconds)
$ErrorActionPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'mf-sampler-lib.ps1')
$sampler = New-MfSampler
Set-Content -LiteralPath $OutFile -Value 'unix_ms,cpu_pct,disk_busy_pct,disk_queue,disk_bytes_s,pages_s,avail_mb,test_cpu_s,bg_cpu_pct'
$end = [DateTime]::UtcNow.AddSeconds($MaxSeconds)
while ([DateTime]::UtcNow -lt $end) {
    Start-Sleep -Milliseconds $IntervalMs
    $x = Get-MfSample $sampler
    Add-Content -LiteralPath $OutFile -Value (Format-MfSampleRow $x)
}
