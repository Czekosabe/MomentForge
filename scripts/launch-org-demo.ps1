#requires -Version 7.0
<#
.SYNOPSIS
  Starts the real MomentForge library window on a SYNTHETIC library of 1 000 records that already has organisation data (Task 023): 8 tags, 6 manual
  collections, notes on every 20th clip and one smart collection ("Tag 1 lub 2, nie ulubione"). The clip files do not exist (the records are synthetic), so
  nothing can be played or decoded; the demo is for the organisation: sidebar sections, tags, collections, grouping (Grupuj: gra / miesiąc / folder),
  searching in notes, the rule editor ("+ Nowa inteligentna kolekcja..."), the bulk bar (tick clips with Ctrl/Shift+click or "Zaznacz załadowane").
  The owner's real library and recordings are never touched: an isolated data folder in perf-results/task023/demo (ignored by Git).
  -SelfCheck starts the window, checks that it is alive and has a title after 8 s, and stops ONLY that process.
.EXAMPLE
  pwsh -File scripts/launch-org-demo.ps1            # opens the window; close it yourself
  pwsh -File scripts/launch-org-demo.ps1 -SelfCheck # launch check only
#>
[CmdletBinding()]
param([string]$BinDir = 'target/release', [switch]$SelfCheck, [switch]$Fresh)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $repo
$exe = Join-Path $BinDir 'mf-library.exe'
$tool = Join-Path $BinDir 'mf-libtool.exe'
foreach ($f in $exe, $tool) { if (-not (Test-Path -LiteralPath $f)) { Write-Host "BLOCKED: $f missing (cargo build --release -p library -p library-app)"; exit 2 } }
$perf = [IO.Path]::GetFullPath((Join-Path $repo 'perf-results/task023'))
$demo = [IO.Path]::GetFullPath((Join-Path $perf 'demo'))
if ($Fresh -and (Test-Path -LiteralPath $demo) -and $demo.StartsWith($perf + [IO.Path]::DirectorySeparatorChar) -and (Split-Path -Leaf $demo) -eq 'demo') { Remove-Item -LiteralPath $demo -Recurse -Force }
$data = Join-Path $demo 'data'
$db = Join-Path $data 'db/library.db'
if (-not (Test-Path -LiteralPath $db)) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $db) | Out-Null
    & $tool gen-db --db $db --n 1000 --org | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Host 'BLOCKED: gen-db failed'; exit 2 }
    & $tool seed-smart --db $db --name 'Tag 1 lub 2, nie ulubione' --rule 'all(any(tag:any:1,tag:any:2),not(fav:is:1))' | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Host 'BLOCKED: seed-smart failed'; exit 2 }
}
$argv = @('--data-dir', $data, '--no-thumbs', '--no-audio', '--no-watch')
Write-Host ("`"{0}`" {1}" -f (Resolve-Path -LiteralPath $exe).Path, ($argv -join ' '))
if (-not $SelfCheck) { & $exe @argv; exit $LASTEXITCODE }
$p = Start-Process -FilePath $exe -ArgumentList ($argv | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -PassThru
Start-Sleep -Seconds 8
$p.Refresh()
$alive = -not $p.HasExited
$title = if ($alive) { $p.MainWindowTitle } else { '' }
if ($alive) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
Write-Host ("launch check: alive after 8 s = {0}; window title = '{1}'" -f $alive, $title)
exit $(if ($alive -and $title) { 0 } else { 1 })
