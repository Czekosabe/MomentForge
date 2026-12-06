#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-U, part D (partial): N open/close cycles of the editor (with the preview) on a SYNTHETIC clip in the frozen window; private bytes, working set, handles, threads,
  logical reads, VRAM (when the counter exists) and helper processes after every cycle. A diagnostic; the verdict about growth is stated in the report, not a gate.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Clip, [Parameter(Mandatory)][string]$Out, [int]$Cycles = 10)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
function Get-MfUiTexts($Win) { @(foreach ($e in (Get-MfUiAll $Win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
$bin = (Resolve-Path -LiteralPath $BinDir).Path; $exe = Join-Path $bin 'mf-library.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$run = Join-Path $root ('perf-results/task017u/cycles-' + (Get-Date -Format 'yyyyMMdd-HHmmss')); $clips = Join-Path $run 'clips'
New-Item -ItemType Directory -Path $clips | Out-Null; Copy-Item -LiteralPath $Clip -Destination (Join-Path $clips 'cyc_clip.mp4')
$hash0 = (Get-FileHash -LiteralPath (Join-Path $clips 'cyc_clip.mp4') -Algorithm SHA256).Hash
function Get-MfSample([System.Diagnostics.Process]$P, [string]$Tag) {
    $P.Refresh(); $io = Get-CimInstance Win32_Process -Filter "ProcessId=$($P.Id)" -ErrorAction SilentlyContinue; $vram = $null
    try { $c = Get-Counter "\GPU Process Memory(pid_$($P.Id)*)\Dedicated Usage" -ErrorAction Stop; $vram = [math]::Round((($c.CounterSamples | Measure-Object CookedValue -Sum).Sum) / 1MB, 1) } catch { }
    $kids = @(Get-Process -Name 'mf-mediahelper', 'ffmpeg' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" -or $_.Path -like "$ffBin*" } catch { $false } }).Count
    [pscustomobject]@{ tag = $Tag; private_mib = [math]::Round($P.PrivateMemorySize64 / 1MB, 1); working_set_mib = [math]::Round($P.WorkingSet64 / 1MB, 1); vram_mib = $vram; handles = $P.HandleCount; threads = $P.Threads.Count
        io_read_mib = [math]::Round($io.ReadTransferCount / 1MB, 1); cpu_s = [math]::Round($P.TotalProcessorTime.TotalSeconds, 2); helper_processes = $kids }
}
$p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', (Join-Path $run 'data'), '--add-folder', $clips, '--ffmpeg-dir', $ffBin, '--no-audio') -PassThru
$samples = [System.Collections.Generic.List[object]]::new()
try {
    Start-Sleep -Seconds 6; $win = Get-MfUiRoot $p.Id; $samples.Add((Get-MfSample $p 'start'))
    for ($i = 1; $i -le $Cycles; $i++) {
        $g = (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)).Current.BoundingRectangle
        [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 700
        Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
        $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt 10 -and -not (Find-MfUi $win 'Zakresy: *' 'Text')) { Start-Sleep -Milliseconds 150 }
        Start-Sleep -Seconds 3
        Invoke-MfUi (Find-MfUi $win 'Zamknij edytor' 'Button') | Out-Null; Start-Sleep -Milliseconds 500
        Invoke-MfUi (Find-MfUi $win 'Zamknij' 'Button') | Out-Null; Start-Sleep -Seconds 3
        $samples.Add((Get-MfSample $p "cycle $i"))
    }
} finally { if (-not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
$hash1 = (Get-FileHash -LiteralPath (Join-Path $clips 'cyc_clip.mp4') -Algorithm SHA256).Hash
$left = @(Get-Process -Name 'mf-library', 'mf-mediahelper', 'ffmpeg' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" -or $_.Path -like "$ffBin*" } catch { $false } }).Count
[pscustomobject]@{ task = 'task017u'; id = 'RES-CYCLES'; cycles = $Cycles; original_unchanged = ($hash0 -eq $hash1); own_processes_left = $left; samples = $samples } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
$samples | Select-Object tag, private_mib, working_set_mib, handles, threads, io_read_mib, helper_processes | Format-Table | Out-String | Write-Host
