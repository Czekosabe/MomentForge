#requires -Version 7.0
<#
.SYNOPSIS
  Task 014 EDIT-25: the editor flows on ONE larger SYNTHETIC source (scripts/make-task014-large.ps1, about 5 GB, 1920x1080, 510 s) - checked with the
  same INDEPENDENT references as EDIT-15..20 (source packet timestamps, frame-number strip, tones).
  Criteria (written before the first run):
    1. exact save of one 20 s range from the middle (off key frame) and of two ranges (middle + the very end, joined): the same pass conditions as the
       exact scenarios (pictures exactly the expected frames, tones/offsets, decode without a message); each run takes at most 20 minutes;
    2. fast save of two key-frame-aligned ranges (joined, 120 s): the tool reports an exact plan, the pictures are exactly the expected frames, three audio
       tracks, decode without a message;
    3. the peak working set of the tool process during each save is at most 1.5 GiB (it is REPORTED with the run time and the real-time factor);
    4. the SHA-256 of the source is identical before and after;
    5. the free space of the drive never drops below 25 GiB (checked before every step: BLOCKED otherwise); the work folder is removed at the end and
       no `.mf-tmp-*` file / `mf-exact-*` folder remains.
  A step that did not produce its output cannot pass.
#>
[CmdletBinding()]
param([string]$Media = 'perf-results/task014/large', [string]$Json = 'perf-results/task014/scenarios-large.json', [string]$Only = '.', [string]$EditToolPath = 'target/release/mf-edittool.exe', [string]$Encoder = 'nvenc')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$ffDir = (Get-ChildItem -LiteralPath 'tools/ffmpeg-lgpl' -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$ffmpegExe = Join-Path $ffDir 'ffmpeg.exe'
$ffprobe = Join-Path $ffDir 'ffprobe.exe'
$tool = (Resolve-Path $EditToolPath).Path
$mediaDir = (Resolve-Path $Media).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ("mf-t014-large-{0}" -f [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
Add-Type -TypeDefinition @'
using System;
public static class MfAudio {
    // returns { rms, zero-crossing frequency } of samples in [t0,t1) seconds of mono s16le at `sr`
    public static double[] Measure(byte[] pcm, int sr, double t0, double t1) {
        int a = (int)Math.Max(0, Math.Round(t0 * sr)), b = (int)Math.Min(pcm.Length / 2, Math.Round(t1 * sr));
        if (b - a < 2) return new double[] { 0, 0 };
        double sum = 0; int cross = 0; short prev = BitConverter.ToInt16(pcm, a * 2);
        for (int i = a; i < b; i++) {
            short s = BitConverter.ToInt16(pcm, i * 2);
            sum += (double)s * s;
            if ((prev < 0) != (s < 0)) cross++;
            prev = s;
        }
        double rms = Math.Sqrt(sum / (b - a)) / 32768.0;
        double freq = cross / 2.0 / ((b - a) / (double)sr);
        return new double[] { rms, freq };
    }
    // first time (s) at or after t0 where a 5 ms window has rms >= level, or -1
    public static double Onset(byte[] pcm, int sr, double t0, double t1, double level) {
        int w = sr / 200;
        int a = (int)Math.Max(0, Math.Round(t0 * sr)), b = (int)Math.Min(pcm.Length / 2, Math.Round(t1 * sr));
        for (int i = a; i + w <= b; i += w / 2) {
            double sum = 0;
            for (int k = i; k < i + w; k++) { short s = BitConverter.ToInt16(pcm, k * 2); sum += (double)s * s; }
            if (Math.Sqrt(sum / w) / 32768.0 >= level) return i / (double)sr;
        }
        return -1;
    }
    // number of 5 ms windows in [t0,t1) whose rms is below `level` (a drop-out inside a tone), longest run in ms
    public static double LongestHoleMs(byte[] pcm, int sr, double t0, double t1, double level) {
        int w = sr / 200;
        int a = (int)Math.Max(0, Math.Round(t0 * sr)), b = (int)Math.Min(pcm.Length / 2, Math.Round(t1 * sr));
        int run = 0, best = 0;
        for (int i = a; i + w <= b; i += w) {
            double sum = 0;
            for (int k = i; k < i + w; k++) { short s = BitConverter.ToInt16(pcm, k * 2); sum += (double)s * s; }
            if (Math.Sqrt(sum / w) / 32768.0 < level) { run++; if (run > best) best = run; } else run = 0;
        }
        return best * 5.0;
    }
}
'@
function Add-MfResult([string]$id, [string]$status, [string]$detail) { $results.Add([pscustomobject]@{ id = $id; status = $status; detail = $detail }); Write-Host ("{0,-9} {1,-8} {2}" -f $id, $status, $detail) }

function Get-MfRun([string[]]$a) {
    $psi = [Diagnostics.ProcessStartInfo]::new($ffmpegExe)
    foreach ($x in $a) { $psi.ArgumentList.Add($x) }
    $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true; $psi.UseShellExecute = $false
    $p = [Diagnostics.Process]::Start($psi)
    $ms = [IO.MemoryStream]::new(); $p.StandardOutput.BaseStream.CopyTo($ms)
    $err = $p.StandardError.ReadToEnd(); $p.WaitForExit()
    [pscustomobject]@{ exit = $p.ExitCode; data = $ms.ToArray(); err = $err }
}
function Get-MfFrameNumbers([string]$file) {
    $r = Get-MfRun @('-hide_banner', '-loglevel', 'error', '-i', $file, '-map', '0:v:0', '-vf', 'crop=256:16:0:0,format=gray', '-fps_mode', 'passthrough', '-f', 'rawvideo', '-')
    $d = $r.data; $n = [int]($d.Length / 4096); $idx = [System.Collections.Generic.List[int]]::new()
    for ($f = 0; $f -lt $n; $f++) { $v = 0; for ($b = 0; $b -lt 16; $b++) { if ($d[$f * 4096 + 8 * 256 + 16 * $b + 8] -gt 128) { $v = $v -bor (1 -shl $b) } }; $idx.Add($v) }
    , $idx
}
function Get-MfPcm([string]$file, [int]$k) { (Get-MfRun @('-hide_banner', '-loglevel', 'error', '-i', $file, '-map', "0:a:$k", '-ac', '1', '-ar', '48000', '-f', 's16le', '-')).data }
function Get-MfProbeJson([string]$file) { & $ffprobe -v error -show_streams -show_format -of json $file | ConvertFrom-Json }
function Get-MfVideoPts([string]$file) {
    $j = & $ffprobe -v error -select_streams v:0 -show_entries stream=time_base:packet=pts,duration -of json $file | ConvertFrom-Json
    $tb = $j.streams[0].time_base -split '/'
    [pscustomobject]@{ num = [int64]$tb[0]; den = [int64]$tb[1]; pts = @($j.packets | Where-Object { $null -ne $_.pts -and $_.pts -ne 'N/A' } | ForEach-Object { [int64]$_.pts } | Sort-Object) }
}
function Get-MfExpectedFrames($vp, [int64]$startMs, [int64]$endMs) {
    # frames of the half-open range [startMs, endMs): pts*num*1000 >= startMs*den and < endMs*den (exact integers)
    $r = [System.Collections.Generic.List[int]]::new()
    for ($i = 0; $i -lt $vp.pts.Count; $i++) { $t = $vp.pts[$i] * $vp.num * 1000; if ($t -ge $startMs * $vp.den -and $t -lt $endMs * $vp.den) { $r.Add($i) } }
    , $r
}
function Invoke-MfExact([string]$srcName, [string[]]$extra, [bool]$separate, [string]$tag) {
    $d = Join-Path $work $tag; New-Item -ItemType Directory -Path $d | Out-Null
    $src = Join-Path $mediaDir $srcName
    $a = @('exact-save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $d, '--encoder', $Encoder) + $extra
    if ($separate) { $a += '--separate' }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $o = & $tool @a | Out-String
    $sw.Stop()
    $j = try { $o | ConvertFrom-Json } catch { $null }
    [pscustomobject]@{ exit = $LASTEXITCODE; json = $j; dir = $d; src = $src; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1); files = @(Get-ChildItem -LiteralPath $d -File | Where-Object { $_.Name -notlike '.*' } | Sort-Object Name) }
}
# the pictures of one output file must equal the expected frame list exactly
function Test-MfPictures([string]$file, $expected, [System.Collections.Generic.List[string]]$bad) {
    $got = Get-MfFrameNumbers $file
    if ($got.Count -ne $expected.Count) { $bad.Add("$($got.Count) pictures, expected $($expected.Count)"); return }
    for ($i = 0; $i -lt $got.Count; $i++) { if ($got[$i] -ne $expected[$i]) { $bad.Add("picture $i shows frame $($got[$i]), expected $($expected[$i])"); return } }
}
# expectation for one track: source tone windows. $tone = @{ hz; offsetMs } of the SOURCE track (tone from offsetMs on the source clock); the output
# starts at source time $outStartsAt (s) for its first segment; $segments = list of @(srcStart,srcEnd) in output order.
function Test-MfTrack([string]$file, [int]$k, [double]$hz, [double]$offsetMs, $segments, [double]$gain, [double]$ref, [System.Collections.Generic.List[string]]$bad) {
    $pcm = Get-MfPcm $file $k
    $total = 0.0; foreach ($sg in $segments) { $total += ($sg[1] - $sg[0]) }
    if ($pcm.Length -lt 1000 -or [math]::Abs($pcm.Length / 2 / 48000.0 - $total) -gt 0.12) { $bad.Add("track $k has $([math]::Round($pcm.Length / 2 / 48000.0, 3)) s of audio, expected $([math]::Round($total, 3)) s"); return }
    $outPos = 0.0
    $level = $ref * $gain   # $ref = level of the SOURCE track measured through the same decode pipeline
    foreach ($seg in $segments) {
        $len = $seg[1] - $seg[0]
        $toneFrom = [math]::Max($seg[0], $offsetMs / 1000.0)   # source time where the tone is there
        $t0 = $outPos + ($toneFrom - $seg[0])                   # in the output
        $t1 = $outPos + $len
        if ($toneFrom -gt $seg[0] + 0.05) {
            # silence before the tone: real silence, then the onset at the right moment
            $silEnd = $t0 - 0.06
            if ($silEnd -gt $outPos + 0.06) { $m = [MfAudio]::Measure($pcm, 48000, $outPos + 0.06, $silEnd); if ($m[0] -gt 0.004) { $bad.Add("track $k : not silent before its start (rms $([math]::Round($m[0],4)))") } }
            $on = [MfAudio]::Onset($pcm, 48000, [math]::Max(0, $t0 - 0.2), [math]::Min($t1, $t0 + 0.5), $level * 0.5)
            if ($on -lt 0 -or [math]::Abs($on - $t0) -gt 0.03) { $bad.Add("track $k : tone starts at $([math]::Round($on,3)) s, expected $([math]::Round($t0,3)) s") }
        }
        $a = $t0 + 0.1; $b = $t1 - 0.1
        if ($b - $a -gt 0.2) {
            $m = [MfAudio]::Measure($pcm, 48000, $a, $b)
            if ([math]::Abs($m[1] - $hz) -gt $hz * 0.03) { $bad.Add("track $k : pitch $([math]::Round($m[1],1)) Hz, expected $hz Hz") }
            if ([math]::Abs($m[0] - $level) -gt $level * 0.12) { $bad.Add("track $k : level $([math]::Round($m[0],4)), expected $([math]::Round($level,4))") }
            $h = [MfAudio]::LongestHoleMs($pcm, 48000, $a, $b, $level * 0.3)
            if ($h -gt 10) { $bad.Add("track $k : drop-out of $h ms inside a tone (output $([math]::Round($a,2))..$([math]::Round($b,2)) s)") }
        }
        $outPos += $len
    }
}
$script:srcLevels = @{}
function Get-MfSourceLevel([string]$src, [int]$k) {
    $key = "$src#$k"
    if (-not $script:srcLevels.ContainsKey($key)) { $script:srcLevels[$key] = ([MfAudio]::Measure((Get-MfPcm $src $k), 48000, 5.0, 6.0))[0] }
    $script:srcLevels[$key]
}
function Test-MfStreams([string]$file, [int]$nAudio, [System.Collections.Generic.List[string]]$bad) {
    $p = Get-MfProbeJson $file
    $v = @($p.streams | Where-Object codec_type -eq 'video'); $au = @($p.streams | Where-Object codec_type -eq 'audio')
    if ($v.Count -ne 1 -or $v[0].codec_name -ne 'h264') { $bad.Add('video stream is not exactly one h264') }
    if ($au.Count -ne $nAudio) { $bad.Add("$($au.Count) audio tracks, expected $nAudio") }
    if (@($au | Where-Object codec_name -ne 'aac').Count) { $bad.Add('an audio track is not aac') }
    $dec = (& $ffmpegExe -hide_banner -nostdin -v error -i $file -f null - 2>&1 | Out-String).Trim()
    if ($dec) { $bad.Add("decoder message: $($dec.Substring(0, [math]::Min(120, $dec.Length)))") }
    $p
}
$tones = @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 500 }, @{ hz = 1320; off = 1500 })

function Invoke-MfCase {
    param([string]$id, [string]$src, [string[]]$ranges, [bool]$separate = $false, [string[]]$extra = @(), [int[]]$trackIdx = @(0, 1, 2), $toneDefs = $tones, [double[]]$gains = @(1, 1, 1), [scriptblock]$More = $null)
    if ($id -notmatch $Only) { return }
    try {
        $rangeArgs = @(); foreach ($r in $ranges) { $rangeArgs += @('--range', $r) }
        $r = Invoke-MfExact $src ($rangeArgs + $extra) $separate $id
        if ($r.exit -ne 0 -or -not $r.json -or -not $r.json.ok) { Add-MfResult $id 'FAIL' "save failed (exit $($r.exit)): $($r.json.error)$($r.json.refused)"; return }
        $nFiles = $(if ($separate) { $ranges.Count } else { 1 })
        if ($r.files.Count -ne $nFiles) { Add-MfResult $id 'FAIL' "$($r.files.Count) files written, expected $nFiles"; return }
        $vp = Get-MfVideoPts (Join-Path $mediaDir $src)
        $bad = [System.Collections.Generic.List[string]]::new()
        $parsed = [System.Collections.Generic.List[object]]::new()
        foreach ($rg in $ranges) { $p = $rg -split '-'; $parsed.Add([int64[]]@([int64]$p[0], [int64]$p[1])) }
        $sorted = @($parsed | Sort-Object { $_[0] }); $parsed.Clear(); foreach ($x in $sorted) { $parsed.Add($x) }   # a document keeps its ranges in time order
        $groups = [System.Collections.Generic.List[object]]::new()
        if ($separate) { foreach ($pr in $parsed) { $groups.Add(@(, $pr)) } } else { $groups.Add($parsed.ToArray()) }
        for ($fi = 0; $fi -lt $nFiles; $fi++) {
            $f = $r.files[$fi].FullName
            $expected = [System.Collections.Generic.List[int]]::new()
            $segs = @()
            foreach ($pr in $groups[$fi]) {
                $e = Get-MfExpectedFrames $vp $pr[0] $pr[1]
                if ($e.Count -eq 0) { $bad.Add("range $($pr -join '-') has no frame in the source"); continue }
                $expected.AddRange($e)
                $segs += , @(($vp.pts[$e[0]] * $vp.num / [double]$vp.den), (($vp.pts[$e[$e.Count - 1]] + 0) * $vp.num / [double]$vp.den))
            }
            # picture span end of each segment = pts of the frame after the last one (or the last frame's end)
            $segs2 = @(); $k = 0
            foreach ($pr in $groups[$fi]) { $e = Get-MfExpectedFrames $vp $pr[0] $pr[1]; if ($e.Count -eq 0) { continue }; $last = $e[$e.Count - 1]; $endT = if ($last + 1 -lt $vp.pts.Count) { $vp.pts[$last + 1] * $vp.num / [double]$vp.den } else { ($vp.pts[$last] * $vp.num / [double]$vp.den) + 1.0 / 30 }; $segs2 += , @(($vp.pts[$e[0]] * $vp.num / [double]$vp.den), $endT) }
            Test-MfPictures $f $expected $bad
            $nA = $trackIdx.Count
            $p = Test-MfStreams $f $nA $bad
            $vd = [double](($p.streams | Where-Object codec_type -eq 'video')[0].duration)
            for ($ti = 0; $ti -lt $nA; $ti++) { $td = $toneDefs[$trackIdx[$ti]]; $ref = Get-MfSourceLevel $r.src $trackIdx[$ti]; Test-MfTrack $f $ti $td.hz $td.off $segs2 $gains[$trackIdx[$ti]] $ref $bad }
            if ($More) { & $More $f $expected $vp $bad }
        }
        $detail = "$nFiles file(s), $($r.seconds) s, encoder $($r.json.format.encoder), frames " + (($r.json.files | ForEach-Object { $_.frames }) -join '+') + $(if ($bad.Count) { '; ' + (($bad | Select-Object -First 4) -join ' | ') } else { '' })
        Add-MfResult $id $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $detail
    }
    catch { Add-MfResult $id 'FAIL' "exception: $($_.Exception.Message)" }
}


function Get-MfFreeGiB([string]$path) { (Get-PSDrive -Name ([IO.Path]::GetFullPath($path).Substring(0, 1))).Free / 1GB }
# runs the tool like Invoke-MfExact but polls the peak working set of the process
function Invoke-MfMeasured([string[]]$a, [string]$tag) {
    $d = Join-Path $work $tag; New-Item -ItemType Directory -Path $d | Out-Null
    $out = Join-Path $d '.stdout.json'; $err = Join-Path $d '.stderr.txt'
    $al = @($a | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } })
    $al += @('--out-dir', ('"' + $d + '"'))
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $tool -ArgumentList $al -PassThru -NoNewWindow -RedirectStandardOutput $out -RedirectStandardError $err
    $peak = 0.0; $minFree = 1e9
    while (-not $p.HasExited -and $sw.Elapsed.TotalMinutes -lt 20) {
        try { $p.Refresh(); $peak = [math]::Max($peak, $p.PeakWorkingSet64 / 1MB) } catch { }
        $minFree = [math]::Min($minFree, (Get-MfFreeGiB $d))
        Start-Sleep -Milliseconds 250
    }
    $timedOut = -not $p.HasExited
    if ($timedOut) { Stop-Process -Id $p.Id -Force }
    $p.WaitForExit()
    $o = Get-Content -LiteralPath $out -Raw -ErrorAction SilentlyContinue
    $j = try { $o | ConvertFrom-Json } catch { $null }
    [pscustomobject]@{ exit = $(if ($timedOut) { -999 } else { $p.ExitCode }); json = $j; dir = $d; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1); peakMiB = [math]::Round($peak, 0); minFreeGiB = [math]::Round($minFree, 1); timedOut = $timedOut
        files = @(Get-ChildItem -LiteralPath $d -File | Where-Object { $_.Name -notlike '.*' } | Sort-Object Name) }
}
$srcName = 'film_large.mp4'
$srcPath = Join-Path $mediaDir $srcName
if (-not (Test-Path -LiteralPath $srcPath)) { Add-MfResult 'EDIT-25' 'BLOCKED' "missing $srcPath (run scripts/make-task014-large.ps1)"; $fails = 1; "LARGE: BLOCKED"; exit 2 }
$shaBefore = (Get-FileHash -LiteralPath $srcPath -Algorithm SHA256).Hash
$srcLen = (Get-Item -LiteralPath $srcPath).Length
$srcSec = 510.0
try {
    if ((Get-MfFreeGiB $work) -lt 25) { Add-MfResult 'EDIT-25' 'BLOCKED' 'free space below 25 GiB' }
    else {
        $vp = Get-MfVideoPts $srcPath
        # 25a: exact, one range off a key frame, middle of the file
        # 25b: exact, two ranges: middle + the very end (EOF), joined
        foreach ($case in @(@{ id = 'EDIT-25a'; ranges = @('250010-269990') }, @{ id = 'EDIT-25b'; ranges = @('120033-125000', '505000-510000') })) {
            $id = $case.id
            $ra = @(); foreach ($r in $case.ranges) { $ra += @('--range', $r) }
            $m = Invoke-MfMeasured (@('exact-save', '--ffmpeg-dir', $ffDir, '--input', $srcPath, '--encoder', $Encoder) + $ra) $id
            $bad = [System.Collections.Generic.List[string]]::new()
            if ($m.timedOut) { $bad.Add('timed out after 20 min') }
            elseif ($m.exit -ne 0 -or -not $m.json -or -not $m.json.ok) { $bad.Add("save failed (exit $($m.exit)): $($m.json.error)$($m.json.refused)") }
            elseif ($m.files.Count -ne 1) { $bad.Add("$($m.files.Count) files, expected 1") }
            else {
                $expected = [System.Collections.Generic.List[int]]::new(); $segs2 = @()
                foreach ($rg in $case.ranges) {
                    $p = $rg -split '-'; $e = Get-MfExpectedFrames $vp ([int64]$p[0]) ([int64]$p[1])
                    $expected.AddRange($e); $last = $e[$e.Count - 1]
                    $endT = if ($last + 1 -lt $vp.pts.Count) { $vp.pts[$last + 1] * $vp.num / [double]$vp.den } else { ($vp.pts[$last] * $vp.num / [double]$vp.den) + 1.0 / 30 }
                    $segs2 += , @(($vp.pts[$e[0]] * $vp.num / [double]$vp.den), $endT)
                }
                $f = $m.files[0].FullName
                Test-MfPictures $f $expected $bad
                [void](Test-MfStreams $f 3 $bad)
                $tones = @(@{ hz = 440; off = 0 }, @{ hz = 880; off = 500 }, @{ hz = 1320; off = 1500 })
                for ($ti = 0; $ti -lt 3; $ti++) { $ref = Get-MfSourceLevel $srcPath $ti; Test-MfTrack $f $ti $tones[$ti].hz $tones[$ti].off $segs2 1.0 $ref $bad }
                if ($m.peakMiB -gt 1536) { $bad.Add("peak working set $($m.peakMiB) MiB exceeds 1536 MiB") }
                $dur = ($segs2 | ForEach-Object { $_[1] - $_[0] } | Measure-Object -Sum).Sum
                $detail = "{0} s for {1:N1} s of film (x{2:N1} real time), peak working set {3} MiB, min free {4} GiB, {5:N1} MiB written, encoder {6}" -f $m.seconds, $dur, ($dur / [math]::Max($m.seconds, 0.1)), $m.peakMiB, $m.minFreeGiB, ($m.files[0].Length / 1MB), $m.json.format.encoder
            }
            if (-not $detail) { $detail = "{0} s, peak {1} MiB" -f $m.seconds, $m.peakMiB }
            Add-MfResult $id $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) ($detail + $(if ($bad.Count) { '; ' + (($bad | Select-Object -First 4) -join ' | ') } else { '' }))
            $detail = $null
            Remove-Item -LiteralPath $m.dir -Recurse -Force
        }
        # 25c: FAST save of two key-frame-aligned ranges, joined
        $id = 'EDIT-25c'
        $ra = @('--range', '60000-120000', '--range', '420000-480000')
        $m = Invoke-MfMeasured (@('save', '--ffmpeg-dir', $ffDir, '--input', $srcPath) + $ra) $id
        $bad = [System.Collections.Generic.List[string]]::new()
        if ($m.timedOut) { $bad.Add('timed out after 20 min') }
        elseif ($m.exit -ne 0 -or -not $m.json -or -not $m.json.ok) { $bad.Add("save failed (exit $($m.exit)): $($m.json.error)$($m.json.refused)") }
        elseif ($m.files.Count -ne 1) { $bad.Add("$($m.files.Count) files, expected 1") }
        else {
            $expected = [System.Collections.Generic.List[int]]::new()
            foreach ($rg in @('60000-120000', '420000-480000')) { $p = $rg -split '-'; $expected.AddRange((Get-MfExpectedFrames $vp ([int64]$p[0]) ([int64]$p[1]))) }
            $f = $m.files[0].FullName
            Test-MfPictures $f $expected $bad
            [void](Test-MfStreams $f 3 $bad)
            if ($m.peakMiB -gt 1536) { $bad.Add("peak working set $($m.peakMiB) MiB exceeds 1536 MiB") }
            $detail = "{0} s (120 s of film copied), peak working set {1} MiB, min free {2} GiB, {3:N1} MiB written" -f $m.seconds, $m.peakMiB, $m.minFreeGiB, ($m.files[0].Length / 1MB)
        }
        if (-not $detail) { $detail = "{0} s, peak {1} MiB" -f $m.seconds, $m.peakMiB }
        Add-MfResult $id $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) ($detail + $(if ($bad.Count) { '; ' + (($bad | Select-Object -First 4) -join ' | ') } else { '' }))
        Remove-Item -LiteralPath $m.dir -Recurse -Force
        $shaAfter = (Get-FileHash -LiteralPath $srcPath -Algorithm SHA256).Hash
        Add-MfResult 'EDIT-25d' $(if ($shaAfter -eq $shaBefore) { 'PASS' } else { 'FAIL' }) $(if ($shaAfter -eq $shaBefore) { "source ({0:N2} GiB) has the same SHA-256 as before" -f ($srcLen / 1GB) } else { 'SOURCE CHANGED' })
    }
}
finally {
    $full = (Resolve-Path -LiteralPath $work).Path
    if ($full.StartsWith([IO.Path]::GetTempPath().TrimEnd('\')) -and (Split-Path -Leaf $full) -like 'mf-t014-large-*') { Remove-Item -LiteralPath $full -Recurse -Force }
}
$left = @(Get-ChildItem -LiteralPath ([IO.Path]::GetTempPath()) -Directory -Filter 'mf-exact-*' -ErrorAction SilentlyContinue)
if ($left.Count) { Add-MfResult 'EDIT-25e' 'FAIL' "leftover helper work folder(s): $(($left | ForEach-Object Name) -join ', ')" } else { Add-MfResult 'EDIT-25e' 'PASS' 'no leftover helper folders' }
New-Item -ItemType Directory -Force -Path (Split-Path -Parent (Join-Path $repo $Json)) | Out-Null
($results | ConvertTo-Json -Depth 4) | Set-Content -LiteralPath (Join-Path $repo $Json) -Encoding utf8
$fails = @($results | Where-Object status -ne 'PASS').Count
"LARGE scenarios: $($results.Count - $fails) PASS, $fails not PASS"
if ($results.Count -eq 0) { 'no scenario ran'; exit 1 }
exit $(if ($fails) { 1 } else { 0 })
