#requires -Version 7.0
<#
.SYNOPSIS
  Task 012 measurement runner on the FROZEN directory (mf-playtool.exe + the FFmpeg LGPL libraries + the reference ffprobe/ffmpeg copied next to it). It never builds.

.DESCRIPTION
  1. BEFORE: free space >= 25 GiB, no leftover test process, manifest Verify, SHA-256 of the registered criteria blocks (T12-CRITERIA markers in both phase
     documents), of every synthetic media file, size + last-write time of the real clips (metadata only), equality of the frozen reference tools with
     tools/ffmpeg-lgpl;
  2. group "synthetic" (budget 20 min, Media Foundation backend + the editor timeline contract): ply01 ply02 ply05 ply08 ply03r editpre01;
  3. group "hevc" (budget 30 min, FFmpeg backend, hardware decode required): hevc01 hevc02 hevc04 hevc05 hevc03;
  4. group "real_clips" (budget 10 min, owner consent, <= 5 clips, nothing audible, labels only): static reference -> ply13rv -> ply13ra -> reference windows -> evaluator;
  5. AFTER: every check of (1) again, manifest Verify, leftover processes. Single scenario limit 20 min, total 60 min.
  Exit code: 0 = every scenario PASS and every check passed; 1 = a scenario is not PASS or a check failed; 2 = BLOCKED (precondition).
  Private paths: only in the local list file (git-ignored) and the local argument list of child processes; never printed or stored in results.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ManifestPath,
    [string]$RunDir = '',
    [string]$BinDir = 'perf-results/task012/frozen',
    [string]$Media = 'perf-results/task011/media',
    [string]$OldMedia = 'perf-results/task007/media',
    [string]$SeekMedia = 'perf-results/task012/media-seek',
    [string]$SeekHevc = 'perf-results/task012/media-seek-hevc',
    [string]$HevcMedia = 'perf-results/task012/media-hevc',
    [string]$GgSelected = 'perf-results/task010/gg-selected.txt',
    [switch]$SkipSynthetic,
    [switch]$SkipHevc,
    [switch]$SkipGg,
    [string]$ReuseGgStatic = '',    # run 3: static reference (video PTS, track silence maps) of an earlier run on the SAME, unchanged clips; with -Only gg-audio
    [string[]]$Only = @()    # run 2: only these scenarios (comma-separated), everything else is skipped
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$binFull = (Resolve-Path -LiteralPath $BinDir).Path
$playtool = Join-Path $binFull 'mf-playtool.exe'
if (-not (Test-Path -LiteralPath $playtool)) { Write-Host "BLOCKED: $playtool missing (the runner never builds)"; exit 2 }
if (-not $RunDir) { $RunDir = 'perf-results/task012/run-' + (Get-Date -Format 'yyyyMMdd-HHmmss') }
$runFull = [IO.Path]::GetFullPath((Join-Path $repo $RunDir))
if (-not $runFull.StartsWith([IO.Path]::GetFullPath((Join-Path $repo 'perf-results')) + [IO.Path]::DirectorySeparatorChar)) { throw "run directory must be below perf-results/: $runFull" }
New-Item -ItemType Directory -Force -Path $runFull | Out-Null
$ggListFull = Join-Path $repo $GgSelected
# the manifest script hashes *.exe only; the DLLs of the frozen folder are hashed by this runner (snapshot before and after, recorded in run-summary.json)
$MfRequired = 'mf-playtool.exe,ffprobe.exe,ffmpeg.exe'
$MfManifestScripts = 'scripts/run-task012-measurements.ps1,scripts/eval-task012-gg-audio.ps1,scripts/make-task012-media.ps1,scripts/make-task012-hevc-media.ps1,scripts/make-task012-seek-reference.ps1,scripts/make-task012-gg-reference.ps1,scripts/measure-manifest.ps1,scripts/quality.ps1'

function Get-MfCriteriaHash([string]$Doc) {
    $text = Get-Content -LiteralPath $Doc -Raw -Encoding utf8
    $m = [regex]::Match($text, '(?s)<!-- T12-CRITERIA-BEGIN -->(.*?)<!-- T12-CRITERIA-END -->')
    if (-not $m.Success) { throw "criteria markers not found in $Doc" }
    $norm = ($m.Groups[1].Value -replace "`r`n", "`n").Trim()
    $sha = [Security.Cryptography.SHA256]::Create()
    try { -join ($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($norm)) | ForEach-Object { $_.ToString('X2') }) } finally { $sha.Dispose() }
}
function Get-MfDirHashes([string]$Dir) {
    $o = [ordered]@{}
    foreach ($f in Get-ChildItem -LiteralPath $Dir -Recurse -File | Sort-Object FullName) {
        $o[[IO.Path]::GetRelativePath($Dir, $f.FullName).Replace('\', '/')] = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash
    }
    $o
}
function Get-MfGgStat {
    $o = [ordered]@{}
    $i = 0
    if (-not (Test-Path -LiteralPath $ggListFull)) { return $o }
    foreach ($line in Get-Content -LiteralPath $ggListFull) {
        if (-not $line.Trim()) { continue }
        $i++
        $fi = Get-Item -LiteralPath $line.Trim() -ErrorAction SilentlyContinue
        $o["clip-$i"] = if ($fi) { '{0}|{1}' -f $fi.Length, $fi.LastWriteTimeUtc.ToString('o') } else { 'MISSING' }
    }
    $o
}
function Get-MfToolEquality {
    $src = Get-ChildItem -LiteralPath (Join-Path $repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffprobe.exe | Select-Object -First 1
    $o = [ordered]@{}
    foreach ($n in 'ffprobe.exe', 'ffmpeg.exe', 'avutil-60.dll', 'swresample-6.dll', 'avcodec-62.dll', 'avformat-62.dll', 'avdevice-62.dll', 'avfilter-11.dll', 'swscale-9.dll') {
        $a = Join-Path $src.DirectoryName $n
        $b = Join-Path $binFull $n
        $o[$n] = (Test-Path -LiteralPath $a) -and (Test-Path -LiteralPath $b) -and ((Get-FileHash -LiteralPath $a -Algorithm SHA256).Hash -eq (Get-FileHash -LiteralPath $b -Algorithm SHA256).Hash)
    }
    $o
}
function Get-MfLeftover { @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -in 'mf-library', 'mf-libtool', 'mf-playtool', 'ffmpeg', 'ffprobe' } | ForEach-Object { "$($_.ProcessName) pid $($_.Id)" }) }
function Invoke-MfTimed([string]$Exe, [string[]]$ArgList, [string]$StdErr, [int]$TimeoutSec) {
    $p = Start-Process -FilePath $Exe -ArgumentList $ArgList -RedirectStandardError $StdErr -RedirectStandardOutput ($StdErr -replace 'stderr', 'stdout') -PassThru -WindowStyle Hidden
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSec)
    while (-not $p.HasExited -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 200 }
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; return -1 }
    $p.ExitCode
}
function Get-MfSnapshot {
    [ordered]@{
        criteria_a2 = Get-MfCriteriaHash 'docs/phases/PHASE_03_A2_PLAYBACK_ACCURACY.md'
        criteria_b  = Get-MfCriteriaHash 'docs/phases/PHASE_03_B_HEVC_BACKEND.md'
        synthetic   = Get-MfDirHashes (Join-Path $repo $Media)
        old         = Get-MfDirHashes (Join-Path $repo $OldMedia)
        seek        = Get-MfDirHashes (Join-Path $repo $SeekMedia)
        seek_hevc   = Get-MfDirHashes (Join-Path $repo $SeekHevc)
        hevc        = Get-MfDirHashes (Join-Path $repo $HevcMedia)
        real_stat   = Get-MfGgStat
        tools_equal = Get-MfToolEquality
        frozen_files = Get-MfDirHashes $binFull
    }
}
function Test-MfManifest {
    & pwsh -NoProfile -File (Join-Path $repo 'scripts/measure-manifest.ps1') -Action Verify -Path $ManifestPath -BinDir $binFull -RequiredBinaries $MfRequired -Scripts $MfManifestScripts | Out-Null
    $LASTEXITCODE
}
$Only = @($Only | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
function Test-MfWanted([string]$Name) { ($Only.Count -eq 0) -or ($Only -contains $Name) }
$phases = @(); $failures = @(); $scenarioStatus = [ordered]@{}
function Invoke-MfScenario([string]$Group, [string]$Scenario, [string[]]$Extra = @()) {
    $out = Join-Path $runFull "$Scenario.json"
    $err = Join-Path $runFull "$Scenario.stderr.txt"
    $argList = @($Scenario, '--media', (Join-Path $repo $Media), '--media-old', (Join-Path $repo $OldMedia), '--media-seek', (Join-Path $repo $SeekMedia),
        '--media-hevc', (Join-Path $repo $HevcMedia), '--ffmpeg-dir', $binFull, '--out', $out) + $Extra
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $code = Invoke-MfTimed $playtool $argList $err 1200
    $sw.Stop()
    $status = 'NOT RUN'
    if ($code -eq 0 -and (Test-Path -LiteralPath $out)) {
        $j = Get-Content -LiteralPath $out -Raw | ConvertFrom-Json
        $st = @($j.summary.PSObject.Properties | ForEach-Object { $_.Value })
        $status = if ($st.Count -and -not ($st | Where-Object { $_ -ne 'PASS' })) { 'PASS' } elseif ($st -contains 'FAIL') { 'FAIL' } elseif ($st -contains 'BLOCKED') { 'BLOCKED' } else { 'NOT RUN' }
        foreach ($p in $j.summary.PSObject.Properties) { $script:scenarioStatus[$p.Name] = $p.Value }
    }
    elseif ($code -eq -1) { $status = 'FAIL' ; $script:scenarioStatus[$Scenario] = 'FAIL (timeout 20 min)' }
    Write-Host ('[{0}] {1:N1} s exit {2} -> {3}' -f $Scenario, $sw.Elapsed.TotalSeconds, $code, $status)
    $script:phases += [pscustomobject]@{ group = $Group; phase = $Scenario; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); exit_code = $code; status = $status }
    if ($status -ne 'PASS') { $script:failures += "$Scenario $status" }
}

$total = [Diagnostics.Stopwatch]::StartNew()
$free = (Get-PSDrive -Name ([IO.Path]::GetPathRoot($repo).Substring(0, 1))).Free / 1GB
if ($free -lt 25) { Write-Host ("BLOCKED: only {0:N1} GiB free, 25 GiB required" -f $free); exit 2 }
$leftoverBefore = Get-MfLeftover
if ($leftoverBefore.Count) { Write-Host "BLOCKED: leftover processes before the run: $($leftoverBefore -join ', ')"; exit 2 }
$mBefore = Test-MfManifest
if ($mBefore -ne 0) { Write-Host "BLOCKED: manifest Verify before the run = $mBefore"; exit 2 }
$before = Get-MfSnapshot
if ($before.tools_equal.Values -contains $false) { Write-Host 'BLOCKED: the frozen reference tools differ from tools/ffmpeg-lgpl'; exit 2 }
if (-not $SkipGg -and -not (Test-Path -LiteralPath $ggListFull)) { Write-Host 'BLOCKED: real-clip list missing (local, git-ignored)'; exit 2 }
Write-Host ("free space {0:N1} GiB; manifest Verify PASS; snapshot taken" -f $free)

if (-not $SkipSynthetic) {
    foreach ($sc in 'ply01', 'ply02', 'ply05', 'ply08', 'ply03r', 'editpre01') { if (Test-MfWanted $sc) { Invoke-MfScenario 'synthetic' $sc } }
}
if (-not $SkipHevc) {
    foreach ($sc in 'hevc01', 'hevc02', 'hevc04', 'hevc05', 'hevc03') { if (Test-MfWanted $sc) { Invoke-MfScenario 'hevc' $sc } }
}
if (-not $SkipGg -and ((Test-MfWanted 'gg') -or (Test-MfWanted 'gg-audio'))) {
    $gg = Join-Path $runFull 'gg-ref'
    $audioOnly = $Only -contains 'gg-audio'
    $sw = [Diagnostics.Stopwatch]::StartNew()
    if ($audioOnly) {
        if (-not $ReuseGgStatic) { Write-Host 'BLOCKED: -Only gg-audio needs -ReuseGgStatic'; exit 2 }
        New-Item -ItemType Directory -Force -Path $gg | Out-Null
        Get-ChildItem -LiteralPath (Join-Path $repo $ReuseGgStatic) -File | Where-Object { $_.Name -notlike '*.windows.json' } | Copy-Item -Destination $gg
        $c1 = 0
    }
    else {
        & pwsh -NoProfile -File (Join-Path $repo 'scripts/make-task012-gg-reference.ps1') -Phase Static -List $ggListFull -OutDir $gg | Out-Null
        $c1 = $LASTEXITCODE
    }
    $sw.Stop(); $phases += [pscustomobject]@{ group = 'real_clips'; phase = 'reference-static'; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); exit_code = $c1; status = if ($c1 -eq 0) { 'PASS' } else { 'FAIL' } }
    if ($c1 -ne 0) { $failures += "reference-static exit $c1" }
    if (-not $audioOnly) { Invoke-MfScenario 'real_clips' 'ply13rv' @('--gg-list', $ggListFull, '--gg-ref', $gg) }
    Invoke-MfScenario 'real_clips' 'ply13ra' @('--gg-list', $ggListFull)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    & pwsh -NoProfile -File (Join-Path $repo 'scripts/make-task012-gg-reference.ps1') -Phase Windows -List $ggListFull -OutDir $gg -PlaytoolJson (Join-Path $runFull 'ply13ra.json') | Out-Null
    $c2 = $LASTEXITCODE
    & pwsh -NoProfile -File (Join-Path $repo 'scripts/eval-task012-gg-audio.ps1') -PlaytoolJson (Join-Path $runFull 'ply13ra.json') -RefDir $gg -Out (Join-Path $runFull 'gg-audio-evaluation.json') | Out-Null
    $c3 = $LASTEXITCODE
    $sw.Stop(); $phases += [pscustomobject]@{ group = 'real_clips'; phase = 'reference-windows+evaluator'; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); exit_code = "$c2/$c3"; status = if ($c2 -eq 0 -and $c3 -eq 0) { 'PASS' } else { 'FAIL' } }
    if ($c2 -ne 0 -or $c3 -ne 0) { $failures += "reference-windows exit $c2, evaluator exit $c3 (evaluator exit != 0 means the diagnosis found a FAIL class or was BLOCKED)" }
}

# ---- after ------------------------------------------------------------------------------------------------------------------------------------
$total.Stop()
$mAfter = Test-MfManifest
$after = Get-MfSnapshot
$same = (($before | ConvertTo-Json -Depth 6 -Compress) -eq ($after | ConvertTo-Json -Depth 6 -Compress))
$leftoverAfter = Get-MfLeftover
if ($mAfter -ne 0) { $failures += "manifest Verify after the run = $mAfter" }
if (-not $same) { $failures += 'criteria / media / real-clip metadata / reference tools changed during the run' }
if ($leftoverAfter.Count) { $failures += "leftover processes after the run: $($leftoverAfter -join ', ')" }
$budget = [ordered]@{}
foreach ($g in 'synthetic', 'hevc', 'real_clips') {
    $secs = ($phases | Where-Object { $_.group -eq $g } | Measure-Object seconds -Sum).Sum
    $limit = @{ synthetic = 1200; hevc = 1800; real_clips = 600 }[$g]
    $budget[$g] = [ordered]@{ seconds = [math]::Round([double]$secs, 1); limit_seconds = $limit; within = ([double]$secs -le $limit) }
    if ([double]$secs -gt $limit) { $failures += "budget exceeded: $g $([math]::Round([double]$secs, 1)) s > $limit s" }
}
if ($total.Elapsed.TotalSeconds -gt 3600) { $failures += 'total budget 60 min exceeded' }
if (($phases | Measure-Object seconds -Maximum).Maximum -gt 1200) { $failures += 'single scenario above 20 min' }
$result = [ordered]@{
    finished_utc = [DateTime]::UtcNow.ToString('o'); total_seconds = [math]::Round($total.Elapsed.TotalSeconds, 1)
    manifest_verify_before = $mBefore; manifest_verify_after = $mAfter; unchanged_during_run = $same
    leftover_before = $leftoverBefore; leftover_after = $leftoverAfter
    scenario_status = $scenarioStatus; phases = $phases; budgets = $budget; failures = $failures
    criteria_sha256 = [ordered]@{ a2 = $before.criteria_a2; b = $before.criteria_b }
    frozen_files_sha256 = $before.frozen_files
    real_clip_metadata_unchanged = (($before.real_stat | ConvertTo-Json -Compress) -eq ($after.real_stat | ConvertTo-Json -Compress))
}
$result | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run-summary.json') -Encoding utf8
$result | ConvertTo-Json -Depth 6 | Write-Host
if ($failures.Count) { exit 1 } else { exit 0 }
