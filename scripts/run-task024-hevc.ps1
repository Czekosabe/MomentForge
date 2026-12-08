#requires -Version 7.0
<#
.SYNOPSIS
  Task 024 scenarios for HEVC as a source (and the H.264 regression): drives the real editor flow (mf-edittool: plan, fast save, export) and checks every written
  file by its CONTENT (scripts/mf-media-check.ps1: frame-number strip of every decoded picture, position-coded tones), never by the timestamps the editor wrote.
.DESCRIPTION
  CRITERIA (registered before the official run; a scenario whose intended operation did not execute is a FAIL, never a pass):
    HEVC-CAP-01   the pinned LGPL FFmpeg of the product lists hevc_nvenc and h264_nvenc, a hevc decoder and the d3d11va hwaccel; the compatibility facts are recorded.
    HEVC-FAST-R   fast save of HEVC (MP4 closed GOP 30 and 60 fps, MKV, 3 tracks with start offsets, open GOP MP4 and MKV): every output decodes without a message, its
                  pictures are consecutive source frames, start exactly at the source frame the plan promised (closed GOP: the IDR at 2.0 s; open GOP: only the first
                  picture is a safe start, so frame 0), end at or after the wanted end, each picture is shown at its source time (<= 1.1 ms), every audio track carries the
                  right tone at the right place (offset from the first picture <= 60 ms; the source's own offset is measured the same way).
    HEVC-EXP-R    export of an HEVC source to H.264 and to HEVC, MP4 and MKV: codec/tag as requested (hvc1 in MP4), 8-bit yuv420p, the planned number of pictures, pictures
                  are consecutive source frames, times/tones as above; a mixed-audio export has ONE audio stream; an excluded track is absent; a second range joins correctly.
    HEVC-AUD-R    the file with track start offsets (0.5 s, 1.5 s late): after export and fast save every track is still aligned (<= 60 ms) with the picture.
    HEVC-SIZE-R   a size-limited export (limit reachable) is within the limit and complete; a limit that cannot be reached is REFUSED and nothing is published.
    HEVC-SAFE-R   Main10 and every truncated/empty/garbage file are refused by plan/export without a crash, a hang (60 s) or a published file; the sources are unchanged.
    VFR-TIME-R    a variable-rate HEVC source exported at the source rate keeps every picture on its source time (no silent conversion to constant rate); a requested
                  constant rate is applied only when asked for.
    MEDIA-REG-R   H.264: the synthetic reference and (when present) the authorized copies R04/R05 are planned, fast-saved, exported and decode cleanly; the numbers of pictures
                  equal the plan.
    SOURCE-SAFE-R the SHA-256 of every source file is identical before and after the run.
    HEVC-TL-R     (headless part) timeline thumbnails and waveforms of HEVC (MP4, MKV) are produced without error and the waveform shows the tone.
    NOT RUN here: HEVC-PLY-R, HEVC-SEEK-R, HEVC-UX-R (real window), HEVC-RES-R (separate measurement).
  Statuses: PASS / FAIL / BLOCKED / NOT RUN / N/A. Exit code 0 only when no check is FAIL or BLOCKED.
#>
[CmdletBinding()]
param(
    [string]$Repo = (Split-Path -Parent $PSScriptRoot),
    [string]$Media = 'perf-results/task024/media-hevc',
    [Parameter(Mandatory)][string]$Out,                      # results JSON (never overwritten)
    [string]$OutDir,                                         # working directory for the written files (default: perf-results/task024/out/run-<stamp>)
    [string]$EditTool = 'target/release/mf-edittool.exe',
    [string]$Only = '.'
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
. (Join-Path $PSScriptRoot 'mf-media-check.ps1')
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
$ffDir = (Get-ChildItem -LiteralPath 'tools/ffmpeg-lgpl' -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$exe = (Resolve-Path -LiteralPath $EditTool).Path
$mediaDir = (Resolve-Path -LiteralPath $Media).Path
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
if (-not $OutDir) { $OutDir = Join-Path $Repo "perf-results/task024/out/run-$stamp" }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$results = New-Object System.Collections.Generic.List[object]
function Add-MfResult([string]$Id, [string]$Case, [string]$Status, [string]$Detail) {
    if ($Id -notmatch $Only) { return }
    $results.Add([pscustomobject]@{ id = $Id; case = $Case; status = $Status; detail = $Detail })
    Write-Host ('[{0}] {1,-6} {2}: {3}' -f $Id, $Status, $Case, $Detail)
}
function Get-MfSourceHashes { Get-ChildItem -LiteralPath $mediaDir -File -Recurse | Sort-Object FullName | ForEach-Object { [pscustomobject]@{ path = $_.FullName.Substring($mediaDir.Length); sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash } } }
# the variable-rate test source (made BEFORE the sources are hashed: it is a source too)
$vfr = Join-Path $mediaDir 'hv30_vfr.mp4'
if (-not (Test-Path -LiteralPath $vfr)) {
    $stripSrc = Join-Path $mediaDir 'hv30_closed.mp4'
    & ffmpeg -hide_banner -loglevel error -y -i $stripSrc -map 0:v:0 -map 0:a:0 -vf "select='not(mod(n,5))+not(mod(n,3))*gt(random(1),0.5)',setpts=PTS-STARTPTS" -fps_mode vfr -c:v libx265 -preset veryfast -crf 20 -x265-params 'open-gop=0:keyint=30:min-keyint=30:bframes=3:log-level=error' -pix_fmt yuv420p -c:a copy $vfr 2>&1 | Out-Null
}
$h264mkv = Join-Path $mediaDir 'hv30_h264_ref.mkv'   # H.264 in Matroska: the regression source of the Matroska audio-cut fix
if (-not (Test-Path -LiteralPath $h264mkv)) { & ffmpeg -hide_banner -loglevel error -i (Join-Path $mediaDir 'hv30_h264_ref.mp4') -map 0 -c copy $h264mkv }
$hashBefore = Get-MfSourceHashes
function Invoke-MfEdit([string[]]$ToolArgs, [int]$TimeoutSec = 180) {
    # one run of the editor CLI with a time limit; returns code, parsed JSON (or $null) and text
    $so = Join-Path ([IO.Path]::GetTempPath()) ("mf-t24-" + [guid]::NewGuid().ToString('N').Substring(0, 8) + '.out')
    $all = @($ToolArgs[0], '--ffmpeg-dir', $ffDir) + $ToolArgs[1..($ToolArgs.Count - 1)]
    $all = @($all | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } })
    $p = Start-Process -FilePath $exe -ArgumentList $all -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    if (-not $p.WaitForExit($TimeoutSec * 1000)) { try { $p.Kill($true) } catch { }; $code = -999 } else { $p.WaitForExit(); $code = $p.ExitCode }
    $text = (Get-Content -LiteralPath $so -Raw -ErrorAction SilentlyContinue)
    foreach ($f in @($so, "$so.err")) { if ((Split-Path -Leaf $f) -like 'mf-t24-*' -and (Test-Path -LiteralPath $f)) { Remove-Item -LiteralPath $f -Force } }
    $j = $null; try { $j = $text | ConvertFrom-Json } catch { }
    [pscustomobject]@{ code = $code; json = $j; text = $text }
}
function New-MfCaseDir([string]$Name) { $d = Join-Path $OutDir $Name; New-Item -ItemType Directory -Force -Path $d | Out-Null; $d }
function Test-MfFile([string]$Id, [string]$Case, [string]$File, [double]$Fps, [int]$First, [int]$Last, [int]$Slack, [int[]]$K, [string]$ExpectCodec = '', [string]$ExpectTag = '', [switch]$AllowGaps) {
    $r = Test-MfOutputContent -File $File -SrcFps $Fps -First $First -Last $Last -SlackFrames $Slack -AudioK $K
    $probe = (& ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,pix_fmt,codec_tag_string -of csv=p=0 $File) -split ','
    $problems = @($r.problems)
    if ($ExpectCodec -and $probe[0] -ne $ExpectCodec) { $problems += "codec is $($probe[0]), wanted $ExpectCodec" }
    if ($ExpectTag -and $probe[1] -ne $ExpectTag) { $problems += "tag is $($probe[1]), wanted $ExpectTag" }
    if ($probe[2] -ne 'yuv420p') { $problems += "pixel format $($probe[2])" }
    $dec = & ffmpeg -v error -i $File -map 0 -f null - 2>&1 | Out-String
    if ($dec.Trim()) { $problems += "decoder message: $($dec.Trim().Substring(0, [Math]::Min(120, $dec.Trim().Length)))" }
    $aud = ($r.audio | ForEach-Object { "k$($_.k)@$($_.sourceStartSec)" }) -join ' '
    $detail = "pictures=$($r.pictures) ids=$($r.firstSourceFrame)..$($r.lastSourceFrame) codec=$($probe[0])/$($probe[1])/$($probe[2]) audio=[$aud]"
    if ($problems.Count) { Add-MfResult $Id $Case 'FAIL' ($detail + ' PROBLEMS: ' + ($problems -join ' | ')) } else { Add-MfResult $Id $Case 'PASS' $detail }
    $r
}
function Get-MfStreamCounts([string]$File) { [pscustomobject]@{ video = @(& ffprobe -v error -select_streams v -show_entries stream=index -of csv=p=0 $File).Count; audio = @(& ffprobe -v error -select_streams a -show_entries stream=index -of csv=p=0 $File).Count } }

# ---------------------------------------------------------------- HEVC-CAP-01
$ffmpegExe = Join-Path $ffDir 'ffmpeg.exe'
$enc = & $ffmpegExe -hide_banner -encoders 2>&1 | Out-String
$dec = & $ffmpegExe -hide_banner -decoders 2>&1 | Out-String
$hw = & $ffmpegExe -hide_banner -hwaccels 2>&1 | Out-String
$ver = (& $ffmpegExe -version | Select-Object -First 1)
$capOk = ($enc -match 'hevc_nvenc') -and ($enc -match 'h264_nvenc') -and ($dec -match '\bhevc\b') -and ($hw -match 'd3d11va')
Add-MfResult 'HEVC-CAP-01' 'pinned LGPL FFmpeg' $(if ($capOk) { 'PASS' } else { 'FAIL' }) "version [$ver]; hevc_nvenc=$($enc -match 'hevc_nvenc') h264_nvenc=$($enc -match 'h264_nvenc') hevc decoder=$($dec -match '\bhevc\b') d3d11va=$($hw -match 'd3d11va'); libx265 present=$($enc -match 'libx265') libx264 present=$($enc -match 'libx264') (the product requires neither)"

# ---------------------------------------------------------------- HEVC-FAST-R
$range = @('--range', '2010-6000')
$fastCases = @(
    @{ n = 'closed30-mp4'; f = 'hv30_closed.mp4'; fps = 30; first = 60; last = 179; slack = 0; k = @(0, 1) },
    @{ n = 'closed30-mkv'; f = 'hv30_closed.mkv'; fps = 30; first = 60; last = 179; slack = 0; k = @(0, 1) },
    @{ n = 'closed60-mp4'; f = 'hv60_closed.mp4'; fps = 60; first = 120; last = 359; slack = 0; k = @(0) },
    @{ n = 'offsets30-mp4'; f = 'hv30_offsets.mp4'; fps = 30; first = 60; last = 179; slack = 0; k = @(0, 1, 2) },
    @{ n = 'opengop30-mp4'; f = 'hv30_opengop.mp4'; fps = 30; first = 0; last = 181; slack = 3; k = @(0, 1) },
    @{ n = 'opengop30-mkv'; f = 'hv30_opengop.mkv'; fps = 30; first = 0; last = 181; slack = 3; k = @(0, 1) }
)
foreach ($c in $fastCases) {
    $src = Join-Path $mediaDir $c.f
    if (-not (Test-Path -LiteralPath $src)) { Add-MfResult 'HEVC-FAST-R' $c.n 'BLOCKED' "missing $($c.f)"; continue }
    $d = New-MfCaseDir "fast-$($c.n)"
    $r = Invoke-MfEdit (@('save', '--input', $src) + $range + @('--out-dir', $d, '--accept-inexact'))
    $files = @(Get-ChildItem -LiteralPath $d -File)
    if ($r.code -ne 0 -or $files.Count -ne 1) { Add-MfResult 'HEVC-FAST-R' $c.n 'FAIL' "exit $($r.code), $($files.Count) files"; continue }
    [void](Test-MfFile 'HEVC-FAST-R' $c.n $files[0].FullName $c.fps $c.first $c.last $c.slack $c.k)
    if ($c.f -eq 'hv30_offsets.mp4') { Add-MfResult 'HEVC-AUD-R' 'fast save, tracks with start offsets' $(if ($results[-1].status -eq 'PASS') { 'PASS' } else { 'FAIL' }) $results[-1].detail }
}

# ---------------------------------------------------------------- HEVC-EXP-R
$expCases = @(
    @{ n = 'hevc-mp4->h264-mp4'; f = 'hv30_closed.mp4'; a = @('--container', 'mp4', '--codec', 'h264'); codec = 'h264'; tag = 'avc1'; fps = 30; first = 61; last = 179; k = @(0, 1) },
    @{ n = 'hevc-mp4->hevc-mp4'; f = 'hv30_closed.mp4'; a = @('--container', 'mp4', '--codec', 'hevc'); codec = 'hevc'; tag = 'hvc1'; fps = 30; first = 61; last = 179; k = @(0, 1) },
    @{ n = 'hevc-mp4->hevc-mkv'; f = 'hv30_closed.mp4'; a = @('--container', 'mkv', '--codec', 'hevc'); codec = 'hevc'; tag = ''; fps = 30; first = 61; last = 179; k = @(0, 1) },
    @{ n = 'hevc-mp4->h264-mkv'; f = 'hv30_closed.mp4'; a = @('--container', 'mkv', '--codec', 'h264'); codec = 'h264'; tag = ''; fps = 30; first = 61; last = 179; k = @(0, 1) },
    @{ n = 'hevc-mkv->hevc-mp4'; f = 'hv30_closed.mkv'; a = @('--container', 'mp4', '--codec', 'hevc'); codec = 'hevc'; tag = 'hvc1'; fps = 30; first = 60; last = 179; k = @(0, 1) },
    @{ n = 'hevc60-mp4->h264-mp4'; f = 'hv60_closed.mp4'; a = @('--container', 'mp4', '--codec', 'h264'); codec = 'h264'; tag = 'avc1'; fps = 60; first = 121; last = 359; k = @(0) },
    @{ n = 'opengop-mp4->hevc-mp4'; f = 'hv30_opengop.mp4'; a = @('--container', 'mp4', '--codec', 'hevc'); codec = 'hevc'; tag = 'hvc1'; fps = 30; first = 61; last = 179; k = @(0, 1) },
    @{ n = 'offsets-mp4->hevc-mp4'; f = 'hv30_offsets.mp4'; a = @('--container', 'mp4', '--codec', 'hevc'); codec = 'hevc'; tag = 'hvc1'; fps = 30; first = 61; last = 179; k = @(0, 1, 2) }
)
foreach ($c in $expCases) {
    $src = Join-Path $mediaDir $c.f
    $d = New-MfCaseDir "exp-$($c.n -replace '[^a-z0-9]+', '_')"
    $r = Invoke-MfEdit (@('export', '--input', $src) + $range + $c.a + @('--out-dir', $d)) 240
    $files = @(Get-ChildItem -LiteralPath $d -File)
    if ($r.code -ne 0 -or $files.Count -ne 1) { Add-MfResult 'HEVC-EXP-R' $c.n 'FAIL' "exit $($r.code), $($files.Count) files: $(if ($r.text) { $r.text.Substring(0, [Math]::Min(300, $r.text.Length)) })"; continue }
    [void](Test-MfFile 'HEVC-EXP-R' $c.n $files[0].FullName $c.fps $c.first $c.last 0 $c.k $c.codec $c.tag)
    if ($c.f -eq 'hv30_offsets.mp4') { Add-MfResult 'HEVC-AUD-R' 'export, tracks with start offsets' $(if ($results[-1].status -eq 'PASS') { 'PASS' } else { 'FAIL' }) $results[-1].detail }
}
# mixed audio: ONE audio stream; excluded track: the other stays and carries ITS tone
$src = Join-Path $mediaDir 'hv30_closed.mp4'
$d = New-MfCaseDir 'exp-mix'
$r = Invoke-MfEdit @('export', '--input', $src, '--range', '2010-6000', '--container', 'mp4', '--codec', 'hevc', '--audio-mode', 'mix', '--out-dir', $d) 240
$f = @(Get-ChildItem -LiteralPath $d -File)
if ($r.code -eq 0 -and $f.Count -eq 1) { $cnt = Get-MfStreamCounts $f[0].FullName; Add-MfResult 'HEVC-EXP-R' 'mixed audio' $(if ($cnt.audio -eq 1 -and $cnt.video -eq 1) { 'PASS' } else { 'FAIL' }) "video streams $($cnt.video), audio streams $($cnt.audio) (wanted 1 + 1)" } else { Add-MfResult 'HEVC-EXP-R' 'mixed audio' 'FAIL' "exit $($r.code), $($f.Count) files" }
$d = New-MfCaseDir 'exp-exclude'
$r = Invoke-MfEdit @('export', '--input', $src, '--range', '2010-6000', '--container', 'mp4', '--codec', 'hevc', '--exclude', 'track:2', '--out-dir', $d) 240
$f = @(Get-ChildItem -LiteralPath $d -File)
if ($r.code -eq 0 -and $f.Count -eq 1) {
    $cnt = Get-MfStreamCounts $f[0].FullName
    $tone = Get-MfToneOffset -File $f[0].FullName -Audio 0 -K 1 -ExpectedSec (61 / 30.0)    # the remaining track is source track k=1
    Add-MfResult 'HEVC-EXP-R' 'excluded track' $(if ($cnt.audio -eq 1 -and $tone.Residual -le 6) { 'PASS' } else { 'FAIL' }) "audio streams $($cnt.audio) (wanted 1); the remaining stream carries tone k=1 with residual $($tone.Residual) Hz"
} else { Add-MfResult 'HEVC-EXP-R' 'excluded track' 'FAIL' "exit $($r.code), $($f.Count) files" }
# two ranges joined: pictures of range 1 then range 2, each at the right place
$d = New-MfCaseDir 'exp-two-ranges'
$r = Invoke-MfEdit @('export', '--input', $src, '--range', '1010-2990', '--range', '5010-6990', '--container', 'mp4', '--codec', 'hevc', '--out-dir', $d) 240
$f = @(Get-ChildItem -LiteralPath $d -File)
if ($r.code -eq 0 -and $f.Count -eq 1) {
    $ids = Get-MfFrameIds -File $f[0].FullName
    $breaks = @(1..($ids.Count - 1) | Where-Object { $ids[$_] -ne $ids[$_ - 1] + 1 })
    $ok = ($breaks.Count -eq 1) -and ($ids[0] -ge 30 -and $ids[0] -le 31) -and ($ids[$breaks[0]] -ge 150 -and $ids[$breaks[0]] -le 151) -and ($ids[$breaks[0] - 1] -ge 88 -and $ids[$breaks[0] - 1] -le 90) -and ($ids[-1] -ge 208 -and $ids[-1] -le 210) -and @($ids | Where-Object { $_ -lt 0 }).Count -eq 0
    Add-MfResult 'HEVC-EXP-R' 'two ranges' $(if ($ok) { 'PASS' } else { 'FAIL' }) "pictures $($ids.Count): $($ids[0])..$($ids[$breaks[0] - 1]) then $($ids[$breaks[0]])..$($ids[-1]); breaks $($breaks.Count)"
} else { Add-MfResult 'HEVC-EXP-R' 'two ranges' 'FAIL' "exit $($r.code), $($f.Count) files" }

# ---------------------------------------------------------------- HEVC-SIZE-R
foreach ($codec in 'hevc', 'h264') {
    $d = New-MfCaseDir "size-$codec-ok"
    $r = Invoke-MfEdit @('export', '--input', $src, '--whole', '--container', 'mp4', '--codec', $codec, '--mode', 'size', '--limit', '6 MB', '--out-dir', $d) 300
    $f = @(Get-ChildItem -LiteralPath $d -File)
    if ($r.code -eq 0 -and $f.Count -eq 1) {
        $len = $f[0].Length
        $x = Test-MfOutputContent -File $f[0].FullName -SrcFps 30 -First 0 -Last 239 -AudioK @(0, 1)
        Add-MfResult 'HEVC-SIZE-R' "limit 6 MB reachable, $codec" $(if ($len -le 6000000 -and $x.Pass) { 'PASS' } else { 'FAIL' }) "size $len bytes (limit 6000000), pictures $($x.pictures) ids $($x.firstSourceFrame)..$($x.lastSourceFrame) problems [$($x.problems -join ' | ')]"
    } else { Add-MfResult 'HEVC-SIZE-R' "limit 6 MB reachable, $codec" 'FAIL' "exit $($r.code), $($f.Count) files: $(if ($r.text) { $r.text.Substring(0, [Math]::Min(300, $r.text.Length)) })" }
}
$d = New-MfCaseDir 'size-unreachable'
$r = Invoke-MfEdit @('export', '--input', $src, '--whole', '--container', 'mp4', '--codec', 'hevc', '--mode', 'size', '--limit', '0.1 MB', '--out-dir', $d) 300
$f = @(Get-ChildItem -LiteralPath $d -File -ErrorAction SilentlyContinue)
Add-MfResult 'HEVC-SIZE-R' 'limit that cannot be reached' $(if ($r.code -eq 1 -and $f.Count -eq 0 -and $r.text -notmatch 'unknown unit') { 'PASS' } else { 'FAIL' }) "exit $($r.code), published files $($f.Count); $(if ($r.text) { $r.text.Substring(0, [Math]::Min(200, $r.text.Length)) })"

# ---------------------------------------------------------------- HEVC-SAFE-R
$refuse = @('hv30_main10.mkv') + @(Get-ChildItem -LiteralPath (Join-Path $mediaDir 'bad') -File -ErrorAction SilentlyContinue | ForEach-Object { 'bad/' + $_.Name })
foreach ($rel in $refuse) {
    $sf = Join-Path $mediaDir $rel
    if (-not (Test-Path -LiteralPath $sf)) { Add-MfResult 'HEVC-SAFE-R' $rel 'BLOCKED' 'missing'; continue }
    $d = New-MfCaseDir ("safe-" + ($rel -replace '[^a-zA-Z0-9]+', '_'))
    $r1 = Invoke-MfEdit @('export', '--input', $sf, '--range', '1000-3000', '--container', 'mp4', '--codec', 'hevc', '--out-dir', $d) 60
    if ($rel -like '*damaged_middle*') {
        # a structurally valid file with one local bitstream error: no crash/hang; whatever is published must decode cleanly. The export does not report a decoder error of
        # the SOURCE (limitation L-170); that is recorded, not hidden.
        $dw = New-MfCaseDir ("safe-" + ($rel -replace '[^a-zA-Z0-9]+', '_') + '-whole')   # its own folder: an export never overwrites a file of the other one
        $rd = Invoke-MfEdit @('export', '--input', $sf, '--whole', '--container', 'mp4', '--codec', 'hevc', '--out-dir', $dw) 120
        $pub = @(Get-ChildItem -LiteralPath $dw -File | Where-Object { $_.Name -like '*.mp4' })
        $msg = ''
        foreach ($pf in $pub) { $msg += (& ffmpeg -v error -i $pf.FullName -map 0 -f null - 2>&1 | Out-String) }
        $srcMsg = (& ffmpeg -v error -i $sf -map 0:v:0 -f null - 2>&1 | Out-String).Trim()
        Add-MfResult 'HEVC-SAFE-R' $rel $(if ((($rd.code -eq 0 -and $pub.Count -eq 1) -or ($rd.code -eq 1 -and $pub.Count -eq 0)) -and -not $msg.Trim()) { 'PASS' } else { 'FAIL' }) "source has a decoder error ($(if ($srcMsg) { 'yes' } else { 'no' })); whole-file export exit $($rd.code) (0 = published, 1 = refused), published $($pub.Count) file(s), decoder messages on the published file: $(if ($msg.Trim()) { 'yes' } else { 'none' }); known limitation L-170: a decoder error of the source is not reported by the export"
        continue
    }
    $r2 = Invoke-MfEdit @('save', '--input', $sf, '--range', '1000-3000', '--out-dir', $d, '--accept-inexact') 60
    $files = @(Get-ChildItem -LiteralPath $d -File -ErrorAction SilentlyContinue)
    $hung = ($r1.code -eq -999) -or ($r2.code -eq -999)
    $crash = ($r1.code -lt 0 -and $r1.code -ne -999) -or ($r2.code -lt 0 -and $r2.code -ne -999) -or ($r1.code -gt 2) -or ($r2.code -gt 2)
    if ($rel -eq 'hv30_main10.mkv') {
        # the export must refuse (10-bit); the fast save of a plain, undamaged file is allowed (it copies, no conversion)
        $ok = ($r1.code -ne 0) -and -not $hung -and -not $crash
        $files = @($files | Where-Object { $_.Extension -ne '.mkv' -or $true })
        Add-MfResult 'HEVC-SAFE-R' $rel $(if ($ok) { 'PASS' } else { 'FAIL' }) "export exit $($r1.code): $(if ($r1.text) { $r1.text.Substring(0, [Math]::Min(160, $r1.text.Length)) }); fast save exit $($r2.code), files $($files.Count)"
    } else {
        $ok = ($r1.code -ne 0) -and ($r2.code -ne 0) -and -not $hung -and -not $crash -and ($files.Count -eq 0)
        Add-MfResult 'HEVC-SAFE-R' $rel $(if ($ok) { 'PASS' } else { 'FAIL' }) "export exit $($r1.code), fast save exit $($r2.code), published files $($files.Count), hung=$hung crash=$crash"
    }
}

# ---------------------------------------------------------------- VFR-TIME-R
if (Test-Path -LiteralPath $vfr) {
    $nv = (& ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames -of csv=p=0 $vfr)
    $d = New-MfCaseDir 'vfr-export'
    $r = Invoke-MfEdit @('export', '--input', $vfr, '--whole', '--container', 'mp4', '--codec', 'hevc', '--out-dir', $d) 240
    $f = @(Get-ChildItem -LiteralPath $d -File)
    if ($r.code -eq 0 -and $f.Count -eq 1) {
        $srcIds = Get-MfFrameIds -File $vfr; $srcPts = Get-MfFramePts -File $vfr
        $ids = Get-MfFrameIds -File $f[0].FullName; $pts = Get-MfFramePts -File $f[0].FullName
        $same = ($ids.Count -eq $srcIds.Count)
        $bad = 0
        if ($same) { for ($i = 0; $i -lt $ids.Count; $i++) { if ($ids[$i] -ne $srcIds[$i] -or [math]::Abs(($pts[$i] - $pts[0]) - ($srcPts[$i] - $srcPts[0])) -gt 0.0011) { $bad++ } } }
        Add-MfResult 'VFR-TIME-R' 'variable rate kept at the source rate' $(if ($same -and $bad -eq 0) { 'PASS' } else { 'FAIL' }) "source pictures $($srcIds.Count) (variable: gaps in the numbers), exported $($ids.Count), pictures whose number or time differ: $bad"
    } else { Add-MfResult 'VFR-TIME-R' 'variable rate kept at the source rate' 'FAIL' "exit $($r.code): $(if ($r.text) { $r.text.Substring(0, [Math]::Min(300, $r.text.Length)) })" }
    $d = New-MfCaseDir 'vfr-export-30'
    $r = Invoke-MfEdit @('export', '--input', $vfr, '--whole', '--container', 'mp4', '--codec', 'hevc', '--fps', '15', '--out-dir', $d) 240
    $f = @(Get-ChildItem -LiteralPath $d -File)
    if ($r.code -eq 0 -and $f.Count -eq 1) {
        $pts = Get-MfFramePts -File $f[0].FullName
        $steps = @(1..($pts.Count - 1) | ForEach-Object { [math]::Round($pts[$_] - $pts[$_ - 1], 4) } | Select-Object -Unique)
        Add-MfResult 'VFR-TIME-R' 'constant rate only when asked for (cap 15 fps)' $(if ($steps.Count -eq 1 -and [math]::Abs($steps[0] - 1 / 15.0) -lt 0.002) { 'PASS' } else { 'FAIL' }) "pictures $($pts.Count), distinct frame steps $($steps -join ',')"
    } else { Add-MfResult 'VFR-TIME-R' 'constant rate only when asked for (cap 15 fps)' 'FAIL' "exit $($r.code)" }
} else { Add-MfResult 'VFR-TIME-R' 'variable rate source' 'BLOCKED' 'the variable-rate test file could not be generated (dev ffmpeg with libx265 is needed)' }

# ---------------------------------------------------------------- MEDIA-REG-R (H.264)
$h = Join-Path $mediaDir 'hv30_h264_ref.mp4'
$d = New-MfCaseDir 'reg-h264-fast'
$r = Invoke-MfEdit @('save', '--input', $h, '--range', '2010-6000', '--out-dir', $d, '--accept-inexact')
$f = @(Get-ChildItem -LiteralPath $d -File)
if ($r.code -eq 0 -and $f.Count -eq 1) { [void](Test-MfFile 'MEDIA-REG-R' 'H.264 reference, fast save' $f[0].FullName 30 60 179 0 @(0, 1) 'h264') } else { Add-MfResult 'MEDIA-REG-R' 'H.264 reference, fast save' 'FAIL' "exit $($r.code)" }
$d = New-MfCaseDir 'reg-h264-exact'
$r = Invoke-MfEdit @('exact-save', '--input', $h, '--range', '2010-6000', '--out-dir', $d) 240
$f = @(Get-ChildItem -LiteralPath $d -File)
if ($r.code -eq 0 -and $f.Count -eq 1) { [void](Test-MfFile 'MEDIA-REG-R' 'H.264 reference, exact save' $f[0].FullName 30 61 179 0 @(0, 1) 'h264') } else { Add-MfResult 'MEDIA-REG-R' 'H.264 reference, exact save' 'FAIL' "exit $($r.code): $(if ($r.text) { $r.text.Substring(0, [Math]::Min(200, $r.text.Length)) })" }
$d = New-MfCaseDir 'reg-h264-export'
$r = Invoke-MfEdit @('export', '--input', $h, '--range', '2010-6000', '--container', 'mp4', '--codec', 'h264', '--out-dir', $d) 240
$f = @(Get-ChildItem -LiteralPath $d -File)
if ($r.code -eq 0 -and $f.Count -eq 1) { [void](Test-MfFile 'MEDIA-REG-R' 'H.264 reference, export' $f[0].FullName 30 61 179 0 @(0, 1) 'h264' 'avc1') } else { Add-MfResult 'MEDIA-REG-R' 'H.264 reference, export' 'FAIL' "exit $($r.code)" }
$d = New-MfCaseDir 'reg-h264-mkv-source'
$r = Invoke-MfEdit @('export', '--input', $h264mkv, '--range', '2010-6000', '--container', 'mp4', '--codec', 'h264', '--out-dir', $d) 240
$f = @(Get-ChildItem -LiteralPath $d -File)
if ($r.code -eq 0 -and $f.Count -eq 1) { [void](Test-MfFile 'MEDIA-REG-R' 'H.264 in Matroska as a SOURCE, export' $f[0].FullName 30 60 179 0 @(0, 1) 'h264' 'avc1') } else { Add-MfResult 'MEDIA-REG-R' 'H.264 in Matroska as a SOURCE, export' 'FAIL' "exit $($r.code): $(if ($r.text) { $r.text.Substring(0, [Math]::Min(200, $r.text.Length)) })" }
# exact save of an HEVC source must be REFUSED with a message (not verified in this version), never a silent codec change
$d = New-MfCaseDir 'exact-hevc-refused'
$r = Invoke-MfEdit @('exact-save', '--input', (Join-Path $mediaDir 'hv30_closed.mp4'), '--range', '2010-6000', '--out-dir', $d) 60
$f = @(Get-ChildItem -LiteralPath $d -File -ErrorAction SilentlyContinue)
Add-MfResult 'HEVC-EXP-R' 'exact save of HEVC is refused with a message (use export)' $(if ($r.code -eq 1 -and $f.Count -eq 0 -and $r.text -match 'HEVC|hevc') { 'PASS' } else { 'FAIL' }) "exit $($r.code), files $($f.Count): $(if ($r.text) { $r.text.Substring(0, [Math]::Min(220, $r.text.Length)) })"
# authorized copies R04 / R05 (only when present; never printed by name, nothing kept)
$priv = Join-Path $Repo 'perf-results/task018/private/corpus'
foreach ($rid in 'R04', 'R05') {
    $cand = if (Test-Path -LiteralPath $priv) { @(Get-ChildItem -LiteralPath $priv -File -Recurse | Where-Object { $_.Name -match $rid } | Select-Object -First 1) } else { @() }
    if (-not $cand) { Add-MfResult 'MEDIA-REG-R' "$rid authorized copy" 'N/A' 'the authorized copy is not present'; continue }
    $d = New-MfCaseDir "reg-$rid"
    $plan = Invoke-MfEdit @('export-plan', '--input', $cand[0].FullName, '--range', '2000-6000', '--container', 'mp4', '--codec', 'h264')
    $planned = if ($plan.json) { $plan.json.segment_frames_total } else { $null }
    $r = Invoke-MfEdit @('export', '--input', $cand[0].FullName, '--range', '2000-6000', '--container', 'mp4', '--codec', 'h264', '--out-dir', $d) 300
    $f = @(Get-ChildItem -LiteralPath $d -File)
    if ($r.code -eq 0 -and $f.Count -eq 1) {
        $n = (& ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames -of csv=p=0 $f[0].FullName)
        $msg = & ffmpeg -v error -i $f[0].FullName -map 0 -f null - 2>&1 | Out-String
        Add-MfResult 'MEDIA-REG-R' "$rid authorized copy, export" $(if ([int]$n -eq [int]$planned -and -not $msg.Trim()) { 'PASS' } else { 'FAIL' }) "pictures written $n, planned $planned, decoder messages: $(if ($msg.Trim()) { 'yes' } else { 'none' })"
    } else { Add-MfResult 'MEDIA-REG-R' "$rid authorized copy, export" 'FAIL' "exit $($r.code)" }
    # nothing of a private recording is kept
    if ($d -like (Join-Path $OutDir 'reg-*') -and (Test-Path -LiteralPath $d)) { Remove-Item -LiteralPath $d -Recurse -Force }
}

# ---------------------------------------------------------------- HEVC-TL-R (headless)
foreach ($f in 'hv30_closed.mp4', 'hv30_closed.mkv') {
    $t = Invoke-MfEdit @('thumbs', '--input', (Join-Path $mediaDir $f), '--scenario', 'map')
    $w = Invoke-MfEdit @('waves', '--input', (Join-Path $mediaDir $f), '--scenario', 'map', '--streams', '1,2', '--clip-end', '8')
    $tOk = $t.json -and $t.json.ok -and $t.json.stats.tiles_done -ge 2 -and $t.json.stats.jobs_failed -eq 0
    $wOk = $w.json -and $w.json.ok -and $w.json.tracks.Count -eq 2 -and ($w.json.tracks | ForEach-Object { ($_.peak_per_second | Measure-Object -Maximum).Maximum -ge 10 }) -notcontains $false
    Add-MfResult 'HEVC-TL-R' "$f (headless)" $(if ($tOk -and $wOk) { 'PASS' } else { 'FAIL' }) "thumbnails ok=$tOk tiles=$($t.json.stats.tiles_done); waveforms ok=$wOk tracks=$($w.json.tracks.Count) onset_ms=$(($w.json.tracks | ForEach-Object { $_.onset_ms }) -join ',')"
}

# ---------------------------------------------------------------- SOURCE-SAFE-R
$hashAfter = Get-MfSourceHashes
$diff = Compare-Object ($hashBefore | ForEach-Object { "$($_.path):$($_.sha256)" }) ($hashAfter | ForEach-Object { "$($_.path):$($_.sha256)" })
Add-MfResult 'SOURCE-SAFE-R' 'source files unchanged' $(if (-not $diff -and $hashBefore.Count -ge 7) { 'PASS' } else { 'FAIL' }) "$($hashBefore.Count) files hashed before and after; differences: $(@($diff).Count)"
foreach ($id in 'HEVC-PLY-R', 'HEVC-SEEK-R', 'HEVC-UX-R', 'HEVC-RES-R') { Add-MfResult $id 'not part of this run' 'NOT RUN' 'real-window / separate measurement (see the phase report)' }

$summary = $results | Group-Object status | ForEach-Object { "$($_.Name)=$($_.Count)" }
[pscustomobject]@{ generated = (Get-Date).ToString('s'); exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; ffmpeg = $ver; out_dir = $OutDir; summary = ($summary -join ' '); results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
Write-Host "SUMMARY: $($summary -join ' ')"
if (@($results | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count) { exit 1 } else { exit 0 }
