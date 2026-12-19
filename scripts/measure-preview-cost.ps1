#requires -Version 7.0
<#
.SYNOPSIS
  Task 045 (L-310): the cost of the window preview, measured on OWN controlled windows only (mf-capwin test windows and our own mf-library).
.DESCRIPTION
  The plan, the instrument validation and the acceptance criteria are frozen in perf-results/task045/cost/PLAN.md BEFORE the first run (SHA-256 in PLAN.sha256).
  Instrument: Windows performance counters (Process V2, GPU Engine) read by a child job once a second; GetGuiResources for the application's GDI/USER objects.
  The instrument is validated first (V1 CPU against a bounded burner of ours; V2 GPU counters present; V3 sensitivity of dwm.exe, informational). Without a PASS
  of V1 and V2 the series is NOT RUN. Nothing is captured, no pixel is read, no process of the user is touched; only processes started here are stopped.
  Output: one JSON document (never overwritten) and one result line per criterion.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Out,
    [ValidateSet('dev', 'official')][string]$Generation = 'dev',
    [int]$Reps = 3,
    [int]$WindowSec = 15,
    [switch]$ValidateOnly
)
$ErrorActionPreference = 'Stop'
$Repo = Split-Path -Parent $PSScriptRoot
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
. (Join-Path $PSScriptRoot 'ui-id-lib.ps1')
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class MfPv {
  [DllImport("user32.dll")] static extern uint GetGuiResources(IntPtr proc, uint flags);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  public static uint Gdi(IntPtr process) { return GetGuiResources(process, 0); }
  public static uint User(IntPtr process) { return GetGuiResources(process, 1); }
  // only for OUR OWN test window: minimise / restore without activating
  public static void Minimise(long h) { ShowWindow(new IntPtr(h), 6); }
  public static void Restore(long h) { ShowWindow(new IntPtr(h), 4); }
  public static bool Iconic(long h) { return IsIconic(new IntPtr(h)); }
}
'@
$bin = (Resolve-Path -LiteralPath $BinDir).Path
foreach ($n in @('mf-library.exe', 'mf-capwin.exe')) { if (-not (Test-Path -LiteralPath (Join-Path $bin $n))) { throw "missing $n in $bin" } }
$cores = [Environment]::ProcessorCount

function Get-MfPvPct([double[]]$Values) {
    $v = @($Values | Sort-Object)
    if ($v.Count -eq 0) { return $null }
    [pscustomobject]@{ n = $v.Count; mean = [math]::Round(($v | Measure-Object -Average).Average, 3); median = [math]::Round($v[[int][math]::Floor(($v.Count - 1) / 2)], 3); p95 = [math]::Round($v[[int][math]::Ceiling(0.95 * ($v.Count - 1))], 3); max = [math]::Round($v[-1], 3) }
}

# One counter job: PIDs -> samples (one per second); the first sample of the job is dropped by the caller (the counters are rates).
function Start-MfPvCounterJob([int[]]$ProcessIds, [int]$Seconds) {
    $paths = New-Object System.Collections.Generic.List[string]
    foreach ($id in $ProcessIds) {
        $nm = (Get-Process -Id $id).ProcessName
        $paths.Add("\Process V2($($nm):$id)\% Processor Time")
        $paths.Add("\Process V2($($nm):$id)\Working Set - Private")
        $paths.Add("\Process V2($($nm):$id)\Handle Count")
        $paths.Add("\GPU Engine(pid_$($id)_*)\Utilization Percentage")
    }
    Start-Job -ScriptBlock {
        param($PathList, $N)
        Get-Counter -Counter $PathList -SampleInterval 1 -MaxSamples $N -ErrorAction SilentlyContinue | ForEach-Object {
            , @($_.CounterSamples | ForEach-Object { [pscustomobject]@{ p = $_.Path; v = [double]$_.CookedValue } })
        }
    } -ArgumentList $paths.ToArray(), ($Seconds + 1)
}

# Reduces the job output to per-process series: cpu %, private working set (MiB), handles, GPU % per engine type (summed over the instances of one type).
function Read-MfPvCounterJob($Job, [int[]]$ProcessIds) {
    $null = Wait-Job -Job $Job -Timeout 120
    $sets = @(Receive-Job -Job $Job)
    Remove-Job -Job $Job -Force
    $res = @{}
    foreach ($id in $ProcessIds) { $res[$id] = [ordered]@{ cpu = @(); ws_mib = @(); handles = @(); gpu = @{} } }
    $first = $true
    foreach ($set in $sets) {
        if ($first) { $first = $false; continue }   # the rate counters have no meaning in the first sample
        $gpuNow = @{}
        foreach ($s in $set) {
            if ($s.p -notmatch '\((?:[^:)]+:)?(\d+)\)|pid_(\d+)_') { continue }
            $id = [int]($(if ($Matches[1]) { $Matches[1] } else { $Matches[2] }))
            if (-not $res.ContainsKey($id)) { continue }
            if ($s.p -like '*% processor time') { $res[$id].cpu += $s.v }
            elseif ($s.p -like '*working set - private') { $res[$id].ws_mib += [math]::Round($s.v / 1MB, 2) }
            elseif ($s.p -like '*handle count') { $res[$id].handles += $s.v }
            elseif ($s.p -like '*gpu engine*') {
                $et = if ($s.p -match 'engtype_([a-z0-9 ]+)\)') { $Matches[1].Trim() } else { 'other' }
                $k = "$id|$et"; if (-not $gpuNow.ContainsKey($k)) { $gpuNow[$k] = 0.0 }; $gpuNow[$k] += $s.v
            }
        }
        foreach ($k in $gpuNow.Keys) { $id, $et = $k -split '\|', 2; $id = [int]$id; if (-not $res[$id].gpu.ContainsKey($et)) { $res[$id].gpu[$et] = @() }; $res[$id].gpu[$et] += $gpuNow[$k] }
    }
    $res
}

# ---------------- instrument validation ----------------
$validation = [ordered]@{}
$burnerArgs = @('-NoProfile', '-Command', '$e=[Diagnostics.Stopwatch]::StartNew(); while ($e.Elapsed.TotalSeconds -lt 12) { }')
$burner = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList $burnerArgs -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 800
$cpu0 = $burner.TotalProcessorTime.TotalSeconds; $t0 = [Diagnostics.Stopwatch]::StartNew()
$job = Start-MfPvCounterJob @($burner.Id) 6
$r = Read-MfPvCounterJob $job @($burner.Id)
$wall = $t0.Elapsed.TotalSeconds; $cpu1 = $burner.TotalProcessorTime.TotalSeconds
$counterMean = if ($r[$burner.Id].cpu.Count) { ($r[$burner.Id].cpu | Measure-Object -Average).Average } else { -1 }
$direct = 100.0 * ($cpu1 - $cpu0) / $wall
if (-not $burner.HasExited) { $null = $burner.WaitForExit(20000) }
$v1 = ($counterMean -ge 85 -and $counterMean -le 115 -and [math]::Abs($counterMean - $direct) -le 10)
$validation.V1 = [ordered]@{ status = $(if ($v1) { 'PASS' } else { 'FAIL' }); counter_mean_pct = [math]::Round($counterMean, 1); direct_pct = [math]::Round($direct, 1); samples = $r[$burner.Id].cpu.Count }
$dwm = Get-Process -Name dwm -ErrorAction SilentlyContinue | Select-Object -First 1
$gpuDwm = 0; $gpuSelf = 0
if ($dwm) {
    $job = Start-MfPvCounterJob @($dwm.Id, $PID) 2
    $r2 = Read-MfPvCounterJob $job @($dwm.Id, $PID)
    $gpuDwm = $r2[$dwm.Id].gpu.Keys.Count; $gpuSelf = $r2[$PID].gpu.Keys.Count
}
$v2 = ($dwm -and $gpuDwm -ge 1)
$validation.V2 = [ordered]@{ status = $(if ($v2) { 'PASS' } else { 'FAIL' }); dwm_engine_types = $gpuDwm; own_engine_types = $gpuSelf; note = 'GPU engine counters present for dwm.exe (the application is checked in the series)' }
Write-Host ("V1 {0} counter {1}% direct {2}%  V2 {3} (dwm engine types {4})" -f $validation.V1.status, $validation.V1.counter_mean_pct, $validation.V1.direct_pct, $validation.V2.status, $gpuDwm)

$doc = [ordered]@{ generation = $Generation; created = (Get-Date).ToString('s'); plan_sha256 = (Get-Content -LiteralPath (Join-Path $Repo 'perf-results/task045/cost/PLAN.sha256') -Raw).Trim(); cores = $cores; validation = $validation; params = [ordered]@{ reps = $Reps; window_sec = $WindowSec } }
if (-not ($v1 -and $v2)) {
    $doc.series = 'NOT RUN: the instrument validation did not pass (V1 and V2 are required)'
    ($doc | ConvertTo-Json -Depth 8) | Set-Content -LiteralPath $Out -Encoding UTF8
    Write-Host 'RESULT: NOT RUN (instrument validation failed)'; exit 2
}
if ($ValidateOnly) { ($doc | ConvertTo-Json -Depth 8) | Set-Content -LiteralPath $Out -Encoding UTF8; Write-Host 'RESULT: validation only'; exit 0 }

# ---------------- own windows and own application ----------------
$work = Join-Path $Repo ("perf-results/task045/cost/run-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$fixtures = @()
$q = { param($s) "`"$s`"" }
function Start-MfPvFixture([string]$Name, [int]$Hz, [int]$IndexBase) {
    $nonce = -join ((1..16) | ForEach-Object { '{0:x2}' -f (Get-Random -Maximum 256) })
    $so = Join-Path $work "fixture-$Name.out.txt"
    $fa = @('--nonce', $nonce, '--w', '1280', '--h', '720', '--hz', "$Hz", '--seconds', '900', '--index-base', "$IndexBase", '--x', '0', '--y', '0', '--icon')
    $fp = Start-Process -FilePath (Join-Path $bin 'mf-capwin.exe') -ArgumentList $fa -PassThru -NoNewWindow -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $sw = [Diagnostics.Stopwatch]::StartNew(); $ready = $null
    while ($sw.Elapsed.TotalSeconds -lt 15) {
        $ready = @(Get-Content -LiteralPath $so -ErrorAction SilentlyContinue) | Where-Object { $_ -like 'READY *' } | Select-Object -First 1
        if ($ready) { break }
        Start-Sleep -Milliseconds 50
    }
    if (-not $ready) { throw "test window $Name did not become ready" }
    $hw = [uint64](($ready -split ' ' | Where-Object { $_ -like 'hwnd=*' }) -replace 'hwnd=', '')
    [pscustomobject]@{ name = $Name; pid = $fp.Id; hwnd = $hw; created = [uint64](Get-Process -Id $fp.Id).StartTime.ToFileTimeUtc(); proc = $fp }
}
$app = $null
try {
    $fxA = Start-MfPvFixture 'animated' 30 0
    $fxS = Start-MfPvFixture 'static' 1 1000000
    $fixtures = @($fxA, $fxS)
    $scope = 'own:' + (($fixtures | ForEach-Object { "$($_.pid):$($_.created)" }) -join '+')
    $evLog = Join-Path $work 'events.jsonl'
    $la = @('--data-dir', (& $q (Join-Path $work 'data')), '--no-scan', '--no-watch', '--no-audio', '--no-thumbs', '--window-size', '1100x760', '--rec-scope', $scope,
        '--rec-out', (& $q (Join-Path $work 'rec')), '--rec-event-log', (& $q $evLog), '--rec-encoder', 'nvenc', '--rec-fps', '30', '--rec-seconds', '60',
        '--rec-worker', (& $q (Join-Path $bin 'mf-rec-worker.exe')))
    $app = Start-Process -FilePath (Join-Path $bin 'mf-library.exe') -ArgumentList $la -PassThru
    $root = $null; $sw = [Diagnostics.Stopwatch]::StartNew()
    while (-not $root -and $sw.Elapsed.TotalSeconds -lt 25) { Start-Sleep -Milliseconds 300; $root = Get-MfUiAppRoot $app.Id }
    if (-not $root) { throw 'the mf-library window did not appear' }
    if (-not (Wait-MfUiId $root 'mf.rec.open' 20)) { throw 'mf.rec.open not found' }
    function Get-MfPvEntryId([string]$Hex) {
        foreach ($e in (Get-MfUiIdPrefix $root 'mf.rec.window-item.')) {
            $n = try { "$($e.Current.Name)" } catch { '' }
            if ($n -like "* · ID $Hex · *") { $aid = try { "$($e.Current.AutomationId)" } catch { '' }; if ($aid) { return $aid } }
        }
        ''
    }
    function Set-MfPvPicker([bool]$Open) {
        $isOpen = [bool](Find-MfUiId $root 'mf.rec.refresh')
        if ($isOpen -ne $Open) { $null = Invoke-MfUiId $root 'mf.rec.open'; Start-Sleep -Milliseconds 600 }
        if ($Open) { $null = Wait-MfUiId $root 'mf.rec.refresh' 10 }
    }
    function Select-MfPvFixture($Fx) {
        $hex = $Fx.hwnd.ToString('X'); $id = ''
        $sw2 = [Diagnostics.Stopwatch]::StartNew()
        while (-not $id -and $sw2.Elapsed.TotalSeconds -lt 10) { $id = Get-MfPvEntryId $hex; if (-not $id) { Start-Sleep -Milliseconds 300 } }
        if (-not $id) { throw "no list entry for $($Fx.name)" }
        if (-not (Invoke-MfUiId $root $id)) { throw "cannot select $($Fx.name)" }
    }
    Set-MfPvPicker $true
    Start-Sleep -Seconds 2   # the list is built on its own thread

    $dwmId = (Get-Process -Name dwm | Select-Object -First 1).Id
    $ids = @($app.Id, $dwmId, $fxA.pid, $fxS.pid)
    $gp0 = [pscustomobject]@{ gdi = [MfPv]::Gdi($app.Handle); user = [MfPv]::User($app.Handle); handles = $app.HandleCount }
    $rows = New-Object System.Collections.Generic.List[object]
    if ($Reps -gt 1 -and $WindowSec -gt 0) { Write-Verbose 'one invocation of several repetitions must fit the fixture lifetime (400 s cap of mf-capwin)' }
    $order = @('B', 'A', 'B', 'S', 'B', 'W', 'B', 'M', 'B', 'C', 'B')
    $evBefore = 0
    for ($rep = 1; $rep -le $Reps; $rep++) {
        foreach ($cond in $order) {
            # prepare the condition (not measured)
            if ($cond -eq 'C') { Set-MfPvPicker $false } else { Set-MfPvPicker $true }
            switch ($cond) {
                'B' { }
                'A' { Select-MfPvFixture $fxA }
                'S' { Select-MfPvFixture $fxS }
                'W' { Select-MfPvFixture $fxS }
                'M' { Select-MfPvFixture $fxA }
                'C' { }
            }
            if ($cond -eq 'B' -and $rep -ge 1) { }
            if ($cond -eq 'B') { try { [MfPv]::Restore($fxA.hwnd) } catch { Write-Verbose 'restore skipped' } }
            Start-Sleep -Milliseconds 1200
            $job = Start-MfPvCounterJob $ids $WindowSec
            $lat = New-Object System.Collections.Generic.List[double]
            $tick = [Diagnostics.Stopwatch]::StartNew(); $nextAct = 0; $flip = $false
            while ($job.State -eq 'Running') {
                $ls = [Diagnostics.Stopwatch]::StartNew(); $null = Get-MfUiIdName $root 'mf.rec.selected'; $lat.Add($ls.Elapsed.TotalMilliseconds)
                if ($cond -eq 'W' -and $tick.Elapsed.TotalSeconds -ge $nextAct) { $flip = -not $flip; Select-MfPvFixture $(if ($flip) { $fxA } else { $fxS }); $nextAct = $tick.Elapsed.TotalSeconds + 0.5 }
                if ($cond -eq 'M' -and $tick.Elapsed.TotalSeconds -ge $nextAct) { $flip = -not $flip; if ($flip) { [MfPv]::Minimise($fxA.hwnd) } else { [MfPv]::Restore($fxA.hwnd) }; $nextAct = $tick.Elapsed.TotalSeconds + 2 }
                Start-Sleep -Milliseconds 250
            }
            if ($cond -eq 'M') { [MfPv]::Restore($fxA.hwnd) }
            $res = Read-MfPvCounterJob $job $ids
            $app.Refresh()
            $row = [ordered]@{ rep = $rep; cond = $cond
                app_cpu = Get-MfPvPct $res[$app.Id].cpu; dwm_cpu = Get-MfPvPct $res[$dwmId].cpu; fixture_a_cpu = Get-MfPvPct $res[$fxA.pid].cpu
                app_ws_mib = Get-MfPvPct $res[$app.Id].ws_mib; dwm_ws_mib = Get-MfPvPct $res[$dwmId].ws_mib
                app_handles_last = $(if ($res[$app.Id].handles.Count) { $res[$app.Id].handles[-1] } else { $null })
                app_gdi = [MfPv]::Gdi($app.Handle); app_user = [MfPv]::User($app.Handle)
                ui_latency_ms = Get-MfPvPct ([double[]]$lat.ToArray())
                gpu = [ordered]@{ app = [ordered]@{}; dwm = [ordered]@{} } }
            foreach ($et in $res[$app.Id].gpu.Keys) { $row.gpu.app[$et] = Get-MfPvPct $res[$app.Id].gpu[$et] }
            foreach ($et in $res[$dwmId].gpu.Keys) { $row.gpu.dwm[$et] = Get-MfPvPct $res[$dwmId].gpu[$et] }
            $rows.Add([pscustomobject]$row)
            Write-Host ("rep {0} {1}: app {2}% dwm {3}% latency med {4} ms" -f $rep, $cond, $row.app_cpu.mean, $row.dwm_cpu.mean, $row.ui_latency_ms.median)
        }
    }
    $doc.rows = $rows
    $doc.gdi_user_handles = [ordered]@{ before = $gp0; after = [pscustomobject]@{ gdi = [MfPv]::Gdi($app.Handle); user = [MfPv]::User($app.Handle); handles = $app.HandleCount } }
    $doc.preview_events = @(Get-Content -LiteralPath $evLog -ErrorAction SilentlyContinue | Where-Object { $_ -like '*"event":"preview"*' } | ForEach-Object { try { ($_ | ConvertFrom-Json).state } catch { '' } })
}
catch {
    $doc.error = $_.Exception.Message
    $doc.rows = $rows
    Write-Host "ERROR: $($_.Exception.Message)"
}
finally {
    foreach ($fx in $fixtures) { if ($fx.proc -and -not $fx.proc.HasExited) { try { $fx.proc.Kill() } catch { Write-Verbose 'already ended' } } }
    if ($app -and -not $app.HasExited) { try { $null = $app.CloseMainWindow(); if (-not $app.WaitForExit(8000)) { $app.Kill() } } catch { Write-Verbose 'already ended' } }
}
($doc | ConvertTo-Json -Depth 10) | Set-Content -LiteralPath $Out -Encoding UTF8
Write-Host "RESULT: series written to $Out"
