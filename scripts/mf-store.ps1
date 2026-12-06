#requires -Version 7.0
<#
.SYNOPSIS
  Local content-addressed store and exact snapshots (Task 016: PUB-R03, FREEZE-R01; rule: every task boundary and every official measurement
  generation keeps an exact, restorable copy of what it used - not only hashes).

.DESCRIPTION
  Layout (all under perf-results/store, which is ignored by Git and is never published):
    blobs/<aa>/<sha256>     one immutable, read-only file per distinct content (identical content is stored once and shared by all snapshots)
    snapshots/<id>.json     the manifest of one snapshot: base commit, content hash, every file with its SHA-256 and size (read-only)
    index.jsonl             append-only: id, kind, creation time, SHA-256 of the manifest file (detects a replaced manifest)
  A snapshot contains every non-ignored file of the repository (tracked and new; `git ls-files -c -o --exclude-standard`, so no target/, perf-results/,
  tools/, library-data/ or DLLs unless they are passed explicitly as -ExtraDirs/-ExtraFiles, e.g. the pinned native libraries of a measurement generation).
  Outside a Git repository (tests) every file below the root except perf-results/target/.git is taken.
  Nothing is ever overwritten or deleted: an existing id is refused, an existing blob is only compared.

  -Action Create  -Id <id> [-Kind checkpoint|generation] [-ExtraDirs a,b] [-ExtraFiles f,g] [-Note text]
  -Action Verify  -Id <id>        manifest unchanged since creation (index) + every blob present with the recorded SHA-256   (exit 0 / 1)
  -Action DiffLive -Id <id>       compares the LIVE tree with the snapshot: CHANGED / MISSING / NEW files                    (exit 0 identical / 1 differs)
  -Action Restore -Id <id> -Dest <new or empty folder>   materialises the snapshot with hash verification of every file    (exit 0 / 1 / 2)
  -Action List
  Exit codes: 0 ok, 1 verification difference, 2 refused / bad arguments.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Create', 'Verify', 'DiffLive', 'Restore', 'List')][string]$Action,
    [string]$Id = '',
    [ValidateSet('checkpoint', 'generation')][string]$Kind = 'checkpoint',
    [string[]]$ExtraDirs = @(),
    [string[]]$ExtraFiles = @(),
    [string]$Note = '',
    # exact-state snapshots of a tree that already has LATER changes: leave files out (-Exclude a,b) or take a named replacement for a file (-Override path=fullpath);
    # both are written into the manifest (excluded[] / overridden[]) so nothing is hidden
    [string[]]$Exclude = @(),
    [string[]]$Override = @(),
    [string]$Dest = '',
    [string]$Root = '',
    [string]$StoreDir = ''
)
$ErrorActionPreference = 'Stop'
$ExtraDirs = @($ExtraDirs | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$ExtraFiles = @($ExtraFiles | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$Exclude = @($Exclude | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ } | ForEach-Object { $_.Replace('\', '/') })
$Override = @($Override | ForEach-Object { $_ -split ';' } | Where-Object { $_ })
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$Root = [IO.Path]::GetFullPath($Root)
if (-not $StoreDir) { $StoreDir = Join-Path $Root 'perf-results/store' }
$blobDir = Join-Path $StoreDir 'blobs'
$snapDir = Join-Path $StoreDir 'snapshots'
$indexFile = Join-Path $StoreDir 'index.jsonl'

function Get-MfSha256([string]$Path) { (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant() }
function Get-MfBlobPath([string]$Sha) { Join-Path (Join-Path $blobDir $Sha.Substring(0, 2)) $Sha }
function Get-MfRel([string]$Full) { [IO.Path]::GetRelativePath($Root, $Full).Replace('\', '/') }
function Test-MfSnapshotId([string]$Value) { $Value -match '^[A-Za-z0-9][A-Za-z0-9._-]{2,79}$' }

function Get-MfTreeFiles {
    # [pscustomobject]@{ Path = logical path in the snapshot; Source = full path on disk }, plus the list of tracked files that no longer exist
    $files = [System.Collections.Generic.List[object]]::new()
    $deleted = [System.Collections.Generic.List[string]]::new()
    if (Test-Path -LiteralPath (Join-Path $Root '.git')) {
        $raw = & git -C $Root ls-files -c -o --exclude-standard -z
        foreach ($rel in ($raw -join '' -split "`0" | Where-Object { $_ })) {
            $full = Join-Path $Root $rel
            if (Test-Path -LiteralPath $full -PathType Leaf) { $files.Add([pscustomobject]@{ Path = $rel.Replace('\', '/'); Source = $full }) } else { $deleted.Add($rel.Replace('\', '/')) }
        }
    } else {
        foreach ($f in Get-ChildItem -LiteralPath $Root -Recurse -File -Force) {
            $rel = Get-MfRel $f.FullName
            if ($rel -match '^(perf-results|target|\.git)/') { continue }
            $files.Add([pscustomobject]@{ Path = $rel; Source = $f.FullName })
        }
    }
    foreach ($d in $ExtraDirs) {
        $full = if ([IO.Path]::IsPathRooted($d)) { $d } else { Join-Path $Root $d }
        if (-not (Test-Path -LiteralPath $full -PathType Container)) { throw "extra folder missing: $d" }
        foreach ($f in Get-ChildItem -LiteralPath $full -Recurse -File -Force) { $files.Add([pscustomobject]@{ Path = ('extra/' + (Get-MfRel $f.FullName)); Source = $f.FullName }) }
    }
    foreach ($e in $ExtraFiles) {
        $full = if ([IO.Path]::IsPathRooted($e)) { $e } else { Join-Path $Root $e }
        if (-not (Test-Path -LiteralPath $full -PathType Leaf)) { throw "extra file missing: $e" }
        $files.Add([pscustomobject]@{ Path = ('extra/' + (Get-MfRel $full)); Source = $full })
    }
    [pscustomobject]@{ Files = $files; Deleted = $deleted }
}

function Get-MfManifest([string]$SnapshotId) {
    $p = Join-Path $snapDir "$SnapshotId.json"
    if (-not (Test-Path -LiteralPath $p)) { return $null }
    Get-Content -LiteralPath $p -Raw | ConvertFrom-Json
}

switch ($Action) {
    'List' {
        if (Test-Path -LiteralPath $indexFile) { Get-Content -LiteralPath $indexFile | ForEach-Object { $e = $_ | ConvertFrom-Json; Write-Host ("{0}  {1,-10}  {2}  files={3}  content={4}" -f $e.created, $e.kind, $e.id, $e.files, $e.content_hash.Substring(0, 12)) } } else { Write-Host 'store: empty' }
        exit 0
    }
    'Create' {
        if (-not (Test-MfSnapshotId $Id)) { Write-Host 'ERROR: snapshot id must be 3-80 characters of [A-Za-z0-9._-]'; exit 2 }
        $manPath = Join-Path $snapDir "$Id.json"
        if (Test-Path -LiteralPath $manPath) { Write-Host "ERROR: snapshot '$Id' already exists; snapshots are never overwritten (use a new id)"; exit 2 }
        New-Item -ItemType Directory -Force -Path $blobDir, $snapDir | Out-Null
        $tree = Get-MfTreeFiles
        $overridden = [System.Collections.Generic.List[object]]::new()
        foreach ($o in $Override) {
            $k = $o.IndexOf('='); $rel = $o.Substring(0, $k).Replace('\', '/'); $src = $o.Substring($k + 1)
            $hit = @($tree.Files | Where-Object { $_.Path -eq $rel })
            if ($hit.Count -ne 1 -or -not (Test-Path -LiteralPath $src -PathType Leaf)) { Write-Host "ERROR: override target '$rel' not in the tree or replacement missing"; exit 2 }
            $overridden.Add([ordered]@{ path = $rel; live_sha256 = (Get-MfSha256 $hit[0].Source); replacement_sha256 = (Get-MfSha256 $src) }); $hit[0].Source = $src
        }
        $excluded = @($tree.Files | Where-Object { $Exclude -contains $_.Path } | ForEach-Object { $_.Path })
        $tree.Files = @($tree.Files | Where-Object { $Exclude -notcontains $_.Path })
        $entries = [System.Collections.Generic.List[object]]::new()
        $newBlobs = 0; $bytes = 0L; $newBytes = 0L
        foreach ($f in ($tree.Files | Sort-Object Path)) {
            $sha = Get-MfSha256 $f.Source
            $size = (Get-Item -LiteralPath $f.Source).Length
            $bp = Get-MfBlobPath $sha
            if (-not (Test-Path -LiteralPath $bp)) {
                New-Item -ItemType Directory -Force -Path (Split-Path -Parent $bp) | Out-Null
                $tmp = "$bp.tmp-$PID"
                Copy-Item -LiteralPath $f.Source -Destination $tmp
                Move-Item -LiteralPath $tmp -Destination $bp
                (Get-Item -LiteralPath $bp).IsReadOnly = $true
                $newBlobs++; $newBytes += $size
            }
            $bytes += $size
            $entries.Add([ordered]@{ path = $f.Path; sha256 = $sha; size = $size })
        }
        $lines = ($entries | ForEach-Object { "$($_.path):$($_.sha256)" }) -join "`n"
        $content = [BitConverter]::ToString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($lines))).Replace('-', '').ToLowerInvariant()
        $head = $null
        if (Test-Path -LiteralPath (Join-Path $Root '.git')) { $head = (& git -C $Root rev-parse HEAD).Trim() }
        $man = [ordered]@{ schema = 1; id = $Id; kind = $Kind; created = (Get-Date).ToString('o'); base_head = $head; content_hash = $content; note = $Note
            excluded = $excluded; overridden = @($overridden); file_count = $entries.Count; total_bytes = $bytes; deleted_tracked = @($tree.Deleted); files = @($entries) }
        ($man | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath $manPath -Encoding utf8
        (Get-Item -LiteralPath $manPath).IsReadOnly = $true
        $idx = [ordered]@{ id = $Id; kind = $Kind; created = $man.created; manifest_sha256 = (Get-MfSha256 $manPath); content_hash = $content; files = $entries.Count }
        Add-Content -LiteralPath $indexFile -Value ($idx | ConvertTo-Json -Compress)
        Write-Host ("snapshot '{0}' ({1}): {2} files, {3:N1} MiB, {4} new blobs ({5:N1} MiB), content hash {6}, base {7}" -f $Id, $Kind, $entries.Count, ($bytes / 1MB), $newBlobs, ($newBytes / 1MB), $content.Substring(0, 12), $(if ($head) { $head.Substring(0, 7) } else { 'none' }))
        exit 0
    }
    'Verify' {
        $man = Get-MfManifest $Id
        if (-not $man) { Write-Host "snapshot '$Id': MISSING manifest"; exit 1 }
        $bad = 0
        $rec = @(Get-Content -LiteralPath $indexFile | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.id -eq $Id })
        if ($rec.Count -ne 1) { Write-Host "snapshot '$Id': index has $($rec.Count) records (expected 1)"; $bad++ }
        elseif ((Get-MfSha256 (Join-Path $snapDir "$Id.json")) -ne $rec[0].manifest_sha256) { Write-Host "snapshot '$Id': MANIFEST CHANGED since creation"; $bad++ }
        foreach ($e in $man.files) {
            $bp = Get-MfBlobPath $e.sha256
            if (-not (Test-Path -LiteralPath $bp)) { Write-Host "MISSING blob for $($e.path)"; $bad++; continue }
            if ((Get-MfSha256 $bp) -ne $e.sha256) { Write-Host "CORRUPT blob for $($e.path)"; $bad++ }
        }
        if ($bad) { Write-Host "snapshot '$Id': FAIL ($bad problem(s))"; exit 1 }
        Write-Host "snapshot '$Id': PASS ($($man.file_count) files, content hash $($man.content_hash.Substring(0, 12)))"; exit 0
    }
    'DiffLive' {
        $man = Get-MfManifest $Id
        if (-not $man) { Write-Host "snapshot '$Id': MISSING manifest"; exit 1 }
        $diff = 0
        $known = @{}
        foreach ($e in $man.files) {
            $known[$e.path] = $true
            if ($e.path.StartsWith('extra/')) { $live = Join-Path $Root $e.path.Substring(6) } else { $live = Join-Path $Root $e.path }
            if (-not (Test-Path -LiteralPath $live -PathType Leaf)) { Write-Host "MISSING  $($e.path)"; $diff++; continue }
            if ((Get-MfSha256 $live) -ne $e.sha256) { Write-Host "CHANGED  $($e.path)"; $diff++ }
        }
        $saveExtraDirs = $ExtraDirs; $saveExtraFiles = $ExtraFiles
        $script:ExtraDirs = @(); $script:ExtraFiles = @()
        foreach ($f in (Get-MfTreeFiles).Files) { if (-not $known.ContainsKey($f.Path)) { Write-Host "NEW      $($f.Path)"; $diff++ } }
        $script:ExtraDirs = $saveExtraDirs; $script:ExtraFiles = $saveExtraFiles
        if ($diff) { Write-Host "live tree vs snapshot '$Id': $diff difference(s)"; exit 1 }
        Write-Host "live tree vs snapshot '$Id': identical"; exit 0
    }
    'Restore' {
        $man = Get-MfManifest $Id
        if (-not $man) { Write-Host "snapshot '$Id': MISSING manifest"; exit 2 }
        if (-not $Dest) { Write-Host 'ERROR: -Dest is required'; exit 2 }
        $destFull = [IO.Path]::GetFullPath($Dest)
        if ((Test-Path -LiteralPath $destFull) -and @(Get-ChildItem -LiteralPath $destFull -Force).Count -gt 0) { Write-Host "ERROR: destination exists and is not empty: $destFull (nothing is overwritten)"; exit 2 }
        New-Item -ItemType Directory -Force -Path $destFull | Out-Null
        $bad = 0
        foreach ($e in $man.files) {
            $bp = Get-MfBlobPath $e.sha256
            if (-not (Test-Path -LiteralPath $bp) -or (Get-MfSha256 $bp) -ne $e.sha256) { Write-Host "BAD blob for $($e.path)"; $bad++; continue }
            $target = Join-Path $destFull $e.path
            if (-not [IO.Path]::GetFullPath($target).StartsWith($destFull)) { Write-Host "refused path outside the destination: $($e.path)"; $bad++; continue }
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
            Copy-Item -LiteralPath $bp -Destination $target
            (Get-Item -LiteralPath $target).IsReadOnly = $false
        }
        if ($bad) { Write-Host "restore of '$Id': FAIL ($bad)"; exit 1 }
        Write-Host "restored '$Id': $($man.file_count) files into $destFull"; exit 0
    }
}
