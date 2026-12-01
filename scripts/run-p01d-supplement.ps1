#requires -Version 7.0
<#
.SYNOPSIS
  Task 006, part B - SUPPLEMENT to scripts/run-p01d.ps1 (scenario D0789 / D10). Written AFTER the D07-D09 matrix of run-p01d.ps1
  was found defective, and BEFORE this script was run.

  DEFECT of run-p01d.ps1 (found in its results, reported, not hidden): inside the D0789 loop `foreach ($p in $plan)` overwrote the
  script variable `$P` (PowerShell variable names are case-insensitive), so `$P.frames` and `$P.refs` were empty: (a) the reference
  frames were never dumped, so PSNR/SSIM were NOT computed; (b) the row condition `packets -eq $P.frames` was always false, so
  every row of that matrix has status FAIL although its streams are structurally clean (14400 frames each, 0 PTS gaps);
  (c) the end-of-scenario cleanup of one lane (kill by process name) killed the last encode of the other lane (AMD DYNAMIC CBR).
  The size / bitrate / applied-settings data of those rows are valid (they do not depend on `$P`), the statuses and the missing
  quality metrics are not. This script does NOT change or re-judge those rows; it adds the missing measurements:

  Mode Quality  (-Frames 1800): every configuration of the matrix as a 30-second SAMPLE with reference frames dumped, decoded and
                compared (PSNR/SSIM). The sizes of these samples are NOT the 240-second sizes and are never used as such.
  Mode Full     (-Frames 14400 -Only <key>): the single 240-second run that was lost (AMD H.264 DYNAMIC CBR 20 Mb/s), with reference
                frames dumped, judged exactly like D07-D09.

  NOTE (added before the second run of this script): the first run of this script crashed on a missing helper function
  (Test-MfVendorMatch) after the Full-mode run had finished and its PSNR/SSIM comparison files had been written; that Full run (AMD
  H.264 DYNAMIC CBR, 14400 frames) was analysed manually from the retained files (commands in the P01-D report), and the Quality mode
  is run again with the helper added. The owner extended the part-B budget by 10 minutes for exactly this quality supplement.

  PRE-REGISTERED CRITERIA (before running): a row is PASS when the feed exits 0, the encoder MFT is the hardware MFT of the vendor of
  the adapter, packets == frames requested, and Test-MfStream is ok (decodes without any error output, ffprobe frames == packets,
  codec/size/pix_fmt as requested, sidecar PTS exact and increasing, first packet key, longest key distance <= 2 x GOP, PSNR average
  of the compared reference frames >= 20 dB as a sanity floor) and at least 5 reference frames were compared. PSNR/SSIM values,
  sizes and bitrates are REPORTED, not judged. No process is killed by name (each lane waits for its own children only).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('NV', 'AMD')][string]$Lane,
    [int]$Frames = 1800,
    [string]$Only = '',
    [string]$OutDir = 'perf-results/task006/partB',
    [string]$ResultsFile = '',
    [string]$ManifestPath = '',
    [string]$ExtManifestPath = '',
    [string]$BudgetPhase = 'partB-supplement'
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1') 3>$null
if (-not $ResultsFile) { $ResultsFile = "results-p01d-supplement-$($Lane.ToLower())-$Frames.json" }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$videoDir = Join-Path $OutDir 'video'; New-Item -ItemType Directory -Force -Path $videoDir | Out-Null
$bin = Join-Path $repo 'target\release'
$exe = @{ cap = (Join-Path $bin 'mf-capture.exe'); enc = (Join-Path $bin 'mf-encode.exe'); encD = (Join-Path $bin 'mf-encode-dgpu.exe') }
$MiB = 1048576.0; $GiB = 1073741824.0
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$swTotal = [Diagnostics.Stopwatch]::StartNew()
$mfBins = 'mf-harness.exe,mf-target.exe,mf-source.exe,mf-capture.exe,mf-worker.exe,mf-supervisor.exe,mf-encode.exe,mf-encode-dgpu.exe,mf-worker-dgpu.exe'
$mfScripts = 'scripts/run-p01d.ps1,scripts/run-p01d-supplement.ps1,scripts/run-task005.ps1,scripts/run-p010-measurements.ps1,scripts/measure-lib.ps1,scripts/measure-manifest.ps1,scripts/measure-manifest-ext.ps1,scripts/quality.ps1,scripts/harness-profiles.ps1'
$results = [System.Collections.Generic.List[object]]::new()
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries $mfBins -Scripts $mfScripts | Out-Host
    if ($LASTEXITCODE -ne 0) { Write-Error "manifest verification BEFORE the run failed (exit $LASTEXITCODE)"; exit 2 }
}
function Add-MfResult([string]$id, [string]$name, [string]$actual, [string]$status, [string]$evidence, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); actual = $actual; status = $status; evidence = $evidence; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}
function Read-MfJson([string]$p) { if (Test-Path -LiteralPath $p) { Get-Content -LiteralPath $p -Raw | ConvertFrom-Json } else { $null } }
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
    @{ ok = ($free -ge 25 * $GiB) -and ($vb -le 8 * $GiB); free_gib = [math]::Round($free / $GiB, 1); video_gib = [math]::Round($vb / $GiB, 3) }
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

function Test-MfVendorMatch([string]$mft, [string]$key) { $mft -like "*$key*" -or ($key -eq 'AMD' -and $mft -like 'AMD*') }
$ad = Get-MfAdapters
$Vend = @{
    nv  = @{ name = 'NVIDIA'; luid = $ad.nv.luid; encExe = $exe.encD; mftLike = 'NVIDIA' }
    amd = @{ name = 'AMD'; luid = $ad.amd.luid; encExe = $exe.enc; mftLike = 'AMD' }
}
$laneKey = $Lane.ToLower()
$vendor = $Vend[$laneKey]
$plan = [System.Collections.Generic.List[object]]::new()
foreach ($sceneName in 'simple', 'dynamic') { foreach ($rateText in 'cqp:23', 'vbr:20000000:30000000', 'cbr:20000000') { $plan.Add(@($sceneName, 'h264', $rateText)) } }
if ($laneKey -eq 'nv') { foreach ($sceneName in 'simple', 'dynamic') { $plan.Add(@($sceneName, 'hevc', 'vbr:20000000:30000000')) } }
$onlyKeys = @($Only -split '[,;]' | Where-Object { $_ })
$refList = if ($Frames -ge 14400) { @(300, 1500, 3000, 4000, 6000, 7500, 9500, 11000, 12500, 14000) } else { @(100, 300, 500, 700, 900, 1100, 1300, 1500, 1700) }
$rows = @()
foreach ($item in $plan) {
    $sceneName = $item[0]; $codecName = $item[1]; $rateText = $item[2]
    $key = "$sceneName/$codecName/$rateText"
    if ($onlyKeys.Count -gt 0 -and $onlyKeys -notcontains $key) { continue }
    $tag = if ($Frames -ge 14400) { 'full' } else { 'q' }
    $label = "s-$tag-$laneKey-$codecName-$sceneName-$($rateText -replace ':','_')"
    $limits = Test-MfLimits
    if (-not $limits.ok) { $rows += [pscustomobject]@{ label = $label; status = 'BLOCKED'; note = "limits: $($limits | ConvertTo-Json -Compress)" }; continue }
    $feedJson = Join-Path $OutDir "$label.json"
    $swRun = [Diagnostics.Stopwatch]::StartNew()
    & $vendor.encExe feed --scene $sceneName --codec $codecName --rc $rateText --frames $Frames --gop 120 --adapter-luid $vendor.luid --label $label --out-dir $videoDir --dump-frames ($refList -join ',') --out $feedJson 2>&1 | Out-Null
    $feedExit = $LASTEXITCODE; $encWall = $swRun.Elapsed.TotalSeconds
    $rep = Read-MfJson $feedJson
    if (-not $rep) { $rows += [pscustomobject]@{ label = $label; status = 'FAIL'; note = "feed exit $feedExit, no report" }; continue }
    $swRun.Restart()
    $st = Test-MfStream $label $codecName ([int]$rep.packets) 120 $refList
    $anaWall = $swRun.Elapsed.TotalSeconds
    $okRow = ($feedExit -eq 0) -and $st.ok -and ($rep.packets -eq $Frames) -and (Test-MfVendorMatch $rep.mft $vendor.mftLike) -and ($st.metrics.reference_frames -ge 5)
    $rows += [pscustomobject]@{ label = $label; status = $(if ($okRow) { 'PASS' } else { 'FAIL' }); frames = $Frames; encoder = $vendor.name; codec = $codecName; scene = $sceneName.ToUpper(); rc = $rateText; mft = $rep.mft; stream_bytes = $rep.stream_bytes; stream_mb = [math]::Round($rep.stream_mb, 2); stream_mib = [math]::Round($rep.stream_mib, 2); avg_mbps = [math]::Round($rep.average_bitrate_bps / 1e6, 3); max1s_mbps = [math]::Round($rep.max_bitrate_1s_window_bps / 1e6, 3); max5s_mbps = [math]::Round($rep.max_bitrate_5s_window_bps / 1e6, 3); video_seconds = $rep.video_seconds; key_frames = $rep.key_frames; reference_frames = $st.metrics.reference_frames; psnr_avg_db = $st.metrics.psnr_avg_db; psnr_min_db = $st.metrics.psnr_min_db; psnr_y_db = $st.metrics.psnr_y_db; ssim_all = $st.metrics.ssim_all; ssim_y = $st.metrics.ssim_y; applied = $rep.rate_control_applied_by_driver; encode_wall_s = [math]::Round($encWall, 1); analysis_wall_s = [math]::Round($anaWall, 1); raw_sha256 = $st.metrics.raw_sha256; mp4_sha256 = $st.metrics.mp4_sha256; mp4_bytes = $st.metrics.mp4_bytes; failed = @($st.checks.Keys | Where-Object { -not $st.checks[$_] }); ffprobe_frames = $st.metrics.ffprobe.nb_read_frames; pts_gaps = $st.metrics.pts_gaps_slots; color_range = $st.metrics.ffprobe.color_range; color_space = $st.metrics.ffprobe.color_space; ffprobe_profile = $st.metrics.ffprobe.profile; init_ms = $rep.init_ms }
    Write-Host ('[{0}] {1} {2} MB avg={3} Mb/s psnr={4} ssim={5}' -f $okRow, $label, [math]::Round($rep.stream_mb, 2), [math]::Round($rep.average_bitrate_bps / 1e6, 3), $st.metrics.psnr_avg_db, $st.metrics.ssim_all)
    Remove-MfVideoFiles $label
    foreach ($n in $refList) { $rf = Join-Path $videoDir "$label.ref-$n.nv12"; if (Test-Path -LiteralPath $rf) { Remove-Item -LiteralPath $rf -Force } }
}
$swTotal.Stop()
$ledger = Join-Path (Split-Path -Parent $OutDir) 'budget-ledger.csv'
('{0},{1},{2},{3:N1}' -f (Get-Date -Format 's'), $BudgetPhase, "supplement-$laneKey-$Frames", $swTotal.Elapsed.TotalSeconds) | Add-Content -LiteralPath $ledger
$manifestAfter = $null; $extAfter = $null
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries $mfBins -Scripts $mfScripts | Out-Host
    $manifestAfter = $LASTEXITCODE
}
if ($ExtManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest-ext.ps1') -Action Verify -Path $ExtManifestPath | Out-Host
    $extAfter = $LASTEXITCODE
}
$payload = [pscustomobject]@{ generated = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); script_sha256 = $scriptHash; lane = $Lane; frames = $Frames; only = $Only; manifest = $ManifestPath; manifest_verify_after_exit = $manifestAfter; manifest_ext = $ExtManifestPath; manifest_ext_verify_after_exit = $extAfter; active_measurement_minutes = [math]::Round($swTotal.Elapsed.TotalMinutes, 1); adapters = $ad; rows = $rows }
$outPath = Join-Path $OutDir $ResultsFile
$payload | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $outPath -Encoding utf8
Write-Host ("ACTIVE MEASUREMENT: {0:N1} min. Results: {1}" -f $swTotal.Elapsed.TotalMinutes, $outPath)
if ($rows.Count -eq 0) { Write-Host 'NO ROW WAS EXECUTED - this is NOT a pass.'; exit 2 }
if ($ManifestPath -and $manifestAfter -ne 0) { exit 1 }
if ($ExtManifestPath -and $extAfter -ne 0) { exit 1 }
if (@($rows | Where-Object status -ne 'PASS').Count -gt 0) { exit 1 }
exit 0
