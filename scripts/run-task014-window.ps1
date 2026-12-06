#requires -Version 7.0
<#
.SYNOPSIS
  Task 014 (EDIT-14R, EDIT-15 window part, EDIT-UI-R): runs the scripted editor self-test of the REAL window (mf-library --editor-selftest) on one
  SYNTHETIC clip, with many open/close cycles and, for H.264, an additional EXACT (re-encoding) save through the window's own save path.

  CRITERIA - registered here BEFORE the first measurement of Task 014 and not changed afterwards (a change = a new, separately named scenario):
   1. Overall self-test status PASS and the process exits by itself within -TimeoutSeconds (no kill).
   2. EDIT-14R lifecycle (checked by the app, judge_cycles): over the cycles after the first, open handles grow by at most 5 per cycle on average,
      and the private memory after the last cycle exceeds the first by at most 20 MiB IN TOTAL (the Task 013 threshold, same scope, no relaxing
      for the larger number of cycles; no working-set trimming anywhere). H.264: >= 30 cycles; HEVC (experimental FFmpeg path): >= 30 cycles.
   3. Written files (H.264 / MP4): 3 fast files (joined d1+d2, separate d1 and d2, tolerance 0.05 s) + 1 exact file whose VIDEO stream duration
      equals d1+d2 within 0.07 s; HEVC: the 3 fast files only (exact is N/A there and reported as such, never as PASS).
   4. The source file's SHA-256 is unchanged; no `.mf-tmp-*` file and no `mf-exact-*` folder is left in the clip folder / TEMP by this run; no
      mf-library / ffmpeg process of this run is left after the exit.
   5. Reported (not judged): CPU time, peak working set, UI frame intervals during saves.
  Exit code 0 = PASS, 1 = FAIL, 2 = BLOCKED (missing binary, FFmpeg or clip).
#>
[CmdletBinding()]
param(
    [string]$Clip = 'film_faststart.mp4',
    [string]$Out = 'perf-results/task014/window-selftest.json',
    [string]$Exe = 'target/release/mf-library.exe',
    [int]$TimeoutSeconds = 900,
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
$scn = Join-Path $tmpRoot ('mf-t014-win-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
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
while (-not $p.HasExited -and $sw.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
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
$isH264 = $Clip -notmatch 'hevc'
$exactName = 'selftest (dokładny).mp4'
$wantFiles = if ($isH264 -and $Clip -like '*.mp4') { 4 } else { 3 }
if ($outs.Count -ne $wantFiles) { $ok = $false; $extra += "expected $wantFiles output files, found $($outs.Count)" }
foreach ($f in $outs) {
    $j = & $ffprobe.FullName -v error -select_streams v:0 -count_packets -show_entries stream=nb_read_packets,duration -show_entries format=duration -of json $f.FullName | ConvertFrom-Json
    if ($f.Name -eq $exactName) {
        $d = [double]$j.streams[0].duration; $want = $d1 + $d2; $good = [math]::Abs($d - $want) -lt 0.07
    } else {
        $d = [double]$j.format.duration; $want = $expect[$f.Name]; $good = $want -and [math]::Abs($d - $want) -lt 0.05
    }
    if (-not $good) { $ok = $false }
    $extra += ("{0}: {1:N3} s (expected {2}), {3} video packets, {4:N1} MiB" -f $f.Name, $d, $want, $j.streams[0].nb_read_packets, ($f.Length / 1MB))
}
$left = @(Get-ChildItem -LiteralPath "$scn/clips" -Force -Filter '.*mf-tmp-*' -ErrorAction SilentlyContinue) + @(Get-ChildItem -LiteralPath $tmpRoot -Directory -Filter 'mf-exact-*' -ErrorAction SilentlyContinue | Where-Object { $_.CreationTime -gt $p.StartTime })
if ($left.Count -gt 0) { $ok = $false; $extra += ("LEFTOVER temporary files/folders: " + (($left | ForEach-Object Name) -join ', ')) } else { $extra += 'no leftover temporary files' }
$stray = @(Get-Process -Name mf-library -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -ge $p.StartTime })
if ($stray.Count -gt 0) { $ok = $false; $extra += 'a process of this run is still alive' }
if ($timedOut) { $ok = $false; $extra += 'TIMED OUT' }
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
if ($full.StartsWith($tmpRoot, [StringComparison]::OrdinalIgnoreCase) -and (Split-Path -Leaf $full) -like 'mf-t014-win-*') { Remove-Item -LiteralPath $full -Recurse -Force }
exit $(if ($ok) { 0 } else { 1 })
