# Shared helpers for the quality-evidence <-> publication binding (Task 024, L-168). Dot-source only; defines functions, runs nothing.
#
# Why this file exists: until Task 024 quality.ps1 obtained the tree content hash by running
#   check-publication.ps1 -Action ContentHash -Root <root>
# and stored WHATEVER that printed. Since commit 9be9442 the checker refuses an explicit -Root (a test-only override) outside MF_PUB_TEST=1 and prints a
# REFUSED sentence instead of a hash, so for commits 16..20 `content_hash_start` and `content_hash_end` were the same REFUSED sentence and "the tree is
# identical" was trivially true (L-168). The rules below make that class of defect impossible:
#   - one mechanism (the checker's ContentHash action) and ONE validator (exit code 0, exactly one output item, exactly 64 upper-case hex characters);
#   - -Root is passed to the checker ONLY when the repository differs from the checker's own repository (a foreign scratch tree), never in the
#     normal case, and then the checker's own test-only guard applies (nothing here sets MF_PUB_TEST);
#   - the evidence record has a versioned schema with mandatory, typed fields; a missing numeric field is a defect, never zero.
# (No Set-StrictMode here: a dot-sourced file would change the strictness of its caller.)

$script:MfEvidenceSchema = 2

function Test-MfSha256Hex([object]$Value) {
    # exactly one string of exactly 64 UPPER-CASE hexadecimal characters (the checker prints X2 digits); anything else is not a hash
    ($Value -is [string]) -and ($Value -cmatch '^[0-9A-F]{64}$')
}

function ConvertTo-MfSingleHash {
    # Validates the captured result of a ContentHash/CommitHash process: exit code first, then "exactly one item that is a hash".
    param([AllowNull()][object[]]$Output, [int]$ExitCode, [string]$Source = 'ContentHash')
    $items = @($Output)
    $shown = (@($items | ForEach-Object { "$_" } | Select-Object -First 3) -join ' | ')
    if ($shown.Length -gt 200) { $shown = $shown.Substring(0, 200) }
    if ($ExitCode -ne 0) { throw "$Source exited with code $ExitCode (output: $shown)" }
    if ($items.Count -ne 1) { throw "$Source printed $($items.Count) output items, expected exactly one hash (output: $shown)" }
    $one = $items[0]
    if ($one -isnot [string]) { throw "$Source printed a $($one.GetType().Name), not a string hash (stderr or an error record in the output)" }
    if (-not (Test-MfSha256Hex $one)) { throw "$Source printed '$($one.Substring(0, [Math]::Min(80, $one.Length)))', which is not a 64-character SHA-256" }
    $one
}

function Get-MfRepoRootOfScript([string]$CheckerPath) { (Resolve-Path -LiteralPath (Join-Path (Split-Path -Parent (Resolve-Path -LiteralPath $CheckerPath).Path) '..')).Path }

function Get-MfContentHashViaChecker {
    # Returns the validated content hash of all non-ignored files of $Root (or the hash of the HEAD commit tree), or THROWS.
    # The exit code is read immediately after the process ends.
    param([Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$CheckerPath, [ValidateSet('ContentHash', 'CommitHash')][string]$Action = 'ContentHash')
    $own = Get-MfRepoRootOfScript $CheckerPath
    $want = (Resolve-Path -LiteralPath $Root).Path
    $cliArgs = @('-NoProfile', '-File', $CheckerPath, '-Action', $Action)
    if (-not [string]::Equals($own.TrimEnd('\'), $want.TrimEnd('\'), [StringComparison]::OrdinalIgnoreCase)) { $cliArgs += @('-Root', $want) }   # foreign tree: the checker decides whether the override is allowed
    $out = @(& pwsh @cliArgs 2>&1)
    $code = $LASTEXITCODE
    ConvertTo-MfSingleHash -Output $out -ExitCode $code -Source "check-publication.ps1 -Action $Action"
}

function New-MfEvidenceRecord {
    # The ONE writer of the quality-evidence record (quality.ps1 and the tests use this function): typed fields, schema 2.
    param([string]$Mode, [bool]$Strict, [int]$ExitCode, [int]$Pass, [int]$Fail, [int]$Blocked, [int]$NotRun, [int]$Na,
        [string]$HashStart, [string]$HashEnd, [string[]]$Only = @(), [string[]]$Skip = @(), [int]$CommitDelta = 0, [string]$Integrity = 'ok', [string]$Head = '', [object[]]$Checks = @())
    [ordered]@{ schema = $script:MfEvidenceSchema; mode = $Mode; strict = $Strict; finished = (Get-Date).ToString('o'); exit_code = $ExitCode
        pass = $Pass; fail = $Fail; blocked = $Blocked; not_run = $NotRun; na = $Na
        content_hash_start = $HashStart; content_hash_end = $HashEnd; only = @($Only); skip = @($Skip); commit_delta = $CommitDelta
        integrity = $Integrity; head = $Head; checks = @($Checks) }
}

function Save-MfEvidenceRecord {
    # complete record or no record: written to a temporary file in the same folder, then moved over the target
    param([Parameter(Mandatory)][object]$Record, [Parameter(Mandatory)][string]$Path)
    $dir = Split-Path -Parent $Path
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    $tmp = "$Path.tmp-$PID"
    ($Record | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath $tmp -Encoding utf8
    Move-Item -LiteralPath $tmp -Destination $Path -Force
}

$script:MfEvidenceRequired = [ordered]@{
    schema = 'int'; mode = 'string'; strict = 'bool'; finished = 'datetime'; exit_code = 'int'
    pass = 'int'; fail = 'int'; blocked = 'int'; not_run = 'int'; na = 'int'
    content_hash_start = 'hash'; content_hash_end = 'hash'; only = 'array'; skip = 'array'; commit_delta = 'int'
}

function Test-MfEvidenceRecord {
    # Returns the problems (no output = structurally valid). Never treats a missing field as 0/false/empty.
    param([AllowNull()][object]$Record)
    if ($null -eq $Record -or $Record -isnot [pscustomobject]) { 'record is missing or not an object'; return }
    $names = @($Record.PSObject.Properties.Name)
    foreach ($k in $script:MfEvidenceRequired.Keys) {
        if ($names -notcontains $k) { "missing field '$k'"; continue }
        $v = $Record.$k
        switch ($script:MfEvidenceRequired[$k]) {
            'int' { if (-not (($v -is [int]) -or ($v -is [long]))) { "field '$k' is not an integer" } elseif ($v -lt 0) { "field '$k' is negative" } }
            'string' { if (($v -isnot [string]) -or [string]::IsNullOrWhiteSpace($v)) { "field '$k' is not a non-empty string" } }
            'bool' { if ($v -isnot [bool]) { "field '$k' is not a boolean" } }
            'datetime' { $dt = [datetime]::MinValue; if ($v -isnot [datetime] -and (($v -isnot [string]) -or -not [datetime]::TryParse($v, [ref]$dt))) { "field '$k' is not a date-time" } }
            'hash' { if (-not (Test-MfSha256Hex $v)) { "field '$k' is not a 64-character SHA-256 ($(if ($v -is [string]) { "'" + $v.Substring(0, [Math]::Min(40, $v.Length)) + "'" } else { 'not a string' }))" } }
            'array' { if ($v -isnot [array]) { "field '$k' is not an array" } }
        }
    }
    if ($names -contains 'schema' -and (($Record.schema -is [int]) -or ($Record.schema -is [long])) -and $Record.schema -ne $script:MfEvidenceSchema) { "schema $($Record.schema) is not the current schema $($script:MfEvidenceSchema)" }
}

function Test-MfEvidenceAcceptable {
    # Structure + meaning: a FULL, STRICT, complete, passing run whose tree did not change during the run. Returns the problems (no output = acceptable).
    param([AllowNull()][object]$Record)
    $structural = @(Test-MfEvidenceRecord $Record)
    if ($structural.Count -gt 0) { $structural; return }
    if ($Record.mode -ne 'full') { "mode is '$($Record.mode)', not 'full'" }
    if ($Record.strict -ne $true) { 'the run was not -Strict' }
    if ($Record.exit_code -ne 0) { "exit_code is $($Record.exit_code)" }
    if ($Record.fail -ne 0 -or $Record.blocked -ne 0 -or $Record.not_run -ne 0) { "fail=$($Record.fail) blocked=$($Record.blocked) not_run=$($Record.not_run)" }
    if ($Record.pass -lt 1) { 'no check passed' }
    if (@($Record.only).Count -ne 0) { 'the run was restricted with -Only (partial evidence)' }
    if (@($Record.skip).Count -ne 0) { 'the run skipped checks with -Skip (partial evidence)' }
    if ($Record.content_hash_start -cne $Record.content_hash_end) { 'the tree changed while the gate was running (start hash differs from end hash)' }
}
