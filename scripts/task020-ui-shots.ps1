#requires -Version 7.0
<#
.SYNOPSIS
  Task 020, UI-LAYOUT-01 / UI-ABOUT-01: scripted window screenshots (egui's own frame buffer, not the monitor) of one build on SYNTHETIC clips, at several window sizes and
  pixel scales (the scale is the program's own --ppp option: no Windows setting is changed). Runs `mf-library --ui-review` which also expands the filters, shows the
  empty-result state and opens the About window (builds from Task 020 on; an older build ends after the steps it knows).
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Clips,
      [string[]]$Sizes = @('1000x640', '1360x820', '1900x1000'), [double[]]$Ppps = @(1.0), [int]$TimeoutS = 150)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$rows = foreach ($s in $Sizes) { foreach ($p in $Ppps) {
    $tag = "$s-ppp$p"; $d = Join-Path $Out $tag; if (Test-Path -LiteralPath $d) { throw "exists, never overwritten: $d" }
    New-Item -ItemType Directory -Force -Path (Join-Path $d 'shots') | Out-Null
    $pr = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$(Join-Path $d 'data')`"", '--add-folder', "`"$Clips`"", '--ffmpeg-dir', "`"$ff`"", '--no-audio', '--no-watch', '--ui-review', "`"$(Join-Path $d 'shots')`"", '--window-size', $s, '--ppp', "$p") -PassThru -WindowStyle Normal
    $done = $pr.WaitForExit($TimeoutS * 1000)
    if (-not $done) { $pr.Kill($true) }
    [pscustomobject]@{ tag = $tag; exited = $done; exit = $(if ($done) { $pr.ExitCode } else { $null }); shots = @(Get-ChildItem -LiteralPath (Join-Path $d 'shots') -Filter *.png | ForEach-Object Name) }
} }
$rows | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Out 'summary.json') -Encoding utf8
$rows | ForEach-Object { "$($_.tag): exited=$($_.exited) exit=$($_.exit) shots=$($_.shots.Count)" }
