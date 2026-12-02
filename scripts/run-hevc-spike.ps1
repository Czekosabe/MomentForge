#requires -Version 7.0
<#
.SYNOPSIS
  Task 008, part A: minimal HEVC spike with the FFmpeg LGPL-shared build approved by the owner (tools/ffmpeg-lgpl/, BtbN n8.1, archive SHA-256 in
  the results). ONLY the command line tools of that archive (ffmpeg.exe, ffprobe.exe) are used as MEASUREMENT instruments - no Rust binding, no
  integration, no product decision. SYNTHETIC media only (perf-results/task007/media/hevc_2a.mp4 and its MKV copy), no window, no audio output.

.DESCRIPTION
  PRE-REGISTERED CRITERIA (written BEFORE the measurements; failed items are kept and reported):
  H01  the build is LGPL: `-L` text names the LGPL, the configuration has --enable-version3 and NEITHER --enable-gpl NOR --enable-nonfree and no
       libx264/libx265; hwaccels list includes d3d11va; a native `hevc` decoder exists.
  H02  open: ffprobe reads hevc_2a.mp4 and hevc_2a.mkv: video hevc Main 1920x1080 avg_frame_rate 60/1, two audio streams, duration 60 +- 0.5 s.
  H03  1080p60 decode, 20 s paced (-re), NVIDIA and AMD with `-hwaccel d3d11va -hwaccel_output_format d3d11` (frames stay on the GPU, output = null):
       exit 0; no hwaccel failure/fallback text in the log; frames >= 99 % of 1200; V4 = an engine matching Decode|Codec|VCN with mean >= 1 % for the
       ffmpeg PID and the LUID of the adapter; CPU of the process (harness, % of the whole machine) mean <= 5 %. Software decode (-hwaccel none, NVIDIA
       adapter irrelevant) is run for contrast and REPORTED (CPU, engine), not judged.
  H04  time to the first decoded frame (process start to exit with -frames:v 1, includes loading the DLLs), 5 runs each of HW (NVIDIA) and software: REPORTED
       (an upper bound for a library; process start dominates); judged only as <= 3000 ms for the HW median.
  H05  accurate seek, 20 seeds-fixed targets in each of MP4 and MKV (hardware decode, frame downloaded only for the id read-out): the frame that is
       output has pts in [T, T + 1/60 + 1 ms] AND its id (16-bit strip in the picture) == round((pts - first_pts) * 60); 0 wrong in 20 of 20.
  H06  time line: ffprobe packets of the video stream: count == 3600; consecutive pts differences all 1/60 s +- 1 ms (CFR); first pts reported per container.
  H07  resource release over repeated open/close inside one process: NOT RUN - a command line process cannot show it; needs a library binding (no consent).
  Budget: part of the P01-G closure budget (25 min in total); this script is expected to take about 3-4 minutes.
#>
[CmdletBinding()]
param(
    [string]$OutDir = 'perf-results/task008/hevc-spike',
    [string]$RunId = 'hevc-1',
    [string]$MediaMp4 = 'perf-results/task007/media/hevc_2a.mp4',
    [string]$MediaMkv = 'perf-results/task008/media/hevc_2a.mkv',
    [string]$FfmpegDir = 'tools/ffmpeg-lgpl/n8.1/ffmpeg-n8.1-latest-win64-lgpl-shared-8.1/bin',
    [string]$ArchiveSha256 = '7f94eabdb39b346b705bd10a1f72c4327a7c7c026cbd5c20a2b0f019a30b5f59',
    [string]$BudgetPhase = 'task008-hevc',
    [switch]$Quick
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1') 3>$null
. (Join-Path $PSScriptRoot 'harness-profiles.ps1')
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-ps-scripts.ps1') -Path $PSCommandPath | Out-Host
if ($LASTEXITCODE -ne 0) { Write-Error 'static script check failed'; exit 2 }
$OutDir = Join-Path $OutDir $RunId
$H3Sec = if ($Quick) { 5 } else { 20 }; $H4n = if ($Quick) { 2 } else { 5 }; $H5n = if ($Quick) { 3 } else { 20 }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$ledger = Join-Path (Split-Path -Parent $OutDir) "budget-ledger-$RunId.csv"
if (-not (Test-Path -LiteralPath $ledger)) { 'timestamp,phase,item,seconds' | Set-Content -LiteralPath $ledger -Encoding utf8 }
$inv = [System.Globalization.CultureInfo]::InvariantCulture
$ffmpeg = (Resolve-Path (Join-Path $FfmpegDir 'ffmpeg.exe')).Path; $ffprobe = (Resolve-Path (Join-Path $FfmpegDir 'ffprobe.exe')).Path
$harness = Join-Path $repo 'target\release\mf-harness.exe'; $play = Join-Path $repo 'target\release\mf-play.exe'
$results = [System.Collections.Generic.List[object]]::new()
$scriptHash = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash
$script:ProcessIds = [System.Collections.Generic.HashSet[int]]::new()
function Register-MfPid([int]$processId) { [void]$script:ProcessIds.Add($processId) }
function Stop-MfOwn { foreach ($id in @($script:ProcessIds)) { $pr = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($pr -and $pr.ProcessName -match '^(ffmpeg|ffprobe|mf-.*)$') { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue } }; $script:ProcessIds.Clear() }
function Add-MfResult([string]$id, [string]$name, [string]$actual, [string]$status, $extra = $null) {
    $results.Add([pscustomobject]@{ id = $id; name = $name; date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); actual = $actual; status = $status; script_sha256 = $scriptHash; extra = $extra })
    Write-Host ('[{0}] {1,-7} {2}' -f $id, $status, $actual)
}
function Add-MfLedger([string]$item, [double]$seconds) { ('{0},{1},{2},{3}' -f (Get-Date).ToString('s', $inv), $BudgetPhase, $item, $seconds.ToString('0.0', $inv)) | Add-Content -LiteralPath $ledger }
function Invoke-MfTool([string]$exe, [string[]]$toolArgs, [int]$timeoutS = 120) {
    $o = Join-Path $OutDir ('tool-' + [guid]::NewGuid().ToString('N').Substring(0, 8)); $t0 = Get-Date
    $pr = Start-Process -FilePath $exe -ArgumentList $toolArgs -RedirectStandardOutput "$o.out" -RedirectStandardError "$o.err" -PassThru -WindowStyle Hidden
    Register-MfPid $pr.Id
    if (-not $pr.WaitForExit($timeoutS * 1000)) { try { $pr.Kill() } catch {}; return @{ Code = -999; Out = ''; Err = 'TIMEOUT'; Seconds = $timeoutS; OutFile = "$o.out" } }
    @{ Code = $pr.ExitCode; Out = (Get-Content -LiteralPath "$o.out" -Raw -ErrorAction SilentlyContinue); Err = (Get-Content -LiteralPath "$o.err" -Raw -ErrorAction SilentlyContinue); Seconds = ((Get-Date) - $t0).TotalSeconds; OutFile = "$o.out" }
}
function Get-MfEngines([string]$gpuCsv, [string]$luid) {
    if (-not (Test-Path -LiteralPath $gpuCsv)) { return @() }
    $rows = @(Import-Csv -LiteralPath $gpuCsv | Where-Object { $_.kind -eq 'engine_util_pct' -and $_.luid -ieq $luid })
    @($rows | Group-Object name | ForEach-Object { [pscustomobject]@{ engine = $_.Name; mean_pct = [math]::Round(($_.Group | ForEach-Object { [double]$_.value } | Measure-Object -Average).Average, 3) } })
}
function Invoke-MfMonitoredDecode([string]$label, [string[]]$ffArgs, [double]$monitorSeconds) {
    $errFile = Join-Path $OutDir "$label.err"
    $pr = Start-Process -FilePath $ffmpeg -ArgumentList $ffArgs -RedirectStandardOutput (Join-Path $OutDir "$label.out") -RedirectStandardError $errFile -PassThru -WindowStyle Hidden
    Register-MfPid $pr.Id
    Start-Sleep -Milliseconds 400
    $hdir = Join-Path $OutDir "harness-$label"; New-Item -ItemType Directory -Force -Path $hdir | Out-Null
    $monArgs = @('monitor', '--pid', $pr.Id, '--label', $label, '--duration-s', $monitorSeconds, '--warmup-s', 2, '--out', $hdir) + @(Get-MfHarnessProfileArgs 'Gpu')
    $hp = Start-Process -FilePath $harness -ArgumentList $monArgs -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $OutDir "$label.harness.log")
    Register-MfPid $hp.Id
    $ok = $pr.WaitForExit(120000); if (-not $ok) { try { $pr.Kill() } catch {} }
    [void]$hp.WaitForExit(60000)
    $rd = Get-ChildItem -LiteralPath $hdir -Directory -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
    $sum = if ($rd) { Get-Content -LiteralPath (Join-Path $rd.FullName 'summary.json') -Raw | ConvertFrom-Json } else { $null }
    $errText = Get-Content -LiteralPath $errFile -Raw -ErrorAction SilentlyContinue
    $frames = 0; if ($errText -match 'frame=\s*(\d+)') { $frames = [int](([regex]::Matches($errText, 'frame=\s*(\d+)') | Select-Object -Last 1).Groups[1].Value) }
    @{ Code = $(if ($ok) { $pr.ExitCode } else { -999 }); Err = $errText; Frames = $frames; Dir = $(if ($rd) { $rd.FullName } else { $null }); Summary = $sum }
}
try {
    $hashes = Get-ChildItem -LiteralPath $FfmpegDir -File | ForEach-Object { [pscustomobject]@{ file = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash } }
    $archive = Get-ChildItem -LiteralPath (Join-Path $repo 'tools/ffmpeg-lgpl/dl') -Filter *.zip | Select-Object -First 1
    $archiveOk = $archive -and ((Get-FileHash -LiteralPath $archive.FullName -Algorithm SHA256).Hash -ieq $ArchiveSha256)
    $mediaHash = @($MediaMp4, $MediaMkv | ForEach-Object { [pscustomobject]@{ path = $_; sha256 = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash } })
    $adapters = (& $play inventory 2>$null | ConvertFrom-Json).adapters | Where-Object { -not $_.software_adapter }
    $nv = $adapters | Where-Object { $_.name -match 'NVIDIA' } | Select-Object -First 1
    $amd = $adapters | Where-Object { $_.name -match 'AMD' } | Select-Object -First 1

    # H01
    $t0 = Get-Date
    $lic = Invoke-MfTool $ffmpeg @('-hide_banner', '-L'); $ver = Invoke-MfTool $ffmpeg @('-hide_banner', '-version'); $hw = Invoke-MfTool $ffmpeg @('-hide_banner', '-hwaccels'); $dec = Invoke-MfTool $ffmpeg @('-hide_banner', '-decoders')
    $conf = ($ver.Out -split "`n" | Where-Object { $_ -match '^configuration:' }) -join ' '
    $lgpl = ($lic.Out -match 'GNU Lesser General Public License') -and ($conf -match '--enable-version3') -and ($conf -notmatch '--enable-gpl(?!\w)') -and ($conf -notmatch '--enable-nonfree') -and ($conf -notmatch '--enable-libx26[45](?!\w)')
    $hasD3d = $hw.Out -match 'd3d11va'; $hasHevc = $dec.Out -match '\bhevc\b'
    Add-MfResult 'H01' 'build, license, capabilities' ("archive_sha256_ok=$archiveOk lgpl_v3_no_gpl_no_nonfree=$lgpl d3d11va=$hasD3d hevc_decoder=$hasHevc") $(if ($archiveOk -and $lgpl -and $hasD3d -and $hasHevc) { 'PASS' } else { 'FAIL' }) @{ version_line = ($ver.Out -split "`n")[0]; configuration = $conf; hwaccels = ($hw.Out -split "`r?`n" | Where-Object { $_ }); files = $hashes; archive = $archive.Name; media = $mediaHash }
    Add-MfLedger 'H01' ((Get-Date) - $t0).TotalSeconds

    # H02
    $t0 = Get-Date; $rows = @(); $okAll = $true
    foreach ($f in $MediaMp4, $MediaMkv) {
        $p = Invoke-MfTool $ffprobe @('-v', 'error', '-show_entries', 'stream=index,codec_name,profile,width,height,avg_frame_rate,start_time:format=duration', '-of', 'json', $f)
        $j = $p.Out | ConvertFrom-Json; $v = $j.streams | Where-Object { $_.codec_name -eq 'hevc' } | Select-Object -First 1; $au = @($j.streams | Where-Object { $_.codec_name -eq 'aac' })
        $ok = $v -and $v.profile -eq 'Main' -and $v.width -eq 1920 -and $v.height -eq 1080 -and $v.avg_frame_rate -eq '60/1' -and $au.Count -eq 2 -and [math]::Abs([double]$j.format.duration - 60) -le 0.5
        if (-not $ok) { $okAll = $false }
        $rows += [pscustomobject]@{ file = [IO.Path]::GetFileName($f); ok = [bool]$ok; video = $v; audio_streams = $au.Count }
    }
    Add-MfResult 'H02' 'open MP4 and MKV' (($rows | ForEach-Object { "$($_.file): $($_.ok)" }) -join ' | ') $(if ($okAll) { 'PASS' } else { 'FAIL' }) $rows
    Add-MfLedger 'H02' ((Get-Date) - $t0).TotalSeconds

    # H03
    $t0 = Get-Date; $h3 = @()
    foreach ($case in @(@{ n = 'nv'; a = $nv; hw = $true }, @{ n = 'amd'; a = $amd; hw = $true }, @{ n = 'sw'; a = $nv; hw = $false })) {
        if (-not $case.a) { $h3 += [pscustomobject]@{ case = $case.n; skipped = 'adapter not present' }; continue }
        $ffa = @('-hide_banner', '-benchmark', '-stats', '-re', '-t', [string]$H3Sec)
        if ($case.hw) { $ffa += @('-hwaccel', 'd3d11va', '-hwaccel_device', [string]$case.a.enumeration_index_not_identity, '-hwaccel_output_format', 'd3d11') } else { $ffa += @('-hwaccel', 'none') }
        $ffa += @('-i', (Resolve-Path $MediaMp4).Path, '-map', '0:v:0', '-f', 'null', '-')
        $r = Invoke-MfMonitoredDecode "h03-$($case.n)" $ffa ($H3Sec + 4)
        $eng = if ($r.Dir) { @(Get-MfEngines (Join-Path $r.Dir 'gpu.csv') $case.a.luid) } else { @() }
        $v4 = @($eng | Where-Object { $_.engine -match 'Decode|Codec|VCN' -and $_.mean_pct -ge 1.0 }).Count -gt 0
        $cpu = if ($r.Summary) { [double]$r.Summary.metrics.cpu_pct_total.mean } else { [double]::NaN }
        $bad = $r.Err -match 'Failed setup|hwaccel initialisation returned error|falling back|No device'
        $h3 += [pscustomobject]@{ case = $case.n; hw = $case.hw; adapter = $case.a.name; exit = $r.Code; frames = $r.Frames; v4_confirmed = $v4; engines = $eng; cpu_pct_machine_mean = $cpu; hwaccel_failure_text = [bool]$bad }
    }
    $judged = @($h3 | Where-Object { $_.hw -eq $true -and -not $_.skipped })
    $okH3 = ($judged.Count -ge 1) -and (@($judged | Where-Object { $_.exit -ne 0 -or $_.frames -lt (0.99 * 60 * $H3Sec) -or -not $_.v4_confirmed -or $_.cpu_pct_machine_mean -gt 5 -or $_.hwaccel_failure_text }).Count -eq 0)
    Add-MfResult 'H03' 'HEVC 1080p60 decode 20 s, d3d11va' (($h3 | ForEach-Object { "$($_.case): exit=$($_.exit) frames=$($_.frames) V4=$($_.v4_confirmed) cpu=$([math]::Round($_.cpu_pct_machine_mean, 3))%" }) -join ' | ') $(if ($okH3) { 'PASS' } else { 'FAIL' }) $h3
    Add-MfLedger 'H03' ((Get-Date) - $t0).TotalSeconds

    # H04
    $t0 = Get-Date; $lat = @{}
    foreach ($mode in 'hw', 'sw') {
        $ms = @(1..$H4n | ForEach-Object {
                $a = @('-hide_banner', '-loglevel', 'error')
                if ($mode -eq 'hw') { $a += @('-hwaccel', 'd3d11va', '-hwaccel_device', [string]$nv.enumeration_index_not_identity) }
                $a += @('-i', (Resolve-Path $MediaMp4).Path, '-map', '0:v:0', '-frames:v', '1', '-f', 'null', '-')
                [math]::Round((Invoke-MfTool $ffmpeg $a 60).Seconds * 1000, 0)
            })
        $lat[$mode] = $ms
    }
    $med = { param($v) $s = @($v | Sort-Object); $s[[int][math]::Floor($s.Count / 2)] }
    Add-MfResult 'H04' 'first frame (process start to exit)' ("hw ms: $($lat['hw'] -join ',') median $(& $med $lat['hw']) | sw ms: $($lat['sw'] -join ',') median $(& $med $lat['sw'])") $(if ((& $med $lat['hw']) -le 3000) { 'PASS' } else { 'FAIL' }) $lat
    Add-MfLedger 'H04' ((Get-Date) - $t0).TotalSeconds

    # H05
    $t0 = Get-Date; $h5 = @(); $rng = [Random]::new(20261201)
    foreach ($f in $MediaMp4, $MediaMkv) {
        $fp = (Resolve-Path $f).Path
        $first = [double](((Invoke-MfTool $ffprobe @('-v', 'error', '-select_streams', 'v:0', '-show_entries', 'stream=start_time', '-of', 'csv=p=0', $fp)).Out).Trim())
        $wrong = 0; $detail = @()
        for ($i = 0; $i -lt $H5n; $i++) {
            $k = $rng.Next(120, 3300); $t = $first + ($k + 0.25) / 60.0
            $a = @('-hide_banner', '-nostats', '-hwaccel', 'd3d11va', '-hwaccel_device', [string]$nv.enumeration_index_not_identity, '-hwaccel_output_format', 'd3d11', '-copyts', '-ss', $t.ToString('0.######', $inv), '-i', $fp, '-map', '0:v:0',
                '-vf', 'hwdownload,format=nv12,showinfo,crop=256:16:0:0,format=gray', '-frames:v', '1', '-f', 'rawvideo', '-')
            $r = Invoke-MfTool $ffmpeg $a 60
            $bytes = if (Test-Path -LiteralPath $r.OutFile) { [IO.File]::ReadAllBytes($r.OutFile) } else { @() }
            $pts = if ($r.Err -match 'pts_time:([0-9.]+)') { [double]$Matches[1] } else { [double]::NaN }
            $id = -1
            if ($bytes.Length -ge 4096) { $id = 0; for ($b = 0; $b -lt 16; $b++) { if ($bytes[8 * 256 + $b * 16 + 8] -gt 125) { $id += (1 -shl $b) } } }
            $expect = [math]::Round(($pts - $first) * 60)
            $okSeek = ($id -eq $expect) -and ($pts -ge $t - 0.0005) -and ($pts -le $t + 1 / 60.0 + 0.001)
            if (-not $okSeek) { $wrong++ }
            if (-not $okSeek -or $i -lt 2) { $detail += [pscustomobject]@{ target_s = $t; target_frame = $k; pts = $pts; id = $id; expected_id = $expect; ok = $okSeek } }
        }
        $h5 += [pscustomobject]@{ file = [IO.Path]::GetFileName($f); first_pts = $first; wrong = $wrong; detail = $detail }
    }
    Add-MfResult 'H05' 'accurate seek 20 x2' (($h5 | ForEach-Object { "$($_.file): wrong=$($_.wrong)/$H5n first_pts=$($_.first_pts)" }) -join ' | ') $(if (@($h5 | Where-Object { $_.wrong -ne 0 }).Count -eq 0) { 'PASS' } else { 'FAIL' }) $h5
    Add-MfLedger 'H05' ((Get-Date) - $t0).TotalSeconds

    # H06
    $t0 = Get-Date; $h6 = @()
    foreach ($f in $MediaMp4, $MediaMkv) {
        $r = Invoke-MfTool $ffprobe @('-v', 'error', '-select_streams', 'v:0', '-show_entries', 'packet=pts_time', '-of', 'csv=p=0', (Resolve-Path $f).Path) 180
        $pts = @(($r.Out -split "`r?`n") | Where-Object { $_ } | ForEach-Object { [double]::Parse($_, $inv) } | Sort-Object)
        $d = @(for ($i = 1; $i -lt $pts.Count; $i++) { $pts[$i] - $pts[$i - 1] })
        $dmin = ($d | Measure-Object -Minimum).Minimum; $dmax = ($d | Measure-Object -Maximum).Maximum
        $h6 += [pscustomobject]@{ file = [IO.Path]::GetFileName($f); packets = $pts.Count; first_pts = $pts[0]; delta_min_ms = [math]::Round($dmin * 1000, 3); delta_max_ms = [math]::Round($dmax * 1000, 3); cfr = ($pts.Count -eq 3600 -and ($dmax - $dmin) -le 0.002) }
    }
    Add-MfResult 'H06' 'time line / CFR' (($h6 | ForEach-Object { "$($_.file): n=$($_.packets) first=$($_.first_pts) delta[$($_.delta_min_ms),$($_.delta_max_ms)] ms cfr=$($_.cfr)" }) -join ' | ') $(if (@($h6 | Where-Object { -not $_.cfr }).Count -eq 0) { 'PASS' } else { 'FAIL' }) $h6
    Add-MfLedger 'H06' ((Get-Date) - $t0).TotalSeconds

    Add-MfResult 'H07' 'resource release (repeated open/close in one process)' 'NOT RUN: needs a library binding (a CLI process cannot show it); no consent for a binding' 'NOT RUN' $null
}
finally { Stop-MfOwn }
$resultsPath = Join-Path $OutDir "results-$RunId.json"
[pscustomobject]@{ run_id = $RunId; generated = (Get-Date -Format 'o'); results = $results } | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $resultsPath -Encoding utf8
"RESULTS: $resultsPath"
if (@($results | Where-Object { $_.status -eq 'FAIL' }).Count -gt 0) { exit 1 } else { exit 0 }
