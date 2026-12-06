#requires -Version 7.0
<#
.SYNOPSIS
  LIB-WATCH-01, real window part (Task 017-U): the library window of the frozen build is started on an isolated, SYNTHETIC library with an empty folder; a clip is
  copied into the folder and the number of clips the window itself shows ("N klipów w widoku", read through the window's accessibility tree) must rise without any
  manual rescan; the checkbox "Obserwuj foldery" is switched off and on again with a real invoke; a clip written in steps must not appear while the writer holds it.
  Also samples the idle cost of the window (CPU time, working set, handles) with the watcher on and with --no-watch. Own window only.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Sample, [Parameter(Mandatory)][string]$Out, [int]$IdleSeconds = 20)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$work = Join-Path $root ('perf-results/task017u/watchwin-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfWw([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host "$Status $Id - $Detail" }
function Get-MfUiTexts($Win) { @(foreach ($e in (Get-MfUiAll $Win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
function Get-MfClipCount($Win) {
    foreach ($t in (Get-MfUiTexts $Win)) { if ($t -match '^(\d+) klip.w w widoku') { return [int]$Matches[1] } }
    -1
}
function Wait-MfCount($Win, [int]$Want, [double]$Seconds) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) { if ((Get-MfClipCount $Win) -eq $Want) { return $sw.Elapsed.TotalMilliseconds }; Start-Sleep -Milliseconds 120 }
    -1
}
function Get-MfIdle([System.Diagnostics.Process]$Proc, [int]$Seconds) {
    $Proc.Refresh(); $c0 = $Proc.TotalProcessorTime.TotalSeconds; $h0 = $Proc.HandleCount
    Start-Sleep -Seconds $Seconds
    $Proc.Refresh()
    [pscustomobject]@{ seconds = $Seconds; cpu_s = [math]::Round($Proc.TotalProcessorTime.TotalSeconds - $c0, 3); working_set_mib = [math]::Round($Proc.WorkingSet64 / 1MB, 1); private_mib = [math]::Round($Proc.PrivateMemorySize64 / 1MB, 1)
        handles_before = $h0; handles_after = $Proc.HandleCount; threads = $Proc.Threads.Count }
}
$idle = @{}
foreach ($mode in 'watch', 'nowatch') {
    $dir = Join-Path $work $mode; $rec = Join-Path $dir 'rec'; New-Item -ItemType Directory -Path $rec | Out-Null
    $argsList = @('--data-dir', (Join-Path $dir 'data'), '--add-folder', $rec, '--no-audio')
    if ($mode -eq 'nowatch') { $argsList += '--no-watch' }
    $proc = Start-Process -FilePath $exe -ArgumentList $argsList -PassThru
    try {
        Start-Sleep -Seconds 6
        $win = Get-MfUiRoot $proc.Id
        if (-not $win) { Add-MfWw "$mode-window" 'BLOCKED' 'the window did not appear'; continue }
        $c = Get-MfClipCount $win
        $idle[$mode] = Get-MfIdle $proc $IdleSeconds   # empty library, window idle
        if ($mode -eq 'nowatch') { Add-MfWw "$mode-idle" 'PASS' "sampled ($c clips)"; continue }
        # W1 a complete file appears without a rescan
        Copy-Item -LiteralPath $Sample -Destination (Join-Path $rec 'live_clip.mp4')
        $ms = Wait-MfCount $win 1 45
        Add-MfWw 'W1-new-clip-in-the-window' $(if ($ms -ge 0) { 'PASS' } else { 'FAIL' }) "window showed 1 clip $([math]::Round($ms)) ms after the copy finished (start count $c)"
        # W2 watcher off: nothing appears; on: the reconciling scan brings it
        $chk = Find-MfUi $win 'Obserwuj foldery*' 'CheckBox'
        if (-not $chk) { Add-MfWw 'W2-toggle' 'BLOCKED' 'checkbox not found in the accessibility tree'; continue }
        Invoke-MfUi $chk | Out-Null; Start-Sleep -Milliseconds 800
        $state = $null; $pat = $null; if ($chk.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $state = $pat.Current.ToggleState }
        Copy-Item -LiteralPath $Sample -Destination (Join-Path $rec 'off_clip.mp4')
        Start-Sleep -Seconds 9
        $stay = (Get-MfClipCount $win) -eq 1
        Add-MfWw 'W2a-watcher-off-nothing-appears' $(if ($stay) { 'PASS' } else { 'FAIL' }) "toggle state after the click: $state; clips shown after 9 s: $(Get-MfClipCount $win) (expected 1)"
        $chk = Find-MfUi $win 'Obserwuj foldery*' 'CheckBox'; Invoke-MfUi $chk | Out-Null
        $ms = Wait-MfCount $win 2 60
        Add-MfWw 'W2b-watcher-on-found-by-reconcile' $(if ($ms -ge 0) { 'PASS' } else { 'FAIL' }) "2 clips shown $([math]::Round($ms)) ms after switching on"
        # W3 written in steps: not shown while the writer holds the file
        $bytes = [IO.File]::ReadAllBytes($Sample); $n = 8; $step = [int][math]::Ceiling($bytes.Length / $n)
        $fs = [IO.File]::Open((Join-Path $rec 'staged.mp4'), 'Create', 'Write', 'Read'); $early = $false
        try { for ($i = 0; $i -lt $n; $i++) { $len = [math]::Min($step, $bytes.Length - $i * $step); $fs.Write($bytes, $i * $step, $len); $fs.Flush(); Start-Sleep -Milliseconds 1200; if ((Get-MfClipCount $win) -gt 2) { $early = $true } } } finally { $fs.Dispose() }
        $ms = Wait-MfCount $win 3 45
        Add-MfWw 'W3-staged-write' $(if ((-not $early) -and $ms -ge 0) { 'PASS' } else { 'FAIL' }) "shown while the writer held it: $early; shown $([math]::Round($ms)) ms after the writer closed it"
        $proc.Refresh(); Add-MfWw 'W4-window-responding' $(if ($proc.Responding) { 'PASS' } else { 'FAIL' }) "Responding=$($proc.Responding)"
    } finally { if (-not $proc.HasExited) { $null = $proc.CloseMainWindow(); if (-not $proc.WaitForExit(8000)) { $proc.Kill($true) } } }
}
$doc = [pscustomobject]@{ task = 'task017u'; id = 'LIB-WATCH-01-window'; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; idle_samples = $idle; results = $results }
$doc | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
if (@($results | Where-Object { $_.status -eq 'FAIL' }).Count) { exit 1 }
