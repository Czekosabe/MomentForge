#requires -Version 7.0
<#
.SYNOPSIS
  Supervision library (Task 038, L-278 / L-281): run ONE command with a hard wall-clock deadline inside a Windows Job object, with bounded waits and incremental output.
  Dot-source it; it defines Start-MfSupervised, Wait-MfSupervised, Stop-MfSupervised, Start-MfSampler, Stop-MfSampler (and the helper type MfSupJob).
  The CLI form is scripts/supervised-run.ps1.

.DESCRIPTION
  Requirements it implements (coordinator orders, Task 037 L-278, Task 038 sections 5 and L-281):
    * every wait is time-bounded: the deadline for the command, then 5 s for the exit after the kill. The supervising thread runs NO caller code while it waits
      (the former OnTick hook is gone, L-281): sampling lives in a separate, separately supervised child process (Start-MfSampler), so a sampler that hangs can
      neither delay the deadline of the command nor survive the end of the run;
    * independent supervision: the command lives in a Job object (JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE); on the deadline the WHOLE job is terminated, so
      orphans and late descendants of OUR command die with it and nothing else is touched (only processes assigned to the job; nothing is ever ended by name);
    * the command can NOT run outside supervision (L-281): it is created SUSPENDED (CREATE_SUSPENDED: the primary thread "does not run until ResumeThread is
      called" - Microsoft Learn, Process Creation Flags), assigned to the job, and only then resumed. If the assignment fails, the never-run process is
      terminated and the result is NO-JOB / 126: the work is not started at all. Nested jobs (an outer job around this process) are supported by Windows 8+
      (Microsoft Learn, AssignProcessToJobObject);
    * incremental evidence: stdout/stderr go straight to files chosen by the caller (inheritable handles opened by this library, written by the OS while the
      command runs, so they survive any kill);
    * timeout, FAIL and PASS are different classes: the result carries Class = EXITED | EXITED-ORPHANS-KILLED(n) | EXITED-ORPHANS-SURVIVED | TIMEOUT-KILLED |
      TIMEOUT-KILLED-SURVIVORS | NO-JOB and a Code: the command's own exit code when it ended in time, 124 for a deadline, 125 when processes survived, 126 no job.
      A timeout is NEVER a valid result of the command (callers must treat 124/125/126 as FAIL/BLOCKED, never as PASS or as a cancel);
    * survivors are named (process name + id) before they are ended, so a leftover is evidence and not a mystery.
  Limits (honest): a descendant that escapes the job through CREATE_BREAKAWAY_FROM_JOB is not covered (no such use here; the job does not set BREAKAWAY_OK);
  the job covers processes of the command only, never other applications of the user. Handles marked inheritable in THIS process are inherited by the command
  (bInheritHandles is TRUE so the redirected output works); the command is always ended before the caller returns. Existing output files are renamed to
  <name>.prev-<ticks>, never deleted or overwritten. PROC_THREAD_ATTRIBUTE_JOB_LIST (creation directly inside a job) was NOT used: its documentation page could not be
  read in Task 038 (HTTP 404), so only the documented CREATE_SUSPENDED sequence is relied upon.
#>
if (-not ('MfSupJob' -as [type])) {
    Add-Type -Language CSharp -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class MfSupJob {
  [StructLayout(LayoutKind.Sequential)] public struct BASIC_LIMIT { public long PerProcessUserTimeLimit; public long PerJobUserTimeLimit; public uint LimitFlags; public UIntPtr MinimumWorkingSetSize; public UIntPtr MaximumWorkingSetSize; public uint ActiveProcessLimit; public UIntPtr Affinity; public uint PriorityClass; public uint SchedulingClass; }
  [StructLayout(LayoutKind.Sequential)] public struct IO_COUNTERS { public ulong a, b, c, d, e, f; }
  [StructLayout(LayoutKind.Sequential)] public struct EXT_LIMIT { public BASIC_LIMIT Basic; public IO_COUNTERS Io; public UIntPtr ProcessMemoryLimit; public UIntPtr JobMemoryLimit; public UIntPtr PeakProcessMemoryUsed; public UIntPtr PeakJobMemoryUsed; }
  [StructLayout(LayoutKind.Sequential)] public struct ACCOUNTING { public long TotalUserTime; public long TotalKernelTime; public long ThisPeriodTotalUserTime; public long ThisPeriodTotalKernelTime; public uint TotalPageFaultCount; public uint TotalProcesses; public uint ActiveProcesses; public uint TotalTerminatedProcesses; }
  [StructLayout(LayoutKind.Sequential)] public struct SECURITY_ATTRIBUTES { public int nLength; public IntPtr lpSecurityDescriptor; public int bInheritHandle; }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] public struct STARTUPINFO { public int cb; public string lpReserved; public string lpDesktop; public string lpTitle; public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags; public short wShowWindow, cbReserved2; public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError; }
  [StructLayout(LayoutKind.Sequential)] public struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int dwProcessId, dwThreadId; }
  [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr CreateJobObjectW(IntPtr attr, string name);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool SetInformationJobObject(IntPtr job, int cls, ref EXT_LIMIT info, int len);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
  [DllImport("kernel32.dll", SetLastError = true)] public static extern bool TerminateJobObject(IntPtr job, uint code);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool QueryInformationJobObject(IntPtr job, int cls, out ACCOUNTING info, int len, IntPtr ret);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool QueryInformationJobObject(IntPtr job, int cls, IntPtr buf, int len, IntPtr ret);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern IntPtr CreateFileW(string name, uint access, uint share, ref SECURITY_ATTRIBUTES sa, uint disp, uint flags, IntPtr template);
  [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags, IntPtr env, string cwd, ref STARTUPINFO si, out PROCESS_INFORMATION pi);
  [DllImport("kernel32.dll", SetLastError = true)] static extern uint ResumeThread(IntPtr thread);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool TerminateProcess(IntPtr process, uint code);
  [DllImport("kernel32.dll", SetLastError = true)] static extern uint WaitForSingleObject(IntPtr h, uint ms);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool GetExitCodeProcess(IntPtr process, out uint code);

  public static IntPtr Create() {
    IntPtr h = CreateJobObjectW(IntPtr.Zero, null);
    if (h == IntPtr.Zero) throw new Exception("CreateJobObject failed " + Marshal.GetLastWin32Error());
    EXT_LIMIT e = new EXT_LIMIT(); e.Basic.LimitFlags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if (!SetInformationJobObject(h, 9, ref e, Marshal.SizeOf(typeof(EXT_LIMIT)))) throw new Exception("SetInformationJobObject failed " + Marshal.GetLastWin32Error());
    return h;
  }
  public static uint Active(IntPtr job) { ACCOUNTING a; if (!QueryInformationJobObject(job, 1, out a, Marshal.SizeOf(typeof(ACCOUNTING)), IntPtr.Zero)) return 9999; return a.ActiveProcesses; }
  // ids of the processes still active in the job (BASIC_PROCESS_ID_LIST)
  public static long[] ActiveIds(IntPtr job) {
    foreach (int cap in new int[] { 512, 16384 }) {       // a second, larger try when the job holds more processes than the first buffer (ERROR_MORE_DATA)
      int size = 8 + cap * IntPtr.Size; IntPtr buf = Marshal.AllocHGlobal(size);
      try {
        if (!QueryInformationJobObject(job, 3, buf, size, IntPtr.Zero)) continue;
        int n = Marshal.ReadInt32(buf, 4); long[] ids = new long[n];
        for (int i = 0; i < n; i++) ids[i] = Marshal.ReadIntPtr(buf, 8 + i * IntPtr.Size).ToInt64();
        return ids;
      } finally { Marshal.FreeHGlobal(buf); }
    }
    return new long[0];
  }

  // Result of Start: Stage is "" on success; otherwise "create" | "assign" | "resume" | "files", with the Win32 error. On any failure after the process exists the process
  // was TERMINATED while still suspended, i.e. it never executed a single instruction of its own code.
  public class StartResult { public string Stage = ""; public int Error; public int Pid; public IntPtr Process = IntPtr.Zero; }

  // CREATE_SUSPENDED -> AssignProcessToJobObject -> ResumeThread. forceAssignFailure passes an invalid job handle to the REAL assignment call (test hook for the refusal path).
  public static StartResult Start(IntPtr job, string commandLine, string cwd, string outPath, string errPath, bool forceAssignFailure) {
    StartResult r = new StartResult();
    SECURITY_ATTRIBUTES sa = new SECURITY_ATTRIBUTES(); sa.nLength = Marshal.SizeOf(typeof(SECURITY_ATTRIBUTES)); sa.bInheritHandle = 1;
    IntPtr hIn = CreateFileW("NUL", 0x80000000, 3, ref sa, 3, 0x80, IntPtr.Zero);                 // GENERIC_READ, share R/W, OPEN_EXISTING
    IntPtr hOut = CreateFileW(outPath, 0x40000000, 3, ref sa, 1, 0x80, IntPtr.Zero);                // GENERIC_WRITE, share R/W, CREATE_NEW (never overwrite)
    IntPtr hErr = CreateFileW(errPath, 0x40000000, 3, ref sa, 1, 0x80, IntPtr.Zero);
    IntPtr bad = new IntPtr(-1);
    if (hIn == bad || hOut == bad || hErr == bad) {
      r.Stage = "files"; r.Error = Marshal.GetLastWin32Error();
      if (hIn != bad) CloseHandle(hIn); if (hOut != bad) CloseHandle(hOut); if (hErr != bad) CloseHandle(hErr);
      return r;
    }
    STARTUPINFO si = new STARTUPINFO(); si.cb = Marshal.SizeOf(typeof(STARTUPINFO)); si.dwFlags = 0x100; si.hStdInput = hIn; si.hStdOutput = hOut; si.hStdError = hErr; // STARTF_USESTDHANDLES
    PROCESS_INFORMATION pi;
    StringBuilder cmd = new StringBuilder(commandLine);
    bool ok = CreateProcessW(null, cmd, IntPtr.Zero, IntPtr.Zero, true, 0x08000004u, IntPtr.Zero, cwd, ref si, out pi); // CREATE_NO_WINDOW | CREATE_SUSPENDED
    int createErr = Marshal.GetLastWin32Error();
    CloseHandle(hIn); CloseHandle(hOut); CloseHandle(hErr);   // the child owns its copies
    if (!ok) { r.Stage = "create"; r.Error = createErr; return r; }
    r.Pid = pi.dwProcessId;
    bool assigned = AssignProcessToJobObject(forceAssignFailure ? IntPtr.Zero : job, pi.hProcess);
    if (!assigned) {
      r.Stage = "assign"; r.Error = Marshal.GetLastWin32Error();
      TerminateProcess(pi.hProcess, 126); WaitForSingleObject(pi.hProcess, 5000);
      CloseHandle(pi.hThread); CloseHandle(pi.hProcess);
      return r;
    }
    if (ResumeThread(pi.hThread) == 0xFFFFFFFF) {
      r.Stage = "resume"; r.Error = Marshal.GetLastWin32Error();
      TerminateProcess(pi.hProcess, 126); WaitForSingleObject(pi.hProcess, 5000);
      CloseHandle(pi.hThread); CloseHandle(pi.hProcess);
      return r;
    }
    CloseHandle(pi.hThread);
    r.Process = pi.hProcess;
    return r;
  }
  public static bool WaitExit(IntPtr process, uint ms) { return WaitForSingleObject(process, ms) == 0; }
  public static int ExitCode(IntPtr process) { uint c; if (!GetExitCodeProcess(process, out c)) return -1; return unchecked((int)c); }
}
'@
}

function Get-MfFullPath([string]$Path) {
    # PowerShell's Set-Location does not change the process directory, so a relative path is resolved against the PowerShell location
    if ([IO.Path]::IsPathRooted($Path)) { [IO.Path]::GetFullPath($Path) } else { [IO.Path]::GetFullPath((Join-Path (Get-Location).Path $Path)) }
}

function Wait-MfJobEmpty {
    # TerminateJobObject does not wait for the processes to die: poll the job (every 100 ms, at most $Ms) instead of guessing a fixed sleep. Returns the number still active.
    param([IntPtr]$Job, [int]$Ms = 5000)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    do { $a = [MfSupJob]::Active($Job); if ($a -eq 0) { return 0 }; Start-Sleep -Milliseconds 100 } while ($sw.ElapsedMilliseconds -lt $Ms)
    [MfSupJob]::Active($Job)
}

function Get-MfJobSurvivors {
    param([IntPtr]$Job)
    (([MfSupJob]::ActiveIds($Job) | ForEach-Object { $n = (Get-Process -Id $_ -ErrorAction SilentlyContinue).ProcessName; "$n#$_" }) -join ', ')
}

function Start-MfSupervised {
    <# Starts FilePath SUSPENDED, assigns it to a new Job object and only then resumes it. Returns a handle object for Wait-MfSupervised / Stop-MfSupervised, or an object
       with .Class = 'NO-JOB' (Code 126) when the job or the assignment failed - in that case the command has NOT run. -TestForceAssignFailure is a test hook. #>
    param(
        [Parameter(Mandatory)][string]$FilePath,
        [string]$ArgumentList = '',
        [string]$WorkingDirectory = (Get-Location).Path,
        [Parameter(Mandatory)][string]$OutFile,
        [Parameter(Mandatory)][string]$ErrFile,
        [hashtable]$Env = @{},
        [switch]$TestForceAssignFailure
    )
    $dir = Split-Path -Parent $OutFile
    if ($dir -and -not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
    foreach ($old in @($OutFile, $ErrFile)) { if (Test-Path -LiteralPath $old) { Move-Item -LiteralPath $old -Destination "$old.prev-$([DateTime]::UtcNow.Ticks)" } }   # evidence is never overwritten
    $saved = @{}
    foreach ($k in $Env.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, [string]$Env[$k]) }
    $job = [IntPtr]::Zero
    try {
        try { $job = [MfSupJob]::Create() } catch { return [pscustomobject]@{ Class = 'NO-JOB'; Code = 126; Detail = $_.Exception.Message } }
        $cmdLine = '"' + $FilePath + '"' + $(if ($ArgumentList) { ' ' + $ArgumentList } else { '' })
        try { $r = [MfSupJob]::Start($job, $cmdLine, $WorkingDirectory, (Get-MfFullPath $OutFile), (Get-MfFullPath $ErrFile), [bool]$TestForceAssignFailure) }
        catch { [void][MfSupJob]::CloseHandle($job); return [pscustomobject]@{ Class = 'NO-JOB'; Code = 126; Detail = "the command was NOT run: $($_.Exception.Message)" } }
        if ($r.Stage) {
            [void][MfSupJob]::CloseHandle($job)
            return [pscustomobject]@{ Class = 'NO-JOB'; Code = 126; Detail = "the command was NOT run: step '$($r.Stage)' failed (Win32 error $($r.Error))$(if ($r.Pid) { "; the suspended process $($r.Pid) was terminated before it executed" })" }
        }
        return [pscustomobject]@{ Class = 'STARTED'; Code = 0; Pid = $r.Pid; ProcHandle = $r.Process; Job = $job; Started = Get-Date; Detail = '' }
    } finally { foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) } }
}

function Wait-MfSupervised {
    <# Waits (bounded) for the supervised command. The calling thread runs no other code meanwhile. Always ends the job (KILL_ON_JOB_CLOSE) and returns
       { Class; Code; Seconds; Active; Survivors; Detail }. #>
    param(
        [Parameter(Mandatory)]$Handle,
        [Parameter(Mandatory)][int]$DeadlineSec
    )
    if ($Handle.Class -eq 'NO-JOB') { return [pscustomobject]@{ Class = 'NO-JOB'; Code = 126; Seconds = 0; Active = 0; Survivors = ''; Detail = $Handle.Detail } }
    if ($Handle.Class -eq 'CLOSED') { return [pscustomobject]@{ Class = 'CLOSED'; Code = 126; Seconds = 0; Active = 0; Survivors = ''; Detail = 'the handle was already waited on / stopped (its OS handles are closed)' } }
    $proc = $Handle.ProcHandle; $job = $Handle.Job
    $Handle.Class = 'CLOSED'; $Handle.ProcHandle = [IntPtr]::Zero; $Handle.Job = [IntPtr]::Zero   # never close or terminate a stale (possibly reused) handle value twice
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $detail = ''; $survivors = ''; $active = 0
    try {
        $ended = [MfSupJob]::WaitExit($proc, [uint32][Math]::Max(0, [Math]::Min([int64]$DeadlineSec * 1000, 2000000000)))
        if ($ended) {
            $code = [MfSupJob]::ExitCode($proc)
            Start-Sleep -Milliseconds 300   # a descendant created just before the exit gets a moment to show up in the job's accounting
            $active = [MfSupJob]::Active($job)
            $cls = 'EXITED'
            if ($active -gt 0) {
                $survivors = Get-MfJobSurvivors $job
                [void][MfSupJob]::TerminateJobObject($job, 124)
                $left2 = Wait-MfJobEmpty $job 5000
                if ($left2 -gt 0) { $cls = 'EXITED-ORPHANS-SURVIVED'; $code = 125; $active = $left2 } else { $cls = "EXITED-ORPHANS-KILLED($active)"; $active = 0 }
            }
        } else {
            $survivors = Get-MfJobSurvivors $job
            [void][MfSupJob]::TerminateJobObject($job, 124)
            [void][MfSupJob]::WaitExit($proc, 5000)
            $active = Wait-MfJobEmpty $job 5000
            $cls = 'TIMEOUT-KILLED'; $code = 124
            if ($active -gt 0) { $cls = 'TIMEOUT-KILLED-SURVIVORS'; $code = 125 }
            $detail = "deadline of ${DeadlineSec}s reached; the job was terminated"
        }
    } finally {
        [void][MfSupJob]::CloseHandle($proc)
        if ($job -ne [IntPtr]::Zero) { [void][MfSupJob]::CloseHandle($job) }   # nothing of the job outlives this call
    }
    [pscustomobject]@{ Class = $cls; Code = $code; Seconds = [Math]::Round($sw.Elapsed.TotalSeconds, 1); Active = $active; Survivors = $survivors; Detail = $detail }
}

function Stop-MfSupervised {
    <# Ends a supervised command NOW (used for the sampler child): terminates the whole job, waits at most 5 s. Class = EXITED (it had ended itself) | STOPPED | STOP-SURVIVORS (125). #>
    param([Parameter(Mandatory)]$Handle)
    if ($Handle.Class -eq 'NO-JOB') { return [pscustomobject]@{ Class = 'NO-JOB'; Code = 126; Seconds = 0; Active = 0; Survivors = ''; Detail = $Handle.Detail } }
    if ($Handle.Class -eq 'CLOSED') { return [pscustomobject]@{ Class = 'CLOSED'; Code = 126; Seconds = 0; Active = 0; Survivors = ''; Detail = 'the handle was already waited on / stopped (its OS handles are closed)' } }
    $proc = $Handle.ProcHandle; $job = $Handle.Job
    $Handle.Class = 'CLOSED'; $Handle.ProcHandle = [IntPtr]::Zero; $Handle.Job = [IntPtr]::Zero
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try {
        $already = [MfSupJob]::WaitExit($proc, 0)
        $code = if ($already) { [MfSupJob]::ExitCode($proc) } else { 0 }
        $survivors = Get-MfJobSurvivors $job
        [void][MfSupJob]::TerminateJobObject($job, 124)
        [void][MfSupJob]::WaitExit($proc, 5000)
        $active = Wait-MfJobEmpty $job 5000
        $cls = if ($active -gt 0) { 'STOP-SURVIVORS' } elseif ($already) { 'EXITED' } else { 'STOPPED' }
        if ($active -gt 0) { $code = 125 }
    } finally {
        [void][MfSupJob]::CloseHandle($proc)
        if ($job -ne [IntPtr]::Zero) { [void][MfSupJob]::CloseHandle($job) }
    }
    [pscustomobject]@{ Class = $cls; Code = $code; Seconds = [Math]::Round($sw.Elapsed.TotalSeconds, 1); Active = $active; Survivors = $survivors; Detail = '' }
}

function Start-MfSampler {
    <# Starts the sampler script as its OWN supervised child process (own job, own output files), so that nothing it does can delay or block the supervision of the
       measured command. The script must accept -OutFile <csv> -IntervalMs <n> -MaxSeconds <n> and append one CSV row per sample (flushed per row). #>
    param(
        [string]$ScriptFile = (Join-Path $PSScriptRoot 'mf-sampler.ps1'),
        [Parameter(Mandatory)][string]$CsvFile,
        [int]$IntervalMs = 500,
        [Parameter(Mandatory)][int]$MaxSeconds,
        [string]$ExtraArguments = ''   # 057H: optional further arguments of the sampler script (-MarkerFile, -DiagFile, -CounterDll)
    )
    $pwsh = (Get-Command pwsh).Source
    $csvFull = Get-MfFullPath $CsvFile
    if (Test-Path -LiteralPath $csvFull) { Move-Item -LiteralPath $csvFull -Destination "$csvFull.prev-$([DateTime]::UtcNow.Ticks)" }   # evidence is never overwritten
    $h = Start-MfSupervised -FilePath $pwsh -ArgumentList (('-NoProfile -NonInteractive -File "{0}" -OutFile "{1}" -IntervalMs {2} -MaxSeconds {3}' -f $ScriptFile, (Get-MfFullPath $CsvFile), $IntervalMs, $MaxSeconds) + $(if ($ExtraArguments) { " $ExtraArguments" })) -OutFile "$CsvFile.sampler.out" -ErrFile "$CsvFile.sampler.err"
    $h | Add-Member -NotePropertyName CsvFile -NotePropertyValue (Get-MfFullPath $CsvFile) -Force
    $h | Add-Member -NotePropertyName IntervalMs -NotePropertyValue $IntervalMs -Force
    $h
}

function Stop-MfSampler {
    <# Ends the sampler child (whatever it is doing) and reports it: State = OK | STALLED (the last row is older than max(5 x interval, 5 s) at the moment of stopping)
       | NO-DATA | FAILED (it ended early with a non-zero code) | SURVIVORS (processes of its job outlived the stop) | NOT-STARTED. Partial data is always kept (the CSV is written by the sampler row by row).
       Returns { State; Rows; LastRowAgeMs; StopClass; Detail; Samples } - Samples are the parsed rows (numbers as doubles, NaN allowed). Informational: never a verdict input. #>
    param([Parameter(Mandatory)]$Handle)
    if ($Handle.Class -eq 'NO-JOB') { return [pscustomobject]@{ State = 'NOT-STARTED'; Rows = 0; LastRowAgeMs = -1; StopClass = 'NO-JOB'; Detail = $Handle.Detail; Samples = @() } }
    $nowMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $stop = Stop-MfSupervised -Handle $Handle
    $ic = [Globalization.CultureInfo]::InvariantCulture
    $samples = @()
    $rows = @()
    try { if (Test-Path -LiteralPath $Handle.CsvFile) { $rows = @(Import-Csv -LiteralPath $Handle.CsvFile | Where-Object { $_.unix_ms -match '^\d+$' }) } } catch { $rows = @() }
    foreach ($row in $rows) {
        try {   # one malformed row (e.g. cut by the kill) is skipped; it never discards the others
            $samples += [pscustomobject]@{ Unix = [int64]$row.unix_ms; Cpu = [double]::Parse($row.cpu_pct, $ic); DiskBusy = [double]::Parse($row.disk_busy_pct, $ic); DiskQ = [double]::Parse($row.disk_queue, $ic)
                DiskBytes = [double]::Parse($row.disk_bytes_s, $ic); Pages = [double]::Parse($row.pages_s, $ic); AvailMb = [double]::Parse($row.avail_mb, $ic); TestCpuS = [double]::Parse($row.test_cpu_s, $ic); BgCpu = [double]::Parse($row.bg_cpu_pct, $ic) }
        } catch { }
    }
    $age = if ($samples.Count) { $nowMs - $samples[-1].Unix } else { -1 }
    $limit = [Math]::Max(5 * $Handle.IntervalMs, 5000)
    $state = if ($stop.Class -eq 'STOP-SURVIVORS') { 'SURVIVORS' } elseif ($stop.Class -eq 'EXITED' -and $stop.Code -ne 0) { 'FAILED' } elseif (-not $samples.Count) { 'NO-DATA' } elseif ($age -gt $limit) { 'STALLED' } else { 'OK' }
    $detail = switch ($state) { 'OK' { "$($samples.Count) rows" } 'STALLED' { "$($samples.Count) rows; the last row was $([Math]::Round($age / 1000, 1)) s old when the sampler was ended (it stopped producing data); it was ended by the supervisor" } 'NO-DATA' { 'no rows were written (the sampler never produced data); it was ended by the supervisor' } 'SURVIVORS' { "processes of the sampler job were still running after it was ended: $($stop.Survivors)" } default { "the sampler ended early with code $($stop.Code)" } }
    [pscustomobject]@{ State = $state; Rows = $samples.Count; LastRowAgeMs = $age; StopClass = $stop.Class; Detail = $detail; Samples = $samples }
}
