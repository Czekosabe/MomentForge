#requires -Version 7.0
<#
.SYNOPSIS
  Task 008, part B: P01-H UI performance proof of concept (HUI-01..HUI-12). Runs the experimental window `mf-ui` (egui/eframe 0.37.0 on wgpu, DX12, high-performance
  adapter) with its built-in benchmark script, each run under the measurement harness (profile Gpu: CPU, memory, handles, per-process GPU engines). SYNTHETIC data only:
  generated metadata, a generated thumbnail atlas, the synthetic test videos; no capture, no encoder, no recording code is linked into `mf-ui`; no audible sound
  (the audio mixer writes to a silent sink); no private clips. The window is visible on the screen while a run is in progress. Results:
  perf-results/task008/p01h/<RunId>/results-<RunId>.json (git-ignored).

.DESCRIPTION
  PRE-REGISTERED CRITERIA (written BEFORE the official run; shakedowns of `mf-ui` informed only the scenario mechanics, not these numbers):
  Definitions. "frame interval" = time between two consecutive calls of the application's `ui` function while the window is redrawing continuously (the display
  of this machine is read from the results; vsync pacing is part of it); "UI CPU" = time inside one `ui` call; "visible" = cards whose rectangle intersects the
  viewport. Click latency = a click injected into the frame loop to the END of the UI frame that handles it (NOT operating-system input-to-display latency).
  Presentation is the egui/wgpu `present`; physical display time is NOT measured (no photodiode, no PresentMon: no consent for it).
  HUI-02  the window opens and every scenario of the run completes (exit 0, results file written, adapter/backend recorded as DX12 on the NVIDIA GPU).
  HUI-03/04 playback, main_h264_2a.mp4 (1080p60 H.264), 20 s, preview 960x540, NVIDIA: frames as GPU decoder textures > 0 and system-memory frames == 0;
       frames uploaded to the UI texture >= 99 % of 60 x secs; dropped late <= 0.5 %; UI frame interval p99 <= 20 ms and NO interval > 100 ms in the whole
       play (including the window with library filter/search changes every 500 ms); GPU->CPU readback of the preview-sized target p95 <= 4 ms; CPU->GPU upload p95 <= 4 ms;
       decoder-ready -> uploaded p95 <= 17 ms; V4 = a decode engine (Decode|Codec|VCN) mean >= 1 % for the process and the NVIDIA LUID; process CPU mean <= 10 % of the
       machine. The path is decode (GPU) -> video processor NV12->RGBA scaled to the preview (GPU) -> readback (GPU->CPU) -> egui texture upload (CPU->GPU): it is NOT
       zero-copy and is reported as such; the costs above are its price.
  HUI-05  20 accurate seeks (scripted, random): 0 wrong frames by the frame-number strip; request -> frame in the UI texture p95 <= 300 ms; 20 keyframe seeks p95 <= 200 ms;
       10 clip switches: open -> first frame in the UI p50 <= 800 ms and p95 <= 1200 ms; resume after pause: 3 frames in the UI <= 150 ms (median).
  HUI-06  library 100 and 1000 clips: first visible cards <= 500 ms after the setup; 90 % of the visible thumbnails loaded <= 1000 ms (cold cache); scrolling at 3000 px/s,
       8 s per pass, cold and warm: frame interval p95 <= 17 ms (60 FPS target; the display here refreshes faster) and p99 <= 25 ms and 0 intervals > 100 ms; click
       latency p95 <= 50 ms; the number of drawn cards p95 <= 80 (virtualisation: independent of N).
  HUI-07  library 5000, 10000 and 50000 clips: the same scrolling criteria; first visible cards <= 1500 ms after the setup (the setup includes generating and sorting the
       metadata on the UI thread: reported separately); drawn cards p95 <= 80 at EVERY N; process private bytes after the LAST (largest) run minus after the FIRST (100-clip) run <=
       150 MiB (about 2 KiB per clip at most: no per-clip widget objects). The baseline is AFTER the first run on purpose: the mini shakedown showed that the
       process holds about 400 MiB of private memory right after start (graphics runtime initialisation), which is not a function of the library size; the
       absolute values are REPORTED.
  HUI-08  operations on the UI thread (each of 3 repeats): at 1000 clips every sort/filter/search <= 16 ms; at 50000 clips every sort <= 100 ms and every filter/search <= 50 ms;
       an operation above 16 ms is a frame hitch and is REPORTED with its size (the scripted frame-time criteria of HUI-06/07 are the judge of hitches during scrolling).
  HUI-09  thumbnails: the texture cache never exceeds its byte limit (32 MiB) + 8 uploads (one frame); loader threads <= 4; request queue <= 512; the fling test (random
       scroll jump EVERY frame, 3 s) cancels requests (cancelled > 0 for N >= 1000) and ends with pending <= 512; no I/O on the UI thread (file reads happen in the loader
       threads: structural, reported); cold and warm passes both reported; evictions > 0 at N >= 5000.
  HUI-10  idle (each state: 1.5 s SETTLING (frames reported separately: the tail of the previous step, e.g. the last thumbnail uploads; measured in the shakedown:
       2-8 frames) and then a COUNTED window of 10 s with the harness CPU over that exact window): library open, clip open and paused, minimized, clip closed: UI frames rendered WITHOUT an input event (mouse/keyboard events of the operating
       system do cause frames and are not the toolkit's doing; the total is reported too) <= 3 per state (on-demand rendering) and process CPU mean <= 1 % of the machine in every state; RAM / VRAM / GPU engines reported. The run is checked to start no capture worker, supervisor
       or encoder process (process list before/after: none of mf-worker*, mf-supervisor, mf-encode*, mf-capture).
  HUI-11  stability: open of a missing / empty / garbage / truncated / corrupt-in-the-middle file and of an HEVC file (not decodable by Media Foundation) each returns a result
       (an error text shown in the UI or a played clip) within 10 s and the UI never stalls > 100 ms in the meantime; a good file opens afterwards; 20 open/close cycles:
       all 20 reach a first frame, handles after - before <= 30, private bytes after - before <= 64 MiB; window resize while playing (4 sizes) and minimize/restore:
       no UI interval > 100 ms during resize, restore -> 5 video frames <= 500 ms, <= 3 UI frames while minimized for 2.5 s.
  HUI-09/SLOW (GENERATION 2, written after the official run `official-h1`, whose fling test did not cancel anything because the loader reads from the operating-system
       cache at about 0.1 ms per tile and nearly every request finished before it became stale: 10928 of about 12000 requests loaded, 0 cancelled; that criterion stays FAIL
       in the record): the same library run with an artificial 8 ms delay per thumbnail read on the loader threads (`--thumb-delay-ms 8`, emulating slow storage), N = 1000
       and 50000, scroll 4 s per pass: fling cancels requests (cancelled > 0); pending at the end <= 512; the UI is NOT slowed by the slow I/O: scroll frame interval p95 <= 17 ms,
       p99 <= 25 ms and no interval > 100 ms in cold, warm and fling; the texture cache stays within its byte limit.
  DPI     ppp 1.0, 1.5 and 2.0 (the framework's pixels-per-point override; the Windows setting is NOT changed): library 1000 scroll pass warm p95 <= 17 ms; video 10 s: frames
       uploaded >= 99 % of 600.
  HUI-12  the comparison/recommendation is documentation (docs/adr/0012): ONLY egui/eframe is measured; Slint (licence conditions unread, owner approval pending) and iced
       are analysed from documentation, NOT measured.
  Budget: P01-H <= 45 min of active measurement (shakedowns included, all in ledgers); a single scenario <= 20 min.
#>
[CmdletBinding()]
param(
    [string]$OutDir = 'perf-results/task008/p01h',
    [string]$RunId = '',
    [string]$ManifestPath = '',
    [string]$MediaDir = 'perf-results/task007/media',
    [string]$BudgetPhase = 'task008-p01h',
    [string[]]$Parts = @('lib', 'video', 'idle', 'stab', 'dpi', 'repeat', 'slow'),
    [switch]$Mini
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1') 3>$null
. (Join-Path $PSScriptRoot 'harness-profiles.ps1')
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-ps-scripts.ps1') -Path $PSCommandPath | Out-Host
if ($LASTEXITCODE -ne 0) { Write-Error 'static script check failed - nothing was measured'; exit 2 }
$Parts = @($Parts | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
if (-not $RunId) { $RunId = 'p01h-{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), $PID }
if ($RunId -notmatch '^[A-Za-z0-9._-]+$') { Write-Error "invalid -RunId '$RunId'"; exit 2 }
$ledgerRoot = Split-Path -Parent $OutDir
$OutDir = Join-Path $OutDir $RunId
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$ledger = Join-Path $ledgerRoot "budget-ledger-$RunId.csv"
if (-not (Test-Path -LiteralPath $ledger)) { 'timestamp,phase,item,seconds' | Set-Content -LiteralPath $ledger -Encoding utf8 }
$inv = [System.Globalization.CultureInfo]::InvariantCulture
$bin = Join-Path $repo 'target\release'
$ui = Join-Path $bin 'mf-ui.exe'; $harness = Join-Path $bin 'mf-harness.exe'; $play = Join-Path $bin 'mf-play.exe'
foreach ($need in $ui, $harness, $play) { if (-not (Test-Path -LiteralPath $need)) { Write-Error "missing $need"; exit 2 } }
$cores = [int](Get-CimInstance Win32_Processor | Measure-Object NumberOfLogicalProcessors -Sum).Sum
$results = [System.Collections.Generic.List[object]]::new()
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$script:ProcessIds = [System.Collections.Generic.HashSet[int]]::new()
$Cfg = if ($Mini) { @{ sizes = '100,1000'; scroll = 3; play = 6; idle = 3 } } else { @{ sizes = '100,1000,5000,10000,50000'; scroll = 8; play = 20; idle = 10 } }

function Register-MfPid([int]$processId) { [void]$script:ProcessIds.Add($processId) }
function Stop-MfOwn { foreach ($id in @($script:ProcessIds)) { $pr = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($pr -and $pr.ProcessName -like 'mf-*') { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue } }; $script:ProcessIds.Clear() }
function Add-MfResult([string]$id, [string]$name, [string]$actual, [string]$status, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); actual = $actual; status = $status; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}
function Add-MfLedger([string]$item, [double]$seconds) { ('{0},{1},{2},{3}' -f (Get-Date).ToString('s', $inv), $BudgetPhase, $item, $seconds.ToString('0.0', $inv)) | Add-Content -LiteralPath $ledger }
function Get-MfEngines([string]$gpuCsv, [string]$luid) {
    if (-not (Test-Path -LiteralPath $gpuCsv)) { return @() }
    $rows = @(Import-Csv -LiteralPath $gpuCsv | Where-Object { $_.kind -eq 'engine_util_pct' -and $_.luid -ieq $luid })
    @($rows | Group-Object name | ForEach-Object { [pscustomobject]@{ engine = $_.Name; mean_pct = [math]::Round(($_.Group | ForEach-Object { [double]$_.value } | Measure-Object -Average).Average, 3) } })
}
function Get-MfWindowCpu([string]$samplesCsv, [uint64]$fromMs, [uint64]$toMs) {
    # CPU of the process over [from,to] (unix ms) from the harness samples: delta cpu_time_ms / delta wall, in % of the whole machine
    if (-not (Test-Path -LiteralPath $samplesCsv)) { return $null }
    $rows = @(Import-Csv -LiteralPath $samplesCsv | Where-Object { $_.cpu_time_ms -ne 'NA' -and [uint64]$_.wall_unix_ms -ge $fromMs -and [uint64]$_.wall_unix_ms -le $toMs })
    if ($rows.Count -lt 2) { return $null }
    $dc = [double]$rows[-1].cpu_time_ms - [double]$rows[0].cpu_time_ms; $dw = [double]([uint64]$rows[-1].wall_unix_ms - [uint64]$rows[0].wall_unix_ms)
    if ($dw -le 0) { return $null }
    [math]::Round($dc / $dw * 100.0 / $cores, 4)
}
function Invoke-MfUiRun([string]$label, [string[]]$uiArgs, [double]$monitorSeconds, [int]$timeoutS = 900) {
    $o = Join-Path $OutDir "$label.json"; $errFile = Join-Path $OutDir "$label.err"
    $env:WGPU_BACKEND = 'dx12'; $env:WGPU_POWER_PREF = 'high'
    $t0 = Get-Date
    $pr = Start-Process -FilePath $ui -ArgumentList (@($uiArgs) + @('--out', $o)) -RedirectStandardOutput (Join-Path $OutDir "$label.out") -RedirectStandardError $errFile -PassThru -WindowStyle Normal
    Register-MfPid $pr.Id
    Start-Sleep -Milliseconds 500
    $hdir = Join-Path $OutDir "harness-$label"; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
    $monArgs = @('monitor', '--pid', $pr.Id, '--label', $label, '--duration-s', $monitorSeconds, '--warmup-s', 3, '--out', $hdir) + @(Get-MfHarnessProfileArgs 'Gpu')
    $hp = Start-Process -FilePath $harness -ArgumentList $monArgs -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $OutDir "$label.harness.log")
    Register-MfPid $hp.Id
    $ok = $pr.WaitForExit($timeoutS * 1000); if (-not $ok) { try { $pr.Kill() } catch {} }
    [void]$hp.WaitForExit(60000)
    $rd = Get-ChildItem -LiteralPath $hdir -Directory -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
    $sum = if ($rd) { Get-Content -LiteralPath (Join-Path $rd.FullName 'summary.json') -Raw | ConvertFrom-Json } else { $null }
    $j = $null; if (Test-Path -LiteralPath $o) { $j = (Get-Content -LiteralPath $o -Raw | ConvertFrom-Json -Depth 40).results }
    $leftovers = @(Get-Process | Where-Object { $_.ProcessName -match '^(mf-worker.*|mf-supervisor|mf-encode.*|mf-capture)$' } | ForEach-Object { $_.ProcessName })
    @{ Code = $(if ($ok) { $pr.ExitCode } else { -999 }); Results = $j; Summary = $sum; Dir = $(if ($rd) { $rd.FullName } else { $null }); Seconds = ((Get-Date) - $t0).TotalSeconds; ForbiddenProcesses = $leftovers; Err = (Get-Content -LiteralPath $errFile -Raw -ErrorAction SilentlyContinue) }
}
function Get-MfKind($r, [string]$kind) { @($r.Results | Where-Object { $_.kind -eq $kind }) }

try {
    if ($ManifestPath) {
        & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-harness.exe,mf-play.exe,mf-ui.exe' 2>&1 | Out-Host
        if ($LASTEXITCODE -ne 0) { Write-Error 'manifest differs before the run - nothing measured'; exit 3 }
    }
    $adapters = (& $play inventory 2>$null | ConvertFrom-Json).adapters | Where-Object { -not $_.software_adapter }
    $nv = $adapters | Where-Object { $_.name -match 'NVIDIA' } | Select-Object -First 1
    $luid = $nv.luid
    $media = (Resolve-Path $MediaDir).Path
    $common = @('--luid', $luid, '--media', $media, '--scroll-secs', $Cfg.scroll, '--play-secs', $Cfg.play, '--idle-secs', $Cfg.idle)

    # ---------------- lib (HUI-06/07/08/09) ----------------
    if ($Parts -contains 'lib') {
        $r = Invoke-MfUiRun 'lib' (@('--bench', 'lib', '--sizes', $Cfg.sizes) + $common) (($Cfg.sizes -split ',').Count * ($Cfg.scroll * 2 + 14) + 60)
        Add-MfLedger 'lib' $r.Seconds
        $meta = Get-MfKind $r 'meta' | Select-Object -First 1
        $okRun = ($r.Code -eq 0) -and $meta -and ($meta.wgpu_adapter_backend -match 'Dx12') -and ($meta.wgpu_adapter_backend -match 'NVIDIA')
        Add-MfResult 'HUI-02' 'window runs the library benchmark on DX12 / NVIDIA' "exit=$($r.Code) adapter=[$($meta.wgpu_adapter_backend)] forbidden_processes=[$($r.ForbiddenProcesses -join ',')]" $(if ($okRun -and $r.ForbiddenProcesses.Count -eq 0) { 'PASS' } else { 'FAIL' }) @{ meta = $meta }
        $perN = @()
        $privBefore = $null; $privAfterLast = $null
        foreach ($n in ($Cfg.sizes -split ',')) {
            $nn = [int]$n
            $fv = Get-MfKind $r 'lib_first_visible' | Where-Object { $_.n -eq $nn } | Select-Object -First 1
            $th = Get-MfKind $r 'lib_thumbs_ready' | Where-Object { $_.n -eq $nn } | Select-Object -First 1
            $sc = @(Get-MfKind $r 'lib_scroll' | Where-Object { $_.n -eq $nn })
            $fl = Get-MfKind $r 'lib_fling_random_jumps_every_frame' | Where-Object { $_.n -eq $nn } | Select-Object -First 1
            $ck = Get-MfKind $r 'lib_click_latency' | Where-Object { $_.n -eq $nn } | Select-Object -First 1
            $ops = Get-MfKind $r 'lib_ops' | Where-Object { $_.n -eq $nn } | Select-Object -First 1
            $setup = Get-MfKind $r 'lib_setup' | Where-Object { $_.n -eq $nn } | Select-Object -First 1
            $mems = @(Get-MfKind $r 'mem')
            $failed = @()
            if (-not $fv -or [double]$fv.ms_from_setup -gt $(if ($nn -le 1000) { 500 } else { 1500 })) { $failed += 'first_visible' }
            if ($nn -le 1000 -and (-not $th -or [double]$th.ms -gt 1000)) { $failed += 'thumbs_ready' }
            foreach ($s in $sc) {
                $iv = $s.frames.interval_ms
                if ([double]$iv.p95 -gt 17) { $failed += "scroll_$($s.pass)_p95" }
                if ([double]$iv.p99 -gt 25) { $failed += "scroll_$($s.pass)_p99" }
                if ([int]$s.frames.intervals_over_100ms -ne 0) { $failed += "scroll_$($s.pass)_over100" }
                if ([double]$s.frames.cards_drawn.p95 -gt 80) { $failed += "scroll_$($s.pass)_cards" }
                if ([double]$s.cache_mib -gt (32 + 8 * 0.055)) { $failed += "cache_limit_$($s.pass)" }
            }
            if ($ck -and [double]$ck.ms.p95 -gt 50) { $failed += 'click_p95' }
            if ($fl -and $nn -ge 1000 -and [double]$fl.thumbs_cancelled -le 0) { $failed += 'fling_no_cancel' }
            if ($fl -and [int]$fl.pending_at_end -gt 512) { $failed += 'pending_gt_512' }
            if ($nn -ge 5000 -and (@($sc | Where-Object { [double]$_.evicted_total -gt 0 }).Count -eq 0)) { $failed += 'no_evictions' }
            $limit1 = if ($nn -le 1000) { 16 } else { $null }
            foreach ($o in @($ops.ops)) {
                $m = [double]$o.ms.max
                if ($nn -le 1000 -and $m -gt 16) { $failed += "op_$($o.op)" }
                if ($nn -eq 50000) { $lim = if ($o.op -like 'sort*') { 100 } else { 50 }; if ($m -gt $lim) { $failed += "op_$($o.op)" } }
            }
            $perN += [pscustomobject]@{ n = $nn; failed = $failed; generate_ms = $setup.generate_ms; sort_and_view_ms = $setup.sort_and_view_ms; first_visible_ms = $fv.ms_from_setup; thumbs_ready_ms = $th.ms; scroll = $sc; fling = $fl; click = $ck; ops = $ops; loaded_at_ready = $th.loaded }
            $stat = if ($failed.Count -eq 0) { 'PASS' } else { 'FAIL' }
            $id = if ($nn -le 1000) { 'HUI-06' } else { 'HUI-07' }
            $cold = $sc | Where-Object { $_.pass -eq 'cold' } | Select-Object -First 1; $warm = $sc | Where-Object { $_.pass -eq 'warm' } | Select-Object -First 1
            Add-MfResult "$id/N=$nn" "library $nn clips" ("first_visible={0:N0} ms thumbs={1:N0} ms | cold interval p50/p95/p99/max={2:N1}/{3:N1}/{4:N1}/{5:N1} over100={6} | warm p95={7:N1} p99={8:N1} over100={9} | cards p95={10} | click p95={11:N1} ms | failed=[{12}]" -f [double]$fv.ms_from_setup, [double]$th.ms, [double]$cold.frames.interval_ms.p50, [double]$cold.frames.interval_ms.p95, [double]$cold.frames.interval_ms.p99, [double]$cold.frames.interval_ms.max, $cold.frames.intervals_over_100ms, [double]$warm.frames.interval_ms.p95, [double]$warm.frames.interval_ms.p99, $warm.frames.intervals_over_100ms, $cold.frames.cards_drawn.p95, [double]$ck.ms.p95, ($failed -join ',')) $stat $perN[-1]
        }
        $m0 = $mems | Where-Object { $_.label -like 'after_*' -and $_.label -notlike 'after_cold*' } | Select-Object -First 1
        $mLast = $mems | Where-Object { $_.label -like 'after_*' -and $_.label -notlike 'after_cold*' } | Select-Object -Last 1
        $growth = if ($m0 -and $mLast) { [double]$mLast.private_mib - [double]$m0.private_mib } else { [double]::NaN }
        Add-MfResult 'HUI-07/MEM' 'process memory vs library size' ("private after first N={0:N1} MiB after last N={1:N1} MiB growth={2:N1} MiB; working set {3:N1} -> {4:N1} MiB; VRAM dedicated/shared after={5:N1}/{6:N1} MiB; handles {7} -> {8}" -f $m0.private_mib, $mLast.private_mib, $growth, $m0.working_set_mib, $mLast.working_set_mib, $mLast.vram_dedicated_mib, $mLast.vram_shared_mib, $m0.handles, $mLast.handles) $(if ($growth -le 150) { 'PASS' } else { 'FAIL' }) @{ mem = $mems }
        $eng = if ($r.Dir) { Get-MfEngines (Join-Path $r.Dir 'gpu.csv') $luid } else { @() }
        $cpu = if ($r.Summary) { $r.Summary.metrics.cpu_pct_total } else { $null }
        Add-MfResult 'HUI-06/07/RES' 'process resources during the library run (harness, whole run incl. continuous scrolling)' ("cpu mean/max={0:N2}/{1:N2} % of machine; working set max={2:N0} MB; private max={3:N0} MB; handles max={4}; engines >= 1 %: {5}" -f $cpu.mean, $cpu.max, ($r.Summary.metrics.working_set.max / 1MB), ($r.Summary.metrics.private_bytes.max / 1MB), $r.Summary.metrics.handles.max, ((@($eng | Where-Object { $_.mean_pct -ge 1 }) | ForEach-Object { "$($_.engine)=$($_.mean_pct)%" }) -join '; ')) 'REPORTED' @{ engines = $eng; summary_trends = $r.Summary.trends }
    }

    # ---------------- video (HUI-03/04/05/11) ----------------
    if ($Parts -contains 'video') {
        $r = Invoke-MfUiRun 'video' (@('--bench', 'video', '--sizes', '1000') + $common) ($Cfg.play + 110)
        Add-MfLedger 'video' $r.Seconds
        $play = Get-MfKind $r 'video_play' | Select-Object -First 1
        $secs = [double]$play.secs
        $eng = if ($r.Dir) { @(Get-MfEngines (Join-Path $r.Dir 'gpu.csv') $luid) } else { @() }
        $v4 = @($eng | Where-Object { $_.engine -match 'Decode|Codec|VCN' -and $_.mean_pct -ge 1 }).Count -gt 0
        $cpuMean = if ($r.Summary) { [double]$r.Summary.metrics.cpu_pct_total.mean } else { [double]::NaN }
        $f = @()
        if ([int64]$play.decode_gpu_frames -le 0 -or [int64]$play.decode_sysmem_frames -ne 0) { $f += 'decode_path' }
        if ([double]$play.video_frames_uploaded -lt 0.99 * 60 * $secs) { $f += 'frames_uploaded' }
        if ([double]$play.dropped_late -gt 0.005 * 60 * $secs) { $f += 'dropped_late' }
        if ([double]$play.ui_frames.interval_ms.p99 -gt 20) { $f += 'ui_p99' }
        if ([int]$play.ui_frames.intervals_over_100ms -ne 0) { $f += 'ui_over100' }
        if ([double]$play.readback_ms_gpu_to_cpu.p95 -gt 4) { $f += 'readback_p95' }
        if ([double]$play.upload_ms_cpu_to_gpu.p95 -gt 4) { $f += 'upload_p95' }
        if ([double]$play.ready_to_uploaded_ms.p95 -gt 17) { $f += 'ready_to_uploaded_p95' }
        if (-not $v4) { $f += 'V4' }
        if ($cpuMean -gt 10) { $f += 'cpu' }
        Add-MfResult 'HUI-03/04' 'real playback 1080p60 in the window (20 s, preview 960x540)' ("uploaded={0} of {1} ({2:N1} fps) dropped_late={3} | ui interval p50/p95/p99/max={4:N1}/{5:N1}/{6:N1}/{7:N1} ms over100={8} | readback mean/p95={9:N2}/{10:N2} ms upload mean/p95={11:N2}/{12:N2} ms ready->uploaded p95={13:N1} ms | decode gpu/sys frames={14}/{15} V4={16} | process cpu mean={17:N2} %" -f $play.video_frames_uploaded, (60 * $secs), $play.video_fps_uploaded, $play.dropped_late, $play.ui_frames.interval_ms.p50, $play.ui_frames.interval_ms.p95, $play.ui_frames.interval_ms.p99, $play.ui_frames.interval_ms.max, $play.ui_frames.intervals_over_100ms, $play.readback_ms_gpu_to_cpu.mean, $play.readback_ms_gpu_to_cpu.p95, $play.upload_ms_cpu_to_gpu.mean, $play.upload_ms_cpu_to_gpu.p95, $play.ready_to_uploaded_ms.p95, $play.decode_gpu_frames, $play.decode_sysmem_frames, $v4, $cpuMean) $(if ($f.Count -eq 0) { 'PASS' } else { 'FAIL' }) @{ failed = $f; play = $play; engines = $eng }
        $sa = Get-MfKind $r 'video_seek_end_to_end' | Where-Object { $_.accurate -eq $true } | Select-Object -First 1
        $sk = Get-MfKind $r 'video_seek_end_to_end' | Where-Object { $_.accurate -eq $false } | Select-Object -First 1
        $sw = Get-MfKind $r 'video_switch' | Select-Object -First 1
        $pr = Get-MfKind $r 'video_pause_resume' | Select-Object -First 1
        $f5 = @()
        if ([int]$sa.wrong_frames_by_id_strip -ne 0 -or [int]$sa.ms_request_to_frame_in_ui_texture.n -lt 20) { $f5 += 'accurate_wrong_or_missing' }
        if ([double]$sa.ms_request_to_frame_in_ui_texture.p95 -gt 300) { $f5 += 'accurate_p95' }
        if ([double]$sk.ms_request_to_frame_in_ui_texture.p95 -gt 200 -or [int]$sk.ms_request_to_frame_in_ui_texture.n -lt 20) { $f5 += 'keyframe_p95' }
        if ([double]$sw.ms_open_to_first_frame_in_ui.p50 -gt 800 -or [double]$sw.ms_open_to_first_frame_in_ui.p95 -gt 1200) { $f5 += 'switch' }
        if ([double]$pr.ms_to_three_frames.p50 -gt 150) { $f5 += 'resume' }
        Add-MfResult 'HUI-05' 'seek, switching and resume in the window' ("accurate seek e2e p50/p95={0:N0}/{1:N0} ms wrong={2} n={3} | keyframe p50/p95={4:N0}/{5:N0} ms | switch p50/p95={6:N0}/{7:N0} ms | resume->3 frames p50={8:N0} ms | failed=[{9}]" -f $sa.ms_request_to_frame_in_ui_texture.p50, $sa.ms_request_to_frame_in_ui_texture.p95, $sa.wrong_frames_by_id_strip, $sa.ms_request_to_frame_in_ui_texture.n, $sk.ms_request_to_frame_in_ui_texture.p50, $sk.ms_request_to_frame_in_ui_texture.p95, $sw.ms_open_to_first_frame_in_ui.p50, $sw.ms_open_to_first_frame_in_ui.p95, $pr.ms_to_three_frames.p50, ($f5 -join ',')) $(if ($f5.Count -eq 0) { 'PASS' } else { 'FAIL' }) @{ accurate = $sa; keyframe = $sk; switch = $sw; resume = $pr }
        $rs = Get-MfKind $r 'video_resize_while_playing' | Select-Object -First 1
        $mn = Get-MfKind $r 'video_minimize_restore' | Select-Object -First 1
        $f11 = @()
        if ([int]$rs.frames.intervals_over_100ms -ne 0) { $f11 += 'resize_over100' }
        if ([double]$mn.restore_to_5_video_frames_ms -gt 500) { $f11 += 'restore' }
        if ([double]$mn.'ui_frames_while_minimized_2.5s' -gt 3) { $f11 += 'frames_while_minimized' }
        Add-MfResult 'HUI-11/RESIZE' 'resize while playing, minimize / restore' ("resize interval p99/max={0:N1}/{1:N1} ms over100={2} | minimized 2.5 s: ui frames={3} video frames uploaded={4} | restore -> 5 frames {5:N0} ms | failed=[{6}]" -f $rs.frames.interval_ms.p99, $rs.frames.interval_ms.max, $rs.frames.intervals_over_100ms, $mn.'ui_frames_while_minimized_2.5s', $mn.video_frames_uploaded_while_minimized, $mn.restore_to_5_video_frames_ms, ($f11 -join ',')) $(if ($f11.Count -eq 0) { 'PASS' } else { 'FAIL' }) @{ resize = $rs; minimize = $mn }
        Add-MfResult 'HUI-04/RES' 'process resources during the video run' ("cpu mean/max={0:N2}/{1:N2} %; working set max={2:N0} MB; private max={3:N0} MB; handles max={4}; engines >= 1 %: {5}" -f $r.Summary.metrics.cpu_pct_total.mean, $r.Summary.metrics.cpu_pct_total.max, ($r.Summary.metrics.working_set.max / 1MB), ($r.Summary.metrics.private_bytes.max / 1MB), $r.Summary.metrics.handles.max, ((@($eng | Where-Object { $_.mean_pct -ge 1 }) | ForEach-Object { "$($_.engine)=$($_.mean_pct)%" }) -join '; ')) 'REPORTED' @{ engines = $eng }
    }

    # ---------------- idle (HUI-10) ----------------
    if ($Parts -contains 'idle') {
        $r = Invoke-MfUiRun 'idle' (@('--bench', 'idle') + $common) (4 * $Cfg.idle + 60)
        Add-MfLedger 'idle' $r.Seconds
        $states = @(Get-MfKind $r 'idle'); $rows = @(); $fi = @()
        $samples = if ($r.Dir) { Join-Path $r.Dir 'samples.csv' } else { $null }
        foreach ($s in $states) {
            $cpu = if ($samples) { Get-MfWindowCpu $samples ([uint64]$s.window_unix_ms[0]) ([uint64]$s.window_unix_ms[1]) } else { $null }
            $bad = ([int]$s.ui_frames_without_input_events -gt 3) -or ($null -eq $cpu) -or ($cpu -gt 1.0)
            if ($bad) { $fi += $s.state }
            $rows += [pscustomobject]@{ state = $s.state; secs = $s.secs; ui_frames = $s.ui_frames_rendered; ui_frames_no_input = $s.ui_frames_without_input_events; cpu_pct_machine = $cpu; window = $s.window_unix_ms }
        }
        Add-MfResult 'HUI-10' 'idle, paused, minimized, closed clip' (($rows | ForEach-Object { "$($_.state): frames=$($_.ui_frames) (no input event: $($_.ui_frames_no_input)) cpu=$($_.cpu_pct_machine)%" }) -join ' | ') $(if ($fi.Count -eq 0 -and $rows.Count -eq 4 -and $r.ForbiddenProcesses.Count -eq 0) { 'PASS' } else { 'FAIL' }) @{ states = $rows; forbidden_processes = $r.ForbiddenProcesses; failed = $fi; resources = $r.Summary.metrics }
    }

    # ---------------- stab (HUI-11) ----------------
    if ($Parts -contains 'stab') {
        $r = Invoke-MfUiRun 'stab' (@('--bench', 'stab') + $common) 240
        Add-MfLedger 'stab' $r.Seconds
        $bf = Get-MfKind $r 'stability_bad_files' | Select-Object -First 1
        $oc = Get-MfKind $r 'stability_open_close_loop' | Select-Object -First 1
        $f = @()
        if (-not $bf -or @($bf.cases).Count -ne 7) { $f += 'bad_cases_missing' } else {
            foreach ($c in $bf.cases) { if ([double]$c.ms_to_result -gt 10000 -or $c.case -like '*TIMEOUT*') { $f += "slow:$($c.case)" } }
            if (@($bf.cases | Where-Object { $_.case -like 'good_after_errors -> opened*' }).Count -ne 1) { $f += 'good_after_errors' }
        }
        if ([int]$bf.ui_frames_during.intervals_over_100ms -ne 0) { $f += 'ui_stall_bad_files' }
        if (-not $oc -or [int]$oc.open_to_first_frame_in_ui_ms.n -lt 20) { $f += 'open_close_incomplete' }
        if ($oc -and (([double]$oc.handles_before_after[1] - [double]$oc.handles_before_after[0]) -gt 30)) { $f += 'handles' }
        if ($oc -and (([double]$oc.private_mib_before_after[1] - [double]$oc.private_mib_before_after[0]) -gt 64)) { $f += 'private' }
        if ($oc -and [int]$oc.ui_frames_during.intervals_over_100ms -ne 0) { $f += 'ui_stall_open_close' }
        Add-MfResult 'HUI-11' 'damaged / missing / HEVC files and 20 open-close cycles' (("bad cases: " + (($bf.cases | ForEach-Object { "$($_.case) [$([math]::Round($_.ms_to_result))ms]" }) -join ' ; ')) + " | open/close n=$($oc.open_to_first_frame_in_ui_ms.n) first-frame p50/p95=$([math]::Round($oc.open_to_first_frame_in_ui_ms.p50))/$([math]::Round($oc.open_to_first_frame_in_ui_ms.p95)) ms handles $($oc.handles_before_after -join '->') private $(($oc.private_mib_before_after | ForEach-Object { [math]::Round($_,1) }) -join '->') MiB ui over100: $($bf.ui_frames_during.intervals_over_100ms)/$($oc.ui_frames_during.intervals_over_100ms) | failed=[$($f -join ',')]") $(if ($f.Count -eq 0) { 'PASS' } else { 'FAIL' }) @{ bad = $bf; loop = $oc; failed = $f }
    }

    # ---------------- dpi ----------------
    if ($Parts -contains 'dpi') {
        foreach ($ppp in '1.0', '1.5', '2.0') {
            $r = Invoke-MfUiRun "dpi-$ppp" (@('--bench', 'lib,video', '--sizes', '1000', '--ppp', $ppp) + $common + @('--play-secs', '10')) 150
            Add-MfLedger "dpi-$ppp" $r.Seconds
            $warm = Get-MfKind $r 'lib_scroll' | Where-Object { $_.pass -eq 'warm' } | Select-Object -First 1
            $play = Get-MfKind $r 'video_play' | Select-Object -First 1
            $ok = ([double]$warm.frames.interval_ms.p95 -le 17) -and ([double]$play.video_frames_uploaded -ge 0.99 * 600) -and ($r.Code -eq 0)
            Add-MfResult "DPI/$ppp" "pixels-per-point $ppp" ("warm scroll p95/p99={0:N1}/{1:N1} ms cards p95={2} | video uploaded={3}/600 ui p99={4:N1} ms" -f $warm.frames.interval_ms.p95, $warm.frames.interval_ms.p99, $warm.frames.cards_drawn.p95, $play.video_frames_uploaded, $play.ui_frames.interval_ms.p99) $(if ($ok) { 'PASS' } else { 'FAIL' }) @{ warm = $warm; play = $play }
        }
    }

    # ---------------- slow I/O (HUI-09, generation 2) ----------------
    if ($Parts -contains 'slow') {
        $r = Invoke-MfUiRun 'slow' (@('--bench', 'lib', '--sizes', '1000,50000', '--thumb-delay-ms', '8') + $common + @('--scroll-secs', '4')) 120
        Add-MfLedger 'slow' $r.Seconds
        foreach ($n in 1000, 50000) {
            $sc = @(Get-MfKind $r 'lib_scroll' | Where-Object { $_.n -eq $n })
            $fl = Get-MfKind $r 'lib_fling_random_jumps_every_frame' | Where-Object { $_.n -eq $n } | Select-Object -First 1
            $f = @()
            if ([double]$fl.thumbs_cancelled -le 0) { $f += 'no_cancellation' }
            if ([int]$fl.pending_at_end -gt 512) { $f += 'pending_gt_512' }
            foreach ($x in $sc) { if ([double]$x.frames.interval_ms.p95 -gt 17 -or [double]$x.frames.interval_ms.p99 -gt 25 -or [int]$x.frames.intervals_over_100ms -ne 0) { $f += "ui_slowed_$($x.pass)" }; if ([double]$x.cache_mib -gt 32.5) { $f += "cache_limit_$($x.pass)" } }
            if ([double]$fl.frames.interval_ms.p99 -gt 25 -or [int]$fl.frames.intervals_over_100ms -ne 0) { $f += 'ui_slowed_fling' }
            $cold = $sc | Where-Object { $_.pass -eq 'cold' } | Select-Object -First 1
            Add-MfResult "HUI-09/SLOW/N=$n" "slow storage emulated (8 ms per tile), $n clips" ("fling: cancelled={0} loaded={1} pending_end={2} overflow={3} ui p95/p99/max={4:N1}/{5:N1}/{6:N1} ms | cold scroll: loaded={7} cancelled={8} p95/p99={9:N1}/{10:N1} ms over100={11} cache={12:N1} MiB | failed=[{13}]" -f $fl.thumbs_cancelled, $fl.thumbs_loaded, $fl.pending_at_end, $fl.queue_overflow_total, $fl.frames.interval_ms.p95, $fl.frames.interval_ms.p99, $fl.frames.interval_ms.max, $cold.thumbs_loaded, $cold.thumbs_cancelled, $cold.frames.interval_ms.p95, $cold.frames.interval_ms.p99, $cold.frames.intervals_over_100ms, $cold.cache_mib, ($f -join ',')) $(if ($f.Count -eq 0) { 'PASS' } else { 'FAIL' }) @{ failed = $f; fling = $fl; scroll = $sc }
        }
    }

    # ---------------- repeat (variance) ----------------
    if ($Parts -contains 'repeat') {
        $rows = @()
        foreach ($k in 1, 2) {
            $r = Invoke-MfUiRun "repeat-$k" (@('--bench', 'lib', '--sizes', '1000,50000') + $common) 140
            Add-MfLedger "repeat-$k" $r.Seconds
            foreach ($n in 1000, 50000) { $w = Get-MfKind $r 'lib_scroll' | Where-Object { $_.n -eq $n -and $_.pass -eq 'warm' } | Select-Object -First 1; $rows += [pscustomobject]@{ run = $k; n = $n; p50 = $w.frames.interval_ms.p50; p95 = $w.frames.interval_ms.p95; p99 = $w.frames.interval_ms.p99; max = $w.frames.interval_ms.max } }
        }
        Add-MfResult 'HUI-06/07/VAR' 'run-to-run variation (2 more runs, N=1000 and 50000, warm scroll)' (($rows | ForEach-Object { "run$($_.run) N=$($_.n) p95=$([math]::Round($_.p95,1)) p99=$([math]::Round($_.p99,1)) max=$([math]::Round($_.max,1))" }) -join ' | ') 'REPORTED' $rows
    }
}
finally { Stop-MfOwn }
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-harness.exe,mf-play.exe,mf-ui.exe' 2>&1 | Out-Host
    $afterOk = ($LASTEXITCODE -eq 0)
    Add-MfResult 'MANIFEST-AFTER' 'manifest verified after the measurements' "identical=$afterOk" $(if ($afterOk) { 'PASS' } else { 'FAIL' })
}
$resultsPath = Join-Path $OutDir "results-$RunId.json"
[pscustomobject]@{ run_id = $RunId; generated = (Get-Date -Format 'o'); manifest = $ManifestPath; mini = [bool]$Mini; logical_cpus = $cores; results = $results } | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $resultsPath -Encoding utf8
"RESULTS: $resultsPath"
if (@($results | Where-Object { $_.status -eq 'FAIL' }).Count -gt 0) { exit 1 } else { exit 0 }
