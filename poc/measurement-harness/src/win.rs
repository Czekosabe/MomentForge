//! Windows process/job/disk access. **All `unsafe` of the harness except the GPU counters lives here** (see
//! docs/UNSAFE_INVENTORY.md). Rules: every handle is owned by a std `OwnedHandle` (closed on `Drop`), every
//! out-pointer targets a local, correctly sized and initialised struct, and the public API is safe.
//!
//! PID reuse: a probe keeps an open handle to the process, and Windows does not recycle a PID while a handle to
//! the process object exists, so a probe can never silently start reporting a different process. The pair
//! `(pid, creation time)` is still recorded as the process identity.

use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, GetExitCodeProcess, GetProcessHandleCount, GetProcessIoCounters,
    GetProcessTimes, IO_COUNTERS, OpenProcess, OpenThread, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_VM_READ, QueryFullProcessImageNameW, ResumeThread,
    THREAD_SUSPEND_RESUME, WaitForSingleObject,
};
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION;

/// Win32 `ERROR_MORE_DATA`.
const ERROR_MORE_DATA: u32 = 234;

/// Errors of process probing. An unavailable *metric* is not an error (see [`ProcMetrics::failures`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    /// No such process (invalid PID).
    NotFound,
    /// The process exists but cannot be opened with the required rights.
    AccessDenied,
    /// The process has exited.
    Exited {
        /// Exit code, if it could be read.
        code: Option<u32>,
    },
    /// Another Win32 failure.
    Os {
        /// Name of the failing call.
        call: &'static str,
        /// `GetLastError` value.
        code: u32,
    },
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProbeError::NotFound => write!(f, "process not found"),
            ProbeError::AccessDenied => write!(f, "access denied opening the process"),
            ProbeError::Exited { code: Some(c) } => {
                write!(f, "process exited with code {c} (0x{c:08X})")
            }
            ProbeError::Exited { code: None } => write!(f, "process exited"),
            ProbeError::Os { call, code } => write!(f, "{call} failed with Win32 error {code}"),
        }
    }
}

impl std::error::Error for ProbeError {}

/// Metrics read from one process at one instant. `None` = unavailable (reason in `failures`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcMetrics {
    /// Private bytes (commit charge, `PrivateUsage`).
    pub private_bytes: Option<u64>,
    /// Working set size.
    pub working_set: Option<u64>,
    /// Peak working set size (raw value as returned by the OS; never adjusted).
    pub peak_working_set: Option<u64>,
    /// `Some(working_set - peak_working_set)` when the OS returned a sample with `WorkingSetSize > PeakWorkingSetSize`.
    ///
    /// Observed (Task 004, L-13): such a sample appears only while another thread of the measured process changes its
    /// working set during the call (0 of 2 000 000 samples without concurrent allocation; 6–24 per 2 000 000 with
    /// allocating threads; gap 4 KiB–128 KiB). The raw values are kept; this flag only marks the sample as internally
    /// inconsistent. See [`ws_exceeds_peak`].
    pub ws_exceeds_peak_bytes: Option<u64>,
    /// Kernel + user CPU time in milliseconds.
    pub cpu_time_ms: Option<f64>,
    /// Number of open kernel handles.
    pub handles: Option<u64>,
    /// Read operations count.
    pub io_read_ops: Option<u64>,
    /// Write operations count.
    pub io_write_ops: Option<u64>,
    /// Bytes read.
    pub io_read_bytes: Option<u64>,
    /// Bytes written.
    pub io_write_bytes: Option<u64>,
    /// Failed calls as `(metric group, Win32 error)`.
    pub failures: Vec<(&'static str, u32)>,
}

/// Classifies one `(working_set, peak_working_set)` pair returned by a single `GetProcessMemoryInfo` call.
///
/// Returns `Some(gap)` when `working_set > peak` (an inconsistent sample) and `None` otherwise. It never clamps,
/// replaces or hides a value: callers keep both raw numbers and only count/flag the anomaly.
#[must_use]
pub fn ws_exceeds_peak(working_set: u64, peak: u64) -> Option<u64> {
    working_set.checked_sub(peak).filter(|gap| *gap > 0)
}

fn ft_to_u64(ft: &FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn last_error() -> u32 {
    // SAFETY: GetLastError has no preconditions.
    unsafe { GetLastError() }
}

fn open_raw(pid: u32, access: u32) -> Result<OwnedHandle, u32> {
    // SAFETY: OpenProcess takes plain integers and returns a handle or null; no pointers are involved.
    let h: HANDLE = unsafe { OpenProcess(access, 0, pid) };
    if h.is_null() {
        return Err(last_error());
    }
    // SAFETY: `h` is a valid, non-null process handle that we own exclusively; OwnedHandle closes it exactly once.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

/// A probe attached to one process through an owned handle.
#[derive(Debug)]
pub struct ProcessProbe {
    handle: OwnedHandle,
    pid: u32,
    start_ft: u64,
    image: String,
    vm_read: bool,
}

impl ProcessProbe {
    /// Opens a process for querying. Tries with `PROCESS_VM_READ` (needed for memory counters) and falls back to
    /// limited rights, in which case memory metrics will be reported unavailable.
    pub fn open(pid: u32) -> Result<Self, ProbeError> {
        let base = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        let (handle, vm_read) = match open_raw(pid, base | PROCESS_VM_READ) {
            Ok(h) => (h, true),
            Err(ERROR_INVALID_PARAMETER) => return Err(ProbeError::NotFound),
            Err(ERROR_ACCESS_DENIED) => match open_raw(pid, base) {
                Ok(h) => (h, false),
                Err(ERROR_INVALID_PARAMETER) => return Err(ProbeError::NotFound),
                Err(ERROR_ACCESS_DENIED) => return Err(ProbeError::AccessDenied),
                Err(code) => {
                    return Err(ProbeError::Os {
                        call: "OpenProcess",
                        code,
                    });
                }
            },
            Err(code) => {
                return Err(ProbeError::Os {
                    call: "OpenProcess",
                    code,
                });
            }
        };
        let mut probe = Self {
            handle,
            pid,
            start_ft: 0,
            image: String::from("unknown"),
            vm_read,
        };
        probe.start_ft = probe.times().map(|t| t.0).map_err(|code| ProbeError::Os {
            call: "GetProcessTimes",
            code,
        })?;
        probe.image = probe.query_image_name().unwrap_or_else(|| "unknown".into());
        Ok(probe)
    }

    /// Process id.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Creation time (FILETIME ticks). `(pid, start)` identifies the process.
    pub fn start_filetime(&self) -> u64 {
        self.start_ft
    }

    /// Executable file name only (never the full path).
    pub fn image_name(&self) -> &str {
        &self.image
    }

    fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    /// Returns `(creation FILETIME, cpu time in 100 ns units)`.
    fn times(&self) -> Result<(u64, u64), u32> {
        let (mut c, mut e, mut k, mut u) = (
            FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
        );
        // SAFETY: the handle is valid for the lifetime of `self`; all four out-pointers refer to live local FILETIMEs.
        let ok =
            unsafe { GetProcessTimes(self.raw(), &raw mut c, &raw mut e, &raw mut k, &raw mut u) };
        if ok == 0 {
            return Err(last_error());
        }
        Ok((ft_to_u64(&c), ft_to_u64(&k) + ft_to_u64(&u)))
    }

    fn query_image_name(&self) -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` is a live local array of `len` u16s and `len` is a live local; the call writes at most `len` units.
        let ok =
            unsafe { QueryFullProcessImageNameW(self.raw(), 0, buf.as_mut_ptr(), &raw mut len) };
        if ok == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
        full.rsplit(['\\', '/']).next().map(str::to_string)
    }

    /// Reads the exit code if the process has exited; `None` while it is running.
    pub fn exit_status(&self) -> Option<Option<u32>> {
        // SAFETY: valid handle opened with SYNCHRONIZE; timeout 0 makes this a non-blocking poll.
        let w = unsafe { WaitForSingleObject(self.raw(), 0) };
        if w != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0u32;
        // SAFETY: valid handle; `code` is a live local u32.
        let ok = unsafe { GetExitCodeProcess(self.raw(), &raw mut code) };
        Some(if ok != 0 { Some(code) } else { None })
    }

    /// Samples every metric available for this process.
    pub fn sample(&self) -> Result<ProcMetrics, ProbeError> {
        if let Some(code) = self.exit_status() {
            return Err(ProbeError::Exited { code });
        }
        let mut m = ProcMetrics::default();

        let mut c = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        // SAFETY: `c` is a live, initialised PROCESS_MEMORY_COUNTERS_EX whose first fields are layout-compatible with
        // PROCESS_MEMORY_COUNTERS (documented Win32 idiom); `cb` carries the real size of the larger struct.
        let ok = unsafe {
            GetProcessMemoryInfo(
                self.raw(),
                (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(),
                c.cb,
            )
        };
        if ok != 0 {
            m.private_bytes = Some(c.PrivateUsage as u64);
            m.working_set = Some(c.WorkingSetSize as u64);
            m.peak_working_set = Some(c.PeakWorkingSetSize as u64);
            m.ws_exceeds_peak_bytes =
                ws_exceeds_peak(c.WorkingSetSize as u64, c.PeakWorkingSetSize as u64);
        } else {
            m.failures.push((
                if self.vm_read {
                    "memory"
                } else {
                    "memory(no PROCESS_VM_READ)"
                },
                last_error(),
            ));
        }

        match self.times() {
            Ok((_, cpu_100ns)) => m.cpu_time_ms = Some(cpu_100ns as f64 / 10_000.0),
            Err(code) => m.failures.push(("cpu_time", code)),
        }

        let mut handles = 0u32;
        // SAFETY: valid handle; `handles` is a live local u32.
        let ok = unsafe { GetProcessHandleCount(self.raw(), &raw mut handles) };
        if ok != 0 {
            m.handles = Some(u64::from(handles));
        } else {
            m.failures.push(("handles", last_error()));
        }

        let mut io = IO_COUNTERS::default();
        // SAFETY: valid handle; `io` is a live, initialised IO_COUNTERS.
        let ok = unsafe { GetProcessIoCounters(self.raw(), &raw mut io) };
        if ok != 0 {
            m.io_read_ops = Some(io.ReadOperationCount);
            m.io_write_ops = Some(io.WriteOperationCount);
            m.io_read_bytes = Some(io.ReadTransferCount);
            m.io_write_bytes = Some(io.WriteTransferCount);
        } else {
            m.failures.push(("io", last_error()));
        }
        Ok(m)
    }
}

/// One row of a process snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcEntry {
    /// Process id.
    pub pid: u32,
    /// Parent process id.
    pub ppid: u32,
    /// Number of threads.
    pub threads: u32,
    /// Executable file name.
    pub name: String,
}

/// Takes a Toolhelp snapshot of all processes (used for thread counts).
pub fn process_snapshot() -> Result<Vec<ProcEntry>, u32> {
    // SAFETY: plain integer arguments; returns a snapshot handle or INVALID_HANDLE_VALUE.
    let snap: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return Err(last_error());
    }
    // SAFETY: `snap` is a valid handle that we own exclusively; OwnedHandle closes it exactly once.
    let snap = unsafe { OwnedHandle::from_raw_handle(snap) };
    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::with_capacity(512);
    // SAFETY: valid snapshot handle; `pe` is a live struct with dwSize set as the API requires.
    let mut ok = unsafe { Process32FirstW(snap.as_raw_handle(), &raw mut pe) };
    while ok != 0 {
        let end = pe
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(pe.szExeFile.len());
        out.push(ProcEntry {
            pid: pe.th32ProcessID,
            ppid: pe.th32ParentProcessID,
            threads: pe.cntThreads,
            name: String::from_utf16_lossy(&pe.szExeFile[..end]),
        });
        // SAFETY: same preconditions as the first call.
        ok = unsafe { Process32NextW(snap.as_raw_handle(), &raw mut pe) };
    }
    Ok(out)
}

/// `STATUS_INFO_LENGTH_MISMATCH`.
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
/// `STATUS_PROCEDURE_NOT_FOUND`: reported when the ntdll export is missing.
const STATUS_PROCEDURE_NOT_FOUND: i32 = 0xC000_007A_u32 as i32;
/// `SystemProcessInformation`.
const SYSTEM_PROCESS_INFORMATION_CLASS: i32 = 5;
/// Hard upper bound for the process-information buffer (bounded memory).
const THREAD_BUF_MAX: usize = 32 * 1024 * 1024;

type NtQuerySystemInformationFn = unsafe extern "system" fn(i32, *mut c_void, u32, *mut u32) -> i32;

/// Resolves `NtQuerySystemInformation` at run time (Microsoft: "may be altered or unavailable in future versions of
/// Windows", so a static import could make the whole executable fail to load; a missing export is just a fallback).
fn load_nt_query() -> Option<NtQuerySystemInformationFn> {
    let name: Vec<u16> = "ntdll.dll"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call; ntdll.dll is mapped into every Win32 process.
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return None;
    }
    // SAFETY: `module` is a valid module handle; the symbol name is a NUL-terminated ASCII C string literal.
    let proc =
        unsafe { GetProcAddress(module, c"NtQuerySystemInformation".as_ptr().cast::<u8>()) }?;
    // SAFETY: both types are `extern "system"` function pointers of the same size; the target signature is the one
    // documented in winternl.h: NTSTATUS NtQuerySystemInformation(SYSTEM_INFORMATION_CLASS, PVOID, ULONG, PULONG).
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQuerySystemInformationFn>(
            proc,
        )
    })
}

/// Counts threads per process with one `NtQuerySystemInformation(SystemProcessInformation)` call into a reused,
/// bounded buffer. The function is resolved dynamically; only the leading fields (`NextEntryOffset`,
/// `NumberOfThreads`, `UniqueProcessId`) are read; every failure is an error (metric unavailable), never zero.
#[derive(Debug)]
pub struct ThreadCounter {
    buf: Vec<u8>,
    func: Option<NtQuerySystemInformationFn>,
}

impl Default for ThreadCounter {
    fn default() -> Self {
        Self::new()
    }
}

impl ThreadCounter {
    /// Creates a counter with a 512 KiB initial buffer (grown on demand up to 32 MiB).
    pub fn new() -> Self {
        Self {
            buf: vec![0u8; 512 * 1024],
            func: load_nt_query(),
        }
    }

    /// A counter whose ntdll export is "missing": exercises the documented-API fallback in tests.
    pub fn without_ntdll() -> Self {
        Self {
            buf: Vec::new(),
            func: None,
        }
    }
    /// True when the ntdll export was found.
    pub fn available(&self) -> bool {
        self.func.is_some()
    }

    /// Returns `pid -> thread count` for every process, or the failing NTSTATUS.
    pub fn counts(&mut self) -> Result<HashMap<u32, u32>, i32> {
        let f = self.func.ok_or(STATUS_PROCEDURE_NOT_FOUND)?;
        let mut returned = 0u32;
        let mut status = 0i32;
        for _ in 0..6 {
            returned = 0;
            // SAFETY: `f` is the resolved NtQuerySystemInformation; `buf` is a live writable buffer whose exact length is
            // passed; `returned` is a live local u32.
            status = unsafe {
                f(
                    SYSTEM_PROCESS_INFORMATION_CLASS,
                    self.buf.as_mut_ptr().cast::<c_void>(),
                    self.buf.len() as u32,
                    &raw mut returned,
                )
            };
            if status != STATUS_INFO_LENGTH_MISMATCH {
                break;
            }
            let want = (returned as usize)
                .saturating_add(64 * 1024)
                .max(self.buf.len() * 2);
            if want > THREAD_BUF_MAX {
                return Err(status);
            }
            self.buf.resize(want, 0);
        }
        if status < 0 {
            return Err(status);
        }
        let valid = (returned as usize).min(self.buf.len());
        let entry = std::mem::size_of::<SYSTEM_PROCESS_INFORMATION>();
        let mut out = HashMap::with_capacity(512);
        let mut off = 0usize;
        while off + entry <= valid {
            // SAFETY: bounds were checked above (`off + entry <= valid <= buf.len()`); `read_unaligned` imposes no
            // alignment requirement; the struct is plain data (integers and raw pointers that are never dereferenced).
            let e: SYSTEM_PROCESS_INFORMATION = unsafe {
                std::ptr::read_unaligned(
                    self.buf
                        .as_ptr()
                        .add(off)
                        .cast::<SYSTEM_PROCESS_INFORMATION>(),
                )
            };
            out.insert(e.UniqueProcessId as usize as u32, e.NumberOfThreads);
            if e.NextEntryOffset == 0 {
                break;
            }
            off = off.saturating_add(e.NextEntryOffset as usize);
        }
        Ok(out)
    }
}

/// Where thread counts may come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThreadPolicy {
    /// Prefer `NtQuerySystemInformation` after a self-validation against Toolhelp; fall back to Toolhelp.
    #[default]
    Auto,
    /// Use only the documented Toolhelp API (also used to test the fallback path).
    ToolhelpOnly,
}

/// The source that produced a thread-count reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadSource {
    /// `NtQuerySystemInformation` (validated).
    NtQuery,
    /// Toolhelp snapshot (documented API).
    Toolhelp,
}

#[derive(Debug)]
enum NtState {
    Unvalidated,
    Trusted,
    Rejected(String),
}

/// Reads per-process thread counts with a documented-API fallback. The undocumented-stability API is used only after it
/// agrees with Toolhelp on this machine, and is abandoned after repeated failures or a structure mismatch.
#[derive(Debug)]
pub struct ThreadReader {
    nt: ThreadCounter,
    policy: ThreadPolicy,
    state: NtState,
    consecutive_failures: u32,
}

impl ThreadReader {
    /// Reader with an explicit counter (tests: pass [`ThreadCounter::without_ntdll`] to force the fallback).
    pub fn with_counter(nt: ThreadCounter, policy: ThreadPolicy) -> Self {
        let state = if policy == ThreadPolicy::ToolhelpOnly {
            NtState::Rejected("policy: Toolhelp only".into())
        } else {
            NtState::Unvalidated
        };
        Self {
            nt,
            policy,
            state,
            consecutive_failures: 0,
        }
    }
    /// New reader with the given policy.
    pub fn new(policy: ThreadPolicy) -> Self {
        let state = if policy == ThreadPolicy::ToolhelpOnly {
            NtState::Rejected("policy: Toolhelp only".into())
        } else {
            NtState::Unvalidated
        };
        Self {
            nt: ThreadCounter::new(),
            policy,
            state,
            consecutive_failures: 0,
        }
    }

    /// Human-readable state of the preferred source (goes to the availability notes).
    pub fn note(&self) -> String {
        match &self.state {
            NtState::Unvalidated => "NtQuerySystemInformation not yet validated".into(),
            NtState::Trusted => "NtQuerySystemInformation validated against Toolhelp".into(),
            NtState::Rejected(why) => format!("Toolhelp fallback in use ({why})"),
        }
    }

    /// Reads thread counts for all processes.
    pub fn read(&mut self) -> Result<(HashMap<u32, u32>, ThreadSource), u32> {
        if matches!(self.state, NtState::Unvalidated) {
            self.state = self.validate();
        }
        if matches!(self.state, NtState::Trusted) {
            match self.nt.counts() {
                Ok(m) => {
                    self.consecutive_failures = 0;
                    return Ok((m, ThreadSource::NtQuery));
                }
                Err(status) => {
                    self.consecutive_failures += 1;
                    if self.consecutive_failures >= 3 {
                        self.state = NtState::Rejected(format!(
                            "3 consecutive NtQuerySystemInformation failures (last NTSTATUS 0x{:08X})",
                            status as u32
                        ));
                    }
                }
            }
        }
        let snap = process_snapshot()?;
        Ok((
            snap.into_iter().map(|e| (e.pid, e.threads)).collect(),
            ThreadSource::Toolhelp,
        ))
    }

    fn validate(&mut self) -> NtState {
        if !self.nt.available() {
            return NtState::Rejected("ntdll export NtQuerySystemInformation not found".into());
        }
        let nt = match self.nt.counts() {
            Ok(m) => m,
            Err(s) => {
                return NtState::Rejected(format!(
                    "first call failed (NTSTATUS 0x{:08X})",
                    s as u32
                ));
            }
        };
        let Ok(snap) = process_snapshot() else {
            return NtState::Rejected("Toolhelp reference snapshot failed; cannot validate".into());
        };
        let me = std::process::id();
        let own_ok = match (nt.get(&me), snap.iter().find(|e| e.pid == me)) {
            (Some(a), Some(b)) => a.abs_diff(b.threads) <= 3,
            _ => false,
        };
        let agree = snap
            .iter()
            .filter(|e| nt.get(&e.pid).is_some_and(|n| n.abs_diff(e.threads) <= 3))
            .count();
        if own_ok && agree * 10 >= snap.len() * 8 {
            NtState::Trusted
        } else {
            NtState::Rejected(format!(
                "structure validation failed (own={own_ok}, agreement {agree}/{})",
                snap.len()
            ))
        }
    }

    /// Policy this reader was created with.
    pub fn policy(&self) -> ThreadPolicy {
        self.policy
    }
}

/// Faults that tests may inject into process creation (never used in normal operation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpawnFault {
    /// No fault.
    #[default]
    None,
    /// Pretend that assigning the suspended process to the job failed.
    FailAssign,
    /// Pretend that resuming the main thread failed.
    FailResume,
    /// Wait 300 ms between process creation and the job assignment (widens the race window deterministically).
    DelayAssign,
}

/// How a child is placed into a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpawnMode {
    /// Create suspended, assign to the job, then resume: the process cannot create children before it is in the job.
    #[default]
    SuspendedAssign,
    /// Create running, assign afterwards (the P01-0 behaviour; has a race window). Only for the regression experiment.
    LegacyAssignAfter,
}

/// Process creation failures. In every case the child (if it was created) has been terminated and reaped.
#[derive(Debug)]
pub enum SpawnError {
    /// `CreateProcess` failed.
    Spawn(std::io::Error),
    /// Assignment to the job failed (Win32 error); the process was never resumed.
    Assign(u32),
    /// The main thread could not be resumed.
    Resume(String),
    /// A fault injected by a test.
    Injected(&'static str),
}

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpawnError::Spawn(e) => write!(f, "{e}"),
            SpawnError::Assign(c) => write!(
                f,
                "cannot assign the suspended process to the job (Win32 error {c}); it was terminated, not run"
            ),
            SpawnError::Resume(s) => write!(
                f,
                "cannot resume the main thread: {s}; the process was terminated"
            ),
            SpawnError::Injected(w) => write!(
                f,
                "injected test fault: {w}; the process was terminated, not run"
            ),
        }
    }
}

impl std::error::Error for SpawnError {}

fn kill_and_reap(c: &mut Child) {
    let _ = c.kill();
    let _ = c.wait();
}

/// Resumes the (single) suspended main thread of a freshly created process; returns how many threads were resumed.
fn resume_process_threads(pid: u32) -> Result<u32, String> {
    // SAFETY: plain integer arguments; returns a snapshot handle or INVALID_HANDLE_VALUE.
    let snap: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return Err(format!(
            "thread snapshot failed (Win32 error {})",
            last_error()
        ));
    }
    // SAFETY: `snap` is a valid handle that we own exclusively; OwnedHandle closes it exactly once.
    let snap = unsafe { OwnedHandle::from_raw_handle(snap) };
    let mut te = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut ids = Vec::new();
    // SAFETY: valid snapshot handle; `te` is a live struct with dwSize set as the API requires.
    let mut ok = unsafe { Thread32First(snap.as_raw_handle(), &raw mut te) };
    while ok != 0 {
        if te.th32OwnerProcessID == pid {
            ids.push(te.th32ThreadID);
        }
        // SAFETY: same preconditions as the first call.
        ok = unsafe { Thread32Next(snap.as_raw_handle(), &raw mut te) };
    }
    let mut resumed = 0;
    for tid in ids {
        // SAFETY: plain integer arguments; returns a thread handle or null.
        let h: HANDLE = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, tid) };
        if h.is_null() {
            return Err(format!(
                "OpenThread({tid}) failed (Win32 error {})",
                last_error()
            ));
        }
        // SAFETY: `h` is a valid thread handle that we own exclusively.
        let th = unsafe { OwnedHandle::from_raw_handle(h) };
        // SAFETY: valid thread handle opened with THREAD_SUSPEND_RESUME.
        let prev = unsafe { ResumeThread(th.as_raw_handle()) };
        if prev == u32::MAX {
            return Err(format!(
                "ResumeThread({tid}) failed (Win32 error {})",
                last_error()
            ));
        }
        if prev >= 1 {
            resumed += 1;
        }
    }
    if resumed == 0 {
        Err("no suspended thread found for the new process".into())
    } else {
        Ok(resumed)
    }
}

/// Starts `cmd` inside `job`.
///
/// `SuspendedAssign` (default): `CREATE_SUSPENDED` → `AssignProcessToJobObject` → `ResumeThread`. Because the process
/// does not execute a single instruction before it belongs to the job, it cannot spawn a child outside the job (the
/// P01-0 race). If any step fails the process is terminated and reaped and **never resumed**.
///
/// `std::process::Command` is kept for argument quoting, Unicode paths, environment, handle inheritance and exit codes.
pub fn spawn_in_job(
    job: &Job,
    cmd: &mut Command,
    mode: SpawnMode,
    fault: SpawnFault,
) -> Result<Child, SpawnError> {
    match mode {
        SpawnMode::LegacyAssignAfter => {
            let mut c = cmd.spawn().map_err(SpawnError::Spawn)?;
            if fault == SpawnFault::DelayAssign {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            if fault == SpawnFault::FailAssign {
                kill_and_reap(&mut c);
                return Err(SpawnError::Injected("assign"));
            }
            if let Err(code) = job.assign(&c) {
                kill_and_reap(&mut c);
                return Err(SpawnError::Assign(code));
            }
            Ok(c)
        }
        SpawnMode::SuspendedAssign => {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_SUSPENDED);
            let mut c = cmd.spawn().map_err(SpawnError::Spawn)?;
            if fault == SpawnFault::DelayAssign {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            if fault == SpawnFault::FailAssign {
                kill_and_reap(&mut c);
                return Err(SpawnError::Injected("assign"));
            }
            if let Err(code) = job.assign(&c) {
                kill_and_reap(&mut c);
                return Err(SpawnError::Assign(code));
            }
            if fault == SpawnFault::FailResume {
                kill_and_reap(&mut c);
                return Err(SpawnError::Injected("resume"));
            }
            if let Err(why) = resume_process_threads(c.id()) {
                kill_and_reap(&mut c);
                return Err(SpawnError::Resume(why));
            }
            Ok(c)
        }
    }
}

/// Free bytes available to the caller on the volume containing `dir` (which must exist).
pub fn disk_free_bytes(dir: &Path) -> Option<u64> {
    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; `free` is a live local; the other
    // two out-parameters are documented as optional and passed as null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &raw mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

/// A Windows job object that kills every process assigned to it when closed (cleanup guarantee for test targets).
#[derive(Debug)]
pub struct Job {
    handle: OwnedHandle,
}

impl Job {
    /// Creates an anonymous job with `KILL_ON_JOB_CLOSE`.
    pub fn new_kill_on_close() -> Result<Self, u32> {
        // SAFETY: both arguments are optional and passed as null (anonymous job, default security).
        let h: HANDLE = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if h.is_null() {
            return Err(last_error());
        }
        // SAFETY: `h` is a valid handle we own exclusively.
        let handle = unsafe { OwnedHandle::from_raw_handle(h) };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: valid job handle; `info` is a live, initialised struct of exactly the size passed.
        let ok = unsafe {
            SetInformationJobObject(
                handle.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast::<c_void>(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        Ok(Self { handle })
    }

    /// Assigns a spawned child (and thereby its future descendants) to the job.
    pub fn assign(&self, child: &Child) -> Result<(), u32> {
        // SAFETY: both handles are valid for the duration of the call (the job is owned by `self`, the process
        // handle by `child`).
        let ok =
            unsafe { AssignProcessToJobObject(self.handle.as_raw_handle(), child.as_raw_handle()) };
        if ok == 0 { Err(last_error()) } else { Ok(()) }
    }

    /// Process ids currently in the job (at most `cap`); the flag says whether the list was truncated.
    pub fn process_ids(&self, cap: usize) -> Result<(Vec<u32>, bool), u32> {
        let mut buf = vec![0u8; 8 + 8 * cap];
        // SAFETY: valid job handle; `buf` is a live buffer whose exact length is passed.
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle.as_raw_handle(),
                JobObjectBasicProcessIdList,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                std::ptr::null_mut(),
            )
        };
        let err = if ok == 0 { last_error() } else { 0 };
        if ok == 0 && err != ERROR_MORE_DATA {
            return Err(err);
        }
        // Layout (documented): u32 NumberOfAssignedProcesses, u32 NumberOfProcessIdsInList, then usize ids.
        let assigned = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let listed = (u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize).min(cap);
        let ids = (0..listed)
            .map(|i| {
                let o = 8 + 8 * i;
                u64::from_le_bytes([
                    buf[o],
                    buf[o + 1],
                    buf[o + 2],
                    buf[o + 3],
                    buf[o + 4],
                    buf[o + 5],
                    buf[o + 6],
                    buf[o + 7],
                ]) as u32
            })
            .collect();
        Ok((ids, assigned > listed || err == ERROR_MORE_DATA))
    }

    /// Total CPU time (user + kernel) in ms consumed by all processes ever in the job, including terminated ones.
    pub fn cpu_time_ms(&self) -> Option<f64> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: valid job handle; `info` is a live, initialised struct of exactly the size passed.
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast::<c_void>(),
                std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then(|| (info.TotalUserTime + info.TotalKernelTime) as f64 / 10_000.0)
    }

    /// Terminates every process in the job.
    pub fn terminate(&self, exit_code: u32) {
        // SAFETY: valid job handle. A failure is ignored on purpose: the job may already be empty, and the
        // KILL_ON_JOB_CLOSE flag still applies when the handle is dropped.
        let _ = unsafe { TerminateJobObject(self.handle.as_raw_handle(), exit_code) };
    }
}

/// Per-process probes for the members of a job (bounded cache; handles keep PIDs from being recycled).
#[derive(Debug, Default)]
pub struct TreeProbes {
    probes: HashMap<u32, ProcessProbe>,
}

/// Aggregated metrics over a job tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeMetrics {
    /// Number of live processes measured.
    pub procs: u64,
    /// Sum of private bytes (only processes where it was available).
    pub private_bytes: Option<u64>,
    /// Sum of working sets.
    pub working_set: Option<u64>,
    /// Sum of handle counts.
    pub handles: Option<u64>,
    /// Sum of thread counts (from the process snapshot).
    pub threads: Option<u64>,
    /// True when the job had more processes than the cap.
    pub truncated: bool,
}

/// Upper bound on the number of tree members measured per tick.
pub const TREE_CAP: usize = 64;

impl TreeProbes {
    /// Measures the tree of `job`. `threads_by_pid` comes from one [`process_snapshot`] per tick.
    pub fn sample(
        &mut self,
        job: &Job,
        threads_by_pid: &HashMap<u32, u32>,
    ) -> Result<TreeMetrics, u32> {
        let (ids, truncated) = job.process_ids(TREE_CAP)?;
        self.probes.retain(|pid, _| ids.contains(pid));
        let mut t = TreeMetrics {
            truncated,
            ..TreeMetrics::default()
        };
        let (mut pb, mut ws, mut hc, mut th) = (0u64, 0u64, 0u64, 0u64);
        let (mut any_pb, mut any_hc, mut any_th) = (false, false, false);
        for pid in ids {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.probes.entry(pid)
                && let Ok(p) = ProcessProbe::open(pid)
            {
                slot.insert(p);
            }
            let Some(p) = self.probes.get(&pid) else {
                continue;
            };
            let Ok(m) = p.sample() else { continue };
            t.procs += 1;
            if let (Some(a), Some(b)) = (m.private_bytes, m.working_set) {
                pb += a;
                ws += b;
                any_pb = true;
            }
            if let Some(h) = m.handles {
                hc += h;
                any_hc = true;
            }
            if let Some(n) = threads_by_pid.get(&pid) {
                th += u64::from(*n);
                any_th = true;
            }
        }
        t.private_bytes = any_pb.then_some(pb);
        t.working_set = any_pb.then_some(ws);
        t.handles = any_hc.then_some(hc);
        t.threads = any_th.then_some(th);
        Ok(t)
    }
}

static CANCEL: AtomicBool = AtomicBool::new(false);

/// Console control handler invoked by the system.
///
/// # Safety
/// Called by Windows on a thread it creates; the function only stores to an atomic and has no other preconditions.
unsafe extern "system" fn ctrl_handler(_ctrl_type: u32) -> i32 {
    CANCEL.store(true, Ordering::SeqCst);
    1
}

/// Installs a console control handler (Ctrl+C / Ctrl+Break / close) that only sets a cancellation flag.
pub fn install_cancel_handler() -> bool {
    // SAFETY: `ctrl_handler` is a valid `extern "system"` function with the required signature that only touches an
    // atomic; it stays valid for the whole process lifetime.
    unsafe { SetConsoleCtrlHandler(Some(ctrl_handler), 1) != 0 }
}

/// True once a console cancellation (or [`request_cancel`]) happened.
pub fn cancel_requested() -> bool {
    CANCEL.load(Ordering::SeqCst)
}

/// Sets the cancellation flag programmatically (used by tests).
pub fn request_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_own_process_with_plausible_values() {
        let p = ProcessProbe::open(std::process::id()).unwrap();
        let m = p.sample().unwrap();
        assert!(m.private_bytes.unwrap() > 100_000, "{m:?}");
        assert!(m.working_set.unwrap() > 100_000);
        // L-13: one `GetProcessMemoryInfo` call can return WorkingSetSize > PeakWorkingSetSize when another thread of
        // this process (here: parallel unit tests) changes the working set during the call. The invariant that holds
        // deterministically is: the sample is either consistent, or it is flagged with exactly the raw difference.
        // The raw values are never clamped; the gap is bounded by the largest observed (128 KiB) with ample margin.
        let (ws, peak) = (m.working_set.unwrap(), m.peak_working_set.unwrap());
        match m.ws_exceeds_peak_bytes {
            None => assert!(peak >= ws, "unflagged inconsistency: ws={ws} peak={peak}"),
            Some(gap) => {
                assert_eq!(gap, ws - peak, "flag differs from raw values");
                assert!(gap <= 8 * 1024 * 1024, "implausibly large gap {gap}");
            }
        }
        assert!(m.handles.unwrap() >= 3);
        assert!(m.cpu_time_ms.is_some());
        assert!(p.start_filetime() > 0);
        assert!(p.image_name().to_lowercase().contains("mf_harness") || !p.image_name().is_empty());
    }

    #[test]
    fn ws_exceeds_peak_classification_is_deterministic_and_never_clamps() {
        assert_eq!(ws_exceeds_peak(100, 100), None);
        assert_eq!(ws_exceeds_peak(99, 100), None);
        assert_eq!(ws_exceeds_peak(0, 0), None);
        assert_eq!(ws_exceeds_peak(4096 + 100, 100), Some(4096));
        assert_eq!(ws_exceeds_peak(u64::MAX, 0), Some(u64::MAX));
        assert_eq!(ws_exceeds_peak(0, u64::MAX), None);
    }

    #[test]
    fn private_bytes_grow_when_memory_is_touched() {
        let p = ProcessProbe::open(std::process::id()).unwrap();
        let before = p.sample().unwrap().private_bytes.unwrap();
        let block = vec![0xA5u8; 32 * 1024 * 1024];
        std::hint::black_box(&block);
        let after = p.sample().unwrap().private_bytes.unwrap();
        assert!(
            after >= before + 24 * 1024 * 1024,
            "before={before} after={after}"
        );
        drop(block);
    }

    #[test]
    fn nonexistent_pid_is_not_found_and_does_not_panic() {
        // PIDs are multiples of 4; u32::MAX - 3 is never a valid process id.
        assert_eq!(
            ProcessProbe::open(u32::MAX - 3).unwrap_err(),
            ProbeError::NotFound
        );
        assert_eq!(ProcessProbe::open(0).unwrap_err(), ProbeError::NotFound);
    }

    #[test]
    fn snapshot_contains_this_process_with_threads() {
        let snap = process_snapshot().unwrap();
        let me = snap
            .iter()
            .find(|e| e.pid == std::process::id())
            .expect("own process in snapshot");
        assert!(me.threads >= 1);
    }

    #[test]
    fn thread_counter_agrees_with_toolhelp_snapshot() {
        let mut tc = ThreadCounter::new();
        let counts = tc.counts().unwrap();
        let snap = process_snapshot().unwrap();
        let me = std::process::id();
        let a = counts[&me];
        let b = snap.iter().find(|e| e.pid == me).unwrap().threads;
        assert!(a >= 1 && a.abs_diff(b) <= 3, "nt={a} toolhelp={b}");
        // most processes agree exactly; allow a few that spawn/exit threads between the two calls
        let mut mismatches = 0;
        for e in &snap {
            if counts.get(&e.pid).is_none_or(|n| n.abs_diff(e.threads) > 3) {
                mismatches += 1;
            }
        }
        assert!(
            mismatches * 20 < snap.len().max(20),
            "{mismatches} of {} processes disagree",
            snap.len()
        );
    }

    #[test]
    fn thread_counter_reuses_its_buffer_and_stays_bounded() {
        let mut tc = ThreadCounter::new();
        for _ in 0..5 {
            assert!(tc.counts().unwrap().len() > 10);
        }
        assert!(tc.buf.len() <= THREAD_BUF_MAX);
    }

    #[test]
    fn disk_free_of_existing_dir_is_available_and_missing_dir_is_none() {
        assert!(disk_free_bytes(&std::env::temp_dir()).unwrap() > 0);
        assert!(disk_free_bytes(Path::new(r"Z:\definitely\not\here")).is_none());
    }

    #[test]
    fn job_kills_child_on_terminate_and_reports_members() {
        let job = Job::new_kill_on_close().unwrap();
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "ping -n 30 127.0.0.1 >nul"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        job.assign(&child).unwrap();
        let (ids, trunc) = job.process_ids(TREE_CAP).unwrap();
        assert!(!trunc);
        assert!(
            ids.contains(&child.id()),
            "ids={ids:?} child={}",
            child.id()
        );
        job.terminate(77);
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(77));
    }
}
