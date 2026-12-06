<#
.SYNOPSIS
  Negative and positive tests of scripts/freeze-measurement.ps1 (rule: one measurement generation = one unique folder of frozen artifacts).
  Everything happens in a scratch repository created under $env:TEMP by this script and removed at the end (the path is checked before deletion).
#>
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$freeze = Join-Path $here 'freeze-measurement.ps1'
$scratch = Join-Path ([IO.Path]::GetTempPath()) ("mf-freeze-test-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $scratch | Out-Null
$results = New-Object System.Collections.Generic.List[object]
function Add-MfFreezeCase([string]$Id, [string]$Name, [int]$Expected, [int]$Actual) {
    $ok = ($Expected -eq $Actual)
    $results.Add([pscustomobject]@{ id = $Id; ok = $ok })
    Write-Host ("[{0}] {1} {2} -> exit {3} (expected {4})" -f $Id, $(if ($ok) { 'PASS' } else { 'FAIL' }), $Name, $Actual, $Expected)
}
function Invoke-MfFreeze([string[]]$Arguments) { & pwsh -NoProfile -File $freeze @Arguments *> $null; $LASTEXITCODE }
try {
    foreach ($d in 'crates/x/src', 'bin', 'scripts') { New-Item -ItemType Directory -Path (Join-Path $scratch $d) -Force | Out-Null }
    Set-Content -LiteralPath (Join-Path $scratch 'crates/x/src/lib.rs') -Value '// x'
    Set-Content -LiteralPath (Join-Path $scratch 'Cargo.toml') -Value '[workspace]'
    Set-Content -LiteralPath (Join-Path $scratch 'Cargo.lock') -Value '# lock'
    Set-Content -LiteralPath (Join-Path $scratch 'scripts/m.ps1') -Value '# script'
    Set-Content -LiteralPath (Join-Path $scratch 'bin/app.exe') -Value 'binary-one'
    $base = @('-Task', 'tx', '-SourceBinDir', (Join-Path $scratch 'bin'), '-Binaries', 'app.exe', '-Scripts', 'scripts/m.ps1', '-Root', $scratch)

    Add-MfFreezeCase 'FRZ-01' 'first freeze of generation g-one succeeds' 0 (Invoke-MfFreeze (@('-Action', 'Freeze', '-Generation', 'g-one') + $base))
    $frozenExe = Join-Path $scratch 'perf-results/tx/frozen-g-one/app.exe'
    Add-MfFreezeCase 'FRZ-02' 'frozen copy exists and is read-only' 0 $(if ((Test-Path -LiteralPath $frozenExe) -and (Get-Item -LiteralPath $frozenExe).IsReadOnly) { 0 } else { 1 })
    Add-MfFreezeCase 'FRZ-03' 'freezing the SAME generation id again is refused' 2 (Invoke-MfFreeze (@('-Action', 'Freeze', '-Generation', 'g-one') + $base))
    Set-Content -LiteralPath (Join-Path $scratch 'bin/app.exe') -Value 'binary-two (rebuilt)'
    Add-MfFreezeCase 'FRZ-04' 'a rebuilt binary under the old id is refused (no overwrite of the old artifacts)' 2 (Invoke-MfFreeze (@('-Action', 'Freeze', '-Generation', 'g-one') + $base))
    Add-MfFreezeCase 'FRZ-05' 'a NEW generation id gets its own folder' 0 (Invoke-MfFreeze (@('-Action', 'Freeze', '-Generation', 'g-two') + $base))
    Add-MfFreezeCase 'FRZ-06' 'both generations keep their own different binaries' 0 $(if ((Get-FileHash -LiteralPath $frozenExe).Hash -ne (Get-FileHash -LiteralPath (Join-Path $scratch 'perf-results/tx/frozen-g-two/app.exe')).Hash) { 0 } else { 1 })
    Add-MfFreezeCase 'FRZ-07' 'check passes while all artifacts are identical' 0 (Invoke-MfFreeze @('-Action', 'Check', '-Root', $scratch))
    $m1 = Join-Path $scratch 'perf-results/tx/manifest-g-one.json'
    Add-MfFreezeCase 'FRZ-08' 'manifest -Action Create refuses to overwrite an existing manifest' 2 $(& pwsh -NoProfile -File (Join-Path $here 'measure-manifest.ps1') -Action Create -Path $m1 -Root $scratch -BinDir (Join-Path $scratch 'bin') -RequiredBinaries 'app.exe' -Scripts 'scripts/m.ps1' -NoEnvironment *> $null; $LASTEXITCODE)
    # Task 016 (FREEZE-R01): every generation owns an exact snapshot (scripts, sources, binaries, native libraries) in the content-addressed store
    $storeScript = Join-Path $here 'mf-store.ps1'
    Add-MfFreezeCase 'FRZ-11' 'generation g-one has a verifiable snapshot' 0 $(& pwsh -NoProfile -File $storeScript -Action Verify -Id 'gen-g-one' -Root $scratch *> $null; $LASTEXITCODE)
    Set-Content -LiteralPath (Join-Path $scratch 'scripts/m.ps1') -Value '# script CHANGED after the measurement'
    $restoreDir = Join-Path $scratch 'restore-g-one'
    & pwsh -NoProfile -File $storeScript -Action Restore -Id 'gen-g-one' -Dest $restoreDir -Root $scratch *> $null
    Add-MfFreezeCase 'FRZ-12' 'the ORIGINAL script text of the generation is restorable after the live script changed' 0 $(if ((Get-Content -LiteralPath (Join-Path $restoreDir 'scripts/m.ps1') -Raw).Trim() -eq '# script') { 0 } else { 1 })
    Add-MfFreezeCase 'FRZ-13' 'a changed live script is reported against the generation snapshot' 1 $(& pwsh -NoProfile -File $storeScript -Action DiffLive -Id 'gen-g-one' -Root $scratch *> $null; $LASTEXITCODE)
    Add-MfFreezeCase 'FRZ-14' 'attaching a snapshot to an unregistered generation is refused' 2 (Invoke-MfFreeze @('-Action', 'Attach', '-Generation', 'nope-x', '-SnapshotId', 'gen-g-one', '-Root', $scratch))
    Add-MfFreezeCase 'FRZ-15' 'a generation that already has a snapshot is never re-attached' 2 (Invoke-MfFreeze @('-Action', 'Attach', '-Generation', 'g-one', '-SnapshotId', 'gen-g-two', '-Root', $scratch))
    $blob = Get-ChildItem -LiteralPath (Join-Path $scratch 'perf-results/store/blobs') -Recurse -File | Where-Object { (Get-Content -LiteralPath $_.FullName -Raw) -like 'binary-two*' } | Select-Object -First 1
    (Get-Item -LiteralPath $blob.FullName).IsReadOnly = $false
    Remove-Item -LiteralPath $blob.FullName -Force
    Add-MfFreezeCase 'FRZ-16' 'a lost blob of a generation snapshot is detected' 1 $(& pwsh -NoProfile -File $storeScript -Action Verify -Id 'gen-g-two' -Root $scratch *> $null; $LASTEXITCODE)
    Add-MfFreezeCase 'FRZ-17' 'freeze-measurement -Action Check fails too (snapshot of g-two broken)' 1 (Invoke-MfFreeze @('-Action', 'Check', '-Root', $scratch))
    # tamper with an old artifact: the check must notice
    (Get-Item -LiteralPath $frozenExe).IsReadOnly = $false
    Set-Content -LiteralPath $frozenExe -Value 'tampered'
    Add-MfFreezeCase 'FRZ-09' 'check FAILS after an old artifact was overwritten (also on its own)' 1 (Invoke-MfFreeze @('-Action', 'Check', '-Root', $scratch))
    Add-MfFreezeCase 'FRZ-10' 'bad generation id is refused' 2 (Invoke-MfFreeze (@('-Action', 'Freeze', '-Generation', '..\x') + $base))
}
finally {
    $full = (Resolve-Path -LiteralPath $scratch).Path
    if ($full.StartsWith([IO.Path]::GetTempPath().TrimEnd('\')) -and (Split-Path -Leaf $full) -like 'mf-freeze-test-*') {
        Get-ChildItem -LiteralPath $full -Recurse -Force -File | ForEach-Object { if ($_.IsReadOnly) { $_.IsReadOnly = $false } }
        Remove-Item -LiteralPath $full -Recurse -Force
    }
}
$bad = @($results | Where-Object { -not $_.ok }).Count
Write-Host "FREEZE TESTS: $($results.Count) cases, $bad not as expected"
exit $(if ($bad) { 1 } else { 0 })
