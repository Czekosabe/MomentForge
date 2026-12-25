#requires -Version 7.0
<#
.SYNOPSIS
  Task 055: screenshots of the application's OWN window (egui's render buffer through --shot-dir) on an isolated profile with a fictional library.
.DESCRIPTION
  For every shot: a fresh data folder, the fixture folder of synthetic clips (perf-results/task055/ui/fixture) as the library, the given window size, scale, language
  and screen. The process is started here, asked for one screenshot (DIR/<name>.req -> <name>.png) and stopped by pid. No desktop, no other window and no private
  library is ever captured: the picture is what this window itself rendered.
  A shot is "name|WxH|ppp|lang|screen" (lang pl|en, screen start|library|recording, ppp 0 = system scale of the process).
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)][string]$Exe,
  [Parameter(Mandatory)][string]$Label,
  [Parameter(Mandatory)][string[]]$Shots,
  [int]$SettleSeconds = 7,
  [string]$Extra = '',
  [string]$OutRoot = 'perf-results/task055/ui'
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot 'mf-evidence-paths.ps1')
$run = New-MfRunFolder -Dir $OutRoot -Stem $Label
$fixture = (Resolve-Path -LiteralPath 'perf-results/task055/ui/fixture').Path
$ffdir = (Resolve-Path -LiteralPath 'tools/ffmpeg-lgpl/n8.1/ffmpeg-n8.1-latest-win64-lgpl-shared-8.1/bin').Path
foreach ($spec in ($Shots | ForEach-Object { $_ -split "," })) {
  $f = $spec -split '\|'
  $name = $f[0]; $size = $f[1]; $ppp = [double]$f[2]; $lang = $f[3]; $screen = $f[4]
  $data = Join-Path $run "data-$name"
  $reqDir = Join-Path $run "req-$name"
  New-Item -ItemType Directory -Force -Path $data, $reqDir | Out-Null
  $locale = if ($lang -eq 'en') { 'en-US' } else { 'pl-PL' }
  $argv = @('--data-dir', $data, '--add-folder', $fixture, '--no-audio', '--no-watch', '--window-size', $size, '--shot-dir', $reqDir, '--ui-languages', $locale, '--ffmpeg-dir', $ffdir, '--screen', $screen)
  if ($ppp -gt 0) { $argv += @('--ppp', "$ppp") }
  if ($Extra) { $argv += ($Extra -split ' ') }
  $p = Start-Process -FilePath $Exe -ArgumentList $argv -PassThru
  $t0 = $p.StartTime
  try {
    Start-Sleep -Seconds $SettleSeconds
    New-Item -ItemType File -Force -Path (Join-Path $reqDir "$name.req") | Out-Null
    $png = Join-Path $reqDir "$name.png"
    $end = (Get-Date).AddSeconds(25)
    while (-not (Test-Path -LiteralPath $png) -and (Get-Date) -lt $end -and -not $p.HasExited) { Start-Sleep -Milliseconds 300 }
    Start-Sleep -Milliseconds 400
    if (Test-Path -LiteralPath $png) { Copy-Item -LiteralPath $png -Destination (Join-Path $run "$name.png"); "$name OK" } else { "$name NO-IMAGE (exited=$($p.HasExited))" }
  } finally {
    $q = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
    if ($q -and $q.StartTime -eq $t0) { Stop-Process -Id $p.Id -Force }
  }
}
"run folder: $run"
