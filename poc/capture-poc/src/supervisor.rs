//! Capture supervisor (Task 005, D-022): authorises ONE source, starts ONE capture worker in a kill-on-close job, watches
//! it and ends it in a controlled way. EXPERIMENTAL; not the product UI process.
//!
//! Lifecycle rules (docs/adr/0008-capture-process-isolation.md):
//! * a worker is started only for a source whose identity was verified now (process, window, PID, published generation);
//! * the supervisor first ASKS the worker to stop (`STOP`); only when it does not exit within the grace period is its job
//!   (the worker and its descendants — nothing else) terminated. The user's source application is never touched;
//! * every ending is confirmed (process exited, job empty) and its reason is kept; a second worker cannot start while one
//!   is active (process-wide guard) and nothing is ever restarted automatically;
//! * every handle (process, thread, job, pipes) is owned by RAII values that are dropped before `run_session` returns.

#![deny(unsafe_code)]

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

use mf_harness::json::Json;
use mf_harness::win::{Job, SpawnFault, SpawnMode, spawn_in_job};

use crate::identity::{self, Watch};
use crate::ipc::{self, MAX_LINE, WorkerMsg};

/// Exit code given to a worker that the supervisor terminated.
pub const KILL_EXIT_CODE: u32 = 0xDEAD_0005;

static WORKER_ACTIVE: AtomicBool = AtomicBool::new(false);

struct ActiveGuard;
impl ActiveGuard {
    fn acquire() -> Result<Self, String> {
        WORKER_ACTIVE
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| Self)
            .map_err(|_| "a capture worker is already active (limit: one)".to_string())
    }
}
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        WORKER_ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// How the source is authorised before a worker is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceCheck {
    /// Normal operation: the identity (process, window, PID, generation) is verified now.
    Verify,
    /// ONLY for integration tests of the supervisor logic with a fake worker that never touches a source. The real worker
    /// (`mf-worker`) verifies the source by itself and refuses without a generation, so this cannot start a real capture
    /// of an unverified window.
    SkippedForFakeWorkerTests,
}

/// What to run and how long to wait.
#[derive(Debug, Clone)]
pub struct SessionSpec {
    /// How the source is authorised (default: verified).
    pub source_check: SourceCheck,
    /// Path of `mf-worker.exe`.
    pub worker_exe: PathBuf,
    /// Ready file of the source (identity: HWND, PID, generation).
    pub ready_file: PathBuf,
    /// Generation the caller authorised; replaces the one in the ready file (a mismatch refuses the session).
    pub expect_generation: Option<u64>,
    /// Capture duration the worker is told to use.
    pub duration_s: f64,
    /// Report file of the worker.
    pub report: PathBuf,
    /// Further worker arguments (scheduler, logs, adapter, test faults).
    pub worker_args: Vec<String>,
    /// The caller cancels the session after this long (`STOP`).
    pub cancel_after: Option<Duration>,
    /// Session wall-clock limit enforced by the supervisor (`STOP`, reason `timeout`).
    pub timeout: Option<Duration>,
    /// Test: terminate the worker abruptly after this long without asking first.
    pub kill_after: Option<Duration>,
    /// Time the worker gets to exit after `STOP` before its job is terminated.
    pub grace: Duration,
    /// No progress for this long = the worker is unresponsive (`STOP`, then grace, then termination).
    pub stall: Duration,
    /// False only for the supervisor-crash test of the worker's own end-of-input handling: no kill-on-close job.
    pub use_job: bool,
}

impl SessionSpec {
    /// A specification with the defaults of the PoC (grace 3 s, stall 5 s, job on).
    #[must_use]
    pub fn new(worker_exe: PathBuf, ready_file: PathBuf, duration_s: f64, report: PathBuf) -> Self {
        Self {
            source_check: SourceCheck::Verify,
            worker_exe,
            ready_file,
            expect_generation: None,
            duration_s,
            report,
            worker_args: Vec::new(),
            cancel_after: None,
            timeout: None,
            kill_after: None,
            grace: Duration::from_secs(3),
            stall: Duration::from_secs(5),
            use_job: true,
        }
    }
}

/// Why the session ended (the first matching row wins; see `classify`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The worker ended by itself after the requested duration.
    NormalEnd,
    /// The caller asked to cancel and the worker ended in a controlled way.
    Cancelled,
    /// The supervisor's session limit expired and the worker ended in a controlled way.
    Timeout,
    /// The source was lost (the worker's own reason is the detail).
    SourceLost(String),
    /// The worker ended with a status the supervisor did not expect (the worker's own reason is the detail).
    WorkerEndedUnexpectedly(String),
    /// The worker could not run (initialisation, authorisation, usage).
    WorkerInitError(String),
    /// The worker disappeared without a final status (crash); the exit code is kept.
    WorkerCrashed(u32),
    /// The worker did not obey `STOP` within the grace period and its job was terminated.
    WorkerUnresponsiveTerminated(&'static str),
    /// Terminated abruptly on purpose (test).
    KilledByTest,
}

impl Reason {
    /// Stable text for reports.
    #[must_use]
    pub fn as_str(&self) -> String {
        match self {
            Self::NormalEnd => "normal_end".into(),
            Self::Cancelled => "cancelled".into(),
            Self::Timeout => "timeout".into(),
            Self::SourceLost(d) => format!("source_lost:{d}"),
            Self::WorkerEndedUnexpectedly(d) => format!("worker_ended_unexpectedly:{d}"),
            Self::WorkerInitError(d) => format!("worker_init_error:{d}"),
            Self::WorkerCrashed(c) => format!("worker_crashed:0x{c:08X}"),
            Self::WorkerUnresponsiveTerminated(w) => format!("worker_terminated_after_grace:{w}"),
            Self::KilledByTest => "killed_by_test".into(),
        }
    }
}

/// Everything known about a finished session.
#[derive(Debug, Clone)]
pub struct SessionOutcome {
    /// Why it ended.
    pub reason: Reason,
    /// PID of the worker.
    pub worker_pid: u32,
    /// Exit code of the worker process (confirmed by waiting for it).
    pub worker_exit_code: Option<u32>,
    /// Final status line of the worker, if it sent one.
    pub worker_ended: Option<(String, i64, u64)>,
    /// Last error line of the worker.
    pub worker_error: Option<String>,
    /// True when the supervisor had to terminate the job.
    pub forced_termination: bool,
    /// `STOP` was sent (and why).
    pub stop_requested: Option<&'static str>,
    /// Milliseconds from `STOP` to the confirmed exit.
    pub stop_to_exit_ms: Option<f64>,
    /// Wall time of the whole session.
    pub wall_ms: f64,
    /// Time from the worker start to its first heartbeat with progress.
    pub first_progress_ms: Option<f64>,
    /// Heartbeats received / dropped because the bounded queue was full.
    pub heartbeats: (u64, u64),
    /// Last progress counter.
    pub last_progress: u64,
    /// Processes still in the job after the end (must be 0).
    pub job_processes_left: u64,
    /// Whether the worker process was confirmed gone.
    pub exit_confirmed: bool,
    /// First bytes of the worker's standard error (panic text etc.).
    pub stderr_tail: String,
    /// Report file exists.
    pub report_present: bool,
}

impl SessionOutcome {
    /// JSON for the evidence files.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::obj([
            ("reason", Json::str(self.reason.as_str())),
            ("worker_pid", Json::UInt(u64::from(self.worker_pid))),
            (
                "worker_exit_code",
                self.worker_exit_code
                    .map_or(Json::Null, |c| Json::UInt(u64::from(c))),
            ),
            (
                "worker_exit_code_hex",
                self.worker_exit_code
                    .map_or(Json::Null, |c| Json::str(format!("0x{c:08X}"))),
            ),
            (
                "worker_ended_reason",
                self.worker_ended
                    .as_ref()
                    .map_or(Json::Null, |e| Json::str(e.0.clone())),
            ),
            (
                "worker_live_frames_at_end",
                self.worker_ended
                    .as_ref()
                    .map_or(Json::Null, |e| Json::Num(e.1 as f64)),
            ),
            (
                "worker_leased_textures_at_end",
                self.worker_ended
                    .as_ref()
                    .map_or(Json::Null, |e| Json::UInt(e.2)),
            ),
            (
                "worker_error",
                self.worker_error.clone().map_or(Json::Null, Json::Str),
            ),
            ("forced_termination", Json::Bool(self.forced_termination)),
            (
                "stop_requested",
                self.stop_requested.map_or(Json::Null, Json::str),
            ),
            ("stop_to_exit_ms", Json::opt(self.stop_to_exit_ms)),
            ("wall_ms", Json::Num(self.wall_ms)),
            ("first_progress_ms", Json::opt(self.first_progress_ms)),
            ("heartbeats_received", Json::UInt(self.heartbeats.0)),
            ("heartbeats_dropped", Json::UInt(self.heartbeats.1)),
            ("last_progress", Json::UInt(self.last_progress)),
            ("job_processes_left", Json::UInt(self.job_processes_left)),
            ("exit_confirmed", Json::Bool(self.exit_confirmed)),
            ("stderr_tail", Json::str(self.stderr_tail.clone())),
            ("report_present", Json::Bool(self.report_present)),
        ])
    }
}

/// Reads one line of at most `MAX_LINE` bytes; the rest of an over-long line is discarded. `None` at end of input.
fn read_bounded_line(r: &mut impl Read) -> Option<(String, bool)> {
    let mut line = Vec::new();
    let mut overflow = false;
    let mut b = [0u8; 1];
    loop {
        match r.read(&mut b) {
            Ok(0) | Err(_) => {
                return if line.is_empty() && !overflow {
                    None
                } else {
                    Some((String::from_utf8_lossy(&line).into_owned(), overflow))
                };
            }
            Ok(_) => {
                if b[0] == b'\n' {
                    return Some((String::from_utf8_lossy(&line).into_owned(), overflow));
                }
                if line.len() < MAX_LINE {
                    line.push(b[0]);
                } else {
                    overflow = true;
                }
            }
        }
    }
}

enum Event {
    Msg(WorkerMsg),
    Garbage,
}

fn spawn_stdout_reader(
    out: std::process::ChildStdout,
    tx: SyncSender<Event>,
    dropped_hb: std::sync::Arc<std::sync::atomic::AtomicU64>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut r = std::io::BufReader::new(out);
        while let Some((line, overflow)) = read_bounded_line(&mut r) {
            let ev = match (overflow, ipc::parse_msg(&line)) {
                (false, Some(m)) => Event::Msg(m),
                _ => Event::Garbage,
            };
            match ev {
                // heartbeats are droppable; a full queue never blocks the worker's pipe for long
                Event::Msg(WorkerMsg::Heartbeat { .. }) => {
                    if tx.try_send(ev).is_err() {
                        dropped_hb.fetch_add(1, Ordering::Relaxed);
                    }
                }
                other => {
                    let _ = tx.send(other);
                }
            }
        }
    })
}

fn spawn_stderr_reader(err: std::process::ChildStderr) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut r = err;
        let mut keep = Vec::new();
        let mut buf = [0u8; 1024];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            if keep.len() < 2048 {
                let room = 2048 - keep.len();
                keep.extend_from_slice(&buf[..n.min(room)]);
            }
        }
        String::from_utf8_lossy(&keep).replace(['\r', '\n'], " ")
    })
}

fn drain(rx: &Receiver<Event>, st: &mut State) {
    loop {
        match rx.try_recv() {
            Ok(Event::Msg(m)) => st.on_msg(m),
            Ok(Event::Garbage) => st.garbage += 1,
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => return,
        }
    }
}

#[derive(Default)]
struct State {
    started: Option<Instant>,
    hello: bool,
    hb: u64,
    progress: u64,
    progress_changed: Option<Instant>,
    first_progress_ms: Option<f64>,
    ended: Option<(String, i64, u64)>,
    error: Option<String>,
    garbage: u64,
}

impl State {
    fn on_msg(&mut self, m: WorkerMsg) {
        let now = Instant::now();
        match m {
            WorkerMsg::Hello { .. } => self.hello = true,
            WorkerMsg::Heartbeat { progress, .. } => {
                self.hb += 1;
                if progress != self.progress || self.progress_changed.is_none() {
                    self.progress = progress;
                    self.progress_changed = Some(now);
                    if progress > 0 && self.first_progress_ms.is_none() {
                        self.first_progress_ms = self
                            .started
                            .map(|s| now.duration_since(s).as_secs_f64() * 1000.0);
                    }
                }
            }
            WorkerMsg::Error(t) => self.error = Some(t),
            WorkerMsg::Ended {
                reason,
                live_frames,
                leased_textures,
            } => self.ended = Some((reason, live_frames, leased_textures)),
        }
    }
}

const LOSS_REASONS: [&str; 5] = [
    "window_gone",
    "process_exited",
    "window_pid_mismatch",
    "window_generation_mismatch",
    "source_closed_event",
];

fn classify(
    exit: Option<u32>,
    ended: Option<&(String, i64, u64)>,
    error: Option<&String>,
    stop_tag: Option<&'static str>,
    forced: Option<&'static str>,
) -> Reason {
    if forced == Some("test") {
        return Reason::KilledByTest;
    }
    if let Some(w) = forced {
        return Reason::WorkerUnresponsiveTerminated(w);
    }
    if let Some((r, _, _)) = ended {
        if exit == Some(0) {
            return match (r.as_str(), stop_tag) {
                ("duration_elapsed", _) => Reason::NormalEnd,
                (x, Some("timeout")) if x.starts_with("cancelled") => Reason::Timeout,
                (x, Some(_)) if x.starts_with("cancelled") => Reason::Cancelled,
                (x, None) if x.starts_with("cancelled") => {
                    Reason::WorkerEndedUnexpectedly(x.to_string())
                }
                (x, _) if LOSS_REASONS.contains(&x) => Reason::SourceLost(x.to_string()),
                (x, _) => Reason::WorkerEndedUnexpectedly(x.to_string()),
            };
        }
        return Reason::WorkerCrashed(exit.unwrap_or(u32::MAX));
    }
    match (exit, error) {
        (Some(2 | 64), Some(e)) => Reason::WorkerInitError(e.clone()),
        (Some(c), _) => Reason::WorkerCrashed(c),
        (None, _) => Reason::WorkerCrashed(u32::MAX),
    }
}

/// Runs ONE capture session end to end. `Err` means the session was refused before any worker was started.
#[allow(clippy::too_many_lines)] // one linear lifecycle: authorise, start, watch, stop, confirm, report
pub fn run_session(spec: &SessionSpec) -> Result<SessionOutcome, String> {
    let _guard = ActiveGuard::acquire()?;

    // 1) authorise the source NOW: the identity must hold at this moment and carry a generation
    let generation = match spec.source_check {
        SourceCheck::Verify => {
            let mut ident = identity::from_ready_file(&spec.ready_file)?;
            if let Some(g) = spec.expect_generation {
                ident.generation = Some(g);
            }
            let Some(g) = ident.generation else {
                return Err("refused: the source has no verifiable generation".into());
            };
            drop(Watch::open(ident).map_err(|e| format!("refused: {e}"))?);
            g
        }
        SourceCheck::SkippedForFakeWorkerTests => 0,
    };

    // 2) start the worker in a kill-on-close job (descendants cannot escape: created suspended, assigned, resumed)
    let job = Job::new_kill_on_close().map_err(|c| format!("job object (Win32 error {c})"))?;
    let mut cmd = Command::new(&spec.worker_exe);
    cmd.args([
        "--ready-file",
        &spec.ready_file.to_string_lossy(),
        "--duration-s",
        &format!("{}", spec.duration_s),
        "--report",
        &spec.report.to_string_lossy(),
        "--expect-generation",
        &format!("{generation:016X}"),
    ])
    .args(&spec.worker_args)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let _ = std::fs::remove_file(&spec.report);
    let t0 = Instant::now();
    let mut child = if spec.use_job {
        spawn_in_job(&job, &mut cmd, SpawnMode::SuspendedAssign, SpawnFault::None)
            .map_err(|e| format!("worker start: {e}"))?
    } else {
        cmd.spawn().map_err(|e| format!("worker start: {e}"))?
    };
    let pid = child.id();
    let mut stdin = child.stdin.take();
    let (tx, rx) = sync_channel::<Event>(256);
    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let out_thread = child
        .stdout
        .take()
        .map(|o| spawn_stdout_reader(o, tx, dropped.clone()));
    let err_thread = child.stderr.take().map(spawn_stderr_reader);

    // 3) watch it
    let mut st = State {
        started: Some(t0),
        ..State::default()
    };
    let mut stop: Option<(Instant, &'static str)> = None;
    let mut forced: Option<&'static str> = None;
    let mut forced_at: Option<Instant> = None;
    let status = loop {
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(Event::Msg(m)) => st.on_msg(m),
            Ok(Event::Garbage) => st.garbage += 1,
            Err(_) => {}
        }
        drain(&rx, &mut st);
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(_) => break None,
        }
        let el = t0.elapsed();
        if forced.is_none() && spec.kill_after.is_some_and(|k| el >= k) {
            forced = Some("test");
            forced_at = Some(Instant::now());
            terminate(&job, &mut child, spec.use_job);
            continue;
        }
        match stop {
            None => {
                let why = if spec.cancel_after.is_some_and(|c| el >= c) {
                    Some("cancelled")
                } else if spec.timeout.is_some_and(|t| el >= t) {
                    Some("timeout")
                } else if st
                    .progress_changed
                    .is_some_and(|c| c.elapsed() >= spec.stall)
                {
                    Some("unresponsive")
                } else if !st.hello && el >= Duration::from_secs(15) {
                    Some("no_hello")
                } else {
                    None
                };
                if let Some(w) = why {
                    // closing stdin would also work, but an explicit STOP keeps "cancel" and "supervisor lost" apart
                    if let Some(s) = stdin.as_mut() {
                        use std::io::Write;
                        let _ = s.write_all(b"STOP\n");
                        let _ = s.flush();
                    }
                    stop = Some((Instant::now(), w));
                }
            }
            Some((at, why)) => {
                if forced.is_none() && at.elapsed() >= spec.grace {
                    forced = Some(match why {
                        "unresponsive" => "unresponsive",
                        "no_hello" => "no_hello",
                        _ => "stop_not_obeyed",
                    });
                    forced_at = Some(Instant::now());
                    terminate(&job, &mut child, spec.use_job);
                }
            }
        }
        if let Some(f) = forced_at
            && f.elapsed() > Duration::from_secs(10)
        {
            break None; // termination could not be confirmed: reported below as unconfirmed
        }
    };
    let exit_confirmed = status.is_some();
    let exit_code = status.and_then(|s| s.code()).map(|c| c as u32);
    let stop_to_exit_ms = stop.map(|(at, _)| at.elapsed().as_secs_f64() * 1000.0);

    // 4) release everything this session owns, then collect the last events
    drop(stdin);
    if let Some(t) = out_thread {
        let _ = t.join(); // the pipe is closed once the worker is gone
    }
    drain(&rx, &mut st);
    let stderr_tail = err_thread
        .map(|t| t.join().unwrap_or_default())
        .unwrap_or_default();
    let job_left = job
        .process_ids(16)
        .map_or(u64::MAX, |(ids, _)| ids.len() as u64);
    if job_left != 0 && job_left != u64::MAX {
        job.terminate(KILL_EXIT_CODE);
    }
    let reason = classify(
        exit_code,
        st.ended.as_ref(),
        st.error.as_ref(),
        stop.map(|(_, w)| w),
        forced,
    );
    let outcome = SessionOutcome {
        reason,
        worker_pid: pid,
        worker_exit_code: exit_code,
        worker_ended: st.ended.clone(),
        worker_error: st.error.clone(),
        forced_termination: forced.is_some(),
        stop_requested: stop.map(|(_, w)| w),
        stop_to_exit_ms,
        wall_ms: t0.elapsed().as_secs_f64() * 1000.0,
        first_progress_ms: st.first_progress_ms,
        heartbeats: (st.hb, dropped.load(Ordering::Relaxed)),
        last_progress: st.progress,
        job_processes_left: if spec.use_job { job_left } else { 0 },
        exit_confirmed,
        stderr_tail,
        report_present: spec.report.exists(),
    };
    drop(child);
    drop(job);
    Ok(outcome)
}

fn terminate(job: &Job, child: &mut std::process::Child, use_job: bool) {
    if use_job {
        job.terminate(KILL_EXIT_CODE);
    } else {
        let _ = child.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ended(r: &str) -> Option<(String, i64, u64)> {
        Some((r.to_string(), 0, 0))
    }

    #[test]
    fn classification_covers_every_ending() {
        let c = |exit, e: Option<(String, i64, u64)>, err: Option<&str>, stop, forced| {
            classify(
                exit,
                e.as_ref(),
                err.map(str::to_string).as_ref(),
                stop,
                forced,
            )
        };
        assert_eq!(
            c(Some(0), ended("duration_elapsed"), None, None, None),
            Reason::NormalEnd
        );
        assert_eq!(
            c(Some(0), ended("cancelled"), None, Some("cancelled"), None),
            Reason::Cancelled
        );
        assert_eq!(
            c(Some(0), ended("cancelled"), None, Some("timeout"), None),
            Reason::Timeout
        );
        assert_eq!(
            c(Some(0), ended("window_gone"), None, None, None),
            Reason::SourceLost("window_gone".into())
        );
        assert_eq!(
            c(
                Some(0),
                ended("process_exited"),
                None,
                Some("cancelled"),
                None
            ),
            Reason::SourceLost("process_exited".into())
        );
        // cancelled without anyone asking (e.g. a console Ctrl+C reached the worker) is NOT a clean cancel
        assert_eq!(
            c(Some(0), ended("cancelled"), None, None, None),
            Reason::WorkerEndedUnexpectedly("cancelled".into())
        );
        assert_eq!(
            c(Some(2), None, Some("device"), None, None),
            Reason::WorkerInitError("device".into())
        );
        assert_eq!(
            c(Some(0xC000_0409), None, None, None, None),
            Reason::WorkerCrashed(0xC000_0409)
        );
        assert_eq!(
            c(
                Some(KILL_EXIT_CODE),
                None,
                None,
                Some("cancelled"),
                Some("stop_not_obeyed")
            ),
            Reason::WorkerUnresponsiveTerminated("stop_not_obeyed")
        );
        assert_eq!(
            c(Some(KILL_EXIT_CODE), None, None, None, Some("test")),
            Reason::KilledByTest
        );
        // a worker that reported ENDED but exits non-zero is a crash, not a normal end
        assert_eq!(
            c(Some(1), ended("duration_elapsed"), None, None, None),
            Reason::WorkerCrashed(1)
        );
    }

    #[test]
    fn bounded_line_reader_cuts_long_lines_and_flags_them() {
        let mut data = b"short\n".to_vec();
        data.extend(std::iter::repeat_n(b'x', MAX_LINE * 3));
        data.extend_from_slice(b"\nnext\n");
        let mut r = std::io::Cursor::new(data);
        assert_eq!(read_bounded_line(&mut r), Some(("short".into(), false)));
        let (l, over) = read_bounded_line(&mut r).unwrap_or_default();
        assert!(over && l.len() == MAX_LINE);
        assert_eq!(read_bounded_line(&mut r), Some(("next".into(), false)));
        assert_eq!(read_bounded_line(&mut r), None);
    }

    #[test]
    fn only_one_worker_can_be_active() {
        let a = ActiveGuard::acquire();
        assert!(a.is_ok());
        assert!(ActiveGuard::acquire().is_err(), "the limit is one worker");
        drop(a);
        assert!(ActiveGuard::acquire().is_ok());
    }

    #[test]
    fn progress_tracking_notes_stalls_and_first_progress() {
        let mut s = State {
            started: Some(Instant::now()),
            ..State::default()
        };
        s.on_msg(WorkerMsg::Heartbeat {
            progress: 0,
            elapsed_ms: 10,
        });
        assert!(s.first_progress_ms.is_none());
        s.on_msg(WorkerMsg::Heartbeat {
            progress: 5,
            elapsed_ms: 260,
        });
        assert!(s.first_progress_ms.is_some());
        let t = s.progress_changed;
        s.on_msg(WorkerMsg::Heartbeat {
            progress: 5,
            elapsed_ms: 510,
        });
        assert_eq!(
            s.progress_changed, t,
            "an unchanged counter is not progress"
        );
    }
}
