//! P01-0R process-management tests (task §4). Acceptance criteria — written BEFORE the first run:
//!
//! * PC1 (20 repetitions, default `SuspendedAssign` mode): a target tree that creates children IMMEDIATELY after it
//!   starts (depth 2, fan-out 2 = 7 processes, each with a 6 s emergency deadline) is monitored for 1 s. In **every**
//!   repetition: all 7 marker files exist (the whole tree really ran) and, after the harness exits, **0** of those
//!   PIDs are alive. Criterion: 20/20 repetitions, 0 survivors in total.
//! * PC2 (informative, 20 repetitions, `LegacyAssignAfter` = the P01-0 behaviour): the number of repetitions in which at
//!   least one process escaped the job is REPORTED (stderr); there is no assertion on a count because a race may or
//!   may not trigger — its purpose is to show whether the test can detect the defect. Survivors have their own 6 s
//!   deadline and are waited out; nothing is killed from outside.
//! * PC3/PC4: an injected assignment / resume failure ends the run with exit code 3 and the child **never ran**
//!   (no marker file) and no process is left.
//! * PC5: a non-existent program ends with exit code 3.
//! * PC6: cancellation (cancel file) of a running tree: exit 10, whole tree dead.
//! * PC7: abrupt termination of the harness itself (TerminateProcess): the whole tree is dead within 3 s (kill on job close).
//! * PC8: processes not started by the harness are untouched by all of the above.
//! * PC9: monitor mode (`--pid`) never terminates the monitored process (see also tests/e2e.rs).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use mf_harness::win::{ProbeError, ProcessProbe};

const HARNESS: &str = env!("CARGO_BIN_EXE_mf-harness");
const TARGET: &str = env!("CARGO_BIN_EXE_mf-target");

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let p = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("pc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("pids")).expect("scratch");
        Scratch(p)
    }
    fn out(&self) -> String {
        self.0.join("out").to_string_lossy().into_owned()
    }
    fn pid_dir(&self) -> PathBuf {
        self.0.join("pids")
    }
    fn pids(&self) -> Vec<u32> {
        std::fs::read_dir(self.pid_dir())
            .expect("pid dir")
            .filter_map(Result::ok)
            .filter_map(|e| {
                e.path()
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.parse().ok())
            })
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn is_dead(pid: u32) -> bool {
    match ProcessProbe::open(pid) {
        Err(ProbeError::NotFound) => true,
        Ok(p) => p.exit_status().is_some(),
        Err(_) => false,
    }
}

/// A process identity: Windows reuses process ids quickly, so `pid` alone does not identify a process that was observed some seconds ago.
/// `(pid, creation time)` does (the same rule the harness records, `ProcessProbe::start_filetime`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ident {
    pid: u32,
    start: u64,
}

/// The identity of `pid` if that process is running now, `None` if it is gone.
fn alive_identity(pid: u32) -> Option<Ident> {
    match ProcessProbe::open(pid) {
        Err(ProbeError::NotFound) => None,
        Ok(p) => p.exit_status().is_none().then(|| Ident {
            pid,
            start: p.start_filetime(),
        }),
        Err(_) => ProcessProbe::open(pid).ok().map(|p| Ident {
            pid,
            start: p.start_filetime(),
        }),
    }
}

/// Is the very process `id` still running? A different process that has taken over the same pid (creation time differs) is NOT the observed one:
/// it is counted in `reused` and reported as dead for this question. (Cause of the Q-10 flake: the final check asked about pids observed many seconds
/// earlier, and under load Windows had handed such a pid to an unrelated process.)
fn same_process_alive(id: Ident, reused: &mut Vec<(Ident, u64)>) -> bool {
    match ProcessProbe::open(id.pid) {
        Err(ProbeError::NotFound) => false,
        Ok(p) => {
            if p.start_filetime() != id.start {
                reused.push((id, p.start_filetime()));
                false
            } else {
                p.exit_status().is_none()
            }
        }
        Err(_) => true,
    }
}

/// Waits until none of the observed processes (by identity) is running; returns the survivors. `reused` collects pids taken over by other processes.
fn wait_identities_dead(
    ids: &[Ident],
    within: Duration,
    reused: &mut Vec<(Ident, u64)>,
) -> Vec<Ident> {
    let t0 = Instant::now();
    loop {
        let alive: Vec<Ident> = ids
            .iter()
            .copied()
            .filter(|i| same_process_alive(*i, reused))
            .collect();
        if alive.is_empty() || t0.elapsed() > within {
            return alive;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_all_dead(pids: &[u32], within: Duration) -> Vec<u32> {
    let t0 = Instant::now();
    loop {
        let alive: Vec<u32> = pids.iter().copied().filter(|p| !is_dead(*p)).collect();
        if alive.is_empty() || t0.elapsed() > within {
            return alive;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn run_tree(s: &Scratch, extra: &[&str], duration: &str) -> (i32, String) {
    let pid_dir = s.pid_dir().to_string_lossy().into_owned();
    let out = s.out();
    let mut a: Vec<&str> = vec![
        "run",
        "--label",
        "pc",
        "--interval-ms",
        "50",
        "--duration-s",
        duration,
        "--warmup-s",
        "0",
        "--threads-interval-ms",
        "0",
        "--out",
        &out,
    ];
    a.extend_from_slice(extra);
    a.extend([
        "--",
        TARGET,
        "spawn-tree",
        "--depth",
        "2",
        "--fanout",
        "2",
        "--duration-s",
        "6",
        "--pid-dir",
        &pid_dir,
    ]);
    // The harness output goes to FILES, not to pipes: `Command::output()` waits until every holder of the pipe handles has closed them, and a
    // process that escaped the job inherits them, so the call would return only when the escapees exit (about their whole lifetime) and a check made
    // afterwards could never see them alive reliably (the L-62 flake). With files the call returns when the harness itself has ended.
    let err_path = s.0.join("harness.stderr.txt");
    let status = Command::new(HARNESS)
        .args(&a)
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(s.0.join("harness.stdout.txt")).expect("stdout file"))
        .stderr(std::fs::File::create(&err_path).expect("stderr file"))
        .status()
        .expect("spawn harness");
    (
        status.code().unwrap_or(-1),
        std::fs::read_to_string(&err_path).unwrap_or_default(),
    )
}

#[test]
fn pc1_default_mode_leaves_no_process_in_20_repetitions() {
    let mut survivors_total = 0;
    for rep in 0..20 {
        let s = Scratch::new(&format!("pc1-{rep}"));
        let (code, err) = run_tree(&s, &[], "1");
        assert_eq!(code, 0, "rep {rep}: {err}");
        let pids = s.pids();
        assert_eq!(
            pids.len(),
            7,
            "rep {rep}: the whole tree (7 processes) must have run, markers: {pids:?}"
        );
        let alive = wait_all_dead(&pids, Duration::from_secs(3));
        survivors_total += alive.len();
        assert!(
            alive.is_empty(),
            "rep {rep}: processes survived the harness: {alive:?}"
        );
    }
    assert_eq!(survivors_total, 0);
}

#[test]
fn pc2_legacy_mode_experiment_reports_escapes_and_waits_them_out() {
    let mut reps_with_escape = 0;
    let mut escaped_total = 0;
    let mut all_pids = Vec::new();
    for rep in 0..20 {
        let s = Scratch::new(&format!("pc2-{rep}"));
        let (code, err) = run_tree(&s, &["--spawn-mode", "legacy"], "1");
        assert_eq!(code, 0, "rep {rep}: {err}");
        let pids = s.pids();
        std::thread::sleep(Duration::from_millis(100));
        let alive: Vec<u32> = pids.iter().copied().filter(|p| !is_dead(*p)).collect();
        if !alive.is_empty() {
            reps_with_escape += 1;
            escaped_total += alive.len();
        }
        all_pids.extend(alive);
    }
    eprintln!(
        "PC2 legacy mode: {reps_with_escape}/20 repetitions had processes outside the job ({escaped_total} processes escaped in total)"
    );
    // The escapees carry their own 6 s deadline; wait for them instead of killing anything from outside.
    let still = wait_all_dead(&all_pids, Duration::from_secs(9));
    assert!(
        still.is_empty(),
        "escaped test processes did not stop by their own deadline: {still:?}"
    );
}

#[test]
fn pc3_pc4_injected_faults_never_run_the_child_and_leave_nothing() {
    for fault in ["assign", "resume"] {
        let s = Scratch::new(&format!("pc34-{fault}"));
        let (code, err) = run_tree(&s, &["--inject-fault", fault], "2");
        assert_eq!(code, 3, "{fault}: {err}");
        assert!(
            err.contains("not run") || err.contains("terminated"),
            "{fault}: {err}"
        );
        assert!(
            s.pids().is_empty(),
            "{fault}: the child must never have executed (no marker file)"
        );
        assert!(
            !Path::new(&s.out()).exists()
                || std::fs::read_dir(s.out()).map(|d| d.count()).unwrap_or(0) == 0,
            "no output may remain after a failed start"
        );
    }
}

#[test]
fn pc5_nonexistent_program_is_a_start_error() {
    let s = Scratch::new("pc5");
    let out = Command::new(HARNESS)
        .args([
            "run",
            "--out",
            &s.out(),
            "--duration-s",
            "2",
            "--",
            r"Z:\no\such\program.exe",
        ])
        .output()
        .expect("spawn");
    assert_eq!(
        out.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn pc6_cancel_stops_the_whole_tree() {
    let s = Scratch::new("pc6");
    let cancel = s.0.join("cancel.flag");
    let pid_dir = s.pid_dir().to_string_lossy().into_owned();
    let out = s.out();
    let mut h = Command::new(HARNESS)
        .args([
            "run",
            "--label",
            "pc6",
            "--interval-ms",
            "50",
            "--duration-s",
            "60",
            "--warmup-s",
            "0",
            "--threads-interval-ms",
            "0",
            "--out",
            &out,
            "--cancel-file",
            cancel.to_str().unwrap_or(""),
            "--",
            TARGET,
            "spawn-tree",
            "--depth",
            "2",
            "--fanout",
            "2",
            "--duration-s",
            "20",
            "--pid-dir",
            &pid_dir,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn harness");
    // cancel only after the whole tree exists (an event, not a guessed delay): a loaded machine may need longer than 1.5 s to start 7 processes
    let t_tree = Instant::now();
    while s.pids().len() < 7 && t_tree.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(25));
    }
    std::fs::write(&cancel, b"x").expect("cancel file");
    let t0 = Instant::now();
    let status = loop {
        if let Some(st) = h.try_wait().expect("wait") {
            break st;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "harness did not stop after cancel"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(10));
    let pids = s.pids();
    assert_eq!(pids.len(), 7, "{pids:?}");
    assert!(
        wait_all_dead(&pids, Duration::from_secs(3)).is_empty(),
        "tree survived the cancellation"
    );
}

#[test]
fn pc7_killing_the_harness_itself_kills_the_tree_and_pc8_spares_unrelated_processes() {
    // PC8 bystander: an independent test process (own 60 s deadline), not started through the harness.
    let mut bystander = Command::new(TARGET)
        .args(["idle", "--duration-s", "60"])
        .stdin(Stdio::null())
        .spawn()
        .expect("bystander");
    let s = Scratch::new("pc7");
    let pid_dir = s.pid_dir().to_string_lossy().into_owned();
    let out = s.out();
    let mut h = Command::new(HARNESS)
        .args([
            "run",
            "--label",
            "pc7",
            "--interval-ms",
            "50",
            "--duration-s",
            "60",
            "--warmup-s",
            "0",
            "--threads-interval-ms",
            "0",
            "--out",
            &out,
            "--",
            TARGET,
            "spawn-tree",
            "--depth",
            "2",
            "--fanout",
            "2",
            "--duration-s",
            "30",
            "--pid-dir",
            &pid_dir,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn harness");
    let t0 = Instant::now();
    while s.pids().len() < 7 && t0.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let pids = s.pids();
    assert_eq!(pids.len(), 7, "tree did not start: {pids:?}");
    h.kill().expect("terminate the harness abruptly");
    let _ = h.wait();
    let alive = wait_all_dead(&pids, Duration::from_secs(3));
    assert!(
        alive.is_empty(),
        "tree survived the abrupt end of the harness: {alive:?}"
    );
    assert!(
        bystander.try_wait().expect("bystander state").is_none(),
        "an unrelated process was terminated"
    );
    bystander.kill().expect("stop bystander");
    let _ = bystander.wait();
}

#[test]
fn pc2b_deterministic_race_proves_detection_power_and_the_fix() {
    // `--inject-fault delay-assign` waits 300 ms between process creation and job assignment.
    // Legacy mode: the children created in that window escape the job -> the test MUST see survivors (detection power).
    // Default mode: the process is suspended during the delay -> 0 survivors.
    let mut legacy_reps_with_escape = 0;
    let mut legacy_ids: Vec<Ident> = Vec::new();
    for rep in 0..5 {
        let s = Scratch::new(&format!("pc2b-l-{rep}"));
        let (code, err) = run_tree(
            &s,
            &["--spawn-mode", "legacy", "--inject-fault", "delay-assign"],
            "1",
        );
        assert_eq!(code, 0, "{err}");
        let alive: Vec<Ident> = s.pids().into_iter().filter_map(alive_identity).collect();
        if !alive.is_empty() {
            legacy_reps_with_escape += 1;
        }
        legacy_ids.extend(alive);
    }
    eprintln!(
        "PC2b legacy + 300 ms assignment delay: {legacy_reps_with_escape}/5 repetitions had escapees"
    );
    assert!(
        legacy_reps_with_escape >= 1,
        "the test must be able to see the defect (it saw none)"
    );
    for rep in 0..5 {
        let s = Scratch::new(&format!("pc2b-s-{rep}"));
        let (code, err) = run_tree(&s, &["--inject-fault", "delay-assign"], "1");
        assert_eq!(code, 0, "{err}");
        let pids = s.pids();
        assert_eq!(pids.len(), 7, "{pids:?}");
        assert!(
            wait_all_dead(&pids, Duration::from_secs(3)).is_empty(),
            "default mode must keep the whole tree in the job even with a delayed assignment"
        );
    }
    let mut reused = Vec::new();
    let still = wait_identities_dead(&legacy_ids, Duration::from_secs(9), &mut reused);
    if !reused.is_empty() {
        eprintln!(
            "PC2b: {} observed pid(s) were taken over by other processes before the final check (not survivors): {reused:?}",
            reused.len()
        );
    }
    assert!(
        still.is_empty(),
        "legacy escapees did not stop by their own deadline: {still:?}"
    );
}

#[test]
fn pc2c_pid_reuse_is_not_mistaken_for_a_survivor() {
    // Regression of the real cause of the Q-10 flake, deterministic: the identity of a RUNNING process (this test process) is recorded with a
    // creation time that does not match -> the same pid now belongs to "another" process -> it must not be counted as the observed survivor.
    let me = std::process::id();
    let real = alive_identity(me).expect("this process is running");
    assert_eq!(real.pid, me);
    let mut reused = Vec::new();
    assert!(
        same_process_alive(real, &mut reused),
        "the same process must be seen as alive"
    );
    assert!(reused.is_empty());
    let impostor = Ident {
        pid: me,
        start: real.start.wrapping_add(10_000_000),
    };
    assert!(
        !same_process_alive(impostor, &mut reused),
        "a different creation time means a different process"
    );
    assert_eq!(reused.len(), 1, "the takeover must be reported");
    // a child that has really ended: gone by identity as well
    let mut child = Command::new(TARGET)
        .arg("idle")
        .arg("--duration-s")
        .arg("1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("child");
    let id = alive_identity(child.id());
    let _ = child.wait();
    if let Some(id) = id {
        let mut r = Vec::new();
        assert!(
            wait_identities_dead(&[id], Duration::from_secs(5), &mut r).is_empty(),
            "an ended child must be seen as dead"
        );
    }
}
