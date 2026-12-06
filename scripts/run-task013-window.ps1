#requires -Version 7.0
<#
.SYNOPSIS
  Runs the scripted editor self-test of the REAL window (mf-library --editor-selftest) on one SYNTHETIC clip of the Task 013 corpus.
  The clip is copied into a folder this script creates under TEMP (the save writes next to it); the folder is removed at the end after its path
  is checked. Records the process CPU time and peak working set, checks the written files with ffprobe (packet counts and durations of the
  expected 2 s + 3 s selection) and writes <Out> (JSON). Exit code 0 = PASS, 1 = FAIL, 2 = BLOCKED (missing binary, FFmpeg or clip).
#>
[CmdletBinding()]
param(
    [string]$Clip = 'film_faststart.mp4',
    [string]$Out = 'perf-results/task013/window-selftest.json',
    [string]$Exe = 'target/release/mf-library.exe',
    [string]$Ranges = '1-3,6-8',
    [int]$Cycles = 0,
    [switch]$Shot,
    [switch]$Audible
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$src = Join-Path 'perf-results/task013/media' $Clip
if (-not (Test-Path -LiteralPath $Exe) -or -not (Test-Path -LiteralPath $src)) { Write-Host "BLOCKED: missing $Exe or $src"; exit 2 }
$dll = Get-ChildItem -LiteralPath tools/ffmpeg-lgpl -Recurse -Filter avcodec-62.dll -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $dll) { Write-Host 'BLOCKED: tools/ffmpeg-lgpl not found'; exit 2 }
$ffprobe = Get-ChildItem -LiteralPath tools/ffmpeg-lgpl -Recurse -Filter ffprobe.exe -ErrorAction SilentlyContinue | Select-Object -First 1
$tmpRoot = [IO.Path]::GetFullPath($env:TEMP)
$scn = Join-Path $tmpRoot ('mf-t013-win-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path "$scn/clips", "$scn/data" | Out-Null
Copy-Item -LiteralPath $src -Destination (Join-Path "$scn/clips" "selftest$([IO.Path]::GetExtension($Clip))")
$clipPath = (Get-ChildItem -LiteralPath "$scn/clips" -File | Select-Object -First 1).FullName
$before = (Get-FileHash -LiteralPath $clipPath -Algorithm SHA256).Hash
$args2 = @('--data-dir', "$scn/data", '--no-scan', '--ffmpeg-dir', $dll.DirectoryName, '--editor-selftest', $clipPath, '--selftest-ranges', $Ranges, '--out', $Out)
if (-not $Audible) { $args2 += '--no-audio' }
if ($Cycles -gt 0) { $args2 += @('--selftest-cycles', $Cycles) }
if ($Shot) { $args2 += '--selftest-shot' }
$p = Start-Process -FilePath $Exe -ArgumentList $args2 -PassThru -WindowStyle Minimized
$peak = 0.0
$sw = [Diagnostics.Stopwatch]::StartNew()
while (-not $p.HasExited -and $sw.Elapsed.TotalSeconds -lt 240) {
    try { $p.Refresh(); $peak = [math]::Max($peak, $p.PeakWorkingSet64 / 1MB) } catch { }
    Start-Sleep -Milliseconds 250
}
$timedOut = -not $p.HasExited
if ($timedOut) { Stop-Process -Id $p.Id -Force }
$cpu = $null
try { $cpu = $p.TotalProcessorTime.TotalSeconds } catch { }
$res = if (Test-Path -LiteralPath $Out) { Get-Content -LiteralPath $Out -Raw | ConvertFrom-Json } else { $null }
$extra = @()
$ok = $res -and $res.overall -eq 'PASS' -and -not $timedOut
# the written files
$outs = Get-ChildItem -LiteralPath "$scn/clips" -File | Where-Object { $_.Name -like 'selftest (*' } | Sort-Object Name
# the second range's start is dragged 1 s earlier by the script
$rv = [double[]]($Ranges -split '[-,]')
$d1 = $rv[1] - $rv[0]; $d2 = $rv[3] - $rv[2] + 1
$expect = @{}
foreach ($e in 'mp4', 'mkv') { $expect["selftest (cięcie).$e"] = $d1 + $d2; $expect["selftest (cięcie) (1 z 2).$e"] = $d1; $expect["selftest (cięcie) (2 z 2).$e"] = $d2 }
if ($outs.Count -ne 3) { $ok = $false; $extra += "expected 3 output files, found $($outs.Count)" }
foreach ($f in $outs) {
    $j = & $ffprobe.FullName -v error -select_streams v:0 -count_packets -show_entries stream=nb_read_packets -show_entries format=duration -of json $f.FullName | ConvertFrom-Json
    $d = [double]$j.format.duration
    $want = $expect[$f.Name]
    $good = $want -and [math]::Abs($d - $want) -lt 0.05
    if (-not $good) { $ok = $false }
    $extra += ("{0}: {1:N3} s (expected {2}), {3} video packets, {4:N1} MiB" -f $f.Name, $d, $want, $j.streams[0].nb_read_packets, ($f.Length / 1MB))
}
$after = (Get-FileHash -LiteralPath $clipPath -Algorithm SHA256).Hash
if ($before -ne $after) { $ok = $false; $extra += 'SOURCE CHANGED' } else { $extra += 'source SHA-256 unchanged' }
if ($res) {
    $res | Add-Member -NotePropertyName wrapper -NotePropertyValue ([pscustomobject]@{ clip = $Clip; process_cpu_seconds = $cpu; peak_working_set_mib = $peak; timed_out = $timedOut; outputs = $extra; source_sha256 = $before }) -Force
    $res | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $Out -Encoding utf8
}
Write-Host ("window self-test {0}: {1}" -f $Clip, $(if ($ok) { 'PASS' } else { 'FAIL' }))
$extra | ForEach-Object { Write-Host "  $_" }
if ($res) { $res.checks | ForEach-Object { Write-Host ("  [{0}] {1} - {2}" -f $_.status, $_.id, $_.detail) } }
if ($res) { Write-Host ("  CPU {0:N1} s, peak working set {1:N0} MiB" -f $cpu, $peak) }
# remove only the folder this run created (path checked)
$full = [IO.Path]::GetFullPath($scn)
if ($full.StartsWith($tmpRoot, [StringComparison]::OrdinalIgnoreCase) -and (Split-Path -Leaf $full) -like 'mf-t013-win-*') { Remove-Item -LiteralPath $full -Recurse -Force }
exit $(if ($ok) { 0 } else { 1 })
