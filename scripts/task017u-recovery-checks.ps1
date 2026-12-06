#requires -Version 7.0
<#
.SYNOPSIS
  EDT-PROJECT-01 (Task 017-U): recovery of unfinished edits in the REAL window on a SYNTHETIC library, one isolated library per scenario.
  Runs the frozen mf-library.exe with --recovery-selftest (make / check / discard); the actions between the runs (killing happens inside the
  own process with abort(), modifying or renaming the synthetic source) are done here, and the original recording is hashed here independently.
  Own window and own processes only; no private recordings, no owner applications touched.
.DESCRIPTION
  Scenarios: R1 normal close, R2 own-process crash after the edit was stored, R3 own-process crash with a burst of changes still waiting in the writer
  (the last complete stored state must survive), R4 source modified, R5 source moved out of the library, R6 folder not reachable, R7 deliberate discard
  (and a late write issued before it is refused). Result file is never overwritten.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Sample, [Parameter(Mandatory)][string]$Out, [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
Set-Location -LiteralPath $Root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$exe = Join-Path $bin 'mf-library.exe'
foreach ($f in 'mf-library.exe', 'mf-mediahelper.exe') { if (-not (Test-Path -LiteralPath (Join-Path $bin $f))) { throw "$f missing in $bin" } }
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
if ([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($Root)).AvailableFreeSpace -lt 25GB) { throw 'less than 25 GiB free: not running' }
$work = Join-Path $Root ('perf-results/task017u/edt-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $work | Out-Null
$results = [System.Collections.Generic.List[object]]::new()

function Get-MfSha256([string]$Path) { (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash }

function Invoke-MfWindow([string]$Dir, [string[]]$Extra, [string]$ResultJson, [int]$TimeoutS = 150) {
    $args2 = @('--data-dir', (Join-Path $Dir 'data'), '--add-folder', (Join-Path $Dir 'rec'), '--ffmpeg-dir', $ffBin, '--no-audio', '--no-watch', '--out', $ResultJson) + $Extra
    $p = Start-Process -FilePath $exe -ArgumentList $args2 -PassThru
    if (-not $p.WaitForExit($TimeoutS * 1000)) { $p.Kill($true); return [pscustomobject]@{ exit = 'timeout'; json = $null } }
    $j = if (Test-Path -LiteralPath $ResultJson) { Get-Content -LiteralPath $ResultJson -Raw | ConvertFrom-Json } else { $null }
    [pscustomobject]@{ exit = $p.ExitCode; json = $j }
}

function Get-MfFailed($Json) { if ($null -eq $Json) { return @('no result file') } ; @($Json.checks | Where-Object { $_.status -ne 'PASS' } | ForEach-Object { "$($_.id): $($_.detail)" }) }

function New-MfScenarioDir([string]$Name) {
    $d = Join-Path $work $Name
    New-Item -ItemType Directory -Path (Join-Path $d 'rec') | Out-Null
    Copy-Item -LiteralPath $Sample -Destination (Join-Path $d 'rec/clip.mp4')
    $d
}

function Invoke-MfScenario([string]$Id, [string]$Title, [string]$MakeCrash, [scriptblock]$Between, [string]$ExpectState, [string]$Phase2 = 'check') {
    $dir = New-MfScenarioDir $Id
    $clip = Join-Path $dir 'rec/clip.mp4'
    $hash0 = Get-MfSha256 $clip
    $expect = Join-Path $dir 'expected.txt'
    $mk = @('--recovery-selftest', 'make', '--recovery-file', $clip, '--recovery-expect', $expect)
    if ($MakeCrash) { $mk += @('--recovery-crash', $MakeCrash) }
    $r1 = Invoke-MfWindow $dir $mk (Join-Path $dir 'make.json')
    $notes = [System.Collections.Generic.List[string]]::new()
    $ok = $true
    $failed1 = Get-MfFailed $r1.json
    if ($failed1.Count -gt 0) { $ok = $false; $notes.Add("make: " + ($failed1 -join '; ')) }
    if ($MakeCrash) {
        # abort() ends the process abnormally: a clean exit code would mean the crash did not happen
        if ($r1.exit -eq 0) { $ok = $false; $notes.Add('make: expected an abnormal exit (own-process crash)') } else { $notes.Add("make: own process ended abnormally (exit $($r1.exit)) as intended") }
    } elseif ($r1.exit -ne 0) { $ok = $false; $notes.Add("make: exit $($r1.exit)") }
    if ($Between) { & $Between $dir $clip | ForEach-Object { $notes.Add([string]$_) } }
    $ck = @('--recovery-selftest', $Phase2, '--recovery-file', $clip, '--recovery-expect', $expect, '--recovery-state', $ExpectState)
    $r2 = Invoke-MfWindow $dir $ck (Join-Path $dir "$Phase2.json")
    $failed2 = Get-MfFailed $r2.json
    if ($r2.exit -ne 0) { $ok = $false; $notes.Add("$Phase2 exit $($r2.exit)") }
    if ($failed2.Count -gt 0) { $ok = $false; $notes.Add("$Phase2`: " + ($failed2 -join '; ')) }
    # the original, independently: unchanged unless the scenario changed it on purpose
    $hash1 = if (Test-Path -LiteralPath $clip) { Get-MfSha256 $clip } else { '(moved by the scenario)' }
    $changedOnPurpose = $Id -in 'R4-source-modified', 'R5-source-moved', 'R6-folder-unreachable'
    if (-not $changedOnPurpose -and $hash1 -ne $hash0) { $ok = $false; $notes.Add('ORIGINAL CHANGED (independent SHA-256)') }
    $results.Add([pscustomobject]@{ id = $Id; title = $Title; status = $(if ($ok) { 'PASS' } else { 'FAIL' }); notes = $notes; sha256_original_before = $hash0; sha256_original_after = $hash1
        make = $r1.json; second = $r2.json })
}

Invoke-MfScenario 'R1-normal-close' 'normal close and restart: the edit is recovered exactly' '' $null 'Available'
Invoke-MfScenario 'R2-crash-after-store' 'own process crash (abort) after the edit was stored: recovered exactly' 'late' $null 'Available'
Invoke-MfScenario 'R3-crash-with-pending-burst' 'own process crash while a burst of changes still waits in the writer: the last complete state survives' 'early' $null 'Available'
Invoke-MfScenario 'R4-source-modified' 'source modified after the edit: ranges are NOT applied, the stored edit is kept' '' {
    param($d, $clip)
    $fs = [System.IO.File]::Open($clip, 'Append'); try { $fs.Write([byte[]](1..64), 0, 64) } finally { $fs.Dispose() }
    'source modified on purpose (64 bytes appended)'
} 'Changed'
Invoke-MfScenario 'R5-source-moved' 'source moved out of the library: state Missing, the stored edit is kept' '' {
    param($d, $clip)
    New-Item -ItemType Directory -Path (Join-Path $d 'elsewhere') | Out-Null
    Move-Item -LiteralPath $clip -Destination (Join-Path $d 'elsewhere/clip.mp4')
    'source moved on purpose'
} 'Missing'
Invoke-MfScenario 'R6-folder-unreachable' 'library folder not reachable (synthetic folder renamed): state Unavailable, the stored edit is kept' '' {
    param($d, $clip)
    Rename-Item -LiteralPath (Join-Path $d 'rec') -NewName 'rec_away'
    'synthetic folder renamed away on purpose'
} 'Unavailable'
Invoke-MfScenario 'R7-deliberate-discard' 'deliberate discard: the stored edit is gone, a late write issued before is refused, it is not offered again' '' $null 'Available' 'discard'

# R6 side check: the folder returns, the same stored edit is offered again (nothing was deleted because the folder was away)
$d6 = Join-Path $work 'R6-folder-unreachable'
Rename-Item -LiteralPath (Join-Path $d6 'rec_away') -NewName 'rec'
$clip6 = Join-Path $d6 'rec/clip.mp4'
$r = Invoke-MfWindow $d6 @('--recovery-selftest', 'check', '--recovery-file', $clip6, '--recovery-expect', (Join-Path $d6 'expected.txt'), '--recovery-state', 'Available') (Join-Path $d6 'check-after-return.json')
$f = @(Get-MfFailed $r.json)
$h6 = Get-MfSha256 $clip6
$h6before = ($results | Where-Object { $_.id -eq 'R6-folder-unreachable' }).sha256_original_before
if ($h6 -ne $h6before) { $f += 'ORIGINAL CHANGED (independent SHA-256) after the folder returned' }
$results.Add([pscustomobject]@{ id = 'R6b-folder-returns'; title = 'folder back: the stored edit is offered again and resumed exactly'; status = $(if ($f.Count -eq 0 -and $r.exit -eq 0) { 'PASS' } else { 'FAIL' }); notes = $f; second = $r.json })

$pass = @($results | Where-Object { $_.status -eq 'PASS' }).Count
$doc = [pscustomobject]@{ task = 'task017u'; id = 'EDT-PROJECT-01'; bin = $bin; exe_sha256 = (Get-MfSha256 $exe); sample_sha256 = (Get-MfSha256 $Sample); work = $work
    summary = "$pass of $($results.Count) scenarios PASS"; results = $results }
$doc | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $Out -Encoding utf8
Write-Host $doc.summary
foreach ($x in $results) { Write-Host ("{0} {1}  {2}" -f $x.status, $x.id, ($x.notes -join ' | ')) }
if ($pass -ne $results.Count) { exit 1 }
