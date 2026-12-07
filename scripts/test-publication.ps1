<#
.SYNOPSIS
  Negative and positive tests of scripts/check-publication.ps1 (PUB-R01). Each case builds its own scratch git repository under $env:TEMP (no network,
  no push), judges the exit code of the checker, and the scratch folder is removed at the end after its path is checked.
#>
$ErrorActionPreference = 'Stop'
$checker = Join-Path $PSScriptRoot 'check-publication.ps1'
$oldPubTest = $env:MF_PUB_TEST; $env:MF_PUB_TEST = '1'   # the scratch repositories use the test-only overrides; restored at the end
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
    New-Item -ItemType Directory -Path (Join-Path $r 'docs') | Out-Null
    Set-Content -LiteralPath (Join-Path $r 'docs/DECISIONS.md') -Value "| D-109 | delegation of routine publication (scratch copy for tests) | Task | Accepted |`n"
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
function Get-MfTrackedHead([string]$Repo) { @(& git -C $Repo rev-parse 'refs/remotes/origin/main')[0] }
function Invoke-MfCheckPre([string]$Repo, [string]$Head = '', [string]$MsgFile = '') {
    if (-not $Head) { $Head = Get-MfTrackedHead $Repo }
    $a = @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-Root', $Repo, '-SkipGateRuns', '-RemoteHead', $Head); if ($MsgFile) { $a += @('-CommitMessageFile', $MsgFile) }
    Invoke-MfChecker $a
}
function Invoke-MfCheckPush([string]$Repo, [string]$Head = '') {
    if (-not $Head) { $Head = Get-MfTrackedHead $Repo }
    Invoke-MfChecker @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PrePush', '-Root', $Repo, '-SkipGateRuns', '-RemoteHead', $Head)
}
# delegated authorization (D-109): scratch repos use the documented test overrides (MF_PUB_TEST=1); the real checker refuses them without it
$goodMessage = "feat: refine media editing, application styling and development workflow`n`nScratch message for the publication tests."
function New-MfMessageFile([string]$Name, [string]$Text) { $f = Join-Path $work "$Name.msg.txt"; Set-Content -LiteralPath $f -Value $Text -NoNewline; $f }
function Invoke-MfAuthorize([string]$Repo, [string]$MsgFile, [string]$Decision = 'D-109', [string]$Acceptance = 'Task 019 plan, section B (coordinator)', [string]$Head = '', [switch]$NoTestEnv) {
    if (-not $Head) { $Head = Get-MfTrackedHead $Repo }
    $old = $env:MF_PUB_TEST; $env:MF_PUB_TEST = $(if ($NoTestEnv) { '' } else { '1' })
    try { Invoke-MfChecker @('-Action', 'Authorize', '-Scope', 's1', '-Root', $Repo, '-SkipGateRuns', '-RemoteHead', $Head, '-DelegationDecision', $Decision, '-CoordinatorAcceptance', $Acceptance, '-CommitMessageFile', $MsgFile) }
    finally { $env:MF_PUB_TEST = $old }
}
function Set-MfScopePlain([string]$Repo) {
    Set-Content -LiteralPath (Join-Path $Repo 'feature.txt') -Value 'feature'
    [void](Invoke-MfChecker @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'feature.txt', '-Root', $Repo))
    Write-MfEvidence $Repo
}
function Read-MfRecord([string]$Repo) { Get-Content -LiteralPath (Join-Path $Repo 'perf-results/publication/s1.approval.json') -Raw | ConvertFrom-Json }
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

    # ---- delegated authorization (D-109, L-134): positive and negative controls ----
    $m = New-MfMessageFile 'good' $goodMessage
    $r = New-MfScratchRepo 'p'; Set-MfScopePlain $r
    Add-MfPubCase 'PUB-18' 'Authorize (non-interactive): all checks pass -> delegated record written' 0 (Invoke-MfAuthorize $r $m)
    $rec = Read-MfRecord $r
    Add-MfPubCase 'PUB-19' 'the record is of kind delegated, names D-109, has no owner phrase (never presented as a manual approval)' 0 $(if ($rec.kind -eq 'delegated' -and $rec.delegation_decision -eq 'D-109' -and -not $rec.phrase -and $rec.authorized_by -match 'not a manual owner approval') { 0 } else { 1 })
    Add-MfPubCase 'PUB-20' 'PreCommit with the delegated record and the same message file -> PASS' 0 (Invoke-MfCheckPre $r '' $m)
    Save-MfCommit $r $goodMessage @('feature.txt'); Write-MfEvidence $r
    Add-MfPubCase 'PUB-21' 'PrePush: one commit, exact scope, REAL message equals the authorized one -> PASS' 0 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'q'; Set-MfScopePlain $r; Write-MfEvidence $r -Fail 1
    $x = Invoke-MfAuthorize $r $m
    Add-MfPubCase 'PUB-22' 'Authorize with a failed Strict gate -> refused (exit 1) and NO record written' 1 $(if ($x -eq 1 -and -not (Test-Path -LiteralPath (Join-Path $r 'perf-results/publication/s1.approval.json'))) { 1 } else { 0 })

    $r = New-MfScratchRepo 'r'; Set-MfScopePlain $r
    Add-MfPubCase 'PUB-23' 'Authorize naming a decision that does not exist in DECISIONS.md -> FAIL' 1 (Invoke-MfAuthorize $r $m 'D-998')

    $r = New-MfScratchRepo 's'; Set-MfScopePlain $r
    Add-MfPubCase 'PUB-24' 'Authorize with an attribution trailer in the proposed message -> FAIL' 1 (Invoke-MfAuthorize $r (New-MfMessageFile 'trailer' "feat: x change here`n`nCo-Authored-By: Someone <a@b.c>"))

    $r = New-MfScratchRepo 't'; Set-MfScopePlain $r
    Add-MfPubCase 'PUB-25' 'Authorize while the local origin/main differs from the actual remote HEAD -> FAIL' 1 (Invoke-MfAuthorize $r $m 'D-109' 'Task 019 plan, section B (coordinator)' '0123456789abcdef0123456789abcdef01234567')

    $r = New-MfScratchRepo 'u'; Set-MfScopePlain $r; [void](Invoke-MfAuthorize $r $m); Set-Content -LiteralPath (Join-Path $r 'feature.txt') -Value 'changed after the authorization'
    Add-MfPubCase 'PUB-26' 'tree changed after the delegated authorization -> FAIL' 1 (Invoke-MfCheckPre $r '' $m)

    $r = New-MfScratchRepo 'v'; Set-MfScopePlain $r; [void](Invoke-MfAuthorize $r $m); Save-MfCommit $r "feat: a different message than authorized" @('feature.txt'); Write-MfEvidence $r
    Add-MfPubCase 'PUB-27' 'PrePush: the REAL commit message differs from the authorized one -> FAIL' 1 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'w'; Set-MfScopePlain $r; [void](Invoke-MfAuthorize $r $m)
    $f = Join-Path $r 'perf-results/publication/s1.approval.json'; $j = Get-Content -LiteralPath $f -Raw | ConvertFrom-Json; $j.coordinator_acceptance = ''; ($j | ConvertTo-Json) | Set-Content -LiteralPath $f -Encoding utf8
    Add-MfPubCase 'PUB-28' 'forged delegated record without the coordinator acceptance -> FAIL' 1 (Invoke-MfCheckPre $r '' $m)

    $r = New-MfScratchRepo 'x'; Set-MfScopePlain $r
    Add-MfPubCase 'PUB-29' 'Authorize with the test-only overrides but without MF_PUB_TEST is refused (exit 2)' 2 (Invoke-MfAuthorize $r $m -NoTestEnv)

    $r = New-MfScratchRepo 'y'; Set-MfScopePlain $r; Invoke-MfGitHere $r @('config', 'user.name', 'Someone Else')
    Add-MfPubCase 'PUB-30' 'Authorize with a wrong local identity -> FAIL' 1 (Invoke-MfAuthorize $r $m)

    $r = New-MfScratchRepo 'z'; Set-MfScopePlain $r; Set-Content -LiteralPath (Join-Path $r 'other.txt') -Value 'x'; Invoke-MfGitHere $r @('add', '--', 'other.txt')
    Add-MfPubCase 'PUB-31' 'Authorize with a file outside the scope staged -> FAIL' 1 (Invoke-MfAuthorize $r $m)

    $r = New-MfScratchRepo 'aa'; Set-MfScopePlain $r; [void](Invoke-MfAuthorize $r $m); Save-MfCommit $r $goodMessage @('feature.txt'); Set-Content -LiteralPath (Join-Path $r 'more.txt') -Value 'm'; Save-MfCommit $r 'fix: second commit' @('more.txt'); Write-MfEvidence $r
    Add-MfPubCase 'PUB-32' 'PrePush: a delegated authorization covers exactly one commit; two commits -> FAIL' 1 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'ab'; Set-MfScopeReady $r
    Add-MfPubCase 'PUB-33' 'owner-manual approval but the local origin/main differs from the actual remote HEAD -> FAIL' 1 (Invoke-MfCheckPre $r '0123456789abcdef0123456789abcdef01234567')

    $r = New-MfScratchRepo 'ac'; Set-MfScopePlain $r; [void](Invoke-MfAuthorize $r $m); Save-MfCommit $r $goodMessage @('feature.txt'); Write-MfEvidence $r
    Invoke-MfGitHere $r @('config', 'user.name', 'Someone Else'); Invoke-MfGitHere $r @('commit', '-q', '--amend', '--no-edit', '--reset-author')
    Add-MfPubCase 'PUB-34' 'PrePush: delegated record, but the commit has a wrong author/committer -> FAIL' 1 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'ad'; Set-MfScopePlain $r
    $env:MF_PUB_TEST = ''; $c35 = Invoke-MfChecker @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-Root', $r, '-RemoteHead', (Get-MfTrackedHead $r)); $env:MF_PUB_TEST = '1'
    Add-MfPubCase 'PUB-35' 'Check with -Root/-RemoteHead overrides but without MF_PUB_TEST is refused (exit 2)' 2 $c35

    $r = New-MfScratchRepo 'ae'; Set-MfScopePlain $r; [void](Invoke-MfAuthorize $r $m)
    Add-MfPubCase 'PUB-36' 'PreCommit check against a delegated record without -CommitMessageFile -> FAIL' 1 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'af'; Set-MfScopeReady $r
    Add-MfPubCase 'PUB-37' 'Authorize does not overwrite an owner-manual approval of the same scope -> refused (exit 1)' 1 (Invoke-MfAuthorize $r $m)

    $r = New-MfScratchRepo 'ag'; Set-MfScopePlain $r; $mCrlf = New-MfMessageFile 'crlf' ("feat: crlf message   `r`n`r`n`r`nbody line  `r`n"); [void](Invoke-MfAuthorize $r $mCrlf); Save-MfCommit $r ("feat: crlf message`n`nbody line") @('feature.txt'); Write-MfEvidence $r
    Add-MfPubCase 'PUB-38' 'PrePush: the message differs only by what git normalises (CRLF, trailing blanks, repeated blank lines) -> PASS' 0 (Invoke-MfCheckPush $r)
}
finally {
    $full = (Resolve-Path -LiteralPath $work).Path
    if ($full.StartsWith($tempRoot) -and (Split-Path -Leaf $full) -like 'mf-pub-test-*') {
        Get-ChildItem -LiteralPath $full -Recurse -Force -File | ForEach-Object { if ($_.IsReadOnly) { $_.IsReadOnly = $false } }
        Remove-Item -LiteralPath $full -Recurse -Force
    }
}
$env:MF_PUB_TEST = $oldPubTest
$bad = @($results | Where-Object { -not $_.ok }).Count
Write-Host "PUBLICATION TESTS: $($results.Count) cases, $bad not as expected"
exit $(if ($bad) { 1 } else { 0 })
