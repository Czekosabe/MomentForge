#requires -Version 7.0
<#
.SYNOPSIS
  Unit tests of the evidence validator (scripts/mf-evidence.ps1) - one NEGATIVE case per premise (Task 024 remediation, review R-02).
.DESCRIPTION
  Every case builds a valid record with the production writer, breaks ONE thing, and requires that Test-MfEvidenceAcceptable (or the hash validator) reports a
  problem whose TEXT names that very thing. A rejection for another reason does not count: the case looks for its own reason. The positive control (the unbroken
  record is acceptable) runs first.
  Each case carries the GUARD marker of the validator line it protects; scripts/test-evidence-mutations.ps1 deletes those lines one at a time in a scratch copy of
  the module (-Module) and requires that exactly the cases of that guard fail - so a premise without a case, or a case that passes for another reason, is found.
  Output: one line per case "[EV-nn] PASS|FAIL guard=<g[|g2]> text"; exit 0 only when every case is as expected.
#>
[CmdletBinding()]
param([string]$Module = (Join-Path $PSScriptRoot 'mf-evidence.ps1'))
$ErrorActionPreference = 'Stop'
. $Module
if ($false) { . (Join-Path $PSScriptRoot 'mf-evidence.ps1') }   # static hint for scripts/check-ps-scripts.ps1 (R2 follows only this form); the real load is `. $Module` above

$h = 'A' * 64
function New-MfValidRecord {
    $r = New-MfEvidenceRecord -Mode 'full' -Strict $true -ExitCode 0 -Pass 19 -Fail 0 -Blocked 0 -NotRun 0 -Na 2 -HashStart $h -HashEnd $h -CommitDelta 1 -Head ('1' * 40) -Checks (New-MfPassingChecks)
    $r | ConvertTo-Json -Depth 5 | ConvertFrom-Json   # exactly what check-publication reads back from the file
}
function Set-MfRow($rec, [string]$Id, [string]$Status) { foreach ($c in $rec.checks) { if ($c.id -eq $Id) { $c.status = $Status } } }

$cases = [System.Collections.Generic.List[object]]::new()
function Add-Case([string]$Guard, [string]$Name, [string]$Reason, [scriptblock]$Break) { $cases.Add([pscustomobject]@{ Guard = $Guard; Name = $Name; Reason = $Reason; Break = $Break }) }

Add-Case 'field_missing' 'a mandatory numeric field is absent (never read as 0)' "missing field 'fail'" { param($r) $r.PSObject.Properties.Remove('fail') }
Add-Case 'schema_version' 'an older schema number' 'is not the current schema' { param($r) $r.schema = 1 }
Add-Case 'type_int' 'a numeric field written as a string' "field 'blocked' is not an integer" { param($r) $r.blocked = '0' }
Add-Case 'type_string' 'mode is not a string' "field 'mode' is not a non-empty string" { param($r) $r.mode = 5 }
Add-Case 'type_bool' 'strict written as a string' "field 'strict' is not a boolean" { param($r) $r.strict = 'true' }
Add-Case 'type_datetime' 'finished is not a date' "field 'finished' is not a date-time" { param($r) $r.finished = 'yesterday-ish' }
Add-Case 'type_hash' 'a hash field holds a REFUSED sentence' "field 'content_hash_end' is not a 64-character SHA-256" { param($r) $r.content_hash_end = 'REFUSED: -Root are test-only overrides' }
Add-Case 'type_array' 'only is not an array' "field 'only' is not an array" { param($r) $r.only = 'Q-20' }
Add-Case 'type_head' 'head is not a commit id' "field 'head' is not a git commit id" { param($r) $r.head = 'scratch' }
Add-Case 'mode' 'a quick run' "mode is 'quick', not 'full'" { param($r) $r.mode = 'quick' }
Add-Case 'strict' 'a run without -Strict' 'the run was not -Strict' { param($r) $r.strict = $false }
Add-Case 'exit_code' 'a non-zero exit code with every counter at zero' 'exit_code is 2' { param($r) $r.exit_code = 2 }
Add-Case 'fail' 'one failed check' 'fail=1' { param($r) $r.fail = 1 }
Add-Case 'blocked' 'one blocked check' 'blocked=1' { param($r) $r.blocked = 1 }
Add-Case 'not_run' 'one check that did not run' 'not_run=1' { param($r) $r.not_run = 1 }
Add-Case 'pass' 'no check passed' 'no check passed' { param($r) $r.pass = 0 }
Add-Case 'only' 'a run restricted with -Only' 'restricted with -Only' { param($r) $r.only = @('Q-20') }
Add-Case 'skip' 'a run with skipped checks' 'skipped checks with -Skip' { param($r) $r.skip = @('Q-07') }
Add-Case 'start_end' 'the tree changed during the run' 'tree changed while the gate was running' { param($r) $r.content_hash_start = 'B' * 64 }
Add-Case 'integrity' 'integrity is not ok although the exit code is 0' "integrity is 'tree hash unavailable" { param($r) $r.integrity = 'tree hash unavailable (x)' }
Add-Case 'row_shape' 'a row without a status' 'checks holds a row without a string id and a status' { param($r) $r.checks = @($r.checks) + @([pscustomobject]@{ id = 'Q-99' }) }
Add-Case 'row_duplicate' 'the same check listed twice' 'lists the same check twice' { param($r) $r.checks = @($r.checks) + @([pscustomobject]@{ id = 'Q-00'; status = 'PASS' }); $r.pass = 20 }
Add-Case 'row_missing' 'the Q-22 row is absent' 'required check Q-22 is missing' { param($r) $r.checks = @($r.checks | Where-Object { $_.id -ne 'Q-22' }); $r.pass = 18 }
Add-Case 'row_status' 'a required check is N/A while the totals are consistent' 'required check Q-03 is N/A, not PASS' { param($r) Set-MfRow $r 'Q-03' 'N/A'; $r.pass = 18; $r.na = 3 }
Add-Case 'row_totals' 'the pass total does not match the rows' "the total 'pass' is 18 but the rows hold 19" { param($r) $r.pass = 18 }

$results = [System.Collections.Generic.List[object]]::new()
function Add-Result([string]$Id, [string]$Guard, [bool]$Ok, [string]$Text) { $results.Add([pscustomobject]@{ id = $Id; guard = $Guard; ok = $Ok }); Write-Host ("[{0}] {1} guard={2} {3}" -f $Id, $(if ($Ok) { 'PASS' } else { 'FAIL' }), $Guard, $Text) }

$ctl = @(Test-MfEvidenceAcceptable (New-MfValidRecord))
Add-Result 'EV-00' 'control' ($ctl.Count -eq 0) "the unbroken record is acceptable (problems: $($ctl -join ' | '))"

$n = 0
foreach ($c in $cases) {
    $n++
    $rec = New-MfValidRecord
    & $c.Break $rec
    $problems = @(try { Test-MfEvidenceAcceptable $rec } catch { "THREW: $($_.Exception.Message)" })
    $hit = @($problems | Where-Object { $_ -match [regex]::Escape($c.Reason) })
    Add-Result ('EV-{0:00}' -f $n) $c.Guard ($hit.Count -gt 0) "$($c.Name) -> expects [$($c.Reason)]$(if ($hit.Count -eq 0) { "; got [$($problems -join ' | ')]" })"
}

# the record as a whole: null / non-object (always rejected with a stated reason)
foreach ($bad in @(@($null, 'null'), @(@(), 'empty array'), @('text', 'string'), @(7, 'number'))) {
    $n++
    $problems = @(try { Test-MfEvidenceAcceptable $bad[0] } catch { "THREW: $($_.Exception.Message)" })
    Add-Result ('EV-{0:00}' -f $n) 'record_object' ($problems.Count -eq 1 -and $problems[0] -eq 'record is missing or not an object') "a $($bad[1]) record is rejected as 'missing or not an object'"
}

# the hash validator and the checker-output validator
$hashCases = @(
    @('hash_format', 'a REFUSED sentence', @('REFUSED: -Root are test-only overrides'), 0, 'not a 64-character SHA-256'),
    @('hash_format|hash_case', 'lower case', @($h.ToLower()), 0, 'not a 64-character SHA-256'),
    @('hash_format', '63 characters', @($h.Substring(0, 63)), 0, 'not a 64-character SHA-256'),
    @('hash_format|hash_anchor', '64 characters and a trailing line feed (R-04)', @("$h`n"), 0, 'not a 64-character SHA-256'),
    @('hash_format', '64 characters and a trailing carriage return + line feed', @("$h`r`n"), 0, 'not a 64-character SHA-256'),
    @('hash_exit', 'a non-zero exit code with a valid-looking hash', @($h), 2, 'exited with code 2'),
    @('hash_count', 'two output items', @($h, $h), 0, 'printed 2 output items'),
    @('hash_count', 'no output at all', @(), 0, 'printed 0 output items'),
    @('hash_type', 'an error record instead of a string', @([System.Management.Automation.ErrorRecord]::new([Exception]::new('x'), 'x', [System.Management.Automation.ErrorCategory]::NotSpecified, $null)), 0, 'not a string hash'))
foreach ($hc in $hashCases) {
    $n++
    $msg = ''
    try { $null = ConvertTo-MfSingleHash -Output $hc[2] -ExitCode $hc[3]; $msg = 'ACCEPTED' } catch { $msg = $_.Exception.Message }
    Add-Result ('EV-{0:00}' -f $n) $hc[0] ($msg -match [regex]::Escape($hc[4])) "$($hc[1]) -> expects [$($hc[4])]; got [$msg]"
}
$n++
$one = ''; try { $one = ConvertTo-MfSingleHash -Output @($h) -ExitCode 0 } catch { $one = "THREW $($_.Exception.Message)" }
Add-Result ('EV-{0:00}' -f $n) 'control' ($one -ceq $h) 'exactly one well-formed hash with exit 0 is accepted'

# Read-MfEvidenceFile: every unusable file is refused with ITS OWN reason (never an incidental exception later on)
$tmpRoot = [IO.Path]::GetTempPath().TrimEnd('\')
$evDir = Join-Path $tmpRoot ('mf-evtest-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $evDir | Out-Null
try {
    $validJson = (New-MfValidRecord) | ConvertTo-Json -Depth 5
    $fileCases = @(
        @('read_missing', 'no file', $null, 'no evidence file'),
        @('read_empty', 'an empty file', '', 'the evidence file is empty'),
        @('read_empty', 'white space only', "  `r`n  ", 'the evidence file is empty'),
        @('read_json', 'not JSON', '{ "schema": ', 'not valid JSON'),
        @('read_null', 'JSON null', 'null', 'holds JSON null'),
        @('read_object', 'an empty array', '[]', 'not one record object'),
        @('read_object', 'a valid record wrapped in an array', "[$validJson]", 'not one record object'),
        @('read_object', 'a JSON string', '"x"', 'not one record object'),
        @('read_object', 'a JSON number', '5', 'not one record object'),
        @('read_object', 'a JSON boolean', 'true', 'not one record object'))
    $fi = 0
    foreach ($fc in $fileCases) {
        $n++; $fi++
        $path = Join-Path $evDir "case$fi.json"
        if ($null -ne $fc[2]) { [IO.File]::WriteAllText($path, $fc[2], [Text.UTF8Encoding]::new($false)) }
        $msg = 'ACCEPTED'; try { $null = Read-MfEvidenceFile -Path $path } catch { $msg = $_.Exception.Message }
        Add-Result ('EV-{0:00}' -f $n) $fc[0] ($msg -match [regex]::Escape($fc[3])) "$($fc[1]) -> expects [$($fc[3])]; got [$msg]"
    }
    $n++
    $okPath = Join-Path $evDir 'valid.json'; [IO.File]::WriteAllText($okPath, $validJson, [Text.UTF8Encoding]::new($false))
    $rec = $null; $msg = ''; try { $rec = Read-MfEvidenceFile -Path $okPath } catch { $msg = $_.Exception.Message }
    Add-Result ('EV-{0:00}' -f $n) 'control' ($null -ne $rec -and @(Test-MfEvidenceAcceptable $rec).Count -eq 0) "a valid record file is read and accepted $msg"
} finally {
    $fullEv = (Resolve-Path -LiteralPath $evDir).Path
    if ($fullEv.StartsWith($tmpRoot) -and (Split-Path -Leaf $fullEv) -like 'mf-evtest-*') { Remove-Item -LiteralPath $fullEv -Recurse -Force }
}
$bad = @($results | Where-Object { -not $_.ok }).Count
Write-Host "EVIDENCE VALIDATOR TESTS: $($results.Count) cases, $bad failed"
exit $(if ($bad) { 1 } else { 0 })
