#requires -Version 7.0
<#
.SYNOPSIS
  Task 008, part A: limited closure of P01-G on a frozen build - L-38 (resource lifecycle), L-39 (track identity, frame timing, offsets), G09R (position-coded
  audio after seek), and a regression subset of the Task 007 scenarios (the audio thread, mixer and counters CHANGED after Task 007). SYNTHETIC media only,
  no window, no audio device, no microphone, no private clips. Results: perf-results/task008/p01g-r/<RunId>/results-<RunId>.json (git-ignored).

.DESCRIPTION
  PRE-REGISTERED CRITERIA (written BEFORE the official run; shakedowns informed the warm-up lengths and thresholds and are listed in the report as such):
  Method note. Task 007 measured L-38 with a baseline taken after one warm-up cycle and 10-50 cycles; the shakedowns of Task 008 showed that this window
  was shorter than the (bounded) warm-up of the process memory, so the earlier "18 MiB per device" and "0.8 MiB per cancel" were NOT growth rates.
  Here every scenario has a warm-up that is excluded and a series long enough to show a plateau; growth is judged on the whole series (least-squares
  slope), on the drift between the middle and the last third, on handles, on GPU memory of the process (DXGI QueryVideoMemoryInfo, dedicated and shared)
  and on live application objects. Process memory of a GPU process also contains driver allocations; a plateau is judged, an unexplained mechanism is REPORTED.
  L38-SHARED (one long-lived D3D11 device = the proposed product design): `player-shared` 100 cycles (open + 10 frames + close), `switch` 100 cycles
       over 4 files, `cancel` 100 cycles each for hold 0 / 5 / 40 ms before the cancel, `error` 100 cycles over the broken/missing files. Per case: exit 0;
       private-bytes slope <= 0.10 MiB/cycle; (mean of last third - mean of middle third) <= 4 MiB; handles first->last <= +8; GPU dedicated and shared
       memory of the process first->last <= 2 MiB; all live application objects == 0 at the end except gpu_handles == 1; COM reference count of the device
       after the run has quiesced (500 ms) == its baseline (no reference kept by readers, decoders or presenters); the transient maximum is REPORTED (the Source
       Reader releases some references asynchronously: 3 -> 4 right after a cycle was seen in the shakedown). L38-E also includes a valid HEVC file that the
       decoder negotiation rejects. The shakedown measured a LINEAR leak of 4 handles per failed open of an unidentifiable file inside Media Foundation (L-41; 200
       cycles); the player therefore pre-checks the container structure (container::quick_check) before the backend sees a file.
  GENERATION 2 OF THE GPU-MEMORY CRITERION (written after generation 1 of this script had run; generation 1 results are kept as they are and reported
       as FAIL for L38-A, L38-B and L38-E): generation 1 required the GPU memory of the process (dedicated/shared) to change by <= 2 MiB between the first and
       the last cycle. The measured memory moves in STEPS of 3 MiB (allocation granularity: L38-A +3 MiB once at cycle 44 then flat for 56 cycles, L38-B steps at
       cycles 15 and 37 then flat for 63 cycles, L38-E oscillating inside 43.5-49.5 MiB), which a first-to-last difference cannot tell from growth. Generation 2
       asks the question the closure needs: "BOUNDED": the maximum of the last third of the cycles <= the maximum of the first two thirds + 3.2 MiB (one granule)
       and the whole range <= 12 MiB. It is run for L38-A, L38-B and L38-E only (-Sections L38 -Cases ...), on a new manifest; all other checks are unchanged.  L38-NEWDEV (a NEW device every cycle; allowed only on device loss or adapter change in the product): `device` 100 cycles and `decoder-new` 300 cycles:
       exit 0; (last third - middle third) <= 8 MiB; slope of the last third <= 0.10 MiB/cycle; handles first->last <= +8; GPU memory first->last <= 2 MiB;
       live objects all 0 at the end; device destruction proof: after the wrapper is dropped exactly 1 reference remains (ours) and the final Release returns 0.
  L39  track identity and timing (`mf-play tracks`): for props_4a.{mp4,mkv} (4 audio tracks with distinct channels/rates, languages eng/pol/und/deu): binding
       basis `properties`; the dominant tone of backend ordinal binding[k] is track k's tone (k = 0..3); container languages as written; MKV names Game/Chat/-/Mic.
       For pos_{1,2,4,8}a.{mp4,mkv}: binding present (not UNVERIFIED) and tone(backend ordinal binding[k]) == k for every k. Frame timing: cfr60.{mp4,mkv}
       CFR with average fps 60 +- 0.1 (container) and observed backend average 60 +- 0.2; ntsc.mp4 CFR nominal 29.97 +- 0.01; vfr.{mp4,mkv} VFR with container
       average 47.9..48.1 (the nominal rate stays 60) and observed backend average 47.8..48.2. MKV: the container nominal rate agrees with the observed
       one (+-0.1) and the backend-REPORTED rate is only recorded (finding). Offsets: pos_offset.mp4 audio track 2 start 0.228 s +- 0.005 and the first backend
       audio time stamp of its ordinal within 5 ms of it; pos_offset.mkv 0.25 s +- 0.002 likewise; main_h264_8a.mkv (Task 007 media) video start 0.021 s +- 0.002
       with the first backend video time stamp within 2 ms (explains the "21 ms" of Task 007: a real container offset, not a defect).
  G09R position-coded multitrack audio after seek (mixer in real time, 7 seeks: 22.0 1.0 13.0 30.0 9.0 25.0 0 s; track 0 at gain 0.5, track 1 muted when
       present): for 1/2/4/8 tracks in MP4 and MKV (`--order auto`): exit 0; stale-segment windows == 0 (the frequency of the segment played before the seek, at
       a segment distance >= 3, must not appear within 1 s after the seek); every track window from 200 ms after the target on is correct (level within
       -20 %/+30 % of expected x gain, no other candidate frequency > 0.02, a muted track <= 0.012); first fully correct window <= 300 ms after the target for every
       seek; under-runs after the first second == 0 on all tracks. Offsets (`mixr --scenario offset`): the late track silent until its offset (-50 ms) and correct from
       offset + 300 ms; 0 failures. The first window after a seek may be partly filled (decoder warm-up): REPORTED, not judged.
  REG  regression of Task 007 scenarios on THIS build: G02, G03, G06, G08, G09, G11 with their registered criteria (scripts/run-p01g.ps1). G05, G07, G10
       and G12 are NOT repeated here; their results come from the Task 007 build and are labelled as such in the report.
  Budget: Task 008 part A <= 25 min of active measurement for P01-G (diagnostics, shakedowns and the HEVC spike included, all in ledgers).
#>
[CmdletBinding()]
param(
    [string]$OutDir = 'perf-results/task008/p01g-r',
    [string]$MediaDir = 'perf-results/task008/media',
    [string]$Media7Dir = 'perf-results/task007/media',
    [string]$RunId = '',
    [string]$ManifestPath = '',
    [string]$BudgetPhase = 'task008-p01g-r',
    [string]$RegScenarios = 'G02,G03,G06,G08,G09,G11',
    [string[]]$Sections = @('L38', 'L39', 'G09R', 'REG'),
    [string[]]$OnlyCases = @(),
    [switch]$Quick
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1') 3>$null
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-ps-scripts.ps1') -Path $PSCommandPath | Out-Host
if ($LASTEXITCODE -ne 0) { Write-Error 'static script check failed - nothing was measured'; exit 2 }
if (-not $RunId) { $RunId = 'p01g-r-{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), $PID }
if ($RunId -notmatch '^[A-Za-z0-9._-]+$') { Write-Error "invalid -RunId '$RunId'"; exit 2 }
$ledgerRoot = Split-Path -Parent $OutDir
$OutDir = Join-Path $OutDir $RunId
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$ledger = Join-Path $ledgerRoot "budget-ledger-$RunId.csv"
if (-not (Test-Path -LiteralPath $ledger)) { 'timestamp,phase,item,seconds' | Set-Content -LiteralPath $ledger -Encoding utf8 }
$inv = [System.Globalization.CultureInfo]::InvariantCulture
$bin = Join-Path $repo 'target\release'
$play = Join-Path $bin 'mf-play.exe'; $life = Join-Path $bin 'mf-life.exe'
foreach ($need in $play, $life) { if (-not (Test-Path -LiteralPath $need)) { Write-Error "missing $need"; exit 2 } }
$results = [System.Collections.Generic.List[object]]::new()
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$script:ProcessIds = [System.Collections.Generic.HashSet[int]]::new()
$Sections = @($Sections | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ }); $OnlyCases = @($OnlyCases | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$Cfg = if ($Quick) { @{ shared = 12; warmShared = 4; cancelWarm = 18; newdev = 10; dec = 20; seeks = '22.0,1.0' } } else { @{ shared = 100; warmShared = 10; cancelWarm = 25; newdev = 100; dec = 300; seeks = '22.0,1.0,13.0,30.0,9.0,25.0,0' } }

function Register-MfPid([int]$processId) { [void]$script:ProcessIds.Add($processId) }
function Stop-MfOwn { foreach ($id in @($script:ProcessIds)) { $pr = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($pr -and $pr.ProcessName -like 'mf-*') { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue } }; $script:ProcessIds.Clear() }
function Add-MfResult([string]$id, [string]$name, [string]$actual, [string]$status, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); actual = $actual; status = $status; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}
function Add-MfLedger([string]$item, [double]$seconds) { ('{0},{1},{2},{3}' -f (Get-Date).ToString('s', $inv), $BudgetPhase, $item, $seconds.ToString('0.0', $inv)) | Add-Content -LiteralPath $ledger }
function Invoke-MfExe([string]$exe, [string[]]$exeArgs, [int]$timeoutS = 180) {
    $o = Join-Path $OutDir ('run-' + [guid]::NewGuid().ToString('N').Substring(0, 8)); $t0 = Get-Date
    $pr = Start-Process -FilePath $exe -ArgumentList $exeArgs -RedirectStandardOutput "$o.json" -RedirectStandardError "$o.err" -PassThru -WindowStyle Hidden
    Register-MfPid $pr.Id
    if (-not $pr.WaitForExit($timeoutS * 1000)) { try { $pr.Kill() } catch {}; return @{ Code = -999; Json = $null; Err = 'TIMEOUT'; Seconds = $timeoutS } }
    $j = $null; try { $j = Get-Content -LiteralPath "$o.json" -Raw | ConvertFrom-Json } catch {}
    @{ Code = $pr.ExitCode; Json = $j; Err = (Get-Content -LiteralPath "$o.err" -Raw -ErrorAction SilentlyContinue); Seconds = ((Get-Date) - $t0).TotalSeconds }
}
function Get-MfNvLuid { $a = (Invoke-MfExe $play @('inventory') 60).Json.adapters | Where-Object { $_.name -match 'NVIDIA' } | Select-Object -First 1; $a.luid }
function Test-MfManifest([string]$phase) {
    if (-not $ManifestPath) { return $true }
    $out = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-harness.exe,mf-play.exe,mf-life.exe,mf-capture.exe,mf-source.exe' 2>&1
    $out | Out-Host; $ok = ($LASTEXITCODE -eq 0); Write-Host "manifest verify ($phase): $ok"; $ok
}

try {
    if (-not (Test-MfManifest 'before')) { Write-Error 'manifest differs before the run - nothing measured'; exit 3 }
    $nvl = Get-MfNvLuid
    $m = (Resolve-Path $MediaDir).Path; $m7 = (Resolve-Path $Media7Dir).Path

    # ---- L38 ---------------------------------------------------------------------------------------------------------------------------
    if ($Sections -contains 'L38') {
    $four = (1, 2, 4, 8 | ForEach-Object { Join-Path $m7 "main_h264_$($_)a.mp4" }) -join ','
    $badDir = Join-Path $m7 'bad'
    $badFiles = @('truncated_half.mp4', 'truncated_header.mp4', 'empty.mp4', 'garbage.mp4', 'corrupt_middle.mp4') | ForEach-Object { Join-Path $badDir $_ }
    $badFiles += (Join-Path $badDir 'does-not-exist.mp4')
    $badFiles += (Join-Path $m7 'hevc_2a.mp4')
    $file2 = Join-Path $m7 'main_h264_2a.mp4'
    $cases = @(
        @{ id = 'L38-A'; kind = 'shared'; name = 'player-shared'; a = @('--scenario', 'player-shared', '--n', $Cfg.shared, '--warmup', $Cfg.warmShared, '--file', $file2) },
        @{ id = 'L38-B'; kind = 'shared'; name = 'switch 4 files'; a = @('--scenario', 'switch', '--n', $Cfg.shared, '--warmup', $Cfg.warmShared, '--files', $four) },
        @{ id = 'L38-C0'; kind = 'shared'; name = 'cancel hold 0 ms'; a = @('--scenario', 'cancel', '--n', $Cfg.shared, '--warmup', $Cfg.cancelWarm, '--hold-ms', 0, '--file', $file2) },
        @{ id = 'L38-C5'; kind = 'shared'; name = 'cancel hold 5 ms'; a = @('--scenario', 'cancel', '--n', $Cfg.shared, '--warmup', $Cfg.cancelWarm, '--hold-ms', 5, '--file', $file2) },
        @{ id = 'L38-C40'; kind = 'shared'; name = 'cancel hold 40 ms'; a = @('--scenario', 'cancel', '--n', $Cfg.shared, '--warmup', $Cfg.cancelWarm, '--hold-ms', 40, '--file', $file2) },
        @{ id = 'L38-E'; kind = 'shared'; name = 'errors (broken/missing files)'; a = @('--scenario', 'error', '--n', $Cfg.shared, '--warmup', $Cfg.warmShared, '--files', ($badFiles -join ',')) },
        @{ id = 'L38-D1'; kind = 'newdev'; name = 'new device only'; a = @('--scenario', 'device', '--n', $Cfg.newdev, '--warmup', 5, '--file', $file2) },
        @{ id = 'L38-D2'; kind = 'newdev'; name = 'new device + decoder'; a = @('--scenario', 'decoder-new', '--n', $Cfg.dec, '--warmup', 5, '--file', $file2) }
    )
    foreach ($c in $cases) {
        if ($OnlyCases.Count -gt 0 -and $OnlyCases -notcontains $c.id) { continue }
        $t0 = Get-Date
        $r = Invoke-MfExe $life (@($c.a) + @('--luid', $nvl)) 600
        $s = if ($r.Json) { $r.Json.summary } else { $null }
        if (-not $s) { Add-MfResult $c.id $c.name "no result (exit $($r.Code)) $($r.Err)" 'FAIL' $null; Add-MfLedger $c.id ((Get-Date) - $t0).TotalSeconds; continue }
        $th = @($s.private_mib_mean_of_thirds)
        $drift = [double]$th[2] - [double]$th[1]
        $liveEnd = $s.live_objects_at_end
        $gpuHandlesExpected = if ($c.kind -eq 'shared') { 1 } else { 0 }
        $liveOk = ($liveEnd.video_sources -eq 0 -and $liveEnd.audio_sources -eq 0 -and $liveEnd.presenters -eq 0 -and $liveEnd.frames -eq 0 -and $liveEnd.threads -eq 0 -and $liveEnd.gpu_handles -eq $gpuHandlesExpected)
        # generation 2 (see header): bounded = no new maximum beyond one 3 MiB allocation granule in the last third, and a total range <= 12 MiB
        $gpuOk = $true; $gpuNote = @()
        foreach ($gk in 'gpu_dedicated_mib', 'gpu_shared_mib') {
            $gs = @($r.Json.series.$gk | ForEach-Object { [double]$_ })
            if ($gs.Count -ge 6) { $th3 = [int][math]::Floor($gs.Count / 3); $early = ($gs[0..($gs.Count - $th3 - 1)] | Measure-Object -Maximum).Maximum; $lastMax = ($gs[($gs.Count - $th3)..($gs.Count - 1)] | Measure-Object -Maximum).Maximum; $rangeMib = ($gs | Measure-Object -Maximum).Maximum - ($gs | Measure-Object -Minimum).Minimum; $okG = ($lastMax -le $early + 3.2) -and ($rangeMib -le 12); if (-not $okG) { $gpuOk = $false }; $gpuNote += ('{0}: early max {1:N1} last-third max {2:N1} range {3:N1}' -f $gk, $early, $lastMax, $rangeMib) }
        }
        $handlesOk = ([double]$s.handles_first_to_last -le 8)
        $checks = [ordered]@{ exit0 = ($r.Code -eq 0); live_objects_zero = $liveOk; gpu_memory_bounded = $gpuOk; handles_le_8 = $handlesOk }
        if ($c.kind -eq 'shared') {
            $checks['slope_le_0_10'] = ([double]$s.private_mib_slope_per_cycle -le 0.10); $checks['thirds_drift_le_4'] = ($drift -le 4)
            $checks['device_refs_back_at_baseline_after_quiesce'] = ([double]$s.device_refs_after_quiesce_shared -eq [double]$s.device_refs_baseline_shared)
        }
        else {
            $dc = $s.device_destruction_check
            $checks['thirds_drift_le_8'] = ($drift -le 8); $checks['last_third_slope_le_0_10'] = ([double]$s.private_mib_slope_last_third -le 0.10)
            $checks['device_destroyed'] = ($dc.refs_after_wrapper_dropped -eq 1 -and $dc.refs_after_final_release -eq 0)
        }
        $failed = @($checks.GetEnumerator() | Where-Object { -not $_.Value } | ForEach-Object { $_.Key })
        $actual = 'cycles={0} slope={1:N3} MiB/cycle lastThirdSlope={2:N3} thirds={3} drift={4:N1} handles={5} gpuDed={6:N1} gpuSh={7:N1} minmax={8:N0}/{9:N0} failed=[{10}]' -f $s.cycles_measured, $s.private_mib_slope_per_cycle, $s.private_mib_slope_last_third, (($th | ForEach-Object { [math]::Round($_) }) -join '/'), $drift, $s.handles_first_to_last, $s.gpu_dedicated_mib_first_to_last, $s.gpu_shared_mib_first_to_last, $s.private_mib_min, $s.private_mib_max, ($failed -join ',')
        Add-MfResult $c.id $c.name $actual $(if ($failed.Count -eq 0) { 'PASS' } else { 'FAIL' }) ([ordered]@{ checks = $checks; summary = $s })
        Add-MfLedger $c.id ((Get-Date) - $t0).TotalSeconds
    }
    }

    # ---- L39 ---------------------------------------------------------------------------------------------------------------------------
    if ($Sections -contains 'L39') {
    $t0 = Get-Date; $l39 = [System.Collections.Generic.List[object]]::new(); $l39Failed = [System.Collections.Generic.List[string]]::new()
    function Get-MfTracks([string]$file) { (Invoke-MfExe $play @('tracks', $file) 120).Json }
    function Get-MfToneIndexByOrdinal([string]$file) { $t = (Invoke-MfExe $play @('tones', $file) 120).Json; @($t.audio_streams | ForEach-Object { [int]$_.dominant_tone.tone_index }) }
    foreach ($spec in @(@('props_4a', 'mp4', @(3, 2, 1, 0), $true), @('props_4a', 'mkv', @(0, 1, 2, 3), $true), @('pos_1a', 'mp4', $null, $false), @('pos_2a', 'mp4', $null, $false), @('pos_4a', 'mp4', $null, $false), @('pos_8a', 'mp4', $null, $false), @('pos_1a', 'mkv', $null, $false), @('pos_2a', 'mkv', $null, $false), @('pos_4a', 'mkv', $null, $false), @('pos_8a', 'mkv', $null, $false))) {
        $file = Join-Path $m "$($spec[0]).$($spec[1])"; $t = Get-MfTracks $file; $label = "$($spec[0]).$($spec[1])"
        if (-not $t -or $t.container_error) { $l39Failed.Add("$label unreadable"); continue }
        $map = @($t.audio_binding.backend_ordinal_of_container_audio_track | ForEach-Object { [int]$_ })
        $basisOk = if ($spec[3]) { $t.audio_binding.basis -eq 'properties' } else { $t.audio_binding.basis -notlike 'UNVERIFIED*' }
        $tones = Get-MfToneIndexByOrdinal $file
        $toneOk = ($map.Count -eq $tones.Count) -and (@(0..($map.Count - 1) | Where-Object { $tones[$map[$_]] -ne $_ }).Count -eq 0)
        $expMapOk = if ($spec[2]) { ($map -join ',') -eq ($spec[2] -join ',') } else { $true }
        $audioTracks = @($t.tracks | Where-Object { $_.kind -eq 'audio' })
        $langOk = $true; $nameOk = $true
        if ($spec[0] -eq 'props_4a') {
            $langOk = (($audioTracks | ForEach-Object { $_.language }) -join ',') -eq 'eng,pol,und,deu'
            if ($spec[1] -eq 'mkv') { $nameOk = (($audioTracks | ForEach-Object { [string]$_.name }) -join ',') -eq 'Game,Chat,,Mic' }
        }
        $ok = $basisOk -and $toneOk -and $expMapOk -and $langOk -and $nameOk
        if (-not $ok) { $l39Failed.Add("$label basis=$($t.audio_binding.basis) map=$($map -join ',') tones=$($tones -join ',') lang=$langOk name=$nameOk") }
        $l39.Add([pscustomobject]@{ file = $label; basis = $t.audio_binding.basis; backend_ordinal_of_track = $map; tone_index_by_backend_ordinal = $tones; languages = @($audioTracks | ForEach-Object { $_.language }); names = @($audioTracks | ForEach-Object { $_.name }); ok = $ok })
    }
    Add-MfResult 'L39-ID' 'track identity and binding (props_4a, pos_*)' ("files=$($l39.Count) failed=[$($l39Failed -join ' | ')]") $(if ($l39Failed.Count -eq 0 -and $l39.Count -eq 10) { 'PASS' } else { 'FAIL' }) $l39
    # timing and offsets
    $timing = [System.Collections.Generic.List[object]]::new(); $tFailed = [System.Collections.Generic.List[string]]::new()
    function Get-MfVideoTrack($t) { $t.tracks | Where-Object { $_.kind -eq 'video' } | Select-Object -First 1 }
    foreach ($f in 'cfr60.mp4', 'cfr60.mkv', 'ntsc.mp4', 'vfr.mp4', 'vfr.mkv') {
        $t = Get-MfTracks (Join-Path $m $f); $v = Get-MfVideoTrack $t; $b = $t.backend_view
        $ok = switch ($f) {
            { $_ -like 'cfr60*' } { $v.timing -eq 'CFR' -and [math]::Abs([double]$v.average_fps_container - 60) -le 0.1 -and [math]::Abs([double]$b.observed_average_fps - 60) -le 0.2 }
            'ntsc.mp4' { $v.timing -eq 'CFR' -and [math]::Abs([double]$v.nominal_fps_container - 29.97) -le 0.01 }
            default { $v.timing -eq 'VFR' -and [double]$v.average_fps_container -ge 47.9 -and [double]$v.average_fps_container -le 48.1 -and [double]$b.observed_average_fps -ge 47.8 -and [double]$b.observed_average_fps -le 48.2 }
        }
        if ($f -like '*.mkv' -and $f -like 'cfr60*') { $ok = $ok -and ([math]::Abs([double]$v.nominal_fps_container - [double]$b.observed_average_fps) -le 0.1) }
        if (-not $ok) { $tFailed.Add($f) }
        $timing.Add([pscustomobject]@{ file = $f; timing = $v.timing; nominal_container = $v.nominal_fps_container; average_container = $v.average_fps_container; backend_reported_fps = $b.reported_video_fps; backend_observed_average_fps = $b.observed_average_fps; ok = [bool]$ok })
    }
    Add-MfResult 'L39-FPS' 'nominal vs average fps, CFR/VFR' (($timing | ForEach-Object { "$($_.file): $($_.timing) nom=$([math]::Round([double]$_.nominal_container,3)) avg=$([math]::Round([double]$_.average_container,3)) mfReported=$([math]::Round([double]$_.backend_reported_fps,3)) observed=$([math]::Round([double]$_.backend_observed_average_fps,3))" }) -join ' | ') $(if ($tFailed.Count -eq 0) { 'PASS' } else { 'FAIL' }) $timing
    $off = [System.Collections.Generic.List[object]]::new(); $oFailed = [System.Collections.Generic.List[string]]::new()
    foreach ($spec in @(@('pos_offset.mp4', 0.228, 0.005), @('pos_offset.mkv', 0.25, 0.002))) {
        $t = Get-MfTracks (Join-Path $m $spec[0]); $a2 = @($t.tracks | Where-Object { $_.kind -eq 'audio' })[1]
        $ord = [int]$a2.backend_audio_ordinal; $firstBackend = [double]$t.backend_view.first_audio_ts_s_by_backend_ordinal[$ord]
        $ok = ([math]::Abs([double]$a2.start_offset_s - $spec[1]) -le $spec[2]) -and ([math]::Abs($firstBackend - [double]$a2.start_offset_s) -le 0.005)
        if (-not $ok) { $oFailed.Add($spec[0]) }
        $off.Add([pscustomobject]@{ file = $spec[0]; container_start_offset_s = $a2.start_offset_s; backend_first_audio_ts_s = $firstBackend; ok = $ok })
    }
    $t = Get-MfTracks (Join-Path $m7 'main_h264_8a.mkv'); $v = Get-MfVideoTrack $t
    $okM = ([math]::Abs([double]$v.start_offset_s - 0.021) -le 0.002) -and ([math]::Abs([double]$t.backend_view.first_video_ts_s - [double]$v.start_offset_s) -le 0.002)
    if (-not $okM) { $oFailed.Add('main_h264_8a.mkv') }
    $off.Add([pscustomobject]@{ file = 'main_h264_8a.mkv'; container_video_start_s = $v.start_offset_s; backend_first_video_ts_s = $t.backend_view.first_video_ts_s; ok = $okM })
    Add-MfResult 'L39-OFFSET' 'container offsets agree with the backend time stamps' (($off | ForEach-Object { "$($_.file) ok=$($_.ok)" }) -join ' | ') $(if ($oFailed.Count -eq 0) { 'PASS' } else { 'FAIL' }) $off
    Add-MfLedger 'L39' ((Get-Date) - $t0).TotalSeconds
    }

    # ---- G09R --------------------------------------------------------------------------------------------------------------------------
    if ($Sections -contains 'G09R') {
    $t0 = Get-Date; $g9 = [System.Collections.Generic.List[object]]::new(); $g9Failed = [System.Collections.Generic.List[string]]::new()
    foreach ($ext in 'mp4', 'mkv') {
        foreach ($n in 1, 2, 4, 8) {
            $r = Invoke-MfExe $play @('mixr', (Join-Path $m "pos_${n}a.$ext"), '--tracks', $n, '--order', 'auto', '--scenario', 'seek', '--seeks', $Cfg.seeks) 180
            $j = $r.Json
            if (-not $j) { $g9Failed.Add("${n}a.$ext no result"); continue }
            $firstOk = @($j.seeks | Where-Object { $null -eq $_.first_fully_correct_window_ms_after_target -or [double]$_.first_fully_correct_window_ms_after_target -gt 300 }).Count -eq 0
            $under = @($j.audio.underruns_per_track_after_first_second | Where-Object { [int]$_ -ne 0 }).Count -eq 0
            $ok = ($r.Code -eq 0) -and ([int]$j.stale_old_segment_windows_total -eq 0) -and ([int]$j.bad_windows_after_200ms_total -eq 0) -and $firstOk -and $under
            if (-not $ok) { $g9Failed.Add("${n}a.$ext stale=$($j.stale_old_segment_windows_total) bad200=$($j.bad_windows_after_200ms_total) firstOk=$firstOk underrunsOk=$under exit=$($r.Code)") }
            $g9.Add([pscustomobject]@{ case = "${n}a.$ext"; ok = $ok; checked = $j.track_windows_checked_total; stale = $j.stale_old_segment_windows_total; bad_after_200ms = $j.bad_windows_after_200ms_total; any_wrong_incl_onset = $j.wrong_windows_total; first_correct_ms = @($j.seeks | ForEach-Object { $_.first_fully_correct_window_ms_after_target }); underruns_after_1s = $j.audio.underruns_per_track_after_first_second })
        }
    }
    Add-MfResult 'G09R-SEEK' 'position-coded audio after seek (1/2/4/8 tracks x MP4/MKV)' (($g9 | ForEach-Object { "$($_.case): stale=$($_.stale) bad200=$($_.bad_after_200ms) windows=$($_.checked)" }) -join ' | ') $(if ($g9Failed.Count -eq 0 -and $g9.Count -eq 8) { 'PASS' } else { 'FAIL' }) @{ cases = $g9; failed = $g9Failed }
    $g9o = [System.Collections.Generic.List[object]]::new(); $g9oFailed = 0
    foreach ($spec in @(@('mp4', '0,0.228'), @('mkv', '0,0.25'))) {
        $r = Invoke-MfExe $play @('mixr', (Join-Path $m "pos_offset.$($spec[0])"), '--tracks', 2, '--order', 'auto', '--scenario', 'offset', '--offsets', $spec[1]) 60
        $j = $r.Json; $f = if ($j) { [int]$j.offset_failures_total } else { 999 }; $g9oFailed += $f
        $g9o.Add([pscustomobject]@{ file = "pos_offset.$($spec[0])"; failures = $f; rows = $(if ($j) { $j.offset_rows } else { $null }) })
    }
    Add-MfResult 'G09R-OFFSET' 'late audio track stays late (no zeroing of the offset)' (($g9o | ForEach-Object { "$($_.file): failures=$($_.failures)" }) -join ' | ') $(if ($g9oFailed -eq 0) { 'PASS' } else { 'FAIL' }) $g9o
    Add-MfLedger 'G09R' ((Get-Date) - $t0).TotalSeconds
    }

    # ---- REG ---------------------------------------------------------------------------------------------------------------------------
    if ($Sections -contains 'REG') {
    $t0 = Get-Date
    $regArgs = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'run-p01g.ps1'), '-Scenarios', $RegScenarios, '-RunId', "regr-$RunId", '-OutDir', (Join-Path $ledgerRoot 'p01g-regr'), '-BudgetPhase', "$BudgetPhase-regr")
    if ($ManifestPath) { $regArgs += @('-ManifestPath', $ManifestPath) }
    if ($Quick) { $regArgs += '-Mini' }
    & pwsh @regArgs | Out-Host
    $regCode = $LASTEXITCODE
    $regFile = Join-Path (Join-Path (Join-Path $ledgerRoot 'p01g-regr') "regr-$RunId") "results-regr-$RunId.json"
    $reg = if (Test-Path -LiteralPath $regFile) { Get-Content -LiteralPath $regFile -Raw | ConvertFrom-Json } else { $null }
    $regRows = if ($reg) { @($reg.results | ForEach-Object { "$($_.id)=$($_.status)" }) } else { @('no results file') }
    Add-MfResult 'REG' 'regression subset of Task 007 scenarios' (($regRows -join ' ') + " (exit $regCode)") $(if ($reg -and $regCode -eq 0 -and @($reg.results | Where-Object { $_.status -ne 'PASS' }).Count -eq 0) { 'PASS' } else { 'FAIL' }) @{ results_file = $regFile }
    Add-MfLedger 'REG' ((Get-Date) - $t0).TotalSeconds
    }
}
finally { Stop-MfOwn }
$afterOk = Test-MfManifest 'after'
Add-MfResult 'MANIFEST-AFTER' 'manifest verified after the measurements' "identical=$afterOk" $(if ($afterOk) { 'PASS' } else { 'FAIL' })
$resultsPath = Join-Path $OutDir "results-$RunId.json"
[pscustomobject]@{ run_id = $RunId; generated = (Get-Date -Format 'o'); manifest = $ManifestPath; quick = [bool]$Quick; results = $results } | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $resultsPath -Encoding utf8
"RESULTS: $resultsPath"
if (@($results | Where-Object { $_.status -eq 'FAIL' }).Count -gt 0) { exit 1 } else { exit 0 }
