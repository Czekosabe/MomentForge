#requires -Version 7.0
<#
.SYNOPSIS
  Deterministic corpus of REAL media files for the Phase 02-A library tests and benchmarks (Task 009): MP4 / MKV / WebM, several resolutions and
  lengths, 0-2 audio tracks, Unicode names, sub-folders, files without a duration (fragmented MP4), HEVC (not playable by the limited player),
  and deliberately damaged / unsupported files. Uses the local ffmpeg ONLY as a development tool (GPL build; never a product component).
  No private clips, no real applications, no microphone: all picture and sound is generated (testsrc2, sine).
  Writes <OutDir>/corpus-manifest.json (name, bytes, SHA-256).
#>
[CmdletBinding()]
param([string]$OutDir = 'perf-results/task009/corpus')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) { throw 'ffmpeg not found on PATH (needed only to generate test media)' }
# the output directory must be the task's own, below the repository
$full = [IO.Path]::GetFullPath((Join-Path $repo $OutDir))
if (-not $full.StartsWith($repo, [StringComparison]::OrdinalIgnoreCase)) { throw "refusing an output directory outside the repository: $full" }
New-Item -ItemType Directory -Force -Path $full | Out-Null

function Invoke-MfFfmpeg([string[]]$ffArgs) { & ffmpeg -hide_banner -loglevel error -y @ffArgs; if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed (exit ${LASTEXITCODE}): $($ffArgs -join ' ')" } }
function New-MfClip([string]$Path, [int]$Seconds, [string]$Size, [int]$Fps, [int]$AudioTracks, [string]$Codec, [string]$Created, [int]$Seed, [string[]]$Extra = @()) {
    $dir = Split-Path -Parent $Path; New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $a = @('-f', 'lavfi', '-i', "testsrc2=size=${Size}:rate=${Fps}:duration=${Seconds},format=yuv420p")
    for ($i = 0; $i -lt $AudioTracks; $i++) { $a += @('-f', 'lavfi', '-i', "sine=frequency=$(300 + 100 * $Seed + 200 * $i):sample_rate=48000:duration=${Seconds},aformat=channel_layouts=stereo") }
    $a += @('-map', '0:v'); for ($i = 0; $i -lt $AudioTracks; $i++) { $a += @('-map', "$($i + 1):a") }
    switch ($Codec) {
        'h264' { $a += @('-c:v', 'libx264', '-preset', 'ultrafast', '-crf', '28', '-g', ([string]($Fps * 2)), '-pix_fmt', 'yuv420p') }
        'hevc' { $a += @('-c:v', 'libx265', '-preset', 'ultrafast', '-crf', '30', '-x265-params', 'log-level=error') }
        'vp9'  { $a += @('-c:v', 'libvpx-vp9', '-deadline', 'realtime', '-cpu-used', '8', '-b:v', '1M') }
    }
    if ($AudioTracks -gt 0) { $a += @('-c:a', $(if ($Codec -eq 'vp9') { 'libopus' } else { 'aac' }), '-b:a', '96k') }
    if ($Created) { $a += @('-metadata', "creation_time=$Created") }
    Invoke-MfFfmpeg ($a + $Extra + @($Path))
}

# --- games/ : two "games" in sub-folders, a Unicode folder ------------------------------------------------------------------------------
$g = Join-Path $full 'games'
New-MfClip (Join-Path $g 'Brickfall\Brickfall 2026-11-20 18-30-00.mp4') 6 '1920x1080' 60 2 'h264' '2026-11-20T18:30:00Z' 1
New-MfClip (Join-Path $g 'Brickfall\Brickfall 2026-11-21 20-05-12.mp4') 10 '1280x720' 30 1 'h264' '2026-11-21T20:05:12Z' 2
New-MfClip (Join-Path $g 'Brickfall\Brickfall 1440p.mp4') 4 '2560x1440' 60 2 'h264' '2026-11-22T09:00:00Z' 3
New-MfClip (Join-Path $g 'Skyforge\Skyforge ace.mkv') 6 '1920x1080' 60 2 'h264' '2026-11-23T21:15:00Z' 4
New-MfClip (Join-Path $g 'Skyforge\Skyforge clutch.webm') 5 '1280x720' 30 1 'vp9' '2026-11-24T22:00:00Z' 5
New-MfClip (Join-Path $g ([string]::Concat('Zażółć ', [char]0x8A66, [char]0x5408, '\clip ąęść ', [char]0x8A66, [char]0x5408, '.mp4'))) 5 '1280x720' 30 2 'h264' '2026-11-25T12:00:00Z' 6
# --- misc/ : no audio, HEVC, no creation time, fragmented (no duration in the header) ----------------------------------------------------
$m = Join-Path $full 'misc'
New-MfClip (Join-Path $m 'no_audio.mp4') 4 '1280x720' 30 0 'h264' '2026-11-26T08:00:00Z' 7
New-MfClip (Join-Path $m 'hevc.mp4') 4 '1920x1080' 30 1 'hevc' '2026-11-26T09:00:00Z' 8
New-MfClip (Join-Path $m 'no_date.mp4') 4 '1280x720' 30 1 'h264' '' 9 -Extra @('-map_metadata', '-1')
New-MfClip (Join-Path $m 'fragmented.mp4') 5 '1280x720' 30 1 'h264' '' 10 -Extra @('-movflags', 'frag_keyframe+empty_moov+default_base_moof')
New-MfClip (Join-Path $m 'three_audio.mkv') 5 '1280x720' 30 3 'h264' '2026-11-27T10:00:00Z' 11
# --- bad/ : damaged and unsupported ---------------------------------------------------------------------------------------------------------
$b = Join-Path $full 'bad'; New-Item -ItemType Directory -Force -Path $b | Out-Null
$src = [IO.File]::ReadAllBytes((Join-Path $g 'Brickfall\Brickfall 2026-11-21 20-05-12.mp4'))
[IO.File]::WriteAllBytes((Join-Path $b 'truncated_half.mp4'), $src[0..([int]($src.Length / 2))])
[IO.File]::WriteAllBytes((Join-Path $b 'truncated_header.mp4'), $src[0..2047])
[IO.File]::WriteAllBytes((Join-Path $b 'empty.mp4'), [byte[]]@())
$rnd = [byte[]]::new(100000); [Random]::new(7).NextBytes($rnd); [IO.File]::WriteAllBytes((Join-Path $b 'garbage.mp4'), $rnd)
$mid = $src.Clone(); $r2 = [Random]::new(11); for ($i = 0; $i -lt 200; $i++) { $mid[[int]($src.Length * 0.4) + $i * 37] = [byte]$r2.Next(256) }
[IO.File]::WriteAllBytes((Join-Path $b 'corrupt_middle.mp4'), $mid)
[IO.File]::WriteAllBytes((Join-Path $b 'unsupported.avi'), [Text.Encoding]::ASCII.GetBytes('RIFF....AVI LIST'))
[IO.File]::WriteAllText((Join-Path $b 'notes.txt'), 'not a media file')
# --- manifest ---------------------------------------------------------------------------------------------------------------------------------
$rows = foreach ($f in Get-ChildItem -LiteralPath $full -Recurse -File | Where-Object { $_.Name -ne 'corpus-manifest.json' }) {
    [pscustomobject]@{ path = [IO.Path]::GetRelativePath($full, $f.FullName).Replace('\', '/'); bytes = $f.Length; sha256 = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash }
}
[pscustomobject]@{ generated = (Get-Date -Format 'o'); tool = (& ffmpeg -version | Select-Object -First 1); files = @($rows) } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $full 'corpus-manifest.json') -Encoding utf8
Write-Host ('corpus: {0} files, {1:N1} MiB in {2}' -f @($rows).Count, ((@($rows) | Measure-Object bytes -Sum).Sum / 1MB), $full)
exit 0
