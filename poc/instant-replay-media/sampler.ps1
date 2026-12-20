#requires -Version 7.0
# Task 047 performance sampler (outside the product). Samples counters of ONE own process once per second and writes "unix_ms,counter,instance,value" rows.
# -Validate: self-test against a known CPU burner (own child process, ends by itself after 8 s) instead of sampling a target.
[CmdletBinding()]
param([int]$TargetPid = 0, [string]$ProcName = 'ffmpeg', [string]$Out, [int]$Seconds = 60, [switch]$Validate)
$ErrorActionPreference = 'Stop'
function Get-MfEpochMs { [int64]([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()) }
if ($Validate) {
    $burner = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList '-NoProfile', '-NonInteractive', '-Command', '$e=(Get-Date).AddSeconds(9); while((Get-Date) -lt $e){}' -PassThru -WindowStyle Hidden
    $TargetPid = $burner.Id; $ProcName = 'pwsh'; $Seconds = 8
}
$inst = '{0}:{1}' -f $ProcName, $TargetPid
$paths = @(
    "\Process V2($inst)\% Processor Time",
    "\Process V2($inst)\Working Set - Private",
    "\Process V2($inst)\IO Write Bytes/sec",
    "\GPU Engine(pid_${TargetPid}_*)\Utilization Percentage",
    "\GPU Process Memory(pid_${TargetPid}_*)\Dedicated Usage",
    '\Processor Information(_Total)\% Processor Time',
    '\Memory\Available MBytes',
    '\PhysicalDisk(_Total)\Disk Write Bytes/sec',
    '\GPU Engine(*engtype_VideoEncode)\Utilization Percentage',
    '\GPU Engine(*engtype_3D)\Utilization Percentage',
    '\GPU Engine(*engtype_Copy)\Utilization Percentage')
$rows = [System.Collections.Generic.List[string]]::new()
$direct0 = $null; $wall0 = $null
$end = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $end) {
    $t = Get-MfEpochMs
    try {
        $s = Get-Counter -Counter $paths -ErrorAction SilentlyContinue
        foreach ($c in $s.CounterSamples) {
            $path = $c.Path -replace '^\\\\[^\\]+', ''
            $rows.Add(('{0},{1},{2},{3}' -f $t, ($path -replace ',', ';'), ($c.InstanceName -replace ',', ';'), [math]::Round($c.CookedValue, 3)))
        }
    } catch { $rows.Add(('{0},ERROR,,{1}' -f $t, ($_.Exception.Message -replace '[,\r\n]', ' '))) }
    if ($Validate) {
        try { $p = Get-Process -Id $TargetPid -ErrorAction Stop; if ($null -eq $direct0) { $direct0 = $p.TotalProcessorTime.TotalSeconds; $wall0 = Get-Date } } catch { }
    }
}
if ($Validate) {
    $p = Get-Process -Id $TargetPid -ErrorAction SilentlyContinue
    $direct = if ($p) { ($p.TotalProcessorTime.TotalSeconds - $direct0) / ((Get-Date) - $wall0).TotalSeconds * 100 } else { -1 }
    $rows.Add(('{0},VALIDATE_DIRECT_CPU_PERCENT_OF_ONE_CORE,,{1}' -f (Get-MfEpochMs), [math]::Round($direct, 2)))
    if ($p) { Stop-Process -Id $TargetPid -Force }
}
[System.IO.File]::WriteAllLines($Out, $rows)
