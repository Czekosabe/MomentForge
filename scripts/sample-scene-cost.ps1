#requires -Version 7.0
# Task 055: read-only sampler of the scene comparison. Three process groups, kept apart: SCENE (our own test window, pattern mf-capwin*), APP (the root process: the
# application side of the test target = adapter + engine worker threads), KIDS (every descendant of the APP root: the history encoder and the export stages) - plus the
# WHOLE MACHINE: CPU, disk write bytes/s, dedicated GPU memory. GPU utilisation per ENGINE (3D, Copy, VideoEncode) per group; engines are never summed with one another.
# One row per ~1.2 s (the counter call takes about a second). Only reads; writes only its own CSV.
param([Parameter(Mandatory)][string]$AppPattern, [string]$ScenePattern = 'mf-capwin*', [Parameter(Mandatory)][string]$OutCsv, [int]$Seconds = 900, [int]$WaitForStartSeconds = 300)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'SilentlyContinue'
$deadline = (Get-Date).AddSeconds($WaitForStartSeconds)
$app = $null
while (-not $app -and (Get-Date) -lt $deadline) { $app = Get-Process | Where-Object { $_.ProcessName -like $AppPattern } | Select-Object -First 1; if (-not $app) { Start-Sleep -Milliseconds 500 } }
if (-not $app) { 'NO-APP' | Set-Content -LiteralPath "$OutCsv.err"; exit 2 }
$cols = 'unix_ms,machine_cpu_pct,machine_disk_write_mb_s,machine_gpumem_mb,scene_cpu_s,scene_ws_mb,scene_priv_mb,scene_3d,scene_copy,app_cpu_s,app_ws_mb,app_priv_mb,app_write_mb,app_3d,app_copy,kids_n,kids_cpu_s,kids_ws_mb,kids_write_mb,kids_3d,kids_copy,kids_enc,kids_dec'
$cols | Set-Content -LiteralPath $OutCsv
$maxKidCpu = @{}; $maxKidWrite = @{}
$end = (Get-Date).AddSeconds($Seconds)
function Get-MfEngine($samples, [int[]]$pids, [string]$type) {
  $sum = 0.0
  foreach ($s in $samples) { foreach ($p in $pids) { if ($s.InstanceName -like "pid_${p}_*" -and $s.InstanceName -like "*engtype_$type*") { $sum += $s.CookedValue } } }
  $sum
}
while ((Get-Date) -lt $end) {
  $t0 = Get-Date
  $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, WriteTransferCount
  $appNow = Get-Process -Id $app.Id
  if (-not $appNow) { break }
  # the scene is started by the test too, but it is NOT part of the application: its process (and anything below it) is kept out of KIDS
  $sceneNow = Get-Process | Where-Object { $_.ProcessName -like $ScenePattern } | Select-Object -First 1
  $seen = [System.Collections.Generic.HashSet[int]]::new(); [void]$seen.Add($app.Id); if ($sceneNow) { [void]$seen.Add($sceneNow.Id) }; $kids = [System.Collections.Generic.List[object]]::new()
  do { $added = $false; foreach ($pr in $all) { if ($seen.Contains([int]$pr.ParentProcessId) -and -not $seen.Contains([int]$pr.ProcessId)) { [void]$seen.Add([int]$pr.ProcessId); if (-not ($sceneNow -and [int]$pr.ParentProcessId -eq $sceneNow.Id)) { $kids.Add($pr) }; $added = $true } } } while ($added)
  $kidWs = 0.0
  foreach ($k in $kids) { $pr = Get-Process -Id ([int]$k.ProcessId); if ($pr) { $maxKidCpu[[int]$k.ProcessId] = $pr.TotalProcessorTime.TotalSeconds; $kidWs += $pr.WorkingSet64 / 1MB }; $maxKidWrite[[int]$k.ProcessId] = [double]$k.WriteTransferCount / 1MB }
  $kidCpu = if ($maxKidCpu.Count) { ($maxKidCpu.Values | Measure-Object -Sum).Sum } else { 0 }
  $kidWrite = if ($maxKidWrite.Count) { ($maxKidWrite.Values | Measure-Object -Sum).Sum } else { 0 }
  $appWrite = [double](($all | Where-Object { [int]$_.ProcessId -eq $app.Id }).WriteTransferCount) / 1MB
  $scene = Get-Process | Where-Object { $_.ProcessName -like $ScenePattern } | Select-Object -First 1
  $kidIds = @($kids | ForEach-Object { [int]$_.ProcessId })
  $mc = 0.0; $dw = 0.0; $gmem = 0.0; $eng = @()
  try {
    $cs = (Get-Counter -Counter @('\Processor(_Total)\% Processor Time', '\PhysicalDisk(_Total)\Disk Write Bytes/sec', '\GPU Adapter Memory(*)\Dedicated Usage', '\GPU Engine(*)\Utilization Percentage') -ErrorAction Stop).CounterSamples
    $mc = ($cs | Where-Object { $_.Path -like '*% processor time' }).CookedValue
    $dw = ($cs | Where-Object { $_.Path -like '*disk write bytes/sec' }).CookedValue / 1MB
    $gmem = ($cs | Where-Object { $_.Path -like '*gpu adapter memory*' } | Measure-Object CookedValue -Sum).Sum / 1MB
    $eng = @($cs | Where-Object { $_.Path -like '*gpu engine*' })
  } catch { }
  $sid = if ($scene) { @($scene.Id) } else { @(-1) }
  $row = [ordered]@{
    unix_ms = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds(); mc = $mc; dw = $dw; gm = $gmem
    scpu = if ($scene) { $scene.TotalProcessorTime.TotalSeconds } else { 0 }; sws = if ($scene) { $scene.WorkingSet64 / 1MB } else { 0 }; spr = if ($scene) { $scene.PrivateMemorySize64 / 1MB } else { 0 }
    s3 = (Get-MfEngine $eng $sid '3D'); sc = (Get-MfEngine $eng $sid 'Copy')
    acpu = $appNow.TotalProcessorTime.TotalSeconds; aws = $appNow.WorkingSet64 / 1MB; apr = $appNow.PrivateMemorySize64 / 1MB; aw = $appWrite
    a3 = (Get-MfEngine $eng @($app.Id) '3D'); ac = (Get-MfEngine $eng @($app.Id) 'Copy')
    kn = $kids.Count; kcpu = $kidCpu; kws = $kidWs; kw = $kidWrite
    k3 = (Get-MfEngine $eng $kidIds '3D'); kc = (Get-MfEngine $eng $kidIds 'Copy'); ke = (Get-MfEngine $eng $kidIds 'VideoEncode'); kd = (Get-MfEngine $eng $kidIds 'VideoDecode')
  }
  ($row.Values | ForEach-Object { if ($_ -is [double]) { $_.ToString('F2', [Globalization.CultureInfo]::InvariantCulture) } else { "$_" } }) -join ',' | Add-Content -LiteralPath $OutCsv
  $sleep = 1000 - [int]((Get-Date) - $t0).TotalMilliseconds
  if ($sleep -gt 0) { Start-Sleep -Milliseconds $sleep }
}
