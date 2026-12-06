#requires -Version 7.0
<#
.SYNOPSIS
  A SYNTHETIC HEVC clip (3 s, 1280x720, 30 fps, one AAC track) for the check of the message about an HEVC SOURCE in the export (Task 017-R). Development tool: the local
  ffmpeg with libx265 (not a product component). Never overwrites.
#>
[CmdletBinding()]
param([string]$Out = 'perf-results/task017/l105/source/l105_hevc_src.mp4')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
if (Test-Path -LiteralPath $Out) { throw "$Out exists: not overwritten" }
& ffmpeg -hide_banner -loglevel error -f lavfi -i 'testsrc2=size=1280x720:rate=30:duration=3' -f lavfi -i 'sine=frequency=440:sample_rate=48000:duration=3' -c:v libx265 -preset veryfast -crf 24 -x265-params 'log-level=error:keyint=30' -pix_fmt yuv420p -tag:v hvc1 -c:a aac -b:a 96k $Out
if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed exit $LASTEXITCODE" }
(Get-FileHash -LiteralPath $Out -Algorithm SHA256).Hash
