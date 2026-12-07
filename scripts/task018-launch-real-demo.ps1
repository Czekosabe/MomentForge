#requires -Version 7.0
<#
.SYNOPSIS
  Task 018: starts the FROZEN, verified build of the real window on the owner's PRIVATE COPIES (R01..R05) with an isolated database, caches and data folder.
  Nothing from the owner's real library, database or the original recordings is used; the originals are never touched. Everything lives in perf-results/task018/private/demo (ignored by Git).
  Checks before the start: the frozen folder holds the exact artifact set (mf-artifacts.txt equals the real file hashes and the generation manifest); the demo copies equal the recorded SHA-256 of the
  private corpus; the data folder is the demo's own. -SelfCheck starts the window, checks that it is alive with a title and stops ONLY that process.
.EXAMPLE
  pwsh -File scripts/task018-launch-real-demo.ps1
#>
[CmdletBinding()]
param([string]$Generation = 'task018-g1', [switch]$SelfCheck)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $repo
$bin = Join-Path $repo "perf-results/task018/frozen-$Generation"
$manifest = Join-Path $repo "perf-results/task018/manifest-$Generation.json"
$priv = Join-Path $repo 'perf-results/task018/private'
$demo = Join-Path $priv 'demo'; $clips = Join-Path $demo 'clips'; $data = Join-Path $demo 'data'
foreach ($f in 'mf-library.exe', 'mf-mediahelper.exe', 'mf-edittool.exe', 'mf-artifacts.txt') { if (-not (Test-Path -LiteralPath (Join-Path $bin $f))) { Write-Host "BLOCKED: $f missing in the frozen folder $bin"; exit 2 } }
if (-not (Test-Path -LiteralPath $manifest)) { Write-Host "BLOCKED: manifest $manifest missing"; exit 2 }
# the frozen binaries equal the generation manifest
$mj = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
foreach ($b in $mj.binaries) {
    $h = (Get-FileHash -LiteralPath (Join-Path $bin $b.path) -Algorithm SHA256).Hash
    if ($h -ne $b.sha256) { Write-Host "BLOCKED: $($b.path) differs from the manifest (frozen generation changed)"; exit 2 }
}
# the artifact set file equals the real hashes (the helper only starts as part of a verified set)
foreach ($line in Get-Content -LiteralPath (Join-Path $bin 'mf-artifacts.txt') | Where-Object { $_ -match '^[0-9A-F]{64}\s+\S+' }) {
    $hh, $nn = $line -split '\s+', 2
    if ((Get-FileHash -LiteralPath (Join-Path $bin $nn.Trim()) -Algorithm SHA256).Hash -ne $hh) { Write-Host "BLOCKED: artifact set mismatch for $nn"; exit 2 }
}
$map = Get-Content -LiteralPath (Join-Path $priv 'corpus-map-private.json') -Raw | ConvertFrom-Json
New-Item -ItemType Directory -Force -Path $clips, $data | Out-Null
foreach ($m in $map) {
    $dst = Join-Path $clips ($m.id + '.mp4')
    if (-not (Test-Path -LiteralPath $dst)) { Copy-Item -LiteralPath (Join-Path $priv ('corpus/' + $m.id + '.mp4')) -Destination $dst }
    if ((Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash -ne $m.sha256) { Write-Host "BLOCKED: demo copy $($m.id) differs from the recorded hash"; exit 2 }
}
$ff = Get-ChildItem -LiteralPath (Join-Path $repo 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1
if (-not $ff) { Write-Host 'BLOCKED: tools/ffmpeg-lgpl not found'; exit 2 }
$exe = Join-Path $bin 'mf-library.exe'
$argv = @('--data-dir', $data, '--add-folder', $clips, '--ffmpeg-dir', $ff.FullName)
Write-Host ("build: {0} (generation {1}, mf-library sha256 {2})" -f $exe, $Generation, (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.Substring(0, 12))
Write-Host ("data folder: {0}`nclips folder (private copies): {1}" -f $data, $clips)
if (-not $SelfCheck) { & $exe @argv; exit $LASTEXITCODE }
$p = Start-Process -FilePath $exe -ArgumentList ($argv | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -PassThru
Start-Sleep -Seconds 8; $p.Refresh()
$alive = -not $p.HasExited; $title = if ($alive) { $p.MainWindowTitle } else { '' }
if ($alive) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
Write-Host ("launch check: alive after 8 s = {0}; window title = '{1}'" -f $alive, $title)
exit $(if ($alive -and $title) { 0 } else { 1 })
