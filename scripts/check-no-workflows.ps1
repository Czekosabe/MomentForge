<#
.SYNOPSIS
  Local check (Task 009, owner requirement): the published tree contains NO remote automation - no GitHub Actions workflows or actions, no
  update bots and no configuration of external CI/CD services. Everything (build, test, audit, benchmark) runs locally on the owner's laptop.
.DESCRIPTION
  Looks for the well-known locations in the working tree and in the Git index. Does not contact any network service and creates nothing remote.
  Exit codes: 0 = none found, 1 = at least one forbidden file found.
#>
[CmdletBinding()]
param([string]$Root = (Split-Path -Parent $PSScriptRoot))

$ErrorActionPreference = 'Stop'
$forbiddenDirs = @('.github/workflows', '.github/actions', '.circleci', '.buildkite', '.gitea/workflows', '.forgejo/workflows')
$forbiddenFiles = @('.github/dependabot.yml', '.github/dependabot.yaml', '.gitlab-ci.yml', 'azure-pipelines.yml', 'Jenkinsfile', '.travis.yml', 'appveyor.yml',
    'bitbucket-pipelines.yml', '.drone.yml', 'renovate.json', '.renovaterc', '.renovaterc.json')
$found = [System.Collections.Generic.List[string]]::new()

foreach ($d in $forbiddenDirs) {
    $p = Join-Path $Root $d
    if (Test-Path -LiteralPath $p) { $found.Add("$d/ (working tree)") }
}
foreach ($f in $forbiddenFiles) {
    $p = Join-Path $Root $f
    if (Test-Path -LiteralPath $p) { $found.Add("$f (working tree)") }
}
if ((Get-Command git -ErrorAction SilentlyContinue) -and (Test-Path -LiteralPath (Join-Path $Root '.git'))) {
    $tracked = @(& git -C $Root ls-files)
    foreach ($t in $tracked) {
        $n = $t.Replace('\', '/')
        foreach ($d in $forbiddenDirs) { if ($n.StartsWith("$d/", [System.StringComparison]::OrdinalIgnoreCase)) { $found.Add("$n (tracked)") } }
        foreach ($f in $forbiddenFiles) { if ($n.Equals($f, [System.StringComparison]::OrdinalIgnoreCase)) { $found.Add("$n (tracked)") } }
    }
}
if ($found.Count -eq 0) { Write-Host 'PASS: no remote CI/CD or automation configuration in the tree (GitHub Actions, update bots, external CI).'; exit 0 }
Write-Host ('FAIL: forbidden remote automation files: ' + (($found | Select-Object -Unique) -join '; '))
exit 1
