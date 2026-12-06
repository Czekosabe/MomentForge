<#
.SYNOPSIS
  Negative and positive tests of scripts/check-publication.ps1 (PUB-R01). Each case builds its own scratch git repository under $env:TEMP (no network,
  no push), judges the exit code of the checker, and the scratch folder is removed at the end after its path is checked.
#>
$ErrorActionPreference = 'Stop'
$checker = Join-Path $PSScriptRoot 'check-publication.ps1'
$tempRoot = [IO.Path]::GetTempPath().TrimEnd('\')
$work = Join-Path $tempRoot ("mf-pub-test-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$results = New-Object System.Collections.Generic.List[object]
$remoteUrl = 'https://github.com/Czekosabe/MomentForge.git'
$noreply = '123+Czekosabe@users.noreply.github.com'

function Invoke-MfGitHere([string]$Repo, [string[]]$GitArgs) { & git -C $Repo @GitArgs 2>&1 | Out-Null; if ($LASTEXITCODE -ne 0) { throw "git $($GitArgs -join ' ') failed" } }
function New-MfScratchRepo([string]$Name) {
    $r = Join-Path $work $Name
    New-Item -ItemType Directory -Path $r | Out-Null
    Invoke-MfGitHere $r @('init', '-q', '-b', 'main')
    Invoke-MfGitHere $r @('config', 'user.name', 'Czekosabe'); Invoke-MfGitHere $r @('config', 'user.email', $noreply)
    Invoke-MfGitHere $r @('remote', 'add', 'origin', $remoteUrl)
    Set-Content -LiteralPath (Join-Path $r '.gitignore') -Value "perf-results/`n"
    Set-Content -LiteralPath (Join-Path $r 'base.txt') -Value 'base'
    Invoke-MfGitHere $r @('add', '-A'); Invoke-MfGitHere $r @('commit', '-q', '-m', 'base')
    Invoke-MfGitHere $r @('update-ref', 'refs/remotes/origin/main', 'HEAD')
    $r
}
function Write-MfEvidence([string]$Repo, [int]$Fail = 0, [switch]$Stale) {
    $h = & pwsh -NoProfile -File $checker -Action ContentHash -Root $Repo
    $end = if ($Stale) { 'DIFFERENT' } else { $h }
    New-Item -ItemType Directory -Path (Join-Path $Repo 'perf-results') -Force | Out-Null
    ([pscustomobject]@{ mode = 'full'; strict = $true; exit_code = $(if ($Fail) { 1 } else { 0 }); pass = 17; fail = $Fail; blocked = 0; not_run = 0; content_hash_start = $h; content_hash_end = $end } | ConvertTo-Json) |
        Set-Content -LiteralPath (Join-Path $Repo 'perf-results/last-quality-full-strict.json') -Encoding utf8
}
function Write-MfApproval([string]$Repo, [string]$Scope) {
    $sc = Get-Content -LiteralPath (Join-Path $Repo "perf-results/publication/$Scope.scope.json") -Raw | ConvertFrom-Json
    ([pscustomobject]@{ scope = $Scope; scope_hash = $sc.scope_hash; approved = (Get-Date).ToString('o'); phrase = "PUBLIKUJ $Scope $($sc.scope_hash.Substring(0, 12))" } | ConvertTo-Json) |
        Set-Content -LiteralPath (Join-Path $Repo "perf-results/publication/$Scope.approval.json") -Encoding utf8
}
function Invoke-MfChecker([string[]]$Arguments) { & pwsh -NoProfile -File $checker @Arguments *> $null; $LASTEXITCODE }
function Add-MfPubCase([string]$Id, [string]$Name, [int]$Expected, [int]$Actual) {
    $ok = $Expected -eq $Actual
    $results.Add([pscustomobject]@{ id = $Id; ok = $ok })
    Write-Host ("[{0}] {1} {2} -> exit {3} (expected {4})" -f $Id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $Name, $Actual, $Expected)
}
function Set-MfScopeReady([string]$Repo, [string]$Content = 'feature') {
    Set-Content -LiteralPath (Join-Path $Repo 'feature.txt') -Value $Content
    [void](Invoke-MfChecker @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'feature.txt', '-Root', $Repo))
    Write-MfEvidence $Repo
    Write-MfApproval $Repo 's1'
}
function Invoke-MfCheckPre([string]$Repo) { Invoke-MfChecker @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-Root', $Repo, '-SkipGateRuns') }
function Invoke-MfCheckPush([string]$Repo) { Invoke-MfChecker @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PrePush', '-Root', $Repo, '-SkipGateRuns') }
function Save-MfCommit([string]$Repo, [string]$Message, [string[]]$Files) {
    foreach ($f in $Files) { Invoke-MfGitHere $Repo @('add', '--', $f) }
    Invoke-MfGitHere $Repo @('commit', '-q', '-m', $Message)
}

try {
    $r = New-MfScratchRepo 'a'; Set-MfScopeReady $r
    Add-MfPubCase 'PUB-01' 'PreCommit: exact scope, gate evidence, approval -> PASS' 0 (Invoke-MfCheckPre $r)
    Add-MfPubCase 'PUB-02' 'Approve without an interactive console is refused' 2 (Invoke-MfChecker @('-Action', 'Approve', '-Scope', 's1', '-Root', $r))
    Add-MfPubCase 'PUB-03' 'Prepare of an existing scope id is refused (scopes are immutable)' 2 (Invoke-MfChecker @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'feature.txt', '-Root', $r))

    $r = New-MfScratchRepo 'b'; Set-MfScopeReady $r; Remove-Item -LiteralPath (Join-Path $r 'perf-results/publication/s1.approval.json')
    Add-MfPubCase 'PUB-04' 'missing owner approval -> FAIL' 1 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'c'; Set-MfScopeReady $r; Set-Content -LiteralPath (Join-Path $r 'feature.txt') -Value 'changed after approval'
    Add-MfPubCase 'PUB-05' 'content changed after the approval/scope was recorded -> FAIL' 1 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'd'; Set-MfScopeReady $r; Write-MfEvidence $r -Stale
    Add-MfPubCase 'PUB-06' 'Strict evidence from a DIFFERENT tree -> FAIL' 1 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'e'; Set-MfScopeReady $r; Write-MfEvidence $r -Fail 1
    Add-MfPubCase 'PUB-07' 'Strict gate with a FAIL -> FAIL' 1 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'f'; Set-Content -LiteralPath (Join-Path $r 'feature.txt') -Value 'ok'; New-Item -ItemType Directory -Path (Join-Path $r 'tools') | Out-Null
    Set-Content -LiteralPath (Join-Path $r 'tools/x.dll') -Value 'binary'
    [void](Invoke-MfChecker @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'feature.txt,tools', '-Root', $r)); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-08' 'forbidden content (tools/*.dll) in the scope -> FAIL' 1 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'g'; Set-MfScopeReady $r ('see ' + 'C:' + '\Users\' + 'someone\Videos')
    Add-MfPubCase 'PUB-09' 'private profile path in an added file -> FAIL' 1 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'h'; Set-MfScopeReady $r; Invoke-MfGitHere $r @('remote', 'set-url', 'origin', 'https://github.com/other/Repo.git')
    Add-MfPubCase 'PUB-10' 'unauthorized remote -> FAIL' 1 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'i'; Set-MfScopeReady $r; Set-Content -LiteralPath (Join-Path $r 'other.txt') -Value 'x'; Invoke-MfGitHere $r @('add', '--', 'other.txt')
    Add-MfPubCase 'PUB-11' 'a file outside the scope is staged -> FAIL' 1 (Invoke-MfCheckPre $r)

    # PrePush
    $r = New-MfScratchRepo 'j'; Set-MfScopeReady $r; Save-MfCommit $r 'feat: add feature' @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-12' 'PrePush: one commit with exactly the scope, owner identity, clean message -> PASS' 0 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'k'; Set-MfScopeReady $r; Save-MfCommit $r "feat: add feature`n`nCo-Authored-By: Claude <noreply@anthropic.com>" @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-13' 'PrePush: attribution trailer in the message -> FAIL' 1 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'l'; Set-MfScopeReady $r; Invoke-MfGitHere $r @('config', 'user.name', 'Someone Else'); Save-MfCommit $r 'feat: add feature' @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-14' 'PrePush: wrong author/committer -> FAIL' 1 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'm'; Set-MfScopeReady $r; Set-Content -LiteralPath (Join-Path $r 'extra.txt') -Value 'x'; Save-MfCommit $r 'feat: add feature' @('feature.txt', 'extra.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-15' 'PrePush: the commit touches a file outside the approved scope -> FAIL' 1 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'n'; Set-MfScopeReady $r; Save-MfCommit $r 'feat: add feature' @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Invoke-MfGitHere $r @('update-ref', 'refs/remotes/origin/main', (& git -C $r commit-tree 'HEAD^{tree}' -m 'unrelated history'))
    Add-MfPubCase 'PUB-16' 'PrePush: origin/main is not an ancestor of HEAD (rewritten history) -> FAIL' 1 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'o'; Set-MfScopeReady $r; Save-MfCommit $r 'feat: add feature' @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Set-Content -LiteralPath (Join-Path $r 'later.txt') -Value 'changed after the gate ran'
    Add-MfPubCase 'PUB-17' 'PrePush: the tree changed after the Strict gate ran -> FAIL' 1 (Invoke-MfCheckPush $r)
}
finally {
    $full = (Resolve-Path -LiteralPath $work).Path
    if ($full.StartsWith($tempRoot) -and (Split-Path -Leaf $full) -like 'mf-pub-test-*') {
        Get-ChildItem -LiteralPath $full -Recurse -Force -File | ForEach-Object { if ($_.IsReadOnly) { $_.IsReadOnly = $false } }
        Remove-Item -LiteralPath $full -Recurse -Force
    }
}
$bad = @($results | Where-Object { -not $_.ok }).Count
Write-Host "PUBLICATION TESTS: $($results.Count) cases, $bad not as expected"
exit $(if ($bad) { 1 } else { 0 })
