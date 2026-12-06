#requires -Version 7.0
<#
.SYNOPSIS
  FREEZE-R01 / PUB-R03 tests of scripts/mf-store.ps1 (content-addressed store, exact snapshots) and of its use by freeze-measurement.ps1.
  Everything happens in a scratch repository under the system temp directory (created and removed here; the path is checked before deletion).
#>
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$store = Join-Path $here 'mf-store.ps1'
$scratch = Join-Path ([IO.Path]::GetTempPath()) ("mf-store-test-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $scratch | Out-Null
$results = New-Object System.Collections.Generic.List[object]
function Add-MfStoreCase([string]$Id, [string]$Name, $Expected, $Actual) {
    $ok = ($Expected -eq $Actual)
    $results.Add([pscustomobject]@{ id = $Id; ok = $ok })
    Write-Host ("[{0}] {1} {2} -> {3} (expected {4})" -f $Id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $Name, $Actual, $Expected)
}
function Invoke-MfStore([string[]]$Arguments) { & pwsh -NoProfile -File $store @Arguments -Root $scratch *> $null; $LASTEXITCODE }
function Set-MfWritable([string]$Path) { (Get-Item -LiteralPath $Path).IsReadOnly = $false }
try {
    foreach ($d in 'crates/x/src', 'scripts', 'natives') { New-Item -ItemType Directory -Path (Join-Path $scratch $d) -Force | Out-Null }
    Set-Content -LiteralPath (Join-Path $scratch 'crates/x/src/lib.rs') -Value '// x'
    Set-Content -LiteralPath (Join-Path $scratch 'scripts/measure.ps1') -Value '# the original scoring script'
    Set-Content -LiteralPath (Join-Path $scratch 'Cargo.lock') -Value '# lock'
    Set-Content -LiteralPath (Join-Path $scratch 'natives/lib.dll') -Value 'native-bytes'
    Add-MfStoreCase 'STO-01' 'snapshot of the tree plus a native folder is created' 0 (Invoke-MfStore @('-Action', 'Create', '-Id', 'snap-one', '-ExtraDirs', 'natives'))
    Add-MfStoreCase 'STO-02' 'the same id is refused (no overwrite)' 2 (Invoke-MfStore @('-Action', 'Create', '-Id', 'snap-one'))
    Add-MfStoreCase 'STO-03' 'bad id is refused' 2 (Invoke-MfStore @('-Action', 'Create', '-Id', '..x'))
    Add-MfStoreCase 'STO-04' 'verify passes on an untouched store' 0 (Invoke-MfStore @('-Action', 'Verify', '-Id', 'snap-one'))
    $blobs = @(Get-ChildItem -LiteralPath (Join-Path $scratch 'perf-results/store/blobs') -Recurse -File)
    Add-MfStoreCase 'STO-05' 'blobs are read-only' 1 $(if (@($blobs | Where-Object { -not $_.IsReadOnly }).Count -eq 0) { 1 } else { 0 })
    # identical content is stored once: a second snapshot of the same tree adds no blob
    Invoke-MfStore @('-Action', 'Create', '-Id', 'snap-two', '-ExtraDirs', 'natives') | Out-Null
    Add-MfStoreCase 'STO-06' 'a second snapshot of identical content adds no new blob' $blobs.Count @(Get-ChildItem -LiteralPath (Join-Path $scratch 'perf-results/store/blobs') -Recurse -File).Count
    Add-MfStoreCase 'STO-07' 'live tree identical to the snapshot' 0 (Invoke-MfStore @('-Action', 'DiffLive', '-Id', 'snap-one', '-ExtraDirs', 'natives'))
    # a scoring script is CHANGED after the measurement
    Set-Content -LiteralPath (Join-Path $scratch 'scripts/measure.ps1') -Value '# a different script'
    Add-MfStoreCase 'STO-08' 'a changed script is detected' 1 (Invoke-MfStore @('-Action', 'DiffLive', '-Id', 'snap-one', '-ExtraDirs', 'natives'))
    # ... but its ORIGINAL text is still restorable from the snapshot
    $rest = Join-Path $scratch 'restored'
    Add-MfStoreCase 'STO-09' 'restore into a new folder works' 0 (Invoke-MfStore @('-Action', 'Restore', '-Id', 'snap-one', '-Dest', $rest))
    Add-MfStoreCase 'STO-10' 'the restored script is the ORIGINAL (not the changed one)' 1 $(if ((Get-Content -LiteralPath (Join-Path $rest 'scripts/measure.ps1') -Raw).Trim() -eq '# the original scoring script') { 1 } else { 0 })
    Add-MfStoreCase 'STO-11' 'the native file is restored too' 1 $(if ((Get-Content -LiteralPath (Join-Path $rest 'extra/natives/lib.dll') -Raw).Trim() -eq 'native-bytes') { 1 } else { 0 })
    Add-MfStoreCase 'STO-12' 'restore into a non-empty folder is refused' 2 (Invoke-MfStore @('-Action', 'Restore', '-Id', 'snap-one', '-Dest', $rest))
    # a script is MISSING
    Remove-Item -LiteralPath (Join-Path $scratch 'scripts/measure.ps1') -Force
    Add-MfStoreCase 'STO-13' 'a missing script is detected' 1 (Invoke-MfStore @('-Action', 'DiffLive', '-Id', 'snap-one', '-ExtraDirs', 'natives'))
    Add-MfStoreCase 'STO-14' 'the snapshot is still intact and verifiable' 0 (Invoke-MfStore @('-Action', 'Verify', '-Id', 'snap-one'))
    # damage to the store itself: changed manifest, missing blob, corrupted blob
    $man = Join-Path $scratch 'perf-results/store/snapshots/snap-two.json'
    Set-MfWritable $man; Add-Content -LiteralPath $man -Value ' '
    Add-MfStoreCase 'STO-15' 'a changed manifest is detected' 1 (Invoke-MfStore @('-Action', 'Verify', '-Id', 'snap-two'))
    $one = (Get-Content -LiteralPath (Join-Path $scratch 'perf-results/store/snapshots/snap-one.json') -Raw | ConvertFrom-Json).files | Where-Object { $_.path -eq 'Cargo.lock' }
    $bp = Join-Path $scratch "perf-results/store/blobs/$($one.sha256.Substring(0, 2))/$($one.sha256)"
    Set-MfWritable $bp; Set-Content -LiteralPath $bp -Value 'tampered'
    Add-MfStoreCase 'STO-16' 'a corrupted blob is detected' 1 (Invoke-MfStore @('-Action', 'Verify', '-Id', 'snap-one'))
    Remove-Item -LiteralPath $bp -Force
    Add-MfStoreCase 'STO-17' 'a missing blob is detected' 1 (Invoke-MfStore @('-Action', 'Verify', '-Id', 'snap-one'))
    Add-MfStoreCase 'STO-18' 'List works' 0 (Invoke-MfStore @('-Action', 'List'))
} finally {
    $tmpRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
    if ($scratch.StartsWith($tmpRoot) -and (Split-Path -Leaf $scratch).StartsWith('mf-store-test-')) {
        Get-ChildItem -LiteralPath $scratch -Recurse -File -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.IsReadOnly = $false }
        Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
    }
}
$bad = @($results | Where-Object { -not $_.ok }).Count
Write-Host "STORE TESTS: $($results.Count) cases, $bad not as expected"
exit $(if ($bad) { 1 } else { 0 })
