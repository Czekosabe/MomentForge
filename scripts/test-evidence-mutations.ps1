#requires -Version 7.0
<#
.SYNOPSIS
  Mutation test of the evidence validator (Task 024 remediation, review R-02): removing ONE safeguard from a scratch copy of scripts/mf-evidence.ps1 must make
  EXACTLY the negative cases of that safeguard fail - for their own reason - and nothing else.
.DESCRIPTION
  1. The unmutated module must pass scripts/test-evidence-validator.ps1 completely (control).
  2. For every line of mf-evidence.ps1 that carries a "# GUARD:<name>" marker, a copy of the module without that line is tested; the set of failing cases must be
     exactly the cases whose guard is <name> (a guard without a case, a case that does not notice its guard, or a failure of another case = FAIL).
  3. Textual mutations of the hash anchors (\A..\z -> ^..$, case-sensitive -> insensitive) are tested the same way.
  Scratch copies live in a temporary folder created here (path checked before deletion). Nothing in the repository is modified.
  Output: one line per mutation; exit 0 only when every mutation was caught by the right cases.
#>
[CmdletBinding()]
param([string]$Module = (Join-Path $PSScriptRoot 'mf-evidence.ps1'), [string]$Tests = (Join-Path $PSScriptRoot 'test-evidence-validator.ps1'))
$ErrorActionPreference = 'Stop'
$tempRoot = [IO.Path]::GetTempPath().TrimEnd('\')
$work = Join-Path $tempRoot ('mf-evmut-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$rows = [System.Collections.Generic.List[object]]::new()

function Invoke-MfValidatorTests([string]$ModulePath) {
    $out = & pwsh -NoProfile -File $Tests -Module $ModulePath 2>&1 | ForEach-Object { "$_" }
    $res = @{}
    foreach ($l in $out) { if ($l -match '^\[(EV-\d+)\] (PASS|FAIL) guard=([\w|]+) ') { $res[$Matches[1]] = [pscustomobject]@{ ok = ($Matches[2] -eq 'PASS'); guard = $Matches[3] } } }
    $res
}
function Add-Row([string]$Name, [bool]$Ok, [string]$Text) { $rows.Add([pscustomobject]@{ name = $Name; ok = $Ok }); Write-Host ("[MUT] {0} {1} {2}" -f $(if ($Ok) { 'PASS' } else { 'FAIL' }), $Name, $Text) }

try {
    $src = [IO.File]::ReadAllText($Module)
    $lines = $src -split "`r?`n"
    $control = Invoke-MfValidatorTests $Module
    $ctlBad = @($control.Values | Where-Object { -not $_.ok }).Count
    Add-Row 'control' ($control.Count -gt 20 -and $ctlBad -eq 0) "unmutated module: $($control.Count) cases, $ctlBad failing"
    $guardsOfCases = @($control.Values | ForEach-Object { $_.guard -split '\|' } | Sort-Object -Unique)

    $mutations = [System.Collections.Generic.List[object]]::new()
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match '# GUARD:(\w+)\s*$') {
            $copy = [string[]]($lines[0..($i - 1)] + $lines[($i + 1)..($lines.Count - 1)])
            if ($i -eq 0) { $copy = [string[]]$lines[1..($lines.Count - 1)] }
            $mutations.Add([pscustomobject]@{ Name = "delete guard $($Matches[1]) (line $($i + 1))"; Guard = $Matches[1]; Text = ($copy -join "`n") })
        }
    }
    foreach ($tm in @(@('hash_anchor', '\A[0-9A-F]{64}\z', '^[0-9A-F]{64}$'), @('hash_case', '-cmatch ''\A[0-9A-F]{64}\z''', '-match ''\A[0-9A-F]{64}\z'''))) {
        if (-not $src.Contains($tm[1])) { Add-Row "textual mutation $($tm[0])" $false "pattern not found: $($tm[1])"; continue }
        $mutations.Add([pscustomobject]@{ Name = "replace $($tm[1]) by $($tm[2])"; Guard = $tm[0]; Text = $src.Replace($tm[1], $tm[2]) })
    }
    # every marked guard needs at least one case (otherwise its deletion would be invisible)
    foreach ($g in @($mutations | ForEach-Object { $_.Guard } | Sort-Object -Unique)) { if ($guardsOfCases -notcontains $g) { Add-Row "coverage $g" $false 'the guard has no negative case in test-evidence-validator.ps1' } }

    $k = 0
    foreach ($m in $mutations) {
        $k++
        $f = Join-Path $work ("mut$k.ps1")
        [IO.File]::WriteAllText($f, $m.Text, [Text.UTF8Encoding]::new($false))
        $res = Invoke-MfValidatorTests $f
        if ($res.Count -eq 0) { Add-Row $m.Name $false 'the mutated module could not be tested (syntax error or no output): the mutation is not valid'; continue }
        $failing = @($res.GetEnumerator() | Where-Object { -not $_.Value.ok } | ForEach-Object { $_.Key })
        $expected = @($res.GetEnumerator() | Where-Object { (($_.Value.guard -split '\|') -contains $m.Guard) } | ForEach-Object { $_.Key })
        $same = ($failing.Count -eq $expected.Count) -and (@($failing | Where-Object { $expected -notcontains $_ }).Count -eq 0) -and $expected.Count -gt 0
        Add-Row $m.Name $same "failing cases [$((@($failing | Sort-Object)) -join ',')] expected exactly [$((@($expected | Sort-Object)) -join ',')]"
    }
} finally {
    $full = (Resolve-Path -LiteralPath $work).Path
    if ($full.StartsWith($tempRoot) -and (Split-Path -Leaf $full) -like 'mf-evmut-*') { Remove-Item -LiteralPath $full -Recurse -Force }
}
$bad = @($rows | Where-Object { -not $_.ok }).Count
Write-Host "EVIDENCE MUTATION TESTS: $($rows.Count) checks, $bad not as expected"
exit $(if ($bad) { 1 } else { 0 })
