#requires -Version 7.0
<#
.SYNOPSIS
  Deterministic SYNTHETIC media for Phase 03-A (Task 011). No private recordings, no microphone, no real applications.
  Video: 1080p60 testsrc2 + 16-bit frame-number strip (16x16 px blocks, top-left, LSB at x=0), GOP 60, H.264.
  Audio: POSITION-CODED tones. Track k, media second t: frequency = 300 + 200*k + 25*(floor(t*10) mod 8) Hz, amplitude 0.125 (every 100 ms
  segment says which track and which 100 ms segment of the media time it is; see player::sim in the crate).
  Files (GG-like layout: the movie index at the END of the file; faststart variant for the I/O comparison):
    pc_1a/2a/4a/8a.mp4   1/2/4/8 position-coded tracks (stream-copied subsets of pc_8a), 20 s
    pc_offsets_3a.mp4    3 tracks, audio of track 1 starts 0.5 s late and of track 2 1.5 s late (adelay), 20 s
    pc_3a_named.mp4      3 tracks with neutral names Alpha/Beta/Gamma (handler names), 20 s
    pc_3a_faststart.mp4  the same as pc_3a_named with the index at the START (I/O comparison)
    second_2a.mp4        different content (constant tones) for the clip-change scenario, 12 s
    bad/*.mp4            truncated / empty / garbage / corrupt files
  Uses the local ffmpeg ONLY as a development tool (it is a GPL build, not a product component).
  Writes <OutDir>/media-manifest.json (name, bytes, SHA-256).
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task011/media', [int]$Seconds = 20)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
function Invoke-MfFfmpeg([string[]]$ffArgs) { & ffmpeg @ffArgs; if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE): $($ffArgs -join ' ')" } }
function Get-MfToneExpr([int]$k) {
    $f = "(300+200*$k+25*mod(floor(t*10),8))"
    "0.125*sin(2*PI*$f*t)"
}
function Get-MfToneInput([int]$k, [int]$seconds, [int]$delayMs) {
    $e = Get-MfToneExpr $k
    $src = "aevalsrc=exprs='${e}|${e}':c=stereo:s=48000:d=$seconds"
    if ($delayMs -gt 0) {
        # the delayed track must still carry the position code of the MEDIA time, so generate with the full length and cut the head
        $src = "aevalsrc=exprs='${e}|${e}':c=stereo:s=48000:d=$seconds,atrim=start=$($delayMs / 1000.0),asetpts=PTS-STARTPTS,adelay=${delayMs}|${delayMs}"
    }
    $src
}
$video = @('-f', 'lavfi', '-i', "testsrc2=size=1920x1080:rate=60,format=yuv420p",
    '-f', 'lavfi', '-i', "color=c=black:s=256x16:r=60,format=gray,geq=lum='255*bitand(floor(N/pow(2,floor(X/16))),1)',format=yuv420p")
$venc = @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '26', '-g', '60', '-keyint_min', '60', '-sc_threshold', '0', '-bf', '2', '-pix_fmt', 'yuv420p')
$aenc = @('-c:a', 'aac', '-b:a', '96k')
$hide = @('-hide_banner', '-loglevel', 'error', '-y')

# 8 position-coded tracks (index at the end, like the GG recorder's files)
$in = $hide + $video
for ($k = 0; $k -lt 8; $k++) { $in += @('-f', 'lavfi', '-i', (Get-MfToneInput $k $Seconds 0)) }
$maps = @('-map', '[v]'); for ($k = 0; $k -lt 8; $k++) { $maps += @('-map', "$($k + 2):a") }
$pc8 = Join-Path $OutDir 'pc_8a.mp4'
Invoke-MfFfmpeg ($in + @('-filter_complex', '[0][1]overlay=0:0[v]') + $maps + @('-t', $Seconds) + $venc + $aenc + @($pc8))
foreach ($n in 1, 2, 4) {
    $m = @('-map', '0:v'); for ($i = 0; $i -lt $n; $i++) { $m += @('-map', "0:a:$i") }
    Invoke-MfFfmpeg ($hide + @('-i', $pc8) + $m + @('-c', 'copy', (Join-Path $OutDir "pc_${n}a.mp4")))
}
# offsets: track 0 on time, track 1 starts at 0.5 s, track 2 at 1.5 s (media time codes preserved)
$in = $hide + $video
$in += @('-f', 'lavfi', '-i', (Get-MfToneInput 0 $Seconds 0))
$in += @('-f', 'lavfi', '-i', (Get-MfToneInput 1 $Seconds 500))
$in += @('-f', 'lavfi', '-i', (Get-MfToneInput 2 $Seconds 1500))
Invoke-MfFfmpeg ($in + @('-filter_complex', '[0][1]overlay=0:0[v]', '-map', '[v]', '-map', '2:a', '-map', '3:a', '-map', '4:a', '-t', $Seconds) + $venc + $aenc + @((Join-Path $OutDir 'pc_offsets_3a.mp4')))
# neutral names (handler names) + the faststart twin
$in = $hide + $video
for ($k = 0; $k -lt 3; $k++) { $in += @('-f', 'lavfi', '-i', (Get-MfToneInput $k $Seconds 0)) }
$names = 'Alpha', 'Beta', 'Gamma'
$meta = @(); for ($k = 0; $k -lt 3; $k++) { $meta += @("-metadata:s:a:$k", "handler_name=$($names[$k])") }
$base = $in + @('-filter_complex', '[0][1]overlay=0:0[v]', '-map', '[v]', '-map', '2:a', '-map', '3:a', '-map', '4:a', '-t', $Seconds) + $meta + $venc + $aenc
Invoke-MfFfmpeg ($base + @((Join-Path $OutDir 'pc_3a_named.mp4')))
Invoke-MfFfmpeg ($base + @('-movflags', '+faststart', (Join-Path $OutDir 'pc_3a_faststart.mp4')))
# a second, different clip
$in = $hide + $video + @('-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000,aformat=channel_layouts=stereo', '-f', 'lavfi', '-i', 'sine=frequency=660:sample_rate=48000,aformat=channel_layouts=stereo')
Invoke-MfFfmpeg ($in + @('-filter_complex', '[0][1]overlay=0:0[v]', '-map', '[v]', '-map', '2:a', '-map', '3:a', '-t', 12) + $venc + $aenc + @((Join-Path $OutDir 'second_2a.mp4')))
# broken inputs
$bad = Join-Path $OutDir 'bad'; New-Item -ItemType Directory -Force -Path $bad | Out-Null
$src = [IO.File]::ReadAllBytes((Join-Path $OutDir 'second_2a.mp4'))
[IO.File]::WriteAllBytes((Join-Path $bad 'truncated_half.mp4'), $src[0..([int]($src.Length / 2))])
[IO.File]::WriteAllBytes((Join-Path $bad 'truncated_header.mp4'), $src[0..2047])
[IO.File]::WriteAllBytes((Join-Path $bad 'empty.mp4'), [byte[]]@())
$rnd = [byte[]]::new(200000); [Random]::new(7).NextBytes($rnd); [IO.File]::WriteAllBytes((Join-Path $bad 'garbage.mp4'), $rnd)
$rows = foreach ($f in Get-ChildItem -LiteralPath $OutDir -Recurse -File | Where-Object { $_.Extension -eq '.mp4' }) {
    [pscustomobject]@{ path = [IO.Path]::GetRelativePath($OutDir, $f.FullName).Replace('\', '/'); bytes = $f.Length; sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash }
}
[pscustomobject]@{ generated = (Get-Date -Format 'o'); tool = (& ffmpeg -version | Select-Object -First 1); tone_rule = '300+200*k+25*(floor(t*10) mod 8) Hz, amplitude 0.125'; id_strip = '16 bits, 16x16 px blocks, LSB at x=0, luma > 125 = 1'; gop = 60; files = @($rows) } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
Write-Host ('media: {0} files, {1:N1} MiB' -f @($rows).Count, ((@($rows) | Measure-Object bytes -Sum).Sum / 1MB))
exit 0
