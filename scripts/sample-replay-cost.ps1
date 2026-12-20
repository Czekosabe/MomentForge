#requires -Version 7.0
# Read-only sampler of the cost of a test process tree (Task 051; also the sampler of the 8 h trial plan). Every second: for the ROOT process (the app side: UI-less test process = app + engine worker threads +
# generator) and for its CHILDREN (encoder / export stages = ffmpeg) separately: CPU seconds, working set, I/O bytes; GPU engine utilisation of the whole tree (3D, Copy,
# VideoEncode, VideoDecode) and its dedicated GPU memory. One CSV row per sample.
param([Parameter(Mandatory)][string]$RootNamePattern, [Parameter(Mandatory)][string]$OutCsv, [int]$Seconds = 600, [int]$WaitForStartSeconds = 900)
Set-StrictMode -Version Latest
$deadline = (Get-Date).AddSeconds($WaitForStartSeconds)
$root = $null
while (-not $root -and (Get-Date) -lt $deadline) {
  $root = Get-Process | Where-Object { $_.ProcessName -like $RootNamePattern } | Select-Object -First 1
  if (-not $root) { Start-Sleep -Milliseconds 500 }
}
if (-not $root) { 'NO-ROOT' | Set-Content -LiteralPath "$OutCsv.err"; exit 2 }
"t_ms,children,cpu_root_s,cpu_child_s,ws_root_mb,ws_child_mb,read_root_mb,read_child_mb,write_root_mb,write_child_mb,gpu3d,gpucopy,gpuenc,gpudec,gpumem_mb,handles_root" | Set-Content -LiteralPath $OutCsv
$rootId = $root.Id
$maxChildCpu = @{}
$endAt = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $endAt) {
  $t0 = Get-Date
  $all = Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,ReadTransferCount,WriteTransferCount
  $r = $all | Where-Object { [int]$_.ProcessId -eq $rootId }
  if (-not $r) { break }
  # every DESCENDANT of the root (children, grandchildren: the encoder of a recording worker is a grandchild of the driver)
  $seen = [System.Collections.Generic.HashSet[int]]::new(); [void]$seen.Add($rootId)
  $kids = [System.Collections.Generic.List[object]]::new()
  do { $added = $false; foreach ($pr in $all) { if ($seen.Contains([int]$pr.ParentProcessId) -and -not $seen.Contains([int]$pr.ProcessId)) { [void]$seen.Add([int]$pr.ProcessId); $kids.Add($pr); $added = $true } } } while ($added)
  $cpuRoot = (Get-Process -Id $rootId -ErrorAction SilentlyContinue).TotalProcessorTime.TotalSeconds
  $wsRoot = (Get-Process -Id $rootId -ErrorAction SilentlyContinue).WorkingSet64 / 1MB
  $handles = (Get-Process -Id $rootId -ErrorAction SilentlyContinue).HandleCount
  # CPU of children: finished children are lost between samples, so keep the last value seen of each child pid and sum them (monotonic)
  $wsKid = 0.0
  foreach ($k in $kids) { $pr = Get-Process -Id ([int]$k.ProcessId) -ErrorAction SilentlyContinue; if ($pr) { $maxChildCpu[[int]$k.ProcessId] = $pr.TotalProcessorTime.TotalSeconds; $wsKid += $pr.WorkingSet64 / 1MB } }
  $cpuKid = ($maxChildCpu.Values | Measure-Object -Sum).Sum
  $rdRoot = [double]$r.ReadTransferCount / 1MB; $wrRoot = [double]$r.WriteTransferCount / 1MB
  $rdKid = 0.0; $wrKid = 0.0
  foreach ($k in $kids) { $rdKid += [double]$k.ReadTransferCount / 1MB; $wrKid += [double]$k.WriteTransferCount / 1MB }
  $pids = @($rootId) + @($kids | ForEach-Object { [int]$_.ProcessId })
  $g = @{ '3D' = 0.0; 'Copy' = 0.0; 'VideoEncode' = 0.0; 'VideoDecode' = 0.0 }; $gm = 0.0
  try {
    # ONE call for both counters: the call itself takes about one sample interval (1 s), so the period of the loop is about 1-1.5 s
    $both = (Get-Counter -Counter @('\GPU Engine(*)\Utilization Percentage', '\GPU Process Memory(*)\Dedicated Usage') -ErrorAction Stop).CounterSamples
    $eng = @($both | Where-Object { $_.Path -like '*gpu engine*' })
    foreach ($s in $eng) { foreach ($p in $pids) { if ($s.InstanceName -like "pid_${p}_*") { foreach ($key in @($g.Keys)) { if ($s.InstanceName -like "*engtype_$key*") { $g[$key] += $s.CookedValue } } } } }
    $mem = @($both | Where-Object { $_.Path -like '*gpu process memory*' })
    foreach ($s in $mem) { foreach ($p in $pids) { if ($s.InstanceName -like "pid_${p}_*") { $gm += $s.CookedValue / 1MB } } }
  } catch { }
  $ms = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  "{0},{1},{2:F2},{3:F2},{4:F0},{5:F0},{6:F1},{7:F1},{8:F1},{9:F1},{10:F1},{11:F1},{12:F1},{13:F1},{14:F0},{15}" -f $ms, $kids.Count, $cpuRoot, $cpuKid, $wsRoot, $wsKid, $rdRoot, $rdKid, $wrRoot, $wrKid, $g['3D'], $g['Copy'], $g['VideoEncode'], $g['VideoDecode'], $gm, $handles | Add-Content -LiteralPath $OutCsv
  $sleep = 1000 - [int]((Get-Date) - $t0).TotalMilliseconds
  if ($sleep -gt 0) { Start-Sleep -Milliseconds $sleep }
}
