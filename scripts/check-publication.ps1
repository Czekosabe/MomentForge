<#
.SYNOPSIS
  Local pre-publication control (PUB-R01, Task 014, ADR 0029). It NEVER commits and NEVER pushes: it only answers PASS/FAIL per condition.

.DESCRIPTION
  Why: Task 012 was pushed before every condition of the owner's conditional consent was met (D-073). A declaration by the agent that "all conditions
  are met" is not evidence; this script checks what can be checked by machine and refuses when the owner's approval record is missing or stale.

  Actions
    Prepare  -Scope <id> -Include <paths...>   records the EXACT scope (files changed in the working tree under the given paths) and its scope hash
                                               (SHA-256 over sorted path:git-blob-id; identical before and after the commit when the content is the same).
    Approve  -Scope <id>                       LEGACY, optional (owner-manual): the owner types the phrase "PUBLIKUJ <scope> <hash12>"; writes a record
                                               (no `kind` field = owner-manual) bound to the scope hash. Refuses without an interactive console. Since D-109 (2026-12-07)
                                               this step is NOT required for scopes accepted by the coordinator.
    Authorize -Scope <id> -DelegationDecision D-109 -CoordinatorAcceptance "<where recorded>" -CommitMessageFile <file>
                                               NON-INTERACTIVE delegated authorization (D-109, L-134). Runs EVERY check of PreCommit (identity, scope, remote HEAD
                                               freshness, commit message, forbidden content, privacy, Actions ban, docs gate, full Strict evidence for exactly this
                                               tree) and ONLY IF ALL PASS writes a record of kind 'delegated' (never 'owner-manual') bound to the scope hash, the
                                               tree content hash, the base commit, the remote HEAD and the SHA-256 of the exact commit message. If any check fails,
                                               nothing is written. The decision must exist in docs/DECISIONS.md.
    Check    -Scope <id> -Phase PreCommit|PrePush [-CommitMessageFile <file>]
                                               PreCommit: working tree == scope, staged set == scope.   PrePush: commits origin/main..HEAD touch exactly
                                               the scope files with exactly the recorded content, authorship/trailers/remote/history checked.
    ContentHash                                prints ONE line: the SHA-256 (64 upper-case hex characters) of ALL non-ignored files of the working tree (used by
                                               quality.ps1 to bind its evidence to a tree; callers must not pass -Root for their own repository, L-168).
    CommitHash                                 the same hash computed from the content stored in HEAD (git blob ids): what PrePush binds the evidence to.

  Checks (both phases): authorized remote only; branch main; identity (local config / commit author+committer = Czekosabe + GitHub noreply, no
  Claude/Anthropic identity, no Co-authored-by or other attribution trailer); forbidden content absent from the scope (perf-results/, tools/, DLL/EXE/
  recordings/databases, library-data, .github/workflows, other CI configuration); no private data in added lines (user profile paths, user name, e-mail
  other than the noreply, tokens/keys); no GitHub Actions (check-no-workflows.ps1); documentation gate (check-docs.ps1 -Mode All); full Strict quality
  evidence (perf-results/last-quality-full-strict.json) with PASS/FAIL counts and the SAME repository content hash; the owner's approval for THIS scope hash.
  PrePush also: HEAD descends from origin/main (no force push), no commit outside the scope.

  Authorization record (P15): either 'owner-manual' (phrase bound to the scope hash) or 'delegated' (D-109: decision id present in DECISIONS.md, coordinator
  acceptance named, scope hash, base commit equal to origin/main, SHA-256 of the commit message equal to the REAL message in PrePush, exactly one commit).
  The two kinds are distinguishable on purpose: a delegated record is never presented as a manual owner approval.

  Limit (honest): this is a guard against mistakes, not against a process that deliberately forges files it can write. A delegated record is a recorded
  self-declaration of delegated authority, bound by hashes to what is published; the safeguards that stay are the machine checks above, not a human click.
  Overrides (-Root, -AuthorizedRemote, -OwnerName, -EvidencePath, -SkipGateRuns, -RemoteHead) exist for the scratch-repository tests only; EVERY action refuses them unless MF_PUB_TEST=1.
#>
param(
    [Parameter(Mandatory)][ValidateSet('Prepare', 'Approve', 'Authorize', 'Check', 'ContentHash', 'CommitHash')][string]$Action,
    [string]$Scope = '',
    [string[]]$Include = @(),
    [ValidateSet('PreCommit', 'PrePush')][string]$Phase = 'PreCommit',
    [string]$Root = '',
    [string]$AuthorizedRemote = 'https://github.com/Czekosabe/MomentForge.git',
    [string]$OwnerName = 'Czekosabe',
    [string]$EvidencePath = '',
    [switch]$SkipGateRuns,
    [string]$DelegationDecision = '',
    [string]$CoordinatorAcceptance = '',
    [string]$CommitMessageFile = '',
    [string]$RemoteHead = ''
)
$ErrorActionPreference = 'Stop'
# Test-only overrides (scratch repositories): refused for EVERY action unless MF_PUB_TEST=1 (a guard against mistakes, not against someone who can set the variable)
$overridden = @('Root', 'AuthorizedRemote', 'OwnerName', 'EvidencePath', 'SkipGateRuns', 'RemoteHead') | Where-Object { $PSBoundParameters.ContainsKey($_) }
if ($overridden -and $env:MF_PUB_TEST -ne '1') { Write-Host "REFUSED: -$($overridden -join ', -') are test-only overrides (scratch repositories); the real check needs live values"; exit 2 }
. (Join-Path $PSScriptRoot 'mf-evidence.ps1')   # Task 024 (L-168): ONE hash validator and the evidence-record validator shared with quality.ps1
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$Root = (Resolve-Path -LiteralPath $Root).Path
$Include = @($Include | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$pubDir = Join-Path $Root 'perf-results/publication'
if (-not $EvidencePath) { $EvidencePath = Join-Path $Root 'perf-results/last-quality-full-strict.json' }

function Invoke-MfPubGit([string[]]$GitArgs) {
    # L-180 d: every git call of the checker goes through the UTF-8 process wrapper with core.quotepath=false (a non-ASCII file name in the scope is returned as the real name,
    # not as an escaped "\305..." string that would not be found on disk and would be hashed as DELETED); stdout and stderr are separate.
    $r = Invoke-MfGitUtf8 -GitArgs $GitArgs
    if ($r.Code -ne 0) { throw "git $($GitArgs -join ' ') failed: $($r.Err) $($r.Out)" }
    # the same lines a native command gives to PowerShell: empty lines in the middle are KEPT (a commit message keeps its paragraphs), only the end of the last line is dropped
    $lines = @($r.Out -split "`r?`n"); if ($lines.Count -gt 0 -and $lines[-1] -eq '') { $lines = @($lines | Select-Object -First ($lines.Count - 1)) }
    @($lines)
}
function Get-MfBlobId([string]$RelPath) { @(Invoke-MfPubGit @('hash-object', '--', $RelPath))[0] }
function Get-MfSha256Text([string]$Text) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { -join ($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Text)) | ForEach-Object { $_.ToString('X2') }) } finally { $sha.Dispose() }
}
function Invoke-MfGitUtf8 {
    # git with UTF-8 on stdin/stdout/stderr regardless of the console code page (Task 024 remediation, R-05: the same file name must give the same hash in every
    # console). Standard output and error are SEPARATE, so a warning on stderr can never shift or pollute the list on stdout.
    param([string[]]$GitArgs, [string]$StdIn = $null)
    $psi = [Diagnostics.ProcessStartInfo]::new('git')
    foreach ($a in (@('-C', $Root, '-c', 'core.quotepath=false') + $GitArgs)) { $psi.ArgumentList.Add($a) }
    $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true; $psi.RedirectStandardInput = ($null -ne $StdIn)
    $psi.StandardOutputEncoding = [Text.UTF8Encoding]::new($false); $psi.StandardErrorEncoding = [Text.UTF8Encoding]::new($false)
    if ($null -ne $StdIn) { $psi.StandardInputEncoding = [Text.UTF8Encoding]::new($false) }
    $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
    $pr = [Diagnostics.Process]::Start($psi)
    $errTask = $pr.StandardError.ReadToEndAsync()
    # stdout is read on its own task BEFORE stdin is written: git answers line by line, and once its stdout pipe is full it stops reading stdin - a synchronous Write
    # followed by ReadToEnd would block for ever (independent review of the remediation: 650+ paths hung). stdin must still be closed so that git sees the end of the list.
    $outTask = $pr.StandardOutput.ReadToEndAsync()
    if ($null -ne $StdIn) { $pr.StandardInput.Write($StdIn); $pr.StandardInput.Close() }
    $out = $outTask.Result
    $pr.WaitForExit()
    [pscustomobject]@{ Code = $pr.ExitCode; Out = $out; Err = $errTask.Result }
}
function Test-MfPathSet([string[]]$Paths) {
    # a path that cannot be carried faithfully (line feed in the name) or two paths that differ only by case would make the hash ambiguous: refuse, never guess
    foreach ($p in $Paths) { if ($p -match "[`r`n]") { throw "a file name contains a line break; the tree hash cannot be formed unambiguously" } }
    $dup = @($Paths | Group-Object { $_.ToLowerInvariant() } | Where-Object { $_.Count -gt 1 })
    if ($dup.Count -gt 0) { throw "paths that differ only by case ($($dup[0].Group -join ' / ')); the tree hash is refused" }
}
function Get-MfBlobIds([string[]]$Paths) {
    # one git process for all files (stdin-paths); returns the ids in the order of $Paths, count and format verified
    if ($Paths.Count -eq 0) { return @() }
    Test-MfPathSet $Paths
    $r = Invoke-MfGitUtf8 -GitArgs @('hash-object', '--stdin-paths') -StdIn (($Paths -join "`n") + "`n")
    if ($r.Code -ne 0) { throw "git hash-object failed ($($r.Code)): $($r.Err)" }
    $ids = @($r.Out -split "`n" | ForEach-Object { $_.TrimEnd("`r") } | Where-Object { $_ -ne '' })
    if ($ids.Count -ne $Paths.Count) { throw "git hash-object returned $($ids.Count) ids for $($Paths.Count) files" }
    foreach ($id in $ids) { if ($id -cnotmatch '\A(?:[0-9a-f]{40}|[0-9a-f]{64})\z') { throw "git hash-object returned '$id', which is not an object id" } }
    $ids
}
function Get-MfOrdinalSet([string[]]$Paths) {
    # distinct paths in ORDINAL order: the culture of the machine (Sort-Object is culture-aware) must never change the hash
    $set = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($p in $Paths) { [void]$set.Add($p) }
    $arr = [string[]]::new($set.Count); $set.CopyTo($arr); [Array]::Sort($arr, [StringComparer]::Ordinal); $arr
}
function Get-MfHashOfFiles([string[]]$Paths) {
    Test-MfPathSet $Paths
    $sorted = @(Get-MfOrdinalSet $Paths)
    $existing = @($sorted | Where-Object { Test-Path -LiteralPath (Join-Path $Root $_) })
    $ids = @(Get-MfBlobIds $existing)
    $map = [Collections.Generic.Dictionary[string, string]]::new([StringComparer]::Ordinal); for ($i = 0; $i -lt $existing.Count; $i++) { $map[$existing[$i]] = $ids[$i] }
    $lines = foreach ($p in $sorted) { '{0}:{1}' -f $p, $(if ($map.ContainsKey($p)) { $map[$p] } else { 'DELETED' }) }
    Get-MfSha256Text ($lines -join "`n")
}
function Get-MfZList([string[]]$GitArgs) {
    # NUL-separated git output (no quoting of unusual file names, so no file is silently left out of a hash)
    $r = Invoke-MfGitUtf8 -GitArgs $GitArgs
    if ($r.Code -ne 0) { throw "git $($GitArgs -join ' ') failed ($($r.Code)): $($r.Err)" }
    $r.Out -split "`0" | ForEach-Object { $_.Trim("`r", "`n") } | Where-Object { $_ }
}
function Get-MfAllContentFiles { @(Get-MfOrdinalSet @(Get-MfZList @('ls-files', '-z', '-c', '-o', '--exclude-standard'))) }
# hash of ALL non-ignored files of the working tree (what the Strict gate ran on); validated, or it throws
function Get-MfWorkingTreeHash {
    $all = @(Get-MfAllContentFiles | Where-Object { Test-Path -LiteralPath (Join-Path $Root $_) })
    $h = Get-MfHashOfFiles $all
    if (-not (Test-MfSha256Hex $h)) { throw "internal error: the working-tree hash is not a SHA-256: $h" }
    $h
}
# the same hash computed from the content actually stored in the HEAD commit (git blob ids), not from the working directory
function Get-MfCommitTreeHash {
    $map = [Collections.Generic.Dictionary[string, string]]::new([StringComparer]::Ordinal)
    foreach ($e in @(Get-MfZList @('ls-tree', '-r', '-z', 'HEAD'))) {
        $m = [regex]::Match($e, '^(\d+) (\w+) ([0-9a-f]{40,64})\t(.+)$')
        if (-not $m.Success) { throw "unparsable git ls-tree entry: $e" }
        if ($m.Groups[2].Value -eq 'blob') { $map[$m.Groups[4].Value] = $m.Groups[3].Value }
    }
    Test-MfPathSet @($map.Keys)
    $lines = foreach ($p in @(Get-MfOrdinalSet @($map.Keys))) { '{0}:{1}' -f $p, $map[$p] }
    $h = Get-MfSha256Text ($lines -join "`n")
    if (-not (Test-MfSha256Hex $h)) { throw "internal error: the commit-tree hash is not a SHA-256: $h" }
    $h
}
function Get-MfChangedFiles {
    $o = @(Invoke-MfPubGit @('status', '--porcelain', '--untracked-files=all')) | Where-Object { $_ }
    foreach ($l in $o) { $p = $l.Substring(3).Trim('"'); if ($p -match ' -> ') { $p = ($p -split ' -> ')[1] }; $p }
}
function Test-MfForbiddenPath([string]$P) {
    $P -match '^(perf-results|tools|library-data|backup)/' -or $P -match '\.(dll|exe|pdb|db|sqlite|sqlite3|mp4|mkv|mov|part|zip|7z|ico)$' -and $P -notmatch '^assets/branding/' -or
    $P -match '^\.github/' -or $P -match '(^|/)(\.travis\.yml|azure-pipelines\.yml|\.gitlab-ci\.yml|appveyor\.yml|\.circleci/|Jenkinsfile|renovate\.json|\.dependabot)' -or $P -match '(^|/)\.env'
}

# the normalisation git applies to a commit message (CRLF -> LF, trailing blanks per line removed, runs of blank lines collapsed, ends trimmed)
function Get-MfNormalizedMessage([string]$Text) {
    $out = New-Object System.Collections.Generic.List[string]
    foreach ($l in (($Text -replace "`r`n", "`n") -split "`n")) { $t = $l.TrimEnd(); if ($t -eq '' -and $out.Count -gt 0 -and $out[$out.Count - 1] -eq '') { continue }; $out.Add($t) }
    ($out -join "`n").Trim()
}
function Get-MfRemoteHead {
    if ($RemoteHead) { return $RemoteHead }
    $env:GIT_TERMINAL_PROMPT = '0'   # never wait for credentials in a non-interactive run
    $o = @(& git -C $Root ls-remote $AuthorizedRemote 'refs/heads/main' 2>&1)
    if ($LASTEXITCODE -ne 0 -or $o.Count -eq 0) { return '' }
    ("$($o[0])" -split '\s+')[0]
}

if ($Action -eq 'ContentHash') { Write-Output (Get-MfWorkingTreeHash); exit 0 }
if ($Action -eq 'CommitHash') { Write-Output (Get-MfCommitTreeHash); exit 0 }
if (-not $Scope -or $Scope -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]{1,60}$') { Write-Host 'ERROR: -Scope required (2-61 chars [A-Za-z0-9._-])'; exit 2 }
$scopeFile = Join-Path $pubDir "$Scope.scope.json"
$approvalFile = Join-Path $pubDir "$Scope.approval.json"

if ($Action -eq 'Prepare') {
    if ($Include.Count -eq 0) { Write-Host 'ERROR: -Include (paths relative to the repository) required'; exit 2 }
    if (Test-Path -LiteralPath $scopeFile) { Write-Host "ERROR: scope '$Scope' is already prepared; a scope is immutable - prepare a NEW scope id"; exit 2 }
    $all = @(Get-MfChangedFiles)
    $files = @($all | Where-Object { $f = $_; @($Include | Where-Object { $f -eq $_ -or $f.StartsWith(($_.TrimEnd('/') + '/')) }).Count -gt 0 } | Sort-Object -Unique)
    if ($files.Count -eq 0) { Write-Host 'ERROR: no changed file matches -Include'; exit 2 }
    New-Item -ItemType Directory -Path $pubDir -Force | Out-Null
    $rec = [pscustomobject]@{ scope = $Scope; created = (Get-Date).ToString('o'); base_commit = @(Invoke-MfPubGit @('rev-parse', 'HEAD'))[0]; files = $files; scope_hash = (Get-MfHashOfFiles $files) }
    $rec | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $scopeFile -Encoding utf8
    Write-Host "scope '$Scope': $($files.Count) files, scope hash $($rec.scope_hash)"
    $files | ForEach-Object { Write-Host "  $_" }
    exit 0
}
if (-not (Test-Path -LiteralPath $scopeFile)) { Write-Host "ERROR: scope '$Scope' is not prepared (Prepare first)"; exit 2 }
$sc = Get-Content -LiteralPath $scopeFile -Raw | ConvertFrom-Json

if ($Action -eq 'Approve') {
    if (-not [Environment]::UserInteractive -or [Console]::IsInputRedirected) { Write-Host 'REFUSED: approval needs an interactive console typed by the owner (use: ! pwsh -File scripts/check-publication.ps1 -Action Approve -Scope <id>)'; exit 2 }
    $cur = Get-MfHashOfFiles @($sc.files)
    if ($cur -ne $sc.scope_hash) { Write-Host 'REFUSED: the working tree no longer matches the prepared scope hash'; exit 1 }
    $phrase = "PUBLIKUJ $Scope $($sc.scope_hash.Substring(0, 12))"
    Write-Host "Scope '$Scope' ($($sc.files.Count) files). Files:"; $sc.files | ForEach-Object { Write-Host "  $_" }
    $typed = Read-Host "To approve publication of exactly this scope type: $phrase"
    if ($typed -cne $phrase) { Write-Host 'NOT APPROVED (phrase differs)'; exit 1 }
    ([pscustomobject]@{ scope = $Scope; scope_hash = $sc.scope_hash; approved = (Get-Date).ToString('o'); phrase = $phrase; user = $env:USERNAME } | ConvertTo-Json) | Set-Content -LiteralPath $approvalFile -Encoding utf8
    Write-Host 'approval recorded (bound to the scope hash)'; exit 0
}

# ---- Check / Authorize ----
$msgText = ''
if ($CommitMessageFile) {
    if (-not (Test-Path -LiteralPath $CommitMessageFile)) { Write-Host "ERROR: -CommitMessageFile not found: $CommitMessageFile"; exit 2 }
    $msgText = Get-MfNormalizedMessage ([IO.File]::ReadAllText((Resolve-Path -LiteralPath $CommitMessageFile).Path))
}
if ($Action -eq 'Authorize') {
    $Phase = 'PreCommit'
    if (($SkipGateRuns -or $RemoteHead) -and $env:MF_PUB_TEST -ne '1') { Write-Host 'REFUSED: -SkipGateRuns/-RemoteHead are test-only overrides; Authorize needs live checks'; exit 2 }
    if ($DelegationDecision -notmatch '^D-\d{3}$') { Write-Host 'ERROR: -DelegationDecision <D-nnn> required (the decision that delegates publication, e.g. D-109)'; exit 2 }
    if (-not $CoordinatorAcceptance -or $CoordinatorAcceptance.Length -lt 10) { Write-Host 'ERROR: -CoordinatorAcceptance required (where the coordinator acceptance of this scope is recorded)'; exit 2 }
    if (-not $msgText) { Write-Host 'ERROR: -CommitMessageFile required (the exact commit message is checked now and bound by hash)'; exit 2 }
}
$res = New-Object System.Collections.Generic.List[object]
function Add-MfPub([string]$Id, [bool]$Ok, [string]$Detail) { $res.Add([pscustomobject]@{ id = $Id; ok = $Ok; detail = $Detail }); Write-Host ('[{0}] {1}  {2}' -f $Id, $(if ($Ok) { 'PASS' } else { 'FAIL' }), $Detail) }
$files = @($sc.files)

# remote and branch
$remotes = @(Invoke-MfPubGit @('remote', '-v')) | Where-Object { $_ }
$urls = @($remotes | ForEach-Object { ($_ -split '\s+')[1] } | Sort-Object -Unique)
Add-MfPub 'P01 remote' ($urls.Count -eq 1 -and $urls[0] -eq $AuthorizedRemote) "remote URLs: $($urls -join ', ')"
$branch = @(Invoke-MfPubGit @('branch', '--show-current'))[0]
Add-MfPub 'P02 branch' ($branch -eq 'main') "branch '$branch'"
$remoteHeadNow = Get-MfRemoteHead
$localTrack = @(& git -C $Root rev-parse 'refs/remotes/origin/main' 2>$null)[0]
Add-MfPub 'P08 remote main is current (local origin/main equals the actual remote HEAD)' ($remoteHeadNow -and $localTrack -and $remoteHeadNow -eq $localTrack) $(if (-not $remoteHeadNow) { 'remote HEAD could not be read (no network?): publication refused' } else { "remote $($remoteHeadNow.Substring(0,7)), local origin/main $(if ($localTrack) { $localTrack.Substring(0,7) } else { 'none' })" })
if ($msgText) {
    $subject = ($msgText -split "`n")[0]
    $msgBad = @()
    if ($subject -notmatch '^(feat|fix|docs|refactor|test|chore|perf|build|style|revert)(\([a-z0-9._-]+\))?!?: \S.{2,}$' -or $subject.Length -gt 100) { $msgBad += 'subject is not "type(scope): text" (max 100 chars)' }
    if ($msgText -match '(?im)^\s*(co-authored-by|signed-off-by|generated with)' -or $msgText -match '(?i)claude|anthropic|🤖') { $msgBad += 'attribution trailer or tool identity' }
    Add-MfPub 'P09 commit message (conventional subject, no attribution trailer or tool identity)' ($msgBad.Count -eq 0) $(if ($msgBad.Count) { $msgBad -join '; ' } else { "subject: $subject" })
}

# scope identity: content of the scope files equals the prepared hash (working tree, or committed blobs in PrePush)
if ($Phase -eq 'PreCommit') {
    $cur = Get-MfHashOfFiles $files
    Add-MfPub 'P03 scope hash' ($cur -eq $sc.scope_hash) "working tree $($cur.Substring(0,12)) vs prepared $($sc.scope_hash.Substring(0,12))"
    $changed = @(Get-MfChangedFiles | Sort-Object -Unique)
    $outside = @($changed | Where-Object { $files -notcontains $_ })
    Add-MfPub 'P04 no changes outside the scope in the tree' ($outside.Count -eq 0) $(if ($outside.Count) { "outside the scope (will not be committed, but check): $(($outside | Select-Object -First 5) -join ', ')" } else { 'none' })
    $staged = @(Invoke-MfPubGit @('diff', '--cached', '--name-only')) | Where-Object { $_ } | Sort-Object -Unique
    $stagedBad = @($staged | Where-Object { $files -notcontains $_ })
    Add-MfPub 'P05 staged set inside the scope' ($stagedBad.Count -eq 0) $(if ($stagedBad.Count) { "staged outside the scope: $(($stagedBad | Select-Object -First 5) -join ', ')" } else { "$($staged.Count) staged" })
    $un = @(Invoke-MfPubGit @('config', '--local', 'user.name'))[0]; $em = @(Invoke-MfPubGit @('config', '--local', 'user.email'))[0]
    Add-MfPub 'P06 local identity' ($un -eq $OwnerName -and $em -match '^\d+\+Czekosabe@users\.noreply\.github\.com$') "user.name=$un user.email=$em"
}
else {
    $base = @(Invoke-MfPubGit @('rev-parse', 'origin/main'))[0]
    $ahead = @(@(Invoke-MfPubGit @('rev-list', '--reverse', "$base..HEAD")) | Where-Object { $_ })
    & git -C $Root merge-base --is-ancestor $base HEAD 2>$null
    $isAnc = ($LASTEXITCODE -eq 0)
    Add-MfPub 'P03 history: HEAD descends from origin/main (no force push, no rewrite)' $isAnc "origin/main $($base.Substring(0,7)), $($ahead.Count) commit(s) ahead"
    $touched = @(); $idBad = @(); $trailerBad = @()
    foreach ($c in $ahead) {
        $touched += @(Invoke-MfPubGit @('diff-tree', '--no-commit-id', '--name-only', '-r', '--root', $c)) | Where-Object { $_ }
        $meta = @(Invoke-MfPubGit @('show', '-s', '--format=%an|%ae|%cn|%ce', $c))[0] -split '\|'
        $okId = ($meta[0] -eq $OwnerName -and $meta[2] -eq $OwnerName -and $meta[1] -match '^\d+\+Czekosabe@users\.noreply\.github\.com$' -and $meta[3] -match '^(\d+\+Czekosabe@users\.noreply\.github\.com|noreply@github\.com)$' -and "$($meta -join ' ')" -notmatch 'claude|anthropic|bot')
        if (-not $okId) { $idBad += "$($c.Substring(0,7)): $($meta -join ' / ')" }
        $msg = (Invoke-MfPubGit @('show', '-s', '--format=%B', $c)) -join "`n"
        if ($msg -match '(?im)^\s*(co-authored-by|signed-off-by|generated with|🤖)' -or $msg -match '(?i)claude|anthropic') { $trailerBad += $c.Substring(0, 7) }
    }
    $touched = @($touched | Sort-Object -Unique)
    Add-MfPub 'P04 commits touch exactly the scope files' ((@($touched | Where-Object { $files -notcontains $_ }).Count -eq 0) -and (@($files | Where-Object { $touched -notcontains $_ }).Count -eq 0) -and $ahead.Count -ge 1) "touched $($touched.Count), scope $($files.Count), commits $($ahead.Count)"
    # ordinal order, exactly like Prepare (Sort-Object is culture-aware: 'docs/adr/..' sorted before 'docs/HANDOFF.md' and made a correct commit fail P05)
    $headLines = foreach ($f in @(Get-MfOrdinalSet @($files))) {
        & git -C $Root cat-file -e "HEAD:$f" 2>$null
        '{0}:{1}' -f $f, $(if ($LASTEXITCODE -eq 0) { @(Invoke-MfPubGit @('rev-parse', "HEAD:$f"))[0] } else { 'DELETED' })
    }
    $headHash = Get-MfSha256Text ($headLines -join "`n")
    Add-MfPub 'P05 committed content equals the prepared scope hash' ($headHash -eq $sc.scope_hash) "HEAD $($headHash.Substring(0,12)) vs prepared $($sc.scope_hash.Substring(0,12))"
    Add-MfPub 'P06 author and committer' ($idBad.Count -eq 0) $(if ($idBad.Count) { $idBad -join '; ' } else { "all $($ahead.Count) commit(s): $OwnerName + GitHub noreply" })
    Add-MfPub 'P07 no attribution trailer or tool identity in messages' ($trailerBad.Count -eq 0) $(if ($trailerBad.Count) { "commit(s): $($trailerBad -join ', ')" } else { 'clean' })
}

# forbidden content and private data
$forbidden = @($files | Where-Object { Test-MfForbiddenPath $_ })
Add-MfPub 'P10 forbidden content (perf-results, tools, binaries, recordings, databases, CI config) absent' ($forbidden.Count -eq 0) $(if ($forbidden.Count) { ($forbidden | Select-Object -First 6) -join ', ' } else { 'none' })
# P11-AUDITED-BEGIN (D-267, L-276)
# The ONLY audited exception to P11, per MATCH (never per file, directory, category or line): ONE synthetic test datum - a made-up user-profile path that the hotkeys UI
# script uses as the payload of a negative self-test mutation (it checks that the privacy criterion rejects such a path). It is excused ONLY when ALL of these hold:
# the file path is exactly Path; the pattern is exactly pattern number PatternIndex; the SHA-256 of the matched text equals MatchSha256; the SHA-256 of the WHOLE line that
# holds the match (CR removed) equals LineSha256 - so any other change of that line, including another private datum added to it, voids the exception for the line and
# every match is reported; at most MaxCount matches per entry (a repeated copy is reported); and the decision named in Decision is defined in docs/DECISIONS.md as an approved row (ZATWIERDZONA) that names Path.
# The values are stored as hashes so that this file does not itself contain the scanned datum. Any other match - in this file, in another file, elsewhere in the same
# file, or another pattern in the same line - is reported as before. scripts/test-publication.ps1 pins this block and the scan block below by hash and checks that none of their identifiers occurs outside them (P11 cases).
$p11Audited = @(
    [pscustomobject]@{ Path = 'scripts/measure-ui-hotkeys.ps1'; PatternIndex = 0; MatchSha256 = '2DFCA83297E18F8DE98A59FDD2A3BB975D405AC75360F4266AFCD88895E8A77F'; LineSha256 = '299D48C3CAD6FA2E8769646449751E0F7F7124F18B6951492B67A3A4A8C6271C'; MaxCount = 1; Decision = 'D-267' }
)
# P11-AUDITED-END
# P11-SCAN-BEGIN
$privateHits = New-Object System.Collections.Generic.List[string]
$patterns = @('(?i)C:\\Users\\[^\\\s]+', '(?i)\bkacpe\b', '(?i)[A-Za-z0-9._%+-]+@(?!users\.noreply\.github\.com)(gmail|outlook|hotmail|yahoo|wp|o2|interia)\.[a-z]+', '\bghp_[A-Za-z0-9]{20,}', '\bgithub_pat_[A-Za-z0-9_]{20,}', '-----BEGIN [A-Z ]*PRIVATE KEY-----', '(?i)\b(api[_-]?key|secret|password)\s*[:=]\s*["''][^"'']{8,}')
$p11Decisions = if (Test-Path -LiteralPath (Join-Path $Root 'docs/DECISIONS.md')) { [IO.File]::ReadAllText((Join-Path $Root 'docs/DECISIONS.md')) } else { '' }
function Test-MfP11Excused([string]$Rel, [string]$Body, [int]$PatternIndex, [System.Text.RegularExpressions.Match]$Match, [hashtable]$Counter) {
    foreach ($a in $p11Audited) {
        if ($Rel -cne $a.Path -or $PatternIndex -ne $a.PatternIndex) { continue }
        $decRow = [regex]::Match($p11Decisions, '(?m)^\|\s*' + [regex]::Escape($a.Decision) + '\s*\|[^\r\n]*')
        if (-not $decRow.Success -or -not $decRow.Value.Contains('ZATWIERDZONA') -or -not $decRow.Value.Contains($a.Path)) { continue }
        if ((Get-MfSha256Text $Match.Value) -cne $a.MatchSha256) { continue }
        $ls = if ($Match.Index -eq 0) { 0 } else { $Body.LastIndexOf("`n", $Match.Index - 1) + 1 }
        $le = $Body.IndexOf("`n", $Match.Index); if ($le -lt 0) { $le = $Body.Length }
        if ((Get-MfSha256Text $Body.Substring($ls, $le - $ls).TrimEnd("`r")) -cne $a.LineSha256) { continue }
        $key = "$($a.Path)|$($a.MatchSha256)"
        if ($Counter.ContainsKey($key) -and $Counter[$key] -ge $a.MaxCount) { continue }
        $Counter[$key] = 1 + $(if ($Counter.ContainsKey($key)) { $Counter[$key] } else { 0 })
        return $true
    }
    return $false
}
$p11Excused = 0
foreach ($f in $files) {
    $full = Join-Path $Root $f
    if (-not (Test-Path -LiteralPath $full)) { continue }
    if ((Get-Item -LiteralPath $full).Length -gt 4MB) { $privateHits.Add("$f (larger than 4 MiB: not scanned, FAIL)"); continue }
    $text = [IO.File]::ReadAllText($full)
    $perFile = @{}
    $hit = $false
    for ($pi = 0; $pi -lt $patterns.Count -and -not $hit; $pi++) {
        foreach ($m in [regex]::Matches($text, $patterns[$pi], [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)) {
            if (Test-MfP11Excused $f $text $pi $m $perFile) { $p11Excused++; continue }
            $privateHits.Add("$f ~ $($patterns[$pi].Substring(0, [Math]::Min(24, $patterns[$pi].Length)))"); $hit = $true; break
        }
    }
}
Add-MfPub 'P11 no private data (profile paths, user name, e-mail, tokens, keys) in the scope' ($privateHits.Count -eq 0) $(if ($privateHits.Count) { ($privateHits | Select-Object -First 6) -join '; ' } else { "$($files.Count) files scanned; audited synthetic datum excused (D-267): $p11Excused" })
# P11-SCAN-END

# gates run now (local), unless skipped by the negative tests
if (-not $SkipGateRuns) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-no-workflows.ps1') -Root $Root *> $null
    Add-MfPub 'P12 no GitHub Actions / remote CI (check-no-workflows.ps1)' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"
    $docDelta = if ($Phase -eq 'PreCommit') { 1 } else { 0 } # PreCommit: PROJECT_STATE declares the count after the commit being guarded
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-docs.ps1') -Mode All -CommitDelta $docDelta *> $null
    Add-MfPub 'P13 documentation gate (check-docs.ps1 -Mode All)' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"
}

# Strict quality evidence for THIS tree
# Task 024 (L-168): the tree hashes are computed in this process by the same validated functions that `-Action ContentHash/CommitHash` print, never by
# a nested call with a test-only -Root override; the evidence record must be complete, typed and unambiguous (Test-MfEvidenceAcceptable).
# Task 024 remediation (R-01): the evidence is read by Read-MfEvidenceFile (ONE JSON object or a stated reason: missing, empty, not JSON, null, an array, a scalar) and
# validated by Test-MfEvidenceAcceptable ALWAYS: a null/empty/array record is rejected here with its own reason, never by an incidental exception further down.
$ev = $null; $evProblems = New-Object System.Collections.Generic.List[string]
try { $ev = Read-MfEvidenceFile -Path $EvidencePath } catch { $evProblems.Add("$($_.Exception.Message)") }
if ($evProblems.Count -eq 0) { foreach ($x in @(Test-MfEvidenceAcceptable $ev)) { $evProblems.Add($x) } }
$allHash = ''; $headHash = ''
try { $allHash = Get-MfWorkingTreeHash } catch { $evProblems.Add("the working-tree hash could not be computed: $($_.Exception.Message)") }
if ($Phase -eq 'PrePush') { try { $headHash = Get-MfCommitTreeHash } catch { $evProblems.Add("the HEAD commit-tree hash could not be computed: $($_.Exception.Message)") } }
if ($evProblems.Count -eq 0) {
    # the code generation: the run was made on a tree that STARTS from the current HEAD (PreCommit) / from the parent of the commit about to be pushed (PrePush)
    $expectHead = $null
    if ($Phase -eq 'PreCommit') { $expectHead = @(Invoke-MfPubGit @('rev-parse', 'HEAD'))[0] }
    elseif (@($ahead).Count -ge 1) { $expectHead = @(Invoke-MfPubGit @('rev-parse', "$($ahead[0])^"))[0] }
    else { $evProblems.Add('there is no commit ahead of the remote head: the evidence cannot be bound to a generation of the code') }
    if ($null -ne $expectHead -and $ev.head -cne $expectHead) { $evProblems.Add("the evidence was produced on top of commit $($ev.head.Substring(0, 12)), not of $($expectHead.Substring(0, 12)) (another generation of the code)") }
    # binding: PreCommit - the evidence describes the working tree that is about to be committed; PrePush - it describes the content that is
    # ACTUALLY STORED in HEAD (git blob ids) and the working tree must still be the same (not an accidentally matching directory)
    if ($Phase -eq 'PreCommit') { if ($ev.content_hash_end -cne $allHash) { $evProblems.Add('the tree CHANGED since the gate ran (evidence hash differs from the working tree)') } }
    else {
        if ($ev.content_hash_end -cne $headHash) { $evProblems.Add('the evidence does NOT describe the content stored in HEAD (committed tree differs from the tree the gate ran on)') }
        if ($ev.content_hash_end -cne $allHash) { $evProblems.Add('the working tree differs from the tree the gate ran on') }
    }
}
$evOk = ($evProblems.Count -eq 0)
$evDetail = if ($evOk -and $null -ne $ev) { "evidence schema $($ev.schema): mode=full strict, pass=$($ev.pass) fail=0 blocked=0 not_run=0; tree hash $($ev.content_hash_end.Substring(0, 12)) == $(if ($Phase -eq 'PrePush') { 'HEAD commit content and working tree' } else { 'working tree' }) (start == end)" } else { ($evProblems | Select-Object -First 4) -join '; ' }
Add-MfPub 'P14 full -Strict quality gate PASSED on exactly this tree (typed evidence, SHA-256 start == end == tree)' $evOk $evDetail

# the authorization for this scope hash: delegated (D-109) or the legacy owner-manual approval
$apOk = $false; $apDetail = 'no authorization record'
$decisionsText = ''
$decPath = Join-Path $Root 'docs/DECISIONS.md'
if (Test-Path -LiteralPath $decPath) { $decisionsText = [IO.File]::ReadAllText($decPath) }
if ($Action -eq 'Authorize') {
    $otherFails = @($res.ToArray() | Where-Object { -not $_.ok }).Count
    $decDefined = $decisionsText -match ('(?m)^\|\s*' + [regex]::Escape($DelegationDecision) + '\s*\|')
    if (-not $decDefined) { Write-Host "NOT AUTHORIZED: $DelegationDecision is not defined in docs/DECISIONS.md; no record written"; exit 1 }
    if ($otherFails -gt 0) { Write-Host "NOT AUTHORIZED: $otherFails required check(s) failed; no record written"; exit 1 }
    New-Item -ItemType Directory -Path $pubDir -Force | Out-Null
    if (Test-Path -LiteralPath $approvalFile) { $old = Get-Content -LiteralPath $approvalFile -Raw | ConvertFrom-Json; if ($old.kind -ne 'delegated') { Write-Host 'NOT AUTHORIZED: an owner-manual approval exists for this scope; it is not overwritten'; exit 1 } }
    $rec = [pscustomobject]@{
        kind = 'delegated'; scope = $Scope; scope_hash = $sc.scope_hash; authorized = (Get-Date).ToString('o')
        authorized_by = 'executing agent under owner delegation (not a manual owner approval)'
        delegation_decision = $DelegationDecision; coordinator_acceptance = $CoordinatorAcceptance
        base_commit = @(Invoke-MfPubGit @('rev-parse', 'HEAD'))[0]; remote_head = $remoteHeadNow; content_hash = $allHash
        commit_message_sha256 = (Get-MfSha256Text $msgText); checks_passed = $res.Count
    }
    ($rec | ConvertTo-Json) | Set-Content -LiteralPath $approvalFile -Encoding utf8
    $apOk = $true; $apDetail = "delegated authorization recorded ($DelegationDecision) for scope hash $($sc.scope_hash.Substring(0,12)); NOT a manual owner approval"
}
elseif (Test-Path -LiteralPath $approvalFile) {
    $ap = Get-Content -LiteralPath $approvalFile -Raw | ConvertFrom-Json
    if ($ap.kind -eq 'delegated') {
        $bad = @()
        if ($ap.scope_hash -ne $sc.scope_hash) { $bad += 'scope hash differs' }
        if ($ap.delegation_decision -notmatch '^D-\d{3}$' -or $decisionsText -notmatch ('(?m)^\|\s*' + [regex]::Escape([string]$ap.delegation_decision) + '\s*\|')) { $bad += 'delegation decision missing or not defined in DECISIONS.md' }
        if (-not $ap.coordinator_acceptance -or "$($ap.coordinator_acceptance)".Length -lt 10) { $bad += 'coordinator acceptance not named' }
        if (-not $ap.commit_message_sha256) { $bad += 'no commit message hash' }
        if ($ap.base_commit -ne $localTrack -and $Phase -eq 'PreCommit') { $bad += "base commit $("$($ap.base_commit)".Substring(0, [Math]::Min(7, "$($ap.base_commit)".Length))) is not the current origin/main" }
        if (-not (Test-MfSha256Hex $ap.content_hash)) { $bad += 'the record has no valid content hash' }
        elseif ($Phase -eq 'PrePush') { if ($ap.content_hash -cne $headHash) { $bad += 'the content stored in HEAD differs from the authorized content hash' } }
        elseif ($ap.content_hash -cne $allHash) { $bad += 'the tree content differs from the authorized content hash' }
        if ($Phase -eq 'PreCommit' -and -not $msgText) { $bad += 'a PreCommit check against a delegated record needs -CommitMessageFile (the exact message)' }
        if ($msgText -and (Get-MfSha256Text $msgText) -ne $ap.commit_message_sha256) { $bad += 'proposed commit message differs from the authorized one' }
        if ($Phase -eq 'PrePush') {
            $aheadList = @($ahead)
            if ($aheadList.Count -ne 1) { $bad += "delegated authorization covers exactly one commit (found $($aheadList.Count))" }
            else {
                $oe = [Console]::OutputEncoding; [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
                try { $real = Get-MfNormalizedMessage ((Invoke-MfPubGit @('show', '-s', '--format=%B', $aheadList[0])) -join "`n") } finally { [Console]::OutputEncoding = $oe }
                if ((Get-MfSha256Text $real) -ne $ap.commit_message_sha256) { $bad += 'the REAL commit message differs from the authorized one' }
                $parent = @(Invoke-MfPubGit @('rev-parse', "$($aheadList[0])^"))[0]
                if ($parent -ne $ap.base_commit) { $bad += 'the commit is not based on the authorized base commit' }
            }
        }
        $apOk = ($bad.Count -eq 0)
        $apDetail = if ($apOk) { "delegated authorization ($($ap.delegation_decision)) of $($ap.authorized) for scope hash $($sc.scope_hash.Substring(0,12)); NOT a manual owner approval" } else { "delegated record invalid: $($bad -join '; ')" }
    }
    else {
        $apOk = ($ap.scope_hash -eq $sc.scope_hash) -and ($ap.phrase -ceq "PUBLIKUJ $Scope $($sc.scope_hash.Substring(0, 12))")
        $apDetail = if ($apOk) { "owner-manual approval $($ap.approved) for scope hash $($sc.scope_hash.Substring(0,12))" } else { 'owner-manual approval is for a different scope hash or phrase' }
    }
}
Add-MfPub 'P15 authorization bound to this scope hash (delegated D-109 or owner-manual)' $apOk $apDetail

$failedChecks = @($res.ToArray() | Where-Object { -not $_.ok }).Count
$passedChecks = $res.Count - $failedChecks
Write-Host "PUBLICATION $(if ($Action -eq 'Authorize') { 'AUTHORIZE' } else { 'CHECK' }) ($Phase, scope '$Scope'): $passedChecks PASS, $failedChecks FAIL - this script never pushes"
if ($failedChecks -gt 0) { exit 1 }
exit 0
