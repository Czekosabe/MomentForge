#requires -Version 7.0
<#
.SYNOPSIS
  Task 020, D2 (L-130a / L-141): which primitive makes the windowed memory-diagnostic script slow or hung. Starts the real window (VISIBLE, never hidden) on a SYNTHETIC clip in an
  isolated data folder and TIMES, with a hard bound per call, the primitives the script uses: UI Automation tree listing (size and time) in the library and with the editor open,
  one element search, the GPU performance counter read, the CIM process query. Cleans up only its own process. Never overwrites its result file.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Clip, [Parameter(Mandatory)][string]$Out, [int]$CounterBoundS = 40)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$bin = (Resolve-Path -LiteralPath $BinDir).Path; $exe = Join-Path $bin 'mf-library.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$run = Join-Path ([IO.Path]::GetFullPath($env:TEMP)) ('mf-t020-uia-' + [guid]::NewGuid().ToString('N').Substring(0, 8)); $clips = Join-Path $run 'clips'
New-Item -ItemType Directory -Path $clips | Out-Null; Copy-Item -LiteralPath $Clip -Destination (Join-Path $clips 'cyc_clip.mp4')
$rows = [System.Collections.Generic.List[object]]::new()
function Measure-MfStep([string]$Name, [scriptblock]$Body) {
    $sw = [Diagnostics.Stopwatch]::StartNew(); $v = $null; $err = $null
    try { $v = & $Body } catch { $err = $_.Exception.Message }
    $rows.Add([pscustomobject]@{ step = $Name; ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 0); value = $v; error = $err }); Write-Host ("{0,-44} {1,8} ms  {2} {3}" -f $Name, [math]::Round($sw.Elapsed.TotalMilliseconds, 0), $v, $err)
}
$p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$(Join-Path $run 'data')`"", '--add-folder', "`"$clips`"", '--ffmpeg-dir', "`"$ffBin`"", '--no-audio') -PassThru -WindowStyle Normal
try {
    Start-Sleep -Seconds 6
    $win = $null
    Measure-MfStep 'root element (library)' { $script:win = Get-MfUiRoot $p.Id; [bool]$script:win }
    Measure-MfStep 'tree listing: element count (library)' { (Get-MfUiAll $script:win).Count }
    Measure-MfStep 'tree listing + read Name of every element (library)' { $n = 0; foreach ($e in (Get-MfUiAll $script:win)) { try { $null = $e.Current.Name; $n++ } catch { } }; $n }
    Measure-MfStep 'find "Edytuj zakresy*" (library)' { [bool](Find-MfUi $script:win 'Edytuj zakresy*' 'Button') }
    $g = (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Select-Object -First 1)).Current.BoundingRectangle
    Measure-MfStep 'select the first clip card (click)' { if ($g) { [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)) }; Start-Sleep -Milliseconds 700; [bool]$g }
    Measure-MfStep 'invoke "Edytuj zakresy" (open the editor)' { [bool](Invoke-MfUi (Find-MfUi $script:win 'Edytuj zakresy*' 'Button')) }
    Start-Sleep -Seconds 4
    Measure-MfStep 'tree listing: element count (editor open)' { (Get-MfUiAll $script:win).Count }
    Measure-MfStep 'tree listing + read Name of every element (editor open)' { $n = 0; foreach ($e in (Get-MfUiAll $script:win)) { try { $null = $e.Current.Name; $n++ } catch { } }; $n }
    Measure-MfStep 'find "Zakresy: *" Text (editor open)' { [bool](Find-MfUi $script:win 'Zakresy: *' 'Text') }
    Measure-MfStep 'find a name that does not exist (full scan)' { [bool](Find-MfUi $script:win 'zzz-no-such-control' 'Button') }
    Measure-MfStep 'CIM Win32_Process query of the window process' { (Get-CimInstance Win32_Process -Filter "ProcessId=$($p.Id)" -ErrorAction SilentlyContinue).ReadTransferCount }
    # the GPU counter in a job with a hard bound: a hung read is reported, not waited for
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $job = Start-Job -ScriptBlock { param($pid1) (Get-Counter "\GPU Process Memory(pid_$pid1*)\Dedicated Usage" -ErrorAction Stop).CounterSamples.Count } -ArgumentList $p.Id
    $done = Wait-Job $job -Timeout $CounterBoundS
    $rows.Add([pscustomobject]@{ step = 'GPU counter read (Get-Counter, bounded)'; ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 0); value = $(if ($done) { 'completed' } else { "NOT FINISHED within $CounterBoundS s (stopped)" }); error = $null })
    Write-Host ("{0,-44} {1,8} ms  {2}" -f 'GPU counter read (Get-Counter, bounded)', [math]::Round($sw.Elapsed.TotalMilliseconds, 0), $(if ($done) { 'completed' } else { 'NOT FINISHED (stopped)' }))
    Stop-Job $job -ErrorAction SilentlyContinue; Remove-Job $job -Force -ErrorAction SilentlyContinue
    Measure-MfStep 'close the editor' { [bool](Invoke-MfUi (Find-MfUi $script:win 'Zamknij edytor' 'Button')) }
} finally {
    if (-not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } }
    $full = [IO.Path]::GetFullPath($run)
    if ($full.StartsWith([IO.Path]::GetFullPath($env:TEMP)) -and (Split-Path -Leaf $full) -like 'mf-t020-uia-*') { Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue }
}
[pscustomobject]@{ task = 'task020'; id = 'MEM-UI-R/D2'; steps = @($rows) } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Out -Encoding utf8
