#requires -Version 7.0
<#
.SYNOPSIS
  Regression test for L-181 (Task 024): `scripts/run-task024-hevc.ps1 -Only <regex>` must EXECUTE only the sections whose results match the filter (not just hide the
  other results) AND the selected section must not depend on a section that was skipped. Cases: HEVC-CAP-01 (cheap; no clip needed) and HEVC-SIZE-R (uses the shared `$src`
  that used to be defined in another section; its results must be real PASS results, not a failure from a missing input). For each: exit 0, the result file records only = the
  filter and executed_sections = exactly [the section], every result id equals the section, no result is FAIL/BLOCKED, and the run is much shorter than a full run (about 10
  minutes): limits 120 s / 600 s. Manual regression test (not part of quality.ps1): run it after any change of the harness structure.
.PARAMETER EditTool  mf-edittool.exe to use (a verified one: it needs the verified helper next to it)
.PARAMETER Media     the media directory
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$EditTool, [Parameter(Mandatory)][string]$Media, [string]$OutDir = (Join-Path ([IO.Path]::GetTempPath()) ("mf-harness-only-" + [guid]::NewGuid().ToString('N').Substring(0, 8))))
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Path $OutDir | Out-Null
$allProblems = 0
foreach ($case in @(@{ id = 'HEVC-CAP-01'; limit = 120 }, @{ id = 'HEVC-SIZE-R'; limit = 600 })) {
    $out = Join-Path $OutDir "$($case.id).json"; $filter = "^$($case.id)`$"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process pwsh -ArgumentList '-NoProfile', '-File', (Join-Path $PSScriptRoot 'run-task024-hevc.ps1'), '-Media', $Media, '-EditTool', $EditTool, '-Out', $out, '-OutDir', (Join-Path $OutDir "work-$($case.id)"), '-Only', $filter -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $OutDir "$($case.id).stdout.txt") -RedirectStandardError (Join-Path $OutDir "$($case.id).stderr.txt")
    if (-not $p.WaitForExit($case.limit * 1000)) { Stop-Process -Id $p.Id -Force; Write-Host "[HARNESS-ONLY/$($case.id)] FAIL timeout of $($case.limit) s (the harness did not honour -Only?)"; $allProblems++; continue }
    $sec = [int]$sw.Elapsed.TotalSeconds
    $problems = @()
    if ($p.ExitCode -ne 0) { $problems += "exit code $($p.ExitCode)" }
    if (-not (Test-Path -LiteralPath $out)) { $problems += 'no result file' }
    else {
        $j = Get-Content -LiteralPath $out -Raw | ConvertFrom-Json
        if ($j.only -cne $filter) { $problems += "only recorded as [$($j.only)]" }
        if (@($j.executed_sections).Count -ne 1 -or @($j.executed_sections)[0] -cne $case.id) { $problems += "executed_sections = [$(@($j.executed_sections) -join ',')]" }
        $bad = @($j.results | Where-Object { $_.id -cne $case.id })
        if ($bad.Count) { $problems += "$($bad.Count) results of other ids" }
        $notPass = @($j.results | Where-Object { $_.status -ne 'PASS' })
        if ($notPass.Count) { $problems += "$($notPass.Count) results not PASS: $(($notPass | ForEach-Object { "$($_.case)=$($_.status)" }) -join '; ')" }
        if (@($j.results).Count -lt 1) { $problems += "no result of $($case.id)" }
    }
    Write-Host ("[HARNESS-ONLY/{0}] {1} -Only {2} in {3} s{4}" -f $case.id, $(if ($problems.Count) { 'FAIL' } else { 'PASS' }), $filter, $sec, $(if ($problems.Count) { ': ' + ($problems -join ' | ') } else { '' }))
    if ($problems.Count) { $allProblems++ }
}
if ($OutDir -like (Join-Path ([IO.Path]::GetTempPath()) 'mf-harness-only-*') -and (Test-Path -LiteralPath $OutDir)) { Remove-Item -LiteralPath $OutDir -Recurse -Force }
if ($allProblems) { exit 1 } else { exit 0 }
