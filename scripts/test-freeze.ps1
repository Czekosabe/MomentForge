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
    # tamper with an old artifact: the check must notice
    (Get-Item -LiteralPath $frozenExe).IsReadOnly = $false
    Set-Content -LiteralPath $frozenExe -Value 'tampered'
    Add-MfFreezeCase 'FRZ-09' 'check FAILS after an old artifact was overwritten' 1 (Invoke-MfFreeze @('-Action', 'Check', '-Root', $scratch))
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
