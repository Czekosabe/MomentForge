#requires -Version 7.0
<#
.SYNOPSIS
  Task 016 / Phase 05-B scenarios (docs/phases/PHASE_05_B_EXPORT_COMPLETION.md §3, criteria written BEFORE the first run): EXP-CAP-01, EXP-FMT-01, TIME-04,
  EXP-SIZE-R, EXP-MIX-01, EXP-PRESET-01, EXP-SAFE-R, FFI-R02, EXP-RES-R. Synthetic media only. Runs the FROZEN binaries of one generation through the NORMAL path
  (never --experimental-capabilities) and verifies every output with the INDEPENDENT pinned ffprobe/ffmpeg of tools/ffmpeg-lgpl.
.DESCRIPTION
  -Group  Caps | Formats | Size | Mix | Preset | Safety | Resources.  -BinDir the frozen folder (mf-edittool.exe, mf-mediahelper.exe, mf-artifacts.txt).
  -Out the JSON result (never overwritten). Outputs of a run live in one folder created here under perf-results/task016 (removed only when this run created it).
  Statuses: PASS / FAIL / BLOCKED / NOT RUN / N/A.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Caps', 'Formats', 'Size', 'Mix', 'Preset', 'Safety', 'Resources')][string]$Group,
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Out,
    [string]$Root = ''
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
$binFull = (Resolve-Path -LiteralPath $BinDir).Path
$tool = Join-Path $binFull 'mf-edittool.exe'
if (-not (Test-Path -LiteralPath $tool)) { throw "mf-edittool.exe not found in $BinDir" }
if (-not (Test-Path -LiteralPath (Join-Path $binFull 'mf-mediahelper.exe'))) { throw 'mf-mediahelper.exe must sit next to mf-edittool.exe' }
if (-not (Test-Path -LiteralPath (Join-Path $binFull 'mf-artifacts.txt'))) { throw 'mf-artifacts.txt (artifact set manifest) must sit next to the helper' }
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$probeExe = Join-Path $ffBin 'ffprobe.exe'
$ffmpegExe = Join-Path $ffBin 'ffmpeg.exe'
$m13 = Join-Path $Root 'perf-results/task013/media'
$m16 = Join-Path $Root 'perf-results/task016/media'
$srcA = Join-Path $m16 'reg720_scene.mp4'      # 45 s 1280x720p30, 3 tones 330/550/770 Hz (770 at +800 ms), NEW data
$srcB = Join-Path $m16 'reg1080p30.mp4'        # 30 s 1920x1080p30, 2 tones 260/520 Hz, NEW data
$src5 = Join-Path $m13 'film_5tracks.mp4'      # 10 s, 5 tones 300..700 Hz
$srcVfr = Join-Path $m13 'film_vfr.mp4'
$srcHevc = Join-Path $m13 'film_hevc.mp4'
foreach ($f in $srcA, $srcB, $src5, $srcVfr, $srcHevc) { if (-not (Test-Path -LiteralPath $f)) { throw "missing synthetic input: $f" } }
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace
if ($free -lt 25GB) { throw 'less than 25 GiB free: not measuring' }
$work = Join-Path $Root ("perf-results/task016/out-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
$hashBefore = @{}
foreach ($f in $srcA, $srcB, $src5, $srcVfr, $srcHevc) { $hashBefore[$f] = (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash }

function Invoke-MfT16 {
    # the tool wants the command first: Invoke-MfT16 export @('--input', ...)
    param([string]$Command, [string[]]$ToolArgs = @())
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $raw = (& $tool $Command '--ffmpeg-dir' $ffBin @ToolArgs 2>&1 | Out-String).Trim()
    $code = $LASTEXITCODE
    $sw.Stop()
    $json = $null
    try { $json = $raw | ConvertFrom-Json -ErrorAction Stop } catch { $json = $null }
    [pscustomobject]@{ code = $code; json = $json; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); raw = $raw }
}
function Get-MfT16StreamEnd([string]$File, [string]$Sel) {
    # end of a stream = the largest packet start + its duration (works for MP4 and for Matroska, which has no stream duration)
    $best = 0.0
    foreach ($l in (& $probeExe -v error -select_streams $Sel -show_entries packet=pts_time,duration_time -of csv=p=0 $File)) {
        $c = $l.Split(',')
        if ($c.Count -ge 1 -and $c[0] -ne 'N/A') {
            $dur = if ($c.Count -ge 2 -and $c[1] -ne 'N/A') { [double]$c[1] } else { 0.0 }
            $e = ([double]$c[0]) + $dur
            if ($e -gt $best) { $best = $e }
        }
    }
    [math]::Round($best, 4)
}
function Get-MfT16Probe([string]$File) {
    # frame counts and timing from the file itself, independent of the editor
    $j = & $probeExe -v error -count_frames -show_streams -show_format -of json $File | ConvertFrom-Json
    $v = $j.streams | Where-Object codec_type -eq 'video' | Select-Object -First 1
    $a = @($j.streams | Where-Object codec_type -eq 'audio')
    $pts = @(& $probeExe -v error -select_streams v:0 -show_entries packet=pts_time -of csv=p=0 $File | ForEach-Object { [double]$_ } | Sort-Object)
    $gaps = [System.Collections.Generic.List[double]]::new()
    for ($i = 1; $i -lt $pts.Count; $i++) { $gaps.Add($pts[$i] - $pts[$i - 1]) }
    $g = @($gaps | Sort-Object)
    $step = if ($g.Count) { $g[[int][math]::Floor($g.Count / 2)] } else { 0 }
    $span = if ($pts.Count) { $pts[-1] - $pts[0] + $step } else { 0 }
    $dec = (& $ffmpegExe -hide_banner -nostdin -v error -i $File -f null - 2>&1 | Out-String).Trim()
    [pscustomobject]@{ container = $j.format.format_name; codec = $v.codec_name; tag = $v.codec_tag_string; width = [int]$v.width; height = [int]$v.height; fps = $v.r_frame_rate
        frames = [int]$v.nb_read_frames; vduration = [double]$v.duration; fduration = [double]$j.format.duration; vspan = [math]::Round($span, 4)
        audio = $a.Count; audio_durations = @(if ($a.Count) { 0..($a.Count - 1) | ForEach-Object { Get-MfT16StreamEnd $File "a:$_" } }); bytes = (Get-Item -LiteralPath $File).Length; decode_clean = ($dec -eq '') }
}
function Get-MfT16ToneDb([string]$File, [int]$Stream, [int]$Hz, [double]$Seconds = 0, [int]$Width = 60) {
    # RMS level (dB) of one audio stream in a narrow band around $Hz, measured by the independent ffmpeg (band-pass + astats)
    $t = if ($Seconds -gt 0) { @('-t', "$Seconds") } else { @() }
    $txt = & $ffmpegExe -hide_banner -nostdin -i $File @t -map "0:a:$Stream" -af "bandpass=f=${Hz}:width_type=h:w=${Width},astats=metadata=0" -f null - 2>&1 | Out-String
    $m = [regex]::Matches($txt, 'RMS level dB:\s*(-?[\d\.]+|-inf)') | Select-Object -Last 1
    if (-not $m) { return -200.0 }
    if ($m.Groups[1].Value -eq '-inf') { return -200.0 }
    [double]$m.Groups[1].Value
}
function Get-MfT16PeakDb([string]$File, [int]$Stream) {
    $txt = & $ffmpegExe -hide_banner -nostdin -i $File -map "0:a:$Stream" -af 'astats=metadata=0' -f null - 2>&1 | Out-String
    $m = [regex]::Matches($txt, 'Peak level dB:\s*(-?[\d\.]+|-inf)') | Select-Object -Last 1
    if (-not $m -or $m.Groups[1].Value -eq '-inf') { return -200.0 }
    [double]$m.Groups[1].Value
}
function Add-MfT16Result([string]$Id, [string]$Status, [string]$Detail, $Data = $null) {
    $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail; data = $Data })
    Write-Host ("[{0}] {1} {2}" -f $Id, $Status, $Detail)
}
function New-MfT16Dir([string]$Name) { $d = Join-Path $work $Name; New-Item -ItemType Directory -Path $d | Out-Null; $d }
function Get-MfT16TrackIds([string]$File) {
    $r = Invoke-MfT16 'scan' @('--input', $File)
    @($r.json.streams | Where-Object kind -eq 'audio' | ForEach-Object { "track:$($_.id)" })
}
function Measure-MfT16Export {
    # runs an export and samples the GPU Video Encode engine of the tool's child processes; returns the result and the GPU evidence
    param([string[]]$ToolArgs)
    $argList = @('export', '--ffmpeg-dir', $ffBin) + $ToolArgs
    $q = $argList | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }
    $of = Join-Path $work ("so-" + [guid]::NewGuid().ToString('N').Substring(0, 6) + '.txt')
    $ef = $of + '.err'
    $p = Start-Process -FilePath $tool -ArgumentList $q -PassThru -WindowStyle Hidden -RedirectStandardOutput $of -RedirectStandardError $ef
    $gpu = @()
    while (-not $p.HasExited) {
        foreach ($c in @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" -ErrorAction SilentlyContinue)) {
            try {
                $s = Get-Counter -Counter "\GPU Engine(pid_$($c.ProcessId)*engtype_VideoEncode)\Utilization Percentage" -ErrorAction Stop
                $gpu += ($s.CounterSamples | Measure-Object CookedValue -Sum).Sum
            } catch { $gpu += $null }
        }
        Start-Sleep -Milliseconds 200
    }
    $p.WaitForExit()
    $json = $null
    try { $json = (Get-Content -LiteralPath $of -Raw) | ConvertFrom-Json } catch { $json = $null }
    [pscustomobject]@{ code = $p.ExitCode; json = $json; gpu_samples = $gpu.Count; gpu_nonzero = @($gpu | Where-Object { $_ -gt 0 }).Count }
}

try {
    if ($Group -eq 'Caps') {
        $r = Invoke-MfT16 'caps'
        $j = $r.json
        $verifiedPairs = @($j.container_pairs | Where-Object { $_.verdict.state -eq 'verified' } | ForEach-Object { "$($_.container)/$($_.video)/$($_.audio)" } | Sort-Object)
        $want = @('MKV (Matroska)/H.264/Aac', 'MKV (Matroska)/HEVC (H.265)/Aac', 'MP4/H.264/Aac', 'MP4/HEVC (H.265)/Aac') | Sort-Object
        $texts = ($r.raw -replace '\s', ' ')
        $c1 = $j.ffmpeg_version -like 'n8.1.3*'
        $c2 = (@($j.encoders_working) -contains 'h264_nvenc') -and (@($j.encoders_working) -contains 'hevc_nvenc')
        $c3 = (($verifiedPairs -join '|') -eq ($want -join '|'))
        $c4 = ($texts -notmatch 'no AV1 encoder|no Opus encoder|has no such encoder|no encoder')
        $nonVer = @($j.container_pairs | Where-Object { $_.container -eq 'WebM' -and $_.video -eq 'H.264' -and $_.verdict.state -eq 'unsupported' }).Count -ge 1
        Add-MfT16Result 'EXP-CAP-01' (($r.code -eq 0 -and $c1 -and $c2 -and $c3 -and $c4 -and $nonVer) ? 'PASS' : 'FAIL') "ffmpeg=$($j.ffmpeg_version) working=[$(@($j.encoders_working) -join ',')] verified pairs=[$($verifiedPairs -join '; ')] no 'no encoder' claims=$c4 WebM+H.264 unsupported=$nonVer probe=$($j.probe_seconds)s" $j
    }
    if ($Group -eq 'Formats') {
        $d = New-MfT16Dir 'fmt'
        $rows = @(); $allOk = $true
        foreach ($cont in 'mp4', 'mkv') {
            foreach ($codec in 'h264', 'hevc') {
                foreach ($variant in 'quality', 'limit') {
                    $name = "$cont-$codec-$variant.$cont"
                    $extra = if ($variant -eq 'limit') { @('--mode', 'size', '--limit', '8 MB') } else { @() }
                    $r = Invoke-MfT16 'export' (@('--input', $srcA, '--range', '0-10000', '--container', $cont, '--codec', $codec, '--out-dir', $d, '--name', $name) + $extra)
                    $p = if ($r.json.ok) { Get-MfT16Probe (Join-Path $d $name) } else { $null }
                    $okFmt = $p -and ($cont -eq 'mp4' ? ($p.container -like '*mp4*') : ($p.container -like '*matroska*')) -and ($codec -eq 'h264' ? $p.codec -eq 'h264' : $p.codec -eq 'hevc')
                    $okTag = (-not ($cont -eq 'mp4' -and $codec -eq 'hevc')) -or ($p -and $p.tag -eq 'hvc1')
                    $spanTol = if ($cont -eq 'mkv') { 0.002 } else { 0.001 }
                    $okAv = $p -and $p.frames -eq 300 -and [math]::Abs($p.vspan - 10) -le $spanTol -and $p.audio -eq 3 -and $p.decode_clean -and (@($p.audio_durations | Where-Object { [math]::Abs($_ - 10) -gt 0.04 }).Count -eq 0)
                    $okSize = ($variant -ne 'limit') -or ($p -and $p.bytes -le 8000000)
                    $ok = $r.code -eq 0 -and $r.json.ok -and $okFmt -and $okTag -and $okAv -and $okSize
                    if (-not $ok) { $allOk = $false }
                    $rows += "$name ok=$ok frames=$($p.frames) span=$($p.vspan) audio=$($p.audio) bytes=$($p.bytes) tag=$($p.tag) in $($r.seconds)s"
                }
            }
        }
        Add-MfT16Result 'EXP-FMT-01.matrix' ($allOk ? 'PASS' : 'FAIL') ($rows -join ' | ') $null
        # hardware evidence per encoder: the GPU Video Encode engine counter of the helper process, >= 3 nonzero samples
        foreach ($codec in 'h264', 'hevc') {
            $name = "hw-$codec.mp4"
            $m = Measure-MfT16Export @('--input', $srcA, '--whole', '--codec', $codec, '--out-dir', $d, '--name', $name)
            $ok = $m.code -eq 0 -and $m.json.ok -and $m.gpu_nonzero -ge 3
            Add-MfT16Result "EXP-FMT-01.hw-$codec" ($ok ? 'PASS' : 'FAIL') "GPU Video Encode: samples=$($m.gpu_samples) nonzero=$($m.gpu_nonzero) (need >= 3); ok=$($m.json.ok)" $m
        }
        # sources that must be refused (no silent conversion)
        $d2 = New-MfT16Dir 'fmt-refuse'
        $r = Invoke-MfT16 'export' @('--input', $srcHevc, '--range', '0-3000', '--out-dir', $d2, '--name', 'h.mp4')
        $left = @(Get-ChildItem -LiteralPath $d2 -Force)
        Add-MfT16Result 'EXP-FMT-01.hevc-source' (($r.code -ne 0 -and $left.Count -eq 0) ? 'PASS' : 'FAIL') "HEVC source refused (not converted silently): exit=$($r.code) files left=$($left.Count); not verified for export, documented" $null
        # TIME-04: container duration vs presentation span; CFR single/multi-range/separate; VFR reported; exact-save path
        $d3 = New-MfT16Dir 'time04'
        $rows = @(); $ok = $true
        $cases = @(
            @{ n = 'one'; a = @('--range', '1000-7000'); frames = 180; dur = 6 },
            @{ n = 'three'; a = @('--range', '1000-3000', '--range', '10000-12000', '--range', '20000-22000'); frames = 180; dur = 6 },
            @{ n = 'five'; a = @('--range', '0-1000', '--range', '5000-6000', '--range', '10000-11000', '--range', '20000-21000', '--range', '30000-31000'); frames = 150; dur = 5 })
        foreach ($c in $cases) {
            foreach ($codec in 'h264', 'hevc') {
                $r = Invoke-MfT16 'export' (@('--input', $srcA) + $c.a + @('--codec', $codec, '--out-dir', $d3, '--name', "$($c.n)-$codec.mp4"))
                $p = Get-MfT16Probe (Join-Path $d3 "$($c.n)-$codec.mp4")
                $good = $r.json.ok -and $p.frames -eq $c.frames -and [math]::Abs($p.vduration - $c.dur) -le 0.001 -and [math]::Abs($p.vspan - $c.dur) -le 0.001
                if (-not $good) { $ok = $false }
                $rows += "$($c.n)/$codec frames=$($p.frames) stream_dur=$($p.vduration) span=$($p.vspan)"
            }
        }
        $r = Invoke-MfT16 'exact-save' @('--input', $srcA, '--range', '1000-3000', '--range', '10000-12000', '--range', '20000-22000', '--out-dir', $d3, '--name', 'exact3.mp4')
        $p = Get-MfT16Probe (Join-Path $d3 'exact3.mp4')
        $good = $r.json.ok -and $p.frames -eq 180 -and [math]::Abs($p.vduration - 6) -le 0.001
        if (-not $good) { $ok = $false }
        $rows += "exact-save/three frames=$($p.frames) stream_dur=$($p.vduration)"
        $r = Invoke-MfT16 'export' @('--input', $srcA, '--range', '1000-3000', '--range', '10000-12000', '--range', '20000-22000', '--separate', '--out-dir', $d3, '--name', 's1.mp4', '--name', 's2.mp4', '--name', 's3.mp4')
        $sep = @('s1', 's2', 's3') | ForEach-Object { Get-MfT16Probe (Join-Path $d3 "$_.mp4") }
        $good = $r.json.ok -and (@($sep | Where-Object { $_.frames -ne 60 -or [math]::Abs($_.vduration - 2) -gt 0.001 }).Count -eq 0)
        if (-not $good) { $ok = $false }
        $rows += "separate frames=$(($sep | ForEach-Object { $_.frames }) -join '/') dur=$(($sep | ForEach-Object { $_.vduration }) -join '/')"
        # independent decoder: first/last decoded picture times and the largest gap of the three-range file (no lost frame, no hole)
        $shw = & $ffmpegExe -hide_banner -nostdin -i (Join-Path $d3 'three-h264.mp4') -map 0:v:0 -vf showinfo -f null - 2>&1 | Out-String
        $times = @([regex]::Matches($shw, 'pts_time:([\d\.]+)') | ForEach-Object { [double]$_.Groups[1].Value })
        $maxGap = 0.0; for ($i = 1; $i -lt $times.Count; $i++) { $maxGap = [math]::Max($maxGap, $times[$i] - $times[$i - 1]) }
        $okDec = ($times.Count -eq 180) -and ($maxGap -lt 0.0340)
        if (-not $okDec) { $ok = $false }
        $rows += "independent decoder: pictures=$($times.Count) max gap=$([math]::Round($maxGap, 5)) s"
        # VFR source: reported, frame count compared with the source's own frames in the ranges
        $r = Invoke-MfT16 'export' @('--input', $srcVfr, '--range', '1000-3000', '--range', '5000-7000', '--out-dir', $d3, '--name', 'vfr.mp4')
        $p = Get-MfT16Probe (Join-Path $d3 'vfr.mp4')
        $srcFrames = [int]((& $probeExe -v error -select_streams v:0 -read_intervals '1%3,5%7' -show_entries packet=pts_time -of csv=p=0 $srcVfr | Measure-Object).Count)
        $rows += "VFR: out frames=$($p.frames) source packets in the ranges (approx, read_intervals)=$srcFrames stream_dur=$($p.vduration) span=$($p.vspan) (VFR: end is last picture + estimated duration)"
        Add-MfT16Result 'TIME-04' ($ok ? 'PASS' : 'FAIL') ($rows -join ' | ') $null
    }
    if ($Group -eq 'Size') {
        $d = New-MfT16Dir 'size'
        $rows = @(); $hardOk = $true; $reachableOk = $true
        foreach ($srcInfo in @(@{ n = 'B1080'; f = $srcB; r = '0-30000' }, @{ n = 'A720'; f = $srcA; r = '0-30000' })) {
            foreach ($codec in 'h264', 'hevc') {
                foreach ($mb in 5, 10, 25) {
                    $name = "$($srcInfo.n)-$codec-$mb.mp4"
                    $r = Invoke-MfT16 'export' @('--input', $srcInfo.f, '--range', $srcInfo.r, '--codec', $codec, '--mode', 'size', '--limit', "$mb MB", '--out-dir', $d, '--name', $name)
                    $path = Join-Path $d $name
                    $exists = Test-Path -LiteralPath $path
                    $bytes = if ($exists) { (Get-Item -LiteralPath $path).Length } else { -1 }
                    $attempts = @($r.json.attempts).Count
                    if ($exists -and $bytes -gt $mb * 1000000) { $hardOk = $false }
                    if ($exists -and -not $r.json.ok) { $hardOk = $false }   # a file must never remain after a refusal
                    if ($attempts -gt 3) { $hardOk = $false }
                    if ($mb -ge 10 -and -not ($r.json.ok -and $exists)) { $reachableOk = $false }
                    $rows += "$($srcInfo.n)/$codec/${mb}MB ok=$($r.json.ok) bytes=$bytes attempts=$attempts" + $(if (-not $r.json.ok) { " (refused: $([string]$r.json.gave_up.text))" } else { '' })
                }
            }
        }
        Add-MfT16Result 'EXP-SIZE-R.limits' (($hardOk -and $reachableOk) ? 'PASS' : 'FAIL') ("hard limit never exceeded=$hardOk; reachable (>=10 MB) all succeeded=$reachableOk | " + ($rows -join ' | ')) $null
        # unreachable limit: no file, no leftovers, readable suggestions
        $d2 = New-MfT16Dir 'size-unreach'
        $r = Invoke-MfT16 'export' @('--input', $srcB, '--range', '0-30000', '--mode', 'size', '--limit', '0.3 MB', '--out-dir', $d2, '--name', 'u.mp4')
        $left = @(Get-ChildItem -LiteralPath $d2 -Force)
        $txt = $r.raw
        $okMsg = ($txt -match 'limit') -and ($txt -match 'rozdzielczo' -or $txt -match 'zmniejsz|obni')
        Add-MfT16Result 'EXP-SIZE-R.unreachable' ((($r.code -ne 0) -and $left.Count -eq 0 -and $okMsg) ? 'PASS' : 'FAIL') "0.3 MB for 30 s 1080p: exit=$($r.code) files left=$($left.Count) readable suggestion=$okMsg seconds=$($r.seconds) :: $($txt.Substring(0, [math]::Min(420, $txt.Length)))" $null
        # separate files: the limit applies to EACH file
        $d3 = New-MfT16Dir 'size-sep'
        $r = Invoke-MfT16 'export' @('--input', $srcA, '--range', '0-8000', '--range', '10000-18000', '--separate', '--mode', 'size', '--limit', '3 MB', '--out-dir', $d3, '--name', 'a.mp4', '--name', 'b.mp4')
        $sizes = @(Get-ChildItem -LiteralPath $d3 -File | ForEach-Object { $_.Length })
        Add-MfT16Result 'EXP-SIZE-R.separate' (($r.json.ok -and $sizes.Count -eq 2 -and (@($sizes | Where-Object { $_ -gt 3000000 }).Count -eq 0)) ? 'PASS' : 'FAIL') "separate files, 3 MB limit EACH: sizes=$($sizes -join '/') ok=$($r.json.ok)" $null
    }
    if ($Group -eq 'Mix') {
        $d = New-MfT16Dir 'mix'
        $ids = Get-MfT16TrackIds $srcA
        # separate (default)
        $r = Invoke-MfT16 'export' @('--input', $srcA, '--range', '0-10000', '--audio-mode', 'separate', '--out-dir', $d, '--name', 'sep.mp4')
        $f = Join-Path $d 'sep.mp4'
        $tones = 330, 550, 770
        $okSep = $r.json.ok -and ((Get-MfT16Probe $f).audio -eq 3)
        $margins = @()
        for ($k = 0; $k -lt 3; $k++) {
            $own = Get-MfT16ToneDb $f $k $tones[$k]
            $others = @(0..2 | Where-Object { $_ -ne $k } | ForEach-Object { Get-MfT16ToneDb $f $k $tones[$_] })
            $margin = $own - ($others | Measure-Object -Maximum).Maximum
            $margins += [math]::Round($margin, 1)
            if ($margin -lt 12) { $okSep = $false }
        }
        # the 800 ms offset of the third track is kept: its tone is absent in the first 0.6 s
        $early = Get-MfT16ToneDb $f 2 770 0.6
        $steady = Get-MfT16ToneDb $f 2 770
        $okOffset = ($steady - $early) -ge 20
        Add-MfT16Result 'EXP-MIX-01.separate' (($okSep -and $okOffset) ? 'PASS' : 'FAIL') "3 streams, own-tone margin dB=$($margins -join '/') (>= 12); 770 Hz track silent for the first 0.6 s: steady $([math]::Round($steady,1)) dB vs early $([math]::Round($early,1)) dB" $null
        # mix
        $r = Invoke-MfT16 'export' @('--input', $srcA, '--range', '0-10000', '--audio-mode', 'mix', '--out-dir', $d, '--name', 'mix.mp4')
        $f = Join-Path $d 'mix.mp4'
        $p = Get-MfT16Probe $f
        $lv = @($tones | ForEach-Object { Get-MfT16ToneDb $f 0 $_ })
        $foreign = Get-MfT16ToneDb $f 0 1200
        $spread = ($lv | Measure-Object -Maximum).Maximum - ($lv | Measure-Object -Minimum).Minimum
        $ok = $r.json.ok -and $p.audio -eq 1 -and $spread -le 6 -and ((($lv | Measure-Object -Minimum).Minimum - $foreign) -ge 15) -and $p.frames -eq 300
        Add-MfT16Result 'EXP-MIX-01.mix' ($ok ? 'PASS' : 'FAIL') "1 audio stream=$($p.audio); tone levels dB=$(($lv | ForEach-Object { [math]::Round($_,1) }) -join '/') spread=$([math]::Round($spread,1)) (<= 6); foreign 1200 Hz=$([math]::Round($foreign,1)) dB" $null
        # none
        $r = Invoke-MfT16 'export' @('--input', $srcA, '--range', '0-10000', '--audio-mode', 'none', '--out-dir', $d, '--name', 'none.mp4')
        $p = Get-MfT16Probe (Join-Path $d 'none.mp4')
        Add-MfT16Result 'EXP-MIX-01.none' (($r.json.ok -and $p.audio -eq 0 -and $p.frames -eq 300 -and $p.decode_clean) ? 'PASS' : 'FAIL') "audio streams=$($p.audio) frames=$($p.frames)" $null
        # one track kept (the other two excluded from the export)
        $r = Invoke-MfT16 'export' @('--input', $srcA, '--range', '0-10000', '--exclude', $ids[0], '--exclude', $ids[2], '--out-dir', $d, '--name', 'one.mp4')
        $f = Join-Path $d 'one.mp4'
        $p = Get-MfT16Probe $f
        $own = Get-MfT16ToneDb $f 0 550
        $oth = [math]::Max((Get-MfT16ToneDb $f 0 330), (Get-MfT16ToneDb $f 0 770))
        Add-MfT16Result 'EXP-MIX-01.one-track' (($r.json.ok -and $p.audio -eq 1 -and ($own - $oth) -ge 12) ? 'PASS' : 'FAIL') "1 stream; kept 550 Hz margin=$([math]::Round($own - $oth,1)) dB" $null
        # muted in the preview is NOT excluded from the export
        $r = Invoke-MfT16 'export' @('--input', $srcA, '--range', '0-5000', '--mute', $ids[1], '--out-dir', $d, '--name', 'muted.mp4')
        $p = Get-MfT16Probe (Join-Path $d 'muted.mp4')
        Add-MfT16Result 'EXP-MIX-01.preview-mute' (($r.json.ok -and $p.audio -eq 3) ? 'PASS' : 'FAIL') "preview mute of one track: exported audio streams=$($p.audio) (3 = the mute did not exclude it)" $null
        # five tracks
        $ids5 = Get-MfT16TrackIds $src5
        $t5 = 300, 400, 500, 600, 700
        $r = Invoke-MfT16 'export' @('--input', $src5, '--whole', '--audio-mode', 'mix', '--out-dir', $d, '--name', 'mix5.mp4')
        $f = Join-Path $d 'mix5.mp4'
        # tones are 100 Hz apart: a narrower band-pass (20 Hz) so that a neighbour does not leak into the measurement
        $lv = @($t5 | ForEach-Object { Get-MfT16ToneDb $f 0 $_ 0 20 })
        $foreign = Get-MfT16ToneDb $f 0 1000 0 20
        $spread = ($lv | Measure-Object -Maximum).Maximum - ($lv | Measure-Object -Minimum).Minimum
        $okMix5 = $r.json.ok -and (Get-MfT16Probe $f).audio -eq 1 -and $spread -le 8 -and ((($lv | Measure-Object -Minimum).Minimum - $foreign) -ge 15)
        $r = Invoke-MfT16 'export' @('--input', $src5, '--whole', '--out-dir', $d, '--name', 'sep5.mp4')
        $f = Join-Path $d 'sep5.mp4'
        $okSep5 = $r.json.ok -and (Get-MfT16Probe $f).audio -eq 5
        for ($k = 0; $k -lt 5 -and $okSep5; $k++) {
            $own = Get-MfT16ToneDb $f $k $t5[$k] 0 20
            $oth = (@(0..4 | Where-Object { $_ -ne $k } | ForEach-Object { Get-MfT16ToneDb $f $k $t5[$_] 0 20 }) | Measure-Object -Maximum).Maximum
            if (($own - $oth) -lt 12) { $okSep5 = $false }
        }
        Add-MfT16Result 'EXP-MIX-01.five-tracks' (($okMix5 -and $okSep5) ? 'PASS' : 'FAIL') "5 tracks: mix ok=$okMix5 (levels $(($lv | ForEach-Object { [math]::Round($_,1) }) -join '/'), spread $([math]::Round($spread,1)) dB); separate 5 streams ok=$okSep5" $null
        # clipping behaviour: three loud equal tones summed must not clip (limiter), and nothing is normalised (sine default amplitude is 0.125, x4.8 = 0.6)
        $loud = Join-Path $d 'loud3.mp4'
        & $ffmpegExe -hide_banner -nostdin -v error -y -f lavfi -i 'color=c=black:s=640x360:r=30:d=6,format=yuv420p' -f lavfi -i 'sine=frequency=440:sample_rate=48000:duration=6,volume=4.8,aformat=channel_layouts=stereo' -f lavfi -i 'sine=frequency=440:sample_rate=48000:duration=6,volume=4.8,aformat=channel_layouts=stereo' -f lavfi -i 'sine=frequency=440:sample_rate=48000:duration=6,volume=4.8,aformat=channel_layouts=stereo' -map 0:v -map 1:a -map 2:a -map 3:a -c:v h264_nvenc -g 60 -c:a aac -b:a 128k $loud
        $r = Invoke-MfT16 'export' @('--input', $loud, '--whole', '--audio-mode', 'mix', '--out-dir', $d, '--name', 'loudmix.mp4')
        $peakMix = Get-MfT16PeakDb (Join-Path $d 'loudmix.mp4') 0
        $r2 = Invoke-MfT16 'export' @('--input', $loud, '--whole', '--audio-mode', 'separate', '--out-dir', $d, '--name', 'loudsep.mp4')
        $peakSep = Get-MfT16PeakDb (Join-Path $d 'loudsep.mp4') 0
        $peakSrc = Get-MfT16PeakDb $loud 0
        # one track peaks at about -7 dBFS (measured on the source); the sum of three coherent tracks is about +2.5 dBFS and must be limited below 0 dBFS
        Add-MfT16Result 'EXP-MIX-01.clipping' (($r.json.ok -and $r2.json.ok -and $peakMix -lt -0.1 -and [math]::Abs($peakSep - $peakSrc) -le 1.0) ? 'PASS' : 'FAIL') "mix of 3 coherent loud tracks: peak $([math]::Round($peakMix,2)) dBFS (< -0.1, limiter); single track untouched: peak $([math]::Round($peakSep,2)) dBFS vs source $([math]::Round($peakSrc,2)) dBFS (within 1 dB: no normalisation, no gain; the sum of three coherent tracks would be about +2.5 dBFS without the limiter)" $null
    }
    if ($Group -eq 'Preset') {
        # the plan each preset gives for a 720p30 source: never above the source size or rate; presets only fill the form (the model test in cargo test)
        $rows = @(); $ok = $true
        foreach ($pr in 'preferred', 'compact', '1080p60', '1080p30', '720p30') {
            $r = Invoke-MfT16 'export-plan' @('--input', $srcA, '--range', '0-4000', '--preset', $pr)
            $w = [int]$r.json.geometry.width; $h = [int]$r.json.geometry.height
            $fpsRow = [string](@($r.json.summary | Where-Object label -eq 'FPS')[0].value)
            $fps = if ($fpsRow -match '^(\d+(?:[\.,]\d+)?)') { [double]($Matches[1] -replace ',', '.') } else { 0 }
            $good = ($r.code -eq 0) -and $w -le 1280 -and $h -le 720 -and $fps -gt 0 -and $fps -le 30.01 -and $r.json.encoder
            if (-not $good) { $ok = $false }
            $rows += "$pr -> ${w}x${h} @ $fps FPS ($($r.json.encoder))"
        }
        # a preset starts nothing: a plan call writes no file
        Add-MfT16Result 'EXP-PRESET-01.plans' ($ok ? 'PASS' : 'FAIL') ($rows -join ' | ') $null
        $r = Invoke-MfT16 'export-plan' @('--input', $srcA, '--range', '0-4000', '--mode', 'size', '--limit', '25 MB')
        Add-MfT16Result 'EXP-PRESET-01.size-buttons' (($r.code -eq 0 -and $r.json.plan_files[0].guaranteed_max_bytes -eq 25000000) ? 'PASS' : 'FAIL') "25 MB limit gives guaranteed_max_bytes=$($r.json.plan_files[0].guaranteed_max_bytes) (10/25/50/100 MB buttons fill the same field; model tests in cargo test)" $null
    }
    if ($Group -eq 'Safety') {
        $d = New-MfT16Dir 'safe'
        # an existing output is never overwritten
        $r1 = Invoke-MfT16 'export' @('--input', $srcA, '--range', '0-3000', '--out-dir', $d, '--name', 'o.mp4')
        $h1 = (Get-FileHash -LiteralPath (Join-Path $d 'o.mp4') -Algorithm SHA256).Hash
        $r2 = Invoke-MfT16 'export' @('--input', $srcA, '--range', '3000-6000', '--out-dir', $d, '--name', 'o.mp4')
        $h2 = (Get-FileHash -LiteralPath (Join-Path $d 'o.mp4') -Algorithm SHA256).Hash
        $files = @(Get-ChildItem -LiteralPath $d -File)
        Add-MfT16Result 'EXP-SAFE-R.no-overwrite' (($r1.json.ok -and $h1 -eq $h2 -and ($r2.code -ne 0 -or $files.Count -ge 1)) ? 'PASS' : 'FAIL') "second export to the same name: exit=$($r2.code); the first file is byte-identical=$($h1 -eq $h2); files=$($files.Count)" $null
        # cancellation: no file, no temporary folder of the save, no helper left
        $d2 = New-MfT16Dir 'safe-cancel'
        $before = @(Get-ChildItem -LiteralPath ([IO.Path]::GetTempPath()) -Directory -Filter 'mf-exact-*' -ErrorAction SilentlyContinue).Count
        $r = Invoke-MfT16 'export' @('--input', $srcA, '--whole', '--cancel-after-ms', '900', '--out-dir', $d2, '--name', 'c.mp4')
        $left = @(Get-ChildItem -LiteralPath $d2 -Force)
        $after = @(Get-ChildItem -LiteralPath ([IO.Path]::GetTempPath()) -Directory -Filter 'mf-exact-*' -ErrorAction SilentlyContinue).Count
        $procs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path -like "$ffBin*" -or $_.Path -like "$binFull*") })
        Add-MfT16Result 'EXP-SAFE-R.cancel' ((($r.code -ne 0) -and $left.Count -eq 0 -and $after -le $before -and $procs.Count -eq 0) ? 'PASS' : 'FAIL') "cancel after 0.9 s: exit=$($r.code) files left=$($left.Count) temp save folders before/after=$before/$after processes left=$($procs.Count)" $null
        # FFI-R02 on the frozen build: a swapped / foreign / unlisted helper and a linked folder are refused BEFORE anything starts
        $scratch = Join-Path $work 'r02'
        New-Item -ItemType Directory -Path $scratch | Out-Null
        foreach ($f in 'mf-edittool.exe', 'mf-mediahelper.exe', 'mf-artifacts.txt') {
            $dst = Join-Path $scratch $f
            Copy-Item -LiteralPath (Join-Path $binFull $f) -Destination $dst
            (Get-Item -LiteralPath $dst).IsReadOnly = $false   # the frozen originals are read-only; the copies are for the swap test
        }
        $scanArgs = @('scan', '--ffmpeg-dir', $ffBin, '--input', $srcA)
        $ok0 = (& (Join-Path $scratch 'mf-edittool.exe') @scanArgs 2>&1 | Out-String) -match '"command":"scan"'
        $helperCopy = Join-Path $scratch 'mf-mediahelper.exe'
        $bytes = [IO.File]::ReadAllBytes($helperCopy)
        [IO.File]::WriteAllBytes($helperCopy, $bytes + [byte[]](0))   # a swapped helper (one byte appended)
        $t = (& (Join-Path $scratch 'mf-edittool.exe') @scanArgs 2>&1 | Out-String)
        $swapRefused = ($LASTEXITCODE -ne 0) -and ($t -match 'not the one of artifact set')
        [IO.File]::WriteAllBytes($helperCopy, $bytes)
        Remove-Item -LiteralPath (Join-Path $scratch 'mf-artifacts.txt') -Force
        $t = (& (Join-Path $scratch 'mf-edittool.exe') @scanArgs 2>&1 | Out-String)
        $noManifestRefused = ($LASTEXITCODE -ne 0) -and ($t -match 'mf-artifacts.txt')
        # a junction as the program folder
        $junction = Join-Path $work 'r02-link'
        & cmd /c mklink /J $junction $binFull | Out-Null
        $t = (& (Join-Path $junction 'mf-edittool.exe') @scanArgs 2>&1 | Out-String)
        $junctionRefused = ($LASTEXITCODE -ne 0) -and ($t -match 'link')
        & cmd /c rmdir $junction | Out-Null
        $procs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path -like "$scratch*") })
        Add-MfT16Result 'FFI-R02.launch' (($ok0 -and $swapRefused -and $noManifestRefused -and $junctionRefused -and $procs.Count -eq 0) ? 'PASS' : 'FAIL') "intact copy runs=$ok0; swapped helper refused=$swapRefused; no manifest refused=$noManifestRefused; junction folder refused=$junctionRefused; helper processes left=$($procs.Count)" $null
    }
    if ($Group -eq 'Resources') {
        # EXP-RES-R: size-limited exports, the whole process tree sampled at the SAME instants (sums per sample, not sums of maxima). Scenario 1 repeats the EXP-14 scenario of
        # Task 015 (1080p60, 60 s, 25 MB, H.264) on the normal path so that the figures can be compared; scenario 2 is a 1080p30 HEVC export.
        $cplx = Join-Path $Root 'perf-results/task015/media/complex1080p60.mp4'
        if (-not (Test-Path -LiteralPath $cplx)) { throw "missing synthetic input: $cplx" }
        $cplxHash = (Get-FileHash -LiteralPath $cplx -Algorithm SHA256).Hash
        function Invoke-MfT16ResScenario {
        param([string]$ScenarioId, [string]$Label, [string]$Src, [string[]]$ExtraArgs)
        $d = New-MfT16Dir ('res-' + [guid]::NewGuid().ToString('N').Substring(0, 6))
        $os = Get-CimInstance Win32_OperatingSystem
        $availBefore = [double]$os.FreePhysicalMemory / 1024
        $argList = @('export', '--ffmpeg-dir', $ffBin, '--input', $Src, '--whole') + $ExtraArgs + @('--out-dir', $d, '--name', 'res.mp4')
        $of = Join-Path $d 'stdout.txt'; $ef = Join-Path $d 'stderr.txt'
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $tool -ArgumentList $argList -PassThru -WindowStyle Hidden -RedirectStandardOutput $of -RedirectStandardError $ef
        $samples = [System.Collections.Generic.List[object]]::new()
        $seen = @{}
        $cpuLast = @{}
        $iter = 0
        while (-not $p.HasExited) {
            $iter++
            $tree = @{ $p.Id = $true }
            $changed = $true
            $all = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
            while ($changed) { $changed = $false; foreach ($q in $all) { if ($tree.ContainsKey([int]$q.ParentProcessId) -and -not $tree.ContainsKey([int]$q.ProcessId)) { $tree[[int]$q.ProcessId] = $true; $changed = $true } } }
            $priv = 0L; $ws = 0L; $io = 0L; $cpu = 0.0
            foreach ($id in $tree.Keys) {
                $gp = Get-Process -Id $id -ErrorAction SilentlyContinue
                if ($gp) { $priv += $gp.PrivateMemorySize64; $ws += $gp.WorkingSet64; $cpuLast[$id] = $gp.TotalProcessorTime.TotalSeconds; $seen[$id] = [math]::Max([long]$seen[$id], $gp.PeakWorkingSet64) }
            }
            foreach ($q in $all) { if ($tree.ContainsKey([int]$q.ProcessId)) { $io += [long]$q.ReadTransferCount + [long]$q.WriteTransferCount } }
            $vd = 0.0; $vs = 0.0; $enc = 0.0
            # the GPU counters are slow (about 0.7 s a call): read on every 4th sample, the memory/CPU/I/O samples keep their 300 ms cadence
            try {
                if (($iter % 4) -eq 1) { foreach ($id in $tree.Keys) {
                    $c = Get-Counter -Counter "\GPU Process Memory(pid_${id}*)\Dedicated Usage", "\GPU Process Memory(pid_${id}*)\Shared Usage", "\GPU Engine(pid_${id}*engtype_VideoEncode)\Utilization Percentage" -ErrorAction SilentlyContinue
                    foreach ($s in $c.CounterSamples) {
                        if ($s.Path -like '*dedicated usage') { $vd += $s.CookedValue } elseif ($s.Path -like '*shared usage') { $vs += $s.CookedValue } else { $enc += $s.CookedValue }
                    }
                } }
            } catch { }
            $samples.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; procs = $tree.Count; private_mib = $priv / 1MB; ws_mib = $ws / 1MB; vram_dedicated_mib = $vd / 1MB; vram_shared_mib = $vs / 1MB; encode_pct = $enc; io_mib = $io / 1MB; cpu_s = ($cpuLast.Values | Measure-Object -Sum).Sum })
            Start-Sleep -Milliseconds 300
        }
        $p.WaitForExit(); $sw.Stop()
        $json = $null
        try { $json = (Get-Content -LiteralPath $of -Raw) | ConvertFrom-Json } catch { $json = $null }
        # recovery: seconds until the free physical memory is back within 5 % of the level before the run (limit 30 s)
        $rec = $null; $rsw = [Diagnostics.Stopwatch]::StartNew()
        while ($rsw.Elapsed.TotalSeconds -lt 30) {
            $now = [double](Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1024
            if ($now -ge $availBefore * 0.95) { $rec = [math]::Round($rsw.Elapsed.TotalSeconds, 1); break }
            Start-Sleep -Milliseconds 500
        }
        $leftProcs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path -like "$ffBin*" -or $_.Path -like "$binFull*") })
        $maxPriv = ($samples | Measure-Object private_mib -Maximum).Maximum
        $maxWs = ($samples | Measure-Object ws_mib -Maximum).Maximum
        $maxVd = ($samples | Measure-Object vram_dedicated_mib -Maximum).Maximum
        $maxVs = ($samples | Measure-Object vram_shared_mib -Maximum).Maximum
        $nzEnc = @($samples | Where-Object { $_.encode_pct -gt 0 }).Count
        $peakWs = [math]::Round((($seen.Values | Measure-Object -Sum).Sum) / 1MB, 1)
        $cpuTotal = ($samples | Select-Object -Last 1).cpu_s
        $info = [ordered]@{ seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); samples = $samples.Count; max_tree_private_mib_same_instant = [math]::Round($maxPriv, 1); max_tree_working_set_mib_same_instant = [math]::Round($maxWs, 1)
            sum_of_per_process_peak_ws_mib_NOT_same_instant = $peakWs; max_vram_dedicated_mib = [math]::Round($maxVd, 1); max_vram_shared_mib = [math]::Round($maxVs, 1); video_encode_nonzero_samples = $nzEnc
            cpu_seconds_tree = [math]::Round($cpuTotal, 1); cpu_percent_of_one_core = [math]::Round(100 * $cpuTotal / $sw.Elapsed.TotalSeconds, 1); io_mib_tree = [math]::Round(($samples | Select-Object -Last 1).io_mib, 1)
            recovery_seconds_free_ram_within_5pct = $rec; exit_code = $p.ExitCode; ok = $json.ok; output_bytes = if ($json.ok) { $json.files[0].bytes } else { -1 }; processes_left = $leftProcs.Count }
        $pass = ($p.ExitCode -eq 0) -and $json.ok -and $leftProcs.Count -eq 0 -and $null -ne $rec -and ($maxPriv -lt 1536)
        Add-MfT16Result $ScenarioId ($pass ? 'PASS' : 'FAIL') ("$Label :: " + (($info.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; ')) ([ordered]@{ summary = $info; samples = $samples })
        }
        Invoke-MfT16ResScenario 'EXP-RES-R.task015-scenario' '1080p60 60 s, H.264, 25 MB limit (the EXP-14 scenario of Task 015, normal path)' $cplx @('--mode', 'size', '--limit', '"25 MB"')
        Invoke-MfT16ResScenario 'EXP-RES-R.hevc-1080p30' '1080p30 30 s, HEVC, 10 MB limit' $srcB @('--codec', 'hevc', '--mode', 'size', '--limit', '"10 MB"')
        if ((Get-FileHash -LiteralPath $cplx -Algorithm SHA256).Hash -ne $cplxHash) { Add-MfT16Result 'SRC-UNCHANGED.cplx' 'FAIL' 'complex1080p60.mp4 changed' }
    }
    # the sources must be byte-identical after the whole group
    $same = $true
    foreach ($f in $hashBefore.Keys) { if ((Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash -ne $hashBefore[$f]) { $same = $false } }
    Add-MfT16Result "SRC-UNCHANGED.$Group" ($same ? 'PASS' : 'FAIL') "all $($hashBefore.Count) synthetic sources are byte-identical after the group" $null
} finally {
    $doc = [ordered]@{ task = 'task016'; group = $Group; bin_dir = $binFull; ffmpeg_dir = $ffBin; generated = (Get-Date).ToString('o'); results = $results }
    $doc | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Out -Encoding utf8
    # remove ONLY the folder this run created (path checked)
    $full = [IO.Path]::GetFullPath($work)
    if ($full.StartsWith([IO.Path]::GetFullPath((Join-Path $Root 'perf-results/task016'))) -and (Split-Path -Leaf $full).StartsWith('out-')) {
        if (-not $env:MF_KEEP_OUTPUTS) { Get-ChildItem -LiteralPath $full -Recurse -File -Force | ForEach-Object { $_.IsReadOnly = $false }; Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue }
    }
}
$bad = @($results | Where-Object { $_.status -notin 'PASS', 'N/A' }).Count
Write-Host "GROUP $Group : $($results.Count) results, $bad not PASS"
exit $(if ($bad) { 1 } else { 0 })
