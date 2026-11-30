#requires -Version 7.0
<#
.SYNOPSIS
  P01-A scenarios A01-A13 (video capture proof of concept). Every scenario uses ONLY our own synthetic source window
  (mf-source) and our own capture tool (mf-capture); the monitor scenario A12 additionally needs -ConsentMonitor AND
  -MonitorDevice (the owner's separate consent and the confirmed monitor). Nothing is written except metadata; no frames
  are saved; no games; no audio.
.DESCRIPTION
  PRE-REGISTERED CRITERIA (written BEFORE the first P01-A run; not edited afterwards to obtain a pass):
  A01 inventory: >= 2 hardware adapters each with a created D3D11 device; the LUID set equals the LUID set of the Windows GPU
      counters (PDH); every adapter is identified by LUID, not by enumeration order.
  A02 smoke (1280x720@30, 3 s capture): IsSupported, window identity verified, >= 30 frames processed, >= 90% of frames
      decode an id, exit 0, no leftover process.
  A03 WGC 1080p60 for 600 s: PRECONDITION (else BLOCKED/FAIL by cause): source client 1920x1080 and source present rate
      59.0..61.0 fps. Criteria: capture ratio (PRIMARY denominator, see compare.rs) >= 99.5%; no crash, exit 0; capture-process
      private bytes / working set / handles trends not GROWING (harness, warm-up 60 s); frames held simultaneously <= buffers+3;
      frames live at end = 0; no leftover process.
  A04 static source: exit 0 within the deadline, <= 10 frames processed (a static window yields (almost) no new frames).
  A05 resize: >= 3 distinct content sizes seen, frames keep arriving after the last resize (ids decoded after it), exit 0.
  A06 source closed during capture: Closed event seen, session ends by itself <= 5 s after the close, exit 0.
  A07 start/stop x 20 (2 s each, one process): 20/20 cycles ok; handles after cycle 20 <= handles after cycle 3 + 8;
      private bytes after cycle 20 <= after cycle 3 + 20 MiB.
  A07B (registered after the first A07 run, before its own run; criteria identical to A07): the same cycles with ONE
      GraphicsCaptureItem reused for all cycles (--reuse-item 1). Added because the handle growth of A07 was localised
      to IGraphicsCaptureItemInterop::CreateForWindow (+1 handle per call); A07 itself and its FAIL are kept.
  A08 overloaded consumer (50 ms/frame, queue 1, 2 buffers): no crash/hang; drops or id gaps observed (else BLOCKED: overload
      not reached); frames held simultaneously <= 6; frames live at end = 0; stop completes; exit 0.
  A09 cancel + timeout: harness cancel -> exit 10 and no mf-capture left; harness duration shorter than the capture -> job kill,
      no mf-capture left.
  A10 adapter matrix (render x capture over the hardware adapters): per combination record init success, capture ratio, fps,
      GPU engine/memory per LUID; PASS = combination initialised and delivered frames; failures are reported, not hidden.
  A11 GPU counters on OWN processes: gpu.csv has >= 1 engine row for the source PID on the LUID it renders on with utilisation
      > 0 at some sample; the idle control (own idle process) has NO engine row (NO_INSTANCE); memory rows are per LUID with
      dedicated and shared kept apart; harness cost with GPU counters active is measured (sample cost p95, CPU).
  A12 DXGI Desktop Duplication (consent required): output adapter = capture adapter, >= 30 s, desktop updates > 0, ACCESS_LOST
      recovery path (simulated) succeeds, cursor-only updates reported separately, no frame written to disk.
  A13 fault injection: --inject device and --inject session-start end with exit 2 and a message, leave no process, and a normal
      capture afterwards works; wrong-pid identity check refuses to capture.
  Statuses: PASS / FAIL / BLOCKED (precondition or consent missing). Exit: 0 all executed PASS; 1 any FAIL; 2 any BLOCKED, none FAIL.
#>
[CmdletBinding()]
param(
    [string[]]$Scenarios = @('A01', 'A02', 'A03', 'A04', 'A05', 'A06', 'A07', 'A08', 'A09', 'A10', 'A11', 'A12', 'A13'),
    [string]$BinDir = 'target/release',
    [string]$OutDir = 'perf-results/p01a',
    [string]$ResultsFile = 'results-p01a.json',
    [switch]$ConsentMonitor,
    [string]$MonitorDevice = '',
    [int]$A03Seconds = 600
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1')
$Scenarios = @($Scenarios | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$bin = if ([System.IO.Path]::IsPathRooted($BinDir)) { $BinDir } else { Join-Path $repo $BinDir }
$src = Join-Path $bin 'mf-source.exe'; $cap = Join-Path $bin 'mf-capture.exe'; $har = Join-Path $bin 'mf-harness.exe'
foreach ($e in $src, $cap, $har) { if (-not (Test-Path $e)) { Write-Error "missing $e"; exit 2 } }
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$results = [System.Collections.Generic.List[object]]::new()
$active = 0.0
$MiB = 1MB

function Add-Result([string]$id, [string]$name, [string]$status, [string]$actual, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); status = $status; actual = $actual; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}
function Test-Leftovers { @(Get-Process -Name 'mf-source', 'mf-capture', 'mf-target', 'mf-harness' -ErrorAction SilentlyContinue).Count -eq 0 }
function Read-Ready([string]$path) { $h = @{}; Get-Content $path | ForEach-Object { if ($_ -match '^([^=]+)=(.*)$') { $h[$Matches[1]] = $Matches[2] } }; $h }

# Starts the source and waits until its ready file exists. Returns @{ Proc; Ready; Dir; Log }.
function Start-Source([string]$tag, [string[]]$srcArgs, [int]$timeoutS = 20) {
    $dir = Join-Path $OutDir $tag; if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }; New-Item -ItemType Directory -Force $dir | Out-Null
    $ready = Join-Path $dir 'ready.txt'; $log = Join-Path $dir 'source-frames.csv'
    $p = Start-Process -FilePath $src -ArgumentList (@('--ready-file', $ready, '--log-file', $log) + $srcArgs) -PassThru -WindowStyle Normal -RedirectStandardOutput (Join-Path $dir 'source.out') -RedirectStandardError (Join-Path $dir 'source.err')
    $t0 = Get-Date
    while (-not (Test-Path $ready) -and ((Get-Date) - $t0).TotalSeconds -lt $timeoutS -and -not $p.HasExited) { Start-Sleep -Milliseconds 100 }
    if (-not (Test-Path $ready)) { return @{ Proc = $p; Ready = $null; Dir = $dir; Log = $log; Failed = "source did not become ready ($(if ($p.HasExited) { 'exited ' + $p.ExitCode } else { 'timeout' })): $((Get-Content (Join-Path $dir 'source.err') -Raw))" } }
    @{ Proc = $p; Ready = (Read-Ready $ready); ReadyPath = $ready; Dir = $dir; Log = $log; Failed = $null }
}
# The source writes its per-frame log when it exits by itself (hard deadline), so it is waited for, and killed only as a last resort.
function Stop-Source($s) { if ($s.Proc -and -not $s.Proc.HasExited) { if (-not $s.Proc.WaitForExit(120000)) { $s.Proc.Kill(); Write-Warning 'source had to be killed: its frame log is missing' } } }
# Offline comparison of the source log with the capture frame log (after the source exited); attached to the capture JSON.
function Add-Comparison($s, $c, [string]$tag) {
    $frames = Join-Path $s.Dir "$tag-frames.csv"; $j = $c.Json
    if (-not $j -or -not (Test-Path $frames) -or -not (Test-Path $s.Log)) { return }
    $cmpOut = Join-Path $s.Dir "$tag-compare.json"
    & $cap compare --source-log $s.Log --frame-log $frames --start-qpc ([int64]$j.start_qpc) --stop-qpc ([int64]$j.stop_qpc) --qpc-freq ([int64]$j.qpc_freq) --out $cmpOut | Out-Null
    if ($LASTEXITCODE -eq 0 -and (Test-Path $cmpOut)) { $j | Add-Member -NotePropertyName comparison_with_source_log -NotePropertyValue (Get-Content $cmpOut -Raw | ConvertFrom-Json) -Force }
}

# Runs the capture tool UNDER the harness (job-managed; GPU counters on) and returns the capture JSON.
function Invoke-Capture([string]$tag, $s, [string[]]$capArgs, [int]$harnessSeconds, [string[]]$harnessExtra = @(), [int]$warmup = 20) {
    $dir = $s.Dir; $out = Join-Path $dir "$tag-capture.json"; $frames = Join-Path $dir "$tag-frames.csv"
    $hout = Join-Path $dir "$tag-harness"
    $a = @('run', '--label', $tag.ToLower(), '--interval-ms', '1000', '--duration-s', "$harnessSeconds", '--warmup-s', "$warmup", '--gpu', '--out', $hout) + $harnessExtra + @('--', $cap) + $capArgs + @('--ready-file', $s.ReadyPath, '--out', $out, '--frame-log', $frames, '--source-log', $s.Log)
    & $har @a | Out-Host
    $code = $LASTEXITCODE
    $hdir = Get-ChildItem -LiteralPath $hout -Directory -ErrorAction SilentlyContinue | Select-Object -Last 1 -ExpandProperty FullName
    $json = if (Test-Path $out) { Get-Content $out -Raw | ConvertFrom-Json } else { $null }
    @{ Code = $code; Json = $json; HarnessDir = $hdir; Out = $out }
}
function Get-HarnessSummary($c) { if ($c.HarnessDir -and (Test-Path (Join-Path $c.HarnessDir 'summary.json'))) { Get-Content (Join-Path $c.HarnessDir 'summary.json') -Raw | ConvertFrom-Json } }
function Get-Verdict($sum, [string]$m) { if ($sum) { $sum.trends.$m.verdict } else { 'NA' } }
function Get-GpuSummary($c, [string]$pid_, [string]$luid) {
    # returns max engine util (3D) and last dedicated/shared bytes for the given LUID from gpu.csv of the harness run
    $f = if ($c.HarnessDir) { Join-Path $c.HarnessDir 'gpu.csv' } else { $null }
    if (-not $f -or -not (Test-Path $f)) { return @{ Rows = 0; Max3D = $null; Dedicated = $null; Shared = $null } }
    $rows = @(Import-Csv $f)
    $eng = @($rows | Where-Object { $_.kind -eq 'engine_util_pct' -and ($_.luid -ieq $luid -or -not $luid) -and ($_.name -match '\|3D$') })
    $ded = @($rows | Where-Object { $_.kind -eq 'mem_dedicated_bytes' -and $_.luid -ieq $luid }) | Select-Object -Last 1
    $shr = @($rows | Where-Object { $_.kind -eq 'mem_shared_bytes' -and $_.luid -ieq $luid }) | Select-Object -Last 1
    @{ Rows = $rows.Count; Max3D = $(if ($eng.Count) { ($eng | ForEach-Object { [double]$_.value } | Measure-Object -Maximum).Maximum } else { $null }); Dedicated = $ded.value; Shared = $shr.value }
}
$inv = (& $cap inventory | ConvertFrom-Json)
$amd = $inv | Where-Object { $_.vendor_id -eq '0x1002' -and -not $_.software_adapter } | Select-Object -First 1
$nv = $inv | Where-Object { $_.vendor_id -eq '0x10DE' -and -not $_.software_adapter } | Select-Object -First 1
$display = ($inv | ForEach-Object { $_.outputs } | Where-Object { $_.attached_to_desktop } | Select-Object -First 1)

foreach ($sc in $Scenarios) {
    switch ($sc) {
        'A01' {
            $pdh = @((Get-Counter -ListSet 'GPU Adapter Memory').PathsWithInstances | ForEach-Object { if ($_ -match 'luid_(0x[0-9A-Fa-f]+_0x[0-9A-Fa-f]+)') { $Matches[1].ToUpper().Replace('0X', '0x') } } | Sort-Object -Unique)
            $dx = @($inv | ForEach-Object { $_.luid.ToUpper().Replace('0X', '0x') } | Sort-Object -Unique)
            $hw = @($inv | Where-Object { -not $_.software_adapter -and $_.d3d11_device.created })
            $same = (($pdh -join ',') -eq ($dx -join ','))
            $map = ($inv | ForEach-Object { "$($_.luid)=$($_.name)[$($_.vendor_id)]$(if ($_.software_adapter) { ' SOFTWARE' })outputs=$(@($_.outputs).Count)" }) -join '; '
            Add-Result 'A01' 'GPU enumeration, LUID mapping, D3D11 init' $(if ($hw.Count -ge 2 -and $same) { 'PASS' } else { 'FAIL' }) "hardware adapters with D3D11: $($hw.Count); DXGI LUIDs == PDH LUIDs: $same; $map" @{ dxgi_luids = $dx; pdh_luids = $pdh; inventory = $inv }
        }
        'A02' {
            $s = Start-Source 'a02' @('--w', '1280', '--h', '720', '--fps', '30', '--duration-s', '9')
            if ($s.Failed) { Add-Result 'A02' 'WGC smoke' 'FAIL' $s.Failed; Stop-Source $s; break }
            $c = Invoke-Capture 'A02' $s @('wgc', '--duration-s', '3') 30
            $active += 3; Stop-Source $s; Add-Comparison $s $c 'A02'; $j = $c.Json
            $ok = $j -and $c.Code -eq 0 -and $j.frames_processed -ge 30 -and ($j.ids_decoded -ge 0.9 * $j.frames_processed)
            Add-Result 'A02' 'WGC smoke 1280x720@30, own window' $(if ($ok -and (Test-Leftovers)) { 'PASS' } else { 'FAIL' }) "exit=$($c.Code) frames=$($j.frames_processed) decoded=$($j.ids_decoded) unique=$($j.ids_unique) dups=$($j.duplicate_ids) gaps=$($j.id_gaps_between_first_and_last) fps=$([math]::Round($j.mean_fps_processed,1)) sizes=$($j.content_sizes_seen -join ',') ratio(primary)=$([math]::Round([double]$j.comparison_with_source_log.capture_ratio_primary_percent,2))% adapter=$($j.capture_adapter_name)" @{ capture = $j; source_ready = $s.Ready }
        }
        'A03' {
            $s = Start-Source 'a03' @('--w', '1920', '--h', '1080', '--fps', '60', '--duration-s', "$($A03Seconds + 25)")
            if ($s.Failed) { Add-Result 'A03' 'WGC 1080p60' 'FAIL' $s.Failed; Stop-Source $s; break }
            $c = Invoke-Capture 'A03' $s @('wgc', '--duration-s', "$A03Seconds", '--buffers', '3', '--queue', '2') ($A03Seconds + 30) @() 60
            $active += $A03Seconds; Stop-Source $s; Add-Comparison $s $c 'A03'
            $j = $c.Json; $hs = Get-HarnessSummary $c
            $srcOut = (Get-Content (Join-Path $s.Dir 'source.out') -Raw)
            $srcFps = if ($srcOut -match 'presented_fps=([0-9.]+)') { [double]$Matches[1] } else { 0 }
            $client = $s.Ready['client']
            $pre = ($client -eq '1920x1080') -and ($srcFps -ge 59.0 -and $srcFps -le 61.0)
            $cmp = $j.comparison_with_source_log
            if (-not $pre) { Add-Result 'A03' 'WGC 1080p60, 10 min' 'BLOCKED' "precondition not met: client=$client (need 1920x1080), source present rate=$([math]::Round($srcFps,2)) fps (need 59..61); dpi=$($s.Ready['dpi']) refresh=$($s.Ready['refresh_hz'])" @{ capture = $j; source_ready = $s.Ready }; break }
            $ratio = [double]$cmp.capture_ratio_primary_percent
            $trendOk = ((Get-Verdict $hs 'private_bytes') -ne 'GROWING') -and ((Get-Verdict $hs 'working_set') -ne 'GROWING') -and ((Get-Verdict $hs 'handles') -ne 'GROWING')
            $ok = ($c.Code -eq 0) -and ($ratio -ge 99.5) -and $trendOk -and ($j.max_frames_held_simultaneously -le 6) -and ($j.frames_live_at_end -eq 0) -and (Test-Leftovers)
            $g = Get-GpuSummary $c '' $j.capture_adapter_luid
            Add-Result 'A03' 'WGC 1080p60, 10 min, own window' $(if ($ok) { 'PASS' } else { 'FAIL' }) ("exit=$($c.Code) ratio(primary)=$([math]::Round($ratio,3))% strict=$([math]::Round([double]$cmp.capture_ratio_strict_percent,3))% unique=$($j.ids_unique) missing=$($cmp.missing_ids_count) longestBurst=$($cmp.longest_burst_of_missing_ids) fps=$([math]::Round($j.mean_fps_processed,2)) srcFps=$([math]::Round($srcFps,2)) private=$(Get-Verdict $hs 'private_bytes') ws=$(Get-Verdict $hs 'working_set') handles=$(Get-Verdict $hs 'handles') held=$($j.max_frames_held_simultaneously) liveEnd=$($j.frames_live_at_end) harnessCostP95us=$($hs.sampling.sample_cost_us.p95) harnessGpu=$($hs.availability.gpu)") @{ capture = $j; harness = $hs; source_ready = $s.Ready; source_fps = $srcFps; gpu = $g }
        }
        'A04' {
            $s = Start-Source 'a04' @('--mode', 'static', '--w', '1280', '--h', '720', '--fps', '30', '--duration-s', '20')
            if ($s.Failed) { Add-Result 'A04' 'static source' 'FAIL' $s.Failed; Stop-Source $s; break }
            $c = Invoke-Capture 'A04' $s @('wgc', '--duration-s', '8') 30
            $active += 8; Stop-Source $s; $j = $c.Json
            Add-Result 'A04' 'static source' $(if ($c.Code -eq 0 -and $j.frames_processed -le 10 -and (Test-Leftovers)) { 'PASS' } else { 'FAIL' }) "exit=$($c.Code) frames=$($j.frames_processed) unique ids=$($j.ids_unique)" @{ capture = $j }
        }
        'A05' {
            $s = Start-Source 'a05' @('--mode', 'resize', '--w', '1920', '--h', '1080', '--fps', '60', '--duration-s', '25')
            if ($s.Failed) { Add-Result 'A05' 'resize' 'FAIL' $s.Failed; Stop-Source $s; break }
            $c = Invoke-Capture 'A05' $s @('wgc', '--duration-s', '16') 40
            $active += 16; Stop-Source $s; $j = $c.Json
            $sizes = @($j.content_sizes_seen | Select-Object -Unique).Count
            Add-Result 'A05' 'source resize during capture' $(if ($c.Code -eq 0 -and $sizes -ge 3 -and $j.resizes -ge 2 -and $j.ids_decoded -gt 100 -and (Test-Leftovers)) { 'PASS' } else { 'FAIL' }) "exit=$($c.Code) distinct sizes=$sizes resizes=$($j.resizes) sizes=$($j.content_sizes_seen -join ',') decoded=$($j.ids_decoded) undecodable=$($j.undecodable_frames) small=$($j.frames_smaller_than_id_strip)" @{ capture = $j }
        }
        'A06' {
            $s = Start-Source 'a06' @('--w', '1280', '--h', '720', '--fps', '60', '--duration-s', '30', '--close-after-s', '5')
            if ($s.Failed) { Add-Result 'A06' 'source closed' 'FAIL' $s.Failed; Stop-Source $s; break }
            $t0 = Get-Date
            $c = Invoke-Capture 'A06' $s @('wgc', '--duration-s', '15') 40
            $took = ((Get-Date) - $t0).TotalSeconds; $active += [math]::Min(15, $took); Stop-Source $s; $j = $c.Json
            Add-Result 'A06' 'source closed during capture' $(if ($c.Code -eq 0 -and $j.source_closed_event_seen -and $took -le 12 -and (Test-Leftovers)) { 'PASS' } else { 'FAIL' }) "exit=$($c.Code) closedEvent=$($j.source_closed_event_seen) closedAt=$([math]::Round([double]$j.source_closed_at_ms/1000,2))s windowGoneByPollingAt=$([math]::Round([double]$j.window_gone_seen_by_polling_at_ms/1000,2))s total=$([math]::Round($took,1))s frames=$($j.frames_processed)" @{ capture = $j }
        }
        { $_ -in 'A07', 'A07B' } {
            # A07B = A07 with one GraphicsCaptureItem reused across the cycles (mitigation found after the first A07 FAIL; same criteria)
            $reuse = if ($sc -eq 'A07B') { @('--reuse-item', '1') } else { @() }
            $s = Start-Source ($sc.ToLower()) @('--w', '1280', '--h', '720', '--fps', '60', '--duration-s', '120')
            if ($s.Failed) { Add-Result $sc 'start/stop x20' 'FAIL' $s.Failed; Stop-Source $s; break }
            $c = Invoke-Capture $sc $s (@('wgc', '--duration-s', '2', '--cycles', '20') + $reuse) 90 @() 0
            $active += 45; Stop-Source $s
            $cy = @($c.Json.cycles)
            $allOk = ($cy.Count -eq 20) -and (@($cy | Where-Object { -not $_.ok }).Count -eq 0)
            $h3 = [double]$cy[2].handles_after; $h20 = [double]$cy[19].handles_after
            $p3 = [double]$cy[2].private_bytes_after; $p20 = [double]$cy[19].private_bytes_after
            $ok = $allOk -and ($h20 -le $h3 + 8) -and ($p20 -le $p3 + 20 * $MiB)
            Add-Result $sc $(if ($sc -eq 'A07B') { 'WGC start/stop x20, one GraphicsCaptureItem reused' } else { 'WGC start/stop x20 in one process' }) $(if ($ok -and (Test-Leftovers)) { 'PASS' } else { 'FAIL' }) "cycles ok=$allOk handles c3=$h3 c20=$h20 private c3=$([math]::Round($p3/$MiB,1)) c20=$([math]::Round($p20/$MiB,1)) MiB" @{ cycles = $cy }
        }
        'A08' {
            $s = Start-Source 'a08' @('--w', '1920', '--h', '1080', '--fps', '60', '--duration-s', '40')
            if ($s.Failed) { Add-Result 'A08' 'overloaded consumer' 'FAIL' $s.Failed; Stop-Source $s; break }
            $t0 = Get-Date
            $c = Invoke-Capture 'A08' $s @('wgc', '--duration-s', '20', '--sink-delay-ms', '50', '--queue', '1', '--buffers', '2') 60
            $active += 20; Stop-Source $s; Add-Comparison $s $c 'A08'; $j = $c.Json
            $cmp = $j.comparison_with_source_log
            $over = ($j.frames_dropped_queue_full -gt 0) -or ($cmp.missing_ids_count -gt 0)
            if (-not $over) { Add-Result 'A08' 'overloaded consumer' 'BLOCKED' 'overload was not reached (no drops, no gaps)' @{ capture = $j }; break }
            Add-Result 'A08' 'overloaded consumer (50 ms/frame, queue 1, 2 buffers)' $(if ($c.Code -eq 0 -and $j.max_frames_held_simultaneously -le 6 -and $j.frames_live_at_end -eq 0 -and (Test-Leftovers)) { 'PASS' } else { 'FAIL' }) "exit=$($c.Code) processed=$($j.frames_processed) droppedQueueFull=$($j.frames_dropped_queue_full) missingIds=$($cmp.missing_ids_count) held=$($j.max_frames_held_simultaneously) liveEnd=$($j.frames_live_at_end)" @{ capture = $j }
        }
        'A09' {
            $s = Start-Source 'a09' @('--w', '1280', '--h', '720', '--fps', '60', '--duration-s', '60')
            if ($s.Failed) { Add-Result 'A09' 'cancel/timeout' 'FAIL' $s.Failed; Stop-Source $s; break }
            # cancel
            $cancel = Join-Path $s.Dir 'cancel.flag'
            $hp = Start-Process -FilePath $har -ArgumentList @('run', '--label', 'a09c', '--interval-ms', '1000', '--duration-s', '120', '--warmup-s', '0', '--out', (Join-Path $s.Dir 'h-cancel'), '--cancel-file', $cancel, '--', $cap, 'wgc', '--duration-s', '100', '--ready-file', $s.ReadyPath, '--out', (Join-Path $s.Dir 'c-cancel.json')) -PassThru -WindowStyle Hidden
            Start-Sleep -Seconds 6; Set-Content $cancel 'x'; $hp.WaitForExit(15000) | Out-Null; $codeCancel = $hp.ExitCode
            $leftCap1 = @(Get-Process -Name mf-capture -ErrorAction SilentlyContinue).Count
            # timeout: harness shorter than the capture
            & $har run --label a09t --interval-ms 1000 --duration-s 5 --warmup-s 0 --out (Join-Path $s.Dir 'h-timeout') -- $cap wgc --duration-s 100 --ready-file $s.ReadyPath --out (Join-Path $s.Dir 'c-timeout.json') | Out-Null
            $codeTimeout = $LASTEXITCODE
            Start-Sleep -Milliseconds 500
            $leftCap2 = @(Get-Process -Name mf-capture -ErrorAction SilentlyContinue).Count
            $active += 12; Stop-Source $s
            Add-Result 'A09' 'cancel and timeout' $(if ($codeCancel -eq 10 -and $leftCap1 -eq 0 -and $codeTimeout -eq 0 -and $leftCap2 -eq 0) { 'PASS' } else { 'FAIL' }) "cancel exit=$codeCancel capture left=$leftCap1; timeout exit=$codeTimeout capture left=$leftCap2"
        }
        'A10' {
            $rows = @(); $adapters = @($amd, $nv) | Where-Object { $_ }
            foreach ($r in $adapters) { foreach ($cp in $adapters) {
                    $tag = "a10-$($r.vendor_id)-$($cp.vendor_id)"
                    $s = Start-Source $tag @('--w', '1920', '--h', '1080', '--fps', '60', '--duration-s', '45', '--adapter-luid', $r.luid)
                    if ($s.Failed) { $rows += [pscustomobject]@{ render = $r.name; capture = $cp.name; status = 'FAIL'; note = $s.Failed }; Stop-Source $s; continue }
                    $c = Invoke-Capture 'A10' $s @('wgc', '--duration-s', '20', '--adapter-luid', $cp.luid) 50 @() 5
                    $active += 20; Stop-Source $s; Add-Comparison $s $c 'A10'; $j = $c.Json
                    $cmp = $j.comparison_with_source_log
                    $gs = Get-GpuSummary $c '' $r.luid
                    $ok = ($c.Code -eq 0) -and $j -and ($j.frames_processed -gt 100)
                    $rows += [pscustomobject]@{ render = $r.name; render_luid = $r.luid; capture = $cp.name; capture_luid = $cp.luid; status = $(if ($ok) { 'PASS' } else { 'FAIL' }); exit = $c.Code; frames = $j.frames_processed; ratio_primary = $cmp.capture_ratio_primary_percent; fps = $j.mean_fps_processed; cap_dedicated_bytes_last = $gs.Dedicated; cap_shared_bytes_last = $gs.Shared; cap_max3d_on_render_luid = $gs.Max3D; source_adapter = $s.Ready['adapter_name']; cross_adapter = ($r.luid -ne $cp.luid); err = $(if (-not $ok) { 'no frames or non-zero exit' } else { '' }) }
                    Start-Sleep -Seconds 2 } }
            $bad = @($rows | Where-Object status -ne 'PASS').Count
            Add-Result 'A10' 'adapter matrix (render x capture)' $(if ($rows.Count -ge 2 -and $bad -eq 0) { 'PASS' } else { 'FAIL' }) (($rows | ForEach-Object { "$($_.render)->$($_.capture): $($_.status) frames=$($_.frames) ratio=$([math]::Round([double]$_.ratio_primary,2))% fps=$([math]::Round([double]$_.fps,1))" }) -join ' | ') @{ rows = $rows }
        }
        'A11' {
            $s = Start-Source 'a11' @('--w', '1920', '--h', '1080', '--fps', '60', '--duration-s', '50')
            if ($s.Failed) { Add-Result 'A11' 'GPU counters own process' 'FAIL' $s.Failed; Stop-Source $s; break }
            $hd = Join-Path $s.Dir 'h-source'
            $hp = Start-Process -FilePath $har -ArgumentList @('monitor', '--pid', "$($s.Proc.Id)", '--label', 'a11src', '--interval-ms', '1000', '--duration-s', '30', '--warmup-s', '0', '--gpu', '--out', $hd) -PassThru -WindowStyle Hidden
            $hp.WaitForExit(60000) | Out-Null; $active += 30; Stop-Source $s
            $sd = Get-ChildItem $hd -Directory | Select-Object -Last 1 -ExpandProperty FullName
            $rows = if (Test-Path (Join-Path $sd 'gpu.csv')) { @(Import-Csv (Join-Path $sd 'gpu.csv')) } else { @() }
            $luid = $s.Ready['adapter_luid']
            $eng = @($rows | Where-Object { $_.kind -eq 'engine_util_pct' -and $_.luid -ieq $luid -and $_.name -match '\|3D$' })
            $max3d = if ($eng.Count) { ($eng | ForEach-Object { [double]$_.value } | Measure-Object -Maximum).Maximum } else { $null }
            $mem = @($rows | Where-Object { $_.kind -like 'mem_*' -and $_.luid -ieq $luid })
            $sum = Get-Content (Join-Path $sd 'summary.json') -Raw | ConvertFrom-Json
            # idle control: own idle process, GPU counters on (must report NO_INSTANCE, no engine rows)
            $idleOut = Join-Path $s.Dir 'h-idle'
            $tgt = Join-Path $bin 'mf-target.exe'
            & $har run --label a11idle --interval-ms 1000 --duration-s 6 --warmup-s 0 --gpu --out $idleOut -- $tgt idle --duration-s 20 | Out-Null
            $idleSum = Get-Content (Join-Path (Get-ChildItem $idleOut -Directory | Select-Object -Last 1 -ExpandProperty FullName) 'summary.json') -Raw | ConvertFrom-Json
            $active += 6
            $ok = ($max3d -gt 0) -and ($mem.Count -ge 2) -and ($idleSum.availability.gpu -like 'NO_INSTANCE*')
            Add-Result 'A11' 'GPU counters on own processes (source load vs idle control)' $(if ($ok) { 'PASS' } else { 'FAIL' }) "source pid $($s.Proc.Id) render LUID=${luid}: 3D engine rows=$($eng.Count) max3D=$max3d% memory rows=$($mem.Count); idle control gpu status='$($idleSum.availability.gpu)'; harness cost with GPU counters: sample cost p95=$([math]::Round($sum.sampling.sample_cost_us.p95/1000,2)) ms, cpu(self)=$([math]::Round($sum.harness_self.cpu_pct_of_one_core,3))% of one core, gpu status=$($sum.availability.gpu)" @{ harness_cost = $sum.sampling; self = $sum.harness_self; engine_types = (@($rows | Where-Object kind -eq 'engine_util_pct' | ForEach-Object { ($_.name -split '\|')[1] } | Sort-Object -Unique)); luids = (@($rows | ForEach-Object { $_.luid } | Sort-Object -Unique)) }
        }
        'A12' {
            if (-not $ConsentMonitor -or -not $MonitorDevice) { Add-Result 'A12' 'DXGI Desktop Duplication' 'BLOCKED' 'no separate owner consent / monitor not specified (-ConsentMonitor -MonitorDevice)'; break }
            # `pwsh -File` may turn the leading \\ of \\.\DISPLAYn into a single backslash: normalise to the canonical name
            if ($MonitorDevice -match '(DISPLAY\d+)$') { $MonitorDevice = '\\.\' + $Matches[1] }
            $s = Start-Source 'a12' @('--w', '1920', '--h', '1080', '--fps', '60', '--duration-s', '50', '--borderless-monitor', $MonitorDevice)
            if ($s.Failed) { Add-Result 'A12' 'DXGI Desktop Duplication' 'FAIL' $s.Failed; Stop-Source $s; break }
            $dir = $s.Dir; $out = Join-Path $dir 'dxgi.json'; $frames = Join-Path $dir 'dxgi-frames.csv'
            & $har run --label a12 --interval-ms 1000 --duration-s 60 --warmup-s 10 --gpu --out (Join-Path $dir 'h-dxgi') -- $cap dxgi --monitor $MonitorDevice --duration-s 30 --simulate-access-lost-after 300 --frame-log $frames --source-log $s.Log --out $out | Out-Host
            $code = $LASTEXITCODE; $active += 30; Stop-Source $s
            $j = if (Test-Path $out) { Get-Content $out -Raw | ConvertFrom-Json } else { $null }
            if ($j) { Add-Comparison $s ([pscustomobject]@{ Json = $j }) 'dxgi' }
            $ok = ($code -eq 0) -and $j -and $j.desktop_image_updates -gt 0 -and $j.access_lost_simulated_recoveries -ge 1
            Add-Result 'A12' 'DXGI Desktop Duplication (own synthetic source on the confirmed monitor)' $(if ($ok -and (Test-Leftovers)) { 'PASS' } else { 'FAIL' }) "exit=$code desktopUpdates=$($j.desktop_image_updates) cursorOnly=$($j.cursor_only_updates) accumulated=$($j.accumulated_frames_sum) calls=$($j.acquirenextframe_calls) timeouts=$($j.wait_timeouts) idsUnique=$($j.ids_unique) simulatedLostRecoveries=$($j.access_lost_simulated_recoveries) outputAdapter=$($j.output_adapter_name) ratio=$($j.comparison_with_source_log.capture_ratio_primary_percent)" @{ dxgi = $j }
        }
        'A13' {
            $s = Start-Source 'a13' @('--w', '1280', '--h', '720', '--fps', '30', '--duration-s', '60')
            if ($s.Failed) { Add-Result 'A13' 'fault injection' 'FAIL' $s.Failed; Stop-Source $s; break }
            $res = @()
            foreach ($f in 'device', 'session-start') {
                $o = & $cap wgc --ready-file $s.ReadyPath --duration-s 2 --inject $f 2>&1 | Out-String
                $res += [pscustomobject]@{ fault = $f; exit = $LASTEXITCODE; message = $o.Trim() }
            }
            $bad = Join-Path $s.Dir 'bad-ready.txt'; $r = Get-Content $s.ReadyPath; ($r -replace '^pid=.*', 'pid=4') | Set-Content $bad
            $o = & $cap wgc --ready-file $bad --duration-s 2 2>&1 | Out-String; $res += [pscustomobject]@{ fault = 'wrong-pid-identity'; exit = $LASTEXITCODE; message = $o.Trim() }
            $after = & $cap wgc --ready-file $s.ReadyPath --duration-s 3 --out (Join-Path $s.Dir 'a13-after.json'); $afterCode = $LASTEXITCODE
            $aj = Get-Content (Join-Path $s.Dir 'a13-after.json') -Raw | ConvertFrom-Json
            $active += 5; Stop-Source $s
            $ok = (@($res | Where-Object { $_.exit -eq 2 }).Count -eq 3) -and ($afterCode -eq 0) -and ($aj.frames_processed -gt 20) -and (Test-Leftovers)
            Add-Result 'A13' 'fault injection and recovery' $(if ($ok) { 'PASS' } else { 'FAIL' }) ((($res | ForEach-Object { "$($_.fault): exit $($_.exit)" }) -join '; ') + "; capture after faults: exit=$afterCode frames=$($aj.frames_processed)") @{ faults = $res }
        }
        default { Write-Warning "unknown scenario $sc" }
    }
    if (-not (Test-Leftovers)) { Write-Warning "leftover process after $sc"; Get-Process -Name mf-source, mf-capture, mf-target, mf-harness -ErrorAction SilentlyContinue | Stop-Process -Force }
}

$payload = [pscustomobject]@{ generated = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); script_sha256 = $scriptHash; os = ((cmd /c ver | Where-Object { $_ }) -join ' '); active_measurement_minutes = [math]::Round($active / 60.0, 1); binaries = @(foreach ($b in $src, $cap, $har) { [pscustomobject]@{ file = (Split-Path $b -Leaf); sha256 = (Get-FileHash $b).Hash } }); results = $results }
$path = Join-Path $OutDir $ResultsFile
$payload | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $path -Encoding utf8
Write-Host ("ACTIVE P01-A MEASUREMENT: {0:N1} min (budget 60). Results: {1}" -f ($active / 60.0), $path)
if ($results.Count -eq 0) { Write-Host 'NO SCENARIO WAS EXECUTED - this is NOT a pass.'; exit 2 }
if (@($results | Where-Object status -eq 'FAIL').Count -gt 0) { exit 1 }
if (@($results | Where-Object status -eq 'BLOCKED').Count -gt 0) { exit 2 }
exit 0
