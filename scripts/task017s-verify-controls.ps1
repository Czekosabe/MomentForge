#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-S, OUT-VERIFY-01/02, OUT-CANCEL-01, OUT-SIZE-01: the production check of a written file (`mf-edittool export-verify`: decoded pictures, streams, durations, audio start,
  size) applied to a good file and to files damaged on purpose; and a cancel at the start of the validation of a real export. A check that cannot fail proves nothing.
.DESCRIPTION
  -ReplayArgs  the serialized request of a window export (MF_EXPORT_TRACE_DIR `*-replay-args.txt`; MP4/H.264, mixed audio, 3 ranges, 25 MB limit); its source film must exist.
  -Historical  the file of that request that Task 017-R found to have 278 packets and 277 decoded pictures (L-108).
  Every control prints one JSON line; the exit code is 1 when any control does not behave as expected.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ReplayArgs, [Parameter(Mandatory)][string]$Historical, [Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$OutDir, [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-edittool.exe'
$ff = (Get-ChildItem (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$base = @(Get-Content -LiteralPath $ReplayArgs | Where-Object { $_ -ne '' })
$input = $base[[array]::IndexOf($base, '--input') + 1]
$srcHash = (Get-FileHash -LiteralPath $input -Algorithm SHA256).Hash
function New-MfArgsFile([string]$Name, [string]$Cmd, [hashtable]$Replace = @{}, [string[]]$Extra = @()) {
    $lines = [System.Collections.Generic.List[string]]::new(); $lines.Add($Cmd)
    for ($i = 1; $i -lt $base.Count; $i++) {
        $l = $base[$i]
        if ($Replace.ContainsKey($l)) { $lines.Add($l); $lines.Add($Replace[$l]); $i++ } else { $lines.Add($l) }
    }
    foreach ($x in $Extra) { $lines.Add($x) }
    $p = Join-Path $OutDir $Name; Set-Content -LiteralPath $p -Value $lines -Encoding utf8; $p
}
$results = [System.Collections.Generic.List[object]]::new(); $bad = 0
function Add-MfControl([string]$Id, [string]$Expect, [string]$ErrorRegex, [string]$ArgsFile, [string]$File, [string[]]$More = @()) {
    # stdout only: FFmpeg writes its own log lines to stderr, the result is one JSON line on stdout
    $raw = (& $exe --args-file $ArgsFile --verify-file $File @More 2>$null | Out-String)
    $j = $null; try { $j = $raw | ConvertFrom-Json } catch { }
    $accepted = [bool]($j -and $j.ok)
    $want = ($Expect -eq 'accept')
    $reasonOk = $want -or ($j -and $j.error -match $ErrorRegex)
    $status = if ($accepted -eq $want -and $reasonOk) { 'PASS' } else { 'FAIL' }
    if ($status -ne 'PASS') { $script:bad++ }
    $line = [ordered]@{ control = $Id; expected = $Expect; status = $status; accepted = $accepted; error = $j.error; planned_frames = $j.planned_frames; verify_seconds = $j.verify_seconds; check = $j.check }
    $results.Add([pscustomobject]$line); ($line | ConvertTo-Json -Compress -Depth 4)
}
# a good file made by THIS build with the request of the window
$good = Join-Path $OutDir 'good'; New-Item -ItemType Directory -Force -Path $good | Out-Null
$exportArgs = New-MfArgsFile 'args-export.txt' 'export' @{ '--out-dir' = $good }
$e = (& $exe --args-file $exportArgs 2>$null | Out-String) | ConvertFrom-Json
if (-not $e.ok) { throw "the good file could not be made: $($e.error)" }
$goodFile = $e.files[0].path
$verifyArgs = New-MfArgsFile 'args-verify.txt' 'export-verify'
Add-MfControl 'C0-good-file-made-by-this-build' 'accept' '' $verifyArgs $goodFile
Add-MfControl 'C1-historical-L108-278-packets-277-pictures' 'reject' 'hidden|pictures' $verifyArgs $Historical
# damaged files made from the good one
$trunc = Join-Path $OutDir 'C2-truncated.mp4'
$len = (Get-Item -LiteralPath $goodFile).Length; $fs = [IO.File]::OpenRead($goodFile); $buf = New-Object byte[] ([int]($len * 0.55)); [void]$fs.Read($buf, 0, $buf.Length); $fs.Dispose(); [IO.File]::WriteAllBytes($trunc, $buf)
Add-MfControl 'C2-truncated-file' 'reject' '.' $verifyArgs $trunc
$short = Join-Path $OutDir 'C3-ends-early.mp4'
& (Join-Path $ff 'ffmpeg.exe') -v error -y -i $goodFile -map 0 -c copy -t 5 $short 2>&1 | Out-Null
Add-MfControl 'C3-valid-file-that-ends-early' 'reject' 'pictures were written|pictures' $verifyArgs $short
$noaud = Join-Path $OutDir 'C4-no-audio.mp4'
& (Join-Path $ff 'ffmpeg.exe') -v error -y -i $goodFile -map 0:v -c copy $noaud 2>&1 | Out-Null
Add-MfControl 'C4-audio-track-missing' 'reject' 'streams' $verifyArgs $noaud
$late = Join-Path $OutDir 'C5-audio-300ms-late.mp4'
& (Join-Path $ff 'ffmpeg.exe') -v error -y -i $goodFile -itsoffset 0.3 -i $goodFile -map 0:v -map 1:a -c copy $late 2>&1 | Out-Null
Add-MfControl 'C5-audio-offset-300ms' 'reject' 'audio' $verifyArgs $late
$junk = Join-Path $OutDir 'C6-not-a-media-file.mp4'; [IO.File]::WriteAllBytes($junk, [byte[]](1..200 | ForEach-Object { $_ % 251 }))
Add-MfControl 'C6-not-a-media-file' 'reject' '.' $verifyArgs $junk
$small = New-MfArgsFile 'args-verify-limit-10MB.txt' 'export-verify' @{ '--limit' = '10.000000MB' }
Add-MfControl 'C7-over-the-size-limit-OUT-SIZE-01' 'reject' 'over the limit|limit' $small $goodFile
Add-MfControl 'C8-cancel-60ms-into-the-check-of-an-existing-file' 'reject' 'cancel|could not be read' $verifyArgs $goodFile @('--cancel-after-ms', '60')
# OUT-CANCEL-01: a real export cancelled when the validation starts: nothing published, no leftovers, the original untouched
$cdir = Join-Path $OutDir 'cancel-out'; New-Item -ItemType Directory -Force -Path $cdir | Out-Null
$cancelArgs = New-MfArgsFile 'args-export-cancel.txt' 'export' @{ '--out-dir' = $cdir } @('--cancel-at-validation')
$c = (& $exe --args-file $cancelArgs 2>$null | Out-String) | ConvertFrom-Json
$left = @(Get-ChildItem -LiteralPath $cdir -Force)
$same = (Get-FileHash -LiteralPath $input -Algorithm SHA256).Hash -eq $srcHash
$st = if (-not $c.ok -and $c.error -match 'cancel' -and $left.Count -eq 0 -and $same -and @($c.files).Count -eq 0) { 'PASS' } else { 'FAIL' }
if ($st -ne 'PASS') { $bad++ }
$line = [ordered]@{ control = 'C9-OUT-CANCEL-01-export-cancelled-at-the-start-of-validation'; expected = 'cancelled, nothing published, no leftovers'; status = $st; ok = $c.ok; error = $c.error; files_published = @($c.files).Count; leftovers = ($left | ForEach-Object Name) -join ','; original_unchanged = $same }
$results.Add([pscustomobject]$line); ($line | ConvertTo-Json -Compress)
$results | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $OutDir 'summary.json') -Encoding utf8
if ($bad) { exit 1 }
