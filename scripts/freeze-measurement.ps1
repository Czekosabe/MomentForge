<#
.SYNOPSIS
  Freezes ONE measurement generation (Task 014 rule: every official generation has its own, unique folder of frozen artifacts).

.DESCRIPTION
  -Action Freeze : copies the listed release binaries to perf-results/<Task>/frozen-<Generation>/, marks the copies read-only, creates
                   perf-results/<Task>/manifest-<Generation>.json (via measure-manifest.ps1 -Action Create) and records the generation in the local
                   registry perf-results/frozen-registry.json (ignored by Git).
                   REFUSES when: the generation id is already in the registry, the frozen folder or the manifest already exists, a listed binary is
                   missing. A previous generation is NEVER overwritten, replaced or reused.
  -Action Check  : verifies that every artifact of EVERY registered generation still has the recorded SHA-256 (detects an overwritten or changed
                   artifact of an earlier official run). Exit 0 = all identical, 1 = difference, 2 = registry unreadable.

  Background: for Task 013 the frozen mf-library.exe of run r1 was overwritten while r2 was prepared; the original binary could not be recovered
  (docs/KNOWN_ISSUES.md). This script makes that impossible by construction. It never deletes anything.
#>
param(
    [Parameter(Mandatory)][ValidateSet('Freeze', 'Check')][string]$Action,
    [string]$Task = '',
    [string]$Generation = '',
    [string]$SourceBinDir = '',
    [string[]]$Binaries = @(),
    [string[]]$Scripts = @(),
    [string[]]$NativeDirs = @(),
    [string[]]$NativeFiles = @(),
    [string]$Root = ''
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$Binaries = @($Binaries | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$Scripts = @($Scripts | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$NativeDirs = @($NativeDirs | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$NativeFiles = @($NativeFiles | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$perf = Join-Path $Root 'perf-results'
$registryPath = Join-Path $perf 'frozen-registry.json'

function Get-MfRegistry {
    if (-not (Test-Path -LiteralPath $registryPath)) { return @() }
    $j = Get-Content -LiteralPath $registryPath -Raw | ConvertFrom-Json
    @($j.generations)
}
function Save-MfRegistry([object[]]$Generations) {
    $tmp = "$registryPath.tmp"
    ([pscustomobject]@{ schema = 1; generations = @($Generations) } | ConvertTo-Json -Depth 6) | Set-Content -LiteralPath $tmp -Encoding utf8
    Move-Item -LiteralPath $tmp -Destination $registryPath -Force   # the registry is the one file this script replaces (atomically), never an artifact
}

if ($Action -eq 'Check') {
    if (-not (Test-Path -LiteralPath $registryPath)) { Write-Host 'frozen-registry: no registry yet (nothing frozen by this mechanism)'; exit 0 }
    $bad = 0; $n = 0
    foreach ($g in Get-MfRegistry) {
        foreach ($a in @($g.artifacts)) {
            $n++
            $p = Join-Path $Root $a.path
            if (-not (Test-Path -LiteralPath $p)) { Write-Host "MISSING  $($g.generation): $($a.path)"; $bad++; continue }
            $h = (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash
            if ($h -ne $a.sha256) { Write-Host "CHANGED  $($g.generation): $($a.path) (recorded $($a.sha256.Substring(0,12)), now $($h.Substring(0,12)))"; $bad++ }
        }
    }
    if ($bad) { Write-Host "frozen-registry: FAIL ($bad of $n artifacts differ)"; exit 1 }
    Write-Host "frozen-registry: PASS ($n artifacts of $((Get-MfRegistry).Count) generation(s) identical)"; exit 0
}

# ---- Freeze ----
if (-not $Task -or -not $Generation -or -not $SourceBinDir -or $Binaries.Count -eq 0) { Write-Host 'ERROR: -Task, -Generation, -SourceBinDir and -Binaries are required'; exit 2 }
if ($Generation -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]{2,60}$') { Write-Host 'ERROR: generation id must be 3-61 characters of [A-Za-z0-9._-]'; exit 2 }
if ($Task -notmatch '^[A-Za-z0-9._-]+$') { Write-Host 'ERROR: bad task name'; exit 2 }
$taskDir = Join-Path $perf $Task
$frozen = Join-Path $taskDir "frozen-$Generation"
$manifest = Join-Path $taskDir "manifest-$Generation.json"
if (@(Get-MfRegistry | Where-Object { $_.generation -eq $Generation }).Count) { Write-Host "ERROR: generation '$Generation' is already registered; every official run needs a NEW generation id"; exit 2 }
foreach ($p in $frozen, $manifest) { if (Test-Path -LiteralPath $p) { Write-Host "ERROR: already exists, never overwritten: $p"; exit 2 } }
$srcDir = (Resolve-Path -LiteralPath $SourceBinDir).Path
foreach ($b in $Binaries) { if (-not (Test-Path -LiteralPath (Join-Path $srcDir $b))) { Write-Host "ERROR: binary missing: $(Join-Path $srcDir $b)"; exit 2 } }
New-Item -ItemType Directory -Path $taskDir -Force | Out-Null
New-Item -ItemType Directory -Path $frozen | Out-Null
foreach ($b in $Binaries) {
    $dst = Join-Path $frozen $b
    Copy-Item -LiteralPath (Join-Path $srcDir $b) -Destination $dst
    (Get-Item -LiteralPath $dst).IsReadOnly = $true
}
$mArgs = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'measure-manifest.ps1'), '-Action', 'Create', '-Path', $manifest, '-Root', $Root, '-RunId', $Generation, '-NoEnvironment',
    '-BinDir', $frozen, '-RequiredBinaries', ($Binaries -join ','))
if ($Scripts.Count) { $mArgs += @('-Scripts', ($Scripts -join ',')) }
if ($NativeDirs.Count) { $mArgs += @('-NativeDirs', ($NativeDirs -join ',')) }
if ($NativeFiles.Count) { $mArgs += @('-NativeFiles', ($NativeFiles -join ',')) }
& pwsh @mArgs
if ($LASTEXITCODE -ne 0) { Write-Host "ERROR: manifest creation failed (exit $LASTEXITCODE); the frozen folder $frozen was left in place for inspection"; exit 2 }
$rel = { param($p) [IO.Path]::GetRelativePath($Root, $p).Replace('\', '/') }
$arts = @($Binaries | ForEach-Object { $f = Join-Path $frozen $_; [pscustomobject]@{ path = (& $rel $f); sha256 = (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash } })
$arts += [pscustomobject]@{ path = (& $rel $manifest); sha256 = (Get-FileHash -LiteralPath $manifest -Algorithm SHA256).Hash }
$entry = [pscustomobject]@{ generation = $Generation; task = $Task; created = (Get-Date).ToString('o'); frozen_dir = (& $rel $frozen); manifest = (& $rel $manifest); artifacts = $arts }
Save-MfRegistry (@(Get-MfRegistry) + $entry)
Write-Host "frozen generation '$Generation': $($Binaries.Count) binaries in $(& $rel $frozen), manifest $(& $rel $manifest)"
exit 0
