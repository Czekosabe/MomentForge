#requires -Version 7.0
<#
.SYNOPSIS
  Task 015 / Phase 05-A scenarios EXP-01..14 (export engine, file size control) and the isolation-overhead comparison. Criteria: docs/phases/PHASE_05_A_EXPORT_ENGINE.md §5
  (written before the first run). Synthetic media only. Runs the FROZEN binaries of one generation (scripts/freeze-measurement.ps1) and verifies every
  output file with an INDEPENDENT tool (the pinned ffprobe of tools/ffmpeg-lgpl), never with the editor's own check alone.

.DESCRIPTION
  -Group  Export     EXP-01..04, 09..13 (functional) ; Size EXP-05..08 (size control) ; Resources EXP-14 ; Isolation (scan overhead, in-process vs helper).
  -BinDir the folder of the frozen mf-edittool.exe + mf-mediahelper.exe. -Out the JSON result (never overwritten). Everything an output writes goes into one
  folder created here under the task's perf-results (deleted only after a path check, only what this run created).
  Statuses: PASS / FAIL / BLOCKED / NOT RUN / N/A.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Export', 'Size', 'Resources', 'Isolation')][string]$Group,
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Out,
    [string]$Root = '',
    [switch]$KeepOutputs
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
$tool = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-edittool.exe'
if (-not (Test-Path -LiteralPath $tool)) { throw "mf-edittool.exe not found in $BinDir" }
if (-not (Test-Path -LiteralPath (Join-Path (Split-Path -Parent $tool) 'mf-mediahelper.exe'))) { throw 'mf-mediahelper.exe must sit next to mf-edittool.exe' }
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$probeExe = Join-Path $ffBin 'ffprobe.exe'
$media = Join-Path $Root 'perf-results/task013/media'
$film = Join-Path $media 'film_faststart.mp4'
$film5 = Join-Path $media 'film_5tracks.mp4'
$filmVfr = Join-Path $media 'film_vfr.mp4'
$cplx = Join-Path $Root 'perf-results/task015/media/complex1080p60.mp4'
foreach ($f in $film, $film5, $filmVfr, $cplx) { if (-not (Test-Path -LiteralPath $f)) { throw "missing synthetic input: $f" } }
$free = [System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace
if ($free -lt 25GB) { throw "less than 25 GiB free: not measuring" }
$work = Join-Path $Root ("perf-results/task015/out-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$results = [System.Collections.Generic.List[object]]::new()

function Invoke-MfT15Tool {
    # runs mf-edittool; returns exit code, parsed JSON (or $null), wall seconds, raw text
    param([string[]]$ToolArgs)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    # callers pass ($baseArgs + command + options); the tool wants the command FIRST
    $cmdArgs = @($ToolArgs[2]) + @($ToolArgs[0], $ToolArgs[1]) + @($ToolArgs[3..($ToolArgs.Count - 1)])
    $raw = (& $tool @cmdArgs 2>&1 | Out-String).Trim()
    $code = $LASTEXITCODE
    $sw.Stop()
    $json = $null
    try { $json = $raw | ConvertFrom-Json -ErrorAction Stop } catch { $json = $null }
    [pscustomobject]@{ code = $code; json = $json; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); raw = $raw }
}
function Get-MfT15Probe([string]$File) {
    # frame counts and timing from the file itself, independent of the editor
    $j = & $probeExe -v error -count_frames -show_streams -show_format -of json $File | ConvertFrom-Json
    $v = $j.streams | Where-Object codec_type -eq 'video' | Select-Object -First 1
    $a = @($j.streams | Where-Object codec_type -eq 'audio')
    # presentation span from the packets themselves (first picture time to the end of the last one); the stream-header duration is reported apart
    $pts = @(& $probeExe -v error -select_streams v:0 -show_entries packet=pts_time -of csv=p=0 $File | ForEach-Object { [double]$_ } | Sort-Object)
    $gapList = [System.Collections.Generic.List[double]]::new()
    for ($i = 1; $i -lt $pts.Count; $i++) { $gapList.Add($pts[$i] - $pts[$i - 1]) }
    $gaps = @($gapList | Sort-Object)
    $step = if ($gaps.Count) { $gaps[[int][math]::Floor($gaps.Count / 2)] } else { 0 }
    $span = if ($pts.Count) { $pts[-1] - $pts[0] + $step } else { 0 }
    $dec = (& (Join-Path $ffBin 'ffmpeg.exe') -hide_banner -nostdin -v error -i $File -f null - 2>&1 | Out-String).Trim()
    [pscustomobject]@{ codec = $v.codec_name; width = [int]$v.width; height = [int]$v.height; fps = $v.r_frame_rate; frames = [int]$v.nb_read_frames
        vduration = [double]$v.duration; vspan = [math]::Round($span, 4); audio = $a.Count; audio_codecs = (($a | ForEach-Object { $_.codec_name }) -join ','); audio_kbps = @($a | ForEach-Object { [math]::Round([double]$_.bit_rate / 1000) })
        bytes = (Get-Item -LiteralPath $File).Length; decode_clean = ($dec -eq '') }
}
function Add-MfT15Result([string]$Id, [string]$Status, [string]$Detail, $Data = $null) {
    $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail; data = $Data })
    Write-Host ("[{0}] {1} {2}" -f $Id, $Status, $Detail)
}
function New-MfT15Dir([string]$Name) { $d = Join-Path $work $Name; New-Item -ItemType Directory -Path $d | Out-Null; $d }
function Get-MfT15Hash([string]$File) { (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash }
$baseArgs = @('--ffmpeg-dir', $ffBin)

try {
    if ($Group -eq 'Export') {
        # EXP-01 whole film, defaults
        $d = New-MfT15Dir 'exp01'
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--whole', '--out-dir', $d, '--name', 'a.mp4'))
        $p = Get-MfT15Probe (Join-Path $d 'a.mp4')
        $ok = $r.code -eq 0 -and $r.json.ok -and $p.codec -eq 'h264' -and $p.width -eq 1280 -and $p.height -eq 720 -and $p.frames -eq 900 -and $p.audio -eq 2 -and $p.audio_codecs -eq 'aac,aac' -and [math]::Abs($p.vspan - 30) -le 0.002 -and $p.decode_clean
        Add-MfT15Result 'EXP-01' ($ok ? 'PASS' : 'FAIL') "whole film: $($p.codec) $($p.width)x$($p.height) frames=$($p.frames) audio=$($p.audio) dur=$($p.vduration) bytes=$($p.bytes) in $($r.seconds)s" $p
        # EXP-02 one range (5000-15000 ms)
        $d = New-MfT15Dir 'exp02'
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--range', '5000-15000', '--out-dir', $d, '--name', 'a.mp4'))
        $p = Get-MfT15Probe (Join-Path $d 'a.mp4')
        $ok = $r.code -eq 0 -and $r.json.ok -and $p.frames -eq 300 -and [math]::Abs($p.vspan - 10) -le 0.002 -and $p.decode_clean
        Add-MfT15Result 'EXP-02' ($ok ? 'PASS' : 'FAIL') "one range: frames=$($p.frames) dur=$($p.vduration)" $p
        # EXP-03 three ranges joined
        $d = New-MfT15Dir 'exp03'
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--range', '1000-3000', '--range', '10000-12000', '--range', '20000-22000', '--out-dir', $d, '--name', 'j.mp4'))
        $p = Get-MfT15Probe (Join-Path $d 'j.mp4')
        $ok = $r.code -eq 0 -and $r.json.ok -and $p.frames -eq 180 -and [math]::Abs($p.vspan - 6) -le 0.002 -and $p.decode_clean
        Add-MfT15Result 'EXP-03' ($ok ? 'PASS' : 'FAIL') "3 ranges joined: frames=$($p.frames) presentation span=$($p.vspan) s; stream-header duration=$($p.vduration) s (known: L-92)" $p
        # EXP-04 separate files
        $d = New-MfT15Dir 'exp04'
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--range', '1000-3000', '--range', '10000-12000', '--range', '20000-22000', '--separate', '--out-dir', $d, '--name', 's1.mp4', '--name', 's2.mp4', '--name', 's3.mp4'))
        $files = @(Get-ChildItem -LiteralPath $d -File)
        $fr = @($files | ForEach-Object { (Get-MfT15Probe $_.FullName).frames })
        $ok = $r.code -eq 0 -and $r.json.ok -and $files.Count -eq 3 -and (@($fr | Where-Object { $_ -ne 60 }).Count -eq 0)
        Add-MfT15Result 'EXP-04' ($ok ? 'PASS' : 'FAIL') "separate: $($files.Count) files, frames=$($fr -join '/')" $null
        # EXP-09 resolution
        $d = New-MfT15Dir 'exp09'
        $rows = @()
        $ok = $true
        foreach ($h in 720, 480) {
            $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $cplx, '--range', '0-10000', '--resolution', "$h", '--out-dir', $d, '--name', "r$h.mp4"))
            $p = Get-MfT15Probe (Join-Path $d "r$h.mp4")
            # the file must have EXACTLY the size of the plan; the plan keeps the aspect ratio within 0.5 % and uses even sizes
            $aspect = [math]::Abs(($p.width / $p.height) / (1920 / 1080) - 1)
            $rows += "${h}p -> $($p.width)x$($p.height) (plan $($r.json.geometry.width)x$($r.json.geometry.height), aspect error $([math]::Round($aspect * 100, 3)) %)"
            if (-not ($r.json.ok -and $p.height -eq $h -and $p.width -eq $r.json.geometry.width -and $p.height -eq $r.json.geometry.height -and ($p.width % 2) -eq 0 -and $aspect -le 0.005 -and $p.frames -eq 600)) { $ok = $false }
        }
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--range', '0-5000', '--resolution', '1080', '--out-dir', $d, '--name', 'noup.mp4'))
        $p = Get-MfT15Probe (Join-Path $d 'noup.mp4')
        $rows += "720p source with 1080 request -> $($p.width)x$($p.height)"
        if (-not ($r.json.ok -and $p.width -eq 1280 -and $p.height -eq 720)) { $ok = $false }
        Add-MfT15Result 'EXP-09' ($ok ? 'PASS' : 'FAIL') ($rows -join '; ') $null
        # EXP-10 frame rate
        $d = New-MfT15Dir 'exp10'
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $cplx, '--range', '0-20000', '--fps', '30', '--out-dir', $d, '--name', 'f30.mp4'))
        $p = Get-MfT15Probe (Join-Path $d 'f30.mp4')
        $ok1 = $r.json.ok -and $p.fps -eq '30/1' -and [math]::Abs($p.frames - 600) -le 1
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--range', '0-10000', '--fps', '60', '--out-dir', $d, '--name', 'noup.mp4'))
        $p2 = Get-MfT15Probe (Join-Path $d 'noup.mp4')
        $ok2 = $r.json.ok -and $p2.frames -eq 300
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $filmVfr, '--whole', '--out-dir', $d, '--name', 'vfr.mp4'))
        $ts = @(& $probeExe -v error -select_streams v:0 -show_entries packet=pts_time -of csv=p=0 (Join-Path $d 'vfr.mp4') | ForEach-Object { [double]$_ } | Sort-Object)
        $gaps = [System.Collections.Generic.List[double]]::new()
        for ($i = 1; $i -lt $ts.Count; $i++) { $gaps.Add([math]::Round($ts[$i] - $ts[$i - 1], 4)) }
        $dts = @($gaps | Sort-Object -Unique)
        $ok3 = $r.json.ok -and $dts.Count -ge 2
        Add-MfT15Result 'EXP-10' (($ok1 -and $ok2 -and $ok3) ? 'PASS' : 'FAIL') "60->30: $($p.fps) frames=$($p.frames) (want 600); 30 with --fps 60: frames=$($p2.frames) (want 300); VFR kept: $($dts.Count) distinct intervals" $null
        # EXP-11 audio
        $d = New-MfT15Dir 'exp11'
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--whole', '--exclude', 'track:3', '--audio-kbps-track', 'track:2=96', '--out-dir', $d, '--name', 'a1.mp4'))
        $p = Get-MfT15Probe (Join-Path $d 'a1.mp4')
        $ok1 = $r.json.ok -and $p.audio -eq 1
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film5, '--whole', '--out-dir', $d, '--name', 'a5.mp4'))
        $p5 = Get-MfT15Probe (Join-Path $d 'a5.mp4')
        $ok2 = $r.json.ok -and $p5.audio -eq 5
        Add-MfT15Result 'EXP-11' (($ok1 -and $ok2) ? 'PASS' : 'FAIL') "excluded track gone: audio=$($p.audio) (want 1), kbps=$($p.audio_kbps -join ','); 5 tracks kept: audio=$($p5.audio)" $null
        # EXP-12 early refusals: nothing may be created, no encoder started
        $d = New-MfT15Dir 'exp12'
        $cases = @(
            @{ n = 'webm'; a = @('--container', 'webm') }, @{ n = 'av1'; a = @('--codec', 'av1') }, @{ n = 'hevc'; a = @('--codec', 'hevc') },
            @{ n = 'mkv'; a = @('--container', 'mkv') }, @{ n = 'size-unverified'; a = @('--mode', 'size', '--limit', '25 MB') },
            @{ n = 'bitrate-unverified'; a = @('--mode', 'bitrate', '--video-kbps', '4000') }
        )
        $bad = @()
        foreach ($c in $cases) {
            $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--whole', '--out-dir', $d, '--name', "$($c.n).mp4") + $c.a)
            $refused = ($r.code -ne 0) -and ($r.json.refused -or $r.json.error) -and (-not $r.json.attempts)
            if (-not $refused) { $bad += $c.n }
        }
        $left = @(Get-ChildItem -LiteralPath $d -Force)
        Add-MfT15Result 'EXP-12' (($bad.Count -eq 0 -and $left.Count -eq 0) ? 'PASS' : 'FAIL') "6 combinations refused before encoding; wrongly accepted: [$($bad -join ',')]; files left: $($left.Count)" $null
        # EXP-13 file safety
        $d = New-MfT15Dir 'exp13'
        $srcHash = Get-MfT15Hash $film
        $r1 = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--range', '0-3000', '--out-dir', $d, '--name', 'x.mp4'))
        $h1 = Get-MfT15Hash (Join-Path $d 'x.mp4')
        $r2 = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $film, '--range', '0-3000', '--out-dir', $d, '--name', 'x.mp4'))
        $h2 = Get-MfT15Hash (Join-Path $d 'x.mp4')
        $r3 = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $cplx, '--whole', '--out-dir', $d, '--name', 'cancelled.mp4', '--cancel-after-ms', '2500'))
        $names = @(Get-ChildItem -LiteralPath $d -Force | ForEach-Object { $_.Name })
        $ok = $r1.json.ok -and (-not $r2.json.ok) -and $r2.code -ne 0 -and $h1 -eq $h2 -and (Get-MfT15Hash $film) -eq $srcHash -and (-not $r3.json.ok) -and ($names.Count -eq 1) -and ($names[0] -eq 'x.mp4')
        Add-MfT15Result 'EXP-13' ($ok ? 'PASS' : 'FAIL') "second export to the same name refused ($($r2.json.error)); target hash unchanged=$($h1 -eq $h2); original unchanged; cancelled run left [$($names -join ',')]" $null
    }
    if ($Group -eq 'Size') {
        # EXP-06 max size: MB vs MiB, 1080p60 60 s, experimental capability switch (the scenario that verifies it)
        $d = New-MfT15Dir 'exp06'
        $rows = @(); $allOk = $true
        # two sources: the very noisy 1080p60 scene (a hardware encoder has a lowest rate it can reach here: 12 MB is expected NOT to be reachable) and a
        # 90 s excerpt of the 720p30 film, where the limits are reachable only after a correction
        $film5min = Join-Path $media 'film5min.mp4'
        $cases = @(@{ t = '25 MB'; b = 25000000; src = $cplx; sel = @('--whole'); min = 3590 }, @{ t = '25 MiB'; b = 26214400; src = $cplx; sel = @('--whole'); min = 3590 }, @{ t = '12 MB'; b = 12000000; src = $cplx; sel = @('--whole'); min = 3590 },
            @{ t = '25 MB'; b = 25000000; src = $film5min; sel = @('--range', '0-90000'); min = 2690 }, @{ t = '10 MB'; b = 10000000; src = $film5min; sel = @('--range', '0-90000'); min = 2690 })
        $caseNo = 0
        foreach ($c in $cases) {
            $caseNo++
            $name = "c$caseNo-" + ($c.t -replace ' ', '_') + '.mp4'
            $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $c.src) + $c.sel + @('--mode', 'size', '--limit', $c.t, '--experimental-capabilities', '--out-dir', $d, '--name', $name))
            $f = Join-Path $d $name
            $exists = Test-Path -LiteralPath $f
            $bytes = if ($exists) { (Get-Item -LiteralPath $f).Length } else { -1 }
            $att = @($r.json.attempts).Count
            $line = "$(Split-Path -Leaf $c.src) $($c.t) ($($c.b) B): published=$exists bytes=$bytes attempts=$att util=$([math]::Round($bytes / $c.b, 3)) t=$($r.seconds)s"
            if ($exists) {
                $p = Get-MfT15Probe $f
                if (-not ($bytes -le $c.b -and $att -le 3 -and $p.decode_clean -and $p.frames -ge $c.min)) { $allOk = $false }
            } else { if ($r.json.ok) { $allOk = $false } }
            $rows += $line
            $results.Add([pscustomobject]@{ id = 'EXP-06.case'; status = 'INFO'; detail = $line; data = $r.json.attempts })
        }
        Add-MfT15Result 'EXP-06' ($allOk ? 'PASS' : 'FAIL') ($rows -join ' | ') $null
        # EXP-05 target bitrate (information: not a limit); video payload bit rate versus the target
        $d = New-MfT15Dir 'exp05'
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $cplx, '--range', '0-20000', '--mode', 'bitrate', '--video-kbps', '4000', '--experimental-capabilities', '--out-dir', $d, '--name', 'b4000.mp4'))
        $act = if ($r.json.ok) { [math]::Round($r.json.files[0].video_payload * 8 / 20 / 1000) } else { -1 }
        Add-MfT15Result 'EXP-05' (($r.json.ok -and [math]::Abs($act - 4000) -le 1000) ? 'PASS' : 'FAIL') "target 4000 kbit/s, video payload $act kbit/s (tolerance +-25 %)" $null
        # EXP-07 hardness sweep: one attempt only, tight limits; a file is published only within the limit, otherwise nothing and a reason
        $d = New-MfT15Dir 'exp07'
        $inv = $true; $rows = @()
        foreach ($mb in 1, 2, 4, 6) {
            $name = "t$mb.mp4"
            $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $cplx, '--range', '0-20000', '--mode', 'size', '--limit', "$mb MB", '--max-attempts', '1', '--experimental-capabilities', '--out-dir', $d, '--name', $name))
            $f = Join-Path $d $name
            $exists = Test-Path -LiteralPath $f
            $bytes = if ($exists) { (Get-Item -LiteralPath $f).Length } else { -1 }
            $good = if ($exists) { $r.json.ok -and $bytes -le ($mb * 1000000) } else { (-not $r.json.ok) -and ($null -ne $r.json.gave_up -or $null -ne $r.json.error -or $r.json.refused) }
            if (-not $good) { $inv = $false }
            $rows += "$mb MB: " + ($exists ? "published $bytes B" : "not published ($($r.json.gave_up.reason)$($r.json.reason))")
        }
        $stray = @(Get-ChildItem -LiteralPath $d -Force | Where-Object { $_.Name -like '.*' })
        Add-MfT15Result 'EXP-07' (($inv -and $stray.Count -eq 0) ? 'PASS' : 'FAIL') ($rows -join ' | ') $null
        # EXP-08 impossible limit: refused before encoding
        $d = New-MfT15Dir 'exp08'
        $r = Invoke-MfT15Tool ($baseArgs + @('export', '--input', $cplx, '--whole', '--mode', 'size', '--limit', '0.1 MB', '--experimental-capabilities', '--out-dir', $d, '--name', 'imp.mp4'))
        $left = @(Get-ChildItem -LiteralPath $d -Force)
        Add-MfT15Result 'EXP-08' ((($r.code -ne 0) -and $r.json.refused -and (-not $r.json.attempts) -and $left.Count -eq 0 -and $r.seconds -lt 30) ? 'PASS' : 'FAIL') "0.1 MB on 60 s 1080p60: refused=$($r.json.refused) reason=[$($r.json.reason)] files=$($left.Count) in $($r.seconds)s" $null
    }
    if ($Group -eq 'Resources') {
        # EXP-14: one representative size-limited 1080p60 export with sampling of the editor process, the encoder child and the GPU Video Encode engine
        $d = New-MfT15Dir 'exp14'
        # the tool wants the command first; Start-Process joins the arguments without quoting, so a value with a space is quoted by hand
        $argList = @('export', '--ffmpeg-dir', $ffBin, '--input', $cplx, '--whole', '--mode', 'size', '--limit', '"25 MB"', '--experimental-capabilities', '--out-dir', $d, '--name', 'res.mp4')
        $errFile = Join-Path $d 'stderr.txt'; $outFile = Join-Path $d 'stdout.txt'
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $tool -ArgumentList $argList -PassThru -WindowStyle Hidden -RedirectStandardOutput $outFile -RedirectStandardError $errFile
        $peakEdit = 0L; $peakChild = 0L; $cpuChild = 0.0; $gpu = @(); $childIds = @{}; $ioR = 0L; $ioW = 0L
        while (-not $p.HasExited) {
            $p.Refresh()
            $peakEdit = [math]::Max($peakEdit, $p.PrivateMemorySize64)
            foreach ($c in @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" -ErrorAction SilentlyContinue)) {
                $childIds[[int]$c.ProcessId] = $true
                $gp = Get-Process -Id $c.ProcessId -ErrorAction SilentlyContinue
                if ($gp) { $peakChild = [math]::Max($peakChild, $gp.PrivateMemorySize64); $cpuChild = [math]::Max($cpuChild, $gp.TotalProcessorTime.TotalSeconds) }
                $ioR = [math]::Max($ioR, [long]$c.ReadTransferCount); $ioW = [math]::Max($ioW, [long]$c.WriteTransferCount)
                try {
                    $s = Get-Counter -Counter "\GPU Engine(pid_$($c.ProcessId)*engtype_VideoEncode)\Utilization Percentage" -ErrorAction Stop
                    $gpu += ($s.CounterSamples | Measure-Object CookedValue -Sum).Sum
                } catch { $gpu += $null }
            }
            Start-Sleep -Milliseconds 250
        }
        $p.WaitForExit(); $sw.Stop()
        $json = $null
        try { $json = (Get-Content -LiteralPath $outFile -Raw) | ConvertFrom-Json } catch { $json = $null }
        $nz = @($gpu | Where-Object { $_ -gt 0 }).Count
        $left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $childIds.ContainsKey($_.Id) })
        $info = [ordered]@{ seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); editor_peak_private_mib = [math]::Round($peakEdit / 1MB, 1); encoder_child_peak_private_mib = [math]::Round($peakChild / 1MB, 1)
            encoder_cpu_seconds = [math]::Round($cpuChild, 1); encoder_read_mib = [math]::Round($ioR / 1MB, 1); encoder_write_mib = [math]::Round($ioW / 1MB, 1)
            gpu_encode_samples = $gpu.Count; gpu_encode_nonzero = $nz; gpu_encode_max_percent = if ($gpu.Count) { [math]::Round((($gpu | Where-Object { $null -ne $_ } | Measure-Object -Maximum).Maximum), 1) } else { 0 }
            hardware_demonstrated = ($nz -ge 3); exit_code = $p.ExitCode; ok = $json.ok; output_bytes = if ($json.ok) { $json.files[0].bytes } else { -1 }; attempts = @($json.attempts).Count; processes_left = $left.Count }
        $pass = ($p.ExitCode -eq 0) -and $json.ok -and $left.Count -eq 0 -and ($peakEdit / 1MB) -lt 300
        Add-MfT15Result 'EXP-14' ($pass ? 'PASS' : 'FAIL') ("1080p60 60 s, 25 MB limit: " + (($info.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; ')) $info
    }
    if ($Group -eq 'Isolation') {
        # scan overhead: in-process versus media helper process (median of 3, the files are warm in the cache after the first read)
        $big = Join-Path $Root 'perf-results/task014/large/film_large.mp4'
        $targets = @($film, (Join-Path $media 'film5min.mp4'))
        if (Test-Path -LiteralPath $big) { $targets += $big }
        foreach ($t in $targets) {
            $rows = [ordered]@{}
            foreach ($mode in 'isolated', 'in-process') {
                $times = @()
                for ($i = 0; $i -lt 3; $i++) {
                    $extra = if ($mode -eq 'in-process') { @('--in-process') } else { @() }
                    $r = Invoke-MfT15Tool ($baseArgs + @('scan', '--input', $t) + $extra)
                    if ($r.code -ne 0) { $times += -1 } else { $times += [double]$r.json.timing_ms.scan }
                }
                $rows[$mode] = [math]::Round((($times | Sort-Object)[1]), 1)
            }
            $okScan = ($rows['isolated'] -gt 0) -and ($rows['in-process'] -gt 0)
            Add-MfT15Result 'ISO-OVERHEAD' ($okScan ? 'PASS' : 'FAIL') ("$(Split-Path -Leaf $t): scan median isolated=$($rows['isolated']) ms, in-process=$($rows['in-process']) ms") $rows
        }
        # fast save through the helper equals the in-process one, byte for byte
        $d = New-MfT15Dir 'iso-save'
        $a1 = Invoke-MfT15Tool ($baseArgs + @('save', '--input', $film, '--range', '2000-12000', '--accept-inexact', '--out-dir', $d, '--name', 'iso.mp4'))
        $a2 = Invoke-MfT15Tool ($baseArgs + @('save', '--input', $film, '--range', '2000-12000', '--accept-inexact', '--in-process', '--out-dir', $d, '--name', 'inproc.mp4'))
        $same = (Get-MfT15Hash (Join-Path $d 'iso.mp4')) -eq (Get-MfT15Hash (Join-Path $d 'inproc.mp4'))
        Add-MfT15Result 'ISO-SAVE' (($a1.json.ok -and $a2.json.ok -and $same) ? 'PASS' : 'FAIL') "fast save through the helper vs in-process: identical bytes=$same ($($a1.seconds)s vs $($a2.seconds)s)" $null
    }
}
finally {
    $full = (Resolve-Path -LiteralPath $work).Path
    $expected = Join-Path $Root 'perf-results/task015'
    if (-not $KeepOutputs -and $full.StartsWith($expected) -and (Split-Path -Leaf $full) -like 'out-*') { Remove-Item -LiteralPath $full -Recurse -Force }
    $doc = [ordered]@{ group = $Group; tool = $tool; tool_sha256 = (Get-MfT15Hash $tool); started_at = (Get-Date).ToString('o'); results = $results }
    ($doc | ConvertTo-Json -Depth 8) | Set-Content -LiteralPath $Out -Encoding utf8
}
$bad = @($results | Where-Object { $_.status -eq 'FAIL' }).Count
Write-Host "group $Group : $(@($results | Where-Object { $_.status -eq 'PASS' }).Count) PASS, $bad FAIL; result $Out"
exit ([int]($bad -gt 0))
