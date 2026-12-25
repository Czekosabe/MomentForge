//! Runs a local helper program (Task 014, Phase 04-B) so that a crash, a hang or a runaway output of the helper cannot take MomentForge with it.
//!
//! * The helper is started `CREATE_SUSPENDED`, put into a Job Object with `KILL_ON_JOB_CLOSE` and only then resumed: it never runs a single
//!   instruction outside the job, so it cannot leave a grandchild behind (the P01-0 race). Closing or terminating the job kills the whole tree.
//! * Arguments are passed as a list (never through a shell); the environment is the caller's; stdin is closed.
//! * Output is bounded: lines longer than `max_line_bytes` are cut, only the last `max_stderr_bytes` of stderr are kept, and more than
//!   `max_stdout_bytes` of stdout ends the helper (`OutputLimit`).
//! * Cancel and timeout are polled every 50 ms; both terminate the job and reap the process.
//!
//! A Job Object is NOT a sandbox: the helper still runs with the rights of the user. It isolates failures, not malice.

#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString, c_void};
use std::io::Read;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAndIoAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, GetProcessTimes, OpenProcess, OpenThread,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, ResumeThread, THREAD_SUSPEND_RESUME,
    WaitForSingleObject,
};

/// What to run and how far it may go.
#[derive(Debug, Clone)]
pub struct HelperSpec {
    /// The program (absolute path).
    pub exe: PathBuf,
    /// Arguments, one per element, passed without a shell.
    pub args: Vec<OsString>,
    /// Longest stdout line kept (longer lines are cut, the rest is skipped).
    pub max_line_bytes: usize,
    /// Total stdout the helper may produce; more ends it with [`HelperEnd::OutputLimit`].
    pub max_stdout_bytes: u64,
    /// Number of stderr bytes kept (the last ones).
    pub max_stderr_bytes: usize,
    /// Wall-clock limit (`None` = none; the caller's cancel remains).
    pub timeout: Option<Duration>,
    /// Working directory of the helper (`None` = the caller's). A folder that cannot be influenced by documents or by the library (Task 016, FFI-R02).
    pub cwd: Option<PathBuf>,
}

impl HelperSpec {
    /// A spec with the default bounds (4 KiB lines, 16 MiB stdout, 16 KiB stderr, no timeout).
    pub fn new(exe: impl Into<PathBuf>, args: Vec<OsString>) -> Self {
        HelperSpec {
            exe: exe.into(),
            args,
            max_line_bytes: 4096,
            max_stdout_bytes: 16 * 1024 * 1024,
            max_stderr_bytes: 16 * 1024,
            timeout: None,
            cwd: None,
        }
    }
}

/// How the helper ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperEnd {
    /// It exited by itself with this code (0 = success).
    Exited(i32),
    /// The caller cancelled; the helper was terminated.
    Cancelled,
    /// The time limit passed; the helper was terminated.
    TimedOut,
    /// It wrote more than `max_stdout_bytes`; it was terminated.
    OutputLimit,
}

/// Result of [`run_helper`].
#[derive(Debug, Clone)]
pub struct HelperOutcome {
    /// How it ended.
    pub end: HelperEnd,
    /// Last bytes of stderr (lossy UTF-8), at most `max_stderr_bytes`.
    pub stderr_tail: String,
    /// Stdout lines delivered to the callback.
    pub lines: u64,
    /// Process id of the helper (for logs; it is gone when this is returned).
    pub pid: u32,
}

fn last_error() -> u32 {
    // SAFETY: no arguments; reads the calling thread's last error.
    unsafe { GetLastError() }
}

/// Identity of a process: its id and its creation time (Windows reuses ids, the pair does not repeat while the machine runs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessIdentity {
    /// Process id.
    pub pid: u32,
    /// Creation time (FILETIME, 100 ns units).
    pub start: u64,
}

fn start_time_of(pid: u32) -> Option<u64> {
    // SAFETY: plain integer arguments; returns a process handle or null.
    let h: HANDLE = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if h.is_null() {
        return None;
    }
    // A process that has ended can still be opened while anybody holds a handle to it; only a process that is still running counts.
    // SAFETY: `h` is a valid process handle with SYNCHRONIZE access; a zero timeout only polls.
    if unsafe { WaitForSingleObject(h, 0) } != WAIT_TIMEOUT {
        // SAFETY: `h` was opened above and is closed exactly once.
        unsafe {
            let _ = CloseHandle(h);
        }
        return None;
    }
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut c, mut e, mut k, mut u) = (zero, zero, zero, zero);
    // SAFETY: `h` is a valid process handle with query rights; the four out-pointers refer to live locals.
    let ok = unsafe { GetProcessTimes(h, &raw mut c, &raw mut e, &raw mut k, &raw mut u) };
    // SAFETY: `h` was opened above and is closed exactly once.
    unsafe {
        let _ = CloseHandle(h);
    }
    (ok != 0).then(|| (u64::from(c.dwHighDateTime) << 32) | u64::from(c.dwLowDateTime))
}

impl ProcessIdentity {
    /// Identity of the running process with this id (`None` when there is none, or it has ended).
    #[must_use]
    pub fn of(pid: u32) -> Option<Self> {
        start_time_of(pid).map(|start| ProcessIdentity { pid, start })
    }

    /// Identity of the running process.
    #[must_use]
    pub fn current() -> Self {
        let pid = std::process::id();
        ProcessIdentity {
            pid,
            start: start_time_of(pid).unwrap_or(0),
        }
    }

    /// True when a process with this id exists NOW and was created at the recorded time. A recorded start of 0 (unknown) is never "alive":
    /// the caller cannot prove the owner is still running, and treats it as ambiguous.
    #[must_use]
    pub fn is_alive(self) -> bool {
        self.start != 0 && start_time_of(self.pid) == Some(self.start)
    }
}

/// What the processes of a job have used so far (the accounting of the operating system; cumulative, includes finished processes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JobAccounting {
    /// CPU time in user mode / kernel mode, in milliseconds.
    pub user_ms: u64,
    pub kernel_ms: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub read_ops: u64,
    pub write_ops: u64,
    /// Processes ever started in the job (including children of the first one).
    pub total_processes: u32,
}

impl JobAccounting {
    /// The counters as the system states them: both times are in units of 100 ns.
    fn of(info: &JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION) -> Self {
        let to_ms = |t: i64| u64::try_from(t).unwrap_or(0) / 10_000;
        JobAccounting {
            user_ms: to_ms(info.BasicInfo.TotalUserTime),
            kernel_ms: to_ms(info.BasicInfo.TotalKernelTime),
            read_bytes: info.IoInfo.ReadTransferCount,
            write_bytes: info.IoInfo.WriteTransferCount,
            read_ops: info.IoInfo.ReadOperationCount,
            write_ops: info.IoInfo.WriteOperationCount,
            total_processes: info.BasicInfo.TotalProcesses,
        }
    }
}

/// A Job Object that kills its processes when closed.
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
        // SAFETY: `h` is a valid handle owned exclusively here; OwnedHandle closes it once.
        let handle = unsafe { OwnedHandle::from_raw_handle(h) };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: valid job handle; `info` is a live, initialised struct of exactly the size passed.
        let ok = unsafe {
            SetInformationJobObject(
                handle.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        Ok(Job { handle })
    }

    fn assign(&self, child: &Child) -> Result<(), u32> {
        // SAFETY: both handles are valid for the call (job owned by `self`, process by `child`).
        let ok =
            unsafe { AssignProcessToJobObject(self.handle.as_raw_handle(), child.as_raw_handle()) };
        if ok == 0 { Err(last_error()) } else { Ok(()) }
    }

    /// The CPU time and I/O the job's processes used (Task 052: the cost of one export stage is measured, not estimated). `None` when the system refuses.
    /// The counters survive the end of the processes while the job handle is open, so a stage can be read after it finished.
    #[must_use]
    pub fn accounting(&self) -> Option<JobAccounting> {
        let mut info = JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION::default();
        // SAFETY: valid job handle owned by `self`; `info` is a live, initialised struct of exactly the size passed; the optional return-length pointer is null.
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle.as_raw_handle(),
                JobObjectBasicAndIoAccountingInformation,
                (&raw mut info).cast::<c_void>(),
                size_of::<JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return None;
        }
        Some(JobAccounting::of(&info))
    }

    /// Terminates every process of the job.
    pub fn terminate(&self, exit_code: u32) {
        // SAFETY: valid job handle owned by `self`; the flag KILL_ON_JOB_CLOSE still applies on drop.
        let _ = unsafe { TerminateJobObject(self.handle.as_raw_handle(), exit_code) };
    }
}

fn resume_process_threads(pid: u32) -> Result<u32, String> {
    // SAFETY: plain integer arguments; returns a snapshot handle or INVALID_HANDLE_VALUE.
    let snap: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return Err(format!("thread snapshot failed (error {})", last_error()));
    }
    // SAFETY: `snap` is a valid handle owned exclusively here; OwnedHandle closes it once.
    let snap = unsafe { OwnedHandle::from_raw_handle(snap) };
    let mut te = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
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
            return Err(format!("OpenThread({tid}) failed (error {})", last_error()));
        }
        // SAFETY: `h` is a valid thread handle owned exclusively here.
        let th = unsafe { OwnedHandle::from_raw_handle(h) };
        // SAFETY: valid thread handle opened with THREAD_SUSPEND_RESUME.
        let prev = unsafe { ResumeThread(th.as_raw_handle()) };
        if prev == u32::MAX {
            return Err(format!(
                "ResumeThread({tid}) failed (error {})",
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

fn kill_and_reap(c: &mut Child) {
    let _ = c.kill();
    let _ = c.wait();
}

/// Starts `cmd` inside `job`: suspended → assigned → resumed. On any failure the process is terminated and reaped and never resumed.
pub fn spawn_in_job(job: &Job, cmd: &mut Command) -> Result<Child, String> {
    cmd.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    let mut c = cmd
        .spawn()
        .map_err(|e| format!("cannot start helper: {e}"))?;
    if let Err(code) = job.assign(&c) {
        kill_and_reap(&mut c);
        return Err(format!(
            "cannot assign the helper to the job (error {code})"
        ));
    }
    if let Err(why) = resume_process_threads(c.id()) {
        kill_and_reap(&mut c);
        return Err(why);
    }
    Ok(c)
}

enum Msg {
    Line(String),
    Limit,
}

/// Reads stdout in bounded lines; the channel is bounded, so a slow consumer slows the helper down (back-pressure) instead of growing memory.
fn read_stdout(
    mut r: impl Read,
    tx: &SyncSender<Msg>,
    max_line: usize,
    max_total: u64,
) -> std::io::Result<()> {
    let mut buf = [0u8; 8192];
    let mut line: Vec<u8> = Vec::new();
    let mut total: u64 = 0;
    let mut skipping = false;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > max_total {
            let _ = tx.send(Msg::Limit);
            return Ok(());
        }
        for &b in &buf[..n] {
            if b == b'\n' {
                let s = String::from_utf8_lossy(&line)
                    .trim_end_matches('\r')
                    .to_string();
                if !skipping || !s.is_empty() {
                    let _ = tx.send(Msg::Line(s));
                }
                line.clear();
                skipping = false;
            } else if line.len() < max_line {
                line.push(b);
            } else {
                skipping = true;
            }
        }
    }
    if !line.is_empty() {
        let _ = tx.send(Msg::Line(String::from_utf8_lossy(&line).into_owned()));
    }
    Ok(())
}

fn read_stderr_tail(mut r: impl Read, keep: usize) -> Vec<u8> {
    let mut tail: Vec<u8> = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = r.read(&mut buf) {
        if n == 0 {
            break;
        }
        tail.extend_from_slice(&buf[..n]);
        if tail.len() > keep.saturating_mul(2).max(1) {
            let cut = tail.len() - keep;
            tail.drain(..cut);
        }
    }
    if tail.len() > keep {
        let cut = tail.len() - keep;
        tail.drain(..cut);
    }
    tail
}

/// Runs the helper to its end. `on_line` gets every stdout line (bounded as in the spec) on the calling thread; `cancel` is polled every 50 ms.
/// The helper is always gone when this returns (exited, or terminated together with everything it started).
pub fn run_helper(
    spec: &HelperSpec,
    cancel: &dyn Fn() -> bool,
    on_line: &mut dyn FnMut(&str),
) -> Result<HelperOutcome, String> {
    if !spec.exe.is_absolute() {
        return Err("the helper path must be absolute".into());
    }
    let job = Job::new_kill_on_close().map_err(|e| format!("cannot create the job (error {e})"))?;
    let mut cmd = Command::new(&spec.exe);
    if let Some(d) = &spec.cwd {
        cmd.current_dir(d);
    }
    cmd.args(&spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn_in_job(&job, &mut cmd)?;
    let pid = child.id();
    let out = child.stdout.take().ok_or("no stdout pipe")?;
    let err = child.stderr.take().ok_or("no stderr pipe")?;
    let (tx, rx) = sync_channel::<Msg>(256);
    let (ml, mt) = (spec.max_line_bytes.max(16), spec.max_stdout_bytes);
    let t_out = std::thread::Builder::new()
        .name("helper-stdout".into())
        .spawn(move || {
            let _ = read_stdout(out, &tx, ml, mt);
        })
        .map_err(|e| format!("cannot start the reader: {e}"))?;
    let keep = spec.max_stderr_bytes;
    let t_err = std::thread::Builder::new()
        .name("helper-stderr".into())
        .spawn(move || read_stderr_tail(err, keep))
        .map_err(|e| format!("cannot start the reader: {e}"))?;

    let started = Instant::now();
    let mut lines = 0u64;
    let mut forced: Option<HelperEnd> = None;
    let mut channel_open = true;
    loop {
        if forced.is_none() {
            if cancel() {
                forced = Some(HelperEnd::Cancelled);
            } else if spec.timeout.is_some_and(|t| started.elapsed() >= t) {
                forced = Some(HelperEnd::TimedOut);
            }
            if forced.is_some() {
                job.terminate(1);
            }
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Msg::Line(l)) => {
                if forced.is_none() {
                    lines += 1;
                    on_line(&l);
                }
            }
            Ok(Msg::Limit) => {
                if forced.is_none() {
                    forced = Some(HelperEnd::OutputLimit);
                    job.terminate(1);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => channel_open = false,
        }
        if !channel_open {
            break;
        }
    }
    // the stdout reader has ended (the pipe is closed): the process is ending or gone
    let status = child.wait().map_err(|e| format!("wait failed: {e}"))?;
    let _ = t_out.join();
    let tail = t_err.join().unwrap_or_default();
    drop(job);
    let end = forced.unwrap_or(HelperEnd::Exited(status.code().unwrap_or(-1)));
    Ok(HelperOutcome {
        end,
        stderr_tail: String::from_utf8_lossy(&tail).into_owned(),
        lines,
        pid,
    })
}

/// Convenience: an argument list from string-like parts.
pub fn args<I, S>(parts: I) -> Vec<OsString>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    parts
        .into_iter()
        .map(|s| s.as_ref().to_os_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The arithmetic alone, on known values (L-382): ten million units of 100 ns are one second, and each time keeps its own place.
    #[test]
    fn job_times_are_converted_from_100_ns_units_without_mixing_them() {
        let mut info = JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION::default();
        info.BasicInfo.TotalUserTime = 10_000_000;
        info.BasicInfo.TotalKernelTime = 4_567_899;
        info.BasicInfo.TotalProcesses = 2;
        info.IoInfo.WriteTransferCount = 3_000_000;
        let a = JobAccounting::of(&info);
        assert_eq!((a.user_ms, a.kernel_ms), (1_000, 456));
        assert_eq!((a.write_bytes, a.total_processes), (3_000_000, 2));
        // more than 32 bits of units (about 7 minutes) are not cut
        info.BasicInfo.TotalUserTime = 36_000_000_000;
        assert_eq!(JobAccounting::of(&info).user_ms, 3_600_000);
    }
    #[test]
    fn identity_of_this_process_is_alive_and_a_wrong_start_is_not() {
        let me = ProcessIdentity::current();
        assert!(me.start != 0);
        assert!(me.is_alive());
        assert!(
            !ProcessIdentity {
                pid: me.pid,
                start: me.start + 1
            }
            .is_alive(),
            "same pid, other creation time: a reused id is not the owner"
        );
        assert!(
            !ProcessIdentity {
                pid: me.pid,
                start: 0
            }
            .is_alive()
        );
    }

    #[test]
    fn an_ended_process_is_not_alive_even_while_a_handle_to_it_is_held() {
        let mut child = std::process::Command::new(std::env::var("SystemRoot").map_or_else(
            |_| PathBuf::from(r"C:\Windows\System32\cmd.exe"),
            |r| PathBuf::from(r).join(r"System32\cmd.exe"),
        ))
        .args(["/d", "/c", "ping -n 30 127.66.55.42 >nul"])
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn");
        let id = ProcessIdentity::of(child.id()).expect("a running process has an identity");
        assert!(id.is_alive());
        child.kill().expect("kill");
        std::thread::sleep(Duration::from_millis(300));
        // `child` still owns a handle: the kernel object exists, but the process is over
        assert!(
            !id.is_alive(),
            "a terminated process must not count as running"
        );
        assert!(ProcessIdentity::of(child.id()).is_none());
        let _ = child.wait();
    }

    #[test]
    fn a_relative_helper_path_is_refused() {
        let s = HelperSpec::new("cmd.exe", vec![]);
        assert!(run_helper(&s, &|| false, &mut |_| {}).is_err());
    }

    #[test]
    fn stderr_tail_keeps_only_the_last_bytes() {
        let data: Vec<u8> = (0..100_000u32).map(|i| b'a' + (i % 26) as u8).collect();
        let t = read_stderr_tail(&data[..], 100);
        assert_eq!(t.len(), 100);
        assert_eq!(&t[..], &data[data.len() - 100..]);
    }
}
