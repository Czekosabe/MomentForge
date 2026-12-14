#requires -Version 7.0
<#
.SYNOPSIS
  MomentForge quality gate v1 (P01-0). One command, unambiguous statuses, non-zero exit code on failure.
.DESCRIPTION
  Modes
    quick   (default) deterministic and fast: toolchain, docs (current), logo, Cargo config, rustfmt, clippy, tests,
                      debug build, unsafe/FFI inventory, dependency register, no leftover test processes.
    full              quick + historical docs gate + release build + release tests + dependency audit tools.
    measure           the LONG measurement scenarios (scripts/run-p010-measurements.ps1, ~33 min). Never part of quick/full.
  Statuses: PASS / FAIL / BLOCKED / NOT RUN / N/A (docs/QUALITY_GATES.md). A missing tool is BLOCKED, never PASS.
  Exit code: 0 = every REQUIRED check of the mode is PASS (or N/A); 1 = at least one FAIL; 2 = no FAIL but a required
             check is BLOCKED or NOT RUN. "Advisory" checks (cargo-audit / cargo-deny when not installed) are printed but
             do not change the exit code unless -Strict is given.
  -Skip <ids>   explicitly skip checks: they are reported NOT RUN (required checks then make the exit code 2).
  -Only <ids>   run only the selected checks (developer convenience; others are reported N/A (not selected)). The
                final gate of a task is always run WITHOUT -Only.
  The gate never installs anything and never modifies source files.
#>
[CmdletBinding()]
param(
    [ValidateSet('quick', 'full', 'measure')][string]$Mode = 'quick',
    # passed to check-docs.ps1 -CommitDelta (DOC-07): 1 only when the gate runs on the tree of a commit that is about to be made (ADR 0046)
    [ValidateRange(0, 1)][int]$CommitDelta = 0,
    [string]$Root = (Split-Path -Parent $PSScriptRoot),
    [string[]]$Skip = @(),
    [string[]]$Only = @(),
    [switch]$Strict,
    [string]$Json = '',
    [string]$ToolsDir = 'tools/cargo-tools',
    [string[]]$Scenarios = @(),
    [string]$ManifestPath = ''
)
$ErrorActionPreference = 'Stop'
# pwsh -File delivers an array argument as ONE comma-joined string: split explicitly.
$Skip = @($Skip | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$Only = @($Only | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$Scenarios = @($Scenarios | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$Root = (Resolve-Path -LiteralPath $Root).Path
Set-Location $Root
. (Join-Path $Root 'scripts/env.ps1') 3>$null

# ---- RES-01 resource precheck (Task 015, scripts/resource-guard.ps1): an expensive gate does not even start on a machine
# without enough free memory/commit/disk. Skipped only when the caller is itself the guard (MF_RESOURCE_GUARDED=1), which
# already checked the same criteria. Never retried automatically; nothing is killed here.
if ($env:MF_RESOURCE_GUARDED -ne '1') {
    $resClass = if ($Mode -eq 'quick') { 'Light' } else { 'Heavy' }
    $resArgs = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'resource-guard.ps1'), '-Action', 'Check', '-Class', $resClass, '-Name', "quality-$Mode")
    if ($env:MF_RES_MIN_AVAIL_MB) { $resArgs += @('-MinAvailMB', $env:MF_RES_MIN_AVAIL_MB) }   # test hook (G8 in test-resource-guard.ps1); visible in the guard log
    $resOut = & pwsh @resArgs
    if ($LASTEXITCODE -ne 0) { Write-Output "[Q-21] BLOCKED 0s resource precheck - $($resOut -join ' ')"; Write-Output 'SUMMARY: PASS=0 FAIL=0 BLOCKED=1 NOT RUN=0 N/A=0 (no check was started)'; exit 2 }
    Write-Output "[Q-21] PASS 0s resource precheck - $($resOut -join ' ')"
}
if (-not $env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '4' }   # process-scoped limit on compile parallelism (no global Cargo configuration change)

$ExpectedLogoSha256 = 'DCB6871FD047B600180B9C8E6C1EB1653DE5053C96BB46BD1A74BBBC99B3DBD9'
$LogoRel = 'assets/branding/Logo MomentForge.png'
$ExpectedIconSha256 = '6C3D3FBF2EEB7FD6337CBFD931293F911D2E83C8072E6D86AD280939D530D19B'   # Task 019: the official application icon symbol (read only)
$IconRel = 'assets/branding/ikona momentforge.png'
$results = [System.Collections.Generic.List[object]]::new()
# Task 014: repository content hash at the START of the run (evidence is valid only if the tree is unchanged at the end).
# Task 024 (L-168): obtained and VALIDATED by scripts/mf-evidence.ps1 (exit code, exactly one 64-hex SHA-256); -Root is never passed for this repository
# (the checker refuses test-only overrides, and its REFUSED sentence used to be stored as the "hash" in commits 16-20). A failure is recorded, not stored.
. (Join-Path $PSScriptRoot 'mf-evidence.ps1')
$mfChecker = Join-Path $PSScriptRoot 'check-publication.ps1'
$mfIsGit = Test-Path -LiteralPath (Join-Path $Root '.git')
$mfHashStart = ''; $mfHashProblem = ''
# the code generation the run STARTS from (L-180 e): read at the start, compared with HEAD at the end (a commit made during a long run would otherwise be recorded as the base)
$mfHeadStart = if ($mfIsGit) { "$(& git -C $Root rev-parse HEAD 2>$null | Select-Object -First 1)" } else { '' }
if ($mfIsGit) { try { $mfHashStart = Get-MfContentHashViaChecker -Root $Root -CheckerPath $mfChecker } catch { $mfHashProblem = "at start: $($_.Exception.Message)" } }

function Add-Check {
    param([string]$Id, [string]$Name, [bool]$InMode, [bool]$Required, [scriptblock]$Body, [string]$Cmd = '')
    if ($Only.Count -gt 0 -and $Only -notcontains $Id) {
        $results.Add([pscustomobject]@{ Id = $Id; Name = $Name; Status = 'N/A'; Detail = 'not selected (-Only)'; Seconds = 0; Required = $false; Cmd = $Cmd }); return
    }
    if (-not $InMode) {
        $results.Add([pscustomobject]@{ Id = $Id; Name = $Name; Status = 'N/A'; Detail = "not part of mode '$Mode'"; Seconds = 0; Required = $false; Cmd = $Cmd }); return
    }
    $req = $Required -or ($Strict.IsPresent)
    if ($Skip -contains $Id) {
        $results.Add([pscustomobject]@{ Id = $Id; Name = $Name; Status = 'NOT RUN'; Detail = 'skipped explicitly (-Skip)'; Seconds = 0; Required = $Required; Cmd = $Cmd }); return
    }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    try { $r = & $Body } catch { $r = @{ Status = 'FAIL'; Detail = "exception: $($_.Exception.Message)" } }
    $sw.Stop()
    $results.Add([pscustomobject]@{ Id = $Id; Name = $Name; Status = $r.Status; Detail = $r.Detail; Seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1); Required = $(if ($r.Status -in 'BLOCKED', 'NOT RUN') { $Required -or $Strict.IsPresent } else { $true }); Cmd = $Cmd })
}

$cargoOk = [bool](Get-Command cargo -ErrorAction SilentlyContinue)
function Invoke-Cargo([string[]]$CargoArgs) {
    if (-not $cargoOk) { return @{ Code = -1; Out = 'cargo not found' } }
    $out = & cargo @CargoArgs 2>&1 | Out-String
    return @{ Code = $LASTEXITCODE; Out = $out }
}
# Task 038 (L-204): evidence of a FAILED test run. The old detail kept only the last lines of the output, so which tests failed and why was lost (the L-204
# failure of Task 026 is unexplained for that reason). The FULL output of a failed run goes to a log (perf-results/ is git-ignored; MF_GATE_EVIDENCE_DIR overrides)
# and the detail names the failing tests and the first panic lines. Informational only: it never changes a status or an exit code.
function Get-FailureDigest([string]$Name, [hashtable]$Result) {
    try {
        $failed = @([regex]::Matches($Result.Out, '(?m)^test (\S+) \.\.\. FAILED') | ForEach-Object { $_.Groups[1].Value } | Select-Object -Unique)
        $panics = @([regex]::Matches($Result.Out, "(?m)^thread '[^']*' .*panicked at .*(?:\r?\n.*)?") | Select-Object -First 3 | ForEach-Object { ($_.Value.Trim() -replace '\s*\r?\n\s*', ' // ') })
        $dir = if ($env:MF_GATE_EVIDENCE_DIR) { $env:MF_GATE_EVIDENCE_DIR } else { Join-Path (Get-Location) 'perf-results/gate-evidence' }
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        $log = Join-Path $dir ("$Name-$(Get-Date -Format 'yyyyMMdd-HHmmss')-exit$($Result.Code).log")
        Set-Content -LiteralPath $log -Value $Result.Out -Encoding utf8
        $parts = @()
        if ($failed.Count) { $parts += "failing tests ($($failed.Count)): $(($failed | Select-Object -First 12) -join ', ')$(if ($failed.Count -gt 12) { ', ...' })" }
        if ($panics.Count) { $parts += "panics: $($panics -join ' || ')" }
        $parts += "full output: $(Split-Path -Leaf $log)"
        return ($parts -join ' ; ')
    } catch { return "(failure digest unavailable: $($_.Exception.Message))" }
}
# Task 038: the verdict lines of timing-gate.ps1 ("TIMING <profile> <verdict> ..."). The informational "TIMING-DETAIL ..." stall lines are NOT verdict lines: counting
# them made a passing run with a reported stall look like a duplicated profile (review finding of Task 038).
function Get-MfTimingReportLines([string]$Out) { @($Out -split "`r?`n" | Where-Object { $_ -match '^TIMING\s' }) }
function Tail([string]$s, [int]$n = 6) { (($s -split "`r?`n" | Where-Object { $_.Trim() }) | Select-Object -Last $n) -join ' | ' }
function Blocked-NoCargo { @{ Status = 'BLOCKED'; Detail = 'cargo not found (Rust toolchain missing; install requires the owner consent, docs/ENVIRONMENT.md)' } }

$quick = $true
$full = $Mode -eq 'full'
$measure = $Mode -eq 'measure'
$codeModes = $Mode -in 'quick', 'full'

# ---- Q-00 toolchain pinned and matching ---------------------------------------------------------------------------
Add-Check 'Q-00' 'toolchain present and matches rust-toolchain.toml' $true $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    $pin = [regex]::Match((Get-Content -LiteralPath 'rust-toolchain.toml' -Raw), '(?m)^\s*channel\s*=\s*"([^"]+)"').Groups[1].Value
    if ($pin -notmatch '^\d+\.\d+\.\d+$') { return @{ Status = 'FAIL'; Detail = "rust-toolchain.toml channel '$pin' is not an exact version" } }
    $v = (& rustc -V 2>&1 | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { return @{ Status = 'BLOCKED'; Detail = "rustc failed: $v" } }
    if ($v -notmatch "rustc $([regex]::Escape($pin)) ") { return @{ Status = 'FAIL'; Detail = "active compiler '$v' differs from pinned $pin" } }
    @{ Status = 'PASS'; Detail = $v }
} 'rustc -V'

# ---- Q-01 docs gate (current) -------------------------------------------------------------------------------------
Add-Check 'Q-01' 'documentation gate (current rules)' $codeModes $true {
    $o = & pwsh -NoProfile -File (Join-Path $Root 'scripts/check-docs.ps1') -Root $Root -Mode Current -CommitDelta $CommitDelta 2>&1 | Out-String
    $c = $LASTEXITCODE
    $line = ($o -split "`r?`n" | Where-Object { $_ -match 'OVERALL|FAIL|NOT RUN|BLOCKED' } | Select-Object -First 3) -join ' | '
    switch ($c) { 0 { @{ Status = 'PASS'; Detail = 'check-docs.ps1 -Mode Current exit 0' } } 1 { @{ Status = 'FAIL'; Detail = $line } } default { @{ Status = 'BLOCKED'; Detail = "exit $c : $line" } } }
} 'scripts/check-docs.ps1 -Mode Current'

# ---- Q-02 docs gate (historical baseline) -------------------------------------------------------------------------
Add-Check 'Q-02' 'documentation gate (Phase 00 baseline, historical)' $full $true {
    $o = & pwsh -NoProfile -File (Join-Path $Root 'scripts/check-docs.ps1') -Root $Root -Mode Historical 2>&1 | Out-String
    $c = $LASTEXITCODE
    $line = ($o -split "`r?`n" | Where-Object { $_ -match 'OVERALL|FAIL|NOT RUN|BLOCKED' } | Select-Object -First 3) -join ' | '
    switch ($c) { 0 { @{ Status = 'PASS'; Detail = 'check-docs.ps1 -Mode Historical exit 0' } } 1 { @{ Status = 'FAIL'; Detail = $line } } default { @{ Status = 'BLOCKED'; Detail = "exit $c : $line" } } }
} 'scripts/check-docs.ps1 -Mode Historical'

# ---- Q-03 logo ----------------------------------------------------------------------------------------------------
Add-Check 'Q-03' 'official logo and application icon integrity (SHA-256)' $true $true {
    $p = Join-Path $Root $LogoRel
    if (-not (Test-Path -LiteralPath $p)) { return @{ Status = 'FAIL'; Detail = 'logo missing' } }
    $h = (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash
    if ($h -ne $ExpectedLogoSha256) { return @{ Status = 'FAIL'; Detail = "logo hash $h differs from the recorded one" } }
    $ip = Join-Path $Root $IconRel
    if (-not (Test-Path -LiteralPath $ip)) { return @{ Status = 'FAIL'; Detail = 'application icon missing' } }
    $ih = (Get-FileHash -LiteralPath $ip -Algorithm SHA256).Hash
    if ($ih -ne $ExpectedIconSha256) { return @{ Status = 'FAIL'; Detail = "icon hash $ih differs from the recorded one" } }
    @{ Status = 'PASS'; Detail = "logo $($h.Substring(0, 12))... icon $($ih.Substring(0, 12))..." }
} 'Get-FileHash'

# ---- Q-04 cargo configuration -------------------------------------------------------------------------------------
Add-Check 'Q-04' 'Cargo configuration: lockfile present, up to date and not ignored; workspace metadata valid' $codeModes $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    if (-not (Test-Path -LiteralPath 'Cargo.lock')) { return @{ Status = 'FAIL'; Detail = 'Cargo.lock missing' } }
    & git check-ignore -q -- Cargo.lock 2>$null
    if ($LASTEXITCODE -eq 0) { return @{ Status = 'FAIL'; Detail = 'Cargo.lock is ignored by git' } }
    $r = Invoke-Cargo @('metadata', '--locked', '--format-version', '1', '--no-deps')
    if ($r.Code -ne 0) { return @{ Status = 'FAIL'; Detail = (Tail $r.Out) } }
    @{ Status = 'PASS'; Detail = 'cargo metadata --locked OK; Cargo.lock present and tracked-eligible' }
} 'cargo metadata --locked --no-deps'

# ---- Q-05 fmt -----------------------------------------------------------------------------------------------------
Add-Check 'Q-05' 'rustfmt' $codeModes $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    $r = Invoke-Cargo @('fmt', '--all', '--', '--check')
    if ($r.Code -eq 0) { @{ Status = 'PASS'; Detail = 'no formatting differences' } } else { @{ Status = 'FAIL'; Detail = (Tail $r.Out 4) } }
} 'cargo fmt --all -- --check'

# ---- Q-06 clippy --------------------------------------------------------------------------------------------------
Add-Check 'Q-06' 'clippy (-D warnings)' $codeModes $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    $r = Invoke-Cargo @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
    if ($r.Code -eq 0) { @{ Status = 'PASS'; Detail = 'no warnings' } } else { @{ Status = 'FAIL'; Detail = (Tail $r.Out 6) } }
} 'cargo clippy --workspace --all-targets --locked -- -D warnings'

# ---- Q-07 tests (debug) -------------------------------------------------------------------------------------------
Add-Check 'Q-07' 'tests (workspace, debug: unit + integration + harness end-to-end)' $codeModes $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    $r = Invoke-Cargo @('test', '--workspace', '--locked')
    $passed = ([regex]::Matches($r.Out, 'test result: ok\. (\d+) passed') | ForEach-Object { [int]$_.Groups[1].Value } | Measure-Object -Sum).Sum
    if ($r.Code -ne 0) { return @{ Status = 'FAIL'; Detail = "$(Get-FailureDigest 'Q-07' $r) ; tail: $(Tail $r.Out 6)" } }
    if ($r.Code -eq 0 -and $passed -gt 0) { @{ Status = 'PASS'; Detail = "$passed tests passed" } } elseif ($r.Code -eq 0) { @{ Status = 'FAIL'; Detail = 'cargo test succeeded but ran 0 tests (a gate with no tests is not a pass)' } } else { @{ Status = 'FAIL'; Detail = (Tail $r.Out 8) } }
} 'cargo test --workspace --locked'

# ---- Q-08 build debug ---------------------------------------------------------------------------------------------
Add-Check 'Q-08' 'build (debug)' $codeModes $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    $r = Invoke-Cargo @('build', '--workspace', '--locked')
    if ($r.Code -eq 0) { @{ Status = 'PASS'; Detail = 'built' } } else { @{ Status = 'FAIL'; Detail = (Tail $r.Out 6) } }
} 'cargo build --workspace --locked'

# ---- Q-09 build release / Q-10 tests release ----------------------------------------------------------------------
Add-Check 'Q-09' 'build (release)' $full $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    $r = Invoke-Cargo @('build', '--workspace', '--release', '--locked')
    if ($r.Code -eq 0) { @{ Status = 'PASS'; Detail = 'built' } } else { @{ Status = 'FAIL'; Detail = (Tail $r.Out 6) } }
} 'cargo build --workspace --release --locked'
Add-Check 'Q-10' 'tests (workspace, release)' $full $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    $r = Invoke-Cargo @('test', '--workspace', '--release', '--locked')
    $passed = ([regex]::Matches($r.Out, 'test result: ok\. (\d+) passed') | ForEach-Object { [int]$_.Groups[1].Value } | Measure-Object -Sum).Sum
    if ($r.Code -ne 0) { return @{ Status = 'FAIL'; Detail = "$(Get-FailureDigest 'Q-10' $r) ; tail: $(Tail $r.Out 6)" } }
    if ($r.Code -eq 0 -and $passed -gt 0) { @{ Status = 'PASS'; Detail = "$passed tests passed" } } else { @{ Status = 'FAIL'; Detail = (Tail $r.Out 8) } }
} 'cargo test --workspace --release --locked'

# ---- Q-11 unsafe / FFI inventory ----------------------------------------------------------------------------------
Add-Check 'Q-11' 'unsafe/FFI inventory: SAFETY comments, documented files, forbid/deny(unsafe_code) elsewhere' $codeModes $true {
    $inventory = Get-Content -LiteralPath 'docs/UNSAFE_INVENTORY.md' -Raw
    # Exclusions are evaluated on the path RELATIVE to the repository root (a copy of the repo may itself live under target/).
    $files = @(foreach ($top in 'poc', 'crates') {
        if (Test-Path -LiteralPath $top) { Get-ChildItem -LiteralPath $top -Recurse -Filter '*.rs' -File | Where-Object { [System.IO.Path]::GetRelativePath($Root, $_.FullName).Replace('\', '/') -notmatch '(^|/)target/' } }
    })
    if ($files.Count -eq 0 -and (Test-Path -LiteralPath 'Cargo.toml')) { return @{ Status = 'FAIL'; Detail = 'scanned 0 source files although a Cargo workspace exists (a scan that inspects nothing is not a pass)' } }
    $problems = @(); $unsafeFiles = 0; $blocks = 0
    foreach ($f in $files) {
        $rel = [System.IO.Path]::GetRelativePath($Root, $f.FullName).Replace('\', '/')
        $lines = Get-Content -LiteralPath $f.FullName
        $hits = @()
        for ($i = 0; $i -lt $lines.Count; $i++) {
            $t = $lines[$i].TrimStart()
            if ($t.StartsWith('//')) { continue }
            if ($t -match '^(pub(\([a-z]+\))?\s+)?type\s') { continue } # a type alias mentions unsafe fn pointers but performs no unsafe operation
            if ($lines[$i] -match '\bunsafe\b' -or $lines[$i] -match 'extern\s+"' -or $lines[$i] -match '#\[link') { $hits += $i }
        }
        if ($hits.Count -gt 0) {
            $unsafeFiles++
            if (-not $inventory.Contains($rel)) { $problems += "$rel uses unsafe/FFI but is not listed in docs/UNSAFE_INVENTORY.md" }
            foreach ($i in $hits) {
                $blocks++
                $from = [math]::Max(0, $i - 8)
                $ctx = ($lines[$from..$i] -join "`n")
                if ($lines[$i] -notmatch '\bunsafe\b') { continue } # extern/#[link lines are covered by the inventory listing only
                if ($ctx -notmatch 'SAFETY:' -and $ctx -notmatch '# Safety') { $problems += "${rel}:$($i + 1) unsafe without a SAFETY: comment" }
            }
        }
        $isRoot = $rel -match '/src/(lib|main)\.rs$' -or $rel -match '/src/bin/[^/]+\.rs$'
        if ($isRoot -and $hits.Count -eq 0) {
            $head = ($lines | Select-Object -First 40) -join "`n"
            if ($head -notmatch 'forbid\(unsafe_code\)' -and $head -notmatch 'deny\(unsafe_code\)') { $problems += "$rel has no unsafe but lacks #![forbid(unsafe_code)] / #![deny(unsafe_code)]" }
        }
    }
    if ($problems.Count -eq 0) { @{ Status = 'PASS'; Detail = "scanned $($files.Count) files; $unsafeFiles with unsafe/FFI ($blocks sites), all documented" } } else { @{ Status = 'FAIL'; Detail = ($problems | Select-Object -First 5) -join ' | ' } }
} 'scan poc/**/*.rs + crates/**/*.rs + docs/UNSAFE_INVENTORY.md'

# ---- Q-12 dependency register -------------------------------------------------------------------------------------
Add-Check 'Q-12' 'every locked external dependency has a justified entry (version, licence) in docs/DEPENDENCIES.md' $codeModes $true {
    if (-not (Test-Path -LiteralPath 'Cargo.lock')) { return @{ Status = 'FAIL'; Detail = 'Cargo.lock missing' } }
    $lock = Get-Content -LiteralPath 'Cargo.lock' -Raw
    $pkgs = @([regex]::Matches($lock, '(?ms)^\[\[package\]\]\s*name = "([^"]+)"\s*version = "([^"]+)"(\s*source = "[^"]+")?') | Where-Object { $_.Groups[3].Success } | ForEach-Object { @{ Name = $_.Groups[1].Value; Version = $_.Groups[2].Value } })
    $doc = Get-Content -LiteralPath 'docs/DEPENDENCIES.md'
    $missing = @()
    foreach ($p in $pkgs) {
        $row = $doc | Where-Object { $_ -match "^\|\s*``?$([regex]::Escape($p.Name))``?\s*\|" -and $_ -match [regex]::Escape($p.Version) } | Select-Object -First 1
        if (-not $row) { $missing += "$($p.Name) $($p.Version)" } elseif ($row -notmatch 'MIT|Apache|BSD|ISC|Zlib|Unicode|MPL') { $missing += "$($p.Name) $($p.Version) (no licence stated)" }
    }
    if ($missing.Count -eq 0) { @{ Status = 'PASS'; Detail = "$($pkgs.Count) external packages, all registered with version and licence" } } else { @{ Status = 'FAIL'; Detail = 'not registered: ' + ($missing -join ', ') } }
} 'Cargo.lock vs docs/DEPENDENCIES.md'

# ---- Q-13 / Q-14 supply chain tools (project-local, REQUIRED since P01-0R; owner consent for installation given) ----
function Resolve-Tool([string]$name) {
    $dir = if ([System.IO.Path]::IsPathRooted($ToolsDir)) { $ToolsDir } else { Join-Path $Root $ToolsDir }
    $p = Join-Path $dir "bin/$name.exe"
    if (Test-Path -LiteralPath $p) { $p } else { $null }
}
Add-Check 'Q-13' 'dependency vulnerabilities (cargo audit)' $full $true {
    $tool = Resolve-Tool 'cargo-audit'
    if (-not $tool) { return @{ Status = 'BLOCKED'; Detail = "cargo-audit not found in $ToolsDir/bin (run scripts/install-cargo-tools.ps1). NOT a pass." } }
    $db = Join-Path $Root 'tools/advisory-db'
    $o = & $tool audit --db $db 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0) { @{ Status = 'PASS'; Detail = (($o -split "`r?`n" | Where-Object { $_ -match 'Loaded|Scanning' }) -join ' | ') } } else { @{ Status = 'FAIL'; Detail = (Tail $o 6) } }
} 'cargo-audit audit --db tools/advisory-db'
Add-Check 'Q-14' 'licences/bans/sources/advisories (cargo deny, deny.toml)' $full $true {
    $tool = Resolve-Tool 'cargo-deny'
    if (-not $tool) { return @{ Status = 'BLOCKED'; Detail = "cargo-deny not found in $ToolsDir/bin (run scripts/install-cargo-tools.ps1). NOT a pass." } }
    if (-not (Test-Path -LiteralPath 'deny.toml')) { return @{ Status = 'BLOCKED'; Detail = 'deny.toml policy missing' } }
    $o = & $tool deny check 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0) { @{ Status = 'PASS'; Detail = (Tail $o 1) } } else { @{ Status = 'FAIL'; Detail = (Tail $o 6) } }
} 'cargo-deny deny check'
# ---- Q-16 long measurements (real results are mandatory) ----------------------------------------------------------
. (Join-Path $PSScriptRoot 'measure-lib.ps1')
$knownScenarios = @('H01', 'H02', 'H03', 'H04', 'H05', 'H10', 'H10S', 'GPU', 'GPUPROBE', 'TESTS')
Add-Check 'Q-16' 'long measurement scenarios (real results required; about 40 min for the default set)' $measure $true {
    $bad = @($Scenarios | Where-Object { $knownScenarios -notcontains $_ })
    if ($bad.Count -gt 0) { return @{ Status = 'FAIL'; Detail = "invalid scenario argument(s): $($bad -join ', ') (known: $($knownScenarios -join ', '))" } }
    if ($ManifestPath) {
        # Task 005: the files must still be the ones the manifest describes BEFORE 40 minutes are spent on them
        $mo = & pwsh -NoProfile -File (Join-Path $Root 'scripts/measure-manifest.ps1') -Action Verify -Path $ManifestPath 2>&1 | Out-String
        if ($LASTEXITCODE -ne 0) { return @{ Status = 'FAIL'; Detail = "measurement manifest does not match the current files BEFORE the measurement (exit $LASTEXITCODE): $(Tail $mo 4)" } }
    }
    $resultsName = 'results-measure-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.json'   # never overwrites earlier evidence
    $resultsPath = Join-Path $Root "perf-results/p010/$resultsName"
    $oargs = @('-NoProfile', '-File', (Join-Path $Root 'scripts/run-p010-measurements.ps1'), '-ResultsFile', $resultsName)
    if ($Scenarios.Count -gt 0) { $oargs += @('-Scenarios', ($Scenarios -join ',')) }
    $o = & pwsh @oargs 2>&1 | Out-String
    $c = $LASTEXITCODE
    if (-not (Test-Path -LiteralPath $resultsPath)) { return @{ Status = 'FAIL'; Detail = "no real result file was produced ($resultsName); orchestrator exit $c : $(Tail $o 3)" } }
    $r = Get-Content -LiteralPath $resultsPath -Raw | ConvertFrom-Json
    if (-not $r.results -or @($r.results).Count -eq 0) { return @{ Status = 'FAIL'; Detail = 'result file contains no executed scenario' } }
    # Binding to the build: the result must record the binaries it measured and they must be the ones on disk now.
    $binDir = Join-Path $Root 'target/release'
    $bindProblems = @(Get-BinaryBindingProblems $r.environment.binaries $binDir)
    if ($bindProblems.Count -gt 0) { return @{ Status = 'FAIL'; Detail = "result file is not bound to the current binaries: $($bindProblems -join '; ')" } }
    # Completeness: every explicitly requested scenario must have produced a result row.
    if ($Scenarios.Count -gt 0) {
        $unc = @(Get-UncoveredScenarios $Scenarios @($r.results | ForEach-Object { [string]$_.id }))
        if ($unc.Count -gt 0) { return @{ Status = 'FAIL'; Detail = "requested scenario(s) without a result: $($unc -join ', ')" } }
    }
    $statuses = (@($r.results) | Group-Object status | ForEach-Object { "$($_.Name)=$($_.Count)" }) -join ' '
    switch ($c) { 0 { @{ Status = 'PASS'; Detail = "$(@($r.results).Count) results ($statuses); active $($r.active_measurement_minutes) min" } } 1 { @{ Status = 'FAIL'; Detail = "results: $statuses" } } default { @{ Status = 'BLOCKED'; Detail = "results: $statuses (exit $c)" } } }
} 'scripts/run-p010-measurements.ps1'
# ---- Q-18 measurement manifest integrity (Task 005): results must be attributable to the files that were measured -----
Add-Check 'Q-18' 'measurement manifest: sources, configuration, scripts and ALL executed binaries unchanged after the measurement' $measure $true {
    if (-not $ManifestPath) { return @{ Status = 'BLOCKED'; Detail = 'no -ManifestPath: without a manifest a result cannot be attributed to the measured files (create one with scripts/measure-manifest.ps1 -Action Create). NOT a pass.' } }
    $mo = & pwsh -NoProfile -File (Join-Path $Root 'scripts/measure-manifest.ps1') -Action Verify -Path $ManifestPath 2>&1 | Out-String
    switch ($LASTEXITCODE) { 0 { @{ Status = 'PASS'; Detail = (Tail $mo 1) } } 1 { @{ Status = 'FAIL'; Detail = (Tail $mo 5) } } default { @{ Status = 'BLOCKED'; Detail = "manifest incomplete or unreadable: $(Tail $mo 3)" } } }
} 'scripts/measure-manifest.ps1 -Action Verify'
# ---- Q-19 static checks of PowerShell scripts ----------------------------------------------------------------------
# Task 007: case-colliding variables ($p/$P destroyed the D07-D09 matrix), undefined project functions/parameters and kill-by-name
# cleanup are rejected BEFORE an expensive measurement. Historical scripts that are frozen by earlier manifests may keep R4 (note only).
Add-Check 'Q-19' 'PowerShell scripts: no case-colliding variables, no undefined project functions/parameters, no kill-by-name (scripts/check-ps-scripts.ps1)' $codeModes $true {
    $historical = @('run-p010-measurements.ps1', 'run-p01a.ps1', 'run-p01ar.ps1', 'run-task005.ps1')
    $all = @(Get-ChildItem -LiteralPath 'scripts' -Filter '*.ps1' | Where-Object { $_.Name -ne 'check-ps-scripts.ps1' } | ForEach-Object { $_.FullName })
    $strictScripts = @($all | Where-Object { $historical -notcontains (Split-Path -Leaf $_) })
    $frozenScripts = @($all | Where-Object { $historical -contains (Split-Path -Leaf $_) })
    $o1 = & pwsh -NoProfile -File 'scripts/check-ps-scripts.ps1' -Path ($strictScripts -join ',') 2>&1 | Out-String; $c1 = $LASTEXITCODE
    $o2 = & pwsh -NoProfile -File 'scripts/check-ps-scripts.ps1' -Path ($frozenScripts -join ',') -AllowRules R4 2>&1 | Out-String; $c2 = $LASTEXITCODE
    if ($c1 -eq 0 -and $c2 -eq 0) { @{ Status = 'PASS'; Detail = "$($strictScripts.Count) scripts strict + $($frozenScripts.Count) historical (R4 as note): no findings" } }
    else { @{ Status = 'FAIL'; Detail = (($o1 + $o2) -split "`r?`n" | Where-Object { $_ -match 'FINDING|ERROR' } | Select-Object -First 4) -join ' | ' } }
} 'scripts/*.ps1'

# ---- Q-20 no remote CI/CD or automation in the tree (Task 009, owner requirement) -----------------------------------
Add-Check 'Q-20' 'no GitHub Actions workflows, update bots or external CI/CD configuration in the tree (scripts/check-no-workflows.ps1)' $true $true {
    $o = & pwsh -NoProfile -File 'scripts/check-no-workflows.ps1' 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0) { @{ Status = 'PASS'; Detail = (Tail $o 1) } } else { @{ Status = 'FAIL'; Detail = (Tail $o 2) } }
} 'scripts/check-no-workflows.ps1'

# ---- Q-22 controlled timing tests (Task 024, L-169) -------------------------------------------------------------------
# The timing tests of the library (p95 limits unchanged) are #[ignore]d in the parallel `cargo test` (Q-07/Q-10 run their correctness twins) and run HERE
# one at a time with the machine load measured: a miss on a quiet machine is FAIL, on a busy one BLOCKED (inconclusive), never auto-repeated.
Add-Check 'Q-22' 'controlled timing tests: sequential, machine load measured (scripts/timing-gate.ps1; debug, plus release in full)' $codeModes $true {
    if (-not $cargoOk) { return Blocked-NoCargo }
    $targs = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'timing-gate.ps1'), '-Root', $Root)
    if ($full) { $targs += '-Release' }
    $o = & pwsh @targs 2>&1 | Out-String; $c = $LASTEXITCODE
    $lines = @(Get-MfTimingReportLines $o)
    $d = ($lines -join ' | ')
    if (-not $d) { $d = Tail $o 3 }
    # completeness (review R-16): every expected profile reported exactly once, whatever the exit code says
    $seen = @($lines | ForEach-Object { ($_ -split '\s+')[1] })
    $want = @('debug') + $(if ($full) { @('release') } else { @() })
    $profProblems = @(foreach ($w in $want) { if (@($seen | Where-Object { $_ -ceq $w }).Count -ne 1) { $w } })
    if ($profProblems.Count -gt 0) { return @{ Status = 'FAIL'; Detail = "timing profile(s) not reported exactly once: $($profProblems -join ', '); $d" } }
    switch ($c) { 0 { @{ Status = 'PASS'; Detail = $d } } 2 { @{ Status = 'BLOCKED'; Detail = "inconclusive, the machine was busy: $d" } } default { @{ Status = 'FAIL'; Detail = $d } } }
} 'scripts/timing-gate.ps1'
# ---- Q-17 no leftover test processes ------------------------------------------------------------------------------
Add-Check 'Q-17' 'no leftover test processes (mf-target / mf-harness / mf-source / mf-capture / mf-worker(-dgpu) / mf-supervisor / mf-encode(-dgpu))' $true $true {
    $left = @(Get-Process -Name 'mf-target', 'mf-harness', 'mf-source', 'mf-capture', 'mf-worker', 'mf-worker-dgpu', 'mf-supervisor', 'mf-fake-worker', 'mf-encode', 'mf-encode-dgpu' -ErrorAction SilentlyContinue)
    if ($left.Count -eq 0) { @{ Status = 'PASS'; Detail = 'none running' } } else { @{ Status = 'FAIL'; Detail = "still running: $(($left | ForEach-Object { "$($_.ProcessName)#$($_.Id)" }) -join ', ')" } }
} 'Get-Process'

# ---- report -------------------------------------------------------------------------------------------------------
Write-Host "=== quality gate: mode=$Mode strict=$($Strict.IsPresent) ==="
foreach ($r in $results) {
    $tag = if ($r.Status -in 'BLOCKED', 'NOT RUN' -and -not $r.Required) { ' [advisory]' } else { '' }
    Write-Host ('[{0}] {1,-8} {2,5}s  {3}{4}  - {5}' -f $r.Id, $r.Status, $r.Seconds, $r.Name, $tag, $r.Detail)
}
$count = { param($s) @($results | Where-Object Status -eq $s).Count }
$fail = & $count 'FAIL'
$bad = @($results | Where-Object { $_.Status -in 'BLOCKED', 'NOT RUN' -and $_.Required }).Count
$adv = @($results | Where-Object { $_.Status -in 'BLOCKED', 'NOT RUN' -and -not $_.Required }).Count
Write-Host ("SUMMARY: PASS={0} FAIL={1} BLOCKED={2} NOT RUN={3} N/A={4} | required-not-satisfied={5} advisory-not-satisfied={6}" -f (& $count 'PASS'), $fail, (& $count 'BLOCKED'), (& $count 'NOT RUN'), (& $count 'N/A'), $bad, $adv)
if ($Json) { $results | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Json -Encoding utf8 }
# Task 014 (PUB-R01): evidence of THIS run bound to the content of the repository (read by scripts/check-publication.ps1)
$mfEvidenceCode = if ($fail -gt 0) { 1 } elseif (@($results | Where-Object { $_.Status -ne 'N/A' }).Count -eq 0) { 2 } elseif ($bad -gt 0) { 2 } else { 0 }
$mfIntegrityFail = $false
if ($mfIsGit) {
    $mfHashEnd = ''
    try { $mfHashEnd = Get-MfContentHashViaChecker -Root $Root -CheckerPath $mfChecker } catch { $mfHashProblem = (($mfHashProblem, "at end: $($_.Exception.Message)") | Where-Object { $_ }) -join '; ' }
    $mfHeadEnd = "$(& git -C $Root rev-parse HEAD 2>$null | Select-Object -First 1)"
    $mfIntegrity = if ($mfHashProblem) { "tree hash unavailable ($mfHashProblem)" } elseif ($mfHeadStart -cne $mfHeadEnd) { 'HEAD moved while the gate was running (a commit was made during the run)' } elseif ($mfHashStart -cne $mfHashEnd) { 'the tree CHANGED while the gate was running (start hash differs from end hash)' } else { 'ok' }
    if ($mfIntegrity -ne 'ok') {
        # evidence that cannot be bound to an unchanged tree is never a valid PASS: the record says exit_code 1 and this run exits 1
        $mfIntegrityFail = $true; $mfEvidenceCode = 1
        Write-Host "[EVIDENCE] FAIL  quality evidence is NOT valid: $mfIntegrity"
    }
    $mfEvidenceName = "last-quality-$Mode$(if ($Strict) { '-strict' }).json"
    $mfHead = $mfHeadStart
    $mfRecord = New-MfEvidenceRecord -Mode $Mode -Strict ([bool]$Strict.IsPresent) -ExitCode $mfEvidenceCode -Pass (& $count 'PASS') -Fail $fail -Blocked (& $count 'BLOCKED') -NotRun (& $count 'NOT RUN') -Na (& $count 'N/A') `
        -HashStart $mfHashStart -HashEnd $mfHashEnd -Only $Only -Skip $Skip -CommitDelta $CommitDelta -Integrity $mfIntegrity -Head $mfHead `
        -Checks @($results | ForEach-Object { [ordered]@{ id = $_.Id; status = $_.Status } })
    Save-MfEvidenceRecord -Record $mfRecord -Path (Join-Path (Join-Path $Root 'perf-results') $mfEvidenceName)
}
$executed = @($results | Where-Object { $_.Status -ne 'N/A' }).Count
if ($fail -gt 0 -or $mfIntegrityFail) { exit 1 }
if ($executed -eq 0) { Write-Host 'NO CHECK WAS EXECUTED (unknown ids in -Only?) - this is NOT a pass.'; exit 2 }
if ($bad -gt 0) { exit 2 }
exit 0
