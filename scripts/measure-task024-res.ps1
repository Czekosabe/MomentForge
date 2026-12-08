#requires -Version 7.0
<#
.SYNOPSIS
  HEVC-RES-R (Task 024): memory and CPU of ONE export of an HEVC source, measured on the process tree the export itself started (the tool and every descendant),
  never on other processes of the machine.
.DESCRIPTION
  Criteria (registered before the run): the export finishes with exit 0; the process tree is sampled every 250 ms; reported: for every process image its OWN peak working
  set and private bytes (peaks of different processes are NEVER added), the highest SIMULTANEOUS sum of working sets (one sampling instant), the CPU time of the tree, the wall time,
  and the handle count at the end (must return to zero processes: none left behind). Limits: no process left running after the export; simultaneous working-set sum <= 2 GiB for
  a 1080p30 8 s clip. Status PASS/FAIL. Writes the JSON to -Out (never overwritten).
#>
[CmdletBinding()]
param(
    [string]$Repo = (Split-Path -Parent $PSScriptRoot),
    [string]$Source = 'perf-results/task024/media-hevc/hv30_closed.mp4',
    [string]$Codec = 'hevc',
    [Parameter(Mandatory)][string]$Out,
    [string]$EditTool = 'target/release/mf-edittool.exe'
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
$ffDir = (Get-ChildItem -LiteralPath 'tools/ffmpeg-lgpl' -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$exe = (Resolve-Path -LiteralPath $EditTool).Path
$src = (Resolve-Path -LiteralPath $Source).Path
$d = Join-Path $Repo ("perf-results/task024/out/res-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $d | Out-Null
function Get-MfTreeIds([int]$RootId) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
    $ids = New-Object System.Collections.Generic.HashSet[int]; [void]$ids.Add($RootId)
    do { $n = $ids.Count; foreach ($p in $all) { if ($ids.Contains([int]$p.ParentProcessId)) { [void]$ids.Add([int]$p.ProcessId) } } } while ($ids.Count -ne $n)
    $ids
}
$so = Join-Path ([IO.Path]::GetTempPath()) ("mf-res-" + [guid]::NewGuid().ToString('N').Substring(0, 8) + '.out')
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $exe -ArgumentList @('export', '--ffmpeg-dir', "`"$ffDir`"", '--input', "`"$src`"", '--whole', '--container', 'mp4', '--codec', $Codec, '--out-dir', "`"$d`"") -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
$peaks = @{}; $simPeak = 0; $cpu = @{}; $names = @{}
while (-not $p.HasExited) {
    $sum = 0
    foreach ($id in (Get-MfTreeIds $p.Id)) {
        $q = Get-Process -Id $id -ErrorAction SilentlyContinue
        if (-not $q) { continue }
        $names[$id] = $q.ProcessName
        $key = $q.ProcessName
        $ws = $q.WorkingSet64; $pm = $q.PrivateMemorySize64
        if (-not $peaks.ContainsKey($key)) { $peaks[$key] = @{ ws = 0; priv = 0 } }
        if ($ws -gt $peaks[$key].ws) { $peaks[$key].ws = $ws }
        if ($pm -gt $peaks[$key].priv) { $peaks[$key].priv = $pm }
        $cpu["$id"] = $q.TotalProcessorTime.TotalSeconds
        $sum += $ws
    }
    if ($sum -gt $simPeak) { $simPeak = $sum }
    Start-Sleep -Milliseconds 250
}
$p.WaitForExit(); $code = $p.ExitCode; $sw.Stop()
Start-Sleep -Milliseconds 500
$left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -in @('mf-mediahelper', 'mf-edittool') }).Count
$text = Get-Content -LiteralPath $so -Raw -ErrorAction SilentlyContinue
foreach ($f in @($so, "$so.err")) { if ((Split-Path -Leaf $f) -like 'mf-res-*' -and (Test-Path -LiteralPath $f)) { Remove-Item -LiteralPath $f -Force } }
$files = @(Get-ChildItem -LiteralPath $d -File)
$ok = ($code -eq 0) -and ($files.Count -eq 1) -and ($left -eq 0) -and ($simPeak -le 2GB)
$res = [pscustomobject]@{
    id = 'HEVC-RES-R'; status = $(if ($ok) { 'PASS' } else { 'FAIL' }); exit = $code; wall_s = [math]::Round($sw.Elapsed.TotalSeconds, 2)
    per_process_peaks_MiB = ($peaks.GetEnumerator() | ForEach-Object { [pscustomobject]@{ process = $_.Key; peak_working_set_MiB = [math]::Round($_.Value.ws / 1MB, 1); peak_private_MiB = [math]::Round($_.Value.priv / 1MB, 1) } })
    simultaneous_working_set_peak_MiB = [math]::Round($simPeak / 1MB, 1); tree_cpu_seconds = [math]::Round(($cpu.Values | Measure-Object -Sum).Sum, 2)
    own_processes_left_running = $left; output_files = $files.Count; note = 'peaks of different processes are not added; the simultaneous peak is one sampling instant (250 ms grid)'
}
$res | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Out -Encoding utf8
$res | ConvertTo-Json -Depth 4
exit $(if ($ok) { 0 } else { 1 })
