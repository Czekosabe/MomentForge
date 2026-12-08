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
    # exactly one string of exactly 64 UPPER-CASE hexadecimal characters (the checker prints X2 digits); anything else is not a hash.
    # \A...\z (not ^...$): in .NET $ also matches before a TRAILING line feed, so '<64 hex>\n' would have been accepted (review finding R-04, Task 024 remediation)
    ($Value -is [string]) -and ($Value -cmatch '\A[0-9A-F]{64}\z')
}

function ConvertTo-MfSingleHash {
    # Validates the captured result of a ContentHash/CommitHash process: exit code first, then "exactly one item that is a hash".
    param([AllowNull()][object[]]$Output, [int]$ExitCode, [string]$Source = 'ContentHash')
    $items = @($Output)
    $shown = (@($items | ForEach-Object { "$_" } | Select-Object -First 3) -join ' | ')
    if ($shown.Length -gt 200) { $shown = $shown.Substring(0, 200) }
    if ($ExitCode -ne 0) { throw "$Source exited with code $ExitCode (output: $shown)" }   # GUARD:hash_exit
    if ($items.Count -ne 1) { throw "$Source printed $($items.Count) output items, expected exactly one hash (output: $shown)" }   # GUARD:hash_count
    $one = $items[0]
    if ($one -isnot [string]) { throw "$Source printed a $($one.GetType().Name), not a string hash (stderr or an error record in the output)" }   # GUARD:hash_type
    if (-not (Test-MfSha256Hex $one)) { throw "$Source printed '$($one.Substring(0, [Math]::Min(80, $one.Length)))', which is not a 64-character SHA-256" }   # GUARD:hash_format
    $one
}

# The checks a FULL -Strict run must have executed and PASSED (quality.ps1 ids). Q-16 and Q-18 are N/A in mode full (measurement modes), Q-15 does not exist, Q-21 is a
# precheck that is not a result row. A gate that is renamed or removed must be changed HERE on purpose: evidence without these rows is not full evidence.
$script:MfRequiredChecks = @('Q-00', 'Q-01', 'Q-02', 'Q-03', 'Q-04', 'Q-05', 'Q-06', 'Q-07', 'Q-08', 'Q-09', 'Q-10', 'Q-11', 'Q-12', 'Q-13', 'Q-14', 'Q-17', 'Q-19', 'Q-20', 'Q-22')
$script:MfCheckStatuses = @('PASS', 'FAIL', 'BLOCKED', 'NOT RUN', 'N/A')
function New-MfPassingChecks { @($script:MfRequiredChecks | ForEach-Object { [ordered]@{ id = $_; status = 'PASS' } }) + @([ordered]@{ id = 'Q-16'; status = 'N/A' }, [ordered]@{ id = 'Q-18'; status = 'N/A' }) }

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
    integrity = 'string'; head = 'head'; checks = 'array'
}

function Read-MfEvidenceFile {
    # Reads the evidence file as ONE JSON object. Returns the record, or THROWS with the reason (missing file, empty file, not JSON, null, a JSON array - even
    # an array that wraps a valid record - or any other non-object). -NoEnumerate: a one-element array must not be unrolled into the record it contains.
    param([Parameter(Mandatory)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { throw "no evidence file ($([IO.Path]::GetFileName($Path)))" }   # GUARD:read_missing
    $raw = [IO.File]::ReadAllText($Path)
    if ([string]::IsNullOrWhiteSpace($raw)) { throw 'the evidence file is empty' }   # GUARD:read_empty
    $obj = $null; $parseError = $null
    try { $obj = ConvertFrom-Json -InputObject $raw -NoEnumerate -ErrorAction Stop } catch { $parseError = $_.Exception.Message }
    if ($null -ne $parseError) { throw "evidence file is not valid JSON: $parseError" }   # GUARD:read_json
    if ($null -eq $obj) { throw 'the evidence file holds JSON null, not a record' }   # GUARD:read_null
    $base = $obj; if ($obj -is [psobject]) { $base = $obj.PSObject.BaseObject }   # (assignment, not an if-expression: that would unroll a one-element array into the record it holds)
    if ($base -isnot [System.Management.Automation.PSCustomObject]) { throw "the evidence file holds a JSON $($base.GetType().Name), not one record object" }   # GUARD:read_object
    $obj
}

function Test-MfEvidenceRecord {
    # Returns the problems (no output = structurally valid). Never treats a missing field as 0/false/empty.
    param([AllowNull()][object]$Record)
    $baseRec = $Record; if ($Record -is [psobject]) { $baseRec = $Record.PSObject.BaseObject }
    if ($null -eq $baseRec -or $baseRec -isnot [System.Management.Automation.PSCustomObject]) { 'record is missing or not an object'; return }   # GUARD:record_object
    $names = @($Record.PSObject.Properties.Name)
    foreach ($k in $script:MfEvidenceRequired.Keys) {
        if ($names -notcontains $k) { "missing field '$k'"; continue }   # GUARD:field_missing
        $v = $Record.$k
        switch ($script:MfEvidenceRequired[$k]) {
            'int' { if (-not (($v -is [int]) -or ($v -is [long]))) { "field '$k' is not an integer" } elseif ($v -lt 0) { "field '$k' is negative" } }   # GUARD:type_int
            'string' { if (($v -isnot [string]) -or [string]::IsNullOrWhiteSpace($v)) { "field '$k' is not a non-empty string" } }   # GUARD:type_string
            'bool' { if ($v -isnot [bool]) { "field '$k' is not a boolean" } }   # GUARD:type_bool
            'datetime' { $dt = [datetime]::MinValue; if ($v -isnot [datetime] -and (($v -isnot [string]) -or -not [datetime]::TryParse($v, [ref]$dt))) { "field '$k' is not a date-time" } }   # GUARD:type_datetime
            'hash' { if (-not (Test-MfSha256Hex $v)) { "field '$k' is not a 64-character SHA-256 ($(if ($v -is [string]) { "'" + $v.Substring(0, [Math]::Min(40, $v.Length)) + "'" } else { 'not a string' }))" } }   # GUARD:type_hash
            'array' { if ($v -isnot [array]) { "field '$k' is not an array" } }   # GUARD:type_array
            'head' { if (($v -isnot [string]) -or ($v -cnotmatch '\A(?:[0-9a-f]{40}|[0-9a-f]{64})\z')) { "field '$k' is not a git commit id" } }   # GUARD:type_head
        }
    }
    if ($names -contains 'schema' -and (($Record.schema -is [int]) -or ($Record.schema -is [long])) -and $Record.schema -ne $script:MfEvidenceSchema) { "schema $($Record.schema) is not the current schema $($script:MfEvidenceSchema)" }   # GUARD:schema_version
}

function Test-MfEvidenceAcceptable {
    # Structure + meaning: a FULL, STRICT, complete, passing run whose tree did not change during the run. Returns the problems (no output = acceptable).
    param([AllowNull()][object]$Record)
    $structural = @(Test-MfEvidenceRecord $Record)
    if ($structural.Count -gt 0) { $structural; return }
    # Every premise is ONE line carrying a GUARD marker: scripts/test-evidence-mutations.ps1 deletes each marked line in a scratch copy and requires the matching
    # case of scripts/test-evidence-validator.ps1 to fail (a premise without its own negative test is a defect of the test suite, Task 024 remediation, R-02).
    if ($Record.mode -ne 'full') { "mode is '$($Record.mode)', not 'full'" }   # GUARD:mode
    if ($Record.strict -ne $true) { 'the run was not -Strict' }   # GUARD:strict
    if ($Record.exit_code -ne 0) { "exit_code is $($Record.exit_code)" }   # GUARD:exit_code
    if ($Record.fail -ne 0) { "fail=$($Record.fail)" }   # GUARD:fail
    if ($Record.blocked -ne 0) { "blocked=$($Record.blocked)" }   # GUARD:blocked
    if ($Record.not_run -ne 0) { "not_run=$($Record.not_run)" }   # GUARD:not_run
    if ($Record.pass -lt 1) { 'no check passed' }   # GUARD:pass
    if (@($Record.only).Count -ne 0) { 'the run was restricted with -Only (partial evidence)' }   # GUARD:only
    if (@($Record.skip).Count -ne 0) { 'the run skipped checks with -Skip (partial evidence)' }   # GUARD:skip
    if ($Record.content_hash_start -cne $Record.content_hash_end) { 'the tree changed while the gate was running (start hash differs from end hash)' }   # GUARD:start_end
    if ($Record.integrity -cne 'ok') { "integrity is '$($Record.integrity)', not 'ok'" }   # GUARD:integrity
    # the rows: what really ran, not only the totals
    $rows = @($Record.checks)
    $badRow = @($rows | Where-Object { $_ -isnot [pscustomobject] -or (@($_.PSObject.Properties.Name) -notcontains 'id') -or (@($_.PSObject.Properties.Name) -notcontains 'status') -or ($_.id -isnot [string]) -or ($script:MfCheckStatuses -cnotcontains $_.status) })
    if ($badRow.Count -gt 0) { 'checks holds a row without a string id and a status of PASS/FAIL/BLOCKED/NOT RUN/N/A' }   # GUARD:row_shape
    if ($badRow.Count -eq 0) {
        $ids = @($rows | ForEach-Object { $_.id })
        if (@($ids | Group-Object | Where-Object { $_.Count -gt 1 }).Count -gt 0) { 'checks lists the same check twice' }   # GUARD:row_duplicate
        foreach ($need in $script:MfRequiredChecks) {
            $row = @($rows | Where-Object { $_.id -ceq $need })
            if ($row.Count -eq 0) { "the required check $need is missing from the evidence" }   # GUARD:row_missing
            if ($row.Count -gt 0 -and $row[0].status -cne 'PASS') { "the required check $need is $($row[0].status), not PASS" }   # GUARD:row_status
        }
        foreach ($pair in @(@('pass', 'PASS'), @('fail', 'FAIL'), @('blocked', 'BLOCKED'), @('not_run', 'NOT RUN'), @('na', 'N/A'))) {
            $n = @($rows | Where-Object { $_.status -ceq $pair[1] }).Count
            if ($Record.($pair[0]) -ne $n) { "the total '$($pair[0])' is $($Record.($pair[0])) but the rows hold $n" }   # GUARD:row_totals
        }
    }
}
