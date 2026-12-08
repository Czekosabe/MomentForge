#requires -Version 7.0
<#
.SYNOPSIS
  Regression test (Task 024 remediation, independent review finding 1): the tree hash of check-publication.ps1 must complete for a repository with MANY files with long
  names. git answers `hash-object --stdin-paths` line by line; when its stdout pipe fills it stops reading stdin, so a synchronous write of all paths before reading stdout
  hung for ever (650+ long paths). The test builds a scratch repository (own temporary directory, removed after a path check), runs `-Action ContentHash` and
  `-Action CommitHash` with a timeout, and requires exit 0 and a valid 64-character hash in both, equal to each other (clean tree).
.NOTES
  Statuses PASS / FAIL; a hang is a FAIL (the process is killed). Exit 0 only for PASS.
#>
[CmdletBinding()]
param([int]$Files = 2000, [int]$TimeoutSec = 90)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$checker = Join-Path $PSScriptRoot 'check-publication.ps1'
$work = Join-Path ([IO.Path]::GetTempPath()) ("mf-hash-large-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$io = $work + '-io'; New-Item -ItemType Directory -Path $io | Out-Null   # outputs OUTSIDE the scratch repository (untracked files would change its working-tree hash)
$fail = $false
function Get-MfHashRun([string]$Action) {
    $out = Join-Path $io "$Action.out"; $err = Join-Path $io "$Action.err"
    $p = Start-Process pwsh -ArgumentList '-NoProfile', '-File', $checker, '-Action', $Action, '-Root', $work -PassThru -WindowStyle Hidden -RedirectStandardOutput $out -RedirectStandardError $err -Environment @{ MF_PUB_TEST = '1' }
    if (-not $p.WaitForExit($TimeoutSec * 1000)) { Stop-Process -Id $p.Id -Force; return [pscustomobject]@{ Hang = $true; Code = -1; Text = '' } }
    [pscustomobject]@{ Hang = $false; Code = $p.ExitCode; Text = (Get-Content -LiteralPath $out -Raw).Trim() }
}
try {
    git -C $work init -q; git -C $work config user.email 'test@example.invalid'; git -C $work config user.name 'test'
    1..$Files | ForEach-Object { Set-Content -LiteralPath (Join-Path $work "a_fairly_long_file_name_to_fill_the_pipe_buffer_$_.txt") -Value "x$_" }
    git -C $work add -A; git -C $work commit -q -m init
    $c = Get-MfHashRun 'ContentHash'; $m = Get-MfHashRun 'CommitHash'
    foreach ($r in @(@('ContentHash', $c), @('CommitHash', $m))) {
        $ok = (-not $r[1].Hang) -and $r[1].Code -eq 0 -and $r[1].Text -cmatch '\A[0-9A-F]{64}\z'
        Write-Host ("[HASH-LARGE/{0}] {1} {2} files: hang={3} exit={4} hash={5}" -f $r[0], $(if ($ok) { 'PASS' } else { 'FAIL' }), $Files, $r[1].Hang, $r[1].Code, $r[1].Text)
        if (-not $ok) { $fail = $true }
    }
    $same = ($c.Text -ceq $m.Text)
    Write-Host ("[HASH-LARGE/equal] {0} the working-tree hash equals the commit hash of the clean repository" -f $(if ($same) { 'PASS' } else { 'FAIL' }))
    if (-not $same) { $fail = $true }
} finally {
    # only the directory created above, after a path check
    foreach ($d in @($work, $io)) { if ($d -like (Join-Path ([IO.Path]::GetTempPath()) 'mf-hash-large-*') -and (Test-Path -LiteralPath $d)) { Remove-Item -LiteralPath $d -Recurse -Force } }
}
if ($fail) { exit 1 } else { exit 0 }
