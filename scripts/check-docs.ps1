#requires -Version 7.0
<#
.SYNOPSIS
  MomentForge documentation gate. Two explicit scopes (decision D-014):
    -Mode Historical : the frozen Phase 00 baseline (IDs G0-01..G0-08 automatic, G0-09/G0-10 manual records).
                       Checked against the baseline COMMIT recorded in docs/BASELINES.md (extracted to a
                       scratch folder), so it keeps working after Rust code appears. -Candidate checks the
                       working tree as a baseline candidate BEFORE the baseline commit exists.
    -Mode Current    : documentation rules valid for the whole project lifetime (DOC-01..DOC-10 automatic,
                       DOC-M1/DOC-M2 manual records). Default.
    -Mode All        : both.
.DESCRIPTION
  Read-only (except a scratch folder under perf-results/ that is removed in a finally block).
  Output is split into AUTO checks (executed by this script) and MANUAL records (the script only verifies that a
  complete review record exists in docs/MANUAL_REVIEWS.md; it does not judge its content).
  Statuses: PASS / FAIL / BLOCKED / NOT RUN / N/A (docs/QUALITY_GATES.md).
  Exit code: 0 = everything required PASS (or N/A); 1 = at least one FAIL; 2 = no FAIL but BLOCKED / NOT RUN.
#>
[CmdletBinding()]
param(
    [string]$Root = (Split-Path -Parent $PSScriptRoot),
    [ValidateSet('Current', 'Historical', 'All')][string]$Mode = 'Current',
    [switch]$Candidate,
    # DOC-07 compares the declared count with (actual commits + CommitDelta). check-publication.ps1 passes 1 before the commit it
    # guards (the declared number is the count AFTER that commit) and 0 after it; any other value is refused.
    [ValidateRange(0, 1)][int]$CommitDelta = 0
)

$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path -LiteralPath $Root).Path

$ExpectedLogoSha256 = 'DCB6871FD047B600180B9C8E6C1EB1653DE5053C96BB46BD1A74BBBC99B3DBD9'
$LogoRel = 'assets/branding/Logo MomentForge.png'
$ExpectedIconSha256 = '6C3D3FBF2EEB7FD6337CBFD931293F911D2E83C8072E6D86AD280939D530D19B'   # Task 019: the official application icon symbol (read only)
$IconRel = 'assets/branding/ikona momentforge.png'
$BaselineSubject = 'docs: establish MomentForge project foundation'

# Required files of the frozen Phase 00 definition.
$Phase00Files = @(
    'CLAUDE.md', 'AGENTS.md', 'README.md', 'CHANGELOG.md', '.gitignore', $LogoRel,
    'docs/PROJECT_VISION.md', 'docs/REQUIREMENTS.md', 'docs/ARCHITECTURE.md', 'docs/ROADMAP.md',
    'docs/PROJECT_STATE.md', 'docs/HANDOFF.md', 'docs/DECISIONS.md', 'docs/QUALITY_GATES.md',
    'docs/PERFORMANCE.md', 'docs/TESTING.md', 'docs/KNOWN_ISSUES.md', 'docs/ENVIRONMENT.md',
    'docs/BRANDING.md', 'docs/RESEARCH.md', 'docs/phases/PHASE_00_FOUNDATION.md'
)
$Phase00Dirs = @('docs/adr', 'docs/phases')
# Active documentation requirements added after Phase 00 (Current mode only).
$ActiveDocFiles = @('docs/MANUAL_REVIEWS.md', 'docs/DEPENDENCIES.md', 'docs/UNSAFE_INVENTORY.md')
# Required once Rust code exists (any *.rs / Cargo.toml in the tree).
$CodeStageFiles = @('rust-toolchain.toml', 'Cargo.toml', 'Cargo.lock', 'scripts/quality.ps1',
    'docs/phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md', 'docs/phases/PHASE_01_P01_0R_HARNESS_HARDENING.md', 'deny.toml', 'scripts/install-cargo-tools.ps1')

$ExcludedDirs = '[\\/](\.git|target|perf-results)[\\/]'

function New-Result([string]$Id, [string]$Kind, [string]$Status, [string]$Desc, [string]$Detail = '') {
    [pscustomobject]@{ Id = $Id; Kind = $Kind; Status = $Status; Desc = $Desc; Detail = $Detail }
}

function Remove-Code([string]$text) {
    $t = [regex]::Replace($text, '(?s)```.*?```', '')
    return [regex]::Replace($t, '`[^`\r\n]*`', '')
}

function Get-Slug([string]$heading) {
    $h = $heading.Trim().ToLowerInvariant().Replace('`', '')
    $h = [regex]::Replace($h, '\[([^\]]*)\]\([^)]*\)', '$1')
    $h = [regex]::Replace($h, '[^\p{L}\p{Nd}\s\-_]', '')
    return ($h -replace '\s', '-')
}

function Get-RelFiles([string]$TreeRoot) {
    # Exclusions are evaluated on the path RELATIVE to the tree root (the extracted baseline itself lives
    # under perf-results/, so an absolute-path filter would drop every file).
    @(Get-ChildItem -LiteralPath $TreeRoot -Recurse -File -Force | Where-Object {
            $rel = [System.IO.Path]::GetRelativePath($TreeRoot, $_.FullName).Replace('\', '/')
            $rel -notmatch '(^|/)(\.git|target|perf-results|tools)/'
        })
}

# ------------------------------------------------------------------------------------------------
# Automatic checks on a documentation tree. $Scope = 'Historical' | 'Current'. Returns result objects.
# ------------------------------------------------------------------------------------------------
function Test-DocTree([string]$TreeRoot, [string]$Scope, [bool]$HasGit) {
    $ids = if ($Scope -eq 'Historical') {
        @{ Files = 'G0-01'; Subst = 'G0-02'; Links = 'G0-03'; Logo = 'G0-04'; Ignore = 'G0-05'; Code = 'G0-06'; Idents = 'G0-08' }
    } else {
        @{ Files = 'DOC-01'; Subst = 'DOC-02'; Links = 'DOC-03'; Logo = 'DOC-04'; Ignore = 'DOC-05'; Code = 'DOC-06'; Idents = 'DOC-08' }
    }
    $out = [System.Collections.Generic.List[object]]::new()
    $files = Get-RelFiles $TreeRoot
    $rels = @($files | ForEach-Object { [System.IO.Path]::GetRelativePath($TreeRoot, $_.FullName).Replace('\', '/') })
    $codeFiles = @($rels | Where-Object { $_ -match '\.(rs|toml)$' -or $_ -eq 'Cargo.lock' })
    $hasRust = [bool](@($rels | Where-Object { $_ -match '\.rs$' -or $_ -eq 'Cargo.toml' }).Count)

    # --- files ---
    $required = [System.Collections.Generic.List[string]]::new()
    $Phase00Files | ForEach-Object { $required.Add($_) }
    if ($Scope -eq 'Current') {
        $ActiveDocFiles | ForEach-Object { $required.Add($_) }
        if ($hasRust) { $CodeStageFiles | ForEach-Object { $required.Add($_) } }
        if ($HasGit) {
            & git -C $TreeRoot rev-parse --verify -q HEAD *> $null
            if ($LASTEXITCODE -eq 0) { $required.Add('docs/BASELINES.md') }
        }
    }
    $missing = @()
    foreach ($f in $required) { if (-not (Test-Path -LiteralPath (Join-Path $TreeRoot $f) -PathType Leaf)) { $missing += $f } }
    foreach ($d in $Phase00Dirs) { if (-not (Test-Path -LiteralPath (Join-Path $TreeRoot $d) -PathType Container)) { $missing += "$d/" } }
    $adrCount = @($rels | Where-Object { $_ -match '^docs/adr/\d{4}-.+\.md$' }).Count
    if ($adrCount -lt 1) { $missing += 'docs/adr/NNNN-*.md (at least one ADR)' }
    if ($missing.Count -eq 0) { $out.Add((New-Result $ids.Files 'AUTO' 'PASS' 'required files and directories exist' "files=$($required.Count) adr=$adrCount")) }
    else { $out.Add((New-Result $ids.Files 'AUTO' 'FAIL' 'required files missing' ($missing -join '; '))) }

    # --- substance / markers ---
    $mdFiles = @($files | Where-Object { $_.Extension -eq '.md' })
    $thin = @(); $markers = @()
    foreach ($f in $mdFiles) {
        $rel = [System.IO.Path]::GetRelativePath($TreeRoot, $f.FullName).Replace('\', '/')
        $raw = Get-Content -LiteralPath $f.FullName -Raw -Encoding utf8
        # Size floor does not apply to CHANGELOG.md (append-only log) and docs/adr/README.md (format note).
        if ($rel -notmatch '^(docs/adr/README|CHANGELOG)\.md$' -and $f.Length -lt 1200) { $thin += "$rel ($($f.Length) B)" }
        if ((Remove-Code $raw) -cmatch '\b(TODO|TBD|FIXME|WYPE\u0141NIJ)\b|(?i:lorem ipsum)') { $markers += $rel }
    }
    if ($thin.Count -eq 0 -and $markers.Count -eq 0) { $out.Add((New-Result $ids.Subst 'AUTO' 'PASS' 'documents have substance (>=1200 B) and no placeholder markers' "checked=$($mdFiles.Count)")) }
    else { $out.Add((New-Result $ids.Subst 'AUTO' 'FAIL' 'thin documents or placeholder markers' (("thin: " + ($thin -join ', ')) + ' | markers: ' + ($markers -join ', ')))) }

    # --- links + anchors ---
    $slugCache = @{}
    $getSlugs = {
        param($path)
        if ($slugCache.ContainsKey($path)) { return $slugCache[$path] }
        $set = [System.Collections.Generic.HashSet[string]]::new()
        $raw = Get-Content -LiteralPath $path -Raw -Encoding utf8
        $noFence = [regex]::Replace($raw, '(?s)```.*?```', '')
        foreach ($m in [regex]::Matches($noFence, '(?m)^#{1,6}\s+(.+?)\s*$')) { [void]$set.Add((Get-Slug $m.Groups[1].Value)) }
        $slugCache[$path] = $set
        return $set
    }
    $badLinks = @(); $linkCount = 0
    # D-237: verbatim archive copies listed in docs/archive/manifest.json keep their ORIGINAL relative links; their content is protected by DOC-10
    # (SHA-256), so their outgoing links are not checked here. Links INTO the archive and every other file are checked. No manifest = no exemption.
    . (Join-Path $PSScriptRoot 'mf-docs-integrity.ps1')
    $verbatim = @(Get-MfArchiveVerbatimPaths $TreeRoot)
    foreach ($f in $mdFiles) {
        $rel = [System.IO.Path]::GetRelativePath($TreeRoot, $f.FullName).Replace('\', '/')
        if ($verbatim -contains $rel) { continue }
        $text = Remove-Code (Get-Content -LiteralPath $f.FullName -Raw -Encoding utf8)
        foreach ($m in [regex]::Matches($text, '\[[^\]]*\]\(([^)\s]+)\)')) {
            $target = [System.Uri]::UnescapeDataString($m.Groups[1].Value)
            if ($target -match '^(https?:|mailto:)') { continue }
            $linkCount++
            $pathPart = $target; $frag = $null
            if ($target.Contains('#')) { $i = $target.IndexOf('#'); $pathPart = $target.Substring(0, $i); $frag = $target.Substring($i + 1) }
            $dest = if ([string]::IsNullOrEmpty($pathPart)) { $f.FullName } else { [System.IO.Path]::GetFullPath((Join-Path $f.DirectoryName $pathPart)) }
            if (-not (Test-Path -LiteralPath $dest)) { $badLinks += "$rel -> $target (file missing)"; continue }
            if ($frag -and $dest -like '*.md') {
                if (-not (& $getSlugs $dest).Contains($frag.ToLowerInvariant())) { $badLinks += "$rel -> $target (anchor missing)" }
            }
        }
    }
    if ($badLinks.Count -eq 0) { $out.Add((New-Result $ids.Links 'AUTO' 'PASS' 'all relative links and anchors resolve' "links=$linkCount")) }
    else { $out.Add((New-Result $ids.Links 'AUTO' 'FAIL' 'broken links' ($badLinks -join ' | '))) }

    # --- logo ---
    $logoPath = Join-Path $TreeRoot $LogoRel
    if (-not (Test-Path -LiteralPath $logoPath)) { $out.Add((New-Result $ids.Logo 'AUTO' 'FAIL' 'logo missing' $LogoRel)) }
    else {
        $bytes = [System.IO.File]::ReadAllBytes($logoPath)
        $isPng = ($bytes.Length -gt 8) -and (($bytes[0..7] | ForEach-Object { '{0:X2}' -f $_ }) -join ' ') -eq '89 50 4E 47 0D 0A 1A 0A'
        $hash = (Get-FileHash -LiteralPath $logoPath -Algorithm SHA256).Hash
        $brandPath = Join-Path $TreeRoot 'docs/BRANDING.md'
        $brandOk = (Test-Path -LiteralPath $brandPath) -and (Get-Content -LiteralPath $brandPath -Raw -Encoding utf8).Contains($ExpectedLogoSha256)
        # Task 019: the official icon symbol is checked together with the logo in the current tree (it did not exist in the Phase 00 baseline)
        $iconOk = $true; $iconNote = ''
        if ($Scope -eq 'Current') {
            $iconPath = Join-Path $TreeRoot $IconRel
            if (-not (Test-Path -LiteralPath $iconPath)) { $iconOk = $false; $iconNote = ' icon missing' }
            else {
                $ib = [System.IO.File]::ReadAllBytes($iconPath); $ih = (Get-FileHash -LiteralPath $iconPath -Algorithm SHA256).Hash
                $iPng = ($ib.Length -gt 8) -and (($ib[0..7] | ForEach-Object { '{0:X2}' -f $_ }) -join ' ') -eq '89 50 4E 47 0D 0A 1A 0A'
                $iDoc = (Test-Path -LiteralPath $brandPath) -and (Get-Content -LiteralPath $brandPath -Raw -Encoding utf8).Contains($ExpectedIconSha256)
                $iconOk = $iPng -and $ih -eq $ExpectedIconSha256 -and $iDoc; $iconNote = " icon png=$iPng hash=$ih documented=$iDoc"
            }
        }
        if ($isPng -and $hash -eq $ExpectedLogoSha256 -and $brandOk -and $iconOk) { $out.Add((New-Result $ids.Logo 'AUTO' 'PASS' $(if ($Scope -eq 'Current') { 'logo and application icon are PNG, hashes match script and docs/BRANDING.md' } else { 'logo is PNG, hash matches script and docs/BRANDING.md' }) $hash)) }
        else { $out.Add((New-Result $ids.Logo 'AUTO' 'FAIL' 'logo or icon changed or hash not documented' "png=$isPng hash=$hash$iconNote")) }
    }

    # --- .gitignore behaviour ---
    $git = Get-Command git -ErrorAction SilentlyContinue
    if (-not $git) { $out.Add((New-Result $ids.Ignore 'AUTO' 'BLOCKED' 'git not available' '')) }
    elseif (-not $HasGit) { $out.Add((New-Result $ids.Ignore 'AUTO' 'BLOCKED' 'no git repository to evaluate ignore rules' '')) }
    else {
        $mustIgnore = @('recording.mp4', 'clip.mkv', 'app.log', '.env', 'cache/x.bin', 'target/debug/x', 'library.sqlite', 'secrets.json')
        $mustTrack = @($LogoRel, 'docs/PROJECT_STATE.md', 'docs/adr/0001-record-architecture-decisions.md', 'Cargo.lock', 'scripts/check-docs.ps1')
        if ($Scope -eq 'Current') {
            $mustIgnore += @('perf-results/run1/samples.csv', 'perf-results/run1/meta.json')
            $mustTrack += @('rust-toolchain.toml', 'poc/measurement-harness/src/main.rs', 'docs/MANUAL_REVIEWS.md')
        }
        $bad = @()
        foreach ($p in $mustIgnore) { & git -C $TreeRoot check-ignore -q -- $p 2>$null; if ($LASTEXITCODE -ne 0) { $bad += "not ignored: $p" } }
        foreach ($p in $mustTrack) { & git -C $TreeRoot check-ignore -q -- $p 2>$null; if ($LASTEXITCODE -eq 0) { $bad += "wrongly ignored: $p" } }
        if ($bad.Count -eq 0) { $out.Add((New-Result $ids.Ignore 'AUTO' 'PASS' '.gitignore ignores recordings/cache/logs/secrets (and raw measurements) and keeps logo/docs/lockfile/code' "ignore=$($mustIgnore.Count) track=$($mustTrack.Count)")) }
        else { $out.Add((New-Result $ids.Ignore 'AUTO' 'FAIL' '.gitignore problems' ($bad -join '; '))) }
    }

    # --- code location ---
    if ($Scope -eq 'Historical') {
        # Frozen requirement of the Phase 00 baseline: no Rust sources and no Cargo manifests at all.
        if ($codeFiles.Count -eq 0) { $out.Add((New-Result $ids.Code 'AUTO' 'PASS' 'baseline contains no Rust sources, no .toml and no Cargo.lock' '')) }
        else { $out.Add((New-Result $ids.Code 'AUTO' 'FAIL' 'baseline contains code or Cargo files' ($codeFiles -join ', '))) }
    } else {
        # Active rule: experimental code only under poc/, library crates only under crates/ (Phase 02-A onward); only allow-listed
        # toolchain/config files at the root.
        $rootAllowed = @('Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'rustfmt.toml', 'clippy.toml', 'deny.toml', '.cargo/config.toml')
        $stray = @($codeFiles | Where-Object { $_ -notmatch '^(poc|crates)/' -and ($rootAllowed -notcontains $_) })
        if ($stray.Count -eq 0) { $out.Add((New-Result $ids.Code 'AUTO' 'PASS' 'code confined to poc/ (experiments) and crates/ (library crates); root contains only allow-listed Cargo/toolchain files' "code_files=$($codeFiles.Count)")) }
        else { $out.Add((New-Result $ids.Code 'AUTO' 'FAIL' 'code or config outside poc/, crates/ and the root allow-list' ($stray -join ', '))) }
    }

    # --- identifiers ---
    $getDefined = {
        param($file, $pattern)
        $p = Join-Path $TreeRoot $file
        if (-not (Test-Path -LiteralPath $p)) { return @() }
        $raw = Get-Content -LiteralPath $p -Raw -Encoding utf8
        return @([regex]::Matches($raw, $pattern) | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique)
    }
    $definedR = & $getDefined 'docs/KNOWN_ISSUES.md' '(?m)^\|\s*(R-\d{2})\s*\|'
    $definedREQ = & $getDefined 'docs/REQUIREMENTS.md' '(?m)^\|\s*((?:REQ|NO)-[A-Z]+-\d{2})\s*\|'
    $definedD = & $getDefined 'docs/DECISIONS.md' '(?m)^\|\s*(D-\d{3})\s*\|'
    $unknown = @()
    foreach ($f in $mdFiles) {
        $rel = [System.IO.Path]::GetRelativePath($TreeRoot, $f.FullName).Replace('\', '/')
        $raw = Get-Content -LiteralPath $f.FullName -Raw -Encoding utf8
        foreach ($m in [regex]::Matches($raw, '\bR-\d{2}\b')) { if ($definedR -notcontains $m.Value) { $unknown += "${rel}: $($m.Value)" } }
        foreach ($m in [regex]::Matches($raw, '\b(?:REQ|NO)-[A-Z]+-\d{2}\b')) { if ($definedREQ -notcontains $m.Value) { $unknown += "${rel}: $($m.Value)" } }
        foreach ($m in [regex]::Matches($raw, '\bD-\d{3}\b')) { if ($definedD -notcontains $m.Value) { $unknown += "${rel}: $($m.Value)" } }
    }
    $unknown = @($unknown | Sort-Object -Unique)
    if ($definedR.Count -eq 0 -or $definedREQ.Count -eq 0 -or $definedD.Count -eq 0) { $out.Add((New-Result $ids.Idents 'AUTO' 'FAIL' 'registers empty (risks/requirements/decisions)' '')) }
    elseif ($unknown.Count -eq 0) { $out.Add((New-Result $ids.Idents 'AUTO' 'PASS' 'all referenced R-xx / REQ-* / D-xxx identifiers are defined' "risks=$($definedR.Count) req=$($definedREQ.Count) decisions=$($definedD.Count)")) }
    else { $out.Add((New-Result $ids.Idents 'AUTO' 'FAIL' 'undefined identifiers referenced' ($unknown -join ' | '))) }
    return $out
}

# ------------------------------------------------------------------------------------------------
# Manual review records: verifies presence/completeness only (decision D-014).
# ------------------------------------------------------------------------------------------------
function Test-ManualRecords([string[]]$Ids, [string]$Desc) {
    $path = Join-Path $Root 'docs/MANUAL_REVIEWS.md'
    $out = [System.Collections.Generic.List[object]]::new()
    $rows = @()
    if (Test-Path -LiteralPath $path) {
        $raw = Get-Content -LiteralPath $path -Raw -Encoding utf8
        foreach ($m in [regex]::Matches($raw, '(?m)^\|\s*([A-Z0-9\-]+)\s*\|\s*(\d{4}-\d{2}-\d{2})\s*\|\s*([^|]+?)\s*\|\s*(PASS|FAIL|BLOCKED)\s*\|\s*(.+?)\s*\|\s*$')) {
            $rows += [pscustomobject]@{ Id = $m.Groups[1].Value; Date = $m.Groups[2].Value; By = $m.Groups[3].Value; Result = $m.Groups[4].Value; Evidence = $m.Groups[5].Value; Idx = $rows.Count }
        }
    }
    foreach ($id in $Ids) {
        $latest = $rows | Where-Object Id -eq $id | Sort-Object Date, Idx | Select-Object -Last 1   # newest date; later row wins on the same date
        $d = $Desc
        if (-not $latest) { $out.Add((New-Result $id 'MANUAL' 'NOT RUN' "$d - no review record in docs/MANUAL_REVIEWS.md" '')) }
        elseif ($latest.Evidence.Length -lt 80) { $out.Add((New-Result $id 'MANUAL' 'FAIL' "$d - record has no real evidence (<80 chars)" "date=$($latest.Date)")) }
        else { $out.Add((New-Result $id 'MANUAL' $latest.Result "$d - manual record by $($latest.By)" "date=$($latest.Date) result=$($latest.Result)")) }
    }
    return $out
}

function Get-RepoFacts {
    $facts = @{ HasGit = $false; Commits = 0; HasHead = $false; Remotes = @() }
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) { return $facts }
    if (-not (Test-Path -LiteralPath (Join-Path $Root '.git'))) { return $facts }
    $facts.HasGit = $true
    $facts.Remotes = @(& git -C $Root remote)
    & git -C $Root rev-parse --verify -q HEAD *> $null
    if ($LASTEXITCODE -eq 0) { $facts.HasHead = $true; $facts.Commits = [int](& git -C $Root rev-list --count HEAD) }
    return $facts
}

function Invoke-Historical {
    $facts = Get-RepoFacts
    $res = [System.Collections.Generic.List[object]]::new()
    if (-not $facts.HasGit) {
        $res.Add((New-Result 'G0-05' 'AUTO' 'BLOCKED' 'historical gate needs git' ''))
        return $res
    }
    if ($Candidate) {
        # Baseline candidate = working tree before the baseline commit exists.
        $tree = Test-DocTree $Root 'Historical' $true
        foreach ($r in $tree) { $res.Add($r) }
        if (-not $facts.HasHead -and $facts.Remotes.Count -eq 0) { $res.Add((New-Result 'G0-07' 'AUTO' 'PASS' 'candidate mode: no commits yet and no remote (baseline commit not created)' '')) }
        else { $res.Add((New-Result 'G0-07' 'AUTO' 'FAIL' '-Candidate is valid only before the baseline commit and without remotes' "commits=$($facts.Commits) remotes=$($facts.Remotes -join ',')")) }
    } else {
        $bl = Join-Path $Root 'docs/BASELINES.md'
        $hash = $null
        if (Test-Path -LiteralPath $bl) {
            $m = [regex]::Match((Get-Content -LiteralPath $bl -Raw -Encoding utf8), '(?m)^Phase 00 baseline commit:\s*([0-9a-f]{40})\s*$')
            if ($m.Success) { $hash = $m.Groups[1].Value }
        }
        if (-not $hash) {
            $res.Add((New-Result 'G0-07' 'AUTO' 'BLOCKED' 'baseline commit not recorded (docs/BASELINES.md line "Phase 00 baseline commit: <sha>")' ''))
            return $res
        }
        & git -C $Root cat-file -e "$hash^{commit}" 2>$null
        if ($LASTEXITCODE -ne 0) { $res.Add((New-Result 'G0-07' 'AUTO' 'FAIL' 'baseline commit missing from repository' $hash)); return $res }
        $parents = @(& git -C $Root rev-list --parents -n 1 $hash)[0].Split(' ')
        $subject = (& git -C $Root log -1 --format=%s $hash)
        $scratchBase = Join-Path $Root 'perf-results'
        $tmp = Join-Path $scratchBase ("tmp-baseline-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
        $zip = "$tmp.zip"
        try {
            New-Item -ItemType Directory -Force -Path $tmp | Out-Null
            & git -C $Root archive --format=zip -o $zip $hash
            if ($LASTEXITCODE -ne 0) { throw "git archive failed" }
            Expand-Archive -LiteralPath $zip -DestinationPath $tmp -Force
            & git -C $tmp init -q -b main
            $tree = Test-DocTree $tmp 'Historical' $true
            foreach ($r in $tree) { $res.Add($r) }
        } finally {
            foreach ($p in @($tmp, $zip)) {
                if ((Test-Path -LiteralPath $p) -and $p.StartsWith($scratchBase)) { Remove-Item -LiteralPath $p -Recurse -Force -ErrorAction SilentlyContinue }
            }
        }
        if ($parents.Count -eq 1 -and $subject -eq $BaselineSubject) { $res.Add((New-Result 'G0-07' 'AUTO' 'PASS' 'baseline is a root commit with the agreed subject; its tree was checked above' $hash.Substring(0, 12))) }
        else { $res.Add((New-Result 'G0-07' 'AUTO' 'FAIL' 'baseline commit is not a root commit or has an unexpected subject' "parents=$($parents.Count - 1) subject=$subject")) }
    }
    return $res
}

function Invoke-Current {
    $facts = Get-RepoFacts
    $res = [System.Collections.Generic.List[object]]::new()
    $tree = Test-DocTree $Root 'Current' $facts.HasGit
    foreach ($r in $tree) { $res.Add($r) }
    # DOC-07: current git state
    if (-not $facts.HasGit) { $res.Add((New-Result 'DOC-07' 'AUTO' 'BLOCKED' 'git not available or not a repository' '')) }
    else {
        $state = Get-Content -LiteralPath (Join-Path $Root 'docs/PROJECT_STATE.md') -Raw -Encoding utf8
        $m = [regex]::Match($state, '(?m)^\s*Liczba commit\u00f3w:\s*(\d+)\s*$')
        # Task 009: the ONLY authorized remote is 'origin' = the owner's repository (fetch and push URL, no credentials in the URL).
        $authorizedUrl = 'https://github.com/Czekosabe/MomentForge.git'
        $badRemotes = @($facts.Remotes | Where-Object { $_ -ne 'origin' })
        if ($facts.Remotes -contains 'origin') {
            $urls = @(& git -C $Root remote get-url --all origin) + @(& git -C $Root remote get-url --push --all origin)
            if (@($urls | Where-Object { $_ -ne $authorizedUrl }).Count -gt 0) { $badRemotes += "origin=$($urls -join ',')" }
        }
        if ($badRemotes.Count -gt 0) { $res.Add((New-Result 'DOC-07' 'AUTO' 'FAIL' 'unauthorized remote repository (only origin = the owner repository is allowed)' ($badRemotes -join ','))) }
        elseif (-not $m.Success) { $res.Add((New-Result 'DOC-07' 'AUTO' 'FAIL' 'PROJECT_STATE.md lacks the line "Liczba commitow: N"' '')) }
        elseif ([int]$m.Groups[1].Value -ne ($facts.Commits + $CommitDelta)) { $res.Add((New-Result 'DOC-07' 'AUTO' 'FAIL' 'commit count differs from PROJECT_STATE.md' "actual=$($facts.Commits) delta=$CommitDelta declared=$($m.Groups[1].Value)")) }
        else { $res.Add((New-Result 'DOC-07' 'AUTO' 'PASS' 'no unauthorized remote; commit count matches PROJECT_STATE.md' "commits=$($facts.Commits)")) }
    }
    # DOC-09 (Task 024 remediation): PROJECT_STATE.md consistency (no spliced paragraph, the status row names the newest task)
    . (Join-Path $PSScriptRoot 'mf-docs-guard.ps1')
    $stateText = if (Test-Path -LiteralPath (Join-Path $Root 'docs/PROJECT_STATE.md')) { Get-Content -LiteralPath (Join-Path $Root 'docs/PROJECT_STATE.md') -Raw -Encoding utf8 } else { '' }
    $sp = @(Test-MfStateConsistency -Text $stateText)
    if ($sp.Count -eq 0) { $res.Add((New-Result 'DOC-09' 'AUTO' 'PASS' 'PROJECT_STATE.md is consistent (no spliced paragraph; the status row names the newest task)' '')) }
    else { $res.Add((New-Result 'DOC-09' 'AUTO' 'FAIL' 'PROJECT_STATE.md is inconsistent' ($sp -join ' | '))) }
    # DOC-10 (Documentation Consolidation, D-232/ADR 0064): verbatim archive unchanged, no identifier lost, mandatory safeguards still present
    . (Join-Path $PSScriptRoot 'mf-docs-integrity.ps1')
    $di = @(Test-MfDocsIntegrity -Root $Root)
    if ($di.Count -eq 0) { $res.Add((New-Result 'DOC-10' 'AUTO' 'PASS' 'documentation integrity: archive hashes, identifier sets and mandatory safeguards intact' '')) }
    else { $res.Add((New-Result 'DOC-10' 'AUTO' 'FAIL' 'documentation integrity broken' ($di -join ' | '))) }
    return $res
}

# ----------------------------------------- run + report -----------------------------------------
$all = [System.Collections.Generic.List[object]]::new()
$sections = [System.Collections.Generic.List[object]]::new()

if ($Mode -in 'Historical', 'All') {
    $a = Invoke-Historical
    $m = Test-ManualRecords @('G0-09', 'G0-10') 'Phase 00 manual review'
    $sections.Add([pscustomobject]@{ Title = 'HISTORICAL (Phase 00 baseline)'; Auto = $a; Manual = $m })
}
if ($Mode -in 'Current', 'All') {
    $a = Invoke-Current
    $m = Test-ManualRecords @('DOC-M1', 'DOC-M2') 'current-scope manual review'
    $sections.Add([pscustomobject]@{ Title = 'CURRENT (rules valid for the whole project)'; Auto = $a; Manual = $m })
}

$count = { param($list, $s) @($list | Where-Object Status -eq $s).Count }
foreach ($s in $sections) {
    Write-Host "=== $($s.Title) ==="
    foreach ($r in @($s.Auto) + @($s.Manual)) {
        $line = '[{0,-6}] {1,-7} {2,-8} {3}' -f $r.Kind, $r.Id, $r.Status, $r.Desc
        if ($r.Detail) { $line += "  [$($r.Detail)]" }
        Write-Host $line
        $all.Add($r)
    }
    $na = @($s.Auto).Count; $nm = @($s.Manual).Count
    Write-Host ("  AUTO   : executed {0}: PASS={1} FAIL={2} BLOCKED={3} NOT RUN={4}" -f $na, (& $count $s.Auto 'PASS'), (& $count $s.Auto 'FAIL'), (& $count $s.Auto 'BLOCKED'), (& $count $s.Auto 'NOT RUN'))
    Write-Host ("  MANUAL : records checked {0}: PASS={1} FAIL={2} BLOCKED={3} NOT RUN={4} (script verifies the record exists, not its content)" -f $nm, (& $count $s.Manual 'PASS'), (& $count $s.Manual 'FAIL'), (& $count $s.Manual 'BLOCKED'), (& $count $s.Manual 'NOT RUN'))
}
$fail = & $count $all 'FAIL'
$blocked = (& $count $all 'BLOCKED') + (& $count $all 'NOT RUN')
Write-Host ("OVERALL: FAIL={0} BLOCKED/NOT RUN={1}" -f $fail, $blocked)
if ($fail -gt 0) { exit 1 }
if ($blocked -gt 0) { exit 2 }
exit 0
