#requires -Version 7.0
<#
.SYNOPSIS
  Starts the real MomentForge library window for a MANUAL review of the editor (Task 014, EDIT-UI-R) on SYNTHETIC clips only: a private copy of a few
  corpus files, an isolated data folder, the pinned LGPL FFmpeg folder. The owner's real library, database and recordings are never touched.
  Everything lives in perf-results/task014/demo (ignored by Git). Needs mf-library.exe AND mf-mediahelper.exe (cargo build --release -p editor -p library-app). -SelfCheck starts the window, checks that it is alive and has a window, and stops
  ONLY that process (a launch check, not a review of the interaction).
.EXAMPLE
  pwsh -File scripts/launch-editor-demo.ps1            # opens the window; close it yourself
  pwsh -File scripts/launch-editor-demo.ps1 -SelfCheck # launch check only
#>
[CmdletBinding()]
param([string]$Exe = 'target/release/mf-library.exe', [switch]$SelfCheck, [switch]$Fresh)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$demo = Join-Path $repo 'perf-results/task014/demo'
$clips = Join-Path $demo 'clips'
$data = Join-Path $demo 'data'
$media = Join-Path $repo 'perf-results/task013/media'
if (-not (Test-Path -LiteralPath $Exe)) { Write-Host "BLOCKED: $Exe missing (cargo build --release -p editor -p library-app)"; exit 2 }
# since Task 015 the scan and the fast save run in the helper process, which must sit next to the window program (no silent fall-back)
$helperExe = Join-Path (Split-Path -Parent (Resolve-Path -LiteralPath $Exe).Path) 'mf-mediahelper.exe'
if (-not (Test-Path -LiteralPath $helperExe)) { Write-Host "BLOCKED: $helperExe missing (cargo build --release -p editor -p library-app)"; exit 2 }
# since Task 016 the helper is started only as part of a verified artifact set (mf-artifacts.txt next to it): written here for the build that is going to run
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'write-artifact-manifest.ps1') -Dir (Split-Path -Parent (Resolve-Path -LiteralPath $Exe).Path) | Out-Host
if ($LASTEXITCODE -ne 0) { Write-Host 'BLOCKED: the artifact manifest could not be written'; exit 2 }
if (-not (Test-Path -LiteralPath (Join-Path $media 'film5min.mp4'))) { Write-Host 'BLOCKED: synthetic corpus missing (scripts/make-task013-media.ps1)'; exit 2 }
$dll = Get-ChildItem -LiteralPath (Join-Path $repo 'tools/ffmpeg-lgpl') -Recurse -Filter avcodec-62.dll -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $dll) { Write-Host 'BLOCKED: tools/ffmpeg-lgpl not found'; exit 2 }
if ($Fresh -and (Test-Path -LiteralPath $demo)) {
    $full = [IO.Path]::GetFullPath($demo)
    if ($full.StartsWith([IO.Path]::GetFullPath((Join-Path $repo 'perf-results/task014'))) -and (Split-Path -Leaf $full) -eq 'demo') { Remove-Item -LiteralPath $full -Recurse -Force }
}
New-Item -ItemType Directory -Force -Path $clips, $data | Out-Null
foreach ($f in 'film5min.mp4', 'film_faststart.mp4', 'film_vfr.mp4', 'film_hevc.mp4', 'film_5tracks.mp4') {
    $dst = Join-Path $clips $f
    if (-not (Test-Path -LiteralPath $dst) -and (Test-Path -LiteralPath (Join-Path $media $f))) { Copy-Item -LiteralPath (Join-Path $media $f) -Destination $dst }
}
$argv = @('--data-dir', $data, '--add-folder', $clips, '--ffmpeg-dir', $dll.DirectoryName)
Write-Host ("`"{0}`" {1}" -f (Resolve-Path -LiteralPath $Exe).Path, ($argv -join ' '))
if (-not $SelfCheck) { & $Exe @argv; exit $LASTEXITCODE }
$p = Start-Process -FilePath $Exe -ArgumentList ($argv | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -PassThru
Start-Sleep -Seconds 8
$p.Refresh()
$alive = -not $p.HasExited
$title = if ($alive) { $p.MainWindowTitle } else { '' }
if ($alive) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
Write-Host ("launch check: alive after 8 s = {0}; window title = '{1}'" -f $alive, $title)
exit $(if ($alive -and $title) { 0 } else { 1 })
