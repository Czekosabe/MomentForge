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
. (Join-Path $PSScriptRoot 'mf-evidence.ps1')   # the SAME validator and record writer that quality.ps1 and check-publication.ps1 use (Task 024, L-168)
# Evidence for a scratch repository: the record is built by the production writer; the hash comes from the production mechanism
# (Get-MfContentHashViaChecker: exit code + exactly one 64-hex line). $Mutate may change the record to build a defective one.
function Get-MfEvidenceBaseHead([string]$Repo) {
    # the gate runs BEFORE the commit that is pushed, so its evidence starts from origin/main (the parent of the pushed commit); without a tracked origin: HEAD
    $o = @(& git -C $Repo rev-parse --verify --quiet 'refs/remotes/origin/main' 2>$null)
    if ($LASTEXITCODE -eq 0 -and $o.Count -ge 1 -and $o[0]) { return $o[0] }
    @(& git -C $Repo rev-parse HEAD)[0]
}function Write-MfEvidence([string]$Repo, [int]$Fail = 0, [switch]$Stale, [scriptblock]$Mutate = $null) {
    $h = Get-MfContentHashViaChecker -Root $Repo -CheckerPath $checker
    $end = if ($Stale) { Get-MfSha256Text "a different tree" } else { $h }
    $start = if ($Stale) { $end } else { $h }   # -Stale: a well-formed record of ANOTHER tree (start == end, both different from this tree)
    $e = New-MfEvidenceRecord -Mode 'full' -Strict $true -ExitCode $(if ($Fail) { 1 } else { 0 }) -Pass 19 -Fail $Fail -Blocked 0 -NotRun 0 -Na 2 -HashStart $start -HashEnd $end -CommitDelta 1 -Head (Get-MfEvidenceBaseHead $Repo) -Checks (New-MfPassingChecks)
    if ($Mutate) { & $Mutate $e }
    Save-MfEvidenceRecord -Record $e -Path (Join-Path $Repo 'perf-results/last-quality-full-strict.json')
}
function Get-MfSha256Text([string]$Text) { $s = [Security.Cryptography.SHA256]::Create(); try { -join ($s.ComputeHash([Text.Encoding]::UTF8.GetBytes($Text)) | ForEach-Object { $_.ToString('X2') }) } finally { $s.Dispose() } }
function Write-MfApproval([string]$Repo, [string]$Scope) {
    $sc = Get-Content -LiteralPath (Join-Path $Repo "perf-results/publication/$Scope.scope.json") -Raw | ConvertFrom-Json
    ([pscustomobject]@{ scope = $Scope; scope_hash = $sc.scope_hash; approved = (Get-Date).ToString('o'); phrase = "PUBLIKUJ $Scope $($sc.scope_hash.Substring(0, 12))" } | ConvertTo-Json) |
        Set-Content -LiteralPath (Join-Path $Repo "perf-results/publication/$Scope.approval.json") -Encoding utf8
}
function Invoke-MfChecker([string[]]$Arguments) { $script:LastOut = (& pwsh -NoProfile -File $checker @Arguments 2>&1 | Out-String); $LASTEXITCODE }
function Add-MfPubCase([string]$Id, [string]$Name, [int]$Expected, [int]$Actual, [string]$Expect = '') {
    $ok = $Expected -eq $Actual
    if ($Expect -and $ok -and $Expected -eq 1) {
        # a rejection counts only when the INTENDED check is among the failed ones, and the evidence check (P14) did not fail unless it is the intended one (review R-02:
        # no PASS because a broken fixture failed another check first)
        $failed = @($script:LastOut -split "`r?`n" | ForEach-Object { if ($_ -match '^\[(P\d+)\b[^\]]*\] FAIL') { $Matches[1] } })
        $intended = @($failed | Where-Object { $_ -match "^($Expect)$" })
        $strayP14 = ($failed -contains 'P14') -and ($Expect -notmatch 'P14')
        if ($intended.Count -eq 0 -or $strayP14) { $ok = $false; Write-Host "    rejected for another reason: failed checks [$($failed -join ',')], intended [$Expect]" }
    }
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
    Add-MfPubCase 'PUB-04' 'missing owner approval -> FAIL' 1 (Invoke-MfCheckPre $r) 'P15'
    $r = New-MfScratchRepo 'c'; Set-MfScopeReady $r; Set-Content -LiteralPath (Join-Path $r 'feature.txt') -Value 'changed after approval'
    Add-MfPubCase 'PUB-05' 'content changed after the approval/scope was recorded -> FAIL' 1 (Invoke-MfCheckPre $r) 'P03|P14|P05'
    $r = New-MfScratchRepo 'd'; Set-MfScopeReady $r; Write-MfEvidence $r -Stale
    Add-MfPubCase 'PUB-06' 'Strict evidence from a DIFFERENT tree -> FAIL' 1 (Invoke-MfCheckPre $r) 'P14'
    $r = New-MfScratchRepo 'e'; Set-MfScopeReady $r; Write-MfEvidence $r -Fail 1
    Add-MfPubCase 'PUB-07' 'Strict gate with a FAIL -> FAIL' 1 (Invoke-MfCheckPre $r) 'P14'
    $r = New-MfScratchRepo 'f'; Set-Content -LiteralPath (Join-Path $r 'feature.txt') -Value 'ok'; New-Item -ItemType Directory -Path (Join-Path $r 'tools') | Out-Null
    Set-Content -LiteralPath (Join-Path $r 'tools/x.dll') -Value 'binary'
    [void](Invoke-MfChecker @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'feature.txt,tools', '-Root', $r)); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-08' 'forbidden content (tools/*.dll) in the scope -> FAIL' 1 (Invoke-MfCheckPre $r) 'P10'
    $r = New-MfScratchRepo 'g'; Set-MfScopeReady $r ('see ' + 'C:' + '\Users\' + 'someone\Videos')
    Add-MfPubCase 'PUB-09' 'private profile path in an added file -> FAIL' 1 (Invoke-MfCheckPre $r) 'P11'
    $r = New-MfScratchRepo 'h'; Set-MfScopeReady $r; Invoke-MfGitHere $r @('remote', 'set-url', 'origin', 'https://github.com/other/Repo.git')
    Add-MfPubCase 'PUB-10' 'unauthorized remote -> FAIL' 1 (Invoke-MfCheckPre $r) 'P01'
    $r = New-MfScratchRepo 'i'; Set-MfScopeReady $r; Set-Content -LiteralPath (Join-Path $r 'other.txt') -Value 'x'; Invoke-MfGitHere $r @('add', '--', 'other.txt')
    Add-MfPubCase 'PUB-11' 'a file outside the scope is staged -> FAIL' 1 (Invoke-MfCheckPre $r) 'P05|P04|P14'
    # PrePush
    $r = New-MfScratchRepo 'j'; Set-MfScopeReady $r; Save-MfCommit $r 'feat: add feature' @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-12' 'PrePush: one commit with exactly the scope, owner identity, clean message -> PASS' 0 (Invoke-MfCheckPush $r)

    $r = New-MfScratchRepo 'k'; Set-MfScopeReady $r; Save-MfCommit $r "feat: add feature`n`nCo-Authored-By: Claude <noreply@anthropic.com>" @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-13' 'PrePush: attribution trailer in the message -> FAIL' 1 (Invoke-MfCheckPush $r) 'P07|P09'
    $r = New-MfScratchRepo 'l'; Set-MfScopeReady $r; Invoke-MfGitHere $r @('config', 'user.name', 'Someone Else'); Save-MfCommit $r 'feat: add feature' @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-14' 'PrePush: wrong author/committer -> FAIL' 1 (Invoke-MfCheckPush $r) 'P06'
    $r = New-MfScratchRepo 'm'; Set-MfScopeReady $r; Set-Content -LiteralPath (Join-Path $r 'extra.txt') -Value 'x'; Save-MfCommit $r 'feat: add feature' @('feature.txt', 'extra.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Add-MfPubCase 'PUB-15' 'PrePush: the commit touches a file outside the approved scope -> FAIL' 1 (Invoke-MfCheckPush $r) 'P04|P05'
    $r = New-MfScratchRepo 'n'; Set-MfScopeReady $r; Save-MfCommit $r 'feat: add feature' @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Invoke-MfGitHere $r @('update-ref', 'refs/remotes/origin/main', (& git -C $r commit-tree 'HEAD^{tree}' -m 'unrelated history'))
    Add-MfPubCase 'PUB-16' 'PrePush: origin/main is not an ancestor of HEAD (rewritten history) -> FAIL' 1 (Invoke-MfCheckPush $r) 'P03'
    $r = New-MfScratchRepo 'o'; Set-MfScopeReady $r; Save-MfCommit $r 'feat: add feature' @('feature.txt'); Write-MfEvidence $r; Write-MfApproval $r 's1'
    Set-Content -LiteralPath (Join-Path $r 'later.txt') -Value 'changed after the gate ran'
    Add-MfPubCase 'PUB-17' 'PrePush: the tree changed after the Strict gate ran -> FAIL' 1 (Invoke-MfCheckPush $r) 'P14|P05'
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

    # ============================================================================================================================================
    # Task 024 (L-168): the binding of the Strict evidence to the tree. Group 1 - P14 must reject every defective record FOR THE RIGHT REASON.
    # ============================================================================================================================================
    function Invoke-MfCaptureChecker([string[]]$Arguments) { $o = (& pwsh -NoProfile -File $checker @Arguments 2>&1 | Out-String); @{ Code = $LASTEXITCODE; Out = $o } }
    function Test-MfP14Rejects([string]$Repo, [string]$Reason, [string]$Phase = 'PreCommit') {
        # exit 1 AND the P14 line is the failed one AND it names the expected reason (a rejection for another reason does not count)
        $a = @('-Action', 'Check', '-Scope', 's1', '-Phase', $Phase, '-Root', $Repo, '-SkipGateRuns', '-RemoteHead', (Get-MfTrackedHead $Repo))
        $x = Invoke-MfCaptureChecker $a
        $p14 = @($x.Out -split "`r?`n" | Where-Object { $_ -match '^\[P14\b[^\]]*\] FAIL' })
        if ($x.Code -eq 1 -and $p14.Count -eq 1 -and $p14[0] -match $Reason) { 1 } else { Write-Host "    (exit $($x.Code); P14 line: $($p14 -join ' / '))"; 99 }
    }
    $refused = 'REFUSED: -Root are test-only overrides (scratch repositories); the real check needs live values'

    $r = New-MfScratchRepo 'p14a'; Set-MfScopeReady $r
    Add-MfPubCase 'PUB-39' 'P14 control: a well-formed full evidence on the same tree is accepted (the rejections below are not a broken helper)' 0 (Invoke-MfCheckPre $r)

    $r = New-MfScratchRepo 'p14b'; Set-MfScopePlain $r; Write-MfEvidence $r -Mutate { param($e) $e.content_hash_start = $refused; $e.content_hash_end = $refused }
    Add-MfPubCase 'PUB-40' 'PUB-HASH-NEG: both hash fields hold the SAME REFUSED sentence (exactly the L-168 defect) -> P14 FAIL' 1 (Test-MfP14Rejects $r 'not a 64-character SHA-256')

    $r = New-MfScratchRepo 'p14c'; Set-MfScopePlain $r; Write-MfEvidence $r -Mutate { param($e) $e.Remove('content_hash_start'); $e.Remove('content_hash_end') }
    Add-MfPubCase 'PUB-41' 'PUB-HASH-NEG: no hash fields at all -> P14 FAIL' 1 (Test-MfP14Rejects $r "missing field 'content_hash_start'")

    $r = New-MfScratchRepo 'p14d'; Set-MfScopePlain $r; Write-MfEvidence $r -Mutate { param($e) $e.content_hash_start = $e.content_hash_start.ToLower(); $e.content_hash_end = $e.content_hash_end.Substring(0, 63) }
    Add-MfPubCase 'PUB-42' 'PUB-HASH-NEG: malformed hashes (lower case, 63 characters) -> P14 FAIL' 1 (Test-MfP14Rejects $r 'not a 64-character SHA-256')

    $r = New-MfScratchRepo 'p14e'; Set-MfScopePlain $r; Write-MfEvidence $r -Mutate { param($e) $e.Remove('fail') }
    Add-MfPubCase 'PUB-43' 'PUB-HASH-NEG: a mandatory numeric field is missing (it must NOT be read as 0) -> P14 FAIL' 1 (Test-MfP14Rejects $r "missing field 'fail'")

    $r = New-MfScratchRepo 'p14f'; Set-MfScopePlain $r; Write-MfEvidence $r -Mutate { param($e) $e.blocked = '0'; $e.strict = 'true' }
    Add-MfPubCase 'PUB-44' 'PUB-HASH-NEG: wrong field types (numeric and boolean written as strings) -> P14 FAIL' 1 (Test-MfP14Rejects $r 'is not an integer|is not a boolean')

    $r = New-MfScratchRepo 'p14g'; Set-MfScopePlain $r; Write-MfEvidence $r -Mutate { param($e) $e.only = @('Q-20') }
    Add-MfPubCase 'PUB-45' 'PUB-BIND-R: partial run (-Only) is not full evidence -> P14 FAIL' 1 (Test-MfP14Rejects $r 'restricted with -Only')

    $r = New-MfScratchRepo 'p14h'; Set-MfScopePlain $r; Write-MfEvidence $r -Mutate { param($e) $e.Remove('schema'); $e.Remove('only'); $e.Remove('skip'); $e.Remove('commit_delta') }
    Add-MfPubCase 'PUB-46' 'PUB-BIND-R: a legacy (pre-schema-2) record -> P14 FAIL' 1 (Test-MfP14Rejects $r "missing field 'schema'")

    $r = New-MfScratchRepo 'p14i'; Set-MfScopePlain $r; Write-MfEvidence $r -Mutate { param($e) $e.content_hash_start = (Get-MfSha256Text 'tree before'); }
    Add-MfPubCase 'PUB-47' 'PUB-BIND-R: the tree changed DURING the gate (start hash != end hash, both well-formed) -> P14 FAIL' 1 (Test-MfP14Rejects $r 'changed while the gate was running')

    $r = New-MfScratchRepo 'p14j'; Set-MfScopePlain $r; Write-MfEvidence $r -Stale
    Add-MfPubCase 'PUB-48' 'PUB-BIND-R: well-formed evidence of a DIFFERENT tree -> P14 FAIL' 1 (Test-MfP14Rejects $r 'CHANGED since the gate ran')

    $r = New-MfScratchRepo 'p14k'; Set-MfScopePlain $r; $f = Join-Path $r 'perf-results/last-quality-full-strict.json'; Set-Content -LiteralPath $f -Value '{ "mode": "full", '
    Add-MfPubCase 'PUB-49' 'PUB-HASH-NEG: the evidence file is truncated / not JSON -> P14 FAIL' 1 (Test-MfP14Rejects $r 'not valid JSON')

    # the commit differs from what the evidence describes while the working directory still matches it (staged variant committed, working file restored)
    $r = New-MfScratchRepo 'p14l'; Set-MfScopePlain $r
    Set-Content -LiteralPath (Join-Path $r 'feature.txt') -Value 'variant that is committed'; Invoke-MfGitHere $r @('add', '--', 'feature.txt')
    Set-Content -LiteralPath (Join-Path $r 'feature.txt') -Value 'feature'; Invoke-MfGitHere $r @('commit', '-q', '-m', 'feat: add feature')
    Add-MfPubCase 'PUB-50' 'PUB-BIND-R: PrePush where the working directory equals the evidence but the COMMIT holds different content -> P14 FAIL (HEAD-bound)' 1 (Test-MfP14Rejects $r 'does NOT describe the content stored in HEAD' 'PrePush')

    # ============================================================================================================================================
    # Group 2 - the production mechanism, with NO MF_PUB_TEST and NO -Root for the repository's own scripts. The scratch repository carries its own copy of
    # the scripts, so quality.ps1 and the checker run exactly as in the real repository (their own repository root is the default).
    # ============================================================================================================================================
    $scriptSrc = $PSScriptRoot
    function New-MfProdScratch([string]$Name) {
        $p = New-MfScratchRepo $Name
        New-Item -ItemType Directory -Path (Join-Path $p 'scripts') -Force | Out-Null
        foreach ($s in 'quality.ps1', 'mf-evidence.ps1', 'check-publication.ps1', 'check-no-workflows.ps1', 'env.ps1', 'measure-lib.ps1') { Copy-Item -LiteralPath (Join-Path $scriptSrc $s) -Destination (Join-Path $p "scripts/$s") }
        Invoke-MfGitHere $p @('add', '-A'); Invoke-MfGitHere $p @('commit', '-q', '-m', 'scripts')
        Invoke-MfGitHere $p @('update-ref', 'refs/remotes/origin/main', 'HEAD')
        $p
    }
    function Invoke-MfProdQuality([string]$Repo) {
        # the real quality.ps1 of the scratch repository; environment exactly as in production except that the resource precheck is owned by this test run
        $saved = @{ T = $env:MF_PUB_TEST; G = $env:MF_RESOURCE_GUARDED }
        Remove-Item Env:MF_PUB_TEST -ErrorAction SilentlyContinue; $env:MF_RESOURCE_GUARDED = '1'
        try { $o = (& pwsh -NoProfile -File (Join-Path $Repo 'scripts/quality.ps1') -Mode full -Strict -Only Q-20 2>&1 | Out-String); $c = $LASTEXITCODE }
        finally { $env:MF_PUB_TEST = $saved.T; $env:MF_RESOURCE_GUARDED = $saved.G }
        @{ Code = $c; Out = $o; Record = $(if (Test-Path -LiteralPath (Join-Path $Repo 'perf-results/last-quality-full-strict.json')) { Get-Content -LiteralPath (Join-Path $Repo 'perf-results/last-quality-full-strict.json') -Raw | ConvertFrom-Json } else { $null }) }
    }
    function Invoke-MfNoTestEnv([string[]]$Arguments) {
        $old = $env:MF_PUB_TEST; Remove-Item Env:MF_PUB_TEST -ErrorAction SilentlyContinue
        try { $o = (& pwsh -NoProfile -File $checker @Arguments 2>&1 | Out-String); @{ Code = $LASTEXITCODE; Out = $o } } finally { $env:MF_PUB_TEST = $old }
    }

    $pr = New-MfProdScratch 'prod1'
    $q = Invoke-MfProdQuality $pr
    $cmt = (& pwsh -NoProfile -File (Join-Path $pr 'scripts/check-publication.ps1') -Action CommitHash)   # production call, no overrides, committed content
    $okHash = ($q.Code -eq 0) -and $q.Record -and (Test-MfSha256Hex $q.Record.content_hash_start) -and ($q.Record.content_hash_start -ceq $q.Record.content_hash_end) -and ($q.Record.content_hash_end -ceq $cmt) -and $q.Record.integrity -eq 'ok' -and $q.Record.schema -eq 2
    Add-MfPubCase 'PUB-51' 'PUB-HASH-R: the REAL quality.ps1 (no MF_PUB_TEST, no -Root) stores two valid, equal SHA-256 values that equal the committed tree hash' 0 $(if ($okHash) { 0 } else { Write-Host "    exit $($q.Code); record: $($q.Record | ConvertTo-Json -Compress)"; 1 })

    $x = Invoke-MfNoTestEnv @('-Action', 'ContentHash')
    Add-MfPubCase 'PUB-52' 'PUB-HASH-R: the checker ContentHash of this repository (no overrides) prints exactly one valid hash and exits 0' 0 $(if ($x.Code -eq 0 -and (Test-MfSha256Hex $x.Out.Trim()) -and @($x.Out -split "`r?`n" | Where-Object { $_ }).Count -eq 1) { 0 } else { 1 })

    $x = Invoke-MfNoTestEnv @('-Action', 'ContentHash', '-Root', $pr)
    $rejected = $false; try { $null = ConvertTo-MfSingleHash -Output @($x.Out.Trim()) -ExitCode $x.Code } catch { $rejected = $true }
    Add-MfPubCase 'PUB-53' 'PUB-HASH-NEG: ContentHash with an explicit -Root outside the test environment is refused (exit 2) and its output is NOT accepted as a hash' 2 $(if ($rejected) { $x.Code } else { 0 })

    # PUB-54 (rewritten, review R-03): EVERY test-only override is tried ONE BY ONE, under every wrong MF_PUB_TEST value, against a PREPARED scope in a scratch repository (so
    # a missing scope can not be the reason for exit 2); the guard must answer exit 2 AND say "REFUSED:" AND name exactly the override that was used.
    $modes = @(@('(unset)', ''), @('0', '0'), @('true', 'true'), @('yes', 'yes'))
    $ovr = @(@('Root', @('-Action', 'ContentHash', '-Root', $pr)),
        @('EvidencePath', @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-EvidencePath', (Join-Path $pr 'x.json'))),
        @('SkipGateRuns', @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-SkipGateRuns')),
        @('RemoteHead', @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-RemoteHead', ('a' * 40))),
        @('OwnerName', @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-OwnerName', 'someone-else')),
        @('AuthorizedRemote', @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-AuthorizedRemote', 'https://example.invalid/x.git')))
    $pr54 = New-MfProdScratch 'prod54'
    Set-Content -LiteralPath (Join-Path $pr54 'feature.txt') -Value 'feature'
    $prep54 = & pwsh -NoProfile -File (Join-Path $pr54 'scripts/check-publication.ps1') -Action Prepare -Scope s1 -Include feature.txt 2>&1 | Out-String
    $scopeOk54 = Test-Path -LiteralPath (Join-Path $pr54 'perf-results/publication/s1.scope.json')
    $problems54 = New-Object System.Collections.Generic.List[string]
    if (-not $scopeOk54) { $problems54.Add("the scope of the scratch repository was not prepared: $prep54") }
    foreach ($m in $modes) {
        $old = $env:MF_PUB_TEST; if ($m[1] -eq '') { Remove-Item Env:MF_PUB_TEST -ErrorAction SilentlyContinue } else { $env:MF_PUB_TEST = $m[1] }
        try {
            foreach ($o in $ovr) {
                $argv = @($o[1]) | ForEach-Object { if ($_ -eq $pr) { $pr54 } else { $_ } }
                $text = (& pwsh -NoProfile -File (Join-Path $pr54 'scripts/check-publication.ps1') @argv 2>&1 | Out-String); $code = $LASTEXITCODE
                if ($code -ne 2 -or $text -notmatch "REFUSED: -[A-Za-z, -]*\b$($o[0])\b") { $problems54.Add("MF_PUB_TEST='$($m[1])' -$($o[0]): exit $code, text [$($text.Trim().Substring(0, [Math]::Min(120, $text.Trim().Length)))]") }
            }
        } finally { $env:MF_PUB_TEST = $old }
    }
    # control: the very same override IS accepted when MF_PUB_TEST is exactly 1 (so the refusals above are the guard, not a broken command line)
    $old = $env:MF_PUB_TEST; $env:MF_PUB_TEST = '1'
    try { $ctl = (& pwsh -NoProfile -File (Join-Path $pr54 'scripts/check-publication.ps1') -Action Check -Scope s1 -Phase PreCommit -SkipGateRuns -RemoteHead ('a' * 40) 2>&1 | Out-String) } finally { $env:MF_PUB_TEST = $old }
    if ($ctl -match 'REFUSED:') { $problems54.Add('control: MF_PUB_TEST=1 was refused as well') }
    foreach ($pb in $problems54) { Write-Host "    $pb" }
    Add-MfPubCase 'PUB-54' 'every test-only override (-Root, -EvidencePath, -SkipGateRuns, -RemoteHead, -OwnerName, -AuthorizedRemote), one by one, is refused with REFUSED: naming it, unless MF_PUB_TEST is exactly 1 (prepared scope: the refusal is the guard)' 0 $(if ($problems54.Count -eq 0) { 0 } else { 1 })
    # tree changes DURING the real gate: the stub of Q-20 (scratch fixture) modifies the tree while quality.ps1 is running
    $pr2 = New-MfProdScratch 'prod2'
    Set-Content -LiteralPath (Join-Path $pr2 'scripts/check-no-workflows.ps1') -Value "param([string]`$Root = '')`nAdd-Content -LiteralPath (Join-Path (Split-Path -Parent `$PSScriptRoot) 'drift.txt') -Value 'changed while the gate runs'`nexit 0"
    Invoke-MfGitHere $pr2 @('add', '-A'); Invoke-MfGitHere $pr2 @('commit', '-q', '-m', 'stub'); Invoke-MfGitHere $pr2 @('update-ref', 'refs/remotes/origin/main', 'HEAD')
    $q2 = Invoke-MfProdQuality $pr2
    $probs = if ($q2.Record) { @(Test-MfEvidenceAcceptable $q2.Record) } else { @('no record') }
    $okDrift = ($q2.Code -eq 1) -and $q2.Record -and $q2.Record.exit_code -eq 1 -and $q2.Record.integrity -match 'CHANGED while the gate was running' -and $q2.Out -match '\[EVIDENCE\] FAIL' -and $probs.Count -gt 0
    Add-MfPubCase 'PUB-55' 'PUB-HASH-NEG: a file changes while the real gate runs -> quality exits 1, the record says exit_code 1 and is not acceptable evidence' 0 $(if ($okDrift) { 0 } else { Write-Host "    exit $($q2.Code); record: $($q2.Record | ConvertTo-Json -Compress)"; 1 })

    # ContentHash fails with a non-zero exit code (the git index is corrupt): the failure is recorded, nothing is stored as a hash
    $pr3 = New-MfProdScratch 'prod3'
    [IO.File]::WriteAllBytes((Join-Path $pr3 '.git/index'), [byte[]](1..64))
    $q3 = Invoke-MfProdQuality $pr3
    $probs3 = if ($q3.Record) { @(Test-MfEvidenceAcceptable $q3.Record) } else { @('no record') }
    $okIdx = ($q3.Code -eq 1) -and $q3.Record -and $q3.Record.exit_code -eq 1 -and $q3.Record.integrity -match 'unavailable' -and -not (Test-MfSha256Hex $q3.Record.content_hash_start) -and $probs3.Count -gt 0
    Add-MfPubCase 'PUB-56' 'PUB-HASH-NEG: ContentHash exits non-zero (corrupt index) -> quality exits 1, the record is invalid, no hash is invented' 0 $(if ($okIdx) { 0 } else { Write-Host "    exit $($q3.Code); record: $($q3.Record | ConvertTo-Json -Compress)"; 1 })

    # the validator itself, with the exit code and output shapes a failing process can produce
    $h0 = Get-MfSha256Text 'x'
    $shapes = @(@('REFUSED sentence', @($refused), 0), @('non-zero exit with a valid-looking hash', @($h0), 2), @('empty output', @(), 0), @('two hashes', @($h0, $h0), 0), @('hash plus a warning line', @($h0, 'WARNING: x'), 0), @('lower case', @($h0.ToLower()), 0), @('63 characters', @($h0.Substring(1)), 0), @('65 characters', @($h0 + 'A'), 0), @('whitespace padded', @(" $h0"), 0), @('non-hex character', @($h0.Substring(1) + 'G'), 0), @('an error record', @($h0, [System.Management.Automation.ErrorRecord]::new([Exception]::new('boom'), 'x', 'NotSpecified', $null)), 0))
    $leaks = @($shapes | Where-Object { $acc = $true; try { $null = ConvertTo-MfSingleHash -Output $_[1] -ExitCode $_[2] } catch { $acc = $false }; $acc } | ForEach-Object { $_[0] })
    $okOne = $false; try { $okOne = ((ConvertTo-MfSingleHash -Output @($h0) -ExitCode 0) -ceq $h0) } catch { }
    Add-MfPubCase 'PUB-57' 'PUB-HASH-NEG: the shared validator accepts exactly ONE well-formed hash with exit 0 and rejects 11 other output/exit shapes' 0 $(if ($okOne -and $leaks.Count -eq 0) { 0 } else { Write-Host "    accepted by mistake: $($leaks -join ', ')"; 1 })

    # ============================================================================================================================================
    # Group 3 - the complete non-interactive path Authorize -> PreCommit -> PrePush with evidence from the production writer and hash mechanism.
    # The scratch carries its own scripts (no -Root); only -RemoteHead and -SkipGateRuns (no network, no docs gate in a scratch) use the test environment.
    # ============================================================================================================================================
    $pr4 = New-MfProdScratch 'prod4'
    $checker4 = Join-Path $pr4 'scripts/check-publication.ps1'
    function Invoke-MfChecker4([string[]]$Arguments) { $old = $env:MF_PUB_TEST; $env:MF_PUB_TEST = '1'; try { $o = (& pwsh -NoProfile -File $checker4 @Arguments 2>&1 | Out-String); @{ Code = $LASTEXITCODE; Out = $o } } finally { $env:MF_PUB_TEST = $old } }
    Set-Content -LiteralPath (Join-Path $pr4 'feature.txt') -Value 'feature'
    $head4 = @(& git -C $pr4 rev-parse 'refs/remotes/origin/main')[0]
    $prep = Invoke-MfChecker4 @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'feature.txt')
    $h4 = Get-MfContentHashViaChecker -Root $pr4 -CheckerPath $checker4
    Save-MfEvidenceRecord -Path (Join-Path $pr4 'perf-results/last-quality-full-strict.json') -Record (New-MfEvidenceRecord -Mode 'full' -Strict $true -ExitCode 0 -Pass 19 -Fail 0 -Blocked 0 -NotRun 0 -Na 2 -HashStart $h4 -HashEnd $h4 -CommitDelta 1 -Head $head4 -Checks (New-MfPassingChecks))
    $m4 = New-MfMessageFile 'p4' $goodMessage
    $a4 = Invoke-MfChecker4 @('-Action', 'Authorize', '-Scope', 's1', '-SkipGateRuns', '-RemoteHead', $head4, '-DelegationDecision', 'D-109', '-CoordinatorAcceptance', 'Task 024 plan, section L (coordinator)', '-CommitMessageFile', $m4)
    $c4 = Invoke-MfChecker4 @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-SkipGateRuns', '-RemoteHead', $head4, '-CommitMessageFile', $m4)
    Save-MfCommit $pr4 $goodMessage @('feature.txt')
    $p4 = Invoke-MfChecker4 @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PrePush', '-SkipGateRuns', '-RemoteHead', $head4)
    $rec4 = Read-MfRecord $pr4
    $ok4 = $prep.Code -eq 0 -and $a4.Code -eq 0 -and $c4.Code -eq 0 -and $p4.Code -eq 0 -and $rec4.kind -eq 'delegated' -and (Test-MfSha256Hex $rec4.content_hash) -and $rec4.content_hash -ceq $h4 -and $p4.Out -match '\[P14\b[^\]]*\] PASS.*HEAD commit content and working tree'
    Add-MfPubCase 'PUB-58' 'PUB-BIND-R: full non-interactive Authorize -> PreCommit -> PrePush with production evidence; the evidence is bound to HEAD content and the record to the tree hash' 0 $(if ($ok4) { 0 } else { Write-Host "    prepare $($prep.Code) authorize $($a4.Code) precommit $($c4.Code) prepush $($p4.Code)"; Write-Host ($a4.Out + $c4.Out + $p4.Out); 1 })

    # same path, but the COMMIT differs from the authorized tree while the scope file list is identical
    $pr5 = New-MfProdScratch 'prod5'
    $checker4 = Join-Path $pr5 'scripts/check-publication.ps1'
    Set-Content -LiteralPath (Join-Path $pr5 'feature.txt') -Value 'feature'
    $head5 = @(& git -C $pr5 rev-parse 'refs/remotes/origin/main')[0]
    [void](Invoke-MfChecker4 @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'feature.txt'))
    $h5 = Get-MfContentHashViaChecker -Root $pr5 -CheckerPath $checker4
    Save-MfEvidenceRecord -Path (Join-Path $pr5 'perf-results/last-quality-full-strict.json') -Record (New-MfEvidenceRecord -Mode 'full' -Strict $true -ExitCode 0 -Pass 19 -Fail 0 -Blocked 0 -NotRun 0 -Na 2 -HashStart $h5 -HashEnd $h5 -CommitDelta 1 -Head $head5 -Checks (New-MfPassingChecks))
    $a5 = Invoke-MfChecker4 @('-Action', 'Authorize', '-Scope', 's1', '-SkipGateRuns', '-RemoteHead', $head5, '-DelegationDecision', 'D-109', '-CoordinatorAcceptance', 'Task 024 plan, section L (coordinator)', '-CommitMessageFile', $m4)
    Set-Content -LiteralPath (Join-Path $pr5 'feature.txt') -Value 'tampered variant'; Invoke-MfGitHere $pr5 @('add', '--', 'feature.txt')
    Set-Content -LiteralPath (Join-Path $pr5 'feature.txt') -Value 'feature'; Invoke-MfGitHere $pr5 @('commit', '-q', '-m', $goodMessage)
    $p5 = Invoke-MfChecker4 @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PrePush', '-SkipGateRuns', '-RemoteHead', $head5)
    $bad5 = @($p5.Out -split "`r?`n" | Where-Object { $_ -match '^\[(P05|P14|P15)\b[^\]]*\] FAIL' })
    Add-MfPubCase 'PUB-59' 'PUB-BIND-R: authorized scope and message match, but the committed content differs from the authorized tree -> PrePush FAIL (P05, P14 and P15 all reject)' 1 $(if ($a5.Code -eq 0 -and $p5.Code -eq 1 -and $bad5.Count -eq 3) { 1 } else { Write-Host "    authorize $($a5.Code) prepush $($p5.Code) failed: $($bad5 -join ' / ')"; 99 })

    # Task 024 closure: PrePush must hash the committed scope in ORDINAL order exactly like Prepare (culture-aware sorting put 'docs/adr/...' before 'docs/HANDOFF.md'
    # and made P05 fail for a correct commit). Three paths whose ordinal and culture orders differ; the full path Authorize -> PreCommit -> commit -> PrePush must pass.
    $pr6 = New-MfProdScratch 'prod6'
    $checker4 = Join-Path $pr6 'scripts/check-publication.ps1'
    New-Item -ItemType Directory -Path (Join-Path $pr6 'docs/adr') -Force | Out-Null
    $f6 = @('docs/HANDOFF.md', 'docs/KNOWN_ISSUES.md', 'docs/adr/0001-x.md')
    foreach ($x6 in $f6) { Set-Content -LiteralPath (Join-Path $pr6 $x6) -Value "content of $x6" }
    $head6 = @(& git -C $pr6 rev-parse 'refs/remotes/origin/main')[0]
    $prep6 = Invoke-MfChecker4 @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'docs')
    $h6 = Get-MfContentHashViaChecker -Root $pr6 -CheckerPath $checker4
    Save-MfEvidenceRecord -Path (Join-Path $pr6 'perf-results/last-quality-full-strict.json') -Record (New-MfEvidenceRecord -Mode 'full' -Strict $true -ExitCode 0 -Pass 19 -Fail 0 -Blocked 0 -NotRun 0 -Na 2 -HashStart $h6 -HashEnd $h6 -CommitDelta 1 -Head $head6 -Checks (New-MfPassingChecks))
    $m6 = New-MfMessageFile 'p6' $goodMessage
    $a6 = Invoke-MfChecker4 @('-Action', 'Authorize', '-Scope', 's1', '-SkipGateRuns', '-RemoteHead', $head6, '-DelegationDecision', 'D-109', '-CoordinatorAcceptance', 'Task 024 closure (coordinator)', '-CommitMessageFile', $m6)
    $c6 = Invoke-MfChecker4 @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PreCommit', '-SkipGateRuns', '-RemoteHead', $head6, '-CommitMessageFile', $m6)
    Save-MfCommit $pr6 $goodMessage $f6
    $p6 = Invoke-MfChecker4 @('-Action', 'Check', '-Scope', 's1', '-Phase', 'PrePush', '-SkipGateRuns', '-RemoteHead', $head6)
    Add-MfPubCase 'PUB-82' 'PUB-HASH-R (publication fix): a scope whose ordinal and culture sort orders differ (docs/HANDOFF.md, docs/KNOWN_ISSUES.md, docs/adr/...) passes Authorize -> PreCommit -> PrePush (P05 hashes in ordinal order)' 0 $(if ($prep6.Code -eq 0 -and $a6.Code -eq 0 -and $c6.Code -eq 0 -and $p6.Code -eq 0) { 0 } else { Write-Host "    prepare $($prep6.Code) authorize $($a6.Code) precommit $($c6.Code) prepush $($p6.Code)"; Write-Host ($p6.Out -split "`r?`n" | Where-Object { $_ -match 'FAIL' } | Out-String); 1 })

    # ============================================================================================================================================
    # Task 024 remediation (review R-01, R-03, R-04, R-05, R-06): every case names the REASON it expects (a rejection for another reason is a FAIL of the test).
    # ============================================================================================================================================
    $rs = New-MfScratchRepo 'rem1'; Set-MfScopeReady $rs
    $evFile = Join-Path $rs 'perf-results/last-quality-full-strict.json'
    $validText = [IO.File]::ReadAllText($evFile)
    function Set-MfEvidenceText([string]$Text) { [IO.File]::WriteAllText($evFile, $Text, [Text.UTF8Encoding]::new($false)) }
    foreach ($case in @(
            @('PUB-60', 'JSON null', 'null', 'holds JSON null'),
            @('PUB-61', 'an empty file', '', 'file is empty'),
            @('PUB-62', 'only white space', "  `r`n ", 'file is empty'),
            @('PUB-63', 'an empty JSON array', '[]', 'not one record object'),
            @('PUB-64', 'a VALID record wrapped in a one-element array', "[$validText]", 'not one record object'),
            @('PUB-65', 'a JSON string', '"full strict"', 'not one record object'),
            @('PUB-66', 'a JSON number', '0', 'not one record object'),
            @('PUB-67', 'a JSON boolean', 'true', 'not one record object'),
            @('PUB-68', 'an empty JSON object', '{}', "missing field 'schema'"))) {
        Set-MfEvidenceText $case[2]
        Add-MfPubCase $case[0] "PUB-HASH-NEG (R-01): evidence file = $($case[1]) -> P14 FAIL with its OWN reason ($($case[3])), not an incidental exception" 1 (Test-MfP14Rejects $rs $case[3])
    }
    Set-MfEvidenceText $validText
    Add-MfPubCase 'PUB-69' 'control: the untouched valid record is accepted again (PUB-60..68 were not caused by a broken helper)' 0 (Invoke-MfCheckPre $rs)

    # a run made on top of ANOTHER commit than the one the scope starts from (another generation of the code)
    Write-MfEvidence $rs -Mutate { param($e) $e.head = ('a' * 40) }
    Add-MfPubCase 'PUB-70' 'PUB-BIND-R (R-06): the evidence was produced on top of a different commit -> P14 FAIL (another generation of the code)' 1 (Test-MfP14Rejects $rs 'another generation of the code')
    Write-MfEvidence $rs -Mutate { param($e) $e.head = 'scratch' }
    Add-MfPubCase 'PUB-71' 'PUB-HASH-NEG (R-06): the head field is not a commit id -> P14 FAIL' 1 (Test-MfP14Rejects $rs 'not a git commit id')
    Write-MfEvidence $rs -Mutate { param($e) $e.checks = @($e.checks | Where-Object { $_.id -ne 'Q-22' }) ; $e.pass = 18 }
    Add-MfPubCase 'PUB-72' 'PUB-BIND-R (R-06): the Q-22 row is missing from the evidence (rows, not only totals, are checked) -> P14 FAIL' 1 (Test-MfP14Rejects $rs 'required check Q-22 is missing')
    Write-MfEvidence $rs -Mutate { param($e) $c = @($e.checks); $c[3] = [ordered]@{ id = 'Q-03'; status = 'N/A' }; $e.checks = $c; $e.pass = 18; $e.na = 3 }
    Add-MfPubCase 'PUB-73' 'PUB-BIND-R (R-06): a required check is N/A instead of PASS (the totals are consistent) -> P14 FAIL' 1 (Test-MfP14Rejects $rs 'required check Q-03 is N/A, not PASS')
    Write-MfEvidence $rs -Mutate { param($e) $e.integrity = 'the tree CHANGED while the gate was running' }
    Add-MfPubCase 'PUB-74' 'PUB-BIND-R (R-06): integrity is not ok although exit_code is 0 -> P14 FAIL' 1 (Test-MfP14Rejects $rs "integrity is '")
    # PrePush: the evidence must start from the PARENT of the commit that is pushed
    $rp = New-MfScratchRepo 'rem2'; Set-MfScopeReady $rp
    Write-MfEvidence $rp -Mutate { param($e) $e.head = ('b' * 40) }
    Save-MfCommit $rp 'feat: add feature' @('feature.txt')
    Add-MfPubCase 'PUB-75' 'PUB-BIND-R (R-06): PrePush, the evidence started from a commit that is not the parent of the pushed commit -> P14 FAIL' 1 (Test-MfP14Rejects $rp 'another generation of the code' 'PrePush')

    # R-04: the hash validator is exact (a trailing line feed is not a hash)
    $h0 = Get-MfSha256Text 'lf'
    $lfAccepted = $true; try { $null = ConvertTo-MfSingleHash -Output @("$h0`n") -ExitCode 0 } catch { $lfAccepted = $false }
    Add-MfPubCase 'PUB-76' 'PUB-HASH-NEG (R-04): 64 hex characters followed by a line feed are NOT a hash' 0 $(if (-not $lfAccepted -and -not (Test-MfSha256Hex "$h0`n") -and (Test-MfSha256Hex $h0)) { 0 } else { 1 })

    # R-05: the hash of a tree with non-ASCII file names does not depend on the console code page or the culture
    $ra = New-MfScratchRepo 'rem3'
    Set-Content -LiteralPath (Join-Path $ra ('nowy ' + [char]0x017C + [char]0x00F3 + [char]0x0142 + [char]0x0107 + '.txt')) -Value 'x'
    Set-Content -LiteralPath (Join-Path $ra 'B_file.txt') -Value 'x'; Set-Content -LiteralPath (Join-Path $ra 'a-file.txt') -Value 'x'
    function Get-MfHashUnder([string]$Cp, [string]$Culture) {
        $cmd = "chcp $Cp >nul & pwsh -NoProfile -Command `"[Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::GetCultureInfo('$Culture'); & '$checker' -Action ContentHash -Root '$ra'`""
        $o = (& cmd /c $cmd 2>&1 | Out-String).Trim(); $o
    }
    $hUtf = Get-MfHashUnder '65001' 'en-US'; $h852 = Get-MfHashUnder '852' 'pl-PL'; $h437 = Get-MfHashUnder '437' 'de-DE'
    Add-MfPubCase 'PUB-77' 'PUB-HASH-R (R-05): the tree hash with non-ASCII and mixed-case names is identical under code pages 65001/852/437 and cultures en-US/pl-PL/de-DE' 0 $(if ((Test-MfSha256Hex $hUtf) -and $hUtf -ceq $h852 -and $hUtf -ceq $h437) { 0 } else { Write-Host "    $hUtf / $h852 / $h437"; 1 })
    Invoke-MfGitHere $ra @('add', '-A'); Invoke-MfGitHere $ra @('commit', '-q', '-m', 'non-ascii names')
    $wt = (& pwsh -NoProfile -File $checker -Action ContentHash -Root $ra | Out-String).Trim(); $cm = (& pwsh -NoProfile -File $checker -Action CommitHash -Root $ra | Out-String).Trim()
    Add-MfPubCase 'PUB-78' 'PUB-HASH-R (R-05): after the commit the working-tree hash equals the commit-tree hash for non-ASCII names' 0 $(if ((Test-MfSha256Hex $wt) -and $wt -ceq $cm) { 0 } else { Write-Host "    $wt / $cm"; 1 })

    # R-06: two index entries that differ only by case make the hash ambiguous: refused (never merged into one line)
    $rc = New-MfScratchRepo 'rem4'
    $blob = (@('x') | & git -C $rc hash-object -w --stdin)
    Invoke-MfGitHere $rc @('update-index', '--add', '--cacheinfo', "100644,$blob,Case.txt"); Invoke-MfGitHere $rc @('update-index', '--add', '--cacheinfo', "100644,$blob,case.txt")
    Invoke-MfGitHere $rc @('commit', '-q', '-m', 'two paths that differ only by case')
    $cc = (& pwsh -NoProfile -File $checker -Action CommitHash -Root $rc 2>&1 | Out-String); $ccCode = $LASTEXITCODE
    Add-MfPubCase 'PUB-79' 'PUB-HASH-NEG (R-06): paths that differ only by case -> no hash is produced (exit != 0, reason stated)' 0 $(if ($ccCode -ne 0 -and $cc -match 'differ only by case' -and -not (Test-MfSha256Hex $cc.Trim())) { 0 } else { Write-Host "    exit $ccCode text [$cc]"; 1 })

    # L-180 d: a NON-ASCII file name in the scope must be hashed by its real name; a change of its content after the approval must be detected by the scope hash (it used to be
    # hashed as DELETED on both sides, i.e. blind)
    $rn = New-MfScratchRepo 'rem5'
    $nonAscii = ([string][char]0x017C) + [char]0x00F3 + [char]0x0142 + [char]0x0107 + '.txt'
    Set-Content -LiteralPath (Join-Path $rn $nonAscii) -Value 'first'
    [void](Invoke-MfChecker @('-Action', 'Prepare', '-Scope', 's1', '-Include', $nonAscii, '-Root', $rn))
    Write-MfEvidence $rn; Write-MfApproval $rn 's1'
    $recN = Get-Content -LiteralPath (Join-Path $rn 'perf-results/publication/s1.scope.json') -Raw | ConvertFrom-Json
    Set-Content -LiteralPath (Join-Path $rn $nonAscii) -Value 'second, changed after the approval'
    Write-MfEvidence $rn
    Add-MfPubCase 'PUB-80' 'SCOPE-NONASCII (L-180 d): a non-ASCII file in the scope is recorded by its real name and a content change after the approval is detected by the scope hash (P03/P05) -> FAIL' 1 (Invoke-MfCheckPre $rn) 'P03|P05'
    Add-MfPubCase 'PUB-81' 'SCOPE-NONASCII: the recorded scope lists the real name (no escaped "\nnn" form)' 0 $(if (@($recN.files) -ccontains $nonAscii -and (@($recN.files) -join '|') -notmatch '\\\d{3}') { 0 } else { Write-Host "    files: $(@($recN.files) -join ' | ')"; 1 })

    # ---- P11: the ONE audited synthetic datum (D-267, L-276). Every fixture is made up; private-looking strings are assembled at run time so that this test file itself holds no
    # scanned datum. The real hotkeys script supplies the audited line; mutations of it must NOT be excused, and every other private datum must still fail P11.
    $realHk = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'measure-ui-hotkeys.ps1'))
    $fakePath = 'C:' + '\Users\' + 'nobody'
    $fakeMail = 'fixture.user' + '@' + 'gmail.com'
    $dm = [regex]::Match($realHk, '(?i)C:\\Users\\[^\\\s]+')
    $auditedLineStart = $realHk.LastIndexOf("`n", $dm.Index) + 1
    $auditedLine = $realHk.Substring($auditedLineStart, $realHk.IndexOf("`n", $dm.Index) - $auditedLineStart)
    $p11Row = '| D-267 | scratch copy of the audited-exception decision (tests only): scripts/measure-ui-hotkeys.ps1 | Task | ZATWIERDZONA (tests only) |'
    function New-MfP11Scratch([string]$Name, [string]$Body, [string]$Decision = 'ok', [string]$RelPath = 'scripts/measure-ui-hotkeys.ps1') {
        $rp = New-MfScratchRepo $Name
        $row = switch ($Decision) { 'ok' { $p11Row } 'unapproved' { $p11Row.Replace('ZATWIERDZONA', 'ODRZUCONA') } 'lowercase' { $p11Row.Replace('D-267', 'd-267') } default { '' } }
        if ($row) {
            Add-Content -LiteralPath (Join-Path $rp 'docs/DECISIONS.md') -Value $row
            Invoke-MfGitHere $rp @('add', '-A'); Invoke-MfGitHere $rp @('commit', '-q', '-m', 'decision'); Invoke-MfGitHere $rp @('update-ref', 'refs/remotes/origin/main', 'HEAD')
        }
        $full = Join-Path $rp $RelPath
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $full) | Out-Null
        [IO.File]::WriteAllText($full, $Body)
        [void](Invoke-MfChecker @('-Action', 'Prepare', '-Scope', 's1', '-Include', 'scripts', '-Root', $rp)); Write-MfEvidence $rp; Write-MfApproval $rp 's1'
        $rp
    }
    $rp = New-MfP11Scratch 'p11a' $realHk
    $code83 = Invoke-MfCheckPre $rp
    Add-MfPubCase 'PUB-83' 'P11 control: the real hotkeys script (audited datum on its audited line) with the decision defined -> PASS and the exception is reported (excused: 1)' 0 $(if ($code83 -eq 0 -and $script:LastOut -match 'audited synthetic datum excused \(D-267\): 1') { 0 } else { Write-Host "    exit $code83"; 1 })
    $rp = New-MfP11Scratch 'p11b' $realHk 'none'
    Add-MfPubCase 'PUB-84' 'P11: the same file but the decision D-267 is not defined in DECISIONS.md -> the exception is void -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11b2' $realHk 'unapproved'
    Add-MfPubCase 'PUB-85' 'P11: the decision row D-267 exists but is not approved (no ZATWIERDZONA) -> the exception is void -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11b3' $realHk 'lowercase'
    Add-MfPubCase 'PUB-86' 'P11: the decision id written in lower case (d-267) is not the decision D-267 -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11c' ($auditedLine + "`n") 'ok' 'scripts/other.ps1'
    Add-MfPubCase 'PUB-87' 'P11: the audited line in a DIFFERENT file (same value, outside the audited context) -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11d' $realHk.Replace($dm.Value, $dm.Value.Replace('someone', 'anyone'))
    Add-MfPubCase 'PUB-88' 'P11: the audited file with the datum changed to another made-up path -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11e' ($realHk + "`n# note " + $fakePath + "`n")
    Add-MfPubCase 'PUB-89' 'P11: the audited file plus ANOTHER profile path on a new line -> FAIL (the other match is still checked)' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11f' ($realHk + "`n# note " + $fakeMail + "`n")
    Add-MfPubCase 'PUB-90' 'P11: the audited file plus an e-mail address (another pattern) on a new line -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11g' $realHk.Replace($auditedLine, $auditedLine + ' # ' + $fakePath)
    Add-MfPubCase 'PUB-91' 'P11: the audited line extended with ANOTHER private datum in the SAME line -> FAIL (nothing in that line is excused)' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11g2' $realHk.Replace($auditedLine, $auditedLine + ' # harmless comment')
    Add-MfPubCase 'PUB-92' 'P11 (line hash in isolation): the audited line changed by a NON-matching edit -> the line hash differs -> the audited datum is no longer excused -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11g3' $realHk.Replace($auditedLine, '# the audited line was removed; its value is now in a comment: ' + $dm.Value)
    Add-MfPubCase 'PUB-93' 'P11: the audited line removed and its value moved to a comment line -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11h' $realHk.Replace($auditedLine, $auditedLine + "`n" + $auditedLine)
    Add-MfPubCase 'PUB-94' 'P11: the audited line copied a second time in the same file (MaxCount 1) -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    $rp = New-MfP11Scratch 'p11i' ($realHk + "`n# note " + $dm.Value + "`n")
    Add-MfPubCase 'PUB-95' 'P11: the same value on another line of the audited file (outside the audited line) -> FAIL' 1 (Invoke-MfCheckPre $rp) 'P11'
    # the other six patterns still reject (they had no behavioural test; their strings are assembled at run time)
    $otherPatterns = @(
        @('user-name word', ('ka' + 'cpe')),
        @('GitHub classic token', ('gh' + 'p_' + ('A1' * 12))),
        @('GitHub fine-grained token', ('github' + '_pat_' + ('B2' * 12))),
        @('private key header', ('-----BEGIN ' + 'RSA PRIVATE' + ' KEY-----')),
        @('credential assignment', ('pass' + 'word = "' + 'Zx9Qw3Er5Ty7"'))
    )
    $n = 96
    foreach ($op in $otherPatterns) {
        $rp = New-MfP11Scratch ('p11p' + $n) ("# fixture`n# " + $op[1] + "`n") 'ok' 'scripts/other.ps1'
        Add-MfPubCase ('PUB-' + $n) ('P11: ' + $op[0] + ' in an added file -> FAIL (pattern coverage)') 1 (Invoke-MfCheckPre $rp) 'P11'
        $n++
    }
    # pins: nobody can widen the exception by an unrelated edit of the checker. The audited-entry block and the scan block (patterns, loop, result line) are pinned by SHA-256 (an
    # intended change must update these constants here, in the same reviewed diff); none of their identifiers may occur OUTSIDE the two blocks (no later `+=` to the list, no alias
    # shadowing the function); the hash helper is pinned too; exactly one entry with MaxCount 1 naming D-267. What the pin does NOT cover: arbitrary other code of the checker (that is
    # what the behavioural cases above are for) and a replacement of this test file itself (reviewed in the diff).
    $ck = ([IO.File]::ReadAllText($checker)) -replace "`r`n", "`n"
    function Get-MfBlock([string]$Text, [string]$Name) { $m = [regex]::Match($Text, "(?s)# $Name-BEGIN[^\n]*\n(.*?)# $Name-END\n"); if ($m.Success -and ([regex]::Matches($Text, "# $Name-BEGIN")).Count -eq 1) { $m.Groups[1].Value } else { $null } }
    $bAud = Get-MfBlock $ck 'P11-AUDITED'; $bScan = Get-MfBlock $ck 'P11-SCAN'
    $shaFn = [regex]::Match($ck, '(?s)function Get-MfSha256Text\(\[string\]\$Text\) \{.*?\n\}\n')
    $outside = $ck
    foreach ($nm in 'P11-AUDITED', 'P11-SCAN') { $outside = [regex]::Replace($outside, "(?s)# $nm-BEGIN.*?# $nm-END\n", '') }
    $leak = [regex]::Matches($outside, '(?i)p11Audited|Test-MfP11Excused|p11Excused|p11Decisions|privateHits|\$patterns\b|\$perFile|\$decRow').Count
    $pinAud = '9CB93C6949D2712B1FE2F6DE6483530DB061EAD1B64BEDB2F6BF0291B03B6B3D'; $pinScan = '9EC5511276B10A55F9C9B18C0786C091E6DCEDC7554433B7A725E5C2C40265D4'; $pinSha = '5CC3EF348C6B944C173AC59778E84775296F4316B91470B74C57FA2F57FC40FD'
    $okPin = ($null -ne $bAud) -and ($null -ne $bScan) -and ((Get-MfSha256Text $bAud) -ceq $pinAud) -and ((Get-MfSha256Text $bScan) -ceq $pinScan) -and $shaFn.Success -and (([regex]::Matches($ck, 'function Get-MfSha256Text')).Count -eq 1) -and ((Get-MfSha256Text $shaFn.Value) -ceq $pinSha) -and ($leak -eq 0) -and (([regex]::Matches($bAud, 'Path = ')).Count -eq 1) -and (([regex]::Matches($bAud, 'MaxCount = 1;')).Count -eq 1) -and ($bAud -cmatch "Decision = 'D-267'")
    Add-MfPubCase 'PUB-101' 'P11: the audited-entry block (one entry, MaxCount 1, D-267), the scan block (patterns, loop, result line) and the hash helper equal their pinned SHA-256 values and no P11 identifier occurs outside the blocks' 0 $(if ($okPin) { 0 } else { Write-Host "    audited block $(if ($bAud) { Get-MfSha256Text $bAud } else { 'missing' }); scan block $(if ($bScan) { Get-MfSha256Text $bScan } else { 'missing' }); hash helper $(if ($shaFn.Success) { Get-MfSha256Text $shaFn.Value } else { 'missing' }); identifiers outside the blocks: $leak"; 1 })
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
