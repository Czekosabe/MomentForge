#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-U (L-124): a corrected evaluator for OUT-CANCEL-01 / control C9 ("an export cancelled when the validation of the written file starts").
  The historical evaluator (scripts/task017s-verify-controls.ps1, frozen in earlier manifests, unchanged) looked for the English word "cancel" in the error text;
  the tool reports the Polish sentence of the application, so a correct cancellation was graded FAIL. The historical FAIL of generation task017t-pub1 stays on record.
.DESCRIPTION
  A cancellation counts as PASS only when ALL of these hold: the export did not report success (ok = false); the error is EXACTLY one of the supported cancellation
  messages (the Polish sentence of the application, or the English text of the save protocol) - the word "Anulowano" alone is not enough; nothing was published;
  nothing is left in the output folder (no temporary file); the original recording has the same SHA-256; and no helper process of ours is left running.
  -SelfTest first grades synthetic outcomes (positive and negative controls) WITHOUT running anything; the real run then repeats the control -Runs times.
  New evaluation id: task017u-c9-eval1. Output files are never overwritten.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$ArgsFile, [Parameter(Mandatory)][string]$OutDir, [int]$Runs = 3, [switch]$SelfTestOnly)
$ErrorActionPreference = 'Stop'
# supported messages: describe.rs (Polish) and savesafe.rs Display (English); '.{1,3}' stands for one accented letter in whatever encoding the console used
$script:MfPl = '^Anulowano\. Niedoko.{1,3}czony plik tymczasowy usuni.{1,3}to; orygina.{1,3} nie zosta.{1,3} zmieniony\.$'
$script:MfEn = '^cancelled; the unfinished file was removed'
function Test-MfCancelOutcome([bool]$Ok, [string]$Error, [int]$Published, [int]$Leftovers, [bool]$OriginalSame, [int]$HelpersLeft) {
    $why = [System.Collections.Generic.List[string]]::new()
    if ($Ok) { $why.Add('reported success') }
    if (-not ($Error -match $script:MfPl -or $Error -match $script:MfEn)) { $why.Add("error text is not a supported cancellation message: '$Error'") }
    if ($Published -ne 0) { $why.Add("$Published file(s) published") }
    if ($Leftovers -ne 0) { $why.Add("$Leftovers leftover(s) in the output folder") }
    if (-not $OriginalSame) { $why.Add('original changed') }
    if ($HelpersLeft -ne 0) { $why.Add("$HelpersLeft helper process(es) left running") }
    [pscustomobject]@{ pass = ($why.Count -eq 0); why = ($why -join '; ') }
}
$out = [System.Collections.Generic.List[object]]::new()
function Add-MfEval([string]$Id, [bool]$Expected, $Got) { $out.Add([pscustomobject]@{ id = $Id; expected_pass = $Expected; got_pass = $Got.pass; ok = ($Expected -eq $Got.pass); why = $Got.why }) }
$pl = "Anulowano. Niedokończony plik tymczasowy usunięto; oryginał nie został zmieniony."
Add-MfEval 'positive: Polish application message' $true (Test-MfCancelOutcome $false $pl 0 0 $true 0)
Add-MfEval 'positive: English save-protocol message' $true (Test-MfCancelOutcome $false 'cancelled; the unfinished file was removed' 0 0 $true 0)
Add-MfEval 'positive: Polish message through a lossy console (accents replaced)' $true (Test-MfCancelOutcome $false 'Anulowano. Niedokonczony plik tymczasowy usunieto; oryginal nie zostal zmieniony.' 0 0 $true 0)
Add-MfEval 'negative: false success' $false (Test-MfCancelOutcome $true $pl 0 0 $true 0)
Add-MfEval 'negative: the word Anulowano alone' $false (Test-MfCancelOutcome $false 'Anulowano.' 0 0 $true 0)
Add-MfEval 'negative: another error text' $false (Test-MfCancelOutcome $false 'Błąd pliku: odmowa dostępu' 0 0 $true 0)
Add-MfEval 'negative: right text but a file was published' $false (Test-MfCancelOutcome $false $pl 1 0 $true 0)
Add-MfEval 'negative: right text but a temporary file is left' $false (Test-MfCancelOutcome $false $pl 0 1 $true 0)
Add-MfEval 'negative: right text but the original changed' $false (Test-MfCancelOutcome $false $pl 0 0 $false 0)
Add-MfEval 'negative: right text but a helper process is left' $false (Test-MfCancelOutcome $false $pl 0 0 $true 1)
$selfBad = @($out | Where-Object { -not $_.ok }).Count
Write-Host "evaluator self-test: $($out.Count - $selfBad) of $($out.Count) controls behave as expected"
if ($SelfTestOnly -or $selfBad -gt 0) { $out | ConvertTo-Json -Depth 4 | Write-Host; if ($selfBad -gt 0) { exit 1 } else { exit 0 } }
# ---- real runs
if (Test-Path -LiteralPath $OutDir) { throw "output folder exists, never overwritten: $OutDir" }
New-Item -ItemType Directory -Path $OutDir | Out-Null
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-edittool.exe'
$lines = @(Get-Content -LiteralPath $ArgsFile | Where-Object { $_ -ne '' })
$input = $lines[[array]::IndexOf($lines, '--input') + 1]
$srcHash = (Get-FileHash -LiteralPath $input -Algorithm SHA256).Hash
$evalRuns = [System.Collections.Generic.List[object]]::new()
for ($i = 1; $i -le $Runs; $i++) {
    $cdir = Join-Path $OutDir "cancel-out-$i"; New-Item -ItemType Directory -Path $cdir | Out-Null
    $l2 = [System.Collections.Generic.List[string]]::new()
    for ($k = 0; $k -lt $lines.Count; $k++) { $l2.Add($lines[$k]); if ($lines[$k] -eq '--out-dir') { $l2.Add($cdir); $k++ } }
    if ($l2 -notcontains '--cancel-at-validation') { $l2.Add('--cancel-at-validation') }
    $af = Join-Path $OutDir "args-$i.txt"; Set-Content -LiteralPath $af -Value $l2 -Encoding utf8
    $before = @(Get-Process -Name 'mf-mediahelper', 'ffmpeg' -ErrorAction SilentlyContinue).Count
    $raw = (& $exe --args-file $af 2>$null | Out-String)
    Start-Sleep -Milliseconds 700
    $after = @(Get-Process -Name 'mf-mediahelper', 'ffmpeg' -ErrorAction SilentlyContinue).Count
    $c = $raw | ConvertFrom-Json
    $left = @(Get-ChildItem -LiteralPath $cdir -Force).Count
    $same = (Get-FileHash -LiteralPath $input -Algorithm SHA256).Hash -eq $srcHash
    $g = Test-MfCancelOutcome ([bool]$c.ok) ([string]$c.error) @($c.files).Count $left $same ([math]::Max(0, $after - $before))
    $evalRuns.Add([pscustomobject]@{ run = $i; pass = $g.pass; why = $g.why; error = $c.error; files = @($c.files).Count; leftovers = $left; original_same = $same; helpers_before = $before; helpers_after = $after })
}
$pass = @($evalRuns | Where-Object { $_.pass }).Count
$doc = [pscustomobject]@{ evaluation = 'task017u-c9-eval1'; bin = $BinDir; edittool_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; self_test = $out; runs = $evalRuns; summary = "$pass of $Runs runs PASS" }
$doc | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $OutDir 'c9-eval1.json') -Encoding utf8
Write-Host $doc.summary
if ($pass -ne $Runs) { exit 1 }
