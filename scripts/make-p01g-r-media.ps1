#requires -Version 7.0
<#
.SYNOPSIS
  Deterministic SYNTHETIC test media for P01-G closure (Task 008): position-coded multitrack audio (G09R), container-level audio offsets, tracks with
  different properties and metadata (L-39), variable frame rate, NTSC rate. Uses the local ffmpeg ONLY as a development tool (GPL build; not a product
  component). No microphone, no applications, no private clips. Writes <OutDir>/media-manifest.json (name, bytes, SHA-256, tool, ffprobe facts).

  Position-coded audio: audio track k (0-based) carries a sine whose frequency at media time t is
      f(k, t) = 300 + 200 k + 25 * (floor(t / 4 s) mod 8)  Hz        (mono, amplitude 0.125; the player upmixes to stereo: 0.0884 per channel)
  so the sample content identifies BOTH the track (base frequency) and the position (segment, 4 s long, repeats every 32 s).
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task008/media', [int]$Seconds = 60)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
function Invoke-MfFfmpeg([string[]]$ffArgs) { & ffmpeg @ffArgs; if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit $LASTEXITCODE): $($ffArgs -join ' ')" } }
function Get-MfPosToneExpr([int]$k) { "aevalsrc='0.125*sin(2*PI*(" + (300 + 200 * $k) + "+25*mod(floor(t/4),8))*t)':s=48000:c=mono:d=$Seconds" }
function New-MfPosInputs([int]$tracks, [double[]]$offsets) {
    $a = @('-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', "testsrc2=size=640x360:rate=30:duration=$Seconds,format=yuv420p")
    for ($i = 0; $i -lt $tracks; $i++) {
        if ($offsets -and $offsets[$i] -gt 0) { $a += @('-itsoffset', ([double]$offsets[$i]).ToString([cultureinfo]::InvariantCulture)) }
        $a += @('-f', 'lavfi', '-i', (Get-MfPosToneExpr $i))
    }
    $a
}
$venc = @('-c:v', 'libx264', '-preset', 'veryfast', '-crf', '28', '-g', '30', '-bf', '2')
# position-coded multitrack files, MP4 and MKV, 1/2/4/8 tracks
foreach ($n in 1, 2, 4, 8) {
    $maps = @('-map', '0:v'); for ($i = 0; $i -lt $n; $i++) { $maps += @('-map', "$($i + 1):a") }
    foreach ($ext in 'mp4', 'mkv') {
        Invoke-MfFfmpeg ((New-MfPosInputs $n $null) + $maps + $venc + @('-c:a', 'aac', '-b:a', '96k', '-t', $Seconds, (Join-Path $OutDir "pos_${n}a.$ext")))
    }
}
# container-level offset: audio track 1 starts 0.25 s late (input offset), track 0 at 0
foreach ($ext in 'mp4', 'mkv') {
    Invoke-MfFfmpeg ((New-MfPosInputs 2 @(0, 0.25)) + @('-map', '0:v', '-map', '1:a', '-map', '2:a') + $venc + @('-c:a', 'aac', '-b:a', '96k', '-t', $Seconds, (Join-Path $OutDir "pos_offset.$ext")))
}
# tracks with different properties and metadata (identity must not depend on enumeration order)
foreach ($ext in 'mp4', 'mkv') {
    $m = @('-map', '0:v', '-map', '1:a', '-map', '2:a', '-map', '3:a', '-map', '4:a')
    $p = @('-ar:a:0', '48000', '-ac:a:0', '1', '-ar:a:1', '44100', '-ac:a:1', '2', '-ar:a:2', '48000', '-ac:a:2', '2', '-ar:a:3', '32000', '-ac:a:3', '1',
        '-metadata:s:a:0', 'language=eng', '-metadata:s:a:0', 'title=Game', '-metadata:s:a:1', 'language=pol', '-metadata:s:a:1', 'title=Chat',
        '-metadata:s:a:3', 'language=deu', '-metadata:s:a:3', 'title=Mic')
    Invoke-MfFfmpeg ((New-MfPosInputs 4 $null) + $m + $venc + @('-c:a', 'aac', '-b:a', '96k') + $p + @('-t', $Seconds, (Join-Path $OutDir "props_4a.$ext")))
}
# frame-rate facts: variable frame rate (frames 3,8,13,... dropped, original time stamps kept), NTSC 30000/1001, 60 fps CFR
foreach ($ext in 'mp4', 'mkv') {
    Invoke-MfFfmpeg @('-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=size=640x360:rate=60:duration=20,format=yuv420p', '-f', 'lavfi', '-i', (Get-MfPosToneExpr 0),
        '-vf', "select='not(eq(mod(n,5),3))'", '-fps_mode', 'vfr', '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '28', '-c:a', 'aac', '-t', '20', (Join-Path $OutDir "vfr.$ext"))
    Invoke-MfFfmpeg @('-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=size=640x360:rate=30000/1001:duration=20,format=yuv420p', '-f', 'lavfi', '-i', (Get-MfPosToneExpr 0),
        '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '28', '-c:a', 'aac', '-t', '20', (Join-Path $OutDir "ntsc.$ext"))
    Invoke-MfFfmpeg @('-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=size=640x360:rate=60:duration=20,format=yuv420p', '-f', 'lavfi', '-i', (Get-MfPosToneExpr 0),
        '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '28', '-bf', '2', '-c:a', 'aac', '-t', '20', (Join-Path $OutDir "cfr60.$ext"))
}
# manifest
$rows = Get-ChildItem -LiteralPath $OutDir -File | Where-Object { $_.Name -ne 'media-manifest.json' } | Sort-Object Name | ForEach-Object {
    [pscustomobject]@{ path = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash }
}
[pscustomobject]@{ generated = (Get-Date -Format 'o'); tool = (& ffmpeg -version | Select-Object -First 1); position_code = 'f(k,t) = 300 + 200k + 25*(floor(t/4) mod 8) Hz, mono, amplitude 0.125'; files = @($rows) } |
    ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $OutDir 'media-manifest.json') -Encoding utf8
"files: $(@($rows).Count)"
