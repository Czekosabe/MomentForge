//! Supervisor lifecycle tests with a FAKE worker (Task 005): no source, no window, no GPU. They cover every ending of the
//! protocol: normal end, cancel, timeout, source lost, crash, init error, hung worker, a worker that ignores `STOP`,
//! descendants of the worker, protocol garbage and the one-worker limit. Every test bounds its own time and the job
//! guarantees that nothing outlives it.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use capture_poc::supervisor::{Reason, SessionOutcome, SessionSpec, SourceCheck, run_session};

/// `run_session` allows one active worker per process; the tests of this file take turns.
static SERIAL: Mutex<()> = Mutex::new(());

fn fake_worker() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-worker"));
    assert!(p.exists(), "fake worker not built: {}", p.display());
    p
}

fn spec(mode: &str, duration_s: f64) -> SessionSpec {
    let mut s = SessionSpec::new(
        fake_worker(),
        PathBuf::from("unused.txt"),
        duration_s,
        PathBuf::from("unused-report.json"),
    );
    s.source_check = SourceCheck::SkippedForFakeWorkerTests;
    s.worker_args = vec!["--fake".into(), mode.into()];
    s.grace = Duration::from_millis(800);
    s.stall = Duration::from_millis(1500);
    s
}

fn run(s: &SessionSpec) -> (SessionOutcome, f64) {
    let _g = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let t = Instant::now();
    let o = run_session(s).expect("session");
    (o, t.elapsed().as_secs_f64())
}

fn alive(pid: u32) -> bool {
    mf_harness::win::process_snapshot()
        .map(|v| v.iter().any(|p| p.pid == pid))
        .unwrap_or(false)
}

#[test]
fn normal_end() {
    let (o, wall) = run(&spec("normal", 1.0));
    assert_eq!(o.reason, Reason::NormalEnd, "{o:?}");
    assert_eq!(o.worker_exit_code, Some(0));
    assert!(o.exit_confirmed && !o.forced_termination && o.job_processes_left == 0);
    assert!(o.heartbeats.0 >= 3 && o.first_progress_ms.is_some());
    assert!(wall < 6.0, "{wall}");
    assert!(!alive(o.worker_pid));
}

#[test]
fn cancel_is_controlled_and_fast() {
    let mut s = spec("normal", 30.0);
    s.cancel_after = Some(Duration::from_millis(500));
    let (o, wall) = run(&s);
    assert_eq!(o.reason, Reason::Cancelled, "{o:?}");
    assert!(
        !o.forced_termination,
        "a cooperative worker must not be killed"
    );
    assert!(o.stop_to_exit_ms.is_some_and(|m| m < 700.0), "{o:?}");
    assert!(wall < 5.0, "{wall}");
}

#[test]
fn timeout_is_a_controlled_stop_with_its_own_reason() {
    let mut s = spec("normal", 30.0);
    s.timeout = Some(Duration::from_millis(600));
    let (o, _) = run(&s);
    assert_eq!(o.reason, Reason::Timeout, "{o:?}");
    assert!(!o.forced_termination);
}

#[test]
fn lost_source_ends_the_session_and_is_not_restarted() {
    let (o, wall) = run(&spec("lose-source", 30.0));
    assert_eq!(o.reason, Reason::SourceLost("window_gone".into()), "{o:?}");
    assert!(wall < 5.0, "{wall}");
    assert!(!alive(o.worker_pid), "nothing is restarted or left");
}

#[test]
fn worker_crash_is_reported_with_its_exit_code() {
    let (o, _) = run(&spec("crash", 30.0));
    assert!(
        matches!(o.reason, Reason::WorkerCrashed(c) if c != 0),
        "{o:?}"
    );
    assert!(o.exit_confirmed && !o.forced_termination);
    assert!(o.worker_ended.is_none());
}

#[test]
fn initialisation_error_is_reported() {
    let (o, _) = run(&spec("init-error", 30.0));
    assert!(
        matches!(&o.reason, Reason::WorkerInitError(t) if t.contains("injected")),
        "{o:?}"
    );
    assert_eq!(o.worker_exit_code, Some(2));
}

#[test]
fn hung_worker_is_stopped_then_terminated_after_the_grace_period() {
    let (o, wall) = run(&spec("hang", 30.0));
    assert!(
        matches!(o.reason, Reason::WorkerUnresponsiveTerminated(_)),
        "{o:?}"
    );
    assert!(o.forced_termination && o.exit_confirmed);
    assert_eq!(o.stop_requested, Some("unresponsive"));
    assert_eq!(o.job_processes_left, 0);
    assert!(wall < 8.0, "stall 1.5 s + grace 0.8 s + slack, got {wall}");
    assert!(!alive(o.worker_pid));
}

#[test]
fn worker_that_ignores_stop_is_terminated_after_grace() {
    let mut s = spec("ignore-stop", 30.0);
    s.cancel_after = Some(Duration::from_millis(600));
    s.stall = Duration::from_secs(60); // keep the unresponsive detector out of this case
    let (o, wall) = run(&s);
    assert!(
        matches!(
            o.reason,
            Reason::WorkerUnresponsiveTerminated("stop_not_obeyed")
        ),
        "{o:?}"
    );
    assert!(o.forced_termination && wall < 6.0, "{wall}");
}

#[test]
fn abrupt_kill_without_asking_is_reported_as_a_test_kill() {
    let mut s = spec("normal", 30.0);
    s.kill_after = Some(Duration::from_millis(500));
    let (o, _) = run(&s);
    assert_eq!(o.reason, Reason::KilledByTest, "{o:?}");
    assert!(o.stop_requested.is_none() && o.exit_confirmed);
}

#[test]
fn descendants_of_the_worker_die_with_its_job_and_nothing_else_is_touched() {
    let dir = std::env::temp_dir().join(format!("mf-task005-child-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let pid_file = dir.join("child.pid");
    let mut s = spec("spawn-child", 30.0);
    s.worker_args.extend([
        "--child-pid-file".into(),
        pid_file.to_string_lossy().into_owned(),
    ]);
    s.kill_after = Some(Duration::from_millis(1200));
    let (o, _) = run(&s);
    let child_pid: u32 = std::fs::read_to_string(&pid_file)
        .expect("pid file")
        .trim()
        .parse()
        .expect("pid");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(o.job_processes_left, 0, "{o:?}");
    assert!(!alive(child_pid), "the descendant must not outlive the job");
    assert!(!alive(o.worker_pid));
    // cleanup of the directory this test created (only that directory)
    let _ = std::fs::remove_file(&pid_file);
    let _ = std::fs::remove_dir(&dir);
}

#[test]
fn protocol_garbage_and_oversized_lines_do_not_disturb_the_supervisor() {
    let (o, _) = run(&spec("garbage", 1.0));
    assert_eq!(o.reason, Reason::NormalEnd, "{o:?}");
}

#[test]
fn only_one_worker_can_run_at_a_time() {
    let _g = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let s = spec("normal", 2.0);
    let first = std::thread::spawn({
        let s = s.clone();
        move || run_session(&s)
    });
    std::thread::sleep(Duration::from_millis(500));
    let second = run_session(&s);
    assert!(
        second.is_err(),
        "a second worker must be refused while one is active"
    );
    assert!(first.join().expect("join").is_ok());
}

#[test]
fn the_default_specification_verifies_the_source() {
    let s = SessionSpec::new("w.exe".into(), "r.txt".into(), 1.0, "o.json".into());
    assert_eq!(s.source_check, SourceCheck::Verify);
    assert!(s.use_job);
    // a missing ready file is refused before any worker could be started
    let _g = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert!(run_session(&s).is_err());
}
