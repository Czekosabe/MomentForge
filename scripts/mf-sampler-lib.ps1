# Sampler functions (Task 038): system counters for the RUN phase of a timing step. Used ONLY by scripts/mf-sampler.ps1, which runs as its own supervised child process
# (L-281), and by the gate tests (Format-MfSampleRow). Every counter is optional (a missing one yields NaN): sampling is informational and never breaks a gate.

function New-MfSampler {
    # Task 038: system counters for the RUN phase only. Every counter is optional (a missing one yields NaN): the sampler is informational and never breaks the gate.
    $mk = { param($cat, $ctr, $inst) try { $c = if ($inst) { New-Object System.Diagnostics.PerformanceCounter($cat, $ctr, $inst) } else { New-Object System.Diagnostics.PerformanceCounter($cat, $ctr) }; [void]$c.NextValue(); $c } catch { $null } }
    $s = [pscustomobject]@{
        Cpu = (& $mk 'Processor' '% Processor Time' '_Total'); DiskBusy = (& $mk 'PhysicalDisk' '% Disk Time' '_Total'); DiskQ = (& $mk 'PhysicalDisk' 'Current Disk Queue Length' '_Total')
        DiskBytes = (& $mk 'PhysicalDisk' 'Disk Bytes/sec' '_Total'); Pages = (& $mk 'Memory' 'Pages/sec' $null); AvailMb = (& $mk 'Memory' 'Available MBytes' $null)
        Bg = @($(foreach ($n in 'MsMpEng', 'SearchIndexer', 'TiWorker', 'TrustedInstaller', 'vctip') { if (@(Get-Process -Name $n -ErrorAction SilentlyContinue).Count -gt 0) { & $mk 'Process' '% Processor Time' $n } }) | Where-Object { $_ })
    }
    $s
}

function Format-MfSampleRow {
    # one CSV row, invariant culture, no thousands separators (a "135,410" would shift the columns)
    param($X)
    $ic = [Globalization.CultureInfo]::InvariantCulture
    $f = { param($v, $fmt) ([double]$v).ToString($fmt, $ic) }
    (@("$($X.Unix)", (& $f $X.Cpu 'F1'), (& $f $X.DiskBusy 'F1'), (& $f $X.DiskQ 'F1'), (& $f $X.DiskBytes 'F0'), (& $f $X.Pages 'F0'), (& $f $X.AvailMb 'F0'), (& $f $X.TestCpuS 'F2'), (& $f $X.BgCpu 'F1')) -join ',')
}

function Get-MfSample {
    param($Sampler)
    $v = { param($c) if ($c) { try { [double]$c.NextValue() } catch { [double]::NaN } } else { [double]::NaN } }
    $tp = @(Get-Process -Name 'views_scale-*', 'org_scale-*' -ErrorAction SilentlyContinue) | Select-Object -First 1
    $cpuS = 0.0; if ($tp) { try { $cpuS = $tp.TotalProcessorTime.TotalSeconds } catch { } }
    $bg = 0.0; foreach ($c in $Sampler.Bg) { $x = & $v $c; if (-not [double]::IsNaN($x)) { $bg += $x } }
    [pscustomobject]@{
        Unix = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds(); Cpu = (& $v $Sampler.Cpu); DiskBusy = (& $v $Sampler.DiskBusy); DiskQ = (& $v $Sampler.DiskQ)
        DiskBytes = (& $v $Sampler.DiskBytes); Pages = (& $v $Sampler.Pages); AvailMb = (& $v $Sampler.AvailMb); TestCpuS = $cpuS; BgCpu = $bg
    }
}
