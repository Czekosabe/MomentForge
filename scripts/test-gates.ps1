#requires -Version 7.0
<#
.SYNOPSIS
  Negative tests of the quality gates: proves that scripts/quality.ps1 and scripts/check-docs.ps1 really detect
  defects. Every scenario runs in a throw-away COPY of the repository under target/gatetest (never in the real tree),
  injects ONE defect, runs the relevant check(s) and compares the observed status/exit code with the expectation.
  A positive control (pristine copy must pass) runs first. The copy is deleted afterwards.
  Output: a table and perf-results/gate-negative-tests.json. Exit code 0 only if every expectation was met.
#>
[CmdletBinding()]
param([string]$Root = (Split-Path -Parent $PSScriptRoot), [string]$OutJson = 'perf-results/gate-negative-tests.json',
    # Task 021 (L-134 follow-up): the positive controls P0 and D1 run on the REAL tree, so they must use the same DOC-07 semantics as the guarded commit:
    # 1 = the tree of a commit that is about to be made (declared count = actual + 1), 0 = after the commit. Never edit the versioned PROJECT_STATE to make it pass.
    [ValidateRange(0, 1)][int]$CommitDelta = 0)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path -LiteralPath $Root).Path
Set-Location $Root
. (Join-Path $Root 'scripts/env.ps1') 3>$null

# RES-01 (Task 015): the negative-test run builds the whole workspace several times - heavy class. Not started on a machine
# that does not meet the registered criteria; the cases below call quality.ps1 (their own precheck is skipped when this run
# is itself guarded, MF_RESOURCE_GUARDED=1). No automatic retry.
if ($env:MF_RESOURCE_GUARDED -ne '1') {
    $resOut = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'resource-guard.ps1') -Action Check -Class Heavy -Name 'test-gates'
    if ($LASTEXITCODE -ne 0) { Write-Output "test-gates BLOCKED (RES-01): $($resOut -join ' ')"; exit 2 }
    $env:MF_RESOURCE_GUARDED = '1'   # this process now owns the precheck for all nested quality.ps1 calls
}
if (-not $env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '4' }
$work = Join-Path $Root 'target/gatetest'
$targetRoot = [IO.Path]::GetFullPath((Join-Path $Root 'target'))
if (-not [IO.Path]::GetFullPath($work).StartsWith($targetRoot + [IO.Path]::DirectorySeparatorChar)) { throw 'unsafe work dir' }   # every deletion below is confined to this task-owned scratch directory
function Assert-GateScratch([string]$p) { if (-not [IO.Path]::GetFullPath($p).StartsWith([IO.Path]::GetFullPath($work) + [IO.Path]::DirectorySeparatorChar)) { throw "refusing to delete outside the gate scratch directory: $p" } }
$env:CARGO_TARGET_DIR = Join-Path $work '_cargo-target'   # shared by all scratch copies so dependencies compile once
# A leftover shared target directory from an earlier (interrupted or partly deleted) run can hold artifacts built from an
# INJECTED defect; cargo would then judge the pristine copy "fresh" (robocopy keeps old modification times) and the positive
# control P0 would run a stale failing test binary. Start every run from an empty scratch target (path checked first).
if (Test-Path -LiteralPath $env:CARGO_TARGET_DIR) { Assert-GateScratch $env:CARGO_TARGET_DIR; Remove-Item -LiteralPath $env:CARGO_TARGET_DIR -Recurse -Force }
$rows = [System.Collections.Generic.List[object]]::new()

# L-241 (Task 031): per-case timing, estimate from the last COMPLETE run and the reserve against the known per-command limit (informational only:
# cases, their order, expectations, the result table and the exit code are unchanged). Each row gets 'seconds' = wall time since the previous row
# was recorded (so shared preparation between cases is attributed to the next case and the per-case times add up to the run time).
. (Join-Path $PSScriptRoot 'gate-timing.ps1')
$gateTimingHistory = Join-Path $Root 'perf-results/gate-timing-history.jsonl'
$gateLimitSeconds = 0.0
if ($env:MF_GUARD_TIMEOUT_S -and [double]::TryParse($env:MF_GUARD_TIMEOUT_S, [ref]$gateLimitSeconds)) { } else { $gateLimitSeconds = 0.0 }
# informational: a failure of the timing code can never stop the run or change its result
$gateEstimate = $null
try {
    $gateEstimate = Get-MfGateEstimate (Read-MfGateTimingHistory $gateTimingHistory)
    Format-MfGateBanner $gateEstimate (Get-MfGateReserve $gateEstimate $gateLimitSeconds) $gateLimitSeconds | ForEach-Object { Write-Host $_ }
} catch { Write-Host "GATE-TIMING: no estimate ($($_.Exception.Message)); informational only, the run is unchanged" }
$gateRunClock = [Diagnostics.Stopwatch]::StartNew()
$gateCaseClock = [Diagnostics.Stopwatch]::StartNew()
function Add-MfGateRow($row) {
    $row | Add-Member -NotePropertyName seconds -NotePropertyValue ([math]::Round($script:gateCaseClock.Elapsed.TotalSeconds, 1)) -Force
    $rows.Add($row)
    $script:gateCaseClock.Restart()
}

function New-Copy([string]$name) {
    $dst = Join-Path $work $name
    if (Test-Path -LiteralPath $dst) { Assert-GateScratch $dst; Remove-Item -LiteralPath $dst -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $dst | Out-Null
    robocopy $Root $dst /E /XD target target-poc perf-results tools /NFL /NDL /NJH /NJS /NP | Out-Null   # includes .git (a COPY)
    return $dst
}

# Task 024 (D11 by behaviour): every nested quality.ps1 / check-docs.ps1 call records the argument list it was really started with, per control id.
$script:MfInvocations = [System.Collections.Generic.List[object]]::new()
# L-357 (056B): the evidence of the positive control P0 (the full output of a failed test run, the timing samples and repetitions) used to be written inside the copy
# and deleted with it. The folders are outside the copy (perf-results/gate-evidence-p0/<run>/, git-ignored, local); only the bounded files the gates write there are kept
# (CSV/TSV of numbers and the log of a failed run); the exit codes, limits and the deletion of the copy are unchanged.
$script:MfRunStamp = Get-Date -Format 'yyyyMMdd-HHmmss'
function Get-MfP0EvidenceDirs([string]$RealRoot, [string]$Stamp) {
    $base = Join-Path $RealRoot "perf-results/gate-evidence-p0/$Stamp"
    @{ Evidence = (Join-Path $base 'failure-logs'); Samples = (Join-Path $base 'timing-samples') }
}
function Invoke-Quality([string]$copy, [string[]]$qargs, [string]$Tag = '') {
    $script:MfInvocations.Add([pscustomobject]@{ tag = $Tag; tool = 'quality'; args = @($qargs) })
    $saved = @{ E = $env:MF_GATE_EVIDENCE_DIR; S = $env:MF_GATE_SAMPLES_DIR }
    if ($Tag -eq 'P0') { $d = Get-MfP0EvidenceDirs $Root $script:MfRunStamp; New-Item -ItemType Directory -Force -Path $d.Evidence, $d.Samples | Out-Null; $env:MF_GATE_EVIDENCE_DIR = $d.Evidence; $env:MF_GATE_SAMPLES_DIR = $d.Samples }
    try { $out = & pwsh -NoProfile -File (Join-Path $copy 'scripts/quality.ps1') -Root $copy @qargs 2>&1 | Out-String; $code = $LASTEXITCODE }
    finally { $env:MF_GATE_EVIDENCE_DIR = $saved.E; $env:MF_GATE_SAMPLES_DIR = $saved.S }
    return @{ Code = $code; Out = $out }
}
# Task 038 (L-241): informational split of the positive control P0 (cold compile + quick gate) into the seconds of its inner checks, read from the quality report
# lines "[Q-07] PASS  312.4s  name". Never part of a verdict; "" when the report has no such lines.
function Get-MfInnerSeconds([string]$Out) {
    (([regex]::Matches($Out, '(?m)^\[(Q-\d+|DOC-\d+)\]\s+\S+(?: RUN)?\s+([\d.,]+)s') | ForEach-Object { $sec = $_.Groups[2].Value -replace ',', '.'; if ([double]::Parse($sec, [Globalization.CultureInfo]::InvariantCulture) -ge 1) { "$($_.Groups[1].Value)=$sec" } }) -join ';')
}
function Get-Status([string]$out, [string]$id) {
    $m = [regex]::Match($out, "\[$([regex]::Escape($id))\]\s+(\S+(?: RUN)?)\s")
    if ($m.Success) { $m.Groups[1].Value } else { '?' }
}

function Test-Case {
    param([string]$Id, [string]$Defect, [string]$CheckId, [string]$ExpectedStatus, [int]$ExpectedExit, [scriptblock]$Inject, [string[]]$QArgs, [hashtable]$EnvOverride = @{})
    $copy = New-Copy $Id
    try {
        try { & $Inject $copy } catch {
            Add-MfGateRow ([pscustomobject]@{ id = $Id; defect = $Defect; check = $CheckId; expected = "$ExpectedStatus / exit $ExpectedExit"; observed = "INJECTION FAILED: $($_.Exception.Message)"; result = 'FAIL' })
            Write-Host ('[{0}] FAIL injection failed: {1}' -f $Id, $_.Exception.Message); return
        }
        $saved = @{}
        foreach ($k in $EnvOverride.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, $EnvOverride[$k]) }
        try { $r = Invoke-Quality $copy $QArgs } finally { foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) } }
        $st = Get-Status $r.Out $CheckId
        $ok = ($st -eq $ExpectedStatus) -and ($r.Code -eq $ExpectedExit)
        Add-MfGateRow ([pscustomobject]@{ id = $Id; defect = $Defect; check = $CheckId; expected = "$ExpectedStatus / exit $ExpectedExit"; observed = "$st / exit $($r.Code)"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }) })
        Write-Host ('[{0}] {1,-4} {2} -> {3} (expected {4})' -f $Id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $Defect, "$st / exit $($r.Code)", "$ExpectedStatus / exit $ExpectedExit")
        if (-not $ok) { Write-Host ($r.Out -split "`r?`n" | Select-Object -Last 14 | Out-String) }
    } finally { if (Test-Path -LiteralPath $copy) { Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue } }
}

function Append([string]$copy, [string]$rel, [string]$text) { Add-Content -LiteralPath (Join-Path $copy $rel) -Value $text -Encoding utf8 }
function Replace-In([string]$copy, [string]$rel, [string]$old, [string]$new) {
    $p = Join-Path $copy $rel; $t = Get-Content -LiteralPath $p -Raw
    if (-not $t.Contains($old)) { throw "pattern not found in $rel : $old" }
    Set-Content -LiteralPath $p -Value $t.Replace($old, $new) -Encoding utf8 -NoNewline
}

$smoke = 'poc/toolchain-smoke/src/lib.rs'
New-Item -ItemType Directory -Force -Path $work | Out-Null

# ---------- positive control: the pristine tree must pass the quick gate ----------
$copy = New-Copy 'P0'
try {
    $r = Invoke-Quality $copy @('-Mode', 'quick', '-CommitDelta', "$CommitDelta") 'P0'
    $ok = $r.Code -eq 0
    $p0Inner = Get-MfInnerSeconds $r.Out
    Add-MfGateRow ([pscustomobject]@{ id = 'P0'; defect = 'none (positive control)'; check = 'all quick checks'; expected = 'exit 0'; observed = "exit $($r.Code)"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }); innerSeconds = $p0Inner })
    if ($p0Inner) { Write-Host "[P0] inner checks of at least 1 s (informational): $p0Inner" }
    Write-Host ('[P0] {0,-4} positive control (pristine copy, quick gate) -> exit {1}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $r.Code)
    if (-not $ok) { Write-Host ($r.Out -split "`r?`n" | Select-Object -Last 20 | Out-String) }
} finally { Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue }

# ---------- negative scenarios (one defect each) ----------
Test-Case 'N1' 'formatting error' 'Q-05' 'FAIL' 1 { param($c) Append $c $smoke "pub   fn   badly_formatted ( ) ->u8{ 1 }" } @('-Only', 'Q-05')
Test-Case 'N2' 'compile error' 'Q-08' 'FAIL' 1 { param($c) Append $c $smoke 'pub fn broken() -> u32 { let x: u32 = "text"; x }' } @('-Only', 'Q-08')
Test-Case 'N3' 'failing assertion in a unit test' 'Q-07' 'FAIL' 1 { param($c) Replace-In $c $smoke 'assert_eq!(pe_machine(&synthetic_pe(MACHINE_AMD64, 0x80)), Ok(0x8664));' 'assert_eq!(pe_machine(&synthetic_pe(MACHINE_AMD64, 0x80)), Ok(0x1234));' } @('-Only', 'Q-07')
Test-Case 'N4' 'clippy warning under the -D warnings policy' 'Q-06' 'FAIL' 1 { param($c) Append $c $smoke "pub fn needs_slice(v: &Vec<u8>) -> usize {`n    v.len()`n}" } @('-Only', 'Q-06')
Test-Case 'N5' 'unsafe block without a SAFETY comment' 'Q-11' 'FAIL' 1 { param($c) Append $c 'poc/measurement-harness/src/win.rs' "pub fn evil() -> u32 {`n    unsafe { windows_sys::Win32::Foundation::GetLastError() }`n}" } @('-Only', 'Q-11')
Test-Case 'N6' 'documentation error (broken anchor)' 'Q-01' 'FAIL' 1 { param($c) Append $c 'docs/HANDOFF.md' '[injected broken anchor](PROJECT_STATE.md#this-anchor-does-not-exist)' } @('-Only', 'Q-01')
# D-232/D-237: DOC-10 is really wired into the documentation gate - a changed verbatim archive row (whose links DOC-03 does not scan) fails Q-01
Test-Case 'N6A' 'documentation error (archived decision row changed; only DOC-10 sees it)' 'Q-01' 'FAIL' 1 { param($c) Replace-In $c 'docs/archive/decisions/D-001-099.md' '| D-029 |' '| D-029 | tampered' } @('-Only', 'Q-01')
Test-Case 'N7' 'official logo modified' 'Q-03' 'FAIL' 1 { param($c) [System.IO.File]::AppendAllText((Join-Path $c 'assets/branding/Logo MomentForge.png'), 'x') } @('-Only', 'Q-03')
Test-Case 'N7b' 'official application icon modified' 'Q-03' 'FAIL' 1 { param($c) [System.IO.File]::AppendAllText((Join-Path $c 'assets/branding/ikona momentforge.png'), 'x') } @('-Only', 'Q-03')
Test-Case 'N8' 'external dependency missing from the register' 'Q-12' 'FAIL' 1 { param($c) $p = Join-Path $c 'docs/DEPENDENCIES.md'; Set-Content -LiteralPath $p -Value ((Get-Content -LiteralPath $p) | Where-Object { $_ -notmatch '^\|\s*`?windows-link`?\s*\|' }) -Encoding utf8 } @('-Only', 'Q-12')
Test-Case 'N9' 'mandatory tool missing (no Rust toolchain for this user profile)' 'Q-06' 'BLOCKED' 2 { param($c) New-Item -ItemType Directory -Force -Path (Join-Path $work '_emptyhome-N9') | Out-Null } @('-Only', 'Q-06') @{ USERPROFILE = (Join-Path $work '_emptyhome-N9'); PATH = (($env:PATH -split ';' | Where-Object { $_ -notmatch '\.cargo' -and $_ -notmatch 'rustup' }) -join ';') }
Test-Case 'N10' 'mandatory check explicitly not executed (-Skip)' 'Q-07' 'NOT RUN' 2 { param($c) } @('-Only', 'Q-07', '-Skip', 'Q-07')
# Task 003: Q-13/Q-14 are REQUIRED in full mode (they were advisory in P01-0, expectation was exit 0). A missing auditor is BLOCKED and the gate exits 2.
Test-Case 'N11' 'supply-chain tool not installed must NOT count as a pass (required since Task 003)' 'Q-13' 'BLOCKED' 2 { param($c) } @('-Mode', 'full', '-Only', 'Q-13')
Test-Case 'N12' 'strict mode turns the missing optional tool into a failing gate' 'Q-13' 'BLOCKED' 2 { param($c) } @('-Mode', 'full', '-Only', 'Q-13', '-Strict')

$copy = New-Copy 'N13'
$leftover = $null
try {
    Copy-Item -LiteralPath $env:ComSpec -Destination (Join-Path $copy 'mf-target.exe') -ErrorAction SilentlyContinue
    $leftover = Start-Process -FilePath (Join-Path $copy 'mf-target.exe') -ArgumentList '/c', 'ping -n 40 127.0.0.1 >nul' -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 800
    $r = Invoke-Quality $copy @('-Only', 'Q-17')
    $st = Get-Status $r.Out 'Q-17'
    $ok = ($st -eq 'FAIL') -and ($r.Code -eq 1)
    Add-MfGateRow ([pscustomobject]@{ id = 'N13'; defect = 'leftover test process'; check = 'Q-17'; expected = 'FAIL / exit 1'; observed = "$st / exit $($r.Code)"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }) })
    Write-Host ('[N13] {0,-4} leftover test process -> {1} / exit {2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $st, $r.Code)
} finally {
    if ($leftover -and -not $leftover.HasExited) { Stop-Process -Id $leftover.Id -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue
}

# ---------- Task 003 (P01-0R) regression cases ----------
# N14: missing auditor / policy tool pointed to by -ToolsDir must be BLOCKED (and fail under -Strict), never PASS.
Test-Case 'N14' 'cargo-audit not found in the given -ToolsDir under -Strict' 'Q-13' 'BLOCKED' 2 { param($c) } @('-Mode', 'full', '-Only', 'Q-13', '-Strict', '-ToolsDir', 'tools/does-not-exist')
Test-Case 'N15' 'cargo-deny not found in the given -ToolsDir under -Strict' 'Q-14' 'BLOCKED' 2 { param($c) } @('-Mode', 'full', '-Only', 'Q-14', '-Strict', '-ToolsDir', 'tools/does-not-exist')
# N16: the P01-A dependency family must be registered as well (undocumented dependency).
Test-Case 'N16' 'undocumented dependency (windows 0.62.2 removed from the register)' 'Q-12' 'FAIL' 1 { param($c) $p = Join-Path $c 'docs/DEPENDENCIES.md'; Set-Content -LiteralPath $p -Value ((Get-Content -LiteralPath $p) | Where-Object { $_ -notmatch '^\|\s*`?windows`?\s*\|' }) -Encoding utf8 } @('-Mode', 'full', '-Only', 'Q-12')
# N17: invalid measure argument.
Test-Case 'N17' 'invalid measure scenario argument' 'Q-16' 'FAIL' 1 { param($c) } @('-Mode', 'measure', '-Only', 'Q-16', '-Scenarios', 'NOT-A-SCENARIO')
# N18: nothing executed (unknown check id) must not be a pass: exit 2.
$copy = New-Copy 'N18'
try { $r = Invoke-Quality $copy @('-Only', 'Q-99'); $ok = ($r.Code -eq 2) -and ($r.Out -match 'NO CHECK WAS EXECUTED'); Add-MfGateRow ([pscustomobject]@{ id = 'N18'; defect = 'zero checks executed'; check = 'summary'; expected = 'exit 2 + warning'; observed = "exit $($r.Code)"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }) }); Write-Host ('[N18] {0,-4} zero checks executed -> exit {1}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $r.Code) } finally { Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue }
# N19/N20: orchestrator that exits 0 without producing a real result, or with an empty result, is a FAIL.
Test-Case 'N19' 'orchestrator exits 0 but writes no result file' 'Q-16' 'FAIL' 1 { param($c) Set-Content -LiteralPath (Join-Path $c 'scripts/run-p010-measurements.ps1') -Value 'param([string]$ResultsFile, [string]$Scenarios) exit 0' -Encoding utf8 } @('-Mode', 'measure', '-Only', 'Q-16')
Test-Case 'N20' 'orchestrator exits 0 with a result file that has zero executed scenarios' 'Q-16' 'FAIL' 1 { param($c) Set-Content -LiteralPath (Join-Path $c 'scripts/run-p010-measurements.ps1') -Value 'param([string]$ResultsFile, [string]$Scenarios) New-Item -ItemType Directory -Force -Path (Join-Path $PSScriptRoot ''../perf-results/p010'') | Out-Null; ''{"results":[]}'' | Set-Content (Join-Path $PSScriptRoot "../perf-results/p010/$ResultsFile"); exit 0' -Encoding utf8 } @('-Mode', 'measure', '-Only', 'Q-16')

# Harness-level negative cases (run on the real release binary; no files are written outside a scratch dir).
$harness = Join-Path $Root 'target/release/mf-harness.exe'
function Test-Cmd([string]$id, [string]$desc, [scriptblock]$body, [scriptblock]$check) {
    try { $o = & $body 2>&1 | Out-String; $c = $LASTEXITCODE; $ok = & $check $c $o } catch { $o = "EXCEPTION $($_.Exception.Message)"; $c = -1; $ok = $false }
    Add-MfGateRow ([pscustomobject]@{ id = $id; defect = $desc; check = 'mf-harness'; expected = 'see case'; observed = "exit $c"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }) })
    Write-Host ('[{0}] {1,-4} {2} -> exit {3}' -f $id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $desc, $c)
    if (-not $ok) { Write-Host ($o -split "`r?`n" | Select-Object -Last 8 | Out-String) }
}
if (Test-Path -LiteralPath $harness) {
    Test-Cmd 'N21' 'bad limits config: sampling interval below the minimum is rejected (exit 2)' { & $harness run --interval-ms 1 --duration-s 5 -- cmd /c exit 0 } { param($c, $o) $c -eq 2 -and $o -match 'invalid configuration' }
    Test-Cmd 'N22' 'bad limits config: thread cadence faster than sampling is rejected (exit 2)' { & $harness run --interval-ms 1000 --threads-interval-ms 100 --duration-s 5 -- cmd /c exit 0 } { param($c, $o) $c -eq 2 -and $o -match 'invalid configuration' }
    Test-Cmd 'N23' 'bad limits config: duration above the cap without --allow-long is rejected (exit 2)' { & $harness run --duration-s 5000 -- cmd /c exit 0 } { param($c, $o) $c -eq 2 -and $o -match 'invalid configuration' }
    # Corrupted measurement data: a truncated last row must make the analysis INCOMPLETE and withhold any verdict.
    $srcCsv = Get-ChildItem (Join-Path $Root 'perf-results/p010') -Recurse -Filter samples.csv -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 20000 } | Select-Object -First 1
    if ($srcCsv) {
        $tmp = Join-Path $work '_corrupt'; New-Item -ItemType Directory -Force -Path $tmp | Out-Null
        $lines = Get-Content -LiteralPath $srcCsv.FullName; $bad = Join-Path $tmp 'truncated.csv'
        (@($lines[0..($lines.Count - 2)]) + $lines[-1].Substring(0, 40)) | Set-Content -LiteralPath $bad -Encoding utf8
        Test-Cmd 'N24' 'corrupted data: truncated last row -> INCOMPLETE and INSUFFICIENT_DATA (never STABLE)' { & $harness analyze --in $bad --warmup-s 10 } { param($c, $o) ($o -match '"status": "INCOMPLETE"') -and ($o -match 'INSUFFICIENT_DATA') -and ($o -notmatch '"verdict": "STABLE"') }
        $hdrOnly = Join-Path $tmp 'header-only.csv'; Set-Content -LiteralPath $hdrOnly -Value $lines[0] -Encoding utf8
        Test-Cmd 'N25' 'bad data format: header only -> no verdict, no crash' { & $harness analyze --in $hdrOnly --warmup-s 10 } { param($c, $o) ($o -notmatch '"verdict": "STABLE"') -and ($o -notmatch 'panicked') }
        Set-Content -LiteralPath (Join-Path $tmp 'garbage.csv') -Value "not,a,csv`n1,2,3" -Encoding utf8
        Test-Cmd 'N26' 'bad data format: foreign file -> clean error, no crash' { & $harness analyze --in (Join-Path $tmp 'garbage.csv') } { param($c, $o) ($c -ne 0 -or $o -match 'INCOMPLETE|INSUFFICIENT') -and ($o -notmatch 'panicked') }
    } else { Add-MfGateRow ([pscustomobject]@{ id = 'N24'; defect = 'corrupted data cases'; check = 'mf-harness'; expected = 'run'; observed = 'NOT RUN: no sample file in perf-results'; result = 'NOT RUN' }); Write-Host '[N24] NOT RUN no sample file available' }
} else { Add-MfGateRow ([pscustomobject]@{ id = 'N21'; defect = 'harness-level cases'; check = 'mf-harness'; expected = 'run'; observed = 'NOT RUN: release binary missing'; result = 'NOT RUN' }); Write-Host '[N21] NOT RUN release binary missing' }

# ---------- documentation gate behaviour AFTER Rust code exists (task 4.4) ----------
$cd = Join-Path $Root 'scripts/check-docs.ps1'
function Test-Docs([string]$id, [string]$desc, [string]$root, [string[]]$dargs, [int]$expectExit, [string]$expectLine) {
    $script:MfInvocations.Add([pscustomobject]@{ tag = $id; tool = 'check-docs'; args = @($dargs) })
    $out = & pwsh -NoProfile -File $cd -Root $root @dargs 2>&1 | Out-String
    $code = $LASTEXITCODE
    $ok = ($code -eq $expectExit) -and ($out -match [regex]::Escape($expectLine))
    Add-MfGateRow ([pscustomobject]@{ id = $id; defect = $desc; check = 'check-docs'; expected = "exit $expectExit & '$expectLine'"; observed = "exit $code"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }) })
    Write-Host ('[{0}] {1,-4} {2} -> exit {3} (expected {4})' -f $id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $desc, $code, $expectExit)
    if (-not $ok) { Write-Host ($out -split "`r?`n" | Select-Object -Last 14 | Out-String) }
}
$hasBaseline = Test-Path -LiteralPath (Join-Path $Root 'docs/BASELINES.md')
Test-Docs 'D1' 'Current mode with Rust code present passes (code under poc/ and crates/ is allowed)' $Root @('-Mode', 'Current', '-CommitDelta', "$CommitDelta") 0 'DOC-06'
if ($hasBaseline) { Test-Docs 'D2' 'Historical mode still passes although code exists now (checks the baseline commit, not the tree)' $Root @('-Mode', 'Historical') 0 'G0-06   PASS' }
$copy = New-Copy 'D3'
try { New-Item -ItemType Directory -Force -Path (Join-Path $copy 'src') | Out-Null; Set-Content -LiteralPath (Join-Path $copy 'src/main.rs') -Value 'fn main() {}'; Test-Docs 'D3' 'Current mode rejects Rust code outside poc/' $copy @('-Mode', 'Current') 1 'DOC-06  FAIL' } finally { Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue }
if ($hasBaseline) {
    $copy = New-Copy 'D4'
    try { Set-Content -LiteralPath (Join-Path $copy 'docs/BASELINES.md') -Value "Phase 00 baseline commit: 0000000000000000000000000000000000000000`n" -Encoding utf8; Test-Docs 'D4' 'Historical mode rejects a baseline hash that is not a commit' $copy @('-Mode', 'Historical') 1 'G0-07   FAIL' } finally { Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue }
}
$copy = New-Copy 'D5'
try { $p = Join-Path $copy 'docs/MANUAL_REVIEWS.md'; Set-Content -LiteralPath $p -Value ((Get-Content -LiteralPath $p) | Where-Object { $_ -notmatch '^\| G0-09 ' }) -Encoding utf8; Test-Docs 'D5' 'missing manual review record is NOT RUN, not PASS' $copy @('-Mode', 'Historical') 2 'G0-09   NOT RUN' } finally { Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue }

# DOC-07 with -CommitDelta (Task 017): before the guarded commit the declared count is actual+1, after it exactly actual; both are exact comparisons
$copy = New-Copy 'D6'
try {
    $actual = [int](& git -C $copy rev-list --count HEAD)
    $statePath = Join-Path $copy 'docs/PROJECT_STATE.md'
    $stateText = Get-Content -LiteralPath $statePath -Raw -Encoding utf8
    $setCount = { param([int]$n) [regex]::Replace($stateText, '(?m)^(\s*Liczba commit\u00f3w:\s*)\d+(\s*)$', ('${1}' + $n + '${2}')) }
    Set-Content -LiteralPath $statePath -Value (& $setCount ($actual + 1)) -Encoding utf8 -NoNewline
    Test-Docs 'D6' 'DOC-07: declared = actual+1 passes before the guarded commit (-CommitDelta 1)' $copy @('-Mode', 'Current', '-CommitDelta', '1') 0 'DOC-07  PASS'
    Test-Docs 'D7' 'DOC-07: declared = actual+1 FAILS after the commit (delta 0)' $copy @('-Mode', 'Current') 1 'DOC-07  FAIL'
    Set-Content -LiteralPath $statePath -Value (& $setCount $actual) -Encoding utf8 -NoNewline
    Test-Docs 'D8' 'DOC-07: declared = actual FAILS before the guarded commit (-CommitDelta 1)' $copy @('-Mode', 'Current', '-CommitDelta', '1') 1 'DOC-07  FAIL'
    Test-Docs 'D9' 'DOC-07: declared = actual passes after the commit (delta 0)' $copy @('-Mode', 'Current') 0 'DOC-07  PASS'
    Test-Docs 'D10' 'DOC-07: a delta other than 0/1 is refused (no loophole)' $copy @('-Mode', 'Current', '-CommitDelta', '2') 1 'CommitDelta'
} finally { Remove-Item -LiteralPath $copy -Recurse -Force -ErrorAction SilentlyContinue }

# D11 (Task 021, rewritten in Task 024 as a test of BEHAVIOUR): the positive controls on the REAL tree (P0 = quick gate, D1 = docs gate) must be STARTED with
# -CommitDelta equal to this run's parameter (Tasks 019/020: they failed before the guarded commit only because they ran with delta 0 while PROJECT_STATE
# declared actual+1). The previous version searched the text of this script, which proves neither that the arguments reach the tools nor that the value is
# right; this one inspects the argument lists the two controls were really started with (recorded by Invoke-Quality / Test-Docs above) and applies the
# same rule to a deliberately broken control list, so the check itself is shown to be able to fail.
function Get-MfForwardedDelta([object[]]$Log, [string]$Tag) {
    $e = @($Log | Where-Object { $_.tag -eq $Tag })
    if ($e.Count -ne 1) { return "no single invocation recorded for $Tag ($($e.Count))" }
    $a = @($e[0].args); $i = [Array]::IndexOf($a, '-CommitDelta')
    if ($i -lt 0 -or $i + 1 -ge $a.Count) { return "$Tag was started without -CommitDelta" }
    $a[$i + 1]
}
$fwdP0 = Get-MfForwardedDelta $script:MfInvocations 'P0'
$fwdD1 = Get-MfForwardedDelta $script:MfInvocations 'D1'
$brokenLog = @([pscustomobject]@{ tag = 'P0'; tool = 'quality'; args = @('-Mode', 'quick') }, [pscustomobject]@{ tag = 'D1'; tool = 'check-docs'; args = @('-Mode', 'Current', '-CommitDelta', '0') })
$canFail = ((Get-MfForwardedDelta $brokenLog 'P0') -like '*without -CommitDelta') -and ((Get-MfForwardedDelta $brokenLog 'D1') -eq '0')
$okD11 = ("$fwdP0" -eq "$CommitDelta") -and ("$fwdD1" -eq "$CommitDelta") -and $canFail
Add-MfGateRow ([pscustomobject]@{ id = 'D11'; defect = 'positive controls P0 and D1 are started with -CommitDelta = the run parameter (behaviour)'; check = 'test-gates'; expected = "P0 and D1 started with -CommitDelta $CommitDelta; the rule rejects a control started without it"; observed = "P0: $fwdP0; D1: $fwdD1; rule can fail: $canFail"; result = $(if ($okD11) { 'PASS' } else { 'FAIL' }) })
Write-Host ('[D11] {0,-4} positive controls P0 and D1 were started with -CommitDelta {1} (observed P0={2}, D1={3}; the rule rejects a control without it: {4})' -f $(if ($okD11) { 'PASS' } else { 'FAIL' }), $CommitDelta, $fwdP0, $fwdD1, $canFail)
# ---------- Q-16 / measurement orchestrator (Task 004, P010R-08 closure) ----------
. (Join-Path $Root 'scripts/measure-lib.ps1')
function Test-Fn([string]$id, [string]$desc, [scriptblock]$body, [string]$check = 'measure-lib') {
    try { $ok = [bool](& $body) } catch { $ok = $false }
    Add-MfGateRow ([pscustomobject]@{ id = $id; defect = $desc; check = $check; expected = 'see case'; observed = $(if ($ok) { 'as expected' } else { 'unexpected' }); result = $(if ($ok) { 'PASS' } else { 'FAIL' }) })
    Write-Host ('[{0}] {1,-4} {2}' -f $id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $desc)
}
$cargoOut = "running 3 tests`ntest win::tests::alpha ... ok`ntest analysis::tests::beta ... ok`ntest gamma_test ... ok`n`ntest result: ok. 3 passed; 0 failed; 0 ignored`n`nrunning 1 test`ntest delta ... ok`ntest result: ok. 1 passed; 0 failed`n"
Test-Fn 'N27' 'test-name matcher: names with module prefixes and without are found; counts are summed' { ((Get-MissingNamedTests $cargoOut @('alpha', 'beta', 'gamma_test', 'delta')).Count -eq 0) -and ((Get-PassedTestCount $cargoOut) -eq 4) }
Test-Fn 'N28' 'test-name matcher: a test that never ran is reported missing' { (Get-MissingNamedTests $cargoOut @('alpha', 'never_ran')) -contains 'never_ran' }
# L-241 (Task 031): the timing module is informational, but its estimate must come only from COMPLETE runs, its file must stay bounded and its reserve
# verdict must be able to say OVER / TIGHT / UNKNOWN (fixtures in the gate scratch directory; nothing touches the real history file).
$gtDir = Join-Path $work '_gt'; New-Item -ItemType Directory -Force -Path $gtDir | Out-Null
$gtCases = @([pscustomobject]@{ id = 'P0'; seconds = 400.0; result = 'PASS' }, [pscustomobject]@{ id = 'N3'; seconds = 200.0; result = 'PASS' }, [pscustomobject]@{ id = 'N1'; seconds = 5.0; result = 'FAIL' })
$gtH = Join-Path $gtDir 'h1.jsonl'
Test-Fn 'GT-1' 'gate timing: no history -> no estimate, reserve UNKNOWN (never a made-up number)' { ($null -eq (Get-MfGateEstimate (Read-MfGateTimingHistory (Join-Path $gtDir 'missing.jsonl')))) -and ((Get-MfGateReserve $null 1800).verdict -eq 'UNKNOWN') } 'gate-timing'
Test-Fn 'GT-2' 'gate timing: a complete run is recorded and becomes the estimate with its most expensive cases first' { Add-MfGateTimingRecord $gtH $gtCases 605 1 1800; $e = Get-MfGateEstimate (Read-MfGateTimingHistory $gtH); ($e.total_seconds -eq 605) -and ($e.cases -eq 3) -and ($e.top[0].id -eq 'P0') -and ($e.top[1].id -eq 'N3') } 'gate-timing'
Test-Fn 'GT-3' 'gate timing: incomplete or damaged lines are never used for the estimate (the last COMPLETE run wins)' { Add-Content -LiteralPath $gtH -Value '{"complete":false,"total_seconds":99,"cases":3}'; Add-Content -LiteralPath $gtH -Value '{broken'; (Get-MfGateEstimate (Read-MfGateTimingHistory $gtH)).total_seconds -eq 605 } 'gate-timing'
Test-Fn 'GT-4' 'gate timing: reserve verdicts OK / TIGHT / OVER and UNKNOWN without a limit' { $e = [pscustomobject]@{ total_seconds = 1000 }; ((Get-MfGateReserve $e 1800).verdict -eq 'OK') -and ((Get-MfGateReserve $e 1100).verdict -eq 'TIGHT') -and ((Get-MfGateReserve $e 900).verdict -eq 'OVER') -and ((Get-MfGateReserve $e 900).reserve_seconds -eq -100) -and ((Get-MfGateReserve $e 0).verdict -eq 'UNKNOWN') } 'gate-timing'
Test-Fn 'GT-5' 'gate timing: the history file stays bounded at 50 records (newest kept)' { $hb = Join-Path $gtDir 'h2.jsonl'; foreach ($i in 1..55) { Add-MfGateTimingRecord $hb $gtCases $i 0 0 }; $l = @(Get-Content -LiteralPath $hb | Where-Object { $_.Trim() }); ($l.Count -eq 50) -and ((Get-MfGateEstimate (Read-MfGateTimingHistory $hb)).total_seconds -eq 55) } 'gate-timing'
Test-Fn 'GT-6' 'gate timing: a bootstrap record (no per-case times) gives an estimate labelled with its source and no invented per-case list' { $hc = Join-Path $gtDir 'h3.jsonl'; Set-Content -LiteralPath $hc -Value '{"finished":"x","complete":true,"bootstrap":true,"source":"ledger L","total_seconds":1178,"cases":116,"per_case":null}'; $e = Get-MfGateEstimate (Read-MfGateTimingHistory $hc); $b = (Format-MfGateBanner $e (Get-MfGateReserve $e 1800) 1800) -join ' '; $e.bootstrap -and ($e.top.Count -eq 0) -and ($b -match 'bootstrap record: ledger L') -and ($b -match 'reserve ~622 s') -and ($b -match 'not a guarantee') } 'gate-timing'
Test-Fn 'GT-7' 'gate timing: every recorded row of THIS run carries its own seconds (no row without a time)' { @($rows | Where-Object { $null -eq $_.seconds }).Count -eq 0 -and $rows.Count -gt 0 } 'gate-timing'
Test-Fn 'GT-8' 'gate timing: the timing hook does not alter the verdict fields of a row (id/expected/observed/result kept)' { $before = $rows.Count; $probe = [pscustomobject]@{ id = 'probe'; expected = 'e'; observed = 'o'; result = 'FAIL' }; Add-MfGateRow $probe; $last = $rows[$rows.Count - 1]; $rows.RemoveAt($rows.Count - 1); ($rows.Count -eq $before) -and ($last.result -eq 'FAIL') -and ($last.expected -eq 'e') -and ($last.observed -eq 'o') -and ($null -ne $last.seconds) } 'gate-timing'
Test-Fn 'GT-9' 'gate timing: a history line with a field of the wrong type is skipped without an error (the run cannot be stopped by its history)' { $hd = Join-Path $gtDir 'h4.jsonl'; Set-Content -LiteralPath $hd -Value @('{"complete":true,"total_seconds":"abc","cases":3}', '{"complete":true,"total_seconds":321,"cases":{"x":1}}', '{"finished":"y","complete":true,"total_seconds":77,"cases":3,"per_case":null}'); $e = Get-MfGateEstimate (Read-MfGateTimingHistory $hd); ($null -ne $e) -and ($e.total_seconds -eq 77) } 'gate-timing'
# Q-22 (Task 024, L-169): the verdict rule of the controlled timing step. The rule must be able to FAIL (quiet machine, limit missed), to be INCONCLUSIVE
# (busy machine, limit missed) and must never turn "no test ran" into a pass; a pass on a loaded machine stays a pass (it only means the limit was met anyway).
. (Join-Path $PSScriptRoot 'timing-gate.ps1')
Test-Fn 'TIM-1' 'timing verdict: limits met -> PASS, also on a busy machine' { ((Get-MfTimingVerdict -Passed $true -TestsRun 4 -MeanCpuPct 5) -eq 'PASS') -and ((Get-MfTimingVerdict -Passed $true -TestsRun 4 -MeanCpuPct 95) -eq 'PASS') }
Test-Fn 'TIM-2' 'timing verdict: limit missed on a QUIET machine -> FAIL (a real regression is never excused)' { ((Get-MfTimingVerdict -Passed $false -TestsRun 4 -MeanCpuPct 10) -eq 'FAIL') -and ((Get-MfTimingVerdict -Passed $false -TestsRun 4 -MeanCpuPct 40) -eq 'FAIL') }
Test-Fn 'TIM-3' 'timing verdict: limit missed on a BUSY machine -> BLOCKED (inconclusive, neither PASS nor FAIL)' { ((Get-MfTimingVerdict -Passed $false -TestsRun 4 -MeanCpuPct 40.1) -eq 'BLOCKED') -and ((Get-MfTimingVerdict -Passed $false -TestsRun 4 -MeanCpuPct 100) -eq 'BLOCKED') }
Test-Fn 'TIM-4' 'timing verdict: no test ran (exit 0 or not, quiet or busy) -> FAIL, never PASS' { ((Get-MfTimingVerdict -Passed $true -TestsRun 0 -MeanCpuPct 5) -eq 'FAIL') -and ((Get-MfTimingVerdict -Passed $false -TestsRun 0 -MeanCpuPct 99) -eq 'FAIL') }
# Q-22 completeness (review R-16): identity and number of the measured scenarios, duplicates, skipped tests, unchanged limits - each with a case that must be REFUSED.
$tOut = { param([string[]]$names, [string]$result = 'ok') ($names | ForEach-Object { "test $_ ... $result" }) -join "`n" }
$allTim = @($script:MfExpectedTimingTests | ForEach-Object { $_.name })
Test-Fn 'TIM-5' 'timing completeness: all four expected tests ran once and ended ok -> no problem (positive control)' { @(Get-MfTimingCompleteness -Text (& $tOut $allTim)).Count -eq 0 }
Test-Fn 'TIM-6' 'timing completeness: one expected test missing from the output (3 of 4) -> reported by name' { $p = @(Get-MfTimingCompleteness -Text (& $tOut $allTim[0..2])); ($p.Count -eq 1) -and ($p[0] -match "organisation_queries_on_50000_records_meet_the_time_limit' did not run") }
Test-Fn 'TIM-7' 'timing completeness: a test measured twice (duplicate) -> reported' { $p = @(Get-MfTimingCompleteness -Text ((& $tOut $allTim) + "`n" + (& $tOut @($allTim[1])))); ($p.Count -eq 1) -and ($p[0] -match 'reported 2 times') }
Test-Fn 'TIM-8' 'timing completeness: an expected test that was skipped (ignored) is not a measurement -> reported' { $p = @(Get-MfTimingCompleteness -Text ((& $tOut $allTim[1..3]) + "`n" + (& $tOut @($allTim[0]) 'ignored'))); ($p.Count -eq 1) -and ($p[0] -match "ended 'ignored'") }
Test-Fn 'TIM-9' 'timing completeness: a test nobody expected ran (filter changed) -> reported' { $p = @(Get-MfTimingCompleteness -Text ((& $tOut $allTim) + "`ntest something_else ... ok")); ($p.Count -eq 1) -and ($p[0] -match "unexpected test 'something_else'") }
Test-Fn 'TIM-10' 'timing completeness: a test that FAILED in the output is reported (not only through the exit code)' { $p = @(Get-MfTimingCompleteness -Text ((& $tOut $allTim[1..3]) + "`n" + (& $tOut @($allTim[0]) 'FAILED'))); ($p.Count -eq 1) -and ($p[0] -match "ended 'FAILED'") }
Test-Fn 'TIM-11' 'timing verdict: cargo exit 0 and 4 tests run, but a completeness problem -> FAIL (never PASS, never BLOCKED even on a busy machine)' { ((Get-MfTimingVerdict -Passed $true -TestsRun 4 -MeanCpuPct 5 -Problems @('x')) -eq 'FAIL') -and ((Get-MfTimingVerdict -Passed $true -TestsRun 4 -MeanCpuPct 99 -Problems @('x')) -eq 'FAIL') -and ((Get-MfTimingVerdict -Passed $false -TestsRun 4 -MeanCpuPct 99 -Problems @('x')) -eq 'FAIL') }
# Task 038 (L-204, L-228, L-268, L-278): observability of the timing step and the supervision library. Informational code must be unable to change a verdict, a
# stall must be reportable from the repetition log, and the supervisor must turn a blocked command into a bounded, named, never-passing result.
$stT0 = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$stReps = @(0..9 | ForEach-Object { "$($stT0 + $_ * 100)`tviews_scale-1000`tall`t$_`t$(if ($_ -eq 6) { 1500 } else { 30 })" }) + @("$stT0`tviews_scale-1000`tsetup: build data`t0`t9999")
$stSamples = @(0..40 | ForEach-Object { [pscustomobject]@{ Unix = $stT0 + $_ * 100; Cpu = 8; DiskBusy = 50; DiskQ = 3; DiskBytes = 20MB; Pages = 100; AvailMb = 17000; TestCpuS = 0.01 * $_; BgCpu = 1 } })
Test-Fn 'OBS-1' 'timing observability: a repetition 50x its median is reported with its correlated sampler window (CPU time vs wall, disk, memory); a setup line is never a stall' { $o = @(Get-MfStallSummary -RepLines $stReps -Samples $stSamples); ($o.Count -eq 1) -and ($o[0] -match "repetition 6: 1500 ms") -and ($o[0] -match 'test-process CPU') -and ($o[0] -match 'disk queue max 3') -and ($o[0] -notmatch 'setup') } 'timing-observability'
Test-Fn 'OBS-2' 'timing observability: a flat distribution, no data and a stall without sampler rows are all handled without error (the summary cannot break the gate)' { $flat = @(1..10 | ForEach-Object { "$stT0`tt`tv`t$_`t30" }); (@(Get-MfStallSummary -RepLines $flat -Samples @()).Count -eq 0) -and (@(Get-MfStallSummary -RepLines @() -Samples @()).Count -eq 0) -and ((@(Get-MfStallSummary -RepLines $stReps -Samples @())[0]) -match 'no sampler rows') } 'timing-observability'
Test-Fn 'OBS-3' 'timing observability: a sampler CSV row has exactly 9 columns for any value (no thousands separator, NaN allowed)' { $x = [pscustomobject]@{ Unix = 1797250881371; Cpu = 11.04; DiskBusy = 0.2; DiskQ = 0; DiskBytes = 135410.7; Pages = 1234567; AvailMb = [double]::NaN; TestCpuS = 12.84; BgCpu = 0 }; $r = Format-MfSampleRow $x; (($r -split ',').Count -eq 9) -and ($r -match ',NaN,') } 'timing-observability'
# Task 057H (L-377): what the report may say about the test process. A growth needs two valid neighbouring readings of one process (id + creation time); a reading that was
# not taken, a changed process, a counter that went back and a hole are never a zero; readings that reach over the edge of a repetition are not its cost.
$opT = [int64]1798000000000
function New-MfTestReading([int]$At, [double]$Cpu, [string]$State = 'ok', [int]$ProcId = 100, [int]$Start = 5, [double]$ReadBytes = 0, [double]$Faults = 0) {
    [pscustomobject]@{ Begin = [double]($opT + $At); End = [double]($opT + $At + 1); MachineBegin = [double]($opT + $At - 5); Pid = $ProcId; Start = $Start; State = $State; CpuS = $(if ($State -eq 'ok') { $Cpu } else { [double]::NaN })
        ReadBytes = $ReadBytes; WriteBytes = 0.0; OtherBytes = 0.0; ReadOps = 0.0; WriteOps = 0.0; OtherOps = 0.0; PageFaults = $Faults }
}
$opAt = 100, 600, 1100, 1600, 2100, 2600
$opSamples = @($opAt | ForEach-Object { [pscustomobject]@{ Unix = $opT + $_ - 5; Cpu = 5; DiskBusy = 50; DiskQ = 1; DiskBytes = 1MB; Pages = 10; AvailMb = 1000; TestCpuS = 0; BgCpu = 0 } })
$opFast = { param($first, $from, $n) 0..($n - 1) | ForEach-Object { "$($opT + $from + $_ * 30)`tt`tv`t$($first + $_)`t30" } }
$opOne = @(& $opFast 0 0 5) + "$($opT + 150)`tt`tv`t5`t2000" + @(& $opFast 6 2150 4)              # one slow repetition: 150..2150
$opTwo = @(& $opFast 0 0 5) + "$($opT + 150)`tt`tv`t5`t1000" + "$($opT + 1150)`tt`tv`t6`t1000" + @(& $opFast 7 2150 8)   # two neighbours: 150..1150..2150
$opInside = { param($line) [regex]::Match($line, 'test process inside .*?(?=; around it|$)').Value }
Test-Fn 'OBS-4' 'process evidence: a process that really used no CPU (same id and creation time, 4 readings inside) is reported as 0 s together with the number of readings and the time covered' { $o = @(Get-MfStallSummary -RepLines $opOne -Samples $opSamples -ProcRows @($opAt | ForEach-Object { New-MfTestReading $_ 9.5 })); ($o.Count -eq 1) -and ((& $opInside $o[0]) -match '4 valid readings in 1999 ms\): test-process CPU 0 s.*covering 1500 ms') } 'timing-observability'
Test-Fn 'OBS-5' 'process evidence: no process, or the older format without an identity, is said to be missing and never shown as 0 s (the false zero of L-377)' { $gone = @(Get-MfStallSummary -RepLines $opOne -Samples $opSamples -ProcRows (@(New-MfTestReading 100 9) + @($opAt[1..5] | ForEach-Object { New-MfTestReading $_ 0 'gone' }))); $none = @(Get-MfStallSummary -RepLines $opOne -Samples $opSamples -ProcRows @()); $old = @(Get-MfStallSummary -RepLines $opOne -Samples $opSamples); ($gone[0] -match '0 valid readings in 1999 ms; others: gone\): no growth can be stated') -and ($none[0] -match 'no growth can be stated') -and ($old[0] -match 'test-process CPU not stated') -and ($old[0] -match 'disk busy max 50%') -and (($gone + $none + $old) -join ' ') -notmatch 'CPU 0 s' } 'timing-observability'
Test-Fn 'OBS-6' 'process evidence: another process id, and the same id with another creation time, are not joined to one growth' { $r = foreach ($other in @(@(200, 5), @(100, 9))) { $o = @(Get-MfStallSummary -RepLines $opOne -Samples $opSamples -ProcRows (@($opAt[0..2] | ForEach-Object { New-MfTestReading $_ 9 }) + @($opAt[3..5] | ForEach-Object { New-MfTestReading $_ 9.5 'ok' $other[0] $other[1] }))); (& $opInside $o[0]) -match 'no growth can be stated' }; @($r | Where-Object { $_ -ne $true }).Count -eq 0 } 'timing-observability'
Test-Fn 'OBS-7' 'process evidence: a counter that went back is left out at that step and marked, a counter that cannot be read is n/a; the other counters stay complete' { $rb = 0, 50, 1, 3, 4, 5; $i = 0; $rows7 = @($opAt | ForEach-Object { $x = New-MfTestReading $_ (9 + $i / 10) 'ok' 100 5 ($rb[$i] * 1MB) ($i * 10); $x.WriteOps = [double]::NaN; $i++; $x }); $s = & $opInside @(Get-MfStallSummary -RepLines $opOne -Samples $opSamples -ProcRows $rows7)[0]; ($s -match 'CPU 0\.3 s') -and ($s -match 'read 3\* MB') -and ($s -match 'written 0 MB in n/a') -and ($s -match 'disk\) 30,') -and ($s -match 'incomplete') } 'timing-observability'
Test-Fn 'OBS-8' 'process evidence: a hole in the readings (1.9 s) is a break, not a growth of zero and not a joined growth' { $d = Get-MfCounterDelta -Rows @((New-MfTestReading 100 1), (New-MfTestReading 600 1.25), (New-MfTestReading 2500 9)) -Name 'CpuS'; $h = Get-MfCounterDelta -Rows @((New-MfTestReading 600 1), (New-MfTestReading 2500 9)) -Name 'CpuS'; ($d.Delta -eq 0.25) -and ($d.Breaks -eq 1) -and ($d.CoveredMs -eq 500) -and [double]::IsNaN($h.Delta) -and ($h.Pairs -eq 0) -and ((Format-MfProcGrowth @((New-MfTestReading 600 1), (New-MfTestReading 2500 9))) -match 'longest pause between readings 1900 ms') } 'timing-observability'
Test-Fn 'OBS-9' 'process evidence: two neighbouring stalls also get one common window; its growth is taken once (1500 MB), not as the sum of the two overlapping surroundings (3000 MB)' { $o = @(Get-MfStallSummary -RepLines $opTwo -Samples $opSamples -ProcRows @($opAt | ForEach-Object { New-MfTestReading $_ (9 + $_ / 10000) 'ok' 100 5 ($_ * 1MB) $_ })); ($o.Count -eq 3) -and (@($o | Where-Object { $_ -like 'STALL *' }).Count -eq 2) -and ($o[2] -like "STALL-GROUP t 'v' repetitions 5-6 together: 2000 ms*") -and ((& $opInside $o[2]) -match 'read 1500 MB') -and ((& $opInside $o[0]) -match 'read 500 MB') -and ($o[0] -match 'around it \(1500 ms, includes neighbouring work\): .*read 1500 MB') } 'timing-observability'
Test-Fn 'OBS-10' 'process evidence file: a written row reads back unchanged; a malformed line and an end without its line break (a cut number is still a number) are skipped' { $f = Join-Path $gtDir 'proc-rows.tsv'; $a = New-MfTestReading 100 1.2345 'ok' 100 5 7 8; $a.OtherOps = [double]::NaN; $l = Format-MfProcRow $a; [IO.File]::WriteAllText($f, $script:MfProcHeader + "`r`n" + $l + "`r`nbroken`tline`r`n" + $l + "`r`n" + $l.Substring(0, $l.Length)); $r = @(Read-MfProcRows $f); ($r.Count -eq 2) -and ($r[1].CpuS -eq 1.2345) -and ($r[1].ReadBytes -eq 7) -and ($r[1].PageFaults -eq 8) -and [double]::IsNaN($r[1].OtherOps) -and ($r[1].Begin -eq $a.Begin) -and ($r[1].State -eq 'ok') } 'timing-observability'
# Q-22 consumes only the verdict lines: the informational TIMING-DETAIL stall lines must not look like a second report of a profile (review finding of Task 038).
$qAst = [System.Management.Automation.Language.Parser]::ParseFile((Join-Path $Root 'scripts/quality.ps1'), [ref]$null, [ref]$null)
$qFn = { param($name) $qAst.Find({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true) }
Test-Fn 'TQ-1' 'Q-22 report parsing: a TIMING-DETAIL stall line is not a verdict line (a passing profile with a reported stall is still reported exactly once)' { $null = Invoke-Expression (& $qFn 'Get-MfTimingReportLines').Extent.Text; $rl = Get-Command -Name 'Get-MfTimingReportLines' -CommandType Function; $o = "noise`nTIMING debug   PASS    4 tests in 33 s`nTIMING-DETAIL debug STALL x 'y'`nTIMING-DETAIL debug STALL z"; $l = @(& $rl $o); ($l.Count -eq 1) -and ($l[0] -like 'TIMING debug*') -and (@(& $rl "TIMING-DETAIL debug STALL only").Count -eq 0) } 'quality-evidence'
. (Join-Path $PSScriptRoot 'mf-supervise-lib.ps1')
$supDir = Join-Path $gtDir 'sup'; New-Item -ItemType Directory -Force -Path $supDir | Out-Null
$supPwsh = (Get-Command pwsh).Source
$supMarker = "MfSupGate$([guid]::NewGuid().ToString('N').Substring(0, 8))"
$supMarked = { @(Get-CimInstance Win32_Process -Filter "Name='pwsh.exe'" | Where-Object { $_.CommandLine -like "*$supMarker*" }).Count }
$supH = Start-MfSupervised -FilePath $supPwsh -ArgumentList "-NoProfile -Command `"Start-Process pwsh -WindowStyle Hidden -ArgumentList '-NoProfile','-Command','Start-Sleep 600 # $supMarker'; [Console]::Out.WriteLine('early-output'); [Console]::Out.Flush(); Start-Sleep 600`"" -OutFile (Join-Path $supDir 'a.out') -ErrFile (Join-Path $supDir 'a.err')
# a slow cold start of the nested pwsh must not decide the case: wait (bounded, 20 s) until the orphan exists (outer + orphan carry the marker) and the early output is on disk
$supSw = [Diagnostics.Stopwatch]::StartNew()
while ($supSw.Elapsed.TotalSeconds -lt 20 -and -not (((& $supMarked) -ge 2) -and (Test-Path -LiteralPath (Join-Path $supDir 'a.out')) -and ((Get-Content -LiteralPath (Join-Path $supDir 'a.out') -Raw) -match 'early-output'))) { Start-Sleep -Milliseconds 200 }
$supBefore = & $supMarked
$supR = Wait-MfSupervised -Handle $supH -DeadlineSec 3
Start-Sleep -Milliseconds 800
Test-Fn 'SUP-1' 'supervision (artificial blocker + orphan): the orphan existed, the deadline ends the WHOLE job, the result is TIMEOUT-KILLED / 124 within a bound, and nothing of the job is left running' { ($supBefore -ge 2) -and ($supR.Class -eq 'TIMEOUT-KILLED') -and ($supR.Code -eq 124) -and ($supR.Seconds -ge 3) -and ($supR.Seconds -lt 10) -and ((& $supMarked) -eq 0) } 'supervise'
Test-Fn 'SUP-2' 'supervision: the output written before the kill is kept, and the survivors (supervised command AND its orphan) are named in the result (partial evidence)' { ((Get-Content -LiteralPath (Join-Path $supDir 'a.out') -Raw) -match 'early-output') -and (([regex]::Matches($supR.Survivors, 'pwsh#\d+')).Count -ge 2) } 'supervise'
$supH2 = Start-MfSupervised -FilePath $supPwsh -ArgumentList '-NoProfile -Command "exit 7"' -OutFile (Join-Path $supDir 'b.out') -ErrFile (Join-Path $supDir 'b.err')
$supR2 = Wait-MfSupervised -Handle $supH2 -DeadlineSec 30
Test-Fn 'SUP-3' 'supervision: a command that ends in time keeps its OWN exit code (7) and class EXITED; 124/125/126 are reserved for supervision failures' { ($supR2.Code -eq 7) -and ($supR2.Class -eq 'EXITED') } 'supervise'
$supH3 = Start-MfSupervised -FilePath $supPwsh -ArgumentList "-NoProfile -Command `"Start-Process pwsh -WindowStyle Hidden -ArgumentList '-NoProfile','-Command','Start-Sleep 600 # $supMarker'; exit 0`"" -OutFile (Join-Path $supDir 'c.out') -ErrFile (Join-Path $supDir 'c.err')
$supR3 = Wait-MfSupervised -Handle $supH3 -DeadlineSec 30
Start-Sleep -Milliseconds 800
Test-Fn 'SUP-4' 'supervision: a command that exits 0 but leaves an orphan is ended by the supervisor (class EXITED-ORPHANS-KILLED, orphan named, none left)' { ($supR3.Class -like 'EXITED-ORPHANS-KILLED*') -and ($supR3.Survivors -match 'pwsh#\d+') -and ((& $supMarked) -eq 0) } 'supervise'
Test-Fn 'SUP-6' 'supervision: a command that has already exited before it can be assigned to the job (usage error) reports its REAL exit code, not a supervision failure' { $h = Start-MfSupervised -FilePath $supPwsh -ArgumentList '-NoProfile -Command "exit 3"' -OutFile (Join-Path $supDir 'e.out') -ErrFile (Join-Path $supDir 'e.err'); $r = Wait-MfSupervised -Handle $h -DeadlineSec 30; ($r.Code -eq 3) -and ($r.Class -ne 'NO-JOB') } 'supervise'
# --- L-281 (Task 038 continuation): the sampler is a separate supervised process; a process can never run outside supervision. Own artificial processes only; a process is
# --- ended only through its own job or its own Process object, never by name.
$smpDir = Join-Path $gtDir 'smp'; New-Item -ItemType Directory -Force -Path $smpDir | Out-Null
$smpMarker = "MfSmpGate$([guid]::NewGuid().ToString('N').Substring(0, 8))"
$smpMarked = { @(Get-CimInstance Win32_Process -Filter "Name='pwsh.exe'" | Where-Object { $_.CommandLine -like "*$smpMarker*" }).Count }
# a sampler that hangs BEFORE its first row, and one that writes 3 rows and then hangs (the file names carry the marker so a leftover is detectable)
$smpSilent = Join-Path $smpDir "sampler-silent-$smpMarker.ps1"
Set-Content -LiteralPath $smpSilent -Value 'param([string]$OutFile, [int]$IntervalMs, [int]$MaxSeconds); Start-Sleep -Seconds 600'
$smpPartial = Join-Path $smpDir "sampler-partial-$smpMarker.ps1"
Set-Content -LiteralPath $smpPartial -Value @('param([string]$OutFile, [int]$IntervalMs, [int]$MaxSeconds)', "Set-Content -LiteralPath `$OutFile -Value 'unix_ms,cpu_pct,disk_busy_pct,disk_queue,disk_bytes_s,pages_s,avail_mb,test_cpu_s,bg_cpu_pct'", 'foreach ($i in 1..3) { Add-Content -LiteralPath $OutFile -Value ("{0},10.0,1.0,0.0,1000,100,17000,0.50,0.0" -f [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()); Start-Sleep -Milliseconds 300 }', 'Start-Sleep -Seconds 600')
$smpPwsh = (Get-Command pwsh).Source
# SMP-1: the sampler hangs before producing anything; the measured command still ends on its own schedule with ITS exit code, the sampler is ended and reported
$smpH1 = Start-MfSampler -ScriptFile $smpSilent -CsvFile (Join-Path $smpDir 'a.csv') -IntervalMs 500 -MaxSeconds 600
$smpC1 = Start-MfSupervised -FilePath $smpPwsh -ArgumentList '-NoProfile -Command "Start-Sleep 2; exit 7"' -OutFile (Join-Path $smpDir 'c1.out') -ErrFile (Join-Path $smpDir 'c1.err')
$smpR1 = Wait-MfSupervised -Handle $smpC1 -DeadlineSec 30
$smpS1 = Stop-MfSampler -Handle $smpH1
Start-Sleep -Milliseconds 800
Test-Fn 'SMP-1' 'sampler isolation: a sampler that hangs before its first row does not delay the measured command (own exit code 7 within a bound), is ended by the supervisor, reported NO-DATA, and nothing is left running' { ($smpR1.Code -eq 7) -and ($smpR1.Seconds -lt 10) -and ($smpS1.State -eq 'NO-DATA') -and ($smpS1.StopClass -eq 'STOPPED') -and ((& $smpMarked) -eq 0) } 'sampler'
# SMP-2: the sampler writes 3 rows and then hangs while the measured command runs into its deadline: the timeout is reported as a timeout (124), the partial data is kept, the stall is reported
$smpH2 = Start-MfSampler -ScriptFile $smpPartial -CsvFile (Join-Path $smpDir 'b.csv') -IntervalMs 500 -MaxSeconds 600
$smpSw0 = [Diagnostics.Stopwatch]::StartNew(); while ($smpSw0.Elapsed.TotalSeconds -lt 30 -and (@(Get-Content -LiteralPath (Join-Path $smpDir 'b.csv') -ErrorAction SilentlyContinue).Count -lt 4)) { Start-Sleep -Milliseconds 200 }   # header + 3 rows exist before the deadline starts
$smpC2 = Start-MfSupervised -FilePath $smpPwsh -ArgumentList '-NoProfile -Command "Start-Sleep 600"' -OutFile (Join-Path $smpDir 'c2.out') -ErrFile (Join-Path $smpDir 'c2.err')
$smpR2 = Wait-MfSupervised -Handle $smpC2 -DeadlineSec 8
$smpS2 = Stop-MfSampler -Handle $smpH2
Start-Sleep -Milliseconds 800
Test-Fn 'SMP-2' 'sampler isolation: a sampler that hangs after 3 rows while the command hits its deadline -> the command is TIMEOUT-KILLED / 124 (never PASS), the 3 rows are kept, the sampler is reported STALLED with its detail, and nothing is left running' { ($smpR2.Code -eq 124) -and ($smpR2.Seconds -ge 8) -and ($smpR2.Seconds -lt 16) -and ($smpS2.State -eq 'STALLED') -and ($smpS2.Rows -eq 3) -and ($smpS2.Detail -match 'stopped producing data') -and ((& $smpMarked) -eq 0) } 'sampler'
# SUP-7: a process that creates its own children immediately; SUP-8: a multi-level tree; both end completely at the deadline (the markers sit in the command lines of every level)
$supH7 = Start-MfSupervised -FilePath $smpPwsh -ArgumentList "-NoProfile -Command `"1..3 | ForEach-Object { Start-Process pwsh -WindowStyle Hidden -ArgumentList '-NoProfile','-Command','Start-Sleep 600 # $smpMarker' }; Start-Sleep 600 # $smpMarker`"" -OutFile (Join-Path $smpDir 'd.out') -ErrFile (Join-Path $smpDir 'd.err')
$smpSw = [Diagnostics.Stopwatch]::StartNew(); while ($smpSw.Elapsed.TotalSeconds -lt 20 -and (& $smpMarked) -lt 4) { Start-Sleep -Milliseconds 200 }
$sup7Before = & $smpMarked
$supR7 = Wait-MfSupervised -Handle $supH7 -DeadlineSec 2
Start-Sleep -Milliseconds 800
Test-Fn 'SUP-7' 'supervision: a process that immediately creates its own children (outer + 3 existed) ends completely at the deadline: 124 and no process of the tree left' { ($sup7Before -ge 4) -and ($supR7.Code -eq 124) -and ((& $smpMarked) -eq 0) } 'supervise'
$smpTree = Join-Path $smpDir "tree-$smpMarker.ps1"
Set-Content -LiteralPath $smpTree -Value @('param([int]$Depth, [string]$Marker)', 'if ($Depth -gt 0) { Start-Process pwsh -WindowStyle Hidden -ArgumentList ''-NoProfile'', ''-File'', $PSCommandPath, ''-Depth'', ($Depth - 1), ''-Marker'', $Marker }', 'Start-Sleep -Seconds 600')
$supH8 = Start-MfSupervised -FilePath $smpPwsh -ArgumentList ('-NoProfile -File "{0}" -Depth 3 -Marker {1}' -f $smpTree, $smpMarker) -OutFile (Join-Path $smpDir 'e.out') -ErrFile (Join-Path $smpDir 'e.err')
$smpSw.Restart(); while ($smpSw.Elapsed.TotalSeconds -lt 25 -and (& $smpMarked) -lt 4) { Start-Sleep -Milliseconds 250 }
$sup8Before = & $smpMarked
$supR8 = Wait-MfSupervised -Handle $supH8 -DeadlineSec 2
Start-Sleep -Milliseconds 800
Test-Fn 'SUP-8' 'supervision: a four-level tree of own processes (command, child, grandchild, great-grandchild) ends completely at the deadline: 124 and nothing left' { ($sup8Before -ge 4) -and ($supR8.Code -eq 124) -and ((& $smpMarked) -eq 0) } 'supervise'
# SUP-9: refusal of the assignment to the job: the command must NOT run at all (it would write a marker file as its first action); the control run without the refusal does write it
$ranFile = Join-Path $smpDir "ran-$smpMarker.txt"; $ranCtl = Join-Path $smpDir "ran-control-$smpMarker.txt"   # unique names: a stale file of an interrupted run cannot influence the case
$supH9 = Start-MfSupervised -FilePath $smpPwsh -ArgumentList "-NoProfile -Command `"Set-Content -LiteralPath '$ranFile' -Value ran; Start-Sleep 600 # $smpMarker`"" -OutFile (Join-Path $smpDir 'f.out') -ErrFile (Join-Path $smpDir 'f.err') -TestForceAssignFailure
$supR9 = Wait-MfSupervised -Handle $supH9 -DeadlineSec 5
Start-Sleep -Seconds 4
$supH9c = Start-MfSupervised -FilePath $smpPwsh -ArgumentList "-NoProfile -Command `"Set-Content -LiteralPath '$ranCtl' -Value ran`"" -OutFile (Join-Path $smpDir 'g.out') -ErrFile (Join-Path $smpDir 'g.err')
$supR9c = Wait-MfSupervised -Handle $supH9c -DeadlineSec 30
Test-Fn 'SUP-9' 'supervision: when the assignment to the job is refused the command is NOT run (NO-JOB / 126, its first action never happens, no process left); the same command without the refusal does run (positive control)' { ($supR9.Class -eq 'NO-JOB') -and ($supR9.Code -eq 126) -and ($supR9.Detail -match "step 'assign'") -and (-not (Test-Path -LiteralPath $ranFile)) -and ((& $smpMarked) -eq 0) -and ($supR9c.Code -eq 0) -and (Test-Path -LiteralPath $ranCtl) } 'supervise'
# SUP-10: an unrelated process of our own (identity = id + start time) is untouched by a timeout kill of another job, and is ended afterwards through its own Process object
$bystander = Start-Process -FilePath $smpPwsh -ArgumentList '-NoProfile', '-Command', 'Start-Sleep 600' -WindowStyle Hidden -PassThru
$bystanderStart = $bystander.StartTime
$supH10 = Start-MfSupervised -FilePath $smpPwsh -ArgumentList '-NoProfile -Command "Start-Sleep 600"' -OutFile (Join-Path $smpDir 'h.out') -ErrFile (Join-Path $smpDir 'h.err')
$supR10 = Wait-MfSupervised -Handle $supH10 -DeadlineSec 2
$byAlive = $false; try { $byNow = Get-Process -Id $bystander.Id -ErrorAction Stop; $byAlive = (-not $byNow.HasExited) -and ($byNow.StartTime -eq $bystanderStart) } catch { }
try { $bystander.Kill() } catch { }
Test-Fn 'SUP-10' 'supervision: a timeout kill ends only its own job - an unrelated own process (same program, verified by id and start time) keeps running' { ($supR10.Code -eq 124) -and $byAlive } 'supervise'
# SUP-11: the command's OWN exit code 124 is not a supervisor timeout (class EXITED); a handle that was already waited on cannot be waited on or stopped again (stale handle values are never reused)
$supH11 = Start-MfSupervised -FilePath $smpPwsh -ArgumentList '-NoProfile -Command "exit 124"' -OutFile (Join-Path $smpDir 'i.out') -ErrFile (Join-Path $smpDir 'i.err')
$supR11 = Wait-MfSupervised -Handle $supH11 -DeadlineSec 30
$supR11b = Wait-MfSupervised -Handle $supH11 -DeadlineSec 1
$supR11c = Stop-MfSupervised -Handle $supH11
Test-Fn 'SUP-11' 'supervision: the command own exit 124 is class EXITED (not a timeout class); a second Wait/Stop on the same handle is refused as CLOSED / 126 without touching any handle' { ($supR11.Class -eq 'EXITED') -and ($supR11.Code -eq 124) -and ($supR11b.Class -eq 'CLOSED') -and ($supR11c.Class -eq 'CLOSED') } 'supervise'
# SMP-3: one malformed row (cut by a kill) is skipped and never discards the other rows
$smpBad = Join-Path $smpDir "sampler-badrow-$smpMarker.ps1"
Set-Content -LiteralPath $smpBad -Value @('param([string]$OutFile, [int]$IntervalMs, [int]$MaxSeconds)', "Set-Content -LiteralPath `$OutFile -Value 'unix_ms,cpu_pct,disk_busy_pct,disk_queue,disk_bytes_s,pages_s,avail_mb,test_cpu_s,bg_cpu_pct'", '$n = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()', 'Add-Content -LiteralPath $OutFile -Value "$n,10.0,1.0,0.0,1000,100,17000,0.50,0.0"', 'Add-Content -LiteralPath $OutFile -Value "$n,abc"', 'Add-Content -LiteralPath $OutFile -Value "$n,20.0,1.0,0.0,1000,100,17000,0.50,0.0"', 'Start-Sleep -Seconds 600')
$smpH3 = Start-MfSampler -ScriptFile $smpBad -CsvFile (Join-Path $smpDir 'c.csv') -IntervalMs 500 -MaxSeconds 600
$smpSw0.Restart(); while ($smpSw0.Elapsed.TotalSeconds -lt 30 -and (@(Get-Content -LiteralPath (Join-Path $smpDir 'c.csv') -ErrorAction SilentlyContinue).Count -lt 4)) { Start-Sleep -Milliseconds 200 }
$smpS3 = Stop-MfSampler -Handle $smpH3
Start-Sleep -Milliseconds 500
Test-Fn 'SMP-3' 'sampler data: a malformed row is skipped, the two valid rows are kept (not discarded as NO-DATA), and the sampler is ended' { ($smpS3.Rows -eq 2) -and ($smpS3.State -eq 'OK') -and ($smpS3.Samples[1].Cpu -eq 20.0) -and ((& $smpMarked) -eq 0) } 'sampler'
# Task 057H (L-377): the real sampler against own short processes. Two run at the same time under the same name; only the one that wrote the marker may be measured.
$smpWork = Join-Path $smpDir "worker-$smpMarker.ps1"; $smpData = Join-Path $smpDir 'data.bin'; [IO.File]::WriteAllBytes($smpData, [byte[]]::new(32MB))
Set-Content -LiteralPath $smpWork -Value @('param([string]$Mark, [string]$Data, [int]$Busy, [string]$Go)', 'if ($Mark) { [IO.File]::AppendAllText($Mark, "$([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())`t$PID`n") }',
    '$sw = [Diagnostics.Stopwatch]::StartNew(); while (-not (Test-Path -LiteralPath $Go) -and $sw.Elapsed.TotalSeconds -lt 30) { Start-Sleep -Milliseconds 50 }',
    'if ($Busy) { $p = [Diagnostics.Process]::GetCurrentProcess(); $c = $p.TotalProcessorTime; while (($p.TotalProcessorTime - $c).TotalSeconds -lt 2) { }; $s = [IO.File]::OpenRead($Data); $b = [byte[]]::new(1MB); while ($s.Read($b, 0, $b.Length) -gt 0) { }; $s.Dispose() }', 'Start-Sleep -Milliseconds 1200')
$smpDll = New-MfCounterLibrary (Join-Path $smpDir 'counters.dll')
$smpT4 = foreach ($busy in 1, 0) {   # 1: the marked process works, its twin is idle; 0: the other way round
    $tag = "t4-$busy"; $go = Join-Path $smpDir "$tag.go"; $mk4 = Join-Path $smpDir "$tag.proc"; $csv4 = Join-Path $smpDir "$tag.csv"; $tsv4 = Join-Path $smpDir "$tag.tsv"
    $a4 = Start-Process -FilePath $smpPwsh -ArgumentList '-NoProfile', '-File', $smpWork, '-Mark', $mk4, '-Data', $smpData, '-Busy', $busy, '-Go', $go -WindowStyle Hidden -PassThru
    $b4 = Start-Process -FilePath $smpPwsh -ArgumentList '-NoProfile', '-File', $smpWork, '-Data', $smpData, '-Busy', (1 - $busy), '-Go', $go -WindowStyle Hidden -PassThru
    [pscustomobject]@{ Busy = $busy; A = $a4; B = $b4; Go = $go; Tsv = $tsv4; H = (Start-MfSampler -CsvFile $csv4 -IntervalMs 200 -MaxSeconds 60 -ExtraArguments ('-MarkerFile "{0}" -DiagFile "{1}" -CounterDll "{2}"' -f $mk4, $tsv4, $smpDll)) }
}
foreach ($x in $smpT4) { $smpSw0.Restart(); while ($smpSw0.Elapsed.TotalSeconds -lt 20 -and @(Read-MfProcRows $x.Tsv | Where-Object { $_.State -eq 'ok' }).Count -lt 2) { Start-Sleep -Milliseconds 100 } }
foreach ($x in $smpT4) { $x | Add-Member GoMs (Get-MfUnixMs); Set-Content -LiteralPath $x.Go -Value go }
foreach ($x in $smpT4) { [void]$x.A.WaitForExit(40000); [void]$x.B.WaitForExit(40000); $x | Add-Member S (Stop-MfSampler -Handle $x.H); $x | Add-Member R @(Read-MfProcRows $x.Tsv | Where-Object { $_.State -eq 'ok' }) }
Test-Fn 'SMP-4' 'sampler identity (own processes of the same name at the same time): only the process that wrote the marker is measured - its known work (2 s CPU, 32 MB read) is there, and an idle marked process next to a working twin shows none of it; the CSV keeps 9 columns' { $w4 = $smpT4[0]; $i4 = $smpT4[1]; $g = { param($x, $n) $from = @($x.R | Where-Object { $_.End -le $x.GoMs })[-1].Begin; (Get-MfCounterDelta -Rows @($x.R | Where-Object { $_.Begin -ge $from }) -Name $n -MaxGapMs 60000).Delta };   # from the last reading before the work; a slow sampler is not what this case is about
        ((& $g $w4 'CpuS') -ge 1.8) -and ((& $g $w4 'ReadBytes') -ge 32MB) -and ((& $g $i4 'CpuS') -lt 1) -and ((& $g $i4 'ReadBytes') -lt 1MB) -and (@($w4.R + $i4.R | Where-Object { $_.Pid -notin $w4.A.Id, $i4.A.Id }).Count -eq 0) -and ($w4.S.State -eq 'OK') -and (@(Get-Content -LiteralPath $w4.H.CsvFile | Where-Object { ($_ -split ',').Count -ne 9 }).Count -eq 0) } 'sampler'
Test-Fn 'SMP-5' 'sampler identity: an id that now belongs to a process created after the marker is refused, a marker without its line end or with other text is not used, a damaged counter library costs only its own counters (CPU stays)' {
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds(); $me = [DateTimeOffset]::new((Get-Process -Id $PID).StartTime.ToUniversalTime()).ToUnixTimeMilliseconds(); $f = Join-Path $smpDir 'm5.proc'
    $read = { param($text, $dll) [IO.File]::WriteAllText($f, $text); Read-MfProcProbe (New-MfProcProbe -MarkerFile $f -CounterDll $dll) }
    $badDll = Join-Path $smpDir 'bad.dll'; Set-Content -LiteralPath $badDll -Value 'not a library'
    $reused = & $read "$($me - 1000)`t$PID`n" ''; $cut = & $read "$now`t$PID" ''; $text = & $read "hello`n" ''; $noLib = & $read "$now`t$PID`n" $badDll
    ($reused.State -eq 'id-reused') -and [double]::IsNaN($reused.CpuS) -and ($cut.State -eq 'no-marker') -and ($text.State -eq 'bad-marker') -and ($noLib.State -eq 'ok') -and ($noLib.CpuS -gt 0) -and [double]::IsNaN($noLib.ReadBytes) -and ((New-MfCounterLibrary (Join-Path $smpDir 'no-such-dir/x.dll')) -eq '')
} 'sampler'
# The wiring of timing-gate.ps1 itself, against a STUB command in place of cargo (-CargoPath / -EvidenceDir are test hooks): a failing build, a hanging run and a run that
# printed passing results and then hung must all be FAIL (exit 1, never PASS, never BLOCKED); the positive control proves the stub path can pass.
$tgDir = Join-Path $gtDir 'tg'; New-Item -ItemType Directory -Force -Path $tgDir | Out-Null
$tgPass = @($script:MfExpectedTimingTests | ForEach-Object { "echo test $($_.name) ... ok" }) + @('echo test result: ok. 4 passed; 0 failed; 0 ignored')
function New-MfStubCargo([string]$Name, [string[]]$BuildLines, [string[]]$RunLines) {
    $p = Join-Path $tgDir "$Name.cmd"
    Set-Content -LiteralPath $p -Encoding ascii -Value (@('@echo off', 'echo %* | findstr /C:"--no-run" >nul', 'if %errorlevel%==0 goto build', 'goto run', ':build') + $BuildLines + @(':run') + $RunLines)
    $p
}
function Invoke-MfTimingStub([string]$Stub, [string]$Tag, [string]$Sampler = '', [int]$RunSec = 4) {
    $ed = Join-Path $tgDir "ev-$Tag"
    $sargs = if ($Sampler) { @('-SamplerScript', $Sampler) } else { @() }
    $o = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'timing-gate.ps1') -Root $Root -CargoPath $Stub -EvidenceDir $ed -BuildDeadlineSec 30 -RunDeadlineSec $RunSec @sargs 2>&1 | Out-String
    @{ Code = $LASTEXITCODE; Out = $o; Dir = $ed }
}
$tg1 = Invoke-MfTimingStub (New-MfStubCargo 'pass' @('exit /b 0') ($tgPass + @('exit /b 0'))) 'pass'
Test-Fn 'TG-1' 'timing-gate wiring (stub command, positive control): build ok + all four tests passed -> exit 0 and a PASS line' { ($tg1.Code -eq 0) -and ($tg1.Out -match 'TIMING debug\s+PASS') } 'timing-gate'
$tg2 = Invoke-MfTimingStub (New-MfStubCargo 'buildfail' @('echo error: stub build failure 1>&2', 'exit /b 1') ($tgPass + @('exit /b 0'))) 'buildfail'
Test-Fn 'TG-2' 'timing-gate wiring: a failing build -> exit 1, FAIL, the build error is in the report and its output is KEPT as evidence (even though the stub would have printed passing tests)' { ($tg2.Code -eq 1) -and ($tg2.Out -match 'TIMING debug\s+FAIL') -and ($tg2.Out -notmatch 'TIMING debug\s+PASS') -and ($tg2.Out -match 'stub build failure') -and (@(Get-ChildItem -LiteralPath $tg2.Dir -Filter 'timing-debug-*build.err' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 0 }).Count -eq 1) } 'timing-gate'
$tg3 = Invoke-MfTimingStub (New-MfStubCargo 'hang' @('exit /b 0') @('ping -n 60 127.0.0.1 >nul', 'exit /b 0')) 'hang'
Test-Fn 'TG-3' 'timing-gate wiring: a run that hangs past its deadline -> bounded (killed), exit 1, FAIL naming the timeout, never PASS or BLOCKED' { ($tg3.Code -eq 1) -and ($tg3.Out -match 'TIMING debug\s+FAIL') -and ($tg3.Out -match 'TIMEOUT-KILLED') } 'timing-gate'
$tg4 = Invoke-MfTimingStub (New-MfStubCargo 'passhang' @('exit /b 0') ($tgPass + @('ping -n 60 127.0.0.1 >nul', 'exit /b 0'))) 'passhang'
Test-Fn 'TG-4' 'timing-gate wiring: all four tests printed as passed but the command then hung past its deadline -> still FAIL (a timeout is never a pass, whatever the output claims)' { ($tg4.Code -eq 1) -and ($tg4.Out -match 'TIMING debug\s+FAIL') -and ($tg4.Out -notmatch 'TIMING debug\s+PASS') -and ($tg4.Out -match 'TIMEOUT-KILLED') } 'timing-gate'
$tg5sw = [Diagnostics.Stopwatch]::StartNew()
$tg5 = Invoke-MfTimingStub (New-MfStubCargo 'pass2' @('exit /b 0') ($tgPass + @('exit /b 0'))) 'smpsilent' $smpSilent
Test-Fn 'TG-5' 'timing-gate wiring (L-281): a sampler that hangs does not block or change the gate - tests passed -> still PASS in bounded time, the stalled sampler is reported in the line, nothing left' { ($tg5sw.Elapsed.TotalSeconds -lt 90) -and ($tg5.Code -eq 0) -and ($tg5.Out -match 'TIMING debug\s+PASS') -and ($tg5.Out -match 'sampler NO-DATA') -and ((& $smpMarked) -eq 0) } 'timing-gate'
$tg6 = Invoke-MfTimingStub (New-MfStubCargo 'hang2' @('exit /b 0') @('ping -n 60 127.0.0.1 >nul', 'exit /b 0')) 'smpsilent2' $smpSilent
Test-Fn 'TG-6' 'timing-gate wiring (L-281): a hanging run AND a hanging sampler -> still bounded by the run deadline, exit 1, FAIL naming the timeout, never PASS, nothing left' { ($tg6.Code -eq 1) -and ($tg6.Out -match 'TIMING debug\s+FAIL') -and ($tg6.Out -notmatch 'TIMING debug\s+PASS') -and ($tg6.Out -match 'TIMEOUT-KILLED') -and ((& $smpMarked) -eq 0) } 'timing-gate'
$tg7 = Invoke-MfTimingStub (New-MfStubCargo 'own124' @('exit /b 0') ($tgPass + @('exit /b 124'))) 'own124'
Test-Fn 'TG-7' 'timing-gate wiring (L-281 review): a run that ends ITSELF with exit code 124 is a FAIL (tests did not all pass) but is NOT described as a supervisor timeout' { ($tg7.Code -eq 1) -and ($tg7.Out -match 'TIMING debug\s+FAIL') -and ($tg7.Out -notmatch 'a timeout is a failure') } 'timing-gate'
# 057H: the whole path with an own process in place of the test: it names itself, then reports two slow repetitions in a row during which it only waits.
$tgWork = Join-Path $tgDir "worker-$smpMarker.ps1"
Set-Content -LiteralPath $tgWork -Value @('param([string]$Mark)', '$u = { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }', '$own = if ($Mark) { "$Mark`n" } else { "$(& $u)`t$PID`n" }', '[IO.File]::AppendAllText("$($env:MF_TIMING_LOG).proc", $own)',
    'if (-not $Mark) { $f = $env:MF_TIMING_LOG -replace "-reps\.tsv$", "-process.tsv"; $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt 20 -and -not (Select-String -LiteralPath $f -Pattern "`tok`t" -Quiet -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 100 } }   # the sampler may start slowly on a loaded machine',
    '$t = & $u; $l = @(0..7 | ForEach-Object { "$($t + $_)`tt`tv`t$_`t1" })', 'foreach ($i in 8, 9) { $t = & $u; Start-Sleep -Milliseconds 2200; $l += "$t`tt`tv`t$i`t2200" }', '[IO.File]::WriteAllText($env:MF_TIMING_LOG, ($l -join "`n") + "`n")')
$tgRun = "`"$smpPwsh`" -NoProfile -File `"$tgWork`""
$tg8 = Invoke-MfTimingStub (New-MfStubCargo 'proc' @('exit /b 0') (@($tgRun) + $tgPass + @('exit /b 0'))) 'proc' '' 45
Test-Fn 'TG-8' 'timing-gate wiring (L-377): the counters of the process that named itself reach the report - PASS unchanged, two stalls counted, a common window with valid readings inside, the readings kept as a file next to the samples' { $tsv = @(Get-ChildItem -LiteralPath $tg8.Dir -Filter 'timing-debug-*-process.tsv'); ($tg8.Code -eq 0) -and ($tg8.Out -match 'TIMING debug\s+PASS') -and ($tg8.Out -match 'stalls 2') -and ($tg8.Out -match 'TIMING-DETAIL debug STALL-GROUP') -and ($tg8.Out -match "STALL-GROUP t 'v' repetitions 8-9 together") -and ($tg8.Out -match 'test process inside \([2-9] valid readings') -and ($tsv.Count -eq 1) -and (@(Read-MfProcRows $tsv[0].FullName | Where-Object { $_.State -eq 'ok' -and $_.PageFaults -gt 0 }).Count -ge 4) } 'timing-gate'
$tg9p = Invoke-MfTimingStub (New-MfStubCargo 'badmark' @('exit /b 0') (@("$tgRun -Mark garbage") + $tgPass + @('exit /b 0'))) 'badmark' '' 30
$tg9f = Invoke-MfTimingStub (New-MfStubCargo 'badmarkfail' @('exit /b 0') (@("$tgRun -Mark garbage") + @($tgPass[1..4]) + @('exit /b 1'))) 'badmarkfail' '' 30
Test-Fn 'TG-9' 'timing-gate wiring (L-377): when the process evidence fails (unusable marker) the verdict is decided as before - passing tests PASS / 0, failing tests FAIL / 1 - and the report says that no growth can be stated' { ($tg9p.Code -eq 0) -and ($tg9p.Out -match 'TIMING debug\s+PASS') -and ($tg9f.Code -eq 1) -and ($tg9f.Out -match 'TIMING debug\s+FAIL') -and ($tg9p.Out -match 'no growth can be stated') -and ($tg9f.Out -match 'no growth can be stated') -and (($tg9p.Out + $tg9f.Out) -notmatch 'test-process CPU 0') } 'timing-gate'

# L-357 (056B): the evidence of P0 is kept outside the throw-away copy. (1) the folders named for P0 are under the real root, not under the work/copy directory; (2) ARTIFICIAL ERROR:
# a timing run whose build fails, started with MF_GATE_SAMPLES_DIR (and no -EvidenceDir, as quality.ps1 starts it) keeps its build output in THAT folder, still ends FAIL / exit 1, and
# the default folder of the root is not used; (3) with the variable unset the default is unchanged.
$evd = Get-MfP0EvidenceDirs $Root '20000101-000000'
Test-Fn 'EV-1' 'P0 evidence folders: outside the copy and the scratch directory (under the real root, in git-ignored perf-results)' { ($evd.Evidence -like (Join-Path $Root 'perf-results/gate-evidence-p0/*')) -and ($evd.Samples -like (Join-Path $Root 'perf-results/gate-evidence-p0/*')) -and -not ($evd.Evidence.StartsWith($work)) -and -not ($evd.Samples.StartsWith($work)) } 'timing-gate'
$tgEvDir = Join-Path $tgDir 'ev-named-by-env'
$prevSamples = $env:MF_GATE_SAMPLES_DIR
$env:MF_GATE_SAMPLES_DIR = $tgEvDir
try {
    $stubEv = New-MfStubCargo 'buildfail-env' @('echo error: stub build failure 1>&2', 'exit /b 1') ($tgPass + @('exit /b 0'))
    $tgEv = @{ Out = (& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'timing-gate.ps1') -Root $Root -CargoPath $stubEv -BuildDeadlineSec 30 -RunDeadlineSec 4 2>&1 | Out-String); Code = $LASTEXITCODE }
} finally { $env:MF_GATE_SAMPLES_DIR = $prevSamples }
Test-Fn 'EV-2' 'timing evidence outside the copy (artificial error): a failing build run started with MF_GATE_SAMPLES_DIR keeps its output in that folder, ends FAIL / exit 1 and never PASS' { ($tgEv.Code -eq 1) -and ($tgEv.Out -match 'TIMING debug\s+FAIL') -and ($tgEv.Out -notmatch 'TIMING debug\s+PASS') -and (@(Get-ChildItem -LiteralPath $tgEvDir -Filter 'timing-debug-*build*' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 0 }).Count -ge 1) } 'timing-gate'
# Task 038 (L-204): the failure digest of quality.ps1 (full output kept in a log, failing tests and panic lines named); informational, it cannot change a status.
Test-Fn 'QF-1' 'failure evidence (L-204): a failed test run keeps its FULL output in a log and the detail names the failing tests and the panic line with the message after it' { $null = Invoke-Expression (& $qFn 'Get-FailureDigest').Extent.Text; $env:MF_GATE_EVIDENCE_DIR = Join-Path $gtDir 'ev'; try { $o = "test a::ok ... ok`ntest scanner::bad_one ... FAILED`ntest userdata::bad_two ... FAILED`nthread 'scanner::bad_one' (1) panicked at crates/x.rs:1:1:`nboom`n"; $d = Get-FailureDigest 'Q-07' @{ Code = 101; Out = $o } } finally { Remove-Item Env:MF_GATE_EVIDENCE_DIR -ErrorAction SilentlyContinue }; $log = @(Get-ChildItem -LiteralPath (Join-Path $gtDir 'ev') -Filter 'Q-07-*-exit101.log'); ($d -match 'failing tests \(2\): scanner::bad_one, userdata::bad_two') -and ($d -match 'panicked at.*// boom') -and ($log.Count -eq 1) -and ((Get-Content -LiteralPath $log[0].FullName -Raw) -match 'boom') } 'quality-evidence'
$timRoot = Join-Path $work '_timing-limits'
foreach ($rel in @('crates/library/tests/views_scale.rs', 'crates/library/tests/org_scale.rs')) { New-Item -ItemType Directory -Force -Path (Split-Path -Parent (Join-Path $timRoot $rel)) | Out-Null; Copy-Item -LiteralPath (Join-Path $Root $rel) -Destination (Join-Path $timRoot $rel) -Force }
Test-Fn 'TIM-12' 'timing limits: the real test sources carry exactly the registered limits (150 ms / 400 ms) and #[ignore] -> no problem (positive control)' { @(Get-MfTimingLimitProblems -Root $timRoot).Count -eq 0 }
$vs = Join-Path $timRoot 'crates/library/tests/views_scale.rs'; $vsOrig = ([IO.File]::ReadAllText($vs)) -replace "`r`n", "`n"   # 057: the injected defects below use LF patterns; a CRLF checkout (autocrlf) must not turn TIM-14 into a no-op
[IO.File]::WriteAllText($vs, $vsOrig.Replace('run_scale(50_000, 400.0);', 'run_scale(50_000, 4000.0);'))
Test-Fn 'TIM-13' 'timing limits: the 50 000-record limit relaxed from 400 ms to 4000 ms -> reported' { $p = @(Get-MfTimingLimitProblems -Root $timRoot); ($p.Count -eq 1) -and ($p[0] -match 'the limit was changed') }
$tim14Lines = '#[ignore = "timing: run sequentially by the gate Q-22 (scripts/timing-gate.ps1)"]', 'fn view_changes_on_1000_records_meet_the_time_limit'
[IO.File]::WriteAllText($vs, $vsOrig.Replace(($tim14Lines -join "`n"), $tim14Lines[1]))
Test-Fn 'TIM-14' 'timing limits: a timing test that lost its #[ignore] (so it would run in the parallel suite) -> reported' { $p = @(Get-MfTimingLimitProblems -Root $timRoot); ($p.Count -eq 1) -and ($p[0] -match 'is not an #\[ignore\]d #\[test\]') }
[IO.File]::WriteAllText($vs, $vsOrig.Replace('fn view_changes_on_1000_records_meet_the_time_limit', 'fn view_changes_on_1000_records_renamed'))
Test-Fn 'TIM-15' 'timing limits: a renamed timing test -> reported' { $p = @(Get-MfTimingLimitProblems -Root $timRoot); ($p.Count -eq 1) -and ($p[0] -match 'view_changes_on_1000_records_meet_the_time_limit') }
Remove-Item -LiteralPath $vs -Force
Test-Fn 'TIM-16' 'timing limits: a missing test source file -> reported' { $p = @(Get-MfTimingLimitProblems -Root $timRoot); ($p.Count -eq 2) -and ($p[0] -match 'is missing') }
# DOC-09 (review R-10/R-11): the consistency guard of PROJECT_STATE.md must refuse exactly the defects the earlier docs gate did not see.
. (Join-Path $PSScriptRoot 'mf-docs-guard.ps1')
$goodState = "# S`n`n**Task 024 (x):** body.`n`n**Ostatnia aktualizacja:** 2026-12-08 (**Task 024 - x**)`n`n| Ostatnie zakończone zadanie | **Task 024** (x) |`n"
Test-Fn 'DG-1' 'docs guard: a consistent PROJECT_STATE sample -> no problem (positive control)' { @(Test-MfStateConsistency -Text $goodState).Count -eq 0 }
Test-Fn 'DG-2' 'docs guard: a paragraph spliced in the middle (a closed bold span followed by ", ...") -> reported' { $p = @(Test-MfStateConsistency -Text ($goodState + "**Task 023 (x):** , notatki, kolekcje`n")); ($p.Count -eq 1) -and ($p[0] -match 'stray punctuation') }
Test-Fn 'DG-3' 'docs guard: the status row still names the previous task -> reported' { $p = @(Test-MfStateConsistency -Text ($goodState -replace '\*\*Task 024\*\* \(x\)', '**Task 023** (x)')); ($p.Count -eq 1) -and ($p[0] -match 'names Task 023 but the last update names Task 024') }
Test-Fn 'DG-4' 'docs guard: empty text / missing update line / missing row -> reported, never "consistent"' { (@(Test-MfStateConsistency -Text '').Count -eq 1) -and (@(Test-MfStateConsistency -Text "# S`n| Ostatnie zakończone zadanie | **Task 1** |`n").Count -eq 1) -and (@(Test-MfStateConsistency -Text "# S`n**Ostatnia aktualizacja:** (**Task 1**)`n").Count -eq 1) }
Test-Fn 'DG-5' 'docs guard: an unbalanced bold marker in a line -> reported' { $p = @(Test-MfStateConsistency -Text ($goodState + "a **broken span`n")); ($p.Count -eq 1) -and ($p[0] -match 'odd number of bold markers') }
Test-Fn 'DG-6' 'docs guard: the paragraph of the task named in the last update was removed -> reported' { $p = @(Test-MfStateConsistency -Text ($goodState -replace '\*\*Task 024 \(x\):\*\* body\.', 'x')); ($p.Count -eq 1) -and ($p[0] -match 'no paragraph') }
# DOC-10 (Documentation Consolidation, D-232/D-237, ADR 0064): the integrity check must find a lost decision, a changed or missing archive fragment,
# a removed mandatory safeguard, a wrong index link and a broken numbering - each on the real tree text with ONE in-memory change (no file is written).
. (Join-Path $PSScriptRoot 'mf-docs-integrity.ps1')
$diDec = Get-MfDocText $Root 'docs/DECISIONS.md' @{}
$diKi = Get-MfDocText $Root 'docs/KNOWN_ISSUES.md' @{}
$diArch = Get-MfDocText $Root 'docs/archive/decisions/D-001-099.md' @{}
$diArchL = Get-MfDocText $Root 'docs/archive/issues/L-200-299.md' @{}
$diClaude = Get-MfDocText $Root 'CLAUDE.md' @{}
$diAgents = Get-MfDocText $Root 'AGENTS.md' @{}
$diMan = Get-MfDocText $Root 'docs/archive/manifest.json' @{}
$diOldState = Get-MfDocText $Root 'docs/archive/2026-12-11/PROJECT_STATE-to-2026-12-11.md' @{}
$diRow029 = @(($diDec -split "`n") | Where-Object { $_ -match '^\| D-029 \|' })[0]
$diL242 = @(($diKi -split "`n") | Where-Object { $_ -match '^\| L-242 \|' })[0]
$diL234 = @(($diKi -split "`n") | Where-Object { $_ -match '^\| L-234 \|' })[0]
$diEvRow = @(($diAgents -split "`n") | Where-Object { $_ -match '^\| Początek każdego zadania' })[0]
$diPubRow = @(($diAgents -split "`n") | Where-Object { $_ -match '^\| `git commit`, `git push`' })[0]
Test-Fn 'DI-1' 'docs integrity: the real tree -> no problem (positive control)' { @(Test-MfDocsIntegrity -Root $Root).Count -eq 0 } 'DOC-10'
Test-Fn 'DI-2' 'docs integrity: the index row of an archived decision (D-029) removed from DECISIONS.md -> lost identifier reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/DECISIONS.md' = $diDec.Replace($diRow029 + "`n", '') }); (($p -match 'D-029 is no longer defined').Count -eq 1) -and ($diRow029 -match 'pełna treść\]\(archive/') } 'DOC-10'
Test-Fn 'DI-3' 'docs integrity: one character of an archived row changed -> row hash and whole-file hash reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/archive/decisions/D-001-099.md' = $diArch.Replace('| D-029 |', '| D-029 | x') }); ($p.Count -eq 2) -and (($p -match 'archived row D-029 changed').Count -eq 1) -and (($p -match '^A2: archived document changed.*D-001-099').Count -eq 1) } 'DOC-10'
Test-Fn 'DI-4' 'docs integrity: an archive fragment file missing -> reported (whole file and every row it held)' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/archive/decisions/D-001-099.md' = $null }); ($p.Count -gt 2) -and (($p -match '^A2: archived document missing').Count -eq 1) -and (@($p | Where-Object { $_ -notmatch '^A3: archive file missing' -and $_ -notmatch '^A2: archived document missing' }).Count -eq 0) } 'DOC-10'
Test-Fn 'DI-5' 'docs integrity: a verbatim archived start document edited -> reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/archive/2026-12-11/PROJECT_STATE-to-2026-12-11.md' = $diOldState + 'x' }); ($p.Count -eq 1) -and ($p[0] -match 'A2: archived document changed') } 'DOC-10'
Test-Fn 'DI-6' 'docs integrity: the GitHub Actions ban removed from CLAUDE.md -> mandatory safeguard reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'CLAUDE.md' = $diClaude.Replace('ZAKAZ GitHub Actions', 'GitHub Actions') }); ($p.Count -eq 1) -and ($p[0] -match 'G-ACTIONS') } 'DOC-10'
Test-Fn 'DI-7' 'docs integrity: ONLY the EVIDENCE row deleted from the AGENTS.md 2a reading table (other EVIDENCE links stay) -> reported' { $t = $diAgents.Replace($diEvRow + "`n", ''); $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'AGENTS.md' = $t }); ($t -match '\(docs/procedures/EVIDENCE\.md\)') -and ($p.Count -eq 1) -and ($p[0] -match 'G-READ-EVID') } 'DOC-10'
Test-Fn 'DI-8' 'docs integrity: an identifier defined twice (L-242 duplicated) -> duplicate reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/KNOWN_ISSUES.md' = $diKi + "`n" + $diL242 + "`n" }); ($p.Count -eq 1) -and ($p[0] -match 'L-242 is defined 2 times') } 'DOC-10'
Test-Fn 'DI-9' 'docs integrity: manifest missing or not JSON -> reported, never "intact"' { (@(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/archive/manifest.json' = $null }).Count -eq 1) -and (@(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/archive/manifest.json' = '{ broken' }).Count -eq 1) } 'DOC-10'
Test-Fn 'DI-10' 'docs integrity: an index row that links to the wrong archive file -> reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/DECISIONS.md' = $diDec.Replace($diRow029, $diRow029.Replace('D-001-099.md', 'D-100-199.md')) }); ($p.Count -eq 1) -and ($p[0] -match 'A4: .*D-029') } 'DOC-10'
Test-Fn 'DI-11' 'docs integrity: a new decision that skips a number -> gap reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/DECISIONS.md' = $diDec + "`n| D-999 | x | x | — | 2026-12-11 | x |`n" }); ($p.Count -eq 1) -and ($p[0] -match 'numbering has gaps') } 'DOC-10'
Test-Fn 'DI-12' 'docs integrity: the microphone removed from the CLAUDE.md "never without separate authorisation" list -> reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'CLAUDE.md' = $diClaude.Replace('cudze lub prywatne okna, mikrofon, dźwięk systemu', 'cudze lub prywatne okna, dźwięk systemu') }); ($p.Count -eq 1) -and ($p[0] -match 'G-CAPTURE-NEVER') } 'DOC-10'
Test-Fn 'DI-13' 'docs integrity: an OPEN limitation (L-234) shortened to an index row without a recorded migration -> reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/KNOWN_ISSUES.md' = $diKi.Replace($diL234, '| L-234 | identity of a process tree [→ pełna treść](archive/issues/L-200-299.md) | otwarte |') }); ($p.Count -eq 1) -and ($p[0] -match '^A5: .*L-234') } 'DOC-10'
Test-Fn 'DI-14' 'docs integrity: a line added to an archive row file (no manifest row changed) -> whole-file hash reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/archive/issues/L-200-299.md' = $diArchL + "| L-299 | injected [link](nowhere.md) | x |`n" }); ($p.Count -eq 1) -and ($p[0] -match '^A2: archived document changed.*L-200-299') } 'DOC-10'
Test-Fn 'DI-15' 'docs integrity: a manifest path outside docs/archive/ (would silently exempt a live document from DOC-03) -> reported' { $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'docs/archive/manifest.json' = $diMan.Replace('"row_files": [', '"row_files": [ "docs/PROJECT_STATE.md",') }); (($p -match '^A1: manifest path outside docs/archive/: docs/PROJECT_STATE.md').Count -eq 1) } 'DOC-10'
Test-Fn 'DI-16' 'docs integrity: ONLY the PUBLICATION row deleted from the 2a reading table -> reported' { $t = $diAgents.Replace($diPubRow + "`n", ''); $p = @(Test-MfDocsIntegrity -Root $Root -Override @{ 'AGENTS.md' = $t }); ($t -match '\(docs/procedures/PUBLICATION\.md\)') -and ($p.Count -eq 1) -and ($p[0] -match 'G-READ-PUB') } 'DOC-10'
Test-Fn 'N29' 'test-name matcher: FAILED / ignored / longer-name / other-suffix lines never count as ok' {
    $o = "test a ... FAILED`ntest b ... ignored`ntest c_longer ... ok`ntest d::notmatching_d ... ok`n"
    (Get-MissingNamedTests $o @('a', 'b', 'c', 'd')).Count -eq 4
}
Test-Fn 'N30' 'test counter: output without any "test result: ok" yields zero (no false PASS)' { (Get-PassedTestCount "error: could not compile`n") -eq 0 }
Test-Fn 'N31' 'scenario coverage: missing scenario is detected, H10 rows cover H10 but not H10S' {
    $u = @(Get-UncoveredScenarios @('H10', 'H10S', 'TESTS') @('H10@1000ms#1', 'TESTS'))
    ($u.Count -eq 1) -and ($u[0] -eq 'H10S')
}
# Fake orchestrators run through the real Q-16: bound to a fake release binary inside the scratch copy.
$fakeBin = { param($c) New-Item -ItemType Directory -Force -Path (Join-Path $c 'target/release') | Out-Null; Set-Content -LiteralPath (Join-Path $c 'target/release/mf-harness.exe') -Value 'fake-binary-A' -Encoding ascii -NoNewline }
function New-FakeOrch([string]$c, [string]$ids, [int]$code, [string]$binMode) {
    & $fakeBin $c
    $h = (Get-FileHash -LiteralPath (Join-Path $c 'target/release/mf-harness.exe') -Algorithm SHA256).Hash
    if ($binMode -eq 'wrong') { $h = ('0' * 64) }
    $binJson = switch ($binMode) { 'none' { '[]' } default { "[{`"file`":`"mf-harness.exe`",`"sha256`":`"$h`"}]" } }
    $rowsJson = (($ids -split ',' | Where-Object { $_ } | ForEach-Object { "{`"id`":`"$_`",`"status`":`"PASS`"}" }) -join ',')
    $script = 'param([string]$ResultsFile, [string]$Scenarios)' + "`n" + 'New-Item -ItemType Directory -Force -Path (Join-Path $PSScriptRoot ''../perf-results/p010'') | Out-Null' + "`n" +
    '$j = ''{"environment":{"binaries":' + $binJson + '},"results":[' + $rowsJson + ']}''' + "`n" +
    'Set-Content -LiteralPath (Join-Path $PSScriptRoot "../perf-results/p010/$ResultsFile") -Value $j' + "`n" + "exit $code"
    Set-Content -LiteralPath (Join-Path $c 'scripts/run-p010-measurements.ps1') -Value $script -Encoding utf8
}
Test-Case 'N32' 'Q-16: orchestrator result recorded for DIFFERENT binaries than the current ones' 'Q-16' 'FAIL' 1 { param($c) New-FakeOrch $c 'TESTS' 0 'wrong' } @('-Mode', 'measure', '-Only', 'Q-16', '-Scenarios', 'TESTS')
Test-Case 'N33' 'Q-16: orchestrator result records no binaries at all' 'Q-16' 'FAIL' 1 { param($c) New-FakeOrch $c 'TESTS' 0 'none' } @('-Mode', 'measure', '-Only', 'Q-16', '-Scenarios', 'TESTS')
Test-Case 'N34' 'Q-16: requested scenario H10S has no result row although the orchestrator exits 0' 'Q-16' 'FAIL' 1 { param($c) New-FakeOrch $c 'TESTS' 0 'ok' } @('-Mode', 'measure', '-Only', 'Q-16', '-Scenarios', 'H10S,TESTS')
Test-Case 'N35' 'Q-16: non-zero orchestrator exit 1 (a FAIL) is propagated' 'Q-16' 'FAIL' 1 { param($c) New-FakeOrch $c 'H10S,TESTS' 1 'ok' } @('-Mode', 'measure', '-Only', 'Q-16', '-Scenarios', 'H10S,TESTS')
Test-Case 'N36' 'Q-16: orchestrator exit 2 (BLOCKED / NOT RUN) is propagated as BLOCKED, exit 2' 'Q-16' 'BLOCKED' 2 { param($c) New-FakeOrch $c 'H10S,TESTS' 2 'ok' } @('-Mode', 'measure', '-Only', 'Q-16', '-Scenarios', 'H10S,TESTS')
Test-Case 'N37' 'Q-16 positive control: complete, bound result with exit 0 passes' 'Q-16' 'PASS' 0 { param($c) New-FakeOrch $c 'H10S,TESTS' 0 'ok' } @('-Mode', 'measure', '-Only', 'Q-16', '-Scenarios', 'H10S,TESTS')
if (Test-Path -LiteralPath (Join-Path $Root 'target/release/mf-harness.exe')) {
    $td = Join-Path $work 'orch-unknown'; New-Item -ItemType Directory -Force -Path $td | Out-Null
    Test-Cmd 'N38' 'real orchestrator: an unknown scenario name yields NOT RUN and exit 2 (no false PASS)' { & pwsh -NoProfile -File (Join-Path $Root 'scripts/run-p010-measurements.ps1') -Scenarios 'BOGUS' -SkipBuild -OutDir $td -ResultsFile 'r.json' } { param($c, $o) ($c -eq 2) -and ($o -match 'NOT RUN') -and ((Get-Content -LiteralPath (Join-Path $td 'r.json') -Raw) -match 'NOT RUN') }
}

# ---------- Task 005: measurement manifest (traceability of results to sources, configuration, scripts, binaries) ----------
$mf = Join-Path $Root 'scripts/measure-manifest.ps1'
$fixtureBins = @('mf-harness.exe', 'mf-target.exe', 'mf-source.exe', 'mf-capture.exe', 'mf-worker.exe', 'mf-supervisor.exe')
function New-ManifestFixture([string]$name, [string[]]$bins = $fixtureBins) {
    $dir = Join-Path $work "fx-$name"
    if (-not $dir.StartsWith($work + [IO.Path]::DirectorySeparatorChar)) { throw 'unsafe fixture dir' }
    if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
    foreach ($p in 'poc/a/src', 'crates/b/src', 'scripts', 'target/release', 'docs') { New-Item -ItemType Directory -Force -Path (Join-Path $dir $p) | Out-Null }
    Set-Content -LiteralPath (Join-Path $dir 'poc/a/src/lib.rs') -Value 'pub fn a() {}'
    Set-Content -LiteralPath (Join-Path $dir 'poc/a/Cargo.toml') -Value '[package]'
    Set-Content -LiteralPath (Join-Path $dir 'crates/b/src/lib.rs') -Value 'pub fn b() {}'
    Set-Content -LiteralPath (Join-Path $dir 'crates/b/Cargo.toml') -Value '[package]'
    foreach ($f in 'Cargo.lock', 'Cargo.toml', 'rust-toolchain.toml') { Set-Content -LiteralPath (Join-Path $dir $f) -Value "fixture $f" }
    foreach ($s in 'run-task005.ps1', 'run-p010-measurements.ps1', 'measure-lib.ps1', 'measure-manifest.ps1', 'quality.ps1') { Set-Content -LiteralPath (Join-Path $dir "scripts/$s") -Value "# $s" }
    foreach ($b in $bins) { Set-Content -LiteralPath (Join-Path $dir "target/release/$b") -Value "binary $b" }
    Set-Content -LiteralPath (Join-Path $dir 'docs/report.md') -Value 'report text'
    $dir
}
function Invoke-Manifest([string]$action, [string]$dir) {
    $o = & pwsh -NoProfile -File $mf -Action $action -Path (Join-Path $dir 'm.json') -Root $dir -NoEnvironment 2>&1 | Out-String
    @{ Code = $LASTEXITCODE; Out = $o }
}
function Test-Manifest([string]$id, [string]$desc, [int]$expectExit, [scriptblock]$mutate, [string]$when = 'afterCreate') {
    $dir = New-ManifestFixture $id
    try {
        if ($when -eq 'beforeCreate') { & $mutate $dir }
        $c = Invoke-Manifest 'Create' $dir
        if ($when -eq 'beforeCreate') { $r = $c }
        elseif ($c.Code -ne 0) { $r = @{ Code = -9; Out = "precondition failed: Create returned $($c.Code): $($c.Out)" } }   # a vacuous pass is not a pass
        else { & $mutate $dir; $r = Invoke-Manifest 'Verify' $dir }
        $ok = $r.Code -eq $expectExit
        Add-MfGateRow ([pscustomobject]@{ id = $id; defect = $desc; check = 'measure-manifest'; expected = "exit $expectExit"; observed = "exit $($r.Code)"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }) })
        Write-Host ('[{0}] {1,-4} {2} -> exit {3} (expected {4})' -f $id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $desc, $r.Code, $expectExit)
        if (-not $ok) { Write-Host ($r.Out -split "`r?`n" | Select-Object -Last 8 | Out-String) }
    } finally { if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue } }
}
Test-Manifest 'N39' 'manifest positive control: nothing changed, only a Markdown report was edited -> PASS' 0 { param($d) Add-Content -LiteralPath (Join-Path $d 'docs/report.md') -Value 'edited after the measurement' }
Test-Manifest 'N40' 'an executed binary was rebuilt/changed after the measurement' 1 { param($d) Add-Content -LiteralPath (Join-Path $d 'target/release/mf-worker.exe') -Value 'rebuilt' }
Test-Manifest 'N41' 'a build-relevant source file changed after the measurement' 1 { param($d) Add-Content -LiteralPath (Join-Path $d 'poc/a/src/lib.rs') -Value '// edit' }
Test-Manifest 'N42' 'a new source file appeared after the measurement' 1 { param($d) Set-Content -LiteralPath (Join-Path $d 'poc/a/src/extra.rs') -Value 'pub fn b() {}' }
Test-Manifest 'N43' 'Cargo.lock changed after the measurement' 1 { param($d) Add-Content -LiteralPath (Join-Path $d 'Cargo.lock') -Value 'changed' }
Test-Manifest 'N44' 'the acceptance-criteria script changed after the measurement' 1 { param($d) Add-Content -LiteralPath (Join-Path $d 'scripts/run-task005.ps1') -Value '# criteria weakened' }
Test-Manifest 'N45' 'toolchain configuration changed after the measurement' 1 { param($d) Add-Content -LiteralPath (Join-Path $d 'rust-toolchain.toml') -Value 'channel = "other"' }
Test-Manifest 'N46' 'an executed binary was removed after the measurement' 1 { param($d) Remove-Item -LiteralPath (Join-Path $d 'target/release/mf-supervisor.exe') }
Test-Manifest 'N47' 'Create refuses when a required binary (supervisor) is missing' 2 { param($d) Remove-Item -LiteralPath (Join-Path $d 'target/release/mf-supervisor.exe') } 'beforeCreate'
Test-Manifest 'N48' 'a manifest that does not list a required component is incomplete (exit 2, not a pass)' 2 {
    param($d)
    $p = Join-Path $d 'm.json'; $m = Get-Content -LiteralPath $p -Raw | ConvertFrom-Json
    $m.binaries = @($m.binaries | Where-Object { $_.path -ne 'mf-worker.exe' })
    $m | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $p -Encoding utf8
}
Test-Manifest 'N49' 'an unreadable manifest is BLOCKED (exit 2), not a pass' 2 { param($d) Set-Content -LiteralPath (Join-Path $d 'm.json') -Value '{ not json' }
# Through the real gate: Q-18 needs a manifest in measure mode, and a changed file after the manifest fails it.
Test-Case 'N50' 'Q-18: no manifest given in measure mode (measurement cannot be attributed)' 'Q-18' 'BLOCKED' 2 { param($c) } @('-Mode', 'measure', '-Only', 'Q-18')
$q18 = {
    param($c, [bool]$mutate)
    New-Item -ItemType Directory -Force -Path (Join-Path $c 'target/release') | Out-Null
    foreach ($b in $fixtureBins) { Set-Content -LiteralPath (Join-Path $c "target/release/$b") -Value "binary $b" }
    & pwsh -NoProfile -File (Join-Path $c 'scripts/measure-manifest.ps1') -Action Create -Path (Join-Path $c 'm.json') -Root $c -NoEnvironment | Out-Null
    if ($mutate) { Add-Content -LiteralPath (Join-Path $c 'poc/toolchain-smoke/src/lib.rs') -Value '// changed after the measurement' }
}
Test-Case 'N51' 'Q-18 positive control: manifest matches the files' 'Q-18' 'PASS' 0 { param($c) & $q18 $c $false } @('-Mode', 'measure', '-Only', 'Q-18', '-ManifestPath', 'm.json')
Test-Case 'N52' 'Q-18: a source changed after the manifest was written' 'Q-18' 'FAIL' 1 { param($c) & $q18 $c $true } @('-Mode', 'measure', '-Only', 'Q-18', '-ManifestPath', 'm.json')

# ---------- Task 028: HEAD handling of manifest Verify (-AllowAncestorHead; the exact check stays the default) ----------
function Test-ManifestHead([string]$id, [string]$desc, [int]$expectExit, [string]$scenario, [bool]$allow) {
    $dir = New-ManifestFixture $id
    try {
        $g = { param([string[]]$a) & git -C $dir -c user.name=gate-test -c user.email=gate-test@invalid -c commit.gpgsign=false -c core.autocrlf=false @a 2>&1 | Out-Null }
        & $g @('init', '-q'); & $g @('add', '-A'); & $g @('commit', '-q', '-m', 'one')
        $c = Invoke-Manifest 'Create' $dir
        if ($c.Code -ne 0) { $r = @{ Code = -9; Out = "precondition failed: Create returned $($c.Code): $($c.Out)" } }
        else {
            switch ($scenario) {
                'descendant-same-content' { & $g @('commit', '-q', '--allow-empty', '-m', 'two') }
                'descendant-changed-source' { Add-Content -LiteralPath (Join-Path $dir 'poc/a/src/lib.rs') -Value '// edit'; & $g @('add', '-A'); & $g @('commit', '-q', '-m', 'two') }
                'sibling-branch' { & $g @('checkout', '-q', '--orphan', 'unrelated'); & $g @('add', '-A'); & $g @('commit', '-q', '-m', 'unrelated history, same content') }
                'unknown-head' {
                    $p = Join-Path $dir 'm.json'; $m = Get-Content -LiteralPath $p -Raw | ConvertFrom-Json
                    $m.git.head = '0123456789abcdef0123456789abcdef01234567'
                    $m | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $p -Encoding utf8
                }
            }
            $va = @('-NoProfile', '-File', $mf, '-Action', 'Verify', '-Path', (Join-Path $dir 'm.json'), '-Root', $dir, '-NoEnvironment')
            if ($allow) { $va += '-AllowAncestorHead' }
            $o = & pwsh @va 2>&1 | Out-String
            $r = @{ Code = $LASTEXITCODE; Out = $o }
        }
        $ok = $r.Code -eq $expectExit
        Add-MfGateRow ([pscustomobject]@{ id = $id; defect = $desc; check = 'measure-manifest'; expected = "exit $expectExit"; observed = "exit $($r.Code)"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }) })
        Write-Host ('[{0}] {1,-4} {2} -> exit {3} (expected {4})' -f $id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $desc, $r.Code, $expectExit)
        if (-not $ok) { Write-Host ($r.Out -split "`r?`n" | Select-Object -Last 8 | Out-String) }
    } finally { if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue } }
}
if (Get-Command git -ErrorAction SilentlyContinue) {
    Test-ManifestHead 'N83' 'manifest HEAD: a later commit with identical content FAILS in the default (exact) mode' 1 'descendant-same-content' $false
    Test-ManifestHead 'N84' 'manifest HEAD positive control: a descendant HEAD with identical content passes with -AllowAncestorHead' 0 'descendant-same-content' $true
    Test-ManifestHead 'N85' 'manifest HEAD: a descendant HEAD with a CHANGED source fails even with -AllowAncestorHead' 1 'descendant-changed-source' $true
    Test-ManifestHead 'N86' 'manifest HEAD: a HEAD of an unrelated history (not a descendant) fails even with -AllowAncestorHead' 1 'sibling-branch' $true
    Test-ManifestHead 'N87' 'manifest HEAD: a recorded HEAD that is not a commit of this repository fails even with -AllowAncestorHead' 1 'unknown-head' $true
}

# ---------- Task 007: extension manifest (P01-D) and static script checks ----------
function Test-Script([string]$id, [string]$what, [string]$checkLabel, [int]$expectExit, [scriptblock]$body) {
    try { $o = & $body 2>&1 | Out-String; $c = $LASTEXITCODE } catch { $o = "EXCEPTION $($_.Exception.Message)"; $c = -1 }
    $ok = ($c -eq $expectExit)
    Add-MfGateRow ([pscustomobject]@{ id = $id; defect = $what; check = $checkLabel; expected = "exit $expectExit"; observed = "exit $c"; result = $(if ($ok) { 'PASS' } else { 'FAIL' }) })
    Write-Host ('[{0}] {1,-4} {2} -> exit {3} (expected {4})' -f $id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $what, $c, $expectExit)
    if (-not $ok) { Write-Host ($o -split "`r?`n" | Select-Object -Last 8 | Out-String) }
}
$extScript = Join-Path $Root 'scripts/measure-manifest-ext.ps1'
$chkScript = Join-Path $Root 'scripts/check-ps-scripts.ps1'
$tx = Join-Path $work '_task007'; New-Item -ItemType Directory -Force -Path $tx | Out-Null
$extOk = (Test-Path -LiteralPath (Join-Path $Root 'target/release/mf-encode.exe')) -and (Test-Path -LiteralPath (Join-Path $Root 'target/release/mf-encode-dgpu.exe')) -and (Test-Path -LiteralPath (Join-Path $Root 'target/release/mf-capture.exe'))
Test-Script 'N53' 'ext manifest: file missing is BLOCKED (exit 2), not a pass' 'manifest-ext' 2 { & pwsh -NoProfile -File $extScript -Action Verify -Path (Join-Path $tx 'does-not-exist.json') }
Set-Content -LiteralPath (Join-Path $tx 'bad.json') -Value '{ not json' -Encoding utf8
Test-Script 'N54' 'ext manifest: unreadable file is BLOCKED (exit 2)' 'manifest-ext' 2 { & pwsh -NoProfile -File $extScript -Action Verify -Path (Join-Path $tx 'bad.json') }
Set-Content -LiteralPath (Join-Path $tx 'empty.json') -Value '{"keys":[]}' -Encoding utf8
Test-Script 'N55' 'ext manifest: a manifest without any recorded fact is incomplete (exit 2)' 'manifest-ext' 2 { & pwsh -NoProfile -File $extScript -Action Verify -Path (Join-Path $tx 'empty.json') }
if ($extOk) {
    $extGood = Join-Path $tx 'ext-good.json'
    Test-Script 'N56' 'ext manifest positive control: Create then Verify on unchanged system -> exit 0' 'manifest-ext' 0 { & pwsh -NoProfile -File $extScript -Action Create -Path $extGood | Out-Null; & pwsh -NoProfile -File $extScript -Action Verify -Path $extGood }
    $mutateExt = {
        param([string]$prefix, [string]$name)
        $j = Get-Content -LiteralPath $extGood -Raw | ConvertFrom-Json
        $keys = @($j.keys); $i = 0; for (; $i -lt $keys.Count; $i++) { if ($keys[$i].StartsWith($prefix)) { break } }
        $keys[$i] = $keys[$i] + 'X'; $j.keys = $keys
        $f = Join-Path $tx $name; $j | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $f -Encoding utf8; $f
    }
    $fDriver = & $mutateExt 'driver:' 'ext-driver.json'; $fAdapter = & $mutateExt 'adapter:' 'ext-adapter.json'; $fLib = & $mutateExt 'lib:' 'ext-lib.json'; $fMod = & $mutateExt 'nvmod:' 'ext-mod.json'
    Test-Script 'N57' 'ext manifest: GPU driver version changed after the measurement -> exit 1' 'manifest-ext' 1 { & pwsh -NoProfile -File $extScript -Action Verify -Path $fDriver }
    Test-Script 'N58' 'ext manifest: adapter LUID/identity changed (reboot or other GPU) -> exit 1' 'manifest-ext' 1 { & pwsh -NoProfile -File $extScript -Action Verify -Path $fAdapter }
    Test-Script 'N59' 'ext manifest: vendor library hash changed -> exit 1' 'manifest-ext' 1 { & pwsh -NoProfile -File $extScript -Action Verify -Path $fLib }
    Test-Script 'N60' 'ext manifest: loaded encoder module hash changed -> exit 1' 'manifest-ext' 1 { & pwsh -NoProfile -File $extScript -Action Verify -Path $fMod }
} else { Add-MfGateRow ([pscustomobject]@{ id = 'N56'; defect = 'ext manifest positive/mutation cases'; check = 'manifest-ext'; expected = 'run'; observed = 'NOT RUN: release binaries missing'; result = 'NOT RUN' }); Write-Host '[N56] NOT RUN release binaries missing' }
function New-PsFixture([string]$name, [string]$text) { $f = Join-Path $tx $name; Set-Content -LiteralPath $f -Value $text -Encoding utf8; $f }
$fClean = New-PsFixture 'clean.ps1' "function Get-MfOne([string]`$Alpha) { `$Alpha }`nGet-MfOne -Alpha 1`n"
$fCase = New-PsFixture 'case.ps1' "`$p = 1`n`$P = 2`n"
$fKill1 = New-PsFixture 'kill1.ps1' "Get-Process -Name foo -ErrorAction SilentlyContinue | Stop-Process -Force`n"
$fKill2 = New-PsFixture 'kill2.ps1' "Stop-Process -Name foo -Force`n"
$fUndef = New-PsFixture 'undef.ps1' "Get-MfMissing 1`n"
$fParam = New-PsFixture 'param.ps1' "function Get-MfOne([string]`$Alpha) { `$Alpha }`nGet-MfOne -Beta 1`n"
$fBroken = New-PsFixture 'broken.ps1' "function ( {`n"
Test-Script 'N61' 'script check positive control: a clean script passes (exit 0)' 'check-ps-scripts' 0 { & pwsh -NoProfile -File $chkScript -Path $fClean }
Test-Script 'N62' 'script check: variables differing only by case ($p / $P) are a finding (exit 1)' 'check-ps-scripts' 1 { & pwsh -NoProfile -File $chkScript -Path $fCase }
Test-Script 'N63' 'script check: Get-Process -Name ... | Stop-Process (kill by name) is a finding (exit 1)' 'check-ps-scripts' 1 { & pwsh -NoProfile -File $chkScript -Path $fKill1 }
Test-Script 'N64' 'script check: Stop-Process -Name (kill by name) is a finding (exit 1)' 'check-ps-scripts' 1 { & pwsh -NoProfile -File $chkScript -Path $fKill2 }
Test-Script 'N65' 'script check: call of an undefined project function is a finding (exit 1)' 'check-ps-scripts' 1 { & pwsh -NoProfile -File $chkScript -Path $fUndef }
Test-Script 'N66' 'script check: named parameter that the project function does not have is a finding (exit 1)' 'check-ps-scripts' 1 { & pwsh -NoProfile -File $chkScript -Path $fParam }
Test-Script 'N67' 'script check: a script that does not parse is BLOCKED (exit 2), not a pass' 'check-ps-scripts' 2 { & pwsh -NoProfile -File $chkScript -Path $fBroken }
Test-Script 'N68' 'script check: historical (frozen) scripts may keep R4 only as a NOTE when explicitly allowed (exit 0)' 'check-ps-scripts' 0 { & pwsh -NoProfile -File $chkScript -Path $fKill1 -AllowRules R4 }

# ---------- Task 009: no remote automation in the tree (Q-20) ----------
Test-Case 'N75' 'a GitHub Actions workflow file appears in the tree' 'Q-20' 'FAIL' 1 { param($c) New-Item -ItemType Directory -Force -Path (Join-Path $c '.github/workflows') | Out-Null; Set-Content -LiteralPath (Join-Path $c '.github/workflows/ci.yml') -Value 'name: ci' } @('-Only', 'Q-20')
Test-Case 'N76' 'a configuration of an external CI service appears in the tree' 'Q-20' 'FAIL' 1 { param($c) Set-Content -LiteralPath (Join-Path $c '.gitlab-ci.yml') -Value 'stages: [build]' } @('-Only', 'Q-20')
Test-Case 'N77' 'an update-bot configuration appears in the tree' 'Q-20' 'FAIL' 1 { param($c) New-Item -ItemType Directory -Force -Path (Join-Path $c '.github') | Out-Null; Set-Content -LiteralPath (Join-Path $c '.github/dependabot.yml') -Value 'version: 2' } @('-Only', 'Q-20')

# ---------- Task 009 / Phase 02-A: product crates under crates/ are covered by the gates ----------
Test-Manifest 'N78' 'a source file under crates/ changed after the measurement' 1 { param($d) Add-Content -LiteralPath (Join-Path $d 'crates/b/src/lib.rs') -Value '// edit' }
Test-Manifest 'N79' 'a new source file under crates/ appeared after the measurement' 1 { param($d) Set-Content -LiteralPath (Join-Path $d 'crates/b/src/extra.rs') -Value 'pub fn c() {}' }
Test-Manifest 'N80' 'a Cargo.toml under crates/ changed after the measurement' 1 { param($d) Add-Content -LiteralPath (Join-Path $d 'crates/b/Cargo.toml') -Value 'edition = "2021"' }
Test-Case 'N81' 'unsafe block without a SAFETY comment under crates/' 'Q-11' 'FAIL' 1 { param($c) Append $c 'crates/library/src/paths.rs' "pub fn evil() -> u32 {`n    unsafe { core::mem::zeroed() }`n}" } @('-Only', 'Q-11')
Test-Case 'N82' 'the SQLite dependency (rusqlite) missing from the register' 'Q-12' 'FAIL' 1 { param($c) $p = Join-Path $c 'docs/DEPENDENCIES.md'; Set-Content -LiteralPath $p -Value ((Get-Content -LiteralPath $p) | Where-Object { $_ -notmatch '^\|\s*`?rusqlite`?\s*\|' }) -Encoding utf8 } @('-Only', 'Q-12')

# ---------- report ----------
if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $OutJson) | Out-Null
$gateTotal = [math]::Round($gateRunClock.Elapsed.TotalSeconds, 1)
$gateTop = Get-MfGateTopCases $rows.ToArray() 10
[pscustomobject]@{ generated = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); cases = $rows
    timing = [pscustomobject]@{ total_seconds = $gateTotal; limit_seconds = $gateLimitSeconds; estimate_seconds = $(if ($gateEstimate) { $gateEstimate.total_seconds } else { $null }); top = @($gateTop | ForEach-Object { [pscustomobject]@{ id = $_.id; seconds = $_.seconds } }) } } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $OutJson -Encoding utf8
try { Add-MfGateTimingRecord $gateTimingHistory $rows.ToArray() $gateTotal $CommitDelta $gateLimitSeconds } catch { Write-Host "GATE-TIMING: history not written ($($_.Exception.Message)); informational only, the result is unchanged" }
Write-Host ("GATE-TIMING: run took {0} s ({1} cases); most expensive: {2}" -f $gateTotal, $rows.Count, (($gateTop | ForEach-Object { '{0} {1} s' -f $_.id, $_.seconds }) -join ', '))
$bad = @($rows | Where-Object result -ne 'PASS').Count
Write-Host ("NEGATIVE TESTS: {0} cases, {1} not as expected. Details: {2}" -f $rows.Count, $bad, $OutJson)
if ($bad -gt 0) { exit 1 }
exit 0
