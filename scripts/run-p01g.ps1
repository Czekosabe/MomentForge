#requires -Version 7.0
<#
.SYNOPSIS
  Task 007, part C: P01-G playback and multitrack-audio proof of concept (G01-G12). SYNTHETIC media only (scripts/make-p01g-media.ps1), no
  window, no audio device (the mixer output is silent), no microphone, no private clips, no games. Backend: Windows Media Foundation Source
  Reader (docs/adr/0010). Results: perf-results/task007/p01g/<RunId>/<ResultsFile> (git-ignored).

.DESCRIPTION
  PRE-REGISTERED CRITERIA (written BEFORE the official P01-G measurements; a failed scenario is kept and reported; a defect of this script found
  later is reported as such and fixed in a new generation of the script, never by re-judging):
  Definitions. "expected frames" = round((wall_s - first_frame_s) * 60); presentation = conversion on the GPU into an off-screen target (NOT a display);
  lateness = presentation time minus due time on the system clock; "decode on GPU" = frames delivered as IMFDXGIBuffer textures AND zero frames in
  system memory AND the decoder MFT declares Direct3D 11 awareness; "V4" = an engine whose name matches Decode|Codec|VCN shows a mean utilisation
  >= 1 % for the PID of mf-play and the LUID of the decoding adapter (harness profile Gpu, 5 s warm-up excluded from nothing: the whole run is read).
  G01  inventory: `mf-play inventory` exits 0 and `info` parses all test files. (Capabilities found, e.g. a missing HEVC decoder, are FINDINGS, not failures of G01.)
  G02  open + tracks: for main_h264_{1,2,4,8}a.mp4, main_h264_8a.mkv, vp9_opus_2a.webm: opened; audio stream count == expected (1,2,4,8,8,2); a video
       stream 1920x1080 exists; duration within 0.5 s of expected (180,180,180,180,180,30); the tone probe maps every file track to exactly one
       Source Reader ordinal (tones 300+200k Hz, each exactly once); median open time of 10 opens <= 500 ms.
  G03  hardware decode H.264, 1080p60, 40 s paced, on NVIDIA and on AMD: decode on GPU; presented >= 99.5 % of expected; dropped_late <= 0.5 %; V4
       confirmed on the decoding adapter. Plus a forced-software run (no D3D manager, 15 s, NVIDIA): evidence must show system-memory frames > 0 and
       GPU-texture frames == 0 (proves that the evidence distinguishes the paths; no performance judgement).
  G04  other codecs: HEVC (hevc_2a.mp4), VP9 (vp9_opus_2a.webm), AV1 (av1_1a.mp4): each ends EXPLICITLY within 30 s - either it plays with the same
       evidence record or `mf-play` exits with an error text; no hang, no crash, no silent software fallback (a software path must show as
       system-memory frames). PASS = explicit and evidenced outcome; the capability table is the result.
  G05  1080p60 playback, 300 s paced (shortened from the 600 s that the 10-minute file would allow, to stay within the 45-minute budget; registered before the official run), 2 audio tracks mixed in real time, NVIDIA, harness profile Gpu: decode on GPU; presented >= 99.5 % of expected;
       dropped_late <= 0.5 %; presentation interval p95 <= 17.5 ms and p99 <= 20 ms; lateness p95 <= 2 ms; audio under-runs after the first second == 0
       for both tracks; mixed audio seconds >= wall - 1 s; CPU of the mf-play process (% of the whole machine, harness) mean <= 10 %; private bytes
       growth between 30 s and the end <= 16 MiB; handle trend not GROWING; V4 confirmed.
  G06  first frame and seek, NVIDIA, main_h264_8a.mp4 unless stated: (a) 20 opens: time to the first converted frame p95 <= 1000 ms; (b) 20 resumes:
       resume -> next presented frame p95 <= 50 ms; (c) 200 accurate seeks (targets a quarter frame after a frame boundary of the container timeline, offset calibrated from the first frame): 0 wrong frames (frame number read from the strip equals the expected frame),
       latency p95 <= 250 ms; (d) 200 keyframe seeks: 0 wrong frames (the keyframe at or before the target), latency p95 <= 250 ms; (e) 30 bursts of 8
       seek requests 5 ms apart: 0 wrong final frames and seeks_cancelled > 0 (stale requests abandoned); (f) 50 accurate seeks in the MKV: 0 wrong
       frames. AMD: 50 accurate seeks, REPORTED (not judged).
  G07  switching (one warm-up open of each clip precedes the baseline): 100 alternating opens of main/second clip: switch -> first frame p95 <= 1000 ms; handles after - before <= 50; private growth <= 64 MiB.
  G08  mixer 1/2/4/8 tracks (MP4, order reverse), real time 20 s each: every track tone within 0.0884 +- 0.012; under-runs
       after the first second == 0; clipped == 0; mixed >= 19.8 s; mixer lateness p99 <= 20 ms. MKV 8 tracks and WebM 2 tracks offline 20 s: tones
       present within the same bounds (natural order).
  G09  controls: offline `controls` (mp4, 4 tracks, order reverse): P0 all on (tone 0.0884 +- 0.012); P1 muted track < 0.005 and the others unchanged; P2 track0 in
       0.0442 +- 0.008 and the muted track restored; P3 clipped_samples > 0 and the over-gained tone > 0.5 (the clipping is COUNTED); P4 all back to unity.
       Real time (12 s) `controls`: under-runs after the first second == 0 on all tracks. `seek` real time (4 tracks): first-timestamp spread between
       tracks <= 25 ms (one AAC frame) and the tones present again within 1 s after the seek.
  G10  lifecycle (cycle 0 is a warm-up and not in the baseline): 50 open/play-30-frames/close cycles with 2 audio tracks (shared device): no error;
       handles(50) - handles(10) <= 10; private(50) - private(10) <= 32 MiB; private growth per cycle after the 10th <= 0.5 MiB (this criterion was
       added after the shakedown found 8.5 MiB per cycle caused by deferred D3D11 destruction, fixed by a Flush on close); 10 cycles with a NEW D3D11 device each: no error, handles growth <= 20; 50 cancel-right-after-open cycles: no error, handles growth <= 20.
  G11  broken input: `mf-play bad` on truncated/empty/garbage/corrupt/missing files: every case returns within 30 s (no HANG, no PANIC); play of corrupt_middle.mp4
       for 15 s does not crash (exit 0 or an explicit error); a mf-play process killed during decoding leaves no process and the file can be opened afterwards.
  G12  4K60 (optional), 30 s paced, NVIDIA: reported with the G05 numbers; PASS = executed with evidence and presented >= 99 % of expected (informational thresholds).
  Budget: P01-G <= 45 min of active measurement (mini shakedowns included); single scenario <= 20 min.
#>
[CmdletBinding()]
param(
    [string[]]$Scenarios = @('G01', 'G02', 'G03', 'G04', 'G05', 'G06', 'G07', 'G08', 'G09', 'G10', 'G11', 'G12'),
    [string]$OutDir = 'perf-results/task007/p01g',
    [string]$MediaDir = 'perf-results/task007/media',
    [string]$RunId = '',
    [string]$ResultsFile = '',
    [string]$ManifestPath = '',
    [string]$BudgetPhase = 'task007-p01g',
    [switch]$Mini
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1') 3>$null
. (Join-Path $PSScriptRoot 'harness-profiles.ps1')
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-ps-scripts.ps1') -Path $PSCommandPath | Out-Host
if ($LASTEXITCODE -ne 0) { Write-Error "static script check failed (exit $LASTEXITCODE) - nothing was measured"; exit 2 }
$Scenarios = @($Scenarios | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
if (-not $RunId) { $RunId = 'p01g-{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), $PID }
if ($RunId -notmatch '^[A-Za-z0-9._-]+$') { Write-Error "invalid -RunId '$RunId'"; exit 2 }
if (-not $ResultsFile) { $ResultsFile = "results-$RunId.json" }
$ledgerRoot = Split-Path -Parent $OutDir
$OutDir = Join-Path $OutDir $RunId
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$ledger = Join-Path $ledgerRoot "budget-ledger-$RunId.csv"
if (-not (Test-Path -LiteralPath $ledger)) { 'timestamp,phase,item,seconds' | Set-Content -LiteralPath $ledger -Encoding utf8 }
$bin = Join-Path $repo 'target\release'
$play = Join-Path $bin 'mf-play.exe'; $harness = Join-Path $bin 'mf-harness.exe'
foreach ($need in $play, $harness) { if (-not (Test-Path -LiteralPath $need)) { Write-Error "missing $need"; exit 2 } }
$MiB = 1048576.0
$Cfg = if ($Mini) { @{ g03 = 12; g03sw = 6; g05 = 25; g06 = 10; g07 = 10; g08 = 6; g12 = 8; g10 = 25; cyc = 5 } } else { @{ g03 = 40; g03sw = 15; g05 = 300; g06 = 200; g07 = 100; g08 = 20; g12 = 30; g10 = 50; cyc = 10 } }
$results = [System.Collections.Generic.List[object]]::new()
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$script:ProcessIds = [System.Collections.Generic.HashSet[int]]::new()

function Register-MfPid([int]$processId) { [void]$script:ProcessIds.Add($processId) }
function Stop-MfOwn {
    foreach ($id in @($script:ProcessIds)) {
        $pr = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($pr -and $pr.ProcessName -like 'mf-*') { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    }
    $script:ProcessIds.Clear()
}
function Test-MfNoOwnLeft { @($script:ProcessIds | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue } | Where-Object { $_ -and $_.ProcessName -like 'mf-*' }).Count -eq 0 }
function Add-MfResult([string]$id, [string]$name, [string]$actual, [string]$status, [string]$evidence, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); actual = $actual; status = $status; evidence = $evidence; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}
function Read-MfJson([string]$path) { if (Test-Path -LiteralPath $path) { Get-Content -LiteralPath $path -Raw | ConvertFrom-Json } else { $null } }
function Get-MfMedia([string]$name) { Join-Path $MediaDir $name }
function Invoke-MfPlay([string[]]$playArgs, [int]$timeoutS = 120) {
    # runs mf-play, returns @{ Code; Json; Err; Seconds }
    $outFile = Join-Path $OutDir ('play-' + [guid]::NewGuid().ToString('N').Substring(0, 8) + '.json'); $errFile = "$outFile.err"
    $t0 = Get-Date
    $pr = Start-Process -FilePath $play -ArgumentList $playArgs -RedirectStandardOutput $outFile -RedirectStandardError $errFile -PassThru -WindowStyle Hidden
    Register-MfPid $pr.Id
    if (-not $pr.WaitForExit($timeoutS * 1000)) { try { $pr.Kill() } catch {}; return @{ Code = -999; Json = $null; Err = 'TIMEOUT'; Seconds = $timeoutS } }
    $errText = if (Test-Path -LiteralPath $errFile) { (Get-Content -LiteralPath $errFile -Raw) } else { '' }
    $parsed = $null; try { $parsed = Read-MfJson $outFile } catch {}
    @{ Code = $pr.ExitCode; Json = $parsed; Err = $errText; Seconds = ((Get-Date) - $t0).TotalSeconds }
}
function Get-MfEngines([string]$gpuCsv, [string]$luid) {
    if (-not (Test-Path -LiteralPath $gpuCsv)) { return @() }
    $rows = @(Import-Csv -LiteralPath $gpuCsv | Where-Object { $_.kind -eq 'engine_util_pct' -and $_.luid -ieq $luid })
    @($rows | Group-Object name | ForEach-Object { [pscustomobject]@{ engine = $_.Name; mean_pct = [math]::Round(($_.Group | ForEach-Object { [double]$_.value } | Measure-Object -Average).Average, 3); max_pct = [math]::Round(($_.Group | ForEach-Object { [double]$_.value } | Measure-Object -Maximum).Maximum, 3) } })
}
function Start-MfMonitored([string[]]$playArgs, [string]$label, [double]$monitorSeconds, [double]$warmS) {
    # mf-play under the measurement harness (profile Gpu) on its PID; returns @{ Json; Err; Summary; Dir; Engines (per luid asked later) }
    $outFile = Join-Path $OutDir "$label.json"; $errFile = "$outFile.err"
    $pr = Start-Process -FilePath $play -ArgumentList $playArgs -RedirectStandardOutput $outFile -RedirectStandardError $errFile -PassThru -WindowStyle Hidden
    Register-MfPid $pr.Id
    Start-Sleep -Milliseconds 700
    $hdir = Join-Path $OutDir "harness-$label"; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
    $monArgs = @('monitor', '--pid', $pr.Id, '--label', $label, '--duration-s', $monitorSeconds, '--warmup-s', $warmS, '--out', $hdir) + @(Get-MfHarnessProfileArgs 'Gpu')
    $hp = Start-Process -FilePath $harness -ArgumentList $monArgs -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $OutDir "$label.harness.log")
    Register-MfPid $hp.Id
    $limitMs = [int](($monitorSeconds + 120) * 1000)
    $okRun = $pr.WaitForExit($limitMs)
    if (-not $okRun) { try { $pr.Kill() } catch {} }
    [void]$hp.WaitForExit(60000)
    $rd = Get-ChildItem -LiteralPath $hdir -Directory -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
    $sum = if ($rd) { Read-MfJson (Join-Path $rd.FullName 'summary.json') } else { $null }
    $errText = if (Test-Path -LiteralPath $errFile) { Get-Content -LiteralPath $errFile -Raw } else { '' }
    @{ Code = $(if ($okRun) { $pr.ExitCode } else { -999 }); Json = (Read-MfJson $outFile); Err = $errText; Summary = $sum; Dir = $(if ($rd) { $rd.FullName } else { $null }) }
}
function Get-MfPrivateGrowthMiB([string]$dir, [double]$fromS) {
    if (-not $dir) { return $null }
    $rows = @(Import-Csv -LiteralPath (Join-Path $dir 'samples.csv') | Where-Object { $_.private_bytes -ne 'NA' -and [double]$_.t_mono_ms -ge $fromS * 1000 })
    if ($rows.Count -lt 2) { return $null }
    ([double]$rows[-1].private_bytes - [double]$rows[0].private_bytes) / $MiB
}
function Get-MfPlayChecks($j, [double]$minPresented = 0.995) {
    # shared checks of one `play` result (decode on GPU, delivery, lateness)
    $wall = [double]$j.wall_s; $first = [double]$j.first_frame_ms_from_open / 1000.0
    $expected = [math]::Round(($wall - $first) * 60)
    $ev = $j.decode_evidence
    [ordered]@{
        expected_frames = $expected
        presented = $j.video.presented
        presented_ratio = $(if ($expected -gt 0) { [math]::Round($j.video.presented / $expected, 4) } else { 0 })
        decode_on_gpu = ([int64]$ev.frames_as_gpu_textures -gt 0 -and [int64]$ev.frames_in_system_memory_SOFTWARE_OR_COPY_PATH -eq 0 -and [bool]$ev.decoder_declares_d3d11_awareness)
        dropped_late_ratio = $(if ($j.video.presented -gt 0) { [math]::Round($j.video.dropped_late / ($j.video.presented + $j.video.dropped_late), 4) } else { 1 })
    }
}
function Test-MfV4([string]$gpuCsv, [string]$luid) {
    $eng = @(Get-MfEngines $gpuCsv $luid | Where-Object { $_.engine -match 'Decode|Codec|VCN' })
    @{ confirmed = (@($eng | Where-Object { $_.mean_pct -ge 1.0 }).Count -gt 0); engines = $eng }
}
function Get-MfLuids {
    $inv = Invoke-MfPlay @('inventory') 60
    $ad = @($inv.Json.adapters)
    @{ nv = ($ad | Where-Object { $_.vendor_id -eq '0x10DE' -and -not $_.software_adapter } | Select-Object -First 1).luid; amd = ($ad | Where-Object { $_.vendor_id -eq '0x1002' -and -not $_.software_adapter } | Select-Object -First 1).luid; json = $inv.Json }
}
function Test-MfTone([double]$value, [double]$expected, [double]$tol) { [math]::Abs($value - $expected) -le $tol }

# ---- inputs: hashes of the media files before the run (verified again after the run) ----
$mediaManifest = Read-MfJson (Join-Path $MediaDir 'media-manifest.json')
if (-not $mediaManifest) { Write-Error "media-manifest.json missing in $MediaDir (run scripts/make-p01g-media.ps1)"; exit 2 }
function Get-MfMediaHashes { $h = @{}; foreach ($f in @($mediaManifest.files)) { $p = Join-Path $MediaDir $f.path; $h[$f.path] = if (Test-Path -LiteralPath $p) { (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash } else { 'MISSING' } }; $h }
$hashBefore = Get-MfMediaHashes
$mediaChanged = @($mediaManifest.files | Where-Object { $hashBefore[$_.path] -ne $_.sha256 })
if ($mediaChanged.Count -gt 0) { Write-Error "media files differ from media-manifest.json: $($mediaChanged.path -join ', ')"; exit 2 }
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-harness.exe,mf-play.exe,mf-capture.exe,mf-source.exe' | Out-Host
    if ($LASTEXITCODE -ne 0) { Write-Error "manifest verification BEFORE the run failed (exit $LASTEXITCODE)"; exit 2 }
}
$luids = Get-MfLuids

foreach ($sc in $Scenarios) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try {
        switch -Regex ($sc) {
            '^G01$' {
                $files = Get-ChildItem -LiteralPath $MediaDir -Recurse -File | Where-Object { $_.Extension -in '.mp4', '.mkv', '.webm' -and $_.FullName -notmatch '\\bad\\' }
                $rows = foreach ($f in $files) { $r = Invoke-MfPlay @('info', $f.FullName) 60; [pscustomobject]@{ file = $f.Name; code = $r.Code; opened = $r.Json.opened; streams = @($r.Json.streams | ForEach-Object { "$($_.kind)/$($_.subtype)" }); decoder_negotiation = $r.Json.video_decoder_negotiation; decoder_error = $r.Json.video_decoder_error } }
                $ok = ($luids.json.video_decoder_mfts_offered_by_media_foundation) -and (@($rows | Where-Object { $_.code -ne 0 -or -not $_.opened }).Count -eq 0)
                $dec = $luids.json.video_decoder_mfts_offered_by_media_foundation
                Add-MfResult 'G01' 'backend inventory and formats' ("decoders offered: H264=$(@($dec.h264).Count) HEVC=$(@($dec.hevc).Count) VP9=$(@($dec.vp9).Count) AV1=$(@($dec.av1).Count); files opened: $(@($rows | Where-Object opened).Count)/$(@($rows).Count); HEVC decoder negotiation: $(($rows | Where-Object file -like 'hevc*' | ForEach-Object { if ($_.decoder_error) { 'ERROR' } else { 'ok' } }) -join ',')") $(if ($ok) { 'PASS' } else { 'FAIL' }) $OutDir @{ inventory = $luids.json; files = $rows }
            }
            '^G02$' {
                $cases = @(@('main_h264_1a.mp4', 1, 180), @('main_h264_2a.mp4', 2, 180), @('main_h264_4a.mp4', 4, 180), @('main_h264_8a.mp4', 8, 180), @('main_h264_8a.mkv', 8, 180), @('vp9_opus_2a.webm', 2, 30))
                $rows = @()
                foreach ($c in $cases) {
                    $r = Invoke-MfPlay @('info', (Get-MfMedia $c[0])) 60
                    $t = Invoke-MfPlay @('tones', (Get-MfMedia $c[0])) 120
                    $audio = @($r.Json.streams | Where-Object kind -eq 'Audio'); $video = @($r.Json.streams | Where-Object kind -eq 'Video')
                    $toneIdx = @($t.Json.audio_streams | ForEach-Object { $_.dominant_tone.tone_index } | Sort-Object)
                    $opens = @(1..10 | ForEach-Object { (Invoke-MfPlay @('info', (Get-MfMedia $c[0])) 60).Json.open_ms } | Sort-Object)
                    $medianOpen = $opens[[int]($opens.Count / 2)]
                    $chk = [ordered]@{
                        opened = [bool]$r.Json.opened
                        audio_count = ($audio.Count -eq $c[1])
                        video_1080 = ($video.Count -ge 1 -and $video[0].size -eq '1920x1080')
                        duration = ([math]::Abs($r.Json.duration_s - $c[2]) -le 0.5)
                        tones_each_once = (($toneIdx -join ',') -eq ((0..($c[1] - 1)) -join ','))
                        open_median_le_500ms = ($medianOpen -le 500)
                    }
                    $rows += [pscustomobject]@{ file = $c[0]; checks = $chk; failed = @($chk.Keys | Where-Object { -not $chk[$_] }); median_open_ms = $medianOpen; ordinal_to_tone_hz = @($t.Json.audio_streams | ForEach-Object { $_.dominant_tone.tone_hz }) }
                }
                $bad = @($rows | Where-Object { $_.failed.Count -gt 0 }).Count
                Add-MfResult 'G02' 'open files and read the track lists' (($rows | ForEach-Object { "$($_.file): $(if ($_.failed.Count -eq 0) { 'ok' } else { 'FAIL[' + ($_.failed -join ',') + ']' }) open=$([math]::Round($_.median_open_ms,0))ms order=$($_.ordinal_to_tone_hz -join '/')" }) -join ' | ') $(if ($bad -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ rows = $rows }
            }
            '^G03$' {
                $rows = @()
                foreach ($key in 'nv', 'amd') {
                    $luid = $luids[$key]; $label = "g03-$key"
                    $run = Start-MfMonitored @('play', (Get-MfMedia 'main_h264_8a.mp4'), '--secs', $Cfg.g03, '--tracks', 0, '--paced', 1, '--luid', $luid) $label ($Cfg.g03 - 4) 4
                    $j = $run.Json
                    if (-not $j) { $rows += [pscustomobject]@{ vendor = $key; ok = $false; note = "no result: exit $($run.Code) $($run.Err)" }; continue }
                    $ck = Get-MfPlayChecks $j
                    $v4 = Test-MfV4 (Join-Path $run.Dir 'gpu.csv') $luid
                    $okRow = $ck.decode_on_gpu -and ($ck.presented_ratio -ge 0.995) -and ($ck.dropped_late_ratio -le 0.005) -and $v4.confirmed
                    $rows += [pscustomobject]@{ vendor = $key; luid = $luid; ok = [bool]$okRow; checks = $ck; v4 = $v4; evidence = $j.decode_evidence; video = $j.video; cpu_pct_machine_mean = $run.Summary.metrics.cpu_pct_total.mean; first_frame_ms = $j.first_frame_ms_from_open }
                }
                $swRun = Start-MfMonitored @('play', (Get-MfMedia 'main_h264_8a.mp4'), '--secs', $Cfg.g03sw, '--tracks', 0, '--paced', 1, '--sw', 1, '--luid', $luids.nv) 'g03-software' ($Cfg.g03sw - 3) 3
                $sj = $swRun.Json
                $swOk = $sj -and ([int64]$sj.decode_evidence.frames_in_system_memory_SOFTWARE_OR_COPY_PATH -gt 0) -and ([int64]$sj.decode_evidence.frames_as_gpu_textures -eq 0)
                $rows += [pscustomobject]@{ vendor = 'forced software (no D3D manager)'; ok = [bool]$swOk; evidence = $sj.decode_evidence; cpu_pct_machine_mean = $swRun.Summary.metrics.cpu_pct_total.mean; v4 = (Test-MfV4 (Join-Path $swRun.Dir 'gpu.csv') $luids.nv); note = 'system-memory frames are not presentable by the GPU presenter (counted); this run only proves the evidence discriminates the paths' }
                Add-MfResult 'G03' 'hardware decode H.264 (evidence per adapter) and forced-software contrast' (($rows | ForEach-Object { "$($_.vendor): $(if ($_.ok) { 'ok' } else { 'FAIL' }) gpu_frames=$($_.evidence.frames_as_gpu_textures) sysmem=$($_.evidence.frames_in_system_memory_SOFTWARE_OR_COPY_PATH) V4=$($_.v4.confirmed) cpu=$($_.cpu_pct_machine_mean)%" }) -join ' | ') $(if (@($rows | Where-Object { -not $_.ok }).Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ rows = $rows }
            }
            '^G04$' {
                $rows = @()
                foreach ($c in @(@('hevc', 'hevc_2a.mp4', 2), @('vp9', 'vp9_opus_2a.webm', 2), @('av1', 'av1_1a.mp4', 1))) {
                    $file = Get-MfMedia $c[1]
                    if (-not (Test-Path -LiteralPath $file)) { $rows += [pscustomobject]@{ codec = $c[0]; outcome = 'NOT RUN: test file missing'; explicit = $false }; continue }
                    $secs = if ($Mini) { 4 } else { 12 }
                    $order = if ($c[1] -like '*.mp4') { 'reverse' } else { 'natural' }
                    $r = Invoke-MfPlay @('play', $file, '--secs', $secs, '--tracks', $c[2], '--order', $order, '--paced', 1, '--luid', $luids.nv) 60
                    if ($r.Json) {
                        $ck = Get-MfPlayChecks $r.Json
                        $rows += [pscustomobject]@{ codec = $c[0]; outcome = 'PLAYS'; explicit = $true; decode_on_gpu = $ck.decode_on_gpu; presented_ratio = $ck.presented_ratio; evidence = $r.Json.decode_evidence; software_frames = $r.Json.decode_evidence.frames_in_system_memory_SOFTWARE_OR_COPY_PATH }
                    } else {
                        $rows += [pscustomobject]@{ codec = $c[0]; outcome = "EXPLICIT ERROR (exit $($r.Code))"; explicit = ($r.Code -ne -999 -and $r.Err.Trim().Length -gt 0); error_text = $r.Err.Trim() }
                    }
                }
                Add-MfResult 'G04' 'HEVC / VP9 / AV1: explicit and evidenced outcome per codec' (($rows | ForEach-Object { "$($_.codec): $($_.outcome)$(if ($_.outcome -eq 'PLAYS') { " gpu=$($_.decode_on_gpu) presented=$($_.presented_ratio)" })" }) -join ' | ') $(if (@($rows | Where-Object { -not $_.explicit }).Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ rows = $rows }
            }
            '^G05$' {
                $file = if ($Mini) { Get-MfMedia 'main_h264_8a.mp4' } else { Get-MfMedia 'long_h264_2a.mp4' }
                $run = Start-MfMonitored @('play', $file, '--secs', $Cfg.g05, '--tracks', 2, '--order', 'reverse', '--paced', 1, '--luid', $luids.nv) 'g05' ($Cfg.g05 - 6) 10
                $j = $run.Json
                if (-not $j) { Add-MfResult 'G05' 'long 1080p60 playback' "no result: exit $($run.Code) $($run.Err)" 'FAIL' $OutDir; break }
                $ck = Get-MfPlayChecks $j
                $v4 = Test-MfV4 (Join-Path $run.Dir 'gpu.csv') $luids.nv
                $growth = Get-MfPrivateGrowthMiB $run.Dir 30
                $au = $j.audio
                $c = [ordered]@{
                    decode_on_gpu = $ck.decode_on_gpu
                    presented_ge_99_5 = ($ck.presented_ratio -ge 0.995)
                    dropped_late_le_0_5 = ($ck.dropped_late_ratio -le 0.005)
                    interval_p95_le_17_5 = ([double]$j.video.presentation_interval_ms.p95 -le 17.5)
                    interval_p99_le_20 = ([double]$j.video.presentation_interval_ms.p99 -le 20)
                    lateness_p95_le_2 = ([double]$j.video.lateness_ms.p95 -le 2)
                    audio_no_underruns_after_1s = (@($au.underruns_per_track_after_first_second | Where-Object { $_ -gt 0 }).Count -eq 0)
                    audio_mixed_covers_run = ([double]$au.mixed_seconds -ge ([double]$j.wall_s - 1.0))
                    cpu_le_10pct = ([double]$run.Summary.metrics.cpu_pct_total.mean -le 10)
                    private_growth_le_16_mib = ($null -ne $growth -and $growth -le 16)
                    handles_not_growing = ($run.Summary.trends.handles.verdict -ne 'GROWING')
                    v4_confirmed = $v4.confirmed
                }
                $bad = @($c.Keys | Where-Object { -not $c[$_] })
                Add-MfResult 'G05' 'long 1080p60 playback with 2 mixed tracks' ("wall=$([math]::Round($j.wall_s,1))s presented=$($j.video.presented)/$($ck.expected_frames) ($($ck.presented_ratio)) late-dropped=$($j.video.dropped_late) interval p95/p99/max=$([math]::Round($j.video.presentation_interval_ms.p95,2))/$([math]::Round($j.video.presentation_interval_ms.p99,2))/$([math]::Round($j.video.presentation_interval_ms.max,2))ms lateness p95=$([math]::Round($j.video.lateness_ms.p95,2))ms cpu=$([math]::Round($run.Summary.metrics.cpu_pct_total.mean,3))% private_growth=$([math]::Round($growth,2))MiB handles=$($run.Summary.trends.handles.verdict) V4=$($v4.confirmed) failed=[$($bad -join ',')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ checks = $c; play = $j; harness = @{ cpu_pct_total = $run.Summary.metrics.cpu_pct_total; cpu_pct_core = $run.Summary.metrics.cpu_pct_core; working_set = $run.Summary.metrics.working_set; private_bytes = $run.Summary.metrics.private_bytes; handles = $run.Summary.metrics.handles; trends = $run.Summary.trends }; engines = $v4.engines; private_growth_after_30s_mib = $growth }
            }
            '^G06$' {
                $main = Get-MfMedia 'main_h264_8a.mp4'; $mkv = Get-MfMedia 'main_h264_8a.mkv'
                $nSeek = $Cfg.g06
                $ff = Invoke-MfPlay @('first-frame', $main, '--n', 20, '--luid', $luids.nv) 180
                $rs = Invoke-MfPlay @('resume-bench', $main, '--n', 20, '--luid', $luids.nv) 180
                $sa = Invoke-MfPlay @('seek-bench', $main, '--n', $nSeek, '--mode', 'accurate', '--luid', $luids.nv) 300
                $sk = Invoke-MfPlay @('seek-bench', $main, '--n', $nSeek, '--mode', 'key', '--luid', $luids.nv) 300
                $sb = Invoke-MfPlay @('seek-bench', $main, '--n', 30, '--burst', 7, '--mode', 'accurate', '--luid', $luids.nv) 300
                $sm = Invoke-MfPlay @('seek-bench', $mkv, '--n', 50, '--mode', 'accurate', '--luid', $luids.nv) 300
                $sd = Invoke-MfPlay @('seek-bench', $main, '--n', 50, '--mode', 'accurate', '--luid', $luids.amd) 300
                $c = [ordered]@{
                    first_frame_p95_le_1000 = ($ff.Json -and [double]$ff.Json.time_to_first_converted_frame_ms.p95 -le 1000)
                    resume_p95_le_50 = ($rs.Json -and [double]$rs.Json.resume_to_next_presented_frame_ms.p95 -le 50)
                    accurate_no_wrong_frames = ($sa.Json -and [int64]$sa.Json.wrong_frame_count -eq 0)
                    accurate_p95_le_250 = ($sa.Json -and [double]$sa.Json.latency_to_converted_frame_ms.p95 -le 250)
                    keyframe_no_wrong_frames = ($sk.Json -and [int64]$sk.Json.wrong_frame_count -eq 0)
                    keyframe_p95_le_250 = ($sk.Json -and [double]$sk.Json.latency_to_converted_frame_ms.p95 -le 250)
                    burst_final_frames_correct = ($sb.Json -and [int64]$sb.Json.wrong_frame_count -eq 0)
                    burst_stale_requests_cancelled = ($sb.Json -and [int64]$sb.Json.video.seeks_cancelled_in_decoder -gt 0)
                    mkv_accurate_no_wrong_frames = ($sm.Json -and [int64]$sm.Json.wrong_frame_count -eq 0)
                }
                $bad = @($c.Keys | Where-Object { -not $c[$_] })
                Add-MfResult 'G06' 'first frame, resume and seek (keyframe, accurate, burst, MKV)' ("first-frame p50/p95=$([math]::Round($ff.Json.time_to_first_converted_frame_ms.p50,0))/$([math]::Round($ff.Json.time_to_first_converted_frame_ms.p95,0))ms open p50=$([math]::Round($ff.Json.open_ms.p50,0))ms | resume p95=$([math]::Round($rs.Json.resume_to_next_presented_frame_ms.p95,1))ms | accurate seek p50/p95=$([math]::Round($sa.Json.latency_to_converted_frame_ms.p50,0))/$([math]::Round($sa.Json.latency_to_converted_frame_ms.p95,0))ms wrong=$($sa.Json.wrong_frame_count) | key p95=$([math]::Round($sk.Json.latency_to_converted_frame_ms.p95,0))ms wrong=$($sk.Json.wrong_frame_count) | burst p95=$([math]::Round($sb.Json.latency_to_converted_frame_ms.p95,0))ms wrong=$($sb.Json.wrong_frame_count) cancelled=$($sb.Json.video.seeks_cancelled_in_decoder) stale=$($sb.Json.video.stale_dropped) | mkv wrong=$($sm.Json.wrong_frame_count) p95=$([math]::Round($sm.Json.latency_to_converted_frame_ms.p95,0))ms | AMD accurate p95=$([math]::Round($sd.Json.latency_to_converted_frame_ms.p95,0))ms wrong=$($sd.Json.wrong_frame_count) failed=[$($bad -join ',')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ checks = $c; first_frame = $ff.Json; resume = $rs.Json; seek_accurate = $sa.Json; seek_keyframe = $sk.Json; seek_burst = $sb.Json; seek_mkv = $sm.Json; seek_amd_reported = $sd.Json }
            }
            '^G07$' {
                $r = Invoke-MfPlay @('switch', (Get-MfMedia 'main_h264_8a.mp4'), (Get-MfMedia 'second_h264_2a.mp4'), '--n', $Cfg.g07, '--luid', $luids.nv) 300
                $j = $r.Json
                $c = [ordered]@{
                    ran = [bool]$j
                    switch_p95_le_1000 = ($j -and [double]$j.switch_to_first_frame_ms.p95 -le 1000)
                    handles_growth_le_50 = ($j -and ([int]$j.handles_before_after[1] - [int]$j.handles_before_after[0]) -le 50)
                    private_growth_le_64_mib = ($j -and ([double]$j.private_mib_before_after[1] - [double]$j.private_mib_before_after[0]) -le 64)
                }
                $bad = @($c.Keys | Where-Object { -not $c[$_] })
                Add-MfResult 'G07' 'fast switching between files' ("switches=$($j.switches) first-frame p50/p95=$([math]::Round($j.switch_to_first_frame_ms.p50,0))/$([math]::Round($j.switch_to_first_frame_ms.p95,0))ms handles=$($j.handles_before_after -join '->') private=$(($j.private_mib_before_after | ForEach-Object { [math]::Round($_,1) }) -join '->')MiB failed=[$($bad -join ',')] $($r.Err)") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ checks = $c; result = $j }
            }
            '^G08$' {
                $rows = @()
                foreach ($n in 1, 2, 4, 8) {
                    $r = Invoke-MfPlay @('mix', (Get-MfMedia "main_h264_${n}a.mp4"), '--tracks', $n, '--order', 'reverse', '--scenario', 'basic', '--realtime', 1, '--secs', $Cfg.g08) 120
                    $j = $r.Json
                    if (-not $j) { $rows += [pscustomobject]@{ case = "mp4 $n tracks realtime"; ok = $false; note = "no result $($r.Code) $($r.Err)" }; continue }
                    $amps = @($j.phases[0].tone_amplitudes_mean)
                    $okTones = (@(0..($n - 1) | Where-Object { -not (Test-MfTone $amps[$_] 0.0884 0.012) }).Count -eq 0)
                    $c = [ordered]@{ tones_ok = $okTones; no_underruns_after_1s = (@($j.audio.underruns_per_track_after_first_second | Where-Object { $_ -gt 0 }).Count -eq 0); clipped_zero = ([int64]$j.audio.clipped_samples -eq 0); mixed_covers = ([double]$j.audio.mixed_seconds -ge ($Cfg.g08 - 0.2)); lateness_p99_le_20 = ([double]$j.audio.mixer_lateness_ms.p99 -le 20) }
                    $rows += [pscustomobject]@{ case = "mp4 $n tracks realtime"; ok = (@($c.Keys | Where-Object { -not $c[$_] }).Count -eq 0); checks = $c; tone_amplitudes = $amps; mixer_lateness_ms = $j.audio.mixer_lateness_ms; mixer_block_ms = $j.audio.mixer_block_ms; ring_depth_ms = $j.audio.ring_depth_ms_track0; underruns = $j.audio.underruns_per_track; clipped = $j.audio.clipped_samples }
                }
                foreach ($c2 in @(@('main_h264_8a.mkv', 8, 'natural'), @('vp9_opus_2a.webm', 2, 'natural'))) {
                    $r = Invoke-MfPlay @('mix', (Get-MfMedia $c2[0]), '--tracks', $c2[1], '--order', $c2[2], '--scenario', 'basic', '--realtime', 0, '--secs', $Cfg.g08) 120
                    $j = $r.Json
                    if (-not $j) { $rows += [pscustomobject]@{ case = "$($c2[0]) offline"; ok = $false; note = "no result $($r.Code) $($r.Err)" }; continue }
                    $amps = @($j.phases[0].tone_amplitudes_mean)
                    $okT = (@(0..($c2[1] - 1) | Where-Object { -not (Test-MfTone $amps[$_] 0.0884 0.012) }).Count -eq 0) -and ([int64]$j.audio.clipped_samples -eq 0)
                    $rows += [pscustomobject]@{ case = "$($c2[0]) $($c2[1]) tracks offline"; ok = [bool]$okT; tone_amplitudes = $amps; clipped = $j.audio.clipped_samples }
                }
                Add-MfResult 'G08' 'mixer with 1, 2, 4 and 8 tracks (+ MKV 8, WebM 2)' (($rows | ForEach-Object { "$($_.case): $(if ($_.ok) { 'ok' } else { 'FAIL' })" }) -join ' | ') $(if (@($rows | Where-Object { -not $_.ok }).Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ rows = $rows }
            }
            '^G09$' {
                $f8 = Get-MfMedia 'main_h264_8a.mp4'
                $r = Invoke-MfPlay @('mix', $f8, '--tracks', 4, '--order', 'reverse', '--scenario', 'controls', '--realtime', 0) 120
                $rt = Invoke-MfPlay @('mix', $f8, '--tracks', 4, '--order', 'reverse', '--scenario', 'controls', '--realtime', 1) 120
                $sk = Invoke-MfPlay @('mix', $f8, '--tracks', 4, '--order', 'reverse', '--scenario', 'seek', '--realtime', 1) 120
                $ph = @($r.Json.phases | ForEach-Object { , @($_.tone_amplitudes_mean) })
                $c = [ordered]@{}
                if ($ph.Count -eq 5) {
                    $c.p0_all_on = (@(0..3 | Where-Object { -not (Test-MfTone $ph[0][$_] 0.0884 0.012) }).Count -eq 0)
                    $c.p1_muted = ($ph[1][1] -lt 0.005 -and (Test-MfTone $ph[1][0] 0.0884 0.012) -and (Test-MfTone $ph[1][2] 0.0884 0.012))
                    $c.p2_gain_half_and_unmuted = ((Test-MfTone $ph[2][0] 0.0442 0.008) -and (Test-MfTone $ph[2][1] 0.0884 0.012))
                    $c.p3_clipping_counted = ([int64]$r.Json.audio.clipped_samples -gt 0 -and $ph[3][2] -gt 0.5)
                    $c.p4_unity_again = (@(0..3 | Where-Object { -not (Test-MfTone $ph[4][$_] 0.0884 0.012) }).Count -eq 0)
                } else { $c.phases_present = $false }
                $c.offline_no_underruns = ($r.Json -and (@($r.Json.audio.underruns_per_track | Where-Object { $_ -gt 0 }).Count -eq 0))
                $c.realtime_no_underruns_after_1s = ($rt.Json -and (@($rt.Json.audio.underruns_per_track_after_first_second | Where-Object { $_ -gt 0 }).Count -eq 0))
                $c.seek_track_spread_le_25ms = ($sk.Json -and [double]$sk.Json.seek.spread_between_tracks_ms -le 25)
                $bad = @($c.Keys | Where-Object { -not $c[$_] })
                Add-MfResult 'G09' 'per-track volume and mute, clipping, seek alignment' ("phases: $(($ph | ForEach-Object { '[' + (($_ | ForEach-Object { [math]::Round($_,3) }) -join ' ') + ']' }) -join ' ') clipped=$($r.Json.audio.clipped_samples) rt-underruns-after-1s=$($rt.Json.audio.underruns_per_track_after_first_second -join ',') seek spread=$([math]::Round($sk.Json.seek.spread_between_tracks_ms,2))ms failed=[$($bad -join ',')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ checks = $c; offline = $r.Json; realtime = $rt.Json; seek = $sk.Json }
            }
            '^G10$' {
                $file = Get-MfMedia 'second_h264_2a.mp4'
                $a = Invoke-MfPlay @('cycle', $file, '--n', $Cfg.g10, '--audio', 2, '--order', 'reverse', '--luid', $luids.nv) 600
                $b = Invoke-MfPlay @('cycle', $file, '--n', $Cfg.cyc, '--audio', 2, '--order', 'reverse', '--new-gpu', 1, '--luid', $luids.nv) 600
                $cn = Invoke-MfPlay @('cycle', $file, '--n', $Cfg.g10, '--audio', 2, '--order', 'reverse', '--immediate', 1, '--luid', $luids.nv) 600
                $h = { param($s, $i) if ($s.Json -and @($s.Json.series).Count -gt $i) { [int]$s.Json.series[$i].handles } else { -1 } }
                $series = @($a.Json.series)
                $c = [ordered]@{
                    cycles_ran = ($a.Json -and [int]$a.Json.cycles -eq $Cfg.g10)
                    growth_per_cycle_le_0_5_mib = ($a.Json -and [double]$a.Json.private_mib_growth_per_cycle_after_10_cycles -le 0.5)
                    handles_flat_after_warmup = ($series.Count -ge 3 -and (([int]$series[-1].handles - [int]$series[1].handles) -le 10))
                    private_flat_after_warmup = ($series.Count -ge 3 -and (([double]$series[-1].private_mib - [double]$series[1].private_mib) -le 32))
                    new_gpu_each_cycle_ok = ($b.Json -and [int]$b.Json.cycles -eq $Cfg.cyc -and (([int]$b.Json.handles_before_after[1] - [int]$b.Json.handles_before_after[0]) -le 20))
                    cancel_after_open_ok = ($cn.Json -and [int]$cn.Json.cycles -eq $Cfg.g10 -and (([int]$cn.Json.handles_before_after[1] - [int]$cn.Json.handles_before_after[0]) -le 20))
                }
                $bad = @($c.Keys | Where-Object { -not $c[$_] })
                Add-MfResult 'G10' 'open/close cycles and resource release' ("shared device $($Cfg.g10) cycles: handles $($a.Json.handles_before_after -join '->') private $(($a.Json.private_mib_before_after | ForEach-Object { [math]::Round($_,1) }) -join '->')MiB (series handles: $(($series | ForEach-Object { $_.handles }) -join ',')) | new device x$($Cfg.cyc): handles $($b.Json.handles_before_after -join '->') private $(($b.Json.private_mib_before_after | ForEach-Object { [math]::Round($_,1) }) -join '->')MiB | cancel-after-open x$($Cfg.g10): handles $($cn.Json.handles_before_after -join '->') failed=[$($bad -join ',')]") $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ checks = $c; shared_device = $a.Json; new_device = $b.Json; cancel_after_open = $cn.Json }
            }
            '^G11$' {
                $r = Invoke-MfPlay @('bad', (Join-Path $MediaDir 'bad')) 400
                $cases = @($r.Json.cases)
                $noHang = (@($cases | Where-Object { $_.outcome -ne 'returned' }).Count -eq 0)
                $mid = Invoke-MfPlay @('play', (Join-Path $MediaDir 'bad/corrupt_middle.mp4'), '--secs', $(if ($Mini) { 4 } else { 15 }), '--tracks', 2, '--order', 'reverse', '--paced', 1, '--luid', $luids.nv) 90
                $midOk = ($mid.Code -eq 0) -or ($mid.Code -eq 2 -and $mid.Err.Trim().Length -gt 0)
                # kill during decoding
                $kp = Start-Process -FilePath $play -ArgumentList @('play', (Get-MfMedia 'main_h264_8a.mp4'), '--secs', 60, '--tracks', 2, '--order', 'reverse', '--paced', 1, '--luid', $luids.nv) -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $OutDir 'g11-kill.out') -RedirectStandardError (Join-Path $OutDir 'g11-kill.err')
                Register-MfPid $kp.Id; Start-Sleep -Seconds 5; $kp.Kill(); [void]$kp.WaitForExit(10000)
                $after = Invoke-MfPlay @('info', (Get-MfMedia 'main_h264_8a.mp4')) 60
                $killOk = $kp.HasExited -and $after.Json.opened -and (-not (Get-Process -Id $kp.Id -ErrorAction SilentlyContinue))
                $c = [ordered]@{ bad_cases_return_without_hang_or_panic = ($cases.Count -ge 6 -and $noHang); corrupt_middle_no_crash = $midOk; killed_player_leaves_nothing_and_file_still_opens = [bool]$killOk }
                $bad = @($c.Keys | Where-Object { -not $c[$_] })
                Add-MfResult 'G11' 'broken files, errors and termination' (($cases | ForEach-Object { "$($_.file)=$($_.outcome) [$($_.detail)]" }) -join ' | ') $(if ($bad.Count -eq 0) { 'PASS' } else { 'FAIL' }) $OutDir @{ checks = $c; bad = $r.Json; corrupt_middle = @{ code = $mid.Code; err = $mid.Err; json = $mid.Json } }
            }
            '^G12$' {
                $file = Get-MfMedia 'main_4k60_1a.mp4'
                if (-not (Test-Path -LiteralPath $file)) { Add-MfResult 'G12' '4K60 playback' 'NOT RUN: file missing' 'NOT RUN' $OutDir; break }
                $run = Start-MfMonitored @('play', $file, '--secs', $Cfg.g12, '--tracks', 1, '--order', 'reverse', '--paced', 1, '--luid', $luids.nv) 'g12' ($Cfg.g12 - 4) 4
                $j = $run.Json
                if (-not $j) { Add-MfResult 'G12' '4K60 playback' "no result: exit $($run.Code) $($run.Err.Trim())" 'FAIL' $OutDir; break }
                $ck = Get-MfPlayChecks $j
                $v4 = Test-MfV4 (Join-Path $run.Dir 'gpu.csv') $luids.nv
                $ok = $ck.decode_on_gpu -and ($ck.presented_ratio -ge 0.99)
                Add-MfResult 'G12' '4K60 playback (optional)' ("presented=$($j.video.presented)/$($ck.expected_frames) ($($ck.presented_ratio)) late-dropped=$($j.video.dropped_late) interval p95/p99=$([math]::Round($j.video.presentation_interval_ms.p95,2))/$([math]::Round($j.video.presentation_interval_ms.p99,2))ms gpu=$($ck.decode_on_gpu) V4=$($v4.confirmed) cpu=$([math]::Round($run.Summary.metrics.cpu_pct_total.mean,3))%") $(if ($ok) { 'PASS' } else { 'FAIL' }) $OutDir @{ checks = $ck; play = $j; engines = $v4.engines; cpu_pct_total = $run.Summary.metrics.cpu_pct_total }
            }
            default { Write-Warning "unknown scenario $sc" }
        }
    } catch {
        Add-MfResult $sc "scenario $sc" ("ERROR: " + $_.Exception.Message) 'FAIL' $OutDir
    } finally {
        $sw.Stop()
        ('{0},{1},{2},{3}' -f (Get-Date -Format 's'), $BudgetPhase, $sc, $sw.Elapsed.TotalSeconds.ToString('F1', [Globalization.CultureInfo]::InvariantCulture)) | Add-Content -LiteralPath $ledger
        Stop-MfOwn
    }
}
# ---- inputs unchanged after the run; decode modules; mixer configuration ----
$hashAfter = Get-MfMediaHashes
$changedAfter = @($mediaManifest.files | Where-Object { $hashAfter[$_.path] -ne $_.sha256 })
$manifestAfter = $null
if ($ManifestPath) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-harness.exe,mf-play.exe,mf-capture.exe,mf-source.exe' | Out-Host
    $manifestAfter = $LASTEXITCODE
}
$modules = @()
try {
    $mp = Start-Process -FilePath $play -ArgumentList @('play', (Get-MfMedia 'main_h264_8a.mp4'), '--secs', 6, '--tracks', 2, '--order', 'reverse', '--luid', $luids.nv) -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $OutDir 'modules-probe.out')
    Register-MfPid $mp.Id; Start-Sleep -Seconds 4
    $mp.Refresh()
    $modules = @($mp.Modules | ForEach-Object { $_.FileName } | Sort-Object -Unique | Where-Object { $_ -match '(?i)mf|mfreadwrite|mfplat|mfh264|msvp9|av1|dxva|d3d11|nvd|nvwgf|nvcuvid|amdxx|atidxx|aticfx|amdh|vcn|dxgi' } | ForEach-Object { $i = Get-Item -LiteralPath $_; [pscustomobject]@{ path = $_; sha256 = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash; file_version = $i.VersionInfo.FileVersion } })
} catch { $modules = @([pscustomobject]@{ error = $_.Exception.Message }) }
Stop-MfOwn
$payload = [pscustomobject]@{
    generated = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); run_id = $RunId; script_sha256 = $scriptHash; manifest = $ManifestPath; manifest_verify_after_exit = $manifestAfter
    inputs = [pscustomobject]@{ media_manifest = (Join-Path $MediaDir 'media-manifest.json'); files_sha256_before = $hashBefore; files_changed_after_run = @($changedAfter.path); tool_used_to_create = $mediaManifest.tool }
    decode_stack_modules_loaded_by_mf_play = $modules
    mixer_configuration = [pscustomobject]@{ sample_rate = 48000; channels = 2; block_frames = 480; ring_seconds_per_track = 1; headroom_policy = 'linear sum, master gain 1.0, hard clip to [-1,1], clipped samples counted'; clock = 'system clock (no audio device)'; analysis = 'Goertzel per 100 ms window, left channel, tones 300+200k Hz' }
    gpu_luids = [pscustomobject]@{ nv = $luids.nv; amd = $luids.amd }
    results = $results
}
$outPath = Join-Path $OutDir $ResultsFile
$payload | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $outPath -Encoding utf8
Write-Host ("RESULTS: {0}" -f $outPath)
if ($results.Count -eq 0) { Write-Host 'NO SCENARIO WAS EXECUTED - this is NOT a pass.'; exit 2 }
if ($changedAfter.Count -gt 0) { Write-Host "MEDIA FILES CHANGED DURING THE RUN: $($changedAfter.path -join ', ')"; exit 1 }
if ($ManifestPath -and $manifestAfter -ne 0) { Write-Host 'MANIFEST VERIFICATION AFTER THE RUN FAILED.'; exit 1 }
if (@($results | Where-Object status -eq 'FAIL').Count -gt 0) { exit 1 }
exit 0
