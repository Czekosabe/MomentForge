#requires -Version 7.0
<#
.SYNOPSIS
  Phase 02-B (Task 010) measurement runner on the FROZEN release binaries (mf-libtool, mf-library). It never builds anything.

.DESCRIPTION
  1. verifies the measurement manifest, records the SHA-256 of the registered criteria block of docs/phases/PHASE_02_B_LIBRARY_RELIABILITY.md
     (LIB-CRITERIA markers), the SHA-256 of every corpus file and size + last-write time of the clips chosen for LIB-27 (never their content);
  2. builds a fresh 1000-entry library (mf-libtool make-real-library: hard links to real corpus files, real indexing);
  3. LIB-16/17: external sampling of the whole process tree (scripts/profile-library-memory.ps1): cold (twice), warm, and - informational, no criterion - cold with 2 workers;
  4. LIB-12R: 110 open/close cycles (10 warm-up);
  5. LIB-14R/24: mf-library --bench scroll (4 passes), cold then warm, on the window with real thumbnails;
  6. verifies the manifest, the criteria hash, the corpus hashes and the LIB-27 clips AGAIN and checks that no test process is left.
  Every active run is also appended to perf-results/task010/budget-log.txt (profile script) and listed in run-summary.json (budget).
  Exit code: 0 = completed and every after-check passed; 1 = an after-check or a step failed; 2 = BLOCKED (precondition).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ManifestPath,
    [string]$RunDir = '',
    [string]$Corpus = 'perf-results/task009/corpus',
    [string]$BinDir = 'perf-results/task010/target/release',
    [int]$Clips = 1000,
    [int]$ScrollSecs = 8,
    [int]$IdleSecs = 10,
    [int]$ScrollPasses = 4,
    [string]$GgSelected = 'perf-results/task010/gg-selected.txt',
    [string]$GgListing = 'perf-results/task010/gg-listing.csv',
    [string]$CriteriaDoc = 'docs/phases/PHASE_02_B_LIBRARY_RELIABILITY.md'
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$binFull = (Resolve-Path -LiteralPath $BinDir).Path
$libtool = Join-Path $binFull 'mf-libtool.exe'
$app = Join-Path $binFull 'mf-library.exe'
foreach ($f in $libtool, $app) { if (-not (Test-Path -LiteralPath $f)) { Write-Host "BLOCKED: $f missing (build the release binaries first; the runner never builds)"; exit 2 } }
if (-not $RunDir) { $RunDir = 'perf-results/task010/run-' + (Get-Date -Format 'yyyyMMdd-HHmmss') }
$runFull = [IO.Path]::GetFullPath((Join-Path $repo $RunDir))
if (-not $runFull.StartsWith([IO.Path]::GetFullPath((Join-Path $repo 'perf-results')) + [IO.Path]::DirectorySeparatorChar)) { throw "run directory must be below perf-results/: $runFull" }
$corpusFull = (Resolve-Path -LiteralPath (Join-Path $repo $Corpus)).Path
New-Item -ItemType Directory -Force -Path $runFull | Out-Null
$workFull = Join-Path $runFull 'work'

function Get-MfCriteriaHash([string]$Doc) {
    $text = Get-Content -LiteralPath $Doc -Raw -Encoding utf8
    $m = [regex]::Match($text, '(?s)<!-- LIB-CRITERIA-BEGIN -->(.*?)<!-- LIB-CRITERIA-END -->')
    if (-not $m.Success) { throw 'criteria markers not found' }
    $norm = ($m.Groups[1].Value -replace "`r`n", "`n").Trim()
    $sha = [Security.Cryptography.SHA256]::Create()
    try { -join ($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($norm)) | ForEach-Object { $_.ToString('X2') }) } finally { $sha.Dispose() }
}
function Get-MfCorpusHashes {
    $o = [ordered]@{}
    foreach ($f in Get-ChildItem -LiteralPath $corpusFull -Recurse -File | Where-Object { $_.Name -ne 'corpus-manifest.json' } | Sort-Object FullName) {
        $o[[IO.Path]::GetRelativePath($corpusFull, $f.FullName).Replace('\', '/')] = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash
    }
    $o
}
# Size and last-write time ONLY (metadata; the content of the private clips is never read by this runner).
function Get-MfGgStat {
    $o = [ordered]@{}
    $i = 0
    foreach ($line in Get-Content -LiteralPath (Join-Path $repo $GgSelected)) {
        if (-not $line.Trim()) { continue }
        $i++
        $fi = Get-Item -LiteralPath $line.Trim() -ErrorAction SilentlyContinue
        $o["clip-$i"] = if ($fi) { '{0}|{1}' -f $fi.Length, $fi.LastWriteTimeUtc.ToString('o') } else { 'MISSING' }
    }
    $o
}
function Invoke-MfPhase([string]$Name, [scriptblock]$Body) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $code = & $Body
    $sw.Stop()
    Write-Host ('[{0}] {1:N1} s (exit {2})' -f $Name, $sw.Elapsed.TotalSeconds, $code)
    $script:phases += [pscustomobject]@{ phase = $Name; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); exit_code = $code }
    if ($code -ne 0) { $script:failures += "$Name exit $code" }
}
function Copy-MfLibrary([string]$From, [string]$To) {
    # both paths are inside this run's work directory, created by this script
    if (-not ([IO.Path]::GetFullPath($To)).StartsWith($workFull + [IO.Path]::DirectorySeparatorChar)) { throw "refusing to write outside the work directory: $To" }
    New-Item -ItemType Directory -Force -Path $To | Out-Null
    Get-ChildItem -LiteralPath $From -File | Where-Object { $_.Name -notlike 'thumbs*' } | Copy-Item -Destination $To
}
function Invoke-MfProfile([string]$Tag, [string]$Mode, [string]$LibDir, [int]$Workers, [int]$Thumbs, [int]$Cycles) {
    $out = Join-Path $runFull 'profiles'
    $r = & (Join-Path $PSScriptRoot 'profile-library-memory.ps1') -Mode $Mode -Tag $Tag -LibraryDir $LibDir -OutDir $out -Binary $app -Workers $Workers -Thumbs $Thumbs -Cycles $Cycles -Warmup 10 | Out-Null
    $LASTEXITCODE
}
function Invoke-MfAppRun([string]$Name, [string]$LibDir) {
    $out = Join-Path $runFull "$Name.json"
    $err = Join-Path $runFull "$Name.stderr.txt"
    $args1 = @('--library-dir', $LibDir, '--no-scan', '--bench', 'scroll', '--scroll-passes', "$ScrollPasses", '--out', $out, '--scroll-secs', "$ScrollSecs", '--idle-secs', "$IdleSecs")
    $p = Start-Process -FilePath $app -ArgumentList $args1 -RedirectStandardError $err -PassThru
    $deadline = [DateTime]::UtcNow.AddSeconds(600)
    while (-not $p.HasExited -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 200 }
    $timedOut = -not $p.HasExited
    if ($timedOut) { Stop-Process -Id $p.Id -Force }   # our own process, started above
    Add-Content -LiteralPath (Join-Path $repo 'perf-results\task010\budget-log.txt') -Value ("{0}  bench-scroll {1}: {2:N1} s" -f (Get-Date -Format s), $Name, ([DateTime]::Now - $p.StartTime).TotalSeconds)
    if ($timedOut) { -1 } else { $p.ExitCode }
}

$phases = @(); $failures = @()
$total = [Diagnostics.Stopwatch]::StartNew()
$MfManifestScripts = 'scripts/run-task010-measurements.ps1,scripts/eval-task010.ps1,scripts/profile-library-memory.ps1,scripts/measure-manifest.ps1,scripts/quality.ps1'

# ---- before ----------------------------------------------------------------------------------------------------------------------------------
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -BinDir $binFull -RequiredBinaries 'mf-libtool.exe,mf-library.exe' -Scripts $MfManifestScripts
$manifestBefore = $LASTEXITCODE
if ($manifestBefore -ne 0) { Write-Host "BLOCKED: manifest verification before the run returned $manifestBefore (measurement could not be attributed)"; exit 2 }
$criteriaBefore = Get-MfCriteriaHash (Join-Path $repo $CriteriaDoc)
$corpusBefore = Get-MfCorpusHashes
$ggBefore = Get-MfGgStat
$started = Get-Date -Format 'o'

# ---- the 1000-entry library ---------------------------------------------------------------------------------------------------------------------
$links = Join-Path $workFull 'links1000'
$base = Join-Path $workFull 'lib-base'
Invoke-MfPhase 'make-real-library-1000' { & $libtool make-real-library --corpus $corpusFull --links $links --library-dir $base --n $Clips --out (Join-Path $runFull 'real-library.json') | Out-Null; $LASTEXITCODE }
foreach ($n in 'cold-a', 'cold-b', 'cold-w2', 'cycles', 'app-cold') { Copy-MfLibrary $base (Join-Path $workFull "lib-$n") }

# ---- LIB-16 / LIB-17 ------------------------------------------------------------------------------------------------------------------------------
Invoke-MfPhase 'lib16-cold-a' { Invoke-MfProfile 'lib16-cold-a' 'cold' (Join-Path $workFull 'lib-cold-a') 1 $Clips 100 }
Invoke-MfPhase 'lib16-warm' { Invoke-MfProfile 'lib16-warm' 'warm' (Join-Path $workFull 'lib-cold-a') 1 $Clips 100 }
Invoke-MfPhase 'lib16-cold-b' { Invoke-MfProfile 'lib16-cold-b' 'cold' (Join-Path $workFull 'lib-cold-b') 1 $Clips 100 }
Invoke-MfPhase 'info-cold-2workers' { Invoke-MfProfile 'info-cold-2workers' 'cold' (Join-Path $workFull 'lib-cold-w2') 2 $Clips 100 }

# ---- LIB-12R ----------------------------------------------------------------------------------------------------------------------------------------
Invoke-MfPhase 'lib12r-cycles' { Invoke-MfProfile 'lib12r-cycles' 'cycles' (Join-Path $workFull 'lib-cycles') 1 100 110 }

# ---- LIB-14R / LIB-24 ----------------------------------------------------------------------------------------------------------------------------
Invoke-MfPhase 'lib14r-cold' { Invoke-MfAppRun 'lib14r-cold' (Join-Path $workFull 'lib-app-cold') }
Invoke-MfPhase 'lib14r-warm' { Invoke-MfAppRun 'lib14r-warm' (Join-Path $workFull 'lib-app-cold') }

$total.Stop()

# ---- after -------------------------------------------------------------------------------------------------------------------------------------------
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -BinDir $binFull -RequiredBinaries 'mf-libtool.exe,mf-library.exe' -Scripts $MfManifestScripts
$manifestAfter = $LASTEXITCODE
$criteriaAfter = Get-MfCriteriaHash (Join-Path $repo $CriteriaDoc)
$corpusAfter = Get-MfCorpusHashes
$ggAfter = Get-MfGgStat
$changed = @($corpusBefore.Keys | Where-Object { $corpusAfter[$_] -ne $corpusBefore[$_] })
$added = @($corpusAfter.Keys | Where-Object { -not $corpusBefore.Contains($_) })
$ggChanged = @($ggBefore.Keys | Where-Object { $ggAfter[$_] -ne $ggBefore[$_] })
$leftover = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -in 'mf-library', 'mf-libtool', 'ffmpeg', 'ffprobe' } | ForEach-Object { "$($_.ProcessName) pid $($_.Id)" })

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
    corpus_files = $corpusBefore.Count
    corpus_files_changed = $changed
    corpus_files_added = $added
    corpus_sha256_identical = (($changed.Count -eq 0) -and ($added.Count -eq 0))
    gg_clips_checked = $ggBefore.Count
    gg_clips_missing_before = @($ggBefore.Keys | Where-Object { $ggBefore[$_] -eq 'MISSING' }).Count
    gg_clips_changed = $ggChanged
    gg_metadata_identical = (($ggChanged.Count -eq 0) -and $ggBefore.Count -gt 0)
    leftover_processes = $leftover
    active_seconds_total = [math]::Round($total.Elapsed.TotalSeconds, 1)
    phases = $phases
    parameters = [ordered]@{ clips = $Clips; scroll_secs = $ScrollSecs; idle_secs = $IdleSecs; scroll_passes = $ScrollPasses }
    failures = $failures
}
$summary | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run-summary.json') -Encoding utf8
Write-Host ('run complete: {0:N1} s active; manifest after = {1}; criteria unchanged = {2}; corpus identical = {3}; GG metadata identical = {4}; leftover processes = {5}' -f $total.Elapsed.TotalSeconds, $manifestAfter, ($criteriaBefore -eq $criteriaAfter), $summary.corpus_sha256_identical, $summary.gg_metadata_identical, $leftover.Count)
if ($failures.Count -or $manifestAfter -ne 0 -or $criteriaBefore -ne $criteriaAfter -or -not $summary.corpus_sha256_identical -or -not $summary.gg_metadata_identical -or $leftover.Count) { exit 1 }
exit 0
