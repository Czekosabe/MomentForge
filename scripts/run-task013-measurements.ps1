#requires -Version 7.0
<#
.SYNOPSIS
  Task 013 (Phase 04-A) measurement runner on the FROZEN directory (mf-library.exe + mf-edittool.exe copied next to each other; FFmpeg libraries and
  tools stay in tools/ffmpeg-lgpl and are hashed by the manifest "natives" section). It never builds.

.DESCRIPTION
  1. BEFORE: free space >= 25 GiB, no leftover test process, manifest Verify, SHA-256 of every synthetic media file against media-manifest.json;
  2. group "timeline_hevc" (budget 15 min): container scan time of seven synthetic files (3 runs each, the tool reports load and scan time itself) and the
     real-window self-test on HEVC 8-bit and HEVC 10-bit (FFmpeg experimental backend);
  3. group "editor_preview" (budget 20 min): real-window self-test (open, ranges, drag, undo/redo, exact seek, preview of the joined ranges, saves) three times on
     the 30 s clip and three times on the 5-minute film (ranges 0:00-1:00 and 4:00-5:00);
  4. group "save_verify" (budget 25 min): the full save/verify scenario set (EDIT-07..12) with the independent checker;
  5. AFTER: every check of (1) again. A single scenario takes at most 20 min, the total at most 60 min.
  Exit code: 0 = every step PASS and every check passed; 1 = something failed; 2 = BLOCKED (precondition). Nothing private is read: only synthetic media.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ManifestPath,
    [string]$RunDir = '',
    [string]$BinDir = 'perf-results/task013/frozen',
    [string]$Media = 'perf-results/task013/media',
    [string[]]$Only = @()
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$binFull = (Resolve-Path -LiteralPath $BinDir).Path
$lib = Join-Path $binFull 'mf-library.exe'
$edit = Join-Path $binFull 'mf-edittool.exe'
foreach ($f in $lib, $edit) { if (-not (Test-Path -LiteralPath $f)) { Write-Host "BLOCKED: $f missing (the runner never builds)"; exit 2 } }
if (-not $RunDir) { $RunDir = 'perf-results/task013/run-' + (Get-Date -Format 'yyyyMMdd-HHmmss') }
$runFull = [IO.Path]::GetFullPath((Join-Path $repo $RunDir))
if (-not $runFull.StartsWith([IO.Path]::GetFullPath((Join-Path $repo 'perf-results')) + [IO.Path]::DirectorySeparatorChar)) { throw "run directory must be below perf-results/: $runFull" }
New-Item -ItemType Directory -Force -Path $runFull | Out-Null
$dll = Get-ChildItem -LiteralPath 'tools/ffmpeg-lgpl' -Recurse -Filter avcodec-62.dll | Select-Object -First 1
if (-not $dll) { Write-Host 'BLOCKED: tools/ffmpeg-lgpl not found'; exit 2 }
$ffDir = $dll.DirectoryName
$mediaFull = (Resolve-Path -LiteralPath $Media).Path
$steps = [System.Collections.Generic.List[object]]::new()
$checks = [System.Collections.Generic.List[object]]::new()
$started = Get-Date
$mfLeftover = 'mf-library', 'mf-edittool'

function Add-MfStep([string]$Group, [string]$Id, [string]$Status, [string]$Detail, $Data = $null) {
    $steps.Add([pscustomobject]@{ group = $Group; id = $Id; status = $Status; detail = $Detail; data = $Data })
    Write-Host ("[{0,-14}] {1,-7} {2} - {3}" -f $Group, $Status, $Id, $Detail)
}
function Add-MfCheck([string]$Phase, [string]$Id, [bool]$Ok, [string]$Detail) {
    $checks.Add([pscustomobject]@{ phase = $Phase; id = $Id; status = $(if ($Ok) { 'PASS' } else { 'FAIL' }); detail = $Detail })
    Write-Host ("[check {0,-6}] {1,-4} {2} - {3}" -f $Phase, $(if ($Ok) { 'PASS' } else { 'FAIL' }), $Id, $Detail)
}
function Test-MfChecks([string]$Phase) {
    $free = (Get-PSDrive -Name ((Get-Item -LiteralPath $repo).PSDrive.Name)).Free / 1GB
    Add-MfCheck $Phase 'free-space' ($free -ge 25) ("{0:N1} GiB free (>= 25 required)" -f $free)
    $left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $mfLeftover -contains $_.ProcessName })
    Add-MfCheck $Phase 'no-leftover-processes' ($left.Count -eq 0) ("{0} leftover process(es)" -f $left.Count)
    $out = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -BinDir $binFull -RequiredBinaries 'mf-library.exe,mf-edittool.exe' 2>&1 | Out-String
    Add-MfCheck $Phase 'manifest-verify' ($LASTEXITCODE -eq 0) (($out -split "`n" | Where-Object { $_ } | Select-Object -Last 1).Trim())
    $mm = Get-Content -LiteralPath (Join-Path $mediaFull 'media-manifest.json') -Raw | ConvertFrom-Json
    $bad = @($mm | Where-Object { (Get-FileHash -LiteralPath (Join-Path $mediaFull $_.path) -Algorithm SHA256).Hash -ne $_.sha256 })
    Add-MfCheck $Phase 'synthetic-media-sha256' ($bad.Count -eq 0) ("{0} files compared, {1} differ" -f @($mm).Count, $bad.Count)
}
function Test-MfBudget([string]$Group, [datetime]$GroupStart, [int]$Minutes) {
    if (((Get-Date) - $GroupStart).TotalMinutes -gt $Minutes) { Add-MfStep $Group 'budget' 'FAIL' "group budget of $Minutes min exceeded"; return $false }
    $true
}
function Get-MfStats([double[]]$v) {
    $s = @($v | Sort-Object)
    [pscustomobject]@{ n = $s.Count; min = $s[0]; median = $s[[int][math]::Floor(($s.Count - 1) / 2)]; max = $s[-1] }
}

Test-MfChecks 'before'
if (@($checks | Where-Object { $_.status -ne 'PASS' }).Count) { Write-Host 'BLOCKED: a precondition check failed'; exit 2 }

# ---------------- group 1: timeline and HEVC ----------------
if (-not $Only -or $Only -contains 'timeline_hevc') {
    $g = Get-Date
    foreach ($f in 'film5min.mp4', 'film_faststart.mp4', 'film_vfr.mp4', 'film_mkv.mkv', 'film_longgop.mp4', 'film_hevc.mp4', 'film_hevc10.mkv') {
        $load = @(); $scan = @(); $wall = @(); $packets = 0; $ok = $true; $why = ''
        for ($i = 0; $i -lt 3; $i++) {
            $sw = [Diagnostics.Stopwatch]::StartNew()
            $o = & $edit scan --ffmpeg-dir $ffDir --input (Join-Path $mediaFull $f) 2>&1 | Out-String
            $sw.Stop()
            if ($LASTEXITCODE -ne 0) { $ok = $false; $why = $o.Trim(); break }
            $j = $o | ConvertFrom-Json
            $load += $j.timing_ms.load; $scan += $j.timing_ms.scan; $wall += $sw.Elapsed.TotalMilliseconds; $packets = $j.video_packets
        }
        if ($ok) {
            Add-MfStep 'timeline_hevc' "scan:$f" 'PASS' ("{0} video packets; scan median {1:N0} ms (load {2:N0} ms); process wall median {3:N0} ms" -f $packets, (Get-MfStats $scan).median, (Get-MfStats $load).median, (Get-MfStats $wall).median) ([pscustomobject]@{ video_packets = $packets; scan_ms = (Get-MfStats $scan); load_ms = (Get-MfStats $load); wall_ms = (Get-MfStats $wall); file_cache = 'warm (files just generated or read)' })
        } else { Add-MfStep 'timeline_hevc' "scan:$f" 'FAIL' $why }
        if (-not (Test-MfBudget 'timeline_hevc' $g 15)) { break }
    }
    foreach ($f in 'film_hevc.mp4', 'film_hevc10.mkv') {
        $out = Join-Path $runFull ("window-$f.json")
        & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'run-task013-window.ps1') -Clip $f -Out $out -Exe $lib 2>&1 | Out-Null
        $code = $LASTEXITCODE
        $r = if (Test-Path -LiteralPath $out) { Get-Content -LiteralPath $out -Raw | ConvertFrom-Json } else { $null }
        Add-MfStep 'timeline_hevc' "window:$f" $(if ($code -eq 0) { 'PASS' } else { 'FAIL' }) ("{0}; open {1:N0} ms; peak working set {2:N0} MiB" -f $(if ($r) { $r.overall } else { 'no result' }), $(if ($r) { $r.phases.editor_open.scan_and_player_open_ms } else { 0 }), $(if ($r) { $r.wrapper.peak_working_set_mib } else { 0 })) ([pscustomobject]@{ result = $out })
    }
}

# ---------------- group 2: editor and preview ----------------
if (-not $Only -or $Only -contains 'editor_preview') {
    $g = Get-Date
    foreach ($case in @(@{ f = 'film_faststart.mp4'; r = '1-3,6-8'; tag = '30s' }, @{ f = 'film5min.mp4'; r = '0-60,240-300'; tag = '5min' })) {
        for ($i = 1; $i -le 3; $i++) {
            $out = Join-Path $runFull ("window-{0}-{1}.json" -f $case.tag, $i)
            & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'run-task013-window.ps1') -Clip $case.f -Ranges $case.r -Out $out -Exe $lib 2>&1 | Out-Null
            $code = $LASTEXITCODE
            $r = if (Test-Path -LiteralPath $out) { Get-Content -LiteralPath $out -Raw | ConvertFrom-Json } else { $null }
            $detail = if ($r) { "{0}; open {1:N0} ms; exact seek {2:N0} ms; UI frame p95 {3:N1} ms max {4:N1} ms; save-joined {5:N0} ms (UI max {6:N1} ms); CPU {7:N1} s; peak WS {8:N0} MiB" -f $r.overall, $r.phases.editor_open.scan_and_player_open_ms, $r.phases.exact_seek_to_first_range.ms_until_position_published, $r.ui_frame_intervals_all_phases.p95_ms, $r.ui_frame_intervals_all_phases.max_ms, $r.phases.save_joined.ms, $r.phases.save_joined.ui_frames_during_save.max_ms, $r.wrapper.process_cpu_seconds, $r.wrapper.peak_working_set_mib } else { 'no result' }
            Add-MfStep 'editor_preview' ("window:{0}#{1}" -f $case.tag, $i) $(if ($code -eq 0) { 'PASS' } else { 'FAIL' }) $detail ([pscustomobject]@{ result = $out })
            if (-not (Test-MfBudget 'editor_preview' $g 20)) { break }
        }
    }

    # lifecycle of the editor: eight further open/close cycles in one process (criteria are written in editor_script.rs::judge_cycles, before the first run)
    foreach ($f in 'film_faststart.mp4', 'film_hevc.mp4') {
        $out = Join-Path $runFull ("window-cycles-$f.json")
        & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'run-task013-window.ps1') -Clip $f -Cycles 8 -Out $out -Exe $lib 2>&1 | Out-Null
        $code = $LASTEXITCODE
        $r = if (Test-Path -LiteralPath $out) { Get-Content -LiteralPath $out -Raw | ConvertFrom-Json } else { $null }
        $cyc = if ($r) { ($r.checks | Where-Object { $_.id -eq 'EDIT-14 lifecycle' } | Select-Object -First 1).detail } else { 'no result' }
        Add-MfStep 'editor_preview' "window-cycles:$f" $(if ($code -eq 0) { 'PASS' } else { 'FAIL' }) $cyc ([pscustomobject]@{ result = $out })
        [void](Test-MfBudget 'editor_preview' $g 20)
    }
}

# ---------------- group 3: save and verify ----------------
if (-not $Only -or $Only -contains 'save_verify') {
    $g = Get-Date
    $json = Join-Path $runFull 'scenarios.json'
    $o = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'run-task013-scenarios.ps1') -Media $mediaFull -Json $json -EditToolPath $edit 2>&1 | Out-String
    $code = $LASTEXITCODE
    $o -split "`n" | Where-Object { $_ -match '^(EDIT|scenarios)' } | ForEach-Object { Write-Host "    $($_.TrimEnd())" }
    $last = ($o -split "`n" | Where-Object { $_ -match '^scenarios:' } | Select-Object -Last 1)
    Add-MfStep 'save_verify' 'scenarios' $(if ($code -eq 0) { 'PASS' } else { 'FAIL' }) ($last.Trim()) ([pscustomobject]@{ result = $json; seconds = ((Get-Date) - $g).TotalSeconds })
    [void](Test-MfBudget 'save_verify' $g 25)
}

Test-MfChecks 'after'
$total = ((Get-Date) - $started).TotalMinutes
$allOk = (@($steps | Where-Object { $_.status -ne 'PASS' }).Count -eq 0) -and (@($checks | Where-Object { $_.status -ne 'PASS' }).Count -eq 0) -and ($total -le 60)
$summary = [pscustomobject]@{ run_dir = $RunDir; started = $started.ToString('o'); minutes = [math]::Round($total, 1); budget_minutes = 60; overall = $(if ($allOk) { 'PASS' } else { 'FAIL' }); steps = $steps; checks = $checks }
$summary | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $runFull 'run-summary.json') -Encoding utf8
Write-Host ("RUN {0}: {1} steps, {2} checks, {3:N1} min" -f $summary.overall, $steps.Count, $checks.Count, $total)
exit $(if ($allOk) { 0 } else { 1 })
