#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-V, part D (L-130): bounded diagnostics of the memory of the window over repeated open/close cycles, after a warm-up, with comparable start and
  end states. SYNTHETIC clip, frozen window, own processes only. A DIAGNOSTIC, not a gate: the 20 MiB threshold of UX-RES-01/02/03 is NOT changed or reused here.

  CRITERIA (written before the first run; not changed after seeing results):
    * Warm-up: the first -Warmup cycles are executed but excluded from the verdict (first-use allocations, caches, driver state).
    * For the measured cycles the script reports private bytes, working set, handles, threads, VRAM (when the counter exists), helper processes and logical
      reads after every cycle, plus the same values after the window is idle again at the end (`final`).
    * Verdict on private bytes, computed from the measured cycles only (least-squares slope s in MiB per cycle; first/last third means):
        UNBOUNDED-GROWTH-SUSPECTED : s > 2.0 MiB/cycle AND last-third mean > first-third mean + 10 MiB
        BOUNDED-OBSERVED           : s <= 2.0 MiB/cycle AND last-third mean - first-third mean <= 20 MiB
        INCONCLUSIVE               : anything else
      Handles or threads rising by more than 10 over the measured cycles are reported as `HANDLE-OR-THREAD-GROWTH` regardless of the memory verdict.
      A bounded observation over a few cycles is NOT a proof that nothing leaks; an unbounded suspicion stops publication.
    * Variants separate the components: default = editor (thumbnails, waveforms) + preview player + watcher; -SkipEditor = clip opened and closed without
      the editor (player only); -NoWatch = watcher off (`--no-watch`).
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Clip, [Parameter(Mandatory)][string]$Out,
      [int]$Warmup = 3, [int]$Cycles = 10, [switch]$SkipEditor, [switch]$NoWatch)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
function Get-MfUiTexts($Win) { @(foreach ($e in (Get-MfUiAll $Win)) { try { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Text') { $e.Current.Name } } catch { continue } }) }
$bin = (Resolve-Path -LiteralPath $BinDir).Path; $exe = Join-Path $bin 'mf-library.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$run = Join-Path $root ('perf-results/task017v/memdiag-' + (Get-Date -Format 'yyyyMMdd-HHmmss')); $clips = Join-Path $run 'clips'
New-Item -ItemType Directory -Path $clips | Out-Null; Copy-Item -LiteralPath $Clip -Destination (Join-Path $clips 'cyc_clip.mp4')
$hash0 = (Get-FileHash -LiteralPath (Join-Path $clips 'cyc_clip.mp4') -Algorithm SHA256).Hash
function Get-MfSample([System.Diagnostics.Process]$P, [string]$Tag) {
    $P.Refresh(); $io = Get-CimInstance Win32_Process -Filter "ProcessId=$($P.Id)" -ErrorAction SilentlyContinue; $vram = $null
    try { $c = Get-Counter "\GPU Process Memory(pid_$($P.Id)*)\Dedicated Usage" -ErrorAction Stop; $vram = [math]::Round((($c.CounterSamples | Measure-Object CookedValue -Sum).Sum) / 1MB, 1) } catch { }
    $kids = @(Get-Process -Name 'mf-mediahelper', 'ffmpeg' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" -or $_.Path -like "$ffBin*" } catch { $false } }).Count
    [pscustomobject]@{ tag = $Tag; private_mib = [math]::Round($P.PrivateMemorySize64 / 1MB, 1); working_set_mib = [math]::Round($P.WorkingSet64 / 1MB, 1); vram_mib = $vram; handles = $P.HandleCount; threads = $P.Threads.Count
        io_read_mib = [math]::Round($io.ReadTransferCount / 1MB, 1); cpu_s = [math]::Round($P.TotalProcessorTime.TotalSeconds, 2); helper_processes = $kids }
}
$argv = @('--data-dir', (Join-Path $run 'data'), '--add-folder', $clips, '--ffmpeg-dir', $ffBin, '--no-audio'); if ($NoWatch) { $argv += '--no-watch' }
$p = Start-Process -FilePath $exe -ArgumentList $argv -PassThru
$samples = [System.Collections.Generic.List[object]]::new()
try {
    Start-Sleep -Seconds 6; $win = Get-MfUiRoot $p.Id; $samples.Add((Get-MfSample $p 'start'))
    for ($i = 1; $i -le ($Warmup + $Cycles); $i++) {
        $g = (@(Get-MfUiAll $win | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Custom' -and $_.Current.BoundingRectangle.Width -gt 100 } catch { $false } } | Sort-Object { $_.Current.BoundingRectangle.Width * $_.Current.BoundingRectangle.Height } -Descending | Select-Object -First 1)).Current.BoundingRectangle
        [MfInput]::Click([int]($g.X + 90), [int]($g.Y + 70)); Start-Sleep -Milliseconds 700
        if (-not $SkipEditor) {
            Invoke-MfUi (Find-MfUi $win 'Edytuj zakresy*' 'Button') | Out-Null
            $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt 10 -and -not (Find-MfUi $win 'Zakresy: *' 'Text')) { Start-Sleep -Milliseconds 150 }
            Start-Sleep -Seconds 3
            Invoke-MfUi (Find-MfUi $win 'Zamknij edytor' 'Button') | Out-Null; Start-Sleep -Milliseconds 500
        } else { Start-Sleep -Seconds 3 }
        Invoke-MfUi (Find-MfUi $win 'Zamknij' 'Button') | Out-Null; Start-Sleep -Seconds 3
        $samples.Add((Get-MfSample $p $(if ($i -le $Warmup) { "warmup $i" } else { "cycle $($i - $Warmup)" })))
    }
    Start-Sleep -Seconds 5; $samples.Add((Get-MfSample $p 'final'))
    } finally { if (-not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
$hash1 = (Get-FileHash -LiteralPath (Join-Path $clips 'cyc_clip.mp4') -Algorithm SHA256).Hash
$left = @(Get-Process -Name 'mf-library', 'mf-mediahelper', 'ffmpeg' -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -like "$bin*" -or $_.Path -like "$ffBin*" } catch { $false } }).Count
$m = @($samples | Where-Object { $_.tag -like 'cycle *' })
$n = $m.Count; $xs = 1..$n; $ys = @($m | ForEach-Object { [double]$_.private_mib })
$mx = ($xs | Measure-Object -Average).Average; $my = ($ys | Measure-Object -Average).Average
$sxx = 0.0; $sxy = 0.0; for ($k = 0; $k -lt $n; $k++) { $sxx += ($xs[$k] - $mx) * ($xs[$k] - $mx); $sxy += ($xs[$k] - $mx) * ($ys[$k] - $my) }
$slope = if ($sxx -gt 0) { $sxy / $sxx } else { 0.0 }
$third = [Math]::Max(1, [int][Math]::Floor($n / 3))
$first = ($ys[0..($third - 1)] | Measure-Object -Average).Average; $last = ($ys[($n - $third)..($n - 1)] | Measure-Object -Average).Average
$verdict = if ($slope -gt 2.0 -and $last -gt $first + 10) { 'UNBOUNDED-GROWTH-SUSPECTED' } elseif ($slope -le 2.0 -and ($last - $first) -le 20) { 'BOUNDED-OBSERVED' } else { 'INCONCLUSIVE' }
$hg = ($m[-1].handles - $m[0].handles); $tg = ($m[-1].threads - $m[0].threads)
$flag = if ($hg -gt 10 -or $tg -gt 10) { 'HANDLE-OR-THREAD-GROWTH' } else { 'handles-and-threads-stable' }
$parts = @('editor+player'); if ($SkipEditor) { $parts += 'player-only' }; if ($NoWatch) { $parts += 'watcher-off' }
$variant = $parts -join ','
[pscustomobject]@{ task = 'task017v'; id = 'MEM-DIAG'; variant = $variant; warmup = $Warmup; cycles = $Cycles; original_unchanged = ($hash0 -eq $hash1); own_processes_left = $left
    slope_mib_per_cycle = [math]::Round($slope, 2); first_third_mean_mib = [math]::Round($first, 1); last_third_mean_mib = [math]::Round($last, 1); verdict = $verdict; handle_thread_flag = $flag
    handle_delta = $hg; thread_delta = $tg; samples = $samples } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Out -Encoding utf8
$samples | Select-Object tag, private_mib, working_set_mib, handles, threads, io_read_mib, helper_processes | Format-Table | Out-String | Write-Host
Write-Host ("variant={0} slope={1} MiB/cycle first-third={2} last-third={3} verdict={4} {5}" -f $variant, [math]::Round($slope, 2), [math]::Round($first, 1), [math]::Round($last, 1), $verdict, $flag)
