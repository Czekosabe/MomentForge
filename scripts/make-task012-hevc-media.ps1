#requires -Version 7.0
<#
.SYNOPSIS
  Deterministic SYNTHETIC HEVC media for the alternative-backend scenarios (Task 012, HEVC-01..05). No private recordings.
  Every file carries the 16-bit frame-number strip (8-bit luma, top-left, 16x16 px blocks) and POSITION-CODED audio tones (track k, media second t:
  frequency = 300 + 200*k + 25*(floor(t*10) mod 8) Hz, amplitude 0.125), like the Task 011 media.
    hv_8bit_1080p60.mp4   HEVC Main 8-bit, 1920x1080, 60 fps, GOP 120, 3 B-frames, 2 position-coded audio tracks, 10 s, index at the END
    hv_10bit_1080p30.mkv  HEVC Main10, 1920x1080, 30 fps, GOP 60, 2 B-frames, 1 audio track, 10 s, Matroska
    hv_4k30.mp4           HEVC Main 8-bit, 3840x2160, 30 fps, GOP 60, 2 B-frames, 1 audio track, 6 s
    hv_offsets_3a.mp4     HEVC Main 8-bit, 1920x1080, 30 fps, 3 audio tracks, track 1 starts 0.5 s late and track 2 1.5 s late, 10 s
    bad/                  truncated / empty / garbage HEVC files
  Uses the local ffmpeg ONLY as a development tool (a GPL build with libx265; not a product component). Writes <OutDir>/media-manifest.json.
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task012/media-hevc')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
function Invoke-MfFfmpeg([string[]]$ffArgs) { & ffmpeg @ffArgs; if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE): $($ffArgs -join ' ')" } }
function Get-MfToneInput([int]$k, [int]$seconds, [int]$delayMs) {
    $f = "(300+200*$k+25*mod(floor(t*10),8))"
    $e = "0.125*sin(2*PI*$f*t)"
    $src = "aevalsrc=exprs='${e}|${e}':c=stereo:s=48000:d=$seconds"
    if ($delayMs -gt 0) {
        $src = "aevalsrc=exprs='${e}|${e}':c=stereo:s=48000:d=$seconds,atrim=start=$($delayMs / 1000.0),asetpts=PTS-STARTPTS,adelay=${delayMs}|${delayMs}"
    }
    $src
}
$hide = @('-hide_banner', '-loglevel', 'error', '-y')
function New-MfHevcFile([string]$name, [int]$w, [int]$h, [int]$fps, [int]$seconds, [int]$gopLen, [int]$bf, [string]$pix, [int[]]$delays) {
    $inputs = @('-f', 'lavfi', '-i', "testsrc2=size=${w}x${h}:rate=${fps},format=yuv420p",
        '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=${fps},format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p")
    $maps = @('-map', '[v]')
    for ($k = 0; $k -lt $delays.Count; $k++) {
        $inputs += @('-f', 'lavfi', '-i', (Get-MfToneInput $k $seconds $delays[$k]))
        $maps += @('-map', "$($k + 2):a")
    }
    $profile = if ($pix -eq 'yuv420p10le') { 'main10' } else { 'main' }
    $x265 = "keyint=${gopLen}:min-keyint=${gopLen}:scenecut=0:bframes=${bf}:open-gop=0:profile=${profile}:log-level=error"
    Invoke-MfFfmpeg ($hide + $inputs + @('-filter_complex', "[0][1]overlay=0:0,format=${pix}[v]") + $maps + @('-t', $seconds,
            '-c:v', 'libx265', '-preset', 'ultrafast', '-crf', '24', '-pix_fmt', $pix, '-x265-params', $x265, '-tag:v', 'hvc1',
            '-c:a', 'aac', '-b:a', '96k', (Join-Path $OutDir $name)))
}
New-MfHevcFile 'hv_8bit_1080p60.mp4' 1920 1080 60 10 120 3 'yuv420p' @(0, 0)
New-MfHevcFile 'hv_10bit_1080p30.mkv' 1920 1080 30 10 60 2 'yuv420p10le' @(0)
New-MfHevcFile 'hv_4k30.mp4' 3840 2160 30 6 60 2 'yuv420p' @(0)
New-MfHevcFile 'hv_offsets_3a.mp4' 1920 1080 30 10 60 2 'yuv420p' @(0, 500, 1500)
$bad = Join-Path $OutDir 'bad'; New-Item -ItemType Directory -Force -Path $bad | Out-Null
$src = [IO.File]::ReadAllBytes((Join-Path $OutDir 'hv_offsets_3a.mp4'))
[IO.File]::WriteAllBytes((Join-Path $bad 'hevc_truncated_half.mp4'), $src[0..([int]($src.Length / 2))])
[IO.File]::WriteAllBytes((Join-Path $bad 'hevc_truncated_header.mp4'), $src[0..2047])
[IO.File]::WriteAllBytes((Join-Path $bad 'empty.mp4'), [byte[]]@())
$rnd = [byte[]]::new(200000); [Random]::new(11).NextBytes($rnd); [IO.File]::WriteAllBytes((Join-Path $bad 'garbage.mp4'), $rnd)
$rows = foreach ($f in Get-ChildItem -LiteralPath $OutDir -Recurse -File) {
    [pscustomobject]@{ path = [IO.Path]::GetRelativePath($OutDir, $f.FullName).Replace('\', '/'); bytes = $f.Length; sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash }
}
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
$rows | Format-Table -AutoSize | Out-String | Write-Host
