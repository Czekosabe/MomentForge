<#
.SYNOPSIS
  Local pre-publication control (PUB-R01, Task 014, ADR 0029). It NEVER commits and NEVER pushes: it only answers PASS/FAIL per condition.

.DESCRIPTION
  Why: Task 012 was pushed before every condition of the owner's conditional consent was met (D-073). A declaration by the agent that "all conditions
  are met" is not evidence; this script checks what can be checked by machine and refuses when the owner's approval record is missing or stale.

  Actions
    Prepare  -Scope <id> -Include <paths...>   records the EXACT scope (files changed in the working tree under the given paths) and its scope hash
                                               (SHA-256 over sorted path:git-blob-id; identical before and after the commit when the content is the same).
    Approve  -Scope <id>                       INTERACTIVE: the owner types the phrase "PUBLIKUJ <scope> <hash12>"; writes the approval record bound to
                                               the scope hash. Refuses without an interactive console (an agent tool call has none).
    Check    -Scope <id> -Phase PreCommit|PrePush
                                               PreCommit: working tree == scope, staged set == scope.   PrePush: commits origin/main..HEAD touch exactly
                                               the scope files with exactly the recorded content, authorship/trailers/remote/history checked.
    ContentHash                                prints the content hash of ALL non-ignored files (used by quality.ps1 to bind its evidence to a tree).

  Checks (both phases): authorized remote only; branch main; identity (local config / commit author+committer = Czekosabe + GitHub noreply, no
  Claude/Anthropic identity, no Co-authored-by or other attribution trailer); forbidden content absent from the scope (perf-results/, tools/, DLL/EXE/
  recordings/databases, library-data, .github/workflows, other CI configuration); no private data in added lines (user profile paths, user name, e-mail
  other than the noreply, tokens/keys); no GitHub Actions (check-no-workflows.ps1); documentation gate (check-docs.ps1 -Mode All); full Strict quality
  evidence (perf-results/last-quality-full-strict.json) with PASS/FAIL counts and the SAME repository content hash; the owner's approval for THIS scope hash.
  PrePush also: HEAD descends from origin/main (no force push), no commit outside the scope.

  Limit (honest): this is a guard against mistakes, not against a process that deliberately forges files it can write (the approval record is bound to
  the scope hash and to a phrase typed in an interactive console, but a file is a file).
#>
param(
    [Parameter(Mandatory)][ValidateSet('Prepare', 'Approve', 'Check', 'ContentHash')][string]$Action,
    [string]$Scope = '',
    [string[]]$Include = @(),
    [ValidateSet('PreCommit', 'PrePush')][string]$Phase = 'PreCommit',
    [string]$Root = '',
    [string]$AuthorizedRemote = 'https://github.com/Czekosabe/MomentForge.git',
    [string]$OwnerName = 'Czekosabe',
    [string]$EvidencePath = '',
    [switch]$SkipGateRuns
)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$Root = (Resolve-Path -LiteralPath $Root).Path
$Include = @($Include | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$pubDir = Join-Path $Root 'perf-results/publication'
if (-not $EvidencePath) { $EvidencePath = Join-Path $Root 'perf-results/last-quality-full-strict.json' }

function Invoke-MfPubGit([string[]]$GitArgs) { $o = & git -C $Root @GitArgs 2>&1; if ($LASTEXITCODE -ne 0) { throw "git $($GitArgs -join ' ') failed: $o" }; @($o) }
function Get-MfBlobId([string]$RelPath) { @(Invoke-MfPubGit @('hash-object', '--', $RelPath))[0] }
function Get-MfSha256Text([string]$Text) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { -join ($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Text)) | ForEach-Object { $_.ToString('X2') }) } finally { $sha.Dispose() }
}
function Get-MfBlobIds([string[]]$Paths) {
    # one git process for all files (stdin-paths); returns the ids in the order of $Paths
    if ($Paths.Count -eq 0) { return @() }
    $o = @($Paths | & git -C $Root hash-object --stdin-paths 2>&1)
    if ($LASTEXITCODE -ne 0) { throw "git hash-object failed: $o" }
    $o
}
function Get-MfHashOfFiles([string[]]$Paths) {
    $sorted = @($Paths | Sort-Object -Unique)
    $existing = @($sorted | Where-Object { Test-Path -LiteralPath (Join-Path $Root $_) })
    $ids = @(Get-MfBlobIds $existing)
    $map = @{}; for ($i = 0; $i -lt $existing.Count; $i++) { $map[$existing[$i]] = $ids[$i] }
    $lines = foreach ($p in $sorted) { '{0}:{1}' -f $p, $(if ($map.ContainsKey($p)) { $map[$p] } else { 'DELETED' }) }
    Get-MfSha256Text ($lines -join "`n")
}
function Get-MfAllContentFiles { @(Invoke-MfPubGit @('ls-files', '-c', '-o', '--exclude-standard')) | Where-Object { $_ } | Sort-Object -Unique }
function Get-MfChangedFiles {
    $o = @(Invoke-MfPubGit @('status', '--porcelain', '--untracked-files=all')) | Where-Object { $_ }
    foreach ($l in $o) { $p = $l.Substring(3).Trim('"'); if ($p -match ' -> ') { $p = ($p -split ' -> ')[1] }; $p }
}
function Test-MfForbiddenPath([string]$P) {
    $P -match '^(perf-results|tools|library-data|backup)/' -or $P -match '\.(dll|exe|pdb|db|sqlite|sqlite3|mp4|mkv|mov|part|zip|7z|ico)$' -and $P -notmatch '^assets/branding/' -or
    $P -match '^\.github/' -or $P -match '(^|/)(\.travis\.yml|azure-pipelines\.yml|\.gitlab-ci\.yml|appveyor\.yml|\.circleci/|Jenkinsfile|renovate\.json|\.dependabot)' -or $P -match '(^|/)\.env'
}

if ($Action -eq 'ContentHash') {
    $all = @(Get-MfAllContentFiles | Where-Object { Test-Path -LiteralPath (Join-Path $Root $_) })
    Write-Output (Get-MfHashOfFiles $all); exit 0
}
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

# ---- Check ----
$res = New-Object System.Collections.Generic.List[object]
function Add-MfPub([string]$Id, [bool]$Ok, [string]$Detail) { $res.Add([pscustomobject]@{ id = $Id; ok = $Ok; detail = $Detail }); Write-Host ('[{0}] {1}  {2}' -f $Id, $(if ($Ok) { 'PASS' } else { 'FAIL' }), $Detail) }
$files = @($sc.files)

# remote and branch
$remotes = @(Invoke-MfPubGit @('remote', '-v')) | Where-Object { $_ }
$urls = @($remotes | ForEach-Object { ($_ -split '\s+')[1] } | Sort-Object -Unique)
Add-MfPub 'P01 remote' ($urls.Count -eq 1 -and $urls[0] -eq $AuthorizedRemote) "remote URLs: $($urls -join ', ')"
$branch = @(Invoke-MfPubGit @('branch', '--show-current'))[0]
Add-MfPub 'P02 branch' ($branch -eq 'main') "branch '$branch'"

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
    $ahead = @(Invoke-MfPubGit @('rev-list', '--reverse', "$base..HEAD")) | Where-Object { $_ }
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
    $headLines = foreach ($f in @($files | Sort-Object -Unique)) {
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
$privateHits = New-Object System.Collections.Generic.List[string]
$patterns = @('(?i)C:\\Users\\[^\\\s]+', '(?i)\bkacpe\b', '(?i)[A-Za-z0-9._%+-]+@(?!users\.noreply\.github\.com)(gmail|outlook|hotmail|yahoo|wp|o2|interia)\.[a-z]+', '\bghp_[A-Za-z0-9]{20,}', '\bgithub_pat_[A-Za-z0-9_]{20,}', '-----BEGIN [A-Z ]*PRIVATE KEY-----', '(?i)\b(api[_-]?key|secret|password)\s*[:=]\s*["''][^"'']{8,}')
foreach ($f in $files) {
    $full = Join-Path $Root $f
    if (-not (Test-Path -LiteralPath $full)) { continue }
    if ((Get-Item -LiteralPath $full).Length -gt 4MB) { $privateHits.Add("$f (larger than 4 MiB: not scanned, FAIL)"); continue }
    $text = [IO.File]::ReadAllText($full)
    foreach ($pt in $patterns) { if ($text -match $pt) { $privateHits.Add("$f ~ $($pt.Substring(0, [Math]::Min(24, $pt.Length)))") ; break } }
}
Add-MfPub 'P11 no private data (profile paths, user name, e-mail, tokens, keys) in the scope' ($privateHits.Count -eq 0) $(if ($privateHits.Count) { ($privateHits | Select-Object -First 6) -join '; ' } else { "$($files.Count) files scanned" })

# gates run now (local), unless skipped by the negative tests
if (-not $SkipGateRuns) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-no-workflows.ps1') -Root $Root *> $null
    Add-MfPub 'P12 no GitHub Actions / remote CI (check-no-workflows.ps1)' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"
    $docDelta = if ($Phase -eq 'PreCommit') { 1 } else { 0 } # PreCommit: PROJECT_STATE declares the count after the commit being guarded
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-docs.ps1') -Mode All -CommitDelta $docDelta *> $null
    Add-MfPub 'P13 documentation gate (check-docs.ps1 -Mode All)' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"
}

# Strict quality evidence for THIS tree
$ev = $null
if (Test-Path -LiteralPath $EvidencePath) { $ev = Get-Content -LiteralPath $EvidencePath -Raw | ConvertFrom-Json }
$allHash = (& pwsh -NoProfile -File $PSCommandPath -Action ContentHash -Root $Root)
$evOk = ($null -ne $ev) -and $ev.mode -eq 'full' -and $ev.strict -eq $true -and $ev.exit_code -eq 0 -and [int]$ev.fail -eq 0 -and [int]$ev.blocked -eq 0 -and [int]$ev.not_run -eq 0 -and $ev.content_hash_start -eq $ev.content_hash_end -and $ev.content_hash_end -eq $allHash
$evDetail = if ($null -eq $ev) { "no evidence file ($([IO.Path]::GetFileName($EvidencePath)))" } else { "mode=$($ev.mode) strict=$($ev.strict) exit=$($ev.exit_code) fail=$($ev.fail) blocked=$($ev.blocked) not_run=$($ev.not_run); tree $(if ($ev.content_hash_end -eq $allHash) { 'identical' } else { 'CHANGED since the gate ran' })" }
Add-MfPub 'P14 full -Strict quality gate PASSED on exactly this tree' $evOk $evDetail

# the owner's approval for this scope hash
$apOk = $false; $apDetail = 'no approval record'
if (Test-Path -LiteralPath $approvalFile) {
    $ap = Get-Content -LiteralPath $approvalFile -Raw | ConvertFrom-Json
    $apOk = ($ap.scope_hash -eq $sc.scope_hash) -and ($ap.phrase -ceq "PUBLIKUJ $Scope $($sc.scope_hash.Substring(0, 12))")
    $apDetail = if ($apOk) { "approved $($ap.approved) for scope hash $($sc.scope_hash.Substring(0,12))" } else { 'approval is for a different scope hash or phrase' }
}
Add-MfPub 'P15 explicit owner approval bound to this scope hash' $apOk $apDetail

$failedChecks = @($res.ToArray() | Where-Object { -not $_.ok }).Count
$passedChecks = $res.Count - $failedChecks
Write-Host "PUBLICATION CHECK ($Phase, scope '$Scope'): $passedChecks PASS, $failedChecks FAIL - this script never pushes"
if ($failedChecks -gt 0) { exit 1 }
exit 0
