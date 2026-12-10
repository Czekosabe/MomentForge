#requires -Version 7.0
<#
.SYNOPSIS
  Measurement manifest (Task 005, "mandatory traceability"): ties a measurement run to the EXACT sources, configuration,
  toolchain, scripts and executed binaries, and verifies after the run that nothing changed.

.DESCRIPTION
  -Action Create  writes the manifest (JSON). Records: run id, Git HEAD and the uncommitted state, SHA-256 of every build-relevant
                  source file (poc/**/*.rs, poc/**/Cargo.toml) and of their ordered set, Cargo.lock, Cargo/toolchain/lint
                  configuration, rustc/cargo versions, profile, target triple, features, the SHA-256 of EVERY executed binary
                  (harness, target, source generator, capture, worker, supervisor), the measurement scripts, the acceptance
                  criteria references and a minimal environment description. It refuses to create a manifest when a required
                  component is missing.
  -Action Verify  recomputes everything and compares it with the manifest. Exit 0 = identical; 1 = a recorded hash differs or a
                  recorded file is missing (the measurement cannot be attributed to the current files); 2 = the manifest itself is
                  incomplete (a required component is not listed) or unreadable.

  Documentation (Markdown) is NOT part of the manifest: updating reports does not invalidate measurements. Anything that
  influences code, configuration, criteria (scripts, criteria.rs/phases.rs are sources) or binaries does.
  Exit codes: 0 PASS · 1 FAIL · 2 BLOCKED (incomplete/unreadable manifest or missing component).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Create', 'Verify')][string]$Action,
    [Parameter(Mandatory)][string]$Path,
    [string]$Root = '',
    [string]$RunId = '',
    [string]$BinDir = '',
    [string[]]$RequiredBinaries = @('mf-harness.exe', 'mf-target.exe', 'mf-source.exe', 'mf-capture.exe', 'mf-worker.exe', 'mf-supervisor.exe'),
    [string[]]$Scripts = @('scripts/run-task005.ps1', 'scripts/run-p010-measurements.ps1', 'scripts/measure-lib.ps1', 'scripts/measure-manifest.ps1', 'scripts/quality.ps1'),
    [string]$Profile = 'release',
    [string]$Features = 'default (none selected)',
    # Task 013: native components that are not Rust sources. NativeDirs: folders below the repository (a folder named "include" is recorded as ONE entry:
    # the ordered set of all its files; any other folder: every .dll/.exe/.lib in it). NativeFiles: single files (e.g. the downloaded archive).
    [string[]]$NativeDirs = @(),
    [string[]]$NativeFiles = @(),
    [switch]$NoEnvironment,
    # Task 028: Verify only. A manifest made on uncommitted code records the HEAD of that moment; when the SAME content was committed afterwards the HEAD differs
    # while every recorded hash is identical. With this switch a HEAD that is a strict ANCESTOR of the current HEAD is accepted (and reported); everything
    # else - a HEAD that is not an ancestor, an unknown commit, any changed hash - still fails. Without the switch the HEAD check stays exact.
    [switch]$AllowAncestorHead
)
$ErrorActionPreference = 'Stop'
# pwsh -File delivers an array argument as ONE comma-joined string: split explicitly (same rule as quality.ps1).
$RequiredBinaries = @($RequiredBinaries | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$Scripts = @($Scripts | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$NativeDirs = @($NativeDirs | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$NativeFiles = @($NativeFiles | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$Root = (Resolve-Path -LiteralPath $Root).Path
if (-not $BinDir) { $BinDir = Join-Path $Root "target/$Profile" }

function Get-MfFileHash([string]$FullPath) { (Get-FileHash -LiteralPath $FullPath -Algorithm SHA256).Hash }
function Get-MfRelative([string]$FullPath) { [IO.Path]::GetRelativePath($Root, $FullPath).Replace('\', '/') }
function Get-MfSetHash($Entries) {
    $text = (($Entries | Sort-Object path | ForEach-Object { '{0}:{1}' -f $_.path, $_.sha256 }) -join "`n")
    $bytes = [Text.Encoding]::UTF8.GetBytes($text)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { -join ($sha.ComputeHash($bytes) | ForEach-Object { $_.ToString('X2') }) } finally { $sha.Dispose() }
}
function Get-MfSourceEntries {
    # build-relevant sources live under poc/ (research crates) and crates/ (product crates, Phase 02-A onward)
    foreach ($top in 'poc', 'crates') {
        $dir = Join-Path $Root $top
        if (-not (Test-Path -LiteralPath $dir)) { continue }
        Get-ChildItem -LiteralPath $dir -Recurse -File | Where-Object {
            ($_.Extension -in '.rs', '.toml') -and ((Get-MfRelative $_.FullName) -notmatch '(^|/)target/')
        } | ForEach-Object { [pscustomobject]@{ path = (Get-MfRelative $_.FullName); sha256 = (Get-MfFileHash $_.FullName) } }
    }
}
function Get-MfConfigEntries {
    foreach ($p in 'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'clippy.toml', 'deny.toml', '.cargo/config.toml', 'rustfmt.toml') {
        $f = Join-Path $Root $p
        if (Test-Path -LiteralPath $f) { [pscustomobject]@{ path = $p; sha256 = (Get-MfFileHash $f) } }
    }
}
function Get-MfBinaryEntries {
    if (-not (Test-Path -LiteralPath $BinDir)) { return @() }
    Get-ChildItem -LiteralPath $BinDir -File -Filter '*.exe' | ForEach-Object {
        [pscustomobject]@{ path = $_.Name; sha256 = (Get-MfFileHash $_.FullName); bytes = $_.Length; modified = $_.LastWriteTime.ToString('s') }
    }
}
function Get-MfNativeEntries([string[]]$Dirs, [string[]]$Files) {
    foreach ($d in $Dirs) {
        $full = Join-Path $Root $d
        if (-not (Test-Path -LiteralPath $full)) { [pscustomobject]@{ path = $d; kind = 'dir'; sha256 = 'MISSING'; bytes = 0 }; continue }
        if ((Split-Path -Leaf $full) -eq 'include') {
            $inner = @(Get-ChildItem -LiteralPath $full -Recurse -File | ForEach-Object { [pscustomobject]@{ path = [IO.Path]::GetRelativePath($full, $_.FullName).Replace('\', '/'); sha256 = (Get-MfFileHash $_.FullName) } })
            [pscustomobject]@{ path = $d; kind = 'header-set'; sha256 = (Get-MfSetHash $inner); bytes = $inner.Count }
        } else {
            Get-ChildItem -LiteralPath $full -File | Where-Object { $_.Extension -in '.dll', '.exe', '.lib' } | ForEach-Object {
                [pscustomobject]@{ path = (Get-MfRelative $_.FullName); kind = 'binary'; sha256 = (Get-MfFileHash $_.FullName); bytes = $_.Length }
            }
        }
    }
    foreach ($f in $Files) {
        $full = Join-Path $Root $f
        if (Test-Path -LiteralPath $full) { [pscustomobject]@{ path = $f; kind = 'file'; sha256 = (Get-MfFileHash $full); bytes = (Get-Item -LiteralPath $full).Length } }
        else { [pscustomobject]@{ path = $f; kind = 'file'; sha256 = 'MISSING'; bytes = 0 } }
    }
}
function Get-MfScriptEntries {
    foreach ($p in $Scripts) {
        $f = Join-Path $Root $p
        if (Test-Path -LiteralPath $f) { [pscustomobject]@{ path = $p; sha256 = (Get-MfFileHash $f) } }
        else { [pscustomobject]@{ path = $p; sha256 = 'MISSING' } }
    }
}
function Invoke-MfGit([string[]]$GitArgs) {
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) { return $null }
    $o = & git -C $Root @GitArgs 2>$null
    if ($LASTEXITCODE -ne 0) { return $null }
    $o
}

if ($Action -eq 'Create') {
    # Task 014 rule: a historical manifest is never overwritten (every measurement generation has its own manifest and its own frozen folder).
    if (Test-Path -LiteralPath $Path) { Write-Host ('ERROR: ' + "manifest already exists and is never overwritten: $Path"); exit 2 }
    $bins = @(Get-MfBinaryEntries)
    $missing = @($RequiredBinaries | Where-Object { $n = $_; -not ($bins | Where-Object { $_.path -eq $n }) })
    if ($missing.Count) { Write-Host ("ERROR: " + "required binaries missing in ${BinDir}: $($missing -join ', ')"); exit 2 }
    $src = @(Get-MfSourceEntries)
    if ($src.Count -eq 0) { Write-Host ("ERROR: " + 'no sources found under poc/ or crates/'); exit 2 }
    $cfg = @(Get-MfConfigEntries)
    $scr = @(Get-MfScriptEntries)
    $badScripts = @($scr | Where-Object { $_.sha256 -eq 'MISSING' })
    if ($badScripts.Count) { Write-Host ("ERROR: " + "scripts missing: $($badScripts.path -join ', ')"); exit 2 }
    $nat = @(Get-MfNativeEntries $NativeDirs $NativeFiles)
    $badNat = @($nat | Where-Object { $_.sha256 -eq 'MISSING' })
    if ($badNat.Count) { Write-Host ("ERROR: " + "native components missing: $($badNat.path -join ', ')"); exit 2 }
    $head = Invoke-MfGit @('rev-parse', 'HEAD')
    $dirty = @(Invoke-MfGit @('status', '--porcelain'))
    $rustc = if (Get-Command rustc -ErrorAction SilentlyContinue) { (& rustc -V) } else { 'NOT AVAILABLE' }
    $rustcV = if (Get-Command rustc -ErrorAction SilentlyContinue) { (& rustc -vV) -join "`n" } else { '' }
    $triple = ($rustcV -split "`n" | Where-Object { $_ -like 'host:*' } | ForEach-Object { ($_ -replace '^host:\s*', '').Trim() } | Select-Object -First 1)
    $cargo = if (Get-Command cargo -ErrorAction SilentlyContinue) { (& cargo -V) } else { 'NOT AVAILABLE' }
    $envInfo = $null
    if (-not $NoEnvironment) {
        $cs = Get-CimInstance Win32_ComputerSystem -ErrorAction SilentlyContinue
        $cpu = Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | Select-Object -First 1
        $envInfo = [pscustomobject]@{
            os = ((cmd /c ver | Where-Object { $_ }) -join ' ')
            cpu = $cpu.Name; logical_processors = [Environment]::ProcessorCount
            ram_gib = if ($cs) { [math]::Round($cs.TotalPhysicalMemory / 1GB, 1) } else { $null }
            power_plan = ((powercfg /getactivescheme 2>$null) -replace 'GUID: \S+', '').Trim()
            qpc_freq_stopwatch = [Diagnostics.Stopwatch]::Frequency
            adapters = @(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
        }
    }
    $manifest = [pscustomobject]@{
        manifest_version = 1
        run_id = $(if ($RunId) { $RunId } else { 'run-' + (Get-Date -Format 'yyyyMMdd-HHmmss') })
        created = (Get-Date -Format 'o')
        git = [pscustomobject]@{ head = $head; uncommitted_entries = $dirty.Count; uncommitted_status_sha256 = (Get-MfSetHash ($dirty | ForEach-Object { [pscustomobject]@{ path = $_; sha256 = '-' } })) }
        toolchain = [pscustomobject]@{ rustc = $rustc; cargo = $cargo; host_triple = $triple; profile = $Profile; features = $Features }
        sources = [pscustomobject]@{ files = $src.Count; set_sha256 = (Get-MfSetHash $src); entries = $src }
        configuration = $cfg
        binaries = $bins
        required_binaries = $RequiredBinaries
        scripts = $scr
        native_dirs = $NativeDirs
        native_files = $NativeFiles
        natives = $nat
        acceptance_criteria = [pscustomobject]@{ defined_in = @('scripts/run-task005.ps1 (header)', 'scripts/run-p010-measurements.ps1 (header)', 'poc/capture-poc/src/criteria.rs', 'poc/capture-poc/src/phases.rs'); note = 'the files above are hashed as sources/scripts; criteria cannot change without changing a recorded hash' }
        environment = $envInfo
    }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent ([IO.Path]::GetFullPath($Path))) | Out-Null
    $manifest | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Path -Encoding utf8
    Write-Host ("manifest {0}: {1} sources, {2} configuration files, {3} binaries, {4} scripts; sources set {5}" -f $manifest.run_id, $src.Count, $cfg.Count, $bins.Count, $scr.Count, $manifest.sources.set_sha256.Substring(0, 12))
    exit 0
}

# ---- Verify
if (-not (Test-Path -LiteralPath $Path)) { Write-Host ("ERROR: " + "manifest not found: $Path"); exit 2 }
try { $m = Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json } catch { Write-Host ("ERROR: " + "manifest unreadable: $($_.Exception.Message)"); exit 2 }
$problems = [System.Collections.Generic.List[string]]::new()
$incomplete = [System.Collections.Generic.List[string]]::new()
foreach ($need in $RequiredBinaries) {
    if (-not ($m.binaries | Where-Object { $_.path -eq $need })) { $incomplete.Add("required binary not listed in the manifest: $need") }
}
if (-not $m.sources -or -not $m.sources.set_sha256 -or @($m.sources.entries).Count -eq 0) { $incomplete.Add('manifest lists no sources') }
if (-not ($m.configuration | Where-Object { $_.path -eq 'Cargo.lock' })) { $incomplete.Add('Cargo.lock not listed') }
if (-not $m.toolchain -or -not $m.toolchain.rustc) { $incomplete.Add('toolchain not listed') }
if ($incomplete.Count) { $incomplete | ForEach-Object { Write-Host "INCOMPLETE: $_" }; exit 2 }

$curSrc = @(Get-MfSourceEntries)
$recSrc = @($m.sources.entries)
foreach ($e in $recSrc) {
    $c = $curSrc | Where-Object { $_.path -eq $e.path }
    if (-not $c) { $problems.Add("source removed: $($e.path)") } elseif ($c.sha256 -ne $e.sha256) { $problems.Add("source changed: $($e.path)") }
}
foreach ($c in $curSrc) { if (-not ($recSrc | Where-Object { $_.path -eq $c.path })) { $problems.Add("source added: $($c.path)") } }
foreach ($e in @($m.configuration)) {
    $f = Join-Path $Root $e.path
    if (-not (Test-Path -LiteralPath $f)) { $problems.Add("configuration removed: $($e.path)") } elseif ((Get-MfFileHash $f) -ne $e.sha256) { $problems.Add("configuration changed: $($e.path)") }
}
$curBin = @(Get-MfBinaryEntries)
foreach ($e in @($m.binaries)) {
    $c = $curBin | Where-Object { $_.path -eq $e.path }
    if (-not $c) { $problems.Add("binary removed: $($e.path)") } elseif ($c.sha256 -ne $e.sha256) { $problems.Add("binary changed (rebuilt?): $($e.path)") }
}
foreach ($e in @($m.scripts)) {
    $f = Join-Path $Root $e.path
    if (-not (Test-Path -LiteralPath $f)) { $problems.Add("script removed: $($e.path)") } elseif ((Get-MfFileHash $f) -ne $e.sha256) { $problems.Add("script changed: $($e.path)") }
}
if ($m.natives) {
    $curNat = @(Get-MfNativeEntries @($m.native_dirs) @($m.native_files))
    foreach ($e in @($m.natives)) {
        $c = $curNat | Where-Object { $_.path -eq $e.path }
        if (-not $c) { $problems.Add("native component removed: $($e.path)") } elseif ($c.sha256 -ne $e.sha256) { $problems.Add("native component changed: $($e.path)") }
    }
    foreach ($c in $curNat) { if (-not ($m.natives | Where-Object { $_.path -eq $c.path })) { $problems.Add("native component added: $($c.path)") } }
}
$headNow = Invoke-MfGit @('rev-parse', 'HEAD')
if ($m.git.head -and $headNow -and $headNow -ne $m.git.head) {
    $ancestor = $false
    if ($AllowAncestorHead) {
        & git -C $Root merge-base --is-ancestor $m.git.head $headNow 2>$null
        $ancestor = ($LASTEXITCODE -eq 0)
    }
    if ($ancestor) { Write-Host "NOTE: git HEAD moved from $($m.git.head) to $headNow (an ancestor, accepted by -AllowAncestorHead); all recorded hashes are verified separately" }
    else { $problems.Add("git HEAD changed: $($m.git.head) -> $headNow") }
}
if ($problems.Count) {
    $problems | ForEach-Object { Write-Host "MISMATCH: $_" }
    Write-Host ("manifest {0}: FAIL ({1} differences)" -f $m.run_id, $problems.Count)
    exit 1
}
Write-Host ("manifest {0}: PASS ({1} sources, {2} configuration files, {3} binaries, {4} scripts identical)" -f $m.run_id, $recSrc.Count, @($m.configuration).Count, @($m.binaries).Count, @($m.scripts).Count)
exit 0
