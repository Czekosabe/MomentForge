# Sampler functions (Task 038): system counters for the RUN phase of a timing step. Used ONLY by scripts/mf-sampler.ps1, which runs as its own supervised child process
# (L-281), and by the gate tests (Format-MfSampleRow). Every counter is optional (a missing one yields NaN): sampling is informational and never breaks a gate.
# Task 057H (L-377): the test process is identified by the marker it writes itself (process id + time, scripts/timing-gate.ps1 names the file), never by its name, and a
# reading that was not taken is NaN / an explicit state, never 0. Only OUR test process is opened; no other process is listed, named or written down.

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

function Get-MfUnixMs { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }

function Get-MfSample {
    # Probe = the identified test process (New-MfProcProbe); without one TestCpuS is NaN: a process found by its name alone may be another one
    param($Sampler, $Probe = $null)
    $v = { param($c) if ($c) { try { [double]$c.NextValue() } catch { [double]::NaN } } else { [double]::NaN } }
    $bg = 0.0; foreach ($c in $Sampler.Bg) { $x = & $v $c; if (-not [double]::IsNaN($x)) { $bg += $x } }
    $s = [pscustomobject]@{
        Unix = (Get-MfUnixMs); Cpu = (& $v $Sampler.Cpu); DiskBusy = (& $v $Sampler.DiskBusy); DiskQ = (& $v $Sampler.DiskQ)
        DiskBytes = (& $v $Sampler.DiskBytes); Pages = (& $v $Sampler.Pages); AvailMb = (& $v $Sampler.AvailMb); TestCpuS = [double]::NaN; BgCpu = $bg; Proc = $null
    }
    if ($Probe) { $s.Proc = Read-MfProcProbe $Probe; $s.Proc.MachineBegin = $s.Unix; $s.TestCpuS = $s.Proc.CpuS }
    $s
}

# --- the identified test process (057H) ---------------------------------------------------------------------------------------------------------------------------------
# Sources read (Microsoft Learn, 2026-12-24): GetProcessIoCounters + IO_COUNTERS (all I/O of the process: operations and bytes; it names no file and no device),
# GetProcessMemoryInfo + PROCESS_MEMORY_COUNTERS (PageFaultCount is a DWORD; it does not say which faults needed the disk), GetProcessTimes, "Process Handles and Identifiers"
# (an id is unique only while its process lives; a handle stays valid after that).
$script:MfProcFields = 'Begin', 'End', 'MachineBegin', 'Pid', 'Start', 'State', 'CpuS', 'ReadBytes', 'WriteBytes', 'OtherBytes', 'ReadOps', 'WriteOps', 'OtherOps', 'PageFaults'
$script:MfProcHeader = "begin_ms`tend_ms`tmachine_begin_ms`tpid`tstart_ms`tstate`tcpu_s`tread_bytes`twrite_bytes`tother_bytes`tread_ops`twrite_ops`tother_ops`tpage_faults"

function New-MfCounterLibrary {
    # compiles the two read-only counter calls into DllFile BEFORE the measured phase (compiling inside the sampler would cost about 0.3 s CPU during it); '' = not available
    param([Parameter(Mandatory)][string]$DllFile)
    try {
        Add-Type -OutputAssembly $DllFile -OutputType Library -ErrorAction Stop -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class MfProcCounters {
  [StructLayout(LayoutKind.Sequential)] struct IO_COUNTERS { public ulong ReadOps, WriteOps, OtherOps, ReadBytes, WriteBytes, OtherBytes; }
  [StructLayout(LayoutKind.Sequential)] struct PROCESS_MEMORY_COUNTERS { public uint cb; public uint PageFaultCount; public UIntPtr a, b, c, d, e, f, g, h; }
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool GetProcessIoCounters(SafeHandle process, out IO_COUNTERS io);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool K32GetProcessMemoryInfo(SafeHandle process, out PROCESS_MEMORY_COUNTERS m, uint cb);
  // read bytes, write bytes, other bytes, read ops, write ops, other ops, page faults; NaN = this counter could not be read
  public static double[] Read(SafeHandle process) {
    double[] r = new double[7]; for (int i = 0; i < 7; i++) r[i] = double.NaN;
    IO_COUNTERS io; PROCESS_MEMORY_COUNTERS m;
    if (GetProcessIoCounters(process, out io)) { r[0] = io.ReadBytes; r[1] = io.WriteBytes; r[2] = io.OtherBytes; r[3] = io.ReadOps; r[4] = io.WriteOps; r[5] = io.OtherOps; }
    if (K32GetProcessMemoryInfo(process, out m, (uint)Marshal.SizeOf(typeof(PROCESS_MEMORY_COUNTERS)))) r[6] = m.PageFaultCount;
    return r;
  }
}
'@
        if (Test-Path -LiteralPath $DllFile) { return $DllFile }
    } catch { }
    ''
}

function Read-MfWholeLines {
    # the complete lines of a small file another process may be writing; a tail without its line end (cut by a kill) is dropped, because a cut number still looks like a number
    param([string]$File)
    if (-not $File -or -not [IO.File]::Exists($File)) { return @() }
    $fs = [IO.File]::Open($File, 'Open', 'Read', 'ReadWrite, Delete')
    try { $t = [IO.StreamReader]::new($fs).ReadToEnd() } finally { $fs.Dispose() }
    $cut = $t.LastIndexOf("`n")
    if ($cut -lt 0) { return @() }
    @($t.Substring(0, $cut).Split("`n") | ForEach-Object { $_.TrimEnd("`r") })
}

function New-MfProcProbe {
    param([string]$MarkerFile, [string]$CounterDll = '')
    $native = $false
    if ($CounterDll) { try { if (-not ('MfProcCounters' -as [type])) { Add-Type -Path $CounterDll -ErrorAction Stop }; $native = $true } catch { } }
    [pscustomobject]@{ MarkerFile = $MarkerFile; Native = $native; Proc = $null; Pid = 0; Start = [int64]0; Seen = 0; State = 'no-marker' }
}

function Update-MfProcProbe {
    # Follows the newest marker line "unix_ms<TAB>pid". The process that holds this id now is the writer only if it was created no later than the marker: the id belonged to the
    # writer at that moment and is unique while a process lives. A later creation time means a reused id (rejected). The handle is then kept, so the identity cannot change.
    param($Probe)
    if ($Probe.Proc) {
        if (-not $Probe.Proc.HasExited) { return }
        $Probe.Proc.Dispose(); $Probe.Proc = $null; $Probe.State = 'gone'
    }
    $lines = @(Read-MfWholeLines $Probe.MarkerFile)
    if ($lines.Count -le $Probe.Seen) { return }
    $Probe.Seen = $lines.Count
    if ($lines[-1] -notmatch '^(\d{10,15})\t(\d{1,10})$') { $Probe.State = 'bad-marker'; return }
    $markerMs = [int64]$Matches[1]; $id = [int]$Matches[2]
    try { $p = [Diagnostics.Process]::GetProcessById($id); $null = $p.SafeHandle } catch { $Probe.State = 'gone'; return }
    $start = [DateTimeOffset]::new($p.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds()
    if ($start -gt $markerMs) { $p.Dispose(); $Probe.State = 'id-reused'; return }
    $Probe.Proc = $p; $Probe.Pid = $id; $Probe.Start = $start; $Probe.State = 'ok'
}

function Read-MfProcProbe {
    # one reading of the cumulative counters; State 'ok' = the process was alive before and after it. Anything not read stays NaN.
    param($Probe)
    $nan = [double]::NaN; $now = Get-MfUnixMs
    $r = [pscustomobject]@{ Begin = $now; End = $now; MachineBegin = $now; Pid = 0; Start = [int64]0; State = 'error'; CpuS = $nan; ReadBytes = $nan; WriteBytes = $nan; OtherBytes = $nan; ReadOps = $nan; WriteOps = $nan; OtherOps = $nan; PageFaults = $nan }
    try {
        Update-MfProcProbe $Probe
        $r.Begin = Get-MfUnixMs; $r.State = $Probe.State
        if ($Probe.Proc) {
            $cpu = $Probe.Proc.TotalProcessorTime.TotalSeconds
            $n = $null; if ($Probe.Native) { try { $n = [MfProcCounters]::Read($Probe.Proc.SafeHandle) } catch { } }
            if ($Probe.Proc.HasExited) { $r.State = 'gone' } else {
                $r.Pid = $Probe.Pid; $r.Start = $Probe.Start; $r.CpuS = $cpu
                if ($n) { $r.ReadBytes = $n[0]; $r.WriteBytes = $n[1]; $r.OtherBytes = $n[2]; $r.ReadOps = $n[3]; $r.WriteOps = $n[4]; $r.OtherOps = $n[5]; $r.PageFaults = $n[6] }
            }
        }
    } catch { $r.State = 'error' }
    $r.End = Get-MfUnixMs
    $r
}

function Format-MfProcRow {
    param($R)
    [string]::Format([Globalization.CultureInfo]::InvariantCulture, "{0}`t{1}`t{2}`t{3}`t{4}`t{5}`t{6:F4}`t{7:F0}`t{8:F0}`t{9:F0}`t{10:F0}`t{11:F0}`t{12:F0}`t{13:F0}",
        [object[]]@($R.Begin, $R.End, $R.MachineBegin, $R.Pid, $R.Start, $R.State, $R.CpuS, $R.ReadBytes, $R.WriteBytes, $R.OtherBytes, $R.ReadOps, $R.WriteOps, $R.OtherOps, $R.PageFaults))
}

function Read-MfProcRows {
    # the readings of one run; a malformed or cut line is skipped, the others are kept
    param([string]$File)
    $ic = [Globalization.CultureInfo]::InvariantCulture
    foreach ($l in (Read-MfWholeLines $File)) {
        $c = $l.Split("`t")
        if ($c.Count -ne $script:MfProcFields.Count -or $c[0] -notmatch '^\d+$') { continue }
        try {
            $o = [ordered]@{}
            for ($i = 0; $i -lt $c.Count; $i++) { $f = $script:MfProcFields[$i]; $o[$f] = if ($f -eq 'State') { $c[$i] } else { [double]::Parse($c[$i], $ic) } }
            [pscustomobject]$o
        } catch { }
    }
}
