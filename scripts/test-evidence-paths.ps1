#requires -Version 7.0
# Self-test of scripts/mf-evidence-paths.ps1 on synthetic folders inside perf-results/task052/selftest (Task 052). Exit 0 = all PASS.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'mf-evidence-paths.ps1')
$fail = 0
function Test-MfCase([string]$Name, [scriptblock]$Body) { try { & $Body; Write-Host "PASS $Name" } catch { Write-Host "FAIL $Name :: $($_.Exception.Message)"; $script:fail++ } }
$base = 'perf-results/task052/selftest'
Test-MfCase 'two logs of the same stem differ and the first keeps its bytes' {
    $a = New-MfRunLogPath -Dir $base -Stem 'x'; Set-Content -LiteralPath $a -Value 'earlier'
    $b = New-MfRunLogPath -Dir $base -Stem 'x'
    if ($a -eq $b) { throw 'same path' }
    if ((Get-Content -LiteralPath $a -Raw).Trim() -ne 'earlier') { throw 'earlier log changed' }
}
Test-MfCase 'two run folders differ' {
    $a = New-MfRunFolder -Dir $base -Stem 'r'; Set-Content -LiteralPath (Join-Path $a 'k.txt') -Value 'old'
    $b = New-MfRunFolder -Dir $base -Stem 'r'
    if ($a -eq $b) { throw 'same folder' }
    if (-not (Test-Path -LiteralPath (Join-Path $a 'k.txt'))) { throw 'earlier folder changed' }
}
Test-MfCase 'a folder outside perf-results is refused' { $r = $false; try { New-MfRunFolder -Dir 'C:\Windows\Temp\x' -Stem 'a' } catch { $r = $true }; if (-not $r) { throw 'accepted' } }
Test-MfCase 'a relative escape is refused' { $r = $false; try { New-MfRunLogPath -Dir 'perf-results/../docs' -Stem 'a' } catch { $r = $true }; if (-not $r) { throw 'accepted' } }
Test-MfCase 'a stem with a separator is refused' { $r = $false; try { New-MfRunLogPath -Dir $base -Stem '..\a' } catch { $r = $true }; if (-not $r) { throw 'accepted' } }
if ($fail) { Write-Host "$fail FAIL"; exit 1 } else { Write-Host 'ALL PASS'; exit 0 }
