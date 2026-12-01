#requires -Version 7.0
<#
.SYNOPSIS
  Static checks of PowerShell measurement/gate scripts (Task 007, after the P01-D defects). Cheap, AST-based, run BEFORE an
  expensive measurement and as quality check Q-19.

.DESCRIPTION
  R1 case-collision : within one scope (script body or one function body) variable names that differ only by letter case
                      (`$p` / `$P`) are the SAME PowerShell variable - almost always a defect (it destroyed the D07-D09 matrix).
  R2 undefined-fn   : every called project function (`Verb-MfNoun`) must be defined in the script or in a dot-sourced project script.
  R3 unknown-param  : a named parameter used in a call of a project function must exist in its param block (prefixes allowed).
  R4 kill-by-name   : `Get-Process -Name ... | Stop-Process` (or Stop-Process -Name) is forbidden: it kills processes of other,
                      parallel runs. Use the PID of a process the script started.
  Exit codes: 0 = no findings, 1 = findings, 2 = a script could not be parsed / not found.
  `-AllowRules R4` lets historical, frozen scripts be checked for R1-R3 only (their R4 findings are reported as NOTE).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string[]]$Path,
    [string[]]$AllowRules = @(),
    [switch]$Quiet
)
$ErrorActionPreference = 'Stop'
$Path = @($Path | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$AllowRules = @($AllowRules | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$autoNames = @('_', 'args', 'input', 'true', 'false', 'null', 'lastexitcode', 'psscriptroot', 'pscommandpath', 'myinvocation', 'erroractionpreference', 'progresspreference', 'pscmdlet', 'psboundparameters', 'matches', 'error', 'host', 'home', 'pid', 'pwd', 'env', 'script', 'global', 'local', 'private', 'using', 'this', 'foreach', 'switch', 'psitem', 'ofs', 'verbosepreference')
$findings = [System.Collections.Generic.List[object]]::new()
$notes = [System.Collections.Generic.List[string]]::new()

function Get-MfAst([string]$file) {
    $t = $null; $e = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($file, [ref]$t, [ref]$e)
    if ($e.Count) { throw "parse error in ${file}: $($e[0].Message) (line $($e[0].Extent.StartLineNumber))" }
    $ast
}
function Get-MfOwnVariables($scopeAst) {
    # variables of THIS scope: nested function definitions are separate scopes
    $nested = @($scopeAst.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $n -ne $scopeAst }, $true))
    $vars = $scopeAst.FindAll({ param($n) $n -is [System.Management.Automation.Language.VariableExpressionAst] }, $true)
    foreach ($v in $vars) {
        $inNested = $false
        foreach ($f in $nested) { if ($v.Extent.StartOffset -ge $f.Extent.StartOffset -and $v.Extent.EndOffset -le $f.Extent.EndOffset) { $inNested = $true; break } }
        if (-not $inNested) { $v }
    }
}
function Get-MfCollisions($scopeAst, [string]$where) {
    $groups = @{}
    foreach ($v in @(Get-MfOwnVariables $scopeAst)) {
        $name = $v.VariablePath.UserPath
        if ($v.VariablePath.IsDriveQualified -or $name -match ':') { continue }
        $low = $name.ToLowerInvariant()
        if ($autoNames -contains $low) { continue }
        if (-not $groups.ContainsKey($low)) { $groups[$low] = [System.Collections.Generic.HashSet[string]]::new() }
        [void]$groups[$low].Add($name)
    }
    foreach ($k in $groups.Keys) {
        if ($groups[$k].Count -gt 1) { "case-collision in ${where}: variables {$($groups[$k] -join ', ')} are the same PowerShell variable" }
    }
}
function Get-MfDefinedFunctions([string]$file, [System.Collections.Generic.HashSet[string]]$seen) {
    $full = (Resolve-Path -LiteralPath $file).Path
    if (-not $seen.Add($full)) { return @{} }
    $ast = Get-MfAst $full
    $defs = @{}
    foreach ($f in $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] }, $true)) {
        $pn = @()
        if ($f.Parameters) { $pn = @($f.Parameters | ForEach-Object { $_.Name.VariablePath.UserPath }) }
        elseif ($f.Body.ParamBlock) { $pn = @($f.Body.ParamBlock.Parameters | ForEach-Object { $_.Name.VariablePath.UserPath }) }
        $defs[$f.Name.ToLowerInvariant()] = $pn
    }
    # dot-sourced project scripts: `. (Join-Path $PSScriptRoot 'name.ps1')`
    foreach ($m in [regex]::Matches((Get-Content -LiteralPath $full -Raw), "\.\s+\(Join-Path\s+\`$PSScriptRoot\s+'([^']+\.ps1)'\)")) {
        $dep = Join-Path (Split-Path -Parent $full) $m.Groups[1].Value
        if ((Test-Path -LiteralPath $dep) -and $m.Groups[1].Value -ne 'env.ps1') { foreach ($kv in (Get-MfDefinedFunctions $dep $seen).GetEnumerator()) { $defs[$kv.Key] = $kv.Value } }
    }
    $defs
}

foreach ($file in $Path) {
    if (-not (Test-Path -LiteralPath $file)) { Write-Host "ERROR: script not found: $file"; exit 2 }
    try { $ast = Get-MfAst $file } catch { Write-Host "ERROR: $($_.Exception.Message)"; exit 2 }
    $name = Split-Path -Leaf $file
    # R1
    foreach ($m in @(Get-MfCollisions $ast "$name (script scope)")) { $findings.Add([pscustomobject]@{ rule = 'R1'; file = $name; text = $m }) }
    foreach ($f in $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] }, $true)) {
        foreach ($m in @(Get-MfCollisions $f "$name function $($f.Name)")) { $findings.Add([pscustomobject]@{ rule = 'R1'; file = $name; text = $m }) }
    }
    # R2 / R3
    $defs = Get-MfDefinedFunctions $file ([System.Collections.Generic.HashSet[string]]::new())
    foreach ($c in $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.CommandAst] }, $true)) {
        $cn = $c.GetCommandName()
        if (-not $cn -or $cn -notmatch '^[A-Za-z]+-Mf[A-Za-z0-9]*$') { continue }
        $key = $cn.ToLowerInvariant()
        if (-not $defs.ContainsKey($key)) { $findings.Add([pscustomobject]@{ rule = 'R2'; file = $name; text = "undefined project function '$cn' (line $($c.Extent.StartLineNumber))" }); continue }
        $declared = @($defs[$key])
        foreach ($el in $c.CommandElements) {
            if ($el -is [System.Management.Automation.Language.CommandParameterAst]) {
                $pn = $el.ParameterName
                $hit = @($declared | Where-Object { $_ -like "$pn*" })
                $common = @('Verbose', 'Debug', 'ErrorAction', 'WarningAction', 'ErrorVariable', 'OutVariable', 'InformationAction', 'Confirm', 'WhatIf')
                if ($hit.Count -eq 0 -and -not ($common | Where-Object { $_ -like "$pn*" })) { $findings.Add([pscustomobject]@{ rule = 'R3'; file = $name; text = "'$cn' has no parameter '-$pn' (line $($c.Extent.StartLineNumber)); declared: $($declared -join ', ')" }) }
            }
        }
    }
    # R4
    foreach ($pl in $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.PipelineAst] }, $true)) {
        $els = @($pl.PipelineElements | Where-Object { $_ -is [System.Management.Automation.Language.CommandAst] })
        $names = @($els | ForEach-Object { $_.GetCommandName() })
        $killsName = $false
        for ($i = 0; $i -lt $els.Count; $i++) {
            if ($names[$i] -eq 'Stop-Process' -and ($els[$i].CommandElements | Where-Object { $_ -is [System.Management.Automation.Language.CommandParameterAst] -and $_.ParameterName -like 'Name*' })) { $killsName = $true }
            if ($names[$i] -eq 'Stop-Process' -and $i -gt 0 -and ($names[0..($i - 1)] -contains 'Get-Process') -and ($els[0].CommandElements | Where-Object { $_ -is [System.Management.Automation.Language.CommandParameterAst] -and $_.ParameterName -like 'Name*' })) { $killsName = $true }
        }
        if ($killsName) {
            $msg = "kill by process name (line $($pl.Extent.StartLineNumber)): kills processes of parallel runs; use the PID of a process this script started"
            if ($AllowRules -contains 'R4') { $notes.Add("NOTE R4 ${name}: $msg") } else { $findings.Add([pscustomobject]@{ rule = 'R4'; file = $name; text = $msg }) }
        }
    }
    # function bodies defined by Stop-* wrappers: `function X { Get-X | Stop-Process }` is covered by the pipeline rule above
}
if (-not $Quiet) {
    foreach ($n in $notes) { Write-Host $n }
    foreach ($f in $findings) { Write-Host ("FINDING {0} {1}: {2}" -f $f.rule, $f.file, $f.text) }
    Write-Host ("check-ps-scripts: {0} script(s), {1} finding(s), {2} note(s)" -f $Path.Count, $findings.Count, $notes.Count)
}
if ($findings.Count -gt 0) { exit 1 }
exit 0
