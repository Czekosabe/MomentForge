#requires -Version 7.0
<#
.SYNOPSIS
  Task 006, part B: P01-D hardware video encoding proof of concept (D01-D15). SYNTHETIC sources only (own window / deterministic
  GPU generator); no games, no audio, no microphone. Hardware encoders through Media Foundation (docs/adr/0009). Results:
  perf-results/task006/<OutDir>/<ResultsFile> (git-ignored). Video files live ONLY under <OutDir>/video (limits below).

.DESCRIPTION
  PRE-REGISTERED CRITERIA (written BEFORE the Task 006 part B measurements; not changed after seeing results; a failed run is
  kept and reported; a fixed tool defect is reported as such and the scenario is re-run within the budget):

  Common to every stream that is judged ("clean stream"): the encoder is a HARDWARE MFT whose vendor equals the vendor of the
  adapter that owns the textures (no software fallback); packets == frames accepted by the encoder; the raw stream remuxed to a
  technical MP4 (-c copy) decodes with `ffmpeg -v error` printing NOTHING and exit 0; ffprobe -count_frames == packets; codec,
  size 1920x1080 and pix_fmt yuv420p as requested; sidecar PTS strictly increasing and EACH equal to floor(k*10^7/fps) for an
  integer slot k (exact timeline; gaps are counted and reported, never hidden); the first packet is a key frame; the longest
  distance between key frames <= 2 x the requested GOP; PSNR/SSIM are computed on the reference frames (NV12 dumped from the converter,
  decoded frames with the same indices) and every PSNR average is >= 20 dB (sanity floor: detects misalignment/colour errors,
  NOT a quality criterion). Everything else (size, bitrate, quality, speed) is REPORTED, not judged.
  D01  inventory: command exit 0; NVENC runtime version, AMF runtime version, hardware encoder MFTs per codec reported.
  D02  NVENC H.264 smoke: 600 frames DYNAMIC, CBR 20 Mb/s through mf-encode-dgpu on the NVIDIA adapter: clean stream.
  D03  AMF H.264 smoke: same through mf-encode on the AMD adapter: clean stream.
  D04  integration capture-scheduler-encoder: supervisor + worker on a DYNAMIC 1080p60 window, 60 s, per vendor (NVIDIA: worker-dgpu,
       AMD: worker): outcome normal_end; worker encoder.first_error empty; refused <= 0.1 % and overload drops 0 of the offered
       frames; drain_ok; scheduler skipped slots <= 0.1 % and no run of more than 2; clean stream; sidecar PTS set is a subset of
       the slot PTS of the slot log; leased textures 0.
  D05  adapter matrix (render adapter -> capture+encode adapter): NV->NV, AMD->NV, NV->AMD, AMD->AMD, 20 s each: judged per
       combination as D04 (reduced to: normal_end, clean stream, frames offered >= 1000); a combination the platform refuses is
       reported with the exact error and counts as FAIL of that combination (not hidden); LUIDs and copies reported.
  D06  V4: per vendor, harness profile Gpu on the worker, 30 s WITHOUT encoding (baseline) and the 60 s encoding run of D04. CONFIRMED
       when a video-codec/encode engine of the encoder's LUID shows mean utilisation > baseline + 1 percentage point for the worker
       PID; otherwise NOT CONFIRMED (stated). 3D/Copy/Video engine rows and dedicated/shared memory reported. Activity of the whole GPU
       is never attributed to one process (the harness reads only rows of the PID).
  D07/D08/D09  feed matrix: 14400 frames (240 s) 1080p60 per run, deterministic scene, encoders fed by the headless generator on
       the encoder's own adapter (no WGC), settings: CQP 23, VBR mean 20 Mb/s / peak 30 Mb/s, CBR 20 Mb/s, GOP 120, no B-frames;
       NVENC H.264 SIMPLE+DYNAMIC x 3; AMF H.264 SIMPLE+DYNAMIC x 3; HEVC VBR 20/30 on NVENC for both scenes (AMF HEVC if the budget
       allows). Judged: clean stream with 14400 frames. Size/bitrate/quality REPORTED. Two lanes (NV, AMD) may run concurrently:
       speeds of concurrent lanes are NOT used as performance results.
  D10  validation of all streams (the "clean stream" list above) + quality metrics (analysis cost is separate from encoding).
  D11  10-min integrated test 1080p60, NVENC H.264 VBR 20/30, DYNAMIC window, harness Gpu profile on the worker and Standard on the
       supervisor and the source: outcome normal_end; accepted/offered >= 99.9 %; overload drops 0; skipped slots <= 0.1 %;
       clean stream; max frames in flight <= 7 (ring) and not growing; worker private bytes not GROWING and growth after 60 s warm-up
       <= 8 MiB; handles not GROWING; leased 0; mean CPU (% of whole machine) of worker + supervisor + harness <= 10 %.
  D12  overload: (a) consumer delayed 40 ms per output with encoding, (b) encoder not serviced 1500 ms every 5 s (test hook), 20 s each,
       NVENC: bounded (max in flight <= 7, leased 0), packets == accepted, clean stream, refusals/drops REPORTED and > 0 for (b).
  D13  termination: cancel mid-encode (drain_ok, clean stream), supervisor timeout (same), worker killed abruptly (the next session
       works; the partial stream decodes up to its last whole packet without hanging), source closed mid-encode (source_lost, drain_ok),
       missing hardware encoder (--enc-test-vendor 0x8086) -> worker_init_error mentioning "no software fallback", no stream.
  D14  limits: --enc-max-bytes 4 MB: stopped_by_size_limit, stream <= limit + one packet, session normal_end; free space on D: >= 25 GiB
       and the sum of the video files under <OutDir>/video <= 8 GiB at every check (the script stops writing when exceeded).
  D15  invalid configuration: bad rate control, unknown codec/scene, zero frames, --encode without the scheduler, unknown vendor, etc.
       must fail with exit 2 or 64 and a message, create no stream, leave no process.
  Budget: part B <= 75 min of active measurement; single scenario <= 20 min; part B video data <= 8 GiB.

  ---------------------------------------------------------------------------------------------------------------------------
  GENERATION 2 (Task 007). Changes versus the Task 006 script (all made BEFORE any Task 007 measurement): the variable `$P` of the
  parameter table is now `$Cfg` (the old name collided with the loop variable `$p`); no process is ever stopped by name - only
  the PIDs this run started (and their direct children) are stopped; every run has its own directory `<OutDir>/<RunId>` (video,
  results, harness output) and its own ledger `budget-ledger-<RunId>.csv` written with the invariant culture; the worker PID is the
  child of THIS run's supervisor; `scripts/check-ps-scripts.ps1` runs first (a finding aborts with exit 2); `-LimitGiB` bounds the
  video data of ONE run (parallel runs split the 8 GiB). The D14 criterion is now the HARD limit: stream file size <= limit.
  New scenarios, criteria registered here:
  D16  AMD diagnosis (20 s each, 1080p60 DYNAMIC, VBR 20/30, GOP 120): (a) AMD->AMD without encoding (baseline), (b) AMD->AMD with the vendor
       DEFAULT configuration, (c) NVIDIA render -> AMD encode (default), (d) AMD->AMD with the low-latency mode FORCED ON (= the Task 006
       behaviour; reproduces the defect), (e) AMD->AMD default with submit wait 0 ms, (f) AMD->AMD default with submit wait 8 ms.
       The vendor default was changed AFTER the Task 007 mini shakedown (the AMD MFT blocks ProcessOutput ~one frame period when the
       low-latency mode is on); it is therefore registered here BEFORE the official run: AMD = low-latency OFF, others ON.
       Judged = EXECUTED: every variant ends normal_end, the report carries the per-stage costs (loop_stage_ms, encoder stage_ms) and the
       encoded stream is clean (Test-MfStream). Skipped-slot rates are REPORTED and compared, not judged. AMD->AMD 1080p60 is "qualified for
       automatic backend selection" ONLY if the DEFAULT configuration (b) keeps skipped slots <= 0.1 % in this run; otherwise it stays unverified.
  D17  hard size limit: (1) feed on NVIDIA with --max-bytes 4000000 and 1500000: file size <= limit; stream_bytes == file size; sidecar rows ==
       packets_written; sum of sidecar bytes == file size; ffprobe frames == packets_written; decoding prints nothing; stopped_by_size_limit.
       (2) worker run with --enc-max-bytes 4000000: same checks, outcome normal_end, drain_ok. Exact boundaries (limit == cumulative size,
       limit-1, limit+1, closed gate never reopens, overflow) are unit tests (mfenc::tests::size_gate_*).
  D18  timeline with gaps (controlled): feed 600 frames with the test hook --skip-every 10: 540 packets; every PTS == floor(k*10^7/60); PTS strictly
       increasing; internal gaps == 59 isolated single slots; PTS span == (last slot - first slot)/60; the constant-fps MP4 is SHORTER than the
       slot span (reported); a container remuxed with ffmpeg setts pts=(N+floor(N/9))/60 has packet times equal to the sidecar slots (max |diff|
       <= 1 ms) and format duration == (last slot + 1)/60 +- 1 ms; decoding prints nothing. No other container is claimed to carry real times.
  Budget Task 007 part B: <= 20 min of additional active measurement (all scenarios of this generation, mini shakedowns included).
#>
[CmdletBinding()]
param(
    [string[]]$Scenarios = @('D01', 'D02', 'D03', 'D04', 'D05', 'D11', 'D12', 'D13', 'D14', 'D15'),
    [string]$OutDir = 'perf-results/task007/p01d',
    [string]$RunId = '',
    [double]$LimitGiB = 8,
    [string]$ResultsFile = '',
    [string]$ManifestPath = '',
    [string]$ExtManifestPath = '',
    [string]$Lane = '',
    [string]$BudgetPhase = 'task007-partB',
    [switch]$Mini
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1') 3>$null
. (Join-Path $PSScriptRoot 'harness-profiles.ps1')
$Scenarios = @($Scenarios | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-ps-scripts.ps1') -Path $PSCommandPath | Out-Host
if ($LASTEXITCODE -ne 0) { Write-Error "static script check failed (exit $LASTEXITCODE) - nothing was measured"; exit 2 }
if (-not $RunId) { $RunId = 'p01d-{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), $PID }
if ($RunId -notmatch '^[A-Za-z0-9._-]+$') { Write-Error "invalid -RunId '$RunId'"; exit 2 }
if (-not $ResultsFile) { $ResultsFile = "results-$RunId.json" }
$ledgerRoot = Split-Path -Parent $OutDir
$OutDir = Join-Path $OutDir $RunId
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$videoDir = Join-Path $OutDir 'video'; New-Item -ItemType Directory -Force -Path $videoDir | Out-Null
$bin = Join-Path $repo 'target\release'
$exe = @{ src = 'mf-source.exe'; cap = 'mf-capture.exe'; har = 'mf-harness.exe'; sup = 'mf-supervisor.exe'; enc = 'mf-encode.exe'; encD = 'mf-encode-dgpu.exe'; wrk = 'mf-worker.exe'; wrkD = 'mf-worker-dgpu.exe' }
foreach ($k in @($exe.Keys)) { $exe[$k] = Join-Path $bin $exe[$k]; if (-not (Test-Path -LiteralPath $exe[$k])) { Write-Error "missing $($exe[$k])"; exit 2 } }
$MiB = 1048576.0; $GiB = 1073741824.0
$Cfg = if ($Mini) { @{ frames = 600; d11 = 25; d04 = 16; d05 = 6; d16 = 8; warm = 5; refs = @(100, 300, 500) } } else { @{ frames = 14400; d11 = 600; d04 = 60; d05 = 20; d16 = 20; warm = 60; refs = @(300, 1500, 3000, 4000, 6000, 7500, 9500, 11000, 12500, 14000) } }
$results = [System.Collections.Generic.List[object]]::new()
$script:active = 0.0
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$ledger = Join-Path $ledgerRoot "budget-ledger-$RunId.csv"
if (-not (Test-Path -LiteralPath $ledger)) { 'timestamp,phase,item,seconds' | Set-Content -LiteralPath $ledger -Encoding utf8 }
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-harness.exe,mf-target.exe,mf-source.exe,mf-capture.exe,mf-worker.exe,mf-supervisor.exe,mf-encode.exe,mf-encode-dgpu.exe,mf-worker-dgpu.exe' -Scripts 'scripts/run-p01d.ps1,scripts/run-task005.ps1,scripts/run-p010-measurements.ps1,scripts/measure-lib.ps1,scripts/measure-manifest.ps1,scripts/measure-manifest-ext.ps1,scripts/check-ps-scripts.ps1,scripts/quality.ps1,scripts/harness-profiles.ps1' | Out-Host
    if ($LASTEXITCODE -ne 0) { Write-Error "manifest verification BEFORE the run failed (exit $LASTEXITCODE)"; exit 2 }
}
if ($ExtManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest-ext.ps1') -Action Verify -Path $ExtManifestPath | Out-Host
    if ($LASTEXITCODE -ne 0) { Write-Error "extension manifest verification BEFORE the run failed (exit $LASTEXITCODE)"; exit 2 }
}

function Add-MfResult([string]$id, [string]$name, [string]$actual, [string]$status, [string]$evidence, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); actual = $actual; status = $status; evidence = $evidence; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}
function Read-MfJson([string]$p) { if (Test-Path -LiteralPath $p) { Get-Content -LiteralPath $p -Raw | ConvertFrom-Json } else { $null } }
# Process ownership (Task 007): only processes THIS run started are ever stopped or checked - never by name, so that parallel runs are independent.
$script:OwnPids = [System.Collections.Generic.HashSet[int]]::new()
function Register-MfPid([int]$processId) { [void]$script:OwnPids.Add($processId) }
function Get-MfChildPids([int]$parentId) { @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$parentId" -ErrorAction SilentlyContinue | ForEach-Object { [int]$_.ProcessId }) }
function Get-MfOwnLive {
    $live = @()
    foreach ($id in @($script:OwnPids)) {
        $pr = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($pr -and $pr.ProcessName -like 'mf-*') { $live += $pr }
    }
    $live
}
function Test-MfNoLeftovers { @(Get-MfOwnLive).Count -eq 0 }
function Stop-MfOwn {
    foreach ($pr in @(Get-MfOwnLive)) {
        foreach ($c in @(Get-MfChildPids $pr.Id)) { $cp = Get-Process -Id $c -ErrorAction SilentlyContinue; if ($cp -and $cp.ProcessName -like 'mf-*') { Stop-Process -Id $c -Force -ErrorAction SilentlyContinue } }
        Stop-Process -Id $pr.Id -Force -ErrorAction SilentlyContinue
    }
    $script:OwnPids.Clear()
}
function Get-MfAdapters {
    $f = Join-Path $OutDir 'inventory-capture.json'; & $exe.cap inventory --out $f | Out-Null
    $inv = Read-MfJson $f
    @{ nv = ($inv | Where-Object { $_.vendor_id -eq '0x10DE' -and -not $_.software_adapter } | Select-Object -First 1); amd = ($inv | Where-Object { $_.vendor_id -eq '0x1002' -and -not $_.software_adapter } | Select-Object -First 1) }
}
$ad = Get-MfAdapters
$Vend = @{
    nv  = @{ name = 'NVIDIA'; luid = $ad.nv.luid; vendor = '0x10DE'; encExe = $exe.encD; wrkExe = $exe.wrkD; mftLike = 'NVIDIA' }
    amd = @{ name = 'AMD'; luid = $ad.amd.luid; vendor = '0x1002'; encExe = $exe.enc; wrkExe = $exe.wrk; mftLike = 'AMD' }
}
function Get-MfVideoBytes { [int64](Get-ChildItem -LiteralPath $videoDir -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Extension -in '.h264', '.h265', '.mp4', '.nv12', '.yuv' } | Measure-Object -Property Length -Sum).Sum }
function Test-MfLimits {
    $free = (Get-PSDrive -Name ((Split-Path -Qualifier (Resolve-Path $OutDir)).TrimEnd(':'))).Free
    $vb = Get-MfVideoBytes
    @{ ok = ($free -ge 25 * $GiB) -and ($vb -le $LimitGiB * $GiB); free_gib = [math]::Round($free / $GiB, 1); video_gib = [math]::Round($vb / $GiB, 3) }
}
function Remove-MfVideoFiles([string]$label) {
    # deletes ONLY video files of this label inside the task-owned video directory (path verified)
    foreach ($f in Get-ChildItem -LiteralPath $videoDir -File -Filter "$label*" -ErrorAction SilentlyContinue | Where-Object { $_.Extension -in '.h264', '.h265', '.mp4', '.yuv', '.nv12' }) {
        if ($f.FullName.StartsWith((Resolve-Path -LiteralPath $videoDir).Path + [IO.Path]::DirectorySeparatorChar)) { Remove-Item -LiteralPath $f.FullName -Force }
    }
}
function Test-MfStream {
    # the "clean stream" check; returns an object with the checks, the metrics and hashes
    param([string]$label, [string]$codec, [int]$packets, [int]$gop, [int[]]$refIdx = @(), [switch]$AllowTruncated, [int]$fps = 60)
    $ext = if ($codec -eq 'hevc') { 'h265' } else { 'h264' }; $fmt = if ($codec -eq 'hevc') { 'hevc' } else { 'h264' }
    $raw = Join-Path $videoDir "$label.$ext"; $mp4 = Join-Path $videoDir "$label.mp4"; $side = Join-Path $videoDir "$label.pts.csv"
    $r = [ordered]@{ label = $label; checks = [ordered]@{}; metrics = [ordered]@{} }
    if (-not (Test-Path -LiteralPath $raw)) { $r.checks['stream_exists'] = $false; return [pscustomobject]$r }
    $r.metrics.raw_bytes = (Get-Item -LiteralPath $raw).Length
    $r.metrics.raw_sha256 = (Get-FileHash -LiteralPath $raw -Algorithm SHA256).Hash
    & ffmpeg -hide_banner -loglevel error -framerate $fps -f $fmt -i $raw -c copy -y $mp4 2>&1 | Out-Null
    $r.metrics.mp4_bytes = if (Test-Path -LiteralPath $mp4) { (Get-Item -LiteralPath $mp4).Length } else { 0 }
    $pj = & ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=codec_name,profile,width,height,pix_fmt,r_frame_rate,nb_read_frames,duration,color_range,color_space,color_transfer,color_primaries -of json $mp4 2>&1 | Out-String | ConvertFrom-Json
    $s = $pj.streams[0]
    $r.metrics.ffprobe = $s
    $dec = & ffmpeg -hide_banner -v error -i $mp4 -f null - 2>&1 | Out-String
    $r.metrics.decode_stderr = $dec.Trim()
    $r.checks['decodes_without_any_error'] = ($LASTEXITCODE -eq 0) -and ($dec.Trim().Length -eq 0)
    $r.checks['codec_size_pixfmt'] = ($s.codec_name -eq $fmt) -and ($s.width -eq 1920) -and ($s.height -eq 1080) -and ($s.pix_fmt -eq 'yuv420p')
    $r.checks['ffprobe_frames_equal_packets'] = ([int]$s.nb_read_frames -eq $packets)
    # sidecar: exact timeline
    $rows = if (Test-Path -LiteralPath $side) { @(Import-Csv -LiteralPath $side) } else { @() }
    $bad = 0; $prev = -1L; $gaps = 0; $prevK = $null; $keyIdx = @(); $first = $null
    $i = 0
    foreach ($row in $rows) {
        $pts = [int64]$row.pts_100ns
        $k = [math]::Round($pts * $fps / 1e7)
        if ([math]::Floor($k * 1e7 / $fps) -ne $pts) { $bad++ }
        if ($pts -le $prev) { $bad++ }
        if ($null -ne $prevK -and $k -gt $prevK + 1) { $gaps += ($k - $prevK - 1) }
        $prev = $pts; $prevK = $k
        if ($row.key -eq '1') { $keyIdx += $i }
        $i++
    }
    $r.metrics.sidecar_rows = $rows.Count; $r.metrics.pts_gaps_slots = $gaps; $r.metrics.pts_bad = $bad
    $r.checks['sidecar_rows_equal_packets'] = ($rows.Count -eq $packets)
    $r.checks['pts_exact_and_increasing'] = ($bad -eq 0)
    $r.checks['first_packet_is_key'] = ($rows.Count -gt 0 -and $rows[0].key -eq '1')
    $maxGap = 0; for ($j = 1; $j -lt $keyIdx.Count; $j++) { $maxGap = [math]::Max($maxGap, $keyIdx[$j] - $keyIdx[$j - 1]) }
    if ($keyIdx.Count -gt 0) { $maxGap = [math]::Max($maxGap, $rows.Count - $keyIdx[-1]) }
    $r.metrics.key_frames = $keyIdx.Count; $r.metrics.longest_key_distance = $maxGap
    $r.checks['key_distance_le_2_gop'] = ($keyIdx.Count -gt 0 -and $maxGap -le 2 * $gop)
    if ($AllowTruncated) { $r.checks.Remove('decodes_without_any_error'); $r.checks.Remove('ffprobe_frames_equal_packets') }
    # quality on reference frames (NV12 dumped from the converter by the feed)
    if ($refIdx.Count -gt 0) {
        $refs = @($refIdx | Where-Object { Test-Path -LiteralPath (Join-Path $videoDir "$label.ref-$_.nv12") })
        if ($refs.Count -gt 0) {
            $sel = ($refs | ForEach-Object { "eq(n\,$_)" }) -join '+'
            $decY = Join-Path $videoDir "$label.dec.yuv"; $refY = Join-Path $videoDir "$label.ref.yuv"
            & ffmpeg -hide_banner -loglevel error -i $mp4 -vf "select='$sel'" -fps_mode passthrough -pix_fmt nv12 -f rawvideo -y $decY 2>&1 | Out-Null
            $fs = [IO.File]::Create($refY); foreach ($n in $refs) { $b = [IO.File]::ReadAllBytes((Join-Path $videoDir "$label.ref-$n.nv12")); $fs.Write($b, 0, $b.Length) }; $fs.Close()
            $q = & ffmpeg -hide_banner -f rawvideo -pix_fmt nv12 -s 1920x1080 -i $decY -f rawvideo -pix_fmt nv12 -s 1920x1080 -i $refY -lavfi '[0][1]psnr;[0][1]ssim' -f null - 2>&1 | Out-String
            $mp = [regex]::Match($q, 'PSNR y:([\d\.inf]+) u:([\d\.inf]+) v:([\d\.inf]+) average:([\d\.inf]+) min:([\d\.inf]+) max:([\d\.inf]+)')
            $ms = [regex]::Match($q, 'SSIM Y:([\d\.]+) \([\d\.inf]+\) U:([\d\.]+) \([\d\.inf]+\) V:([\d\.]+) \([\d\.inf]+\) All:([\d\.]+)')
            $r.metrics.reference_frames = $refs.Count
            $r.metrics.psnr_avg_db = if ($mp.Success) { [double]$mp.Groups[4].Value } else { $null }
            $r.metrics.psnr_min_db = if ($mp.Success) { [double]$mp.Groups[5].Value } else { $null }
            $r.metrics.psnr_y_db = if ($mp.Success) { [double]$mp.Groups[1].Value } else { $null }
            $r.metrics.ssim_all = if ($ms.Success) { [double]$ms.Groups[4].Value } else { $null }
            $r.metrics.ssim_y = if ($ms.Success) { [double]$ms.Groups[1].Value } else { $null }
            $r.checks['psnr_floor_20db'] = ($mp.Success -and [double]$mp.Groups[4].Value -ge 20)
            foreach ($f in $decY, $refY) { if ($f.StartsWith((Resolve-Path -LiteralPath $videoDir).Path)) { Remove-Item -LiteralPath $f -Force } }
        }
    }
    $r.metrics.mp4_sha256 = if (Test-Path -LiteralPath $mp4) { (Get-FileHash -LiteralPath $mp4 -Algorithm SHA256).Hash } else { $null }
    $r.ok = (@($r.checks.Keys | Where-Object { -not $r.checks[$_] }).Count -eq 0)
    [pscustomobject]$r
}
function Start-MfSource([string]$dir, [string]$tag, [double]$dur, [string]$scene, [string]$luid, [int]$w = 1920, [int]$h = 1080, [int]$fps = 60, [string[]]$extra = @()) {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $ready = Join-Path $dir "ready-$tag.txt"; $log = Join-Path $dir "src-$tag.csv"
    if (Test-Path -LiteralPath $ready) { Remove-Item -LiteralPath $ready }
    $a = @('--ready-file', $ready, '--log-file', $log, '--mode', 'animate', '--w', $w, '--h', $h, '--fps', $fps, '--duration-s', $dur, '--scene', $scene, '--adapter-luid', $luid) + $extra
    $p = Start-Process -FilePath $exe.src -ArgumentList $a -PassThru -WindowStyle Hidden
    Register-MfPid $p.Id
    for ($i = 0; $i -lt 150 -and -not (Test-Path -LiteralPath $ready); $i++) { Start-Sleep -Milliseconds 200 }
    if (-not (Test-Path -LiteralPath $ready)) { try { $p.Kill() } catch {}; throw "source $tag did not become ready" }
    [pscustomobject]@{ Proc = $p; Ready = $ready; Log = $log; Tag = $tag }
}
function Stop-MfSource($s) { if (-not $s.Proc.WaitForExit(5000)) { try { $s.Proc.Kill() } catch {}; $s.Proc.WaitForExit(5000) | Out-Null } }
function Start-MfSession([string]$wrkExe, [string]$ready, [double]$dur, [string]$tag, [string[]]$supExtra, [string[]]$workerArgs) {
    $rep = Join-Path $OutDir "report-$tag.json"; $out = Join-Path $OutDir "outcome-$tag.json"
    foreach ($f in $rep, $out) { if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f } }
    $a = @('run', '--worker-exe', $wrkExe, '--ready-file', $ready, '--duration-s', $dur, '--report', $rep, '--out', $out) + $supExtra + @('--') + $workerArgs
    $p = Start-Process -FilePath $exe.sup -ArgumentList $a -PassThru -WindowStyle Hidden
    Register-MfPid $p.Id
    [pscustomobject]@{ Proc = $p; Report = $rep; Out = $out; Tag = $tag }
}
function Wait-MfSession($sess, [int]$extraS = 60) {
    $sess.Proc.WaitForExit(([int]$extraS + 120) * 1000) | Out-Null
    if (-not $sess.Proc.HasExited) { try { $sess.Proc.Kill() } catch {} }
    @{ Code = $sess.Proc.ExitCode; Outcome = (Read-MfJson $sess.Out); Report = (Read-MfJson $sess.Report) }
}
function Get-MfWorkerPid([int]$supervisorId) {
    # the worker is the child of THIS run's supervisor (never a worker of another, parallel run)
    for ($i = 0; $i -lt 200; $i++) {
        foreach ($c in @(Get-MfChildPids $supervisorId)) { $cp = Get-Process -Id $c -ErrorAction SilentlyContinue; if ($cp -and $cp.ProcessName -like 'mf-worker*') { Register-MfPid $c; return $c } }
        Start-Sleep -Milliseconds 100
    }
    $null
}
function Invoke-MfMonitor([string]$label, [int]$targetPid, [double]$dur, [double]$warm, [string]$profile) {
    $hdir = Join-Path $OutDir "harness-$label"; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
    $prof = @(Get-MfHarnessProfileArgs $profile)
    $a = @('monitor', '--pid', $targetPid, '--label', $label, '--duration-s', $dur, '--warmup-s', $warm, '--out', $hdir) + $prof
    & $exe.har @a 2>&1 | Out-Null
    $rd = Get-ChildItem -LiteralPath $hdir -Directory | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
    @{ Dir = $rd; Summary = (Read-MfJson (Join-Path $rd 'summary.json')) }
}
function Start-MfMonitor([string]$label, [int]$targetPid, [double]$dur, [double]$warm, [string]$profile) {
    $hdir = Join-Path $OutDir "harness-$label"; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
    $a = @('monitor', '--pid', $targetPid, '--label', $label, '--duration-s', $dur, '--warmup-s', $warm, '--out', $hdir) + @(Get-MfHarnessProfileArgs $profile)
    $hp = Start-Process -FilePath $exe.har -ArgumentList $a -PassThru -WindowStyle Hidden
    Register-MfPid $hp.Id
    $hp
}
function Get-MfRunDir([string]$label) { $h = Join-Path $OutDir "harness-$label"; Get-ChildItem -LiteralPath $h -Directory | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName }
function Get-MfEngineTable([string]$gpuCsv, [string]$luid) {
    if (-not (Test-Path -LiteralPath $gpuCsv)) { return @() }
    $rows = @(Import-Csv -LiteralPath $gpuCsv | Where-Object { $_.kind -eq 'engine_util_pct' -and $_.luid -ieq $luid })
    @($rows | Group-Object name | ForEach-Object { [pscustomobject]@{ engine = $_.Name; mean_pct = [math]::Round(($_.Group | ForEach-Object { [double]$_.value } | Measure-Object -Average).Average, 3); max_pct = [math]::Round(($_.Group | ForEach-Object { [double]$_.value } | Measure-Object -Maximum).Maximum, 3); samples = $_.Count } })
}
function Get-MfMemory([string]$gpuCsv, [string]$luid) {
    if (-not (Test-Path -LiteralPath $gpuCsv)) { return $null }
    $rows = @(Import-Csv -LiteralPath $gpuCsv | Where-Object { $_.luid -ieq $luid -and $_.kind -like 'mem_*' -and $_.value -ne 'NA' })
    $o = [ordered]@{}
    foreach ($k in 'mem_dedicated_bytes', 'mem_shared_bytes') { $v = @($rows | Where-Object kind -eq $k | ForEach-Object { [double]$_.value }); if ($v.Count) { $o[$k] = @{ first_mib = [math]::Round($v[0] / $MiB, 1); last_mib = [math]::Round($v[-1] / $MiB, 1); max_mib = [math]::Round(($v | Measure-Object -Maximum).Maximum / $MiB, 1) } } }
    $o
}
function Find-MfJsonKey($obj, [string]$key) {
    if ($null -eq $obj -or $obj -is [string] -or $obj -is [ValueType]) { return $null }
    if ($obj -is [System.Collections.IEnumerable] -and $obj -isnot [System.Management.Automation.PSCustomObject]) { foreach ($x in $obj) { $r = Find-MfJsonKey $x $key; if ($null -ne $r) { return $r } }; return $null }
    foreach ($pr in $obj.PSObject.Properties) {
        if ($pr.Name -eq $key) { return $pr.Value }
        $r = Find-MfJsonKey $pr.Value $key; if ($null -ne $r) { return $r }
    }
    $null
}
function Test-MfVendorMatch([string]$mft, [string]$key) { $mft -like "*$key*" -or ($key -eq 'AMD' -and $mft -like 'AMD*') }
function Get-MfSlotPtsSet([string]$slotLog) {
    $set = [System.Collections.Generic.HashSet[int64]]::new()
    foreach ($l in [IO.File]::ReadLines($slotLog)) { if ($l.StartsWith('F,')) { $f = $l.Split(','); [void]$set.Add([int64][math]::Floor([double]$f[2] / 100)) } }
    , $set
}

foreach ($sc in $Scenarios) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $d = Join-Path $OutDir ($sc.ToLower() + '-' + (Get-Date -Format 'HHmmss'))
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    try {
        switch -Regex ($sc) {
            '^D01$' {
                $f = Join-Path $d 'inventory.json'
                & $exe.enc inventory --out $f 2>&1 | Out-Null; $code = $LASTEXITCODE
                $j = Read-MfJson $f
                $ok = ($code -eq 0) -and $j -and ([string]$j.nvenc_runtime -like 'NVENC API*') -and ([string]$j.amf_runtime -like 'AMF runtime*')
                Add-MfResult 'D01' 'encoder capability inventory' ("$($j.nvenc_runtime) | $($j.amf_runtime) | H264 MFTs: $((@($j.hardware_encoder_mfts_any_adapter_h264) | Select-Object -Unique) -join ', ') | HEVC MFTs: $((@($j.hardware_encoder_mfts_any_adapter_hevc) | Select-Object -Unique) -join ', ')") $(if ($ok) { 'PASS' } else { 'FAIL' }) $f @{ inventory = $j; adapters = $ad }
            }
            '^D0[23]$' {
                $key = if ($sc -eq 'D02') { 'nv' } else { 'amd' }; $v = $Vend[$key]
                $label = "smoke-$key"
                & $v.encExe feed --scene dynamic --codec h264 --rc cbr:20000000 --frames 600 --adapter-luid $v.luid --label $label --out-dir $videoDir --dump-frames 100,300 --out (Join-Path $d 'feed.json') 2>&1 | Out-Null
                $code = $LASTEXITCODE; $r = Read-MfJson (Join-Path $d 'feed.json')
                $st = if ($r) { Test-MfStream $label 'h264' $r.packets 120 @(100, 300) } else { $null }
                $vendorOk = $r -and (Test-MfVendorMatch $r.mft $v.mftLike)
                $ok = ($code -eq 0) -and $st -and $st.ok -and ($r.packets -eq $r.frames_submitted) -and $vendorOk
                Add-MfResult $sc "$($v.name) H.264 smoke (hardware MFT, 600 frames, CBR 20 Mb/s)" ("exit=$code mft=$($r.mft) packets=$($r.packets)/$($r.frames_submitted) avg=$([math]::Round($r.average_bitrate_bps/1e6,2)) Mb/s psnr=$($st.metrics.psnr_avg_db) ssim=$($st.metrics.ssim_all) speed=$([math]::Round($r.encode_speed_x_realtime,2))x init=$([math]::Round($r.init_ms,0))ms failed=[$((@($st.checks.Keys | Where-Object { -not $st.checks[$_] })) -join ',')]") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ feed = $r; stream = $st }
                Remove-MfVideoFiles $label
            }
            '^D0[46]$|^D04D06$' {
                # D04 (integration) and D06 (V4) share the runs: baseline (no encoding, 30 s) and encoding (D04 duration) per vendor
                $perVendor = @()
                foreach ($key in 'nv', 'amd') {
                    $v = $Vend[$key]; $label = "d04-$key"
                    # baseline without encoding
                    $s0 = Start-MfSource $d "b-$key" 60 'dynamic' $v.luid
                    $sess0 = Start-MfSession $v.wrkExe $s0.Ready 30 "d06b-$key" @() @('--sched-fps', 60, '--verify', 0, '--adapter-luid', $v.luid)
                    $wp0 = Get-MfWorkerPid $sess0.Proc.Id; Start-Sleep -Seconds 2
                    $mon0 = Invoke-MfMonitor "base-$key" $wp0 22 5 'Gpu'
                    $res0 = Wait-MfSession $sess0 30; Stop-MfSource $s0; Stop-MfOwn
                    # encoding run
                    $s1 = Start-MfSource $d "e-$key" ($Cfg.d04 + 40) 'dynamic' $v.luid
                    $slot = Join-Path $d "slots-$key.csv"
                    $sess1 = Start-MfSession $v.wrkExe $s1.Ready $Cfg.d04 "d04-$key" @() @('--sched-fps', 60, '--verify', 0, '--adapter-luid', $v.luid, '--slot-log', $slot, '--encode', 'h264', '--rc', 'vbr:20000000:30000000', '--gop', 120, '--enc-dir', $videoDir, '--enc-label', $label)
                    $wp1 = Get-MfWorkerPid $sess1.Proc.Id; Start-Sleep -Seconds 2
                    $mon1 = Invoke-MfMonitor "enc-$key" $wp1 ($Cfg.d04 - 8) 5 'Gpu'
                    $res1 = Wait-MfSession $sess1 30; Stop-MfSource $s1
                    $e = $res1.Report.encoder; $sch = $res1.Report.scheduler
                    $st = if ($e) { Test-MfStream $label 'h264' ([int]$e.packets) 120 } else { $null }
                    $slotSet = if (Test-Path -LiteralPath $slot) { Get-MfSlotPtsSet $slot } else { $null }
                    $subset = $true; if ($slotSet -and (Test-Path (Join-Path $videoDir "$label.pts.csv"))) { foreach ($row in Import-Csv (Join-Path $videoDir "$label.pts.csv")) { if (-not $slotSet.Contains([int64]$row.pts_100ns)) { $subset = $false; break } } }
                    $offered = [double]$e.frames_offered_by_scheduler
                    $c = [ordered]@{
                        outcome_normal_end = ($res1.Outcome.reason -eq 'normal_end')
                        no_first_error = ([string]$e.first_error -eq '')
                        refused_le_0_1pct = (([double]$e.refused_by_encoder_or_converter) -le 0.001 * $offered)
                        no_overload_drops = ($e.overload_drops_ring_full -eq 0)
                        drain_ok = ($e.drain_ok -eq $true)
                        packets_equal_accepted = ($e.packets -eq $e.frames_accepted_by_encoder)
                        skipped_slots_le_0_1pct = ($sch.skipped_slots -le 0.001 * ($sch.emitted_new + $sch.emitted_repeated + $sch.skipped_slots))
                        leased_zero = ($res1.Report.texture_pool.leased_at_end -eq 0)
                        stream_clean = ($st -and $st.ok)
                        pts_subset_of_slot_pts = $subset
                        hardware_vendor_matches_adapter = (Test-MfVendorMatch $e.mft $v.mftLike)
                    }
                    $fails = @($c.Keys | Where-Object { -not $c[$_] })
                    # V4
                    $engE = Get-MfEngineTable (Join-Path $mon1.Dir 'gpu.csv') $v.luid; $engB = Get-MfEngineTable (Join-Path $mon0.Dir 'gpu.csv') $v.luid
                    $enc = @($engE | Where-Object { $_.engine -match 'Encode|VCE|Codec' })
                    $vidAll = @($engE | Where-Object { $_.engine -match 'Video|Encode|VCE|Codec|Decode' } | ForEach-Object { "$($_.engine)=$($_.mean_pct)%" })
                    $cmp = @($enc | ForEach-Object { $n = $_.engine; $b = $engB | Where-Object { $_.engine -eq $n }; [pscustomobject]@{ engine = $n; encode_mean = $_.mean_pct; encode_max = $_.max_pct; baseline_mean = $(if ($b) { $b.mean_pct } else { 0 }) } })
                    $v4 = @($cmp | Where-Object { $_.encode_mean -gt $_.baseline_mean + 1 }).Count -gt 0
                    $perVendor += [pscustomobject]@{ vendor = $v.name; luid = $v.luid; failed = $fails; encoder = $e; scheduler = $sch; outcome = $res1.Outcome; stream = $st; v4_confirmed = $v4; video_engines_all_mean = $vidAll; video_engine_comparison = $cmp; engines_encoding = $engE; engines_baseline = $engB; memory_encoding = (Get-MfMemory (Join-Path $mon1.Dir 'gpu.csv') $v.luid); memory_baseline = (Get-MfMemory (Join-Path $mon0.Dir 'gpu.csv') $v.luid); worker_private_mib = ($mon1.Summary.metrics.private_bytes.last / $MiB); worker_cpu_pct_machine_mean = $mon1.Summary.metrics.cpu_pct_total.mean; harness_gpu_sampling = $mon1.Summary.sampling }
                    Remove-MfVideoFiles $label
                    Stop-MfOwn
                }
                $d04ok = (@($perVendor | Where-Object { $_.failed.Count -gt 0 }).Count -eq 0)
                Add-MfResult 'D04' 'integration WGC-scheduler-encoder through the worker' (($perVendor | ForEach-Object { "$($_.vendor): frames $($_.encoder.frames_accepted_by_encoder)/$($_.encoder.frames_offered_by_scheduler) packets=$($_.encoder.packets) avg=$([math]::Round($_.encoder.average_bitrate_bps/1e6,2))Mb/s latency p50=$([math]::Round($_.encoder.encode_latency_ms_submit_to_packet.p50,1))ms max_in_flight=$($_.encoder.max_frames_in_flight) failed=[$($_.failed -join ',')]" }) -join ' | ') $(if ($d04ok) { 'PASS' } else { 'FAIL' }) $d @{ per_vendor = $perVendor }
                Add-MfResult 'D06' 'V4: hardware encoding engine activity per process and LUID' (($perVendor | ForEach-Object { "$($_.vendor): V4 $(if ($_.v4_confirmed) { 'CONFIRMED' } else { 'NOT CONFIRMED' }) engines: " + (($_.video_engine_comparison | ForEach-Object { "$($_.engine) enc=$($_.encode_mean)% base=$($_.baseline_mean)%" }) -join '; ') }) -join ' | ') $(if (@($perVendor | Where-Object { -not $_.v4_confirmed }).Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ per_vendor = ($perVendor | ForEach-Object { @{ vendor = $_.vendor; luid = $_.luid; v4_confirmed = $_.v4_confirmed; video_engine_comparison = $_.video_engine_comparison; engines_encoding = $_.engines_encoding; engines_baseline = $_.engines_baseline; memory_encoding = $_.memory_encoding; memory_baseline = $_.memory_baseline } }) }
            }
            '^D05$' {
                $rows = @()
                foreach ($combo in @(@('nv', 'nv'), @('amd', 'nv'), @('nv', 'amd'), @('amd', 'amd'))) {
                    $r = $Vend[$combo[0]]; $c = $Vend[$combo[1]]; $label = "d05-$($combo[0])-$($combo[1])"
                    $row = [ordered]@{ render = $r.name; render_luid = $r.luid; capture_encode = $c.name; capture_luid = $c.luid; status = 'FAIL'; note = '' }
                    try {
                        $s = Start-MfSource $d $label ($Cfg.d05 + 30) 'dynamic' $r.luid
                        $sess = Start-MfSession $c.wrkExe $s.Ready $Cfg.d05 $label @() @('--sched-fps', 60, '--verify', 0, '--adapter-luid', $c.luid, '--encode', 'h264', '--rc', 'vbr:20000000:30000000', '--gop', 120, '--enc-dir', $videoDir, '--enc-label', $label)
                        $res = Wait-MfSession $sess 30; Stop-MfSource $s
                        $e = $res.Report.encoder
                        if ($e) {
                            $st = Test-MfStream $label 'h264' ([int]$e.packets) 120
                            $ok = ($res.Outcome.reason -eq 'normal_end') -and $st.ok -and ($e.frames_offered_by_scheduler -ge $(if ($Mini) { 100 } else { 1000 })) -and ([string]$e.first_error -eq '')
                            $row.status = if ($ok) { 'PASS' } else { 'FAIL' }
                            $row.frames_offered = $e.frames_offered_by_scheduler; $row.packets = $e.packets; $row.avg_mbps = [math]::Round($e.average_bitrate_bps / 1e6, 2); $row.mft = $e.mft; $row.latency_p50_ms = $e.encode_latency_ms_submit_to_packet.p50; $row.skipped_slots = $res.Report.scheduler.skipped_slots; $row.capture_adapter = $res.Report.capture_adapter_name; $row.gpu_copies = $e.gpu_copies_per_frame; $row.cross_adapter = ($r.luid -ne $c.luid); $row.stream_failed = @($st.checks.Keys | Where-Object { -not $st.checks[$_] })
                        } else { $row.note = "no encoder report: outcome=$($res.Outcome.reason) error=$($res.Outcome.worker_error)" }
                    } catch { $row.note = $_.Exception.Message }
                    Remove-MfVideoFiles $label; Stop-MfOwn
                    $rows += [pscustomobject]$row
                }
                $bad = @($rows | Where-Object status -ne 'PASS').Count
                Add-MfResult 'D05' 'adapter matrix (render -> capture+encode)' (($rows | ForEach-Object { "$($_.render)->$($_.capture_encode): $($_.status) $(if ($_.note) { $_.note } else { "frames=$($_.frames_offered) avg=$($_.avg_mbps)Mb/s lat=$([math]::Round([double]$_.latency_p50_ms,1))ms" })" }) -join ' | ') $(if ($bad -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ rows = $rows }
            }
            '^D0[789]$|^D0789$' {
                # feed matrix for one lane (NV or AMD); ids D07 (SIMPLE), D08 (DYNAMIC), D09 (H.264 vs HEVC) are rolled up from the rows
                if (-not $Lane) { throw 'D0789 needs -Lane NV or AMD' }
                $key = $Lane.ToLower(); $v = $Vend[$key]
                $plan = @()
                foreach ($scene in 'simple', 'dynamic') { foreach ($rc in 'cqp:23', 'vbr:20000000:30000000', 'cbr:20000000') { $plan += , @($scene, 'h264', $rc) } }
                foreach ($scene in 'simple', 'dynamic') { if ($key -eq 'nv' -or $env:MF_AMF_HEVC -eq '1') { $plan += , @($scene, 'hevc', 'vbr:20000000:30000000') } }
                $rows = @()
                foreach ($planItem in $plan) {
                    $scene = $planItem[0]; $codec = $planItem[1]; $rc = $planItem[2]
                    $label = "m-$key-$codec-$scene-$($rc -replace ':','_')"
                    $lim = Test-MfLimits
                    if (-not $lim.ok) { $rows += [pscustomobject]@{ label = $label; status = 'BLOCKED'; note = "limits: $($lim | ConvertTo-Json -Compress)" }; continue }
                    $feedJson = Join-Path $d "$label.json"
                    $t = [Diagnostics.Stopwatch]::StartNew()
                    & $v.encExe feed --scene $scene --codec $codec --rc $rc --frames $Cfg.frames --gop 120 --adapter-luid $v.luid --label $label --out-dir $videoDir --dump-frames ($Cfg.refs -join ',') --out $feedJson 2>&1 | Out-Null
                    $code = $LASTEXITCODE; $wall = $t.Elapsed.TotalSeconds
                    $r = Read-MfJson $feedJson
                    if (-not $r) { $rows += [pscustomobject]@{ label = $label; status = 'FAIL'; note = "feed exit $code, no report" }; continue }
                    $t.Restart()
                    $st = Test-MfStream $label $codec ([int]$r.packets) 120 $Cfg.refs
                    $anaS = $t.Elapsed.TotalSeconds
                    $ok = ($code -eq 0) -and $st.ok -and ($r.packets -eq $Cfg.frames) -and (Test-MfVendorMatch $r.mft $v.mftLike)
                    $secs = $r.video_seconds
                    $rows += [pscustomobject]@{ label = $label; status = $(if ($ok) { 'PASS' } else { 'FAIL' }); encoder = $v.name; codec = $codec; scene = $scene.ToUpper(); rc = $rc; mft = $r.mft; stream_bytes = $r.stream_bytes; stream_mb = [math]::Round($r.stream_mb, 2); stream_mib = [math]::Round($r.stream_mib, 2); avg_mbps = [math]::Round($r.average_bitrate_bps / 1e6, 3); max1s_mbps = [math]::Round($r.max_bitrate_1s_window_bps / 1e6, 3); max5s_mbps = [math]::Round($r.max_bitrate_5s_window_bps / 1e6, 3); video_seconds = $secs; key_frames = $r.key_frames; psnr_avg_db = $st.metrics.psnr_avg_db; psnr_min_db = $st.metrics.psnr_min_db; ssim_all = $st.metrics.ssim_all; applied = $r.rate_control_applied_by_driver; encode_wall_s = [math]::Round($wall, 1); speed_x_realtime_lane = [math]::Round($r.encode_speed_x_realtime, 2); analysis_wall_s = [math]::Round($anaS, 1); raw_sha256 = $st.metrics.raw_sha256; mp4_bytes = $st.metrics.mp4_bytes; failed = @($st.checks.Keys | Where-Object { -not $st.checks[$_] }); ffprobe_frames = $st.metrics.ffprobe.nb_read_frames; pts_gaps = $st.metrics.pts_gaps_slots; color_range = $st.metrics.ffprobe.color_range; color_space = $st.metrics.ffprobe.color_space; init_ms = $r.init_ms }
                    # keep only the primary VBR streams for inspection; CQP/CBR streams are large and are deleted after analysis (hashes are kept)
                    if (-not ($rc -like 'vbr*' -and $codec -eq 'h264' -and $scene -eq 'dynamic')) { Remove-MfVideoFiles $label }
                    foreach ($n in $Cfg.refs) { $rf = Join-Path $videoDir "$label.ref-$n.nv12"; if (Test-Path -LiteralPath $rf) { Remove-Item -LiteralPath $rf -Force } }
                }
                $bad = @($rows | Where-Object status -ne 'PASS').Count
                Add-MfResult "D0789-$($Lane.ToUpper())" "feed matrix lane $($Lane.ToUpper()) (SIMPLE/DYNAMIC x rate control, HEVC)" (($rows | ForEach-Object { "$($_.label): $($_.status) $($_.stream_mb)MB avg=$($_.avg_mbps)Mb/s max1s=$($_.max1s_mbps)Mb/s psnr=$($_.psnr_avg_db) ssim=$($_.ssim_all)" }) -join ' | ') $(if ($bad -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ rows = $rows; frames_per_run = $Cfg.frames; note = 'lanes may run concurrently; lane speeds are not performance results' }
            }
            '^D11$' {
                $v = $Vend['nv']; $label = 'd11-nv'
                $lim = Test-MfLimits; if (-not $lim.ok) { throw "limits: $($lim | ConvertTo-Json -Compress)" }
                $s = Start-MfSource $d 'd11' ($Cfg.d11 + 40) 'dynamic' $v.luid
                $slot = Join-Path $d 'slots.csv'
                $sess = Start-MfSession $v.wrkExe $s.Ready $Cfg.d11 'd11' @() @('--sched-fps', 60, '--verify', 0, '--adapter-luid', $v.luid, '--slot-log', $slot, '--encode', 'h264', '--rc', 'vbr:20000000:30000000', '--gop', 120, '--enc-dir', $videoDir, '--enc-label', $label)
                $wp = Get-MfWorkerPid $sess.Proc.Id; Start-Sleep -Seconds 2
                $monS = Start-MfMonitor 'd11-sup' $sess.Proc.Id ($Cfg.d11 - 12) $Cfg.warm 'Standard'
                $monSrc = Start-MfMonitor 'd11-src' $s.Proc.Id ($Cfg.d11 - 12) $Cfg.warm 'Standard'
                $monW = Invoke-MfMonitor 'd11-wrk' $wp ($Cfg.d11 - 12) $Cfg.warm 'Gpu'
                $monS.WaitForExit(30000) | Out-Null; $monSrc.WaitForExit(30000) | Out-Null
                $res = Wait-MfSession $sess 60; Stop-MfSource $s
                $e = $res.Report.encoder; $sch = $res.Report.scheduler
                $hw = $monW.Summary; $hs = Read-MfJson (Join-Path (Get-MfRunDir 'd11-sup') 'summary.json'); $hsrc = Read-MfJson (Join-Path (Get-MfRunDir 'd11-src') 'summary.json')
                $rw = Import-Csv -LiteralPath (Join-Path $monW.Dir 'samples.csv')
                $w = @($rw | Where-Object { [double]$_.t_mono_ms -ge ($Cfg.warm * 1000) -and $_.private_bytes -ne 'NA' }); $growth = if ($w.Count -ge 2) { ([double]$w[-1].private_bytes - [double]$w[0].private_bytes) / $MiB } else { $null }
                $st = if ($e) { Test-MfStream $label 'h264' ([int]$e.packets) 120 } else { $null }
                $offered = [double]$e.frames_offered_by_scheduler
                $cpuTotal = [double]$hw.metrics.cpu_pct_total.mean + [double]$hs.metrics.cpu_pct_total.mean + [double]$hw.harness_self.cpu_pct_of_machine
                $c = [ordered]@{
                    outcome_normal_end = ($res.Outcome.reason -eq 'normal_end')
                    accepted_ge_99_9pct = (($e.frames_accepted_by_encoder / [math]::Max(1, $offered)) -ge 0.999)
                    no_overload_drops = ($e.overload_drops_ring_full -eq 0)
                    skipped_slots_le_0_1pct = ($sch.skipped_slots -le 0.001 * ($sch.emitted_new + $sch.emitted_repeated + $sch.skipped_slots))
                    stream_clean = ($st -and $st.ok)
                    in_flight_le_7 = ($e.max_frames_in_flight -le 7)
                    drain_ok = ($e.drain_ok -eq $true)
                    private_not_growing = ($hw.trends.private_bytes.verdict -ne 'GROWING' -and $null -ne $growth -and $growth -le 8)
                    handles_not_growing = ($hw.trends.handles.verdict -ne 'GROWING')
                    leased_zero = ($res.Report.texture_pool.leased_at_end -eq 0)
                    cpu_total_le_10pct = ($cpuTotal -le 10)
                }
                $fails = @($c.Keys | Where-Object { -not $c[$_] })
                $eng = Get-MfEngineTable (Join-Path $monW.Dir 'gpu.csv') $v.luid
                Add-MfResult 'D11' '10-minute integrated test 1080p60 (NVENC H.264 VBR 20/30)' ("offered=$($e.frames_offered_by_scheduler) accepted=$($e.frames_accepted_by_encoder) packets=$($e.packets) skipped=$($sch.skipped_slots) avg=$([math]::Round($e.average_bitrate_bps/1e6,2))Mb/s latency p95=$([math]::Round($e.encode_latency_ms_submit_to_packet.p95,1))ms in_flight_max=$($e.max_frames_in_flight) private=$($hw.trends.private_bytes.verdict)(+$([math]::Round($growth,2))MiB) handles=$($hw.trends.handles.verdict) cpu_total=$([math]::Round($cpuTotal,2))% failed=[$($fails -join ',')]") $(if ($fails.Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ failed = $fails; encoder = $e; scheduler = $sch; outcome = $res.Outcome; stream = $st; worker = @{ private_verdict = $hw.trends.private_bytes.verdict; private_growth_mib = $growth; handles_verdict = $hw.trends.handles.verdict; handles_first_last = @($hw.metrics.handles.first, $hw.metrics.handles.last); ws_max_mib = ($hw.metrics.working_set.max / $MiB); cpu_pct_total_mean = $hw.metrics.cpu_pct_total.mean; cpu_pct_core_mean = $hw.metrics.cpu_pct_core.mean; threads = $hw.availability.threads }; supervisor = @{ cpu_pct_total_mean = $hs.metrics.cpu_pct_total.mean; cpu_pct_core_mean = $hs.metrics.cpu_pct_core.mean; handles_first_last = @($hs.metrics.handles.first, $hs.metrics.handles.last); ws_max_mib = ($hs.metrics.working_set.max / $MiB) }; source_generator = @{ cpu_pct_total_mean = $hsrc.metrics.cpu_pct_total.mean; cpu_pct_core_mean = $hsrc.metrics.cpu_pct_core.mean; ws_max_mib = ($hsrc.metrics.working_set.max / $MiB) }; harness = @{ cpu_pct_of_machine = $hw.harness_self.cpu_pct_of_machine; sampling = $hw.sampling }; cpu_total_worker_supervisor_harness_pct_of_machine = $cpuTotal; engines = $eng; memory = (Get-MfMemory (Join-Path $monW.Dir 'gpu.csv') $v.luid); video_bytes = $st.metrics.raw_bytes; write_throughput_mib_s = ($st.metrics.raw_bytes / $MiB / $Cfg.d11) }
            }
            '^D12$' {
                $v = $Vend['nv']; $rows = @()
                foreach ($case in @(@('consumer-delay-40ms', @('--sink-delay-ms', 40)), @('encoder-stall-1500ms-every-5s', @('--enc-test-stall-ms', 1500)))) {
                    $label = "d12-$($case[0])"
                    $s = Start-MfSource $d $label 60 'dynamic' $v.luid
                    $sess = Start-MfSession $v.wrkExe $s.Ready 20 $label @() (@('--sched-fps', 60, '--verify', 0, '--adapter-luid', $v.luid, '--encode', 'h264', '--rc', 'vbr:20000000:30000000', '--gop', 120, '--enc-dir', $videoDir, '--enc-label', $label) + $case[1])
                    $res = Wait-MfSession $sess 30; Stop-MfSource $s
                    $e = $res.Report.encoder; $st = if ($e) { Test-MfStream $label 'h264' ([int]$e.packets) 120 } else { $null }
                    $ok = ($res.Outcome.reason -eq 'normal_end') -and $e -and ($e.max_frames_in_flight -le 7) -and ($res.Report.texture_pool.leased_at_end -eq 0) -and ($e.packets -eq $e.frames_accepted_by_encoder) -and $st.ok -and $(if ($case[0] -like 'encoder-stall*') { ($e.refused_by_encoder_or_converter -gt 0) } else { $true })
                    $rows += [pscustomobject]@{ case = $case[0]; ok = [bool]$ok; offered = $e.frames_offered_by_scheduler; accepted = $e.frames_accepted_by_encoder; packets = $e.packets; refused = $e.refused_by_encoder_or_converter; overload_drops = $e.overload_drops_ring_full; max_in_flight = $e.max_frames_in_flight; skipped_slots = $res.Report.scheduler.skipped_slots; skipped_intervals = $res.Report.scheduler.skipped_intervals; pts_gaps = $st.metrics.pts_gaps_slots; leased = $res.Report.texture_pool.leased_at_end; failed = @($st.checks.Keys | Where-Object { -not $st.checks[$_] }) }
                    Remove-MfVideoFiles $label; Stop-MfOwn
                }
                Add-MfResult 'D12' 'overload, queues and skipped slots' (($rows | ForEach-Object { "$($_.case): $(if ($_.ok) { 'ok' } else { 'FAIL' }) offered=$($_.offered) accepted=$($_.accepted) refused=$($_.refused) skipped=$($_.skipped_slots) max_in_flight=$($_.max_in_flight) pts_gaps=$($_.pts_gaps)" }) -join ' | ') $(if (@($rows | Where-Object { -not $_.ok }).Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ rows = $rows }
            }
            '^D13$' {
                $v = $Vend['nv']; $rows = @()
                $encArgs = { param($label, $extra) @('--sched-fps', 60, '--verify', 0, '--adapter-luid', $v.luid, '--encode', 'h264', '--rc', 'vbr:20000000:30000000', '--gop', 120, '--enc-dir', $videoDir, '--enc-label', $label) + $extra }
                # (a) cancel, (b) timeout
                foreach ($case in @(@('cancel-6s', @('--cancel-after-s', 6), 'cancelled'), @('timeout-5s', @('--timeout-s', 5), 'timeout'))) {
                    $label = "d13-$($case[0])"; $s = Start-MfSource $d $label 60 'dynamic' $v.luid
                    $sess = Start-MfSession $v.wrkExe $s.Ready 30 $label $case[1] (& $encArgs $label @())
                    $res = Wait-MfSession $sess 30; Stop-MfSource $s
                    $e = $res.Report.encoder; $st = if ($e) { Test-MfStream $label 'h264' ([int]$e.packets) 120 } else { $null }
                    $ok = ($res.Outcome.reason -eq $case[2]) -and $e -and ($e.drain_ok -eq $true) -and ($e.packets -eq $e.frames_accepted_by_encoder) -and $st.ok -and ($res.Report.texture_pool.leased_at_end -eq 0) -and (-not $res.Outcome.forced_termination)
                    $rows += [pscustomobject]@{ case = $case[0]; ok = [bool]$ok; reason = $res.Outcome.reason; stop_to_exit_ms = $res.Outcome.stop_to_exit_ms; packets = $e.packets; accepted = $e.frames_accepted_by_encoder; drain_ok = $e.drain_ok; decoded_frames = $st.metrics.ffprobe.nb_read_frames }
                    Remove-MfVideoFiles $label; Stop-MfOwn
                }
                # (c) abrupt worker kill, then the next session works
                $label = 'd13-kill-6s'; $s = Start-MfSource $d $label 90 'dynamic' $v.luid
                $sess = Start-MfSession $v.wrkExe $s.Ready 30 $label @('--kill-after-s', 6) (& $encArgs $label @())
                $res = Wait-MfSession $sess 30
                $st = Test-MfStream $label 'h264' 0 120 -AllowTruncated
                $raw = Join-Path $videoDir "$label.h264"
                $decK = & ffmpeg -hide_banner -v error -f h264 -i $raw -f null - 2>&1 | Out-String
                $nk = & ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames -of csv=p=0 -f h264 $raw 2>&1 | Out-String
                $label2 = 'd13-after-kill'
                $sess2 = Start-MfSession $v.wrkExe $s.Ready 6 $label2 @() (& $encArgs $label2 @())
                $res2 = Wait-MfSession $sess2 30; Stop-MfSource $s
                $e2 = $res2.Report.encoder; $st2 = if ($e2) { Test-MfStream $label2 'h264' ([int]$e2.packets) 120 } else { $null }
                $rows += [pscustomobject]@{ case = 'abrupt-kill-6s'; ok = [bool](($res.Outcome.reason -eq 'killed_by_test') -and ([int]($nk.Trim() -replace '[^\d]', '') -gt 100)); reason = $res.Outcome.reason; partial_stream_frames = $nk.Trim(); partial_stream_decoder_messages = $decK.Trim().Substring(0, [math]::Min(200, $decK.Trim().Length)); raw_bytes = $st.metrics.raw_bytes }
                $rows += [pscustomobject]@{ case = 'next-session-after-kill'; ok = [bool](($res2.Outcome.reason -eq 'normal_end') -and $st2.ok); reason = $res2.Outcome.reason; packets = $e2.packets }
                Remove-MfVideoFiles $label; Remove-MfVideoFiles $label2; Stop-MfOwn
                # (d) source closed mid-encode
                $label = 'd13-source-closed'
                $s = Start-MfSource $d $label 60 'dynamic' $v.luid 1920 1080 60 @('--close-after-s', 6)
                $sess = Start-MfSession $v.wrkExe $s.Ready 30 $label @() (& $encArgs $label @())
                $res = Wait-MfSession $sess 30; Stop-MfSource $s
                $e = $res.Report.encoder; $st = if ($e) { Test-MfStream $label 'h264' ([int]$e.packets) 120 } else { $null }
                $rows += [pscustomobject]@{ case = 'source-closed-6s'; ok = [bool](($res.Outcome.reason -like 'source_lost:*') -and $e -and ($e.drain_ok -eq $true) -and ($e.packets -eq $e.frames_accepted_by_encoder) -and $st.ok); reason = $res.Outcome.reason; packets = $e.packets; drain_ok = $e.drain_ok }
                Remove-MfVideoFiles $label; Stop-MfOwn
                # (e) missing hardware encoder: explicit error, no stream, no fallback
                $label = 'd13-no-hw-encoder'; $s = Start-MfSource $d $label 40 'dynamic' $v.luid
                $sess = Start-MfSession $v.wrkExe $s.Ready 10 $label @() (& $encArgs $label @('--enc-test-vendor', '0x8086'))
                $res = Wait-MfSession $sess 30; Stop-MfSource $s
                $strm = Join-Path $videoDir "$label.h264"
                $noStream = (-not (Test-Path -LiteralPath $strm)) -or ((Get-Item -LiteralPath $strm).Length -eq 0)
                $rows += [pscustomobject]@{ case = 'missing-hardware-encoder'; ok = [bool](($res.Outcome.reason -like 'worker_init_error:*no software fallback*') -and $noStream); reason = $res.Outcome.reason; error = $res.Outcome.worker_error }
                Remove-MfVideoFiles $label; Stop-MfOwn
                Add-MfResult 'D13' 'termination, drain, timeout, failures' (($rows | ForEach-Object { "$($_.case): $(if ($_.ok) { 'ok' } else { 'FAIL' }) $($_.reason)" }) -join ' | ') $(if (@($rows | Where-Object { -not $_.ok }).Count -eq 0 -and (Test-MfNoLeftovers)) { 'PASS' } else { 'FAIL' }) $d @{ rows = $rows }
            }
            '^D14$' {
                $v = $Vend['nv']; $label = 'd14-limit'
                $before = Test-MfLimits
                $s = Start-MfSource $d $label 40 'dynamic' $v.luid
                $sess = Start-MfSession $v.wrkExe $s.Ready 15 $label @() @('--sched-fps', 60, '--verify', 0, '--adapter-luid', $v.luid, '--encode', 'h264', '--rc', 'vbr:20000000:30000000', '--gop', 120, '--enc-dir', $videoDir, '--enc-label', $label, '--enc-max-bytes', 4000000)
                $res = Wait-MfSession $sess 30; Stop-MfSource $s
                $e = $res.Report.encoder; $size = (Get-Item -LiteralPath (Join-Path $videoDir "$label.h264")).Length
                $after = Test-MfLimits
                $ok = ($res.Outcome.reason -eq 'normal_end') -and ($e.stopped_by_size_limit -eq $true) -and ($size -le 4000000) -and ($e.stream_bytes_written -eq $size) -and ($e.drain_ok -eq $true) -and $before.ok -and $after.ok
                Add-MfResult 'D14' 'size and disk limits' ("stopped_by_size_limit=$($e.stopped_by_size_limit) stream=$size B (HARD limit 4000000; discarded packets $($e.packets_discarded_by_size_limit)) dropped_after_limit=$($e.dropped_after_size_limit) outcome=$($res.Outcome.reason) free=$($after.free_gib) GiB video_total=$($after.video_gib) GiB") $(if ($ok) { 'PASS' } else { 'FAIL' }) $d @{ encoder = $e; limits_before = $before; limits_after = $after }
                Remove-MfVideoFiles $label; Stop-MfOwn
            }
            '^D15$' {
                $cases = @()
                $vd = Join-Path $d 'inv'; New-Item -ItemType Directory -Force -Path $vd | Out-Null
                $try = { param($name, $exeP, $argv) $o = & $exeP @argv 2>&1 | Out-String; [pscustomobject]@{ case = $name; exit = $LASTEXITCODE; message = ($o.Trim() -replace '\s+', ' '); ok = ($LASTEXITCODE -in 2, 64) -and ($o.Trim().Length -gt 0) } }
                $nvl = $Vend['nv'].luid
                $cases += & $try 'feed: invalid rate control cqp:99' $exe.encD @('feed', '--scene', 'dynamic', '--codec', 'h264', '--rc', 'cqp:99', '--frames', 10, '--adapter-luid', $nvl, '--out-dir', $vd)
                $cases += & $try 'feed: unknown codec av1' $exe.encD @('feed', '--scene', 'dynamic', '--codec', 'av1', '--rc', 'cqp:23', '--frames', 10, '--adapter-luid', $nvl, '--out-dir', $vd)
                $cases += & $try 'feed: unknown scene' $exe.encD @('feed', '--scene', 'noise', '--codec', 'h264', '--rc', 'cqp:23', '--frames', 10, '--adapter-luid', $nvl, '--out-dir', $vd)
                $cases += & $try 'feed: zero frames' $exe.encD @('feed', '--scene', 'simple', '--codec', 'h264', '--rc', 'cqp:23', '--frames', 0, '--adapter-luid', $nvl, '--out-dir', $vd)
                $cases += & $try 'feed: vbr peak below mean' $exe.encD @('feed', '--scene', 'simple', '--codec', 'h264', '--rc', 'vbr:30000000:20000000', '--frames', 10, '--adapter-luid', $nvl, '--out-dir', $vd)
                $cases += & $try 'feed: NVIDIA adapter with the integrated-GPU binary (vendor MFT cannot be created)' $exe.enc @('feed', '--scene', 'simple', '--codec', 'h264', '--rc', 'cbr:20000000', '--frames', 10, '--adapter-luid', $nvl, '--out-dir', $vd)
                $cases += & $try 'feed: unknown adapter luid' $exe.encD @('feed', '--scene', 'simple', '--codec', 'h264', '--rc', 'cbr:20000000', '--frames', 10, '--adapter-luid', '0x00000000_0x0000BEEF', '--out-dir', $vd)
                $cases += & $try 'mf-encode: unknown command' $exe.enc @('transcode')
                $dummy = Join-Path $d 'dummy-ready.txt'; Set-Content -LiteralPath $dummy -Value "hwnd=0x10`npid=1`ngeneration=0000000000000001"
                $cases += & $try 'worker: --encode h264 without the scheduler' $exe.wrk @('--ready-file', $dummy, '--duration-s', 2, '--encode', 'h264', '--rc', 'cbr:20000000')
                $cases += & $try 'worker: --encode av1' $exe.wrk @('--ready-file', $dummy, '--duration-s', 2, '--sched-fps', 60, '--encode', 'av1', '--rc', 'cbr:20000000')
                $cases += & $try 'worker: --encode h264 with a malformed --rc' $exe.wrk @('--ready-file', $dummy, '--duration-s', 2, '--sched-fps', 60, '--encode', 'h264', '--rc', 'cbr:abc')
                $leftStreams = @(Get-ChildItem -LiteralPath $vd -File -ErrorAction SilentlyContinue).Count
                $okAll = (@($cases | Where-Object { -not $_.ok }).Count -eq 0) -and (Test-MfNoLeftovers) -and ($leftStreams -eq 0)
                Add-MfResult 'D15' 'invalid configuration is rejected' (($cases | ForEach-Object { "$($_.case): exit $($_.exit)" }) -join ' | ') $(if ($okAll) { 'PASS' } else { 'FAIL' }) $d @{ cases = $cases; streams_created = $leftStreams }
            }
            '^D16$' {
                $variants = @(
                    @{ key = 'a-amd-amd-noenc'; render = 'amd'; cap = 'amd'; enc = $false; extra = @() },
                    @{ key = 'b-amd-amd-default'; render = 'amd'; cap = 'amd'; enc = $true; extra = @() },
                    @{ key = 'c-nv-amd-default'; render = 'nv'; cap = 'amd'; enc = $true; extra = @() },
                    @{ key = 'd-amd-amd-lowlat-forced-on'; render = 'amd'; cap = 'amd'; enc = $true; extra = @('--enc-low-latency', 1) },
                    @{ key = 'e-amd-amd-wait0'; render = 'amd'; cap = 'amd'; enc = $true; extra = @('--enc-submit-wait-ms', 0) },
                    @{ key = 'f-amd-amd-wait8'; render = 'amd'; cap = 'amd'; enc = $true; extra = @('--enc-submit-wait-ms', 8) }
                )
                $rows = @()
                foreach ($variant in $variants) {
                    $renderVendor = $Vend[$variant.render]; $capVendor = $Vend[$variant.cap]; $label = "d16-$($variant.key)"
                    $row = [ordered]@{ variant = $variant.key; ok = $false }
                    try {
                        $src = Start-MfSource $d $label ($Cfg.d16 + 30) 'dynamic' $renderVendor.luid
                        $wargs = @('--sched-fps', 60, '--verify', 0, '--adapter-luid', $capVendor.luid)
                        if ($variant.enc) { $wargs += @('--encode', 'h264', '--rc', 'vbr:20000000:30000000', '--gop', 120, '--enc-dir', $videoDir, '--enc-label', $label) + $variant.extra }
                        $sess = Start-MfSession $capVendor.wrkExe $src.Ready $Cfg.d16 $label @() $wargs
                        $res = Wait-MfSession $sess 30; Stop-MfSource $src
                        $sch = $res.Report.scheduler; $enc = $res.Report.encoder
                        $stage = Find-MfJsonKey $res.Report 'loop_stage_ms'
                        $slots = $sch.emitted_new + $sch.emitted_repeated + $sch.skipped_slots
                        $row.outcome = $res.Outcome.reason; $row.slots_seen = $slots; $row.skipped_slots = $sch.skipped_slots; $row.skipped_intervals = $sch.skipped_intervals
                        $row.skipped_pct = if ($slots -gt 0) { [math]::Round(100.0 * $sch.skipped_slots / $slots, 3) } else { $null }
                        $row.tick_lateness_p95_ms = (Find-MfJsonKey $res.Report 'tick_lateness_ms').p95
                        if ($stage) { $row.loop_stage = $stage }
                        $streamOk = $true
                        if ($variant.enc -and $enc) {
                            $st = Test-MfStream $label 'h264' ([int]$enc.packets) 120
                            $streamOk = [bool]$st.ok
                            $row.encoder = [ordered]@{ offered = $enc.frames_offered_by_scheduler; accepted = $enc.frames_accepted_by_encoder; refused = $enc.refused_by_encoder_or_converter; overload_drops = $enc.overload_drops_ring_full; max_in_flight = $enc.max_frames_in_flight; first_error = $enc.first_error; stage_ms = $enc.stage_ms; latency_ms = $enc.encode_latency_ms_submit_to_packet; submit_wait_ms = $enc.submit_wait_ms; low_latency = $enc.low_latency; avg_mbps = [math]::Round($enc.average_bitrate_bps / 1e6, 2); stream_failed = @($st.checks.Keys | Where-Object { -not $st.checks[$_] }) }
                        }
                        $row.ok = ($res.Outcome.reason -eq 'normal_end') -and [bool]$stage -and $streamOk -and (-not $variant.enc -or ($enc -and [string]$enc.first_error -eq ''))
                    } catch { $row.note = $_.Exception.Message }
                    Remove-MfVideoFiles $label; Stop-MfOwn
                    $rows += [pscustomobject]$row
                }
                $allOk = (@($rows | Where-Object { -not $_.ok }).Count -eq 0)
                $defaultAmd = $rows | Where-Object { $_.variant -eq 'b-amd-amd-default' }
                $qualified = $defaultAmd -and $null -ne $defaultAmd.skipped_pct -and $defaultAmd.skipped_pct -le 0.1
                Add-MfResult 'D16' 'AMD diagnosis: stage costs and variants' (($rows | ForEach-Object { "$($_.variant): $(if ($_.ok) { 'ok' } else { 'FAIL' }) skipped=$($_.skipped_slots) ($($_.skipped_pct)%) busy>8ms=$($_.loop_stage.iterations_busy_over_8ms)" }) -join ' | ') $(if ($allOk) { 'PASS' } else { 'FAIL' }) $d @{ rows = $rows; amd_amd_default_skipped_le_0_1pct = [bool]$qualified; note = 'PASS = executed with stage data; AMD->AMD 1080p60 qualified only if the default configuration keeps skipped slots <= 0.1 %' }
            }
            '^D17$' {
                $vendor = $Vend['nv']; $rows = @()
                foreach ($lim in 4000000, 1500000) {
                    $label = "d17-feed-$lim"
                    & $vendor.encExe feed --scene dynamic --codec h264 --rc vbr:20000000:30000000 --frames 600 --max-bytes $lim --adapter-luid $vendor.luid --label $label --out-dir $videoDir --out (Join-Path $d "$label.json") 2>&1 | Out-Null
                    $code = $LASTEXITCODE; $rep = Read-MfJson (Join-Path $d "$label.json")
                    $raw = Join-Path $videoDir "$label.h264"; $size = if (Test-Path -LiteralPath $raw) { (Get-Item -LiteralPath $raw).Length } else { -1 }
                    $side = @(Import-Csv -LiteralPath (Join-Path $videoDir "$label.pts.csv")); $sumBytes = [int64](($side | Measure-Object -Property bytes -Sum).Sum)
                    $st = if ($rep) { Test-MfStream $label 'h264' ([int]$rep.packets_written) 120 } else { $null }
                    $ok = ($code -eq 0) -and $rep -and ($size -le $lim) -and ($rep.stream_bytes -eq $size) -and ($side.Count -eq $rep.packets_written) -and ($sumBytes -eq $size) -and ($rep.stopped_by_size_limit -eq $true) -and $st.ok -and ([int]$st.metrics.ffprobe.nb_read_frames -eq $rep.packets_written)
                    $rows += [pscustomobject]@{ case = "feed limit $lim"; ok = [bool]$ok; limit = $lim; file_bytes = $size; sidecar_bytes = $sumBytes; packets_written = $rep.packets_written; packets_discarded = $rep.packets_discarded_by_size_limit; bytes_discarded = $rep.bytes_discarded_by_size_limit; ffprobe_frames = $st.metrics.ffprobe.nb_read_frames; stream_failed = @($st.checks.Keys | Where-Object { -not $st.checks[$_] }) }
                    Remove-MfVideoFiles $label
                }
                $label = 'd17-worker'
                $src = Start-MfSource $d $label 40 'dynamic' $vendor.luid
                $sess = Start-MfSession $vendor.wrkExe $src.Ready 12 $label @() @('--sched-fps', 60, '--verify', 0, '--adapter-luid', $vendor.luid, '--encode', 'h264', '--rc', 'vbr:20000000:30000000', '--gop', 120, '--enc-dir', $videoDir, '--enc-label', $label, '--enc-max-bytes', 4000000)
                $res = Wait-MfSession $sess 30; Stop-MfSource $src
                $enc = $res.Report.encoder; $raw = Join-Path $videoDir "$label.h264"; $size = (Get-Item -LiteralPath $raw).Length
                $side = @(Import-Csv -LiteralPath (Join-Path $videoDir "$label.pts.csv")); $sumBytes = [int64](($side | Measure-Object -Property bytes -Sum).Sum)
                $st = Test-MfStream $label 'h264' ([int]$enc.packets_written) 120
                $ok = ($res.Outcome.reason -eq 'normal_end') -and ($enc.drain_ok -eq $true) -and ($size -le 4000000) -and ($enc.stream_bytes_written -eq $size) -and ($side.Count -eq $enc.packets_written) -and ($sumBytes -eq $size) -and ($enc.stopped_by_size_limit -eq $true) -and $st.ok
                $rows += [pscustomobject]@{ case = 'worker limit 4000000'; ok = [bool]$ok; limit = 4000000; file_bytes = $size; sidecar_bytes = $sumBytes; packets_written = $enc.packets_written; packets_accepted_by_encoder = $enc.frames_accepted_by_encoder; packets_discarded = $enc.packets_discarded_by_size_limit; bytes_discarded = $enc.bytes_discarded_by_size_limit; outcome = $res.Outcome.reason; stream_failed = @($st.checks.Keys | Where-Object { -not $st.checks[$_] }) }
                Remove-MfVideoFiles $label; Stop-MfOwn
                Add-MfResult 'D17' 'hard size limit (whole packets only, never above the limit)' (($rows | ForEach-Object { "$($_.case): $(if ($_.ok) { 'ok' } else { 'FAIL' }) file=$($_.file_bytes) limit=$($_.limit) packets=$($_.packets_written) discarded=$($_.packets_discarded)" }) -join ' | ') $(if (@($rows | Where-Object { -not $_.ok }).Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ rows = $rows }
            }
            '^D18$' {
                $vendor = $Vend['nv']; $label = 'd18-gaps'
                & $vendor.encExe feed --scene dynamic --codec h264 --rc vbr:20000000:30000000 --frames 600 --skip-every 10 --adapter-luid $vendor.luid --label $label --out-dir $videoDir --out (Join-Path $d "$label.json") 2>&1 | Out-Null
                $code = $LASTEXITCODE; $rep = Read-MfJson (Join-Path $d "$label.json")
                $side = @(Import-Csv -LiteralPath (Join-Path $videoDir "$label.pts.csv"))
                $slotIdx = @($side | ForEach-Object { [int][math]::Round([int64]$_.pts_100ns * 60 / 1e7) })
                $exact = $true; $increasing = $true; $gapSlots = 0; $isolated = $true
                for ($i = 0; $i -lt $side.Count; $i++) {
                    if ([math]::Floor($slotIdx[$i] * 1e7 / 60) -ne [int64]$side[$i].pts_100ns) { $exact = $false }
                    if ($i -gt 0) { $dk = $slotIdx[$i] - $slotIdx[$i - 1]; if ($dk -le 0) { $increasing = $false }; if ($dk -gt 1) { $gapSlots += $dk - 1; if ($dk -ne 2) { $isolated = $false } } }
                }
                $spanSlots = $slotIdx[-1] - $slotIdx[0] + 1
                $raw = Join-Path $videoDir "$label.h264"
                $constMp4 = Join-Path $videoDir "$label.const.mp4"; $faithMp4 = Join-Path $videoDir "$label.faithful.mp4"
                & ffmpeg -hide_banner -loglevel error -framerate 60 -f h264 -i $raw -c copy -y $constMp4 2>&1 | Out-Null
                $constDur = [double](& ffprobe -v error -show_entries format=duration -of csv=p=0 $constMp4)
                & ffmpeg -hide_banner -loglevel error -framerate 60 -f h264 -i $raw -c copy -bsf:v 'setts=pts=(N+floor(N/9))/60/TB:dts=(N+floor(N/9))/60/TB' -y $faithMp4 2>&1 | Out-Null
                $times = @(& ffprobe -v error -select_streams v:0 -show_entries packet=pts_time -of csv=p=0 $faithMp4 | ForEach-Object { [double]$_ })
                $maxDiff = 0.0; for ($i = 0; $i -lt [math]::Min($times.Count, $slotIdx.Count); $i++) { $maxDiff = [math]::Max($maxDiff, [math]::Abs($times[$i] - $slotIdx[$i] / 60.0)) }
                $faithDur = [double](& ffprobe -v error -show_entries format=duration -of csv=p=0 $faithMp4)
                $decode = (& ffmpeg -hide_banner -v error -i $faithMp4 -f null - 2>&1 | Out-String).Trim()
                $c = [ordered]@{
                    feed_exit_0 = ($code -eq 0)
                    packets_540 = ($side.Count -eq 540)
                    hook_skipped_60 = ($rep.frames_skipped_by_test_hook -eq 60)
                    pts_exact_floor = $exact
                    pts_increasing = $increasing
                    internal_gaps_59_isolated = ($gapSlots -eq 59 -and $isolated)
                    span_slots_matches = ($spanSlots -eq 599)
                    const_mp4_shorter_than_slot_span = ($constDur -lt $spanSlots / 60.0 - 0.5)
                    faithful_times_equal_sidecar = ($times.Count -eq $side.Count -and $maxDiff -le 0.001)
                    faithful_duration_equals_slot_span = ([math]::Abs($faithDur - $spanSlots / 60.0) -le 0.001)
                    decodes_silently = ($decode.Length -eq 0)
                }
                $bad = @($c.Keys | Where-Object { -not $c[$_] })
                Add-MfResult 'D18' 'timeline with gaps: sidecar PTS, constant-fps MP4 vs timestamp-faithful container' ("packets=$($side.Count) gaps=$gapSlots span_slots=$spanSlots const_mp4=$([math]::Round($constDur,3))s faithful_mp4=$([math]::Round($faithDur,3))s max_time_diff=$([math]::Round($maxDiff*1000,3))ms failed=[$($bad -join ',')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $d @{ checks = $c; const_mp4_seconds = $constDur; faithful_mp4_seconds = $faithDur; slot_span_seconds = $spanSlots / 60.0; max_time_diff_ms = $maxDiff * 1000; packets = $side.Count; gap_slots = $gapSlots }
                Remove-MfVideoFiles $label
            }
            default { Write-Warning "unknown scenario $sc" }
        }
    } catch {
        Add-MfResult $sc "scenario $sc" ("ERROR: " + $_.Exception.Message) 'FAIL' $d
    } finally {
        $sw.Stop(); $script:active += $sw.Elapsed.TotalSeconds
        ('{0},{1},{2},{3}' -f (Get-Date -Format 's'), $BudgetPhase, $sc, $sw.Elapsed.TotalSeconds.ToString('F1', [Globalization.CultureInfo]::InvariantCulture)) | Add-Content -LiteralPath $ledger
        Stop-MfOwn
    }
}
$manifestAfter = $null
$extAfter = $null
if ($ExtManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest-ext.ps1') -Action Verify -Path $ExtManifestPath | Out-Host
    $extAfter = $LASTEXITCODE
}
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-harness.exe,mf-target.exe,mf-source.exe,mf-capture.exe,mf-worker.exe,mf-supervisor.exe,mf-encode.exe,mf-encode-dgpu.exe,mf-worker-dgpu.exe' -Scripts 'scripts/run-p01d.ps1,scripts/run-task005.ps1,scripts/run-p010-measurements.ps1,scripts/measure-lib.ps1,scripts/measure-manifest.ps1,scripts/measure-manifest-ext.ps1,scripts/check-ps-scripts.ps1,scripts/quality.ps1,scripts/harness-profiles.ps1' | Out-Host
    $manifestAfter = $LASTEXITCODE
}
$payload = [pscustomobject]@{ generated = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); script_sha256 = $scriptHash; manifest = $ManifestPath; manifest_verify_after_exit = $manifestAfter; manifest_ext = $ExtManifestPath; manifest_ext_verify_after_exit = $extAfter; lane = $Lane; adapters = $ad; active_measurement_minutes = [math]::Round($script:active / 60.0, 1); results = $results }
$path = Join-Path $OutDir $ResultsFile
$payload | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $path -Encoding utf8
Write-Host ("ACTIVE MEASUREMENT: {0:N1} min. Results: {1}" -f ($script:active / 60.0), $path)
if ($results.Count -eq 0) { Write-Host 'NO SCENARIO WAS EXECUTED - this is NOT a pass.'; exit 2 }
if ($ManifestPath -and $manifestAfter -ne 0) { Write-Host 'MANIFEST VERIFICATION AFTER THE RUN FAILED.'; exit 1 }
if ($ExtManifestPath -and $extAfter -ne 0) { Write-Host 'EXTENSION MANIFEST VERIFICATION AFTER THE RUN FAILED.'; exit 1 }
if (@($results | Where-Object status -eq 'FAIL').Count -gt 0) { exit 1 }
exit 0
