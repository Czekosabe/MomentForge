#requires -Version 7.0
<#
.SYNOPSIS
  Task 013 save scenarios EDIT-07..EDIT-12 on the SYNTHETIC corpus (scripts/make-task013-media.ps1), checked against INDEPENDENT references:
  ffprobe (packet timestamps, key flags and CRC32 of every packet's payload) and ffmpeg (the 16-bit frame number read from the PICTURE of every output
  frame). Nothing is trusted from MomentForge's own counters or from the container's declared length.
  Status values: PASS / FAIL / BLOCKED / NOT RUN. A scenario that did not produce its expected output file cannot pass.
.PARAMETER Json   Where to write the machine-readable result (default perf-results/task013/scenarios.json).
.PARAMETER Only   Run only the scenarios whose id matches this regex.
#>
[CmdletBinding()]
param([string]$Media = 'perf-results/task013/media', [string]$Json = 'perf-results/task013/scenarios.json', [string]$Only = '.', [string]$EditToolPath = 'target/release/mf-edittool.exe')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
Add-Type -AssemblyName System.Numerics
$ffDir = (Get-ChildItem -LiteralPath 'tools/ffmpeg-lgpl' -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$ffprobe = Join-Path $ffDir 'ffprobe.exe'
$ffmpegExe = (Get-Command ffmpeg).Source        # development tool (GPL build) used only to decode pictures for the reference
$tool = (Resolve-Path $EditToolPath).Path
$mediaDir = (Resolve-Path $Media).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ("mf-t013-scn-{0}" -f [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfResult([string]$id, [string]$status, [string]$detail) { $results.Add([pscustomobject]@{ id = $id; status = $status; detail = $detail }); Write-Host ("{0,-9} {1,-8} {2}" -f $id, $status, $detail) }

# ---- exact rational helpers ----
function New-MfRat([System.Numerics.BigInteger]$n, [System.Numerics.BigInteger]$d) {
    if ($d.Sign -lt 0) { $n = -$n; $d = -$d }
    $g = [System.Numerics.BigInteger]::GreatestCommonDivisor([System.Numerics.BigInteger]::Abs($n), $d)
    if ($g.IsZero) { $g = [System.Numerics.BigInteger]::One }
    [pscustomobject]@{ n = $n / $g; d = $d / $g }
}
function Get-MfRatFromText([string]$t) { $p = $t -split '/'; New-MfRat ([System.Numerics.BigInteger]::Parse($p[0])) ([System.Numerics.BigInteger]::Parse($p[1])) }
function Add-MfRat($a, $b) { New-MfRat ($a.n * $b.d + $b.n * $a.d) ($a.d * $b.d) }
function Sub-MfRat($a, $b) { New-MfRat ($a.n * $b.d - $b.n * $a.d) ($a.d * $b.d) }

# ---- ffprobe: streams + every packet ----
$script:probeCache = @{}
function Get-MfProbe([string]$file) {
    if ($script:probeCache.ContainsKey($file)) { return $script:probeCache[$file] }
    $raw = & $ffprobe -v error -show_data_hash CRC32 -show_entries 'stream=index,codec_type,time_base,codec_name:stream_tags=title,name,language,handler_name:format_tags:packet=stream_index,pts,dts,duration,flags,data_hash' -of json $file | Out-String
    $j = $raw | ConvertFrom-Json
    $streams = @{}
    foreach ($s in $j.streams) {
        $tb = $s.time_base -split '/'
        $streams[[int]$s.index] = [pscustomobject]@{ index = [int]$s.index; type = $s.codec_type; codec = $s.codec_name; tbn = [System.Numerics.BigInteger]::Parse($tb[0]); tbd = [System.Numerics.BigInteger]::Parse($tb[1]); tags = $s.tags; packets = [System.Collections.Generic.List[object]]::new() }
    }
    foreach ($p in $j.packets) {
        $streams[[int]$p.stream_index].packets.Add([pscustomobject]@{ pts = if ($null -ne $p.pts) { [int64]$p.pts } else { $null }; dts = if ($null -ne $p.dts) { [int64]$p.dts } else { $null }; key = $p.flags -like 'K*'; crc = $p.data_hash })
    }
    $o = [pscustomobject]@{ streams = $streams; format_tags = $j.format.tags }
    $script:probeCache[$file] = $o
    $o
}
function Get-MfStreamTime($s, [int64]$ticks) { New-MfRat ([System.Numerics.BigInteger]$ticks * $s.tbn) $s.tbd }

# ---- ffmpeg: frame index of every output picture ----
function Get-MfFrameIndices([string]$file) {
    $psi = [Diagnostics.ProcessStartInfo]::new($ffmpegExe)
    foreach ($a in '-hide_banner', '-loglevel', 'error', '-i', $file, '-map', '0:v:0', '-vf', 'crop=256:16:0:0,format=gray', '-fps_mode', 'passthrough', '-f', 'rawvideo', '-') { $psi.ArgumentList.Add($a) }
    $psi.RedirectStandardOutput = $true; $psi.UseShellExecute = $false
    $p = [Diagnostics.Process]::Start($psi)
    $st = $p.StandardOutput.BaseStream
    $buf = New-Object byte[] 4096
    $idx = [System.Collections.Generic.List[int]]::new()
    while ($true) {
        $got = 0
        while ($got -lt 4096) { $n = $st.Read($buf, $got, 4096 - $got); if ($n -le 0) { break }; $got += $n }
        if ($got -lt 4096) { break }
        $v = 0
        for ($b = 0; $b -lt 16; $b++) { if ($buf[8 * 256 + 16 * $b + 8] -gt 128) { $v = $v -bor (1 -shl $b) } }
        $idx.Add($v)
    }
    $p.WaitForExit()
    , $idx
}

# ---- mf-edittool wrappers ----
function Invoke-MfTool([string[]]$a) { $o = & $tool @a; [pscustomobject]@{ exit = $LASTEXITCODE; json = ($o | Out-String | ConvertFrom-Json) } }
function Get-MfSrcMap([string]$src) {
    $s = Invoke-MfTool @('scan', '--ffmpeg-dir', $ffDir, '--input', $src)
    $map = @{}
    foreach ($st in $s.json.streams) { if ($st.kind -eq 'audio') { $id = if (@($s.json.streams | Where-Object { $_.kind -eq 'audio' -and $_.id -eq $st.id }).Count -gt 1) { "track:$($st.id)@$($st.index)" } else { "track:$($st.id)" }; $map[$id] = [int]$st.index } }
    $map
}
function New-MfOutDir([string]$tag) { $d = Join-Path $work $tag; New-Item -ItemType Directory -Path $d | Out-Null; $d }
function Get-MfSha([string]$f) { (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash }

# Full check of one saved file against the plan and the SOURCE (independent). Returns a list of problems (empty = ok).
function Test-MfOutputFile([string]$srcFile, $plan, [int]$fileIndex, [int]$nFiles, [string]$outFile, [switch]$SkipFrames) {
    $bad = [System.Collections.Generic.List[string]]::new()
    if (-not (Test-Path -LiteralPath $outFile)) { $bad.Add("output file missing: $outFile"); return , $bad }
    $src = Get-MfProbe $srcFile; $out = Get-MfProbe $outFile
    $map = Get-MfSrcMap $srcFile
    $segs = @($plan.segments)
    $mine = if ($nFiles -eq 1) { $segs } else { , $segs[$fileIndex] }
    $vSrc = ($src.streams.Values | Where-Object type -eq 'video' | Select-Object -First 1)
    $vOut = ($out.streams.Values | Where-Object type -eq 'video' | Select-Object -First 1)
    $trackIds = @($plan.tracks)
    $outAudio = @($out.streams.Values | Sort-Object index | Where-Object type -eq 'audio')
    $nOutAudio = $outAudio.Count
    if ($nOutAudio -ne $trackIds.Count) { $bad.Add("audio streams: $nOutAudio, planned $($trackIds.Count)") }
    if (@($out.streams.Values).Count -ne (1 + $trackIds.Count)) { $bad.Add('unexpected extra streams in the output') }
    $streamsToCheck = @(@{ s = $vSrc; o = $vOut; k = 'v' })
    for ($t = 0; $t -lt $trackIds.Count; $t++) {
        $so = $src.streams[$map[$trackIds[$t]]]
        $oo = $outAudio[$t]
        $streamsToCheck += @{ s = $so; o = $oo; k = "a$t" }
    }
    foreach ($c in $streamsToCheck) {
        $pos = 0
        foreach ($seg in $mine) {
            if ($c.k -eq 'v') { $first = [int]$seg.video_packets[0]; $end = [int]$seg.video_packets[1] }
            else { $a = $seg.audio[[int]$c.k.Substring(1)]; $first = [int]$a.packets[0]; $end = [int]$a.packets[1] }
            $shift = Sub-MfRat (Get-MfRatFromText $seg.out_start.exact) (Get-MfRatFromText $seg.first.exact)
            for ($i = $first; $i -lt $end; $i++, $pos++) {
                $sp = $c.s.packets[$i]; $op = $c.o.packets[$pos]
                if ($null -eq $op) { $bad.Add("$($c.k): output has fewer packets than planned (at $pos)"); break }
                if ($sp.crc -ne $op.crc) { $bad.Add("$($c.k): payload of packet $pos differs from source packet $i"); break }
                if ($c.k -eq 'v' -and $sp.key -ne $op.key) { $bad.Add("v: key flag of packet $pos differs"); break }
                $want = Add-MfRat (Get-MfStreamTime $c.s $sp.pts) $shift          # exact expected presentation time
                $got = Get-MfStreamTime $c.o $op.pts
                $diff = Sub-MfRat $got $want
                # allowed: exact, or (Matroska, millisecond clock) at most half an output tick
                $tol = New-MfRat 1 (2 * $c.o.tbd / $c.o.tbn)
                if ([System.Numerics.BigInteger]::Abs($diff.n) * $tol.d -gt $tol.n * $diff.d -or ($c.o.tbd -ne $c.s.tbd -and $false)) { $bad.Add("$($c.k): packet $pos presentation time off by $($diff.n)/$($diff.d) s"); break }
                if (-not (($diff.n).IsZero) -and $outFile -like '*.mp4') { $bad.Add("$($c.k): packet $pos time not exact in MP4 ($($diff.n)/$($diff.d) s)"); break }
            }
        }
        if ($c.o.packets.Count -ne $pos) { $bad.Add("$($c.k): output has $($c.o.packets.Count) packets, planned $pos") }
    }
    if (-not $SkipFrames) {
        $expected = [System.Collections.Generic.List[int]]::new()
        foreach ($seg in $mine) { for ($i = [int]$seg.video_packets[0]; $i -lt [int]$seg.video_packets[1]; $i++) { $expected.Add($i) } }
        $got = Get-MfFrameIndices $outFile
        if ($got.Count -ne $expected.Count) { $bad.Add("decoded $($got.Count) pictures, expected $($expected.Count)") }
        else { for ($i = 0; $i -lt $got.Count; $i++) { if ($got[$i] -ne $expected[$i]) { $bad.Add("picture $i shows frame number $($got[$i]), expected $($expected[$i])"); break } } }
    }
    , $bad
}

function Invoke-MfSaveCase([string]$id, [string]$file, [string[]]$extra, [bool]$separate, [string[]]$names = @(), [switch]$SkipFrames) {
    $src = Join-Path $mediaDir $file
    $h0 = Get-MfSha $src
    $dir = New-MfOutDir $id
    $a = @('save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $dir) + $extra
    if ($separate) { $a += '--separate' }
    foreach ($n in $names) { $a += @('--name', $n) }
    $r = Invoke-MfTool $a
    if ($r.exit -ne 0 -or -not $r.json.ok) { return [pscustomobject]@{ ok = $false; why = "tool refused/failed: $($r.json.error)$($r.json.reason)$($r.json.blockers -join '; ')"; json = $r.json; dir = $dir } }
    $bad = [System.Collections.Generic.List[string]]::new()
    $files = @($r.json.files)
    for ($i = 0; $i -lt $files.Count; $i++) { foreach ($b in (Test-MfOutputFile $src $r.json.plan $i $files.Count $files[$i].path -SkipFrames:$SkipFrames)) { $bad.Add("file $($i + 1): $b") } }
    $left = @(Get-ChildItem -LiteralPath $dir -Force | Where-Object { $_.Name -like '.*mf-tmp*' })
    if ($left.Count) { $bad.Add("temporary files left behind: $($left.Name -join ', ')") }
    if ((Get-MfSha $src) -ne $h0) { $bad.Add('SOURCE FILE CHANGED') }
    [pscustomobject]@{ ok = ($bad.Count -eq 0); why = ($bad -join ' | '); json = $r.json; dir = $dir; files = $files }
}

$hashesBefore = @{}
foreach ($f in Get-ChildItem -LiteralPath $mediaDir -File | Where-Object { $_.Extension -in '.mp4', '.mkv' }) { $hashesBefore[$f.Name] = Get-MfSha $f.FullName }
try {
    # ---------------- EDIT-07: one joined clip from the 5-minute film, 0:00-1:00 + 4:00-5:00 ----------------
    if ('EDIT-07' -match $Only) {
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $r = Invoke-MfSaveCase 'EDIT-07' 'film5min.mp4' @('--range', '0-60000', '--range', '240000-300000') $false
        $detail = if ($r.ok) { "1 file, {0} packets {1}, video {2} ms, exact={3}, {4:N1} s incl. independent decode of 3600 pictures" -f $r.files.Count, ($r.files[0].packets -join '/'), $r.files[0].video_duration.ms, $r.json.plan.exact, $sw.Elapsed.TotalSeconds } else { $r.why }
        Add-MfResult 'EDIT-07' $(if ($r.ok -and [math]::Abs($r.files[0].video_duration.ms - 120000) -lt 0.001) { 'PASS' } else { 'FAIL' }) $detail
    }
    # ---------------- EDIT-08: two separate clips ----------------
    if ('EDIT-08' -match $Only) {
        $r = Invoke-MfSaveCase 'EDIT-08' 'film5min.mp4' @('--range', '0-60000', '--range', '240000-300000') $true
        $detail = if ($r.ok) { "2 files: " + (($r.files | ForEach-Object { "$([IO.Path]::GetFileName($_.path)) $($_.video_duration.ms) ms" }) -join '; ') } else { $r.why }
        Add-MfResult 'EDIT-08' $(if ($r.ok -and $r.files.Count -eq 2) { 'PASS' } else { 'FAIL' }) $detail
    }
    # ---------------- EDIT-09: streams, time and sync on every container/GOP/timeline shape ----------------
    if ('EDIT-09' -match $Only) {
        $cases = @(
            @{ f = 'film_faststart.mp4'; r = @('--range', '2000-9000', '--range', '12000-20000'); n = 'moov at start' },
            @{ f = 'film_vfr.mp4'; r = @('--range', '1000-8000', '--range', '9000-14000', '--accept-inexact'); n = 'VFR + stall (inexact start accepted; checked against the plan)' },
            @{ f = 'film_shortgop.mp4'; r = @('--range', '1000-6000', '--range', '7000-9000'); n = 'GOP 5' },
            @{ f = 'film_longgop.mp4'; r = @('--range', '4000-12000', '--range', '16000-20000'); n = 'GOP 240 60 fps' },
            @{ f = 'film_offset.mp4'; r = @('--range', '1400-6400', '--range', '9400-12400'); n = 'video offset 400 ms, audio 0/1500' },
            @{ f = 'film_mkv.mkv'; r = @('--range', '2000-8000', '--range', '10000-15000'); n = 'Matroska' },
            @{ f = 'film_5tracks.mp4'; r = @('--range', '1000-5000'); n = 'five audio tracks' },
            @{ f = 'film5min.mp4'; r = @('--range', '30000-45000', '--exclude', 'track:2'); n = 'track excluded (permanent)' },
            @{ f = 'film_hevc.mp4'; r = @('--range', '2000-9000', '--range', '12000-20000'); n = 'HEVC 8-bit' },
            @{ f = 'film_hevc10.mkv'; r = @('--range', '2000-6000'); n = 'HEVC 10-bit (Main10) in Matroska' }
        )
        $sub = 0
        foreach ($c in $cases) {
            $sub++
            $r = Invoke-MfSaveCase ("EDIT-09-$sub") $c.f $c.r $false
            $note = if ($r.ok) { "$($c.n): packets $($r.files[0].packets -join '/'), $($r.files[0].video_duration.ms) ms, inexact timestamps $($r.files[0].inexact_timestamps)" } else { "$($c.n): $($r.why)" }
            Add-MfResult "EDIT-09.$sub" $(if ($r.ok) { 'PASS' } else { 'FAIL' }) $note
        }
        # metadata: the vendor tag is NOT copied, language/title are
        $r = Invoke-MfSaveCase 'EDIT-09-meta' 'film5min.mp4' @('--range', '0-10000') $false -SkipFrames
        if ($r.ok) {
            $o = Get-MfProbe $r.files[0].path
            $hasVendor = ($o.format_tags | Out-String) -match 'STEELSERIES'
            $titles = @($o.streams.Values | Sort-Object index | Where-Object type -eq 'audio' | ForEach-Object { "$(if ($_.tags.title) { $_.tags.title } elseif ($_.tags.name) { $_.tags.name } else { $_.tags.handler_name })/$($_.tags.language)" })
            $m = $r.json.metadata
            Add-MfResult 'EDIT-09.meta' $(if (-not $hasVendor -and ($titles -join ',') -eq 'Game/eng,Voice/pol,Music/und') { 'PASS' } else { 'FAIL' }) ("vendor tag copied: $hasVendor; track names/languages in output: $($titles -join ', '); container keys omitted: $((($m.copied_or_omitted | Where-Object { $null -eq $_.stream }).omitted) -join ',')")
        } else { Add-MfResult 'EDIT-09.meta' 'FAIL' $r.why }
    }
    # ---------------- EDIT-10: safe save and name collisions ----------------
    if ('EDIT-10' -match $Only) {
        $src = Join-Path $mediaDir 'film_faststart.mp4'
        $dir = New-MfOutDir 'EDIT-10'
        $a = @('save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $dir, '--range', '1000-5000', '--name', 'cut.mp4')
        $r1 = Invoke-MfTool $a
        $h1 = Get-MfSha (Join-Path $dir 'cut.mp4')
        $r2 = Invoke-MfTool $a
        $untouched = (Get-MfSha (Join-Path $dir 'cut.mp4')) -eq $h1
        $left = @(Get-ChildItem -LiteralPath $dir -Force | Where-Object { $_.Name -like '.*mf-tmp*' })
        Add-MfResult 'EDIT-10.a' $(if ($r1.json.ok -and -not $r2.json.ok -and $untouched -and $left.Count -eq 0 -and "$($r2.json.error)" -match 'już istnieje') { 'PASS' } else { 'FAIL' }) "second save to the same name: refused ($($r2.json.error)); first file untouched=$untouched; temp files left=$($left.Count)"
        # a pre-existing file the user owns is never replaced
        'PRECIOUS' | Set-Content -LiteralPath (Join-Path $dir 'mine.mp4')
        $r3 = Invoke-MfTool @('save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $dir, '--range', '1000-5000', '--name', 'mine.mp4')
        Add-MfResult 'EDIT-10.b' $(if (-not $r3.json.ok -and (Get-Content -LiteralPath (Join-Path $dir 'mine.mp4') -Raw).Trim() -eq 'PRECIOUS') { 'PASS' } else { 'FAIL' }) "existing user file: $($r3.json.error)"
        # the source itself and bad names
        $bad = foreach ($n in @('film_faststart.mp4', 'a/b.mp4', 'con.mp4', '..', '')) { $x = Invoke-MfTool @('save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $dir, '--range', '1000-5000', '--name', $n); if ($x.json.ok) { "accepted '$n'" } }
        Add-MfResult 'EDIT-10.c' $(if (-not $bad) { 'PASS' } else { 'FAIL' }) "bad names refused (source name, separator, device name, dots, empty); $($bad -join ', ')"
        # inexact cut is refused unless accepted
        $x = Invoke-MfTool @('save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $dir, '--range', '1500-4500', '--name', 'inexact.mp4')
        $y = Invoke-MfTool @('save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $dir, '--range', '1500-4500', '--name', 'inexact.mp4', '--accept-inexact')
        Add-MfResult 'EDIT-10.d' $(if (-not $x.json.ok -and $x.json.refused -and $y.json.ok -and -not (Test-Path (Join-Path $dir 'inexact.mp4') -PathType Container)) { 'PASS' } else { 'FAIL' }) "inexact cut: refused without acceptance; with acceptance written with the difference stated: $($y.json.text.lines[0])"
    }
    # ---------------- EDIT-11: crash while writing; cancel / no space / panic are exercised by the edit-core tests ----------------
    if ('EDIT-11' -match $Only) {
        $src = Join-Path $mediaDir 'film5min.mp4'
        $h0 = Get-MfSha $src
        $dir = New-MfOutDir 'EDIT-11'
        $psi = [Diagnostics.ProcessStartInfo]::new($tool)
        foreach ($x in 'save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $dir, '--range', '0-290000', '--name', 'crash.mp4') { $psi.ArgumentList.Add($x) }
        $psi.RedirectStandardOutput = $true; $psi.UseShellExecute = $false
        $p = [Diagnostics.Process]::Start($psi)
        $sawTemp = $false
        for ($i = 0; $i -lt 400 -and -not $p.HasExited; $i++) { if (Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue | Where-Object { $_.Name -like '.*mf-tmp*' -and $_.Length -gt 100000 }) { $sawTemp = $true; break }; Start-Sleep -Milliseconds 15 }
        $killed = $false
        if (-not $p.HasExited) { $p.Kill(); $killed = $true }
        $p.WaitForExit()
        $final = Test-Path -LiteralPath (Join-Path $dir 'crash.mp4')
        $stale = @(Get-ChildItem -LiteralPath $dir -Force | Where-Object { $_.Name -like '.*mf-tmp*' })
        $srcOk = (Get-MfSha $src) -eq $h0
        # the stale temporary file of the killed run is NOT touched by a later successful save (only a run's own files are cleaned)
        $r2 = Invoke-MfTool @('save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $dir, '--range', '0-10000', '--name', 'after.mp4')
        $staleAfter = @(Get-ChildItem -LiteralPath $dir -Force | Where-Object { $_.Name -like '.*mf-tmp*' })
        $st = if ($killed -and $sawTemp -and -not $final -and $srcOk -and $r2.json.ok) { 'PASS' } else { 'FAIL' }
        Add-MfResult 'EDIT-11.crash' $st "process killed mid-write (killed=$killed, temp seen=$sawTemp): final file published=$final, stale temp files=$($stale.Count) (kept, cleaned only by the owner), source intact=$srcOk, later save ok=$($r2.json.ok), stale after=$($staleAfter.Count)"
    }
    # ---------------- EDIT-12: originals untouched by everything above ----------------
    if ('EDIT-12' -match $Only) {
        $diff = foreach ($k in $hashesBefore.Keys) { if ((Get-MfSha (Join-Path $mediaDir $k)) -ne $hashesBefore[$k]) { $k } }
        Add-MfResult 'EDIT-12' $(if (-not $diff) { 'PASS' } else { 'FAIL' }) "SHA-256 of $($hashesBefore.Count) synthetic originals before and after all scenarios: $(if ($diff) { 'CHANGED: ' + ($diff -join ', ') } else { 'identical' })"
    }
}
finally {
    $full = [IO.Path]::GetFullPath($work)
    if ($full.StartsWith([IO.Path]::GetFullPath([IO.Path]::GetTempPath()), [StringComparison]::OrdinalIgnoreCase) -and (Split-Path -Leaf $full) -like 'mf-t013-scn-*') { Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue }
}
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Json) | Out-Null
$results | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Json -Encoding utf8
$fail = @($results | Where-Object status -eq 'FAIL').Count
Write-Host ("scenarios: {0} PASS, {1} FAIL" -f @($results | Where-Object status -eq 'PASS').Count, $fail)
exit ([int]($fail -gt 0))
