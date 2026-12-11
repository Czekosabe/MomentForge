#requires -Version 7.0
<#
.SYNOPSIS
  DOC-10 (checkpoint Documentation Consolidation, D-232, ADR 0064): integrity of the documentation knowledge structure.
.DESCRIPTION
  Dot-source this file. Test-MfDocsIntegrity -Root <tree> [-Override @{ 'rel/path.md' = <text or $null for "missing"> }] returns the problems found
  (nothing = intact). Checks:
    A1  docs/archive/manifest.json exists and parses (format 1, base commit, files, rows, id_baseline);
    A2  every verbatim archived document exists and its SHA-256 (UTF-8, CRLF normalised to LF) equals the manifest;
    A3  every archived register row exists EXACTLY ONCE in its archive file with the recorded SHA-256;
    A1  also: every manifest path lies inside docs/archive/ and every archive row file has a whole-file hash in manifest.files;
    A4  the register keeps an index row for every archived id that links to that archive file;
    A5  every index row ("→ pełna treść](archive/...)") belongs to an archived manifest entry;
    I1  every identifier of the baseline (D-xxx in DECISIONS.md, L-xx and R-xx in KNOWN_ISSUES.md) is still defined exactly once as a table row of its
        register; new identifiers are allowed, but the numbering of D and L stays without gaps and without duplicates;
    G1  every mandatory safeguard of the start instructions and procedures (table $MfDocGuards) is still present in its file; a guard with
        Section/TableRow must match a table row inside that section (e.g. one row of the AGENTS.md §2a reading table).
  Get-MfArchiveVerbatimPaths -Root returns the repository-relative paths of the verbatim archive files (only when the manifest parses), which DOC-03
  does not scan for outgoing links (D-237): their relative links point to the ORIGINAL location; their whole content is protected by A2 instead.
  Used by scripts/check-docs.ps1 (DOC-10) and tested with negative cases (DI-1..DI-16, N6A) by scripts/test-gates.ps1.
#>

# Mandatory safeguards: each pattern must stay in its file (removal = DOC-10 FAIL). Keep the list in step with CLAUDE.md, AGENTS.md and docs/procedures/.
$script:MfDocGuards = @(
    @{ Id = 'G-START'; File = 'CLAUDE.md'; Pattern = 'OBOWIĄZKOWY protokół rozpoczęcia sesji'; Desc = 'session start protocol' }
    @{ Id = 'G-END'; File = 'CLAUDE.md'; Pattern = 'OBOWIĄZKOWY protokół zakończenia zadania'; Desc = 'task end protocol' }
    @{ Id = 'G-STATUS'; File = 'CLAUDE.md'; Pattern = '`PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`'; Desc = 'only the five control statuses' }
    @{ Id = 'G-NOFAKE'; File = 'CLAUDE.md'; Pattern = 'żadnych wymyślonych wyników'; Desc = 'no invented measurement results' }
    @{ Id = 'G-NEXT'; File = 'CLAUDE.md'; Pattern = 'Nie zaczynaj kolejnej fazy'; Desc = 'no next phase without a separate task' }
    @{ Id = 'G-D109'; File = 'CLAUDE.md'; Pattern = 'D-109'; Desc = 'owner policy D-109' }
    @{ Id = 'G-OWNERTEST'; File = 'CLAUDE.md'; Pattern = 'nie uczestniczy w testach deweloperskich'; Desc = 'owner does not take part in development tests (D-150)' }
    @{ Id = 'G-CAPTURE'; File = 'CLAUDE.md'; Pattern = 'Zakres autoryzacji przechwytywania'; Desc = 'capture authorisation scope' }
    @{ Id = 'G-NODESKTOP'; File = 'CLAUDE.md'; Pattern = 'bez cichego powrotu do pulpitu'; Desc = 'no silent fallback to the desktop' }
    @{ Id = 'G-D149'; File = 'CLAUDE.md'; Pattern = 'D-149'; Desc = 'real game test before discovery/recording integration' }
    @{ Id = 'G-REMOTE'; File = 'CLAUDE.md'; Pattern = 'https://github.com/Czekosabe/MomentForge.git'; Desc = 'the only authorised remote' }
    @{ Id = 'G-TRAILER'; File = 'CLAUDE.md'; Pattern = 'Co-authored-by'; Desc = 'ban on AI co-author trailers' }
    @{ Id = 'G-ACTIONS'; File = 'CLAUDE.md'; Pattern = 'ZAKAZ GitHub Actions'; Desc = 'absolute ban on GitHub Actions / remote CI' }
    @{ Id = 'G-HISTORY'; File = 'CLAUDE.md'; Pattern = 'force push'; Desc = 'no history rewrite after publication' }
    @{ Id = 'G-LICENSE'; File = 'CLAUDE.md'; Pattern = 'D-011'; Desc = 'licence undecided' }
    @{ Id = 'G-NOKILL'; File = 'CLAUDE.md'; Pattern = 'nigdy nie zamykaj gier ani aplikacji użytkownika'; Desc = 'never close the user''s games/applications' }
    @{ Id = 'G-READTABLE'; File = 'AGENTS.md'; Pattern = '2a\. Obowiązkowy odczyt przed operacją'; Desc = 'mandatory reading table before risky operations' }
    # Section + TableRow: the pattern must match a table row ("| ...") INSIDE the section that starts at the heading matching Section
    @{ Id = 'G-READ-EVID'; File = 'AGENTS.md'; Section = '^### 2a\. '; TableRow = $true; Pattern = '^\| Początek każdego zadania.*pomiar.*zamrożenie.*\| \[docs/procedures/EVIDENCE\.md\]'; Desc = 'reading table row: task start / measurement / freeze -> EVIDENCE.md' }
    @{ Id = 'G-READ-PUB'; File = 'AGENTS.md'; Section = '^### 2a\. '; TableRow = $true; Pattern = '^\| `git commit`, `git push`.*\| \[docs/procedures/PUBLICATION\.md\]'; Desc = 'reading table row: commit / push -> PUBLICATION.md' }
    @{ Id = 'G-READ-GH'; File = 'AGENTS.md'; Section = '^### 2a\. '; TableRow = $true; Pattern = '^\| `gh auth`.*\| \[docs/procedures/PUBLICATION\.md\]'; Desc = 'reading table row: gh auth / gh api / account -> PUBLICATION.md' }
    @{ Id = 'G-READ-DIAG'; File = 'AGENTS.md'; Section = '^### 2a\. '; TableRow = $true; Pattern = '^\| Błąd, niezaliczony test.*\| \[docs/procedures/DIAGNOSE\.md\]'; Desc = 'reading table row: failure -> DIAGNOSE.md' }
    @{ Id = 'G-READ-CAP'; File = 'AGENTS.md'; Section = '^### 2a\. '; TableRow = $true; Pattern = '^\| Każde przechwytywanie obrazu lub dźwięku.*\| \[CLAUDE\.md — zakres autoryzacji\].*PROJECT_STATE'; Desc = 'reading table row: any capture -> CLAUDE.md scope + PROJECT_STATE' }
    @{ Id = 'G-READ-UNSAFE'; File = 'AGENTS.md'; Section = '^### 2a\. '; TableRow = $true; Pattern = '^\| Kod `unsafe`/FFI.*\| \[docs/UNSAFE_INVENTORY\.md\]'; Desc = 'reading table row: unsafe/FFI -> UNSAFE_INVENTORY.md' }
    @{ Id = 'G-READ-ARCH'; File = 'AGENTS.md'; Section = '^### 2a\. '; TableRow = $true; Pattern = '^\| Edycja `docs/archive/` \| zakaz edycji'; Desc = 'reading table row: archive is not edited' }
    @{ Id = 'G-CAPTURE-NEVER'; File = 'CLAUDE.md'; Pattern = 'Nigdy bez osobnej autoryzacji:\*\* pulpit/monitor, cudze lub prywatne okna, mikrofon, dźwięk systemu, loopback urządzenia, EXCLUDE, gry i aplikacje użytkownika'; Desc = 'full list of sources never captured without separate authorisation' }
    @{ Id = 'G-CONSENT'; File = 'CLAUDE.md'; Pattern = 'Wymagają zgody właściciela:\*\* instalacja globalnych narzędzi/SDK/sterowników \(`rustup`\), `rust-anything setup`, zmiana ustawień Windows, uprawnienia administratora, nowe źródła przechwytywania \(wyżej\), uruchamianie gier/GG, zapisy poza `D:\\Miki\\Programowanie\\MomentForge`, wysyłanie kodu/nagrań/danych urządzenia do usług zewnętrznych, tworzenie innych zdalnych repozytoriów'; Desc = 'full list of actions that need owner consent' }
    @{ Id = 'G-D013'; File = 'AGENTS.md'; Pattern = 'D-013'; Desc = 'primary documentation rule' }
    @{ Id = 'G-ALIAS'; File = 'AGENTS.md'; Pattern = 'alias wygrywa z funkcją'; Desc = 'PowerShell alias rule' }
    @{ Id = 'G-LITERAL'; File = 'AGENTS.md'; Pattern = '-LiteralPath'; Desc = 'PowerShell -LiteralPath rule' }
    @{ Id = 'G-NODESTR'; File = 'AGENTS.md'; Pattern = 'Brak destrukcyjnych operacji Git'; Desc = 'no destructive git operations' }
    @{ Id = 'G-PUB-ORDER'; File = 'docs/procedures/PUBLICATION.md'; Pattern = 'Authorize.*PreCommit.*PrePush'; Desc = 'publication order' }
    @{ Id = 'G-PUB-IDENT'; File = 'docs/procedures/PUBLICATION.md'; Pattern = 'user\.name = Czekosabe'; Desc = 'local git identity' }
    @{ Id = 'G-PUB-PRIV'; File = 'docs/procedures/PUBLICATION.md'; Pattern = 'Prywatność środowiska'; Desc = 'environment privacy in published docs' }
    @{ Id = 'G-EV-SNAP'; File = 'docs/procedures/EVIDENCE.md'; Pattern = 'mf-store\.ps1 -Action Create'; Desc = 'exact snapshot at task boundaries' }
    @{ Id = 'G-EV-FROZEN'; File = 'docs/procedures/EVIDENCE.md'; Pattern = 'Zabronione:\*\* nadpisywanie'; Desc = 'frozen artefacts never overwritten' }
    @{ Id = 'G-EV-CRIT'; File = 'docs/procedures/EVIDENCE.md'; Pattern = 'Kryteria zapisuje się w nagłówku skryptu PRZED pierwszym pomiarem'; Desc = 'criteria before measurement' }
    @{ Id = 'G-EV-RES'; File = 'docs/procedures/EVIDENCE.md'; Pattern = 'nigdy nie zamykaj gier/aplikacji użytkownika'; Desc = 'resource guard rule' }
)

function Get-MfDocText {
    param([string]$Root, [string]$Rel, [hashtable]$Override)
    if ($Override -and $Override.ContainsKey($Rel)) { return $Override[$Rel] }
    $p = Join-Path $Root $Rel
    if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { return $null }
    # decode without dropping a BOM (the archive hash was taken over the exact text) and normalise line ends
    return [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes($p))
}
function Get-MfLfSha256([string]$Text) {
    $lf = $Text.Replace("`r`n", "`n")
    $h = [Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($lf))
    return ([Convert]::ToHexString($h)).ToLowerInvariant()
}
function Get-MfDocManifest {
    param([string]$Root, [hashtable]$Override)
    $t = Get-MfDocText $Root 'docs/archive/manifest.json' $Override
    if ($null -eq $t) { return $null }
    try { $m = $t | ConvertFrom-Json -Depth 8 } catch { return $null }
    if ($m.format -ne 1 -or -not $m.base_commit -or $null -eq $m.files -or $null -eq $m.rows -or $null -eq $m.id_baseline) { return $null }
    return $m
}
function Get-MfArchiveVerbatimPaths {
    param([string]$Root)
    $m = Get-MfDocManifest $Root @{}
    if ($null -eq $m) { return @() }
    # only files whose WHOLE content is hashed (manifest "files") and that lie inside docs/archive/ are exempt from DOC-03 (D-237)
    @($m.files | ForEach-Object { [string]$_.path } | Where-Object { $_.StartsWith('docs/archive/') -and -not $_.Contains('..') }) | Sort-Object -Unique
}
function Get-MfRowDefinitions {
    # every table row "| <ID> |" of a register: id -> count
    param([AllowNull()][string]$Text, [string]$Pattern)
    $h = @{}
    if ($null -eq $Text) { return $h }
    foreach ($m in [regex]::Matches($Text, $Pattern)) { $k = $m.Groups[1].Value; $h[$k] = 1 + [int]$h[$k] }
    return $h
}

function Test-MfDocsIntegrity {
    param([Parameter(Mandatory)][string]$Root, [hashtable]$Override = @{})
    $problems = [System.Collections.Generic.List[string]]::new()
    $m = Get-MfDocManifest $Root $Override
    if ($null -eq $m) { $problems.Add('A1: docs/archive/manifest.json is missing, does not parse or lacks format/base_commit/files/rows/id_baseline'); return @($problems) }

    $filePaths = @($m.files | ForEach-Object { [string]$_.path })
    foreach ($p in @($filePaths + @($m.row_files | ForEach-Object { [string]$_ }) + @($m.rows | ForEach-Object { [string]$_.archive }))) {
        if (-not $p.StartsWith('docs/archive/') -or $p.Contains('..')) { $problems.Add("A1: manifest path outside docs/archive/: $p") }
    }
    foreach ($rf in @($m.row_files | ForEach-Object { [string]$_ }) + @($m.rows | ForEach-Object { [string]$_.archive }) | Sort-Object -Unique) {
        if ($filePaths -notcontains $rf) { $problems.Add("A1: archive row file has no whole-file hash in manifest.files: $rf") }
    }
    foreach ($f in @($m.files)) {
        $t = Get-MfDocText $Root ([string]$f.path) $Override
        if ($null -eq $t) { $problems.Add("A2: archived document missing: $($f.path)"); continue }
        if ((Get-MfLfSha256 $t) -ne [string]$f.sha256) { $problems.Add("A2: archived document changed (SHA-256 differs from the manifest): $($f.path)") }
    }

    $regText = @{}
    foreach ($reg in @('docs/DECISIONS.md', 'docs/KNOWN_ISSUES.md')) { $regText[$reg] = Get-MfDocText $Root $reg $Override }
    $archText = @{}
    foreach ($row in @($m.rows)) {
        $a = [string]$row.archive
        if (-not $archText.ContainsKey($a)) { $archText[$a] = Get-MfDocText $Root $a $Override }
        $at = $archText[$a]
        $id = [string]$row.id
        if ($null -eq $at) { $problems.Add("A3: archive file missing: $a ($id)"); continue }
        $lines = @(($at -split "`n") | ForEach-Object { $_.TrimEnd("`r") } | Where-Object { $_ -match ('^\|\s*' + [regex]::Escape($id) + '\s*\|') })
        if ($lines.Count -ne 1) { $problems.Add("A3: $id occurs $($lines.Count) times in $a (expected exactly 1)") }
        elseif ((Get-MfLfSha256 $lines[0]) -ne [string]$row.sha256) { $problems.Add("A3: archived row $id changed (SHA-256 differs from the manifest) in $a") }
        $rt = $regText[[string]$row.register]
        $leaf = [IO.Path]::GetFileName($a)
        $idx = @(if ($null -ne $rt) { ($rt -split "`n") | Where-Object { $_ -match ('^\|\s*' + [regex]::Escape($id) + '\s*\|') } })
        if ($idx.Count -ne 1 -or -not $idx[0].Contains($leaf)) { $problems.Add("A4: $($row.register) has no single index row for archived $id that links to $leaf") }
    }

    # A5: every index row in a register (a row that points to archive/ for its full text) belongs to an archived manifest entry - an open item
    # cannot be shortened to an index row without a recorded migration
    $archivedIds = @($m.rows | ForEach-Object { [string]$_.id })
    foreach ($reg in @('docs/DECISIONS.md', 'docs/KNOWN_ISSUES.md')) {
        $rt = $regText[$reg]
        if ($null -eq $rt) { continue }
        foreach ($mm in [regex]::Matches($rt, '(?m)^\|\s*([DL]-\d{2,3})\s*\|[^\n]*→ pełna treść\]\(archive/')) {
            if ($archivedIds -notcontains $mm.Groups[1].Value) { $problems.Add("A5: $reg has an index row for $($mm.Groups[1].Value) without an archived manifest entry") }
        }
    }

    $defs = @{
        D = Get-MfRowDefinitions $regText['docs/DECISIONS.md'] '(?m)^\|\s*(D-\d{3})\s*\|'
        L = Get-MfRowDefinitions $regText['docs/KNOWN_ISSUES.md'] '(?m)^\|\s*(L-\d{2,3})\s*\|'
        R = Get-MfRowDefinitions $regText['docs/KNOWN_ISSUES.md'] '(?m)^\|\s*(R-\d{2})\s*\|'
    }
    foreach ($kind in @('D', 'L', 'R')) {
        $base = @($m.id_baseline.$kind)
        if ($base.Count -eq 0) { $problems.Add("I1: id_baseline.$kind is empty"); continue }
        foreach ($id in $base) {
            $n = [int]$defs[$kind][[string]$id]
            if ($n -eq 0) { $problems.Add("I1: $id is no longer defined in its register (lost identifier)") }
        }
        foreach ($k in $defs[$kind].Keys) { if ($defs[$kind][$k] -gt 1) { $problems.Add("I1: $k is defined $($defs[$kind][$k]) times (duplicate definition)") } }
        if ($kind -ne 'R') {
            $nums = @($defs[$kind].Keys | ForEach-Object { [int]($_ -replace '^\D+-', '') } | Sort-Object)
            if ($nums.Count -gt 0) {
                $gaps = @(1..$nums[-1] | Where-Object { $nums -notcontains $_ })
                if ($gaps.Count -gt 0) { $problems.Add("I1: $kind numbering has gaps: $(($gaps | Select-Object -First 10) -join ', ')") }
            }
        }
    }

    $guardText = @{}
    foreach ($g in $script:MfDocGuards) {
        if (-not $guardText.ContainsKey($g.File)) { $guardText[$g.File] = Get-MfDocText $Root $g.File $Override }
        $t = $guardText[$g.File]
        if ($null -eq $t) { $problems.Add("G1: $($g.Id): file missing: $($g.File)"); continue }
        if ($g.Section) {
            # the section runs from its heading to the next heading line; outside it the pattern does not count
            $lines = @($t -split "`n" | ForEach-Object { $_.TrimEnd("`r") })
            $start = -1
            for ($i = 0; $i -lt $lines.Count; $i++) { if ($lines[$i] -match $g.Section) { $start = $i; break } }
            $sec = @()
            if ($start -ge 0) { for ($i = $start + 1; $i -lt $lines.Count -and $lines[$i] -notmatch '^#'; $i++) { $sec += $lines[$i] } }
            $cand = @(if ($g.TableRow) { $sec | Where-Object { $_ -match '^\|' } } else { $sec })
            $hit = @($cand | Where-Object { $_ -match $g.Pattern })
            if ($hit.Count -eq 0) { $problems.Add("G1: $($g.Id): mandatory safeguard removed from $($g.File) ($($g.Desc))") }
        }
        elseif ($t -notmatch $g.Pattern) { $problems.Add("G1: $($g.Id): mandatory safeguard removed from $($g.File) ($($g.Desc))") }
    }
    @($problems)
}
