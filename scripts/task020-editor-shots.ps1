#requires -Version 7.0
<#
.SYNOPSIS
  Task 020, UI-LAYOUT-01 (editor): the scripted editor self-test of the real window on a SYNTHETIC clip with `--selftest-shot` (egui's own frame buffer) at several
  window sizes, for one build. Result: <Out>/<size>/r.json + r.png. The clip is a private copy in a temporary folder that is removed afterwards (path checked).
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Out, [string]$Clip = 'perf-results/task013/media/film5min.mp4',
      [string[]]$Sizes = @('1000x640', '1360x820', '1900x1000'), [int]$TimeoutS = 150)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Filter avcodec-62.dll | Select-Object -First 1).DirectoryName
$src = Join-Path $root $Clip
foreach ($s in $Sizes) {
    $d = Join-Path $Out $s; if (Test-Path -LiteralPath $d) { throw "exists, never overwritten: $d" }
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    $scn = Join-Path ([IO.Path]::GetFullPath($env:TEMP)) ('mf-t020-ed-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path "$scn/clips", "$scn/data" | Out-Null
    $dst = Join-Path "$scn/clips" 'selftest.mp4'; Copy-Item -LiteralPath $src -Destination $dst
    $p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$scn/data`"", '--no-scan', '--ffmpeg-dir', "`"$ff`"", '--editor-selftest', "`"$dst`"", '--selftest-ranges', '5-20,60-90', '--out', "`"$(Join-Path $d 'r.json')`"", '--no-audio', '--selftest-shot', '--window-size', $s) -PassThru -WindowStyle Normal
    if (-not $p.WaitForExit($TimeoutS * 1000)) { $p.Kill($true); "${s}: TIMEOUT" } else { "${s}: exit $($p.ExitCode)" }
    $full = [IO.Path]::GetFullPath($scn)
    if ($full.StartsWith([IO.Path]::GetFullPath($env:TEMP)) -and (Split-Path -Leaf $full) -like 'mf-t020-ed-*') { Remove-Item -LiteralPath $full -Recurse -Force }
}
