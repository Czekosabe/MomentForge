#requires -Version 7.0
<#
.SYNOPSIS
  Phase 03-A (Task 011) measurement runner on the FROZEN release binaries (mf-playtool, mf-library, mf-libtool). It never builds anything.

.DESCRIPTION
  1. verifies the measurement manifest, records the SHA-256 of the registered criteria block of docs/phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md
     (T11-CRITERIA markers), the SHA-256 of every synthetic media file, and size + last-write time of the real clips (never their content);
  2. PLY-01..PLY-12 (+ PLY-14 evidence): mf-playtool all on SYNTHETIC media. Automated checks are INAUDIBLE (simulated device; digital silence on the
     real endpoint). Budget 30 min (group "player_synthetic");
  3. PLY-13 (optional, owner consent: <= 5 real clips, decode without audible output, +10 min, group "real_clips"): paths come from a local list file
     and are never printed or stored in the results;
  4. UI-R01 renderer cost matrix (mf-library --render-probe), IO-01 (mf-library --io-probe), LIB-14R2 (mf-library --bench scroll cold/warm on a
     fresh 1000-entry library) and one informational run with the handle census (group "renderer_library", budget 15 min);
  5. verifies the manifest, the criteria hash, the media hashes and the real-clip metadata AGAIN and checks that no test process is left.
  Exit code: 0 = completed and every after-check passed; 1 = an after-check or a step failed; 2 = BLOCKED (precondition).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ManifestPath,
    [string]$RunDir = '',
    [string]$BinDir = 'perf-results/task011/target-frozen/release',
    [string]$Media = 'perf-results/task011/media',
    [string]$OldMedia = 'perf-results/task007/media',
    [string]$Corpus = 'perf-results/task009/corpus',
    [string]$GgSelected = 'perf-results/task010/gg-selected.txt',
    [string]$CriteriaDoc = 'docs/phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md',
    [int]$Clips = 1000,
    [int]$ScrollSecs = 8,
    [int]$IdleSecs = 10,
    [int]$ScrollPasses = 4,
    [switch]$SkipGg,
    [switch]$SkipLibrary
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$binFull = (Resolve-Path -LiteralPath $BinDir).Path
$playtool = Join-Path $binFull 'mf-playtool.exe'
$app = Join-Path $binFull 'mf-library.exe'
$libtool = Join-Path $binFull 'mf-libtool.exe'
foreach ($f in $playtool, $app, $libtool) { if (-not (Test-Path -LiteralPath $f)) { Write-Host "BLOCKED: $f missing (build the frozen release binaries first; the runner never builds)"; exit 2 } }
if (-not $RunDir) { $RunDir = 'perf-results/task011/run-' + (Get-Date -Format 'yyyyMMdd-HHmmss') }
$runFull = [IO.Path]::GetFullPath((Join-Path $repo $RunDir))
if (-not $runFull.StartsWith([IO.Path]::GetFullPath((Join-Path $repo 'perf-results')) + [IO.Path]::DirectorySeparatorChar)) { throw "run directory must be below perf-results/: $runFull" }
$mediaFull = (Resolve-Path -LiteralPath (Join-Path $repo $Media)).Path
$oldMediaFull = (Resolve-Path -LiteralPath (Join-Path $repo $OldMedia)).Path
New-Item -ItemType Directory -Force -Path $runFull | Out-Null
$workFull = Join-Path $runFull 'work'
$ggListFull = Join-Path $repo $GgSelected

function Get-MfCriteriaHash([string]$Doc) {
    $text = Get-Content -LiteralPath $Doc -Raw -Encoding utf8
    $m = [regex]::Match($text, '(?s)<!-- T11-CRITERIA-BEGIN -->(.*?)<!-- T11-CRITERIA-END -->')
    if (-not $m.Success) { throw 'criteria markers not found' }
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
# Size and last-write time ONLY (metadata; the content of the real clips is never hashed or copied by this runner).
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
function Get-MfLeftover { @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -in 'mf-library', 'mf-libtool', 'mf-playtool', 'ffmpeg', 'ffprobe' } | ForEach-Object { "$($_.ProcessName) pid $($_.Id)" }) }
# Starts one of OUR binaries, waits at most TimeoutSec, kills only the process it started on timeout. Returns the exit code (-1 = timed out).
function Invoke-MfTimed([string]$Exe, [string[]]$ArgList, [string]$StdErr, [int]$TimeoutSec) {
    $p = Start-Process -FilePath $Exe -ArgumentList $ArgList -RedirectStandardError $StdErr -RedirectStandardOutput ($StdErr -replace 'stderr', 'stdout') -PassThru -WindowStyle Hidden
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSec)
    while (-not $p.HasExited -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 200 }
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; return -1 }
    $p.ExitCode
}
function Invoke-MfPhase([string]$Group, [string]$Name, [scriptblock]$Body) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $code = & $Body
    $sw.Stop()
    Write-Host ('[{0}] {1:N1} s (exit {2})' -f $Name, $sw.Elapsed.TotalSeconds, $code)
    $script:phases += [pscustomobject]@{ group = $Group; phase = $Name; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); exit_code = $code }
    if ($code -ne 0) { $script:failures += "$Name exit $code" }
}
function Copy-MfLibrary([string]$From, [string]$To) {
    # both paths are inside this run's work directory, created by this script
    if (-not ([IO.Path]::GetFullPath($To)).StartsWith($workFull + [IO.Path]::DirectorySeparatorChar)) { throw "refusing to write outside the work directory: $To" }
    New-Item -ItemType Directory -Force -Path $To | Out-Null
    Get-ChildItem -LiteralPath $From -File | Where-Object { $_.Name -notlike 'thumbs*' } | Copy-Item -Destination $To
}
function Invoke-MfBench([string]$Name, [string]$LibDir, [bool]$Census) {
    $out = Join-Path $runFull "$Name.json"
    $err = Join-Path $runFull "$Name.stderr.txt"
    $argList = @('--library-dir', $LibDir, '--no-scan', '--bench', 'scroll', '--scroll-passes', "$ScrollPasses", '--out', $out, '--scroll-secs', "$ScrollSecs", '--idle-secs', "$IdleSecs", '--no-audio')
    if ($Census) { $env:MF_HANDLE_CENSUS = '1' }
    try { Invoke-MfTimed $app $argList $err 600 } finally { Remove-Item Env:\MF_HANDLE_CENSUS -ErrorAction SilentlyContinue }
}

$phases = @(); $failures = @()
$total = [Diagnostics.Stopwatch]::StartNew()
$MfManifestScripts = 'scripts/run-task011-measurements.ps1,scripts/eval-task011.ps1,scripts/make-task011-media.ps1,scripts/measure-manifest.ps1,scripts/quality.ps1'
$MfRequired = 'mf-playtool.exe,mf-library.exe,mf-libtool.exe'

# ---- before ----------------------------------------------------------------------------------------------------------------------------------
$free = (Get-PSDrive -Name ([IO.Path]::GetPathRoot($repo).Substring(0, 1))).Free / 1GB
if ($free -lt 25) { Write-Host ("BLOCKED: only {0:N1} GiB free, 25 GiB required" -f $free); exit 2 }
$leftoverBefore = Get-MfLeftover
if ($leftoverBefore.Count) { Write-Host "BLOCKED: leftover processes before the run: $($leftoverBefore -join ', ')"; exit 2 }
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -BinDir $binFull -RequiredBinaries $MfRequired -Scripts $MfManifestScripts
$manifestBefore = $LASTEXITCODE
if ($manifestBefore -ne 0) { Write-Host "BLOCKED: manifest verification before the run returned $manifestBefore (measurement could not be attributed)"; exit 2 }
$criteriaBefore = Get-MfCriteriaHash (Join-Path $repo $CriteriaDoc)
$mediaBefore = Get-MfDirHashes $mediaFull
$oldBefore = Get-MfDirHashes $oldMediaFull
$ggBefore = Get-MfGgStat
$started = Get-Date -Format 'o'

# ---- PLY-01 .. PLY-12 (synthetic media, inaudible) ---------------------------------------------------------------------------------------------
Invoke-MfPhase 'player_synthetic' 'ply-synthetic' {
    Invoke-MfTimed $playtool @('all', '--media', $mediaFull, '--media-old', $oldMediaFull, '--out', (Join-Path $runFull 'ply-synthetic.json')) (Join-Path $runFull 'ply-synthetic.stderr.txt') 1800
}

# ---- PLY-13 (real clips, optional) ---------------------------------------------------------------------------------------------------------------
if ($SkipGg -or -not (Test-Path -LiteralPath $ggListFull)) { Write-Host 'PLY-13: not run (no list or -SkipGg)' }
else {
    Invoke-MfPhase 'real_clips' 'ply13-real-clips' {
        Invoke-MfTimed $playtool @('ply13', '--media', $mediaFull, '--gg-list', $ggListFull, '--out', (Join-Path $runFull 'ply13.json')) (Join-Path $runFull 'ply13.stderr.txt') 600
    }
}

# ---- UI-R01 -----------------------------------------------------------------------------------------------------------------------------------
$uiDir = Join-Path $runFull 'ui-r01'
New-Item -ItemType Directory -Force -Path $uiDir | Out-Null
$matrix = @(
    @{ tag = 'none'; args = @('--render-probe', 'none') },
    @{ tag = 'wgpu-default'; args = @('--render-probe', 'wgpu') },
    @{ tag = 'wgpu-dx12'; args = @('--render-probe', 'wgpu', '--backend', 'dx12') },
    @{ tag = 'wgpu-vulkan'; args = @('--render-probe', 'wgpu', '--backend', 'vulkan') },
    @{ tag = 'wgpu-gl'; args = @('--render-probe', 'wgpu', '--backend', 'gl') }
)
foreach ($rep in 1, 2) {
    foreach ($cfg in @(@('default', 'high'), @('dx12', 'high'), @('vulkan', 'high'), @('gl', 'high'), @('vulkan', 'low'), @('dx12', 'low'))) {
        if ($rep -eq 2 -and $cfg[1] -eq 'low' -and $cfg[0] -eq 'dx12') { continue }
        $matrix += @{ tag = ('empty-{0}-{1}-r{2}' -f $cfg[0], $cfg[1], $rep); args = @('--render-probe', 'empty', '--backend', $cfg[0], '--power', $cfg[1], '--idle-secs', '5', '--anim-secs', '5') }
    }
}
Invoke-MfPhase 'renderer_library' 'ui-r01' {
    $worst = 0
    foreach ($m in $matrix) {
        $code = Invoke-MfTimed $app ($m.args + @('--out', (Join-Path $uiDir ($m.tag + '.json')))) (Join-Path $uiDir ($m.tag + '.stderr.txt')) 120
        if ($code -ne 0) { Write-Host "  ui-r01 $($m.tag): exit $code"; $worst = [math]::Max($worst, [math]::Abs($code)) }
    }
    $worst
}

# ---- IO-01 ------------------------------------------------------------------------------------------------------------------------------------
Invoke-MfPhase 'renderer_library' 'io-01' {
    $files = @('pc_3a_named.mp4', 'pc_3a_faststart.mp4', 'pc_3a_named.mp4', 'pc_3a_faststart.mp4', 'pc_8a.mp4') | ForEach-Object { Join-Path $mediaFull $_ }
    Invoke-MfTimed $app (@('--io-probe') + $files + @('--out', (Join-Path $runFull 'io-01.json'))) (Join-Path $runFull 'io-01.stderr.txt') 300
}

# ---- LIB-14R2 ---------------------------------------------------------------------------------------------------------------------------------
if ($SkipLibrary) { Write-Host 'LIB-14R2: not run (-SkipLibrary)' }
else {
    $corpusFull = (Resolve-Path -LiteralPath (Join-Path $repo $Corpus)).Path
    $links = Join-Path $workFull 'links1000'
    $base = Join-Path $workFull 'lib-base'
    Invoke-MfPhase 'renderer_library' 'make-real-library-1000' { & $libtool make-real-library --corpus $corpusFull --links $links --library-dir $base --n $Clips --out (Join-Path $runFull 'real-library.json') | Out-Null; $LASTEXITCODE }
    Copy-MfLibrary $base (Join-Path $workFull 'lib-app')
    Copy-MfLibrary $base (Join-Path $workFull 'lib-census')
    Invoke-MfPhase 'renderer_library' 'lib14r2-cold' { Invoke-MfBench 'lib14r2-cold' (Join-Path $workFull 'lib-app') $false }
    Invoke-MfPhase 'renderer_library' 'lib14r2-warm' { Invoke-MfBench 'lib14r2-warm' (Join-Path $workFull 'lib-app') $false }
    Invoke-MfPhase 'renderer_library' 'info-census-cold' { Invoke-MfBench 'info-census-cold' (Join-Path $workFull 'lib-census') $true }
}
$total.Stop()

# ---- after -------------------------------------------------------------------------------------------------------------------------------------
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -BinDir $binFull -RequiredBinaries $MfRequired -Scripts $MfManifestScripts
$manifestAfter = $LASTEXITCODE
$criteriaAfter = Get-MfCriteriaHash (Join-Path $repo $CriteriaDoc)
$mediaAfter = Get-MfDirHashes $mediaFull
$oldAfter = Get-MfDirHashes $oldMediaFull
$ggAfter = Get-MfGgStat
$changed = @($mediaBefore.Keys | Where-Object { $mediaAfter[$_] -ne $mediaBefore[$_] }) + @($oldBefore.Keys | Where-Object { $oldAfter[$_] -ne $oldBefore[$_] })
$added = @($mediaAfter.Keys | Where-Object { -not $mediaBefore.Contains($_) }) + @($oldAfter.Keys | Where-Object { -not $oldBefore.Contains($_) })
$ggChanged = @($ggBefore.Keys | Where-Object { $ggAfter[$_] -ne $ggBefore[$_] })
$leftover = Get-MfLeftover
$groups = [ordered]@{}
foreach ($g in $phases | Group-Object group) { $groups[$g.Name] = [math]::Round(($g.Group | Measure-Object seconds -Sum).Sum, 1) }

$summary = [ordered]@{
    started = $started
    finished = (Get-Date -Format 'o')
    run_dir = $RunDir
    manifest = $ManifestPath
    manifest_verify_before = $manifestBefore
    manifest_verify_after = $manifestAfter
    criteria_sha256_before = $criteriaBefore
    criteria_sha256_after = $criteriaAfter
    criteria_unchanged = ($criteriaBefore -eq $criteriaAfter)
    media_files = $mediaBefore.Count + $oldBefore.Count
    media_files_changed = $changed
    media_files_added = $added
    media_sha256_identical = (($changed.Count -eq 0) -and ($added.Count -eq 0))
    gg_clips_checked = $ggBefore.Count
    gg_clips_missing_before = @($ggBefore.Keys | Where-Object { $ggBefore[$_] -eq 'MISSING' }).Count
    gg_clips_changed = $ggChanged
    gg_metadata_identical = (($ggChanged.Count -eq 0) -and ($ggBefore.Count -gt 0 -or $SkipGg))
    leftover_processes = $leftover
    free_gib_before = [math]::Round($free, 1)
    active_seconds_total = [math]::Round($total.Elapsed.TotalSeconds, 1)
    active_seconds_by_group = $groups
    budgets_seconds = [ordered]@{ player_synthetic = 1800; real_clips = 600; renderer_library = 900 }
    phases = $phases
    parameters = [ordered]@{ clips = $Clips; scroll_secs = $ScrollSecs; idle_secs = $IdleSecs; scroll_passes = $ScrollPasses }
    failures = $failures
}
$summary | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run-summary.json') -Encoding utf8
Write-Host ('run complete: {0:N1} s active; manifest after = {1}; criteria unchanged = {2}; media identical = {3}; real-clip metadata identical = {4}; leftover processes = {5}' -f $total.Elapsed.TotalSeconds, $manifestAfter, ($criteriaBefore -eq $criteriaAfter), $summary.media_sha256_identical, $summary.gg_metadata_identical, $leftover.Count)
if ($failures.Count -or $manifestAfter -ne 0 -or $criteriaBefore -ne $criteriaAfter -or -not $summary.media_sha256_identical -or -not $summary.gg_metadata_identical -or $leftover.Count) { exit 1 }
exit 0
