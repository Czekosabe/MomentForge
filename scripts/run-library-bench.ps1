#requires -Version 7.0
<#
.SYNOPSIS
  Phase 02-A (Task 009) measurement runner: LIB-01 ... LIB-15 on the frozen release binaries (mf-libtool, mf-library), against the real-file
  corpus made by scripts/make-library-corpus.ps1. It does NOT build anything (a rebuild during measurement would break attribution).

.DESCRIPTION
  1. verifies the measurement manifest (scripts/measure-manifest.ps1 -Action Verify) and records the SHA-256 of the registered criteria section
     of docs/phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md (between the LIB-CRITERIA markers) and the SHA-256 of every corpus file;
  2. mf-libtool bench-core   (LIB-01..07, LIB-15 part)       -> core.json
  3. mf-libtool bench-scale  (LIB-08, synthetic 1000/50000)  -> scale.json
  4. mf-libtool make-real-library (1000 hard links to real files, real indexing) and mf-library --bench full:
       cold (empty thumbnail directory), then warm (thumbnails on disk; also the "application restart", LIB-13)    -> app-1000-cold.json / -warm.json
  5. mf-libtool gen-db 50000 (records really written to SQLite) and mf-library --bench full                       -> app-50000.json
  6. verifies the manifest, the criteria hash and the corpus hashes AGAIN and checks that no test process is left;
     writes run-summary.json (timings of every phase = the active measurement budget).

  Idle CPU is sampled from outside (Process.TotalProcessorTime between the script's "Idle" start/end markers on stderr).
  Exit code: 0 = the run completed and all after-checks passed; 1 = an after-check failed or a step failed; 2 = BLOCKED (precondition).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ManifestPath,
    [string]$RunDir = '',
    [string]$Corpus = 'perf-results/task009/corpus',
    [int]$Clips = 1000,
    [string]$ScaleSizes = '1000,50000',
    [int]$BulkFiles = 5000,
    [int]$ScrollSecs = 8,
    [int]$PlaySecs = 8,
    [int]$IdleSecs = 10,
    [string]$CriteriaDoc = 'docs/phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md'
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$bin = Join-Path $repo 'target/release'
$libtool = Join-Path $bin 'mf-libtool.exe'
$app = Join-Path $bin 'mf-library.exe'
foreach ($f in $libtool, $app) { if (-not (Test-Path -LiteralPath $f)) { Write-Host "BLOCKED: $f missing (build the release binaries first; the runner never builds)"; exit 2 } }
if (-not $RunDir) { $RunDir = 'perf-results/task009/run-' + (Get-Date -Format 'yyyyMMdd-HHmmss') }
$runFull = [IO.Path]::GetFullPath((Join-Path $repo $RunDir))
if (-not $runFull.StartsWith([IO.Path]::GetFullPath((Join-Path $repo 'perf-results')) + [IO.Path]::DirectorySeparatorChar)) { throw "run directory must be below perf-results/: $runFull" }
$corpusFull = (Resolve-Path -LiteralPath (Join-Path $repo $Corpus)).Path
New-Item -ItemType Directory -Force -Path $runFull | Out-Null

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
function Invoke-MfPhase([string]$Name, [scriptblock]$Body) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $code = & $Body
    $sw.Stop()
    Write-Host ('[{0}] {1:N1} s (exit {2})' -f $Name, $sw.Elapsed.TotalSeconds, $code)
    $script:phases += [pscustomobject]@{ phase = $Name; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 2); exit_code = $code }
    if ($code -ne 0) { $script:failures += "$Name exit $code" }
}
function Invoke-MfAppRun([string]$Name, [string]$LibDir, [string[]]$Extra) {
    $out = Join-Path $runFull "$Name.json"
    $err = Join-Path $runFull "$Name.stderr.txt"
    $args1 = @('--library-dir', $LibDir, '--no-scan', '--bench', 'full', '--out', $out, '--scroll-secs', "$ScrollSecs", '--play-secs', "$PlaySecs", '--idle-secs', "$IdleSecs") + $Extra
    $p = Start-Process -FilePath $app -ArgumentList $args1 -RedirectStandardError $err -PassThru
    $idle = [ordered]@{ cpu0 = $null; wall0 = $null; cpu1 = $null; wall1 = $null }
    $deadline = [DateTime]::UtcNow.AddSeconds(600)
    while (-not $p.HasExited -and [DateTime]::UtcNow -lt $deadline) {
        Start-Sleep -Milliseconds 100
        $txt = if (Test-Path -LiteralPath $err) { Get-Content -LiteralPath $err -Raw -ErrorAction SilentlyContinue } else { '' }
        if ($null -eq $idle.cpu0 -and $txt -match 'start Idle') { try { $p.Refresh(); $idle.cpu0 = $p.TotalProcessorTime.TotalSeconds; $idle.wall0 = [Diagnostics.Stopwatch]::GetTimestamp() } catch { } }
        if ($null -eq $idle.cpu1 -and $null -ne $idle.cpu0 -and $txt -match 'done  Idle') { try { $p.Refresh(); $idle.cpu1 = $p.TotalProcessorTime.TotalSeconds; $idle.wall1 = [Diagnostics.Stopwatch]::GetTimestamp() } catch { } }
    }
    $timedOut = -not $p.HasExited
    if ($timedOut) { Stop-Process -Id $p.Id -Force }   # our own process, started above
    $cpuPct = $null
    if ($null -ne $idle.cpu1) {
        $wall = ($idle.wall1 - $idle.wall0) / [Diagnostics.Stopwatch]::Frequency
        if ($wall -gt 0) { $cpuPct = [math]::Round(($idle.cpu1 - $idle.cpu0) / $wall * 100, 2) }
    }
    [pscustomobject]@{ name = $Name; exit_code = $(if ($timedOut) { -1 } else { $p.ExitCode }); timed_out = $timedOut; idle_cpu_percent_of_one_core = $cpuPct; idle_cpu_note = 'sampled with 100 ms polling between the script Idle markers'; output = $out }
}

$phases = @(); $failures = @()
$total = [Diagnostics.Stopwatch]::StartNew()

# The manifest must list exactly these scripts (the same list is passed to measure-manifest.ps1 -Action Create).
$MfManifestScripts = 'scripts/run-library-bench.ps1,scripts/eval-library-bench.ps1,scripts/make-library-corpus.ps1,scripts/measure-manifest.ps1,scripts/quality.ps1'

# ---- before ------------------------------------------------------------------------------------------------------------------------------
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-libtool.exe,mf-library.exe' -Scripts $MfManifestScripts
$manifestBefore = $LASTEXITCODE
if ($manifestBefore -ne 0) { Write-Host "BLOCKED: manifest verification before the run returned $manifestBefore (measurement could not be attributed)"; exit 2 }
$criteriaBefore = Get-MfCriteriaHash (Join-Path $repo $CriteriaDoc)
$corpusBefore = Get-MfCorpusHashes
$started = Get-Date -Format 'o'

# ---- LIB-01..07 ---------------------------------------------------------------------------------------------------------------------------
$work = Join-Path $runFull 'work'
Invoke-MfPhase 'bench-core' { & $libtool bench-core --corpus $corpusFull --work (Join-Path $work 'core') --bulk $BulkFiles --out (Join-Path $runFull 'core.json') | Out-Null; $LASTEXITCODE }
Invoke-MfPhase 'bench-scale' { & $libtool bench-scale --work (Join-Path $work 'scale') --sizes $ScaleSizes --out (Join-Path $runFull 'scale.json') | Out-Null; $LASTEXITCODE }

# ---- 1000 real entries: indexing, cold run, warm run (= restart) ---------------------------------------------------------------------------
$links = Join-Path $work 'links1000'
$lib1000 = Join-Path $work 'lib1000'
Invoke-MfPhase 'make-real-library-1000' { & $libtool make-real-library --corpus $corpusFull --links $links --library-dir $lib1000 --n $Clips --out (Join-Path $runFull 'real-library.json') | Out-Null; $LASTEXITCODE }
$appRuns = @()
Invoke-MfPhase 'app-1000-cold' { $r = Invoke-MfAppRun 'app-1000-cold' $lib1000 @(); $script:appRuns += $r; $r.exit_code }
Invoke-MfPhase 'app-1000-warm' { $r = Invoke-MfAppRun 'app-1000-warm' $lib1000 @(); $script:appRuns += $r; $r.exit_code }

# ---- 50 000 synthetic records really written to SQLite ------------------------------------------------------------------------------
$lib50k = Join-Path $work 'lib50k'
Invoke-MfPhase 'gen-db-50000' {
    New-Item -ItemType Directory -Force -Path $lib50k | Out-Null
    Set-Content -LiteralPath (Join-Path $lib50k '.mf-libtool-work') -Value 'work directory of mf-libtool; may be deleted by the tool'
    & $libtool gen-db --db (Join-Path $lib50k 'library.db') --n 50000 --out (Join-Path $runFull 'gen-db-50000.json') | Out-Null; $LASTEXITCODE
}
Invoke-MfPhase 'app-50000' { $r = Invoke-MfAppRun 'app-50000' $lib50k @(); $script:appRuns += $r; $r.exit_code }

$total.Stop()

# ---- after ---------------------------------------------------------------------------------------------------------------------------------
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'measure-manifest.ps1') -Action Verify -Path $ManifestPath -RequiredBinaries 'mf-libtool.exe,mf-library.exe' -Scripts $MfManifestScripts
$manifestAfter = $LASTEXITCODE
$criteriaAfter = Get-MfCriteriaHash (Join-Path $repo $CriteriaDoc)
$corpusAfter = Get-MfCorpusHashes
$changed = @($corpusBefore.Keys | Where-Object { $corpusAfter[$_] -ne $corpusBefore[$_] })
$added = @($corpusAfter.Keys | Where-Object { -not $corpusBefore.Contains($_) })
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
    leftover_processes = $leftover
    active_seconds_total = [math]::Round($total.Elapsed.TotalSeconds, 1)
    phases = $phases
    app_runs = $appRuns
    parameters = [ordered]@{ clips = $Clips; scale_sizes = $ScaleSizes; bulk_files = $BulkFiles; scroll_secs = $ScrollSecs; play_secs = $PlaySecs; idle_secs = $IdleSecs }
    failures = $failures
}
$summary | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run-summary.json') -Encoding utf8
Write-Host ('run complete: {0:N1} s active; manifest after = {1}; criteria unchanged = {2}; corpus identical = {3}; leftover processes = {4}' -f $total.Elapsed.TotalSeconds, $manifestAfter, ($criteriaBefore -eq $criteriaAfter), $summary.corpus_sha256_identical, $leftover.Count)
if ($failures.Count -or $manifestAfter -ne 0 -or $criteriaBefore -ne $criteriaAfter -or -not $summary.corpus_sha256_identical -or $leftover.Count) { exit 1 }
exit 0
