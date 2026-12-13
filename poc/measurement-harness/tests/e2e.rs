//! End-to-end tests with the real `mf-harness` and `mf-target` binaries (H06, H07, H08 and supporting checks).
//! All runs are short (seconds), sequentially bounded by timeouts, and write only under `CARGO_TARGET_TMPDIR`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use mf_harness::win::{self, ProbeError, ProcessProbe};

const HARNESS: &str = env!("CARGO_BIN_EXE_mf-harness");
const TARGET: &str = env!("CARGO_BIN_EXE_mf-target");

/// Unique scratch directory under target/tmp, removed on drop (only this test's own directory).
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let p =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create scratch dir");
        Scratch(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
    /// The single run directory created by the harness inside this scratch dir.
    fn run_dir(&self) -> PathBuf {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&self.0)
            .expect("list scratch dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        assert_eq!(
            dirs.len(),
            1,
            "expected exactly one run dir in {:?}: {dirs:?}",
            self.0
        );
        dirs.remove(0)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn harness(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(HARNESS)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("spawn mf-harness");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name))
        .unwrap_or_else(|e| panic!("cannot read {name} in {dir:?}: {e}"))
}

fn csv_rows(dir: &Path) -> usize {
    read(dir, "samples.csv").lines().count().saturating_sub(1)
}

fn meta_pid(dir: &Path) -> u32 {
    let meta = read(dir, "meta.json");
    let after = meta.split("\"pid\": ").nth(1).expect("pid in meta.json");
    after
        .split([',', '\n'])
        .next()
        .expect("pid value")
        .trim()
        .parse()
        .expect("numeric pid")
}

fn assert_dead(pid: u32) {
    match ProcessProbe::open(pid) {
        Err(ProbeError::NotFound) => {}
        Ok(p) => assert!(p.exit_status().is_some(), "process {pid} is still running"),
        Err(e) => panic!("unexpected probe error for {pid}: {e}"),
    }
}

fn common<'a>(out: &'a str, label: &'a str, extra: &'a [&'a str]) -> Vec<&'a str> {
    let mut v = vec![
        "run",
        "--label",
        label,
        "--interval-ms",
        "100",
        "--warmup-s",
        "0",
        "--out",
        out,
    ];
    v.extend_from_slice(extra);
    v
}

#[test]
fn h06_normal_exit_of_target_is_recorded_and_data_kept() {
    let s = Scratch::new("h06n");
    let out = s.path().to_str().unwrap();
    let mut a = common(out, "h06n", &["--duration-s", "20", "--"]);
    a.extend([
        TARGET,
        "exit",
        "--after-s",
        "1",
        "--code",
        "0",
        "--duration-s",
        "10",
    ]);
    let (code, stdout, stderr) = harness(&a);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let dir = s.run_dir();
    let summary = read(&dir, "summary.json");
    assert!(
        summary.contains("\"ended_reason\": \"target_exited\""),
        "{summary}"
    );
    assert!(summary.contains("\"target_exit_code\": 0"), "{summary}");
    assert!(csv_rows(&dir) >= 3, "rows={}", csv_rows(&dir));
    assert_dead(meta_pid(&dir));
}

#[test]
fn h06_unexpected_termination_is_detected_and_data_kept() {
    let s = Scratch::new("h06c");
    let out = s.path().to_str().unwrap();
    let mut a = common(out, "h06c", &["--duration-s", "20", "--"]);
    a.extend([TARGET, "crash", "--after-s", "1", "--duration-s", "10"]);
    let (code, stdout, stderr) = harness(&a);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let dir = s.run_dir();
    let summary = read(&dir, "summary.json");
    assert!(
        summary.contains("\"ended_reason\": \"target_exited\""),
        "{summary}"
    );
    assert!(
        !summary.contains("\"target_exit_code\": 0,"),
        "abnormal exit must not look like success: {summary}"
    );
    assert!(
        !summary.contains("\"target_exit_code\": null"),
        "exit code must be captured: {summary}"
    );
    assert!(
        csv_rows(&dir) >= 3,
        "samples recorded before the crash must be preserved"
    );
    assert_dead(meta_pid(&dir));
}

#[test]
fn h07_invalid_inputs_are_rejected_without_panic() {
    let s = Scratch::new("h07");
    let out = s.path().to_str().unwrap();
    // nonexistent PID (never valid), PID 0
    for pid in ["4294967292", "0"] {
        let (code, _, err) = harness(&["monitor", "--pid", pid, "--out", out, "--duration-s", "2"]);
        assert_eq!(code, 3, "pid {pid}: {err}");
        assert!(err.contains("not found"), "{err}");
    }
    // invalid interval / duration / label / warm-up
    for bad in [
        ["--interval-ms", "10"],
        ["--interval-ms", "0"],
        ["--interval-ms", "abc"],
        ["--duration-s", "5000"],
        ["--duration-s", "0"],
        ["--warmup-s", "-5"],
        ["--label", "bad label"],
    ] {
        let mut a = vec!["monitor", "--pid", "4", "--out", out];
        a.extend(bad);
        let (code, _, err) = harness(&a);
        assert_eq!(code, 2, "{bad:?}: {err}");
    }
    let (code, _, _) = harness(&["monitor", "--pid", "notanumber"]);
    assert_eq!(code, 2);
    // nothing may have been created by rejected runs
    assert_eq!(
        std::fs::read_dir(s.path()).unwrap().count(),
        0,
        "rejected runs must not leave output behind"
    );
}

#[test]
fn h07_unwritable_output_location_is_an_output_error() {
    let s = Scratch::new("h07w");
    let file_as_dir = s.path().join("iam-a-file");
    std::fs::write(&file_as_dir, b"x").unwrap();
    let mut a = common(
        file_as_dir.to_str().unwrap(),
        "h07w",
        &["--duration-s", "5", "--"],
    );
    a.extend([TARGET, "idle", "--duration-s", "5"]);
    let (code, _, err) = harness(&a);
    assert_eq!(code, 4, "{err}");
    assert!(err.contains("cannot create output directory"), "{err}");
    // no test target may be left behind: the output error happens before spawning
    assert!(
        std::fs::read(&file_as_dir).unwrap() == b"x",
        "the pre-existing file must be untouched"
    );
}

#[test]
fn h07_unavailable_gpu_data_is_reported_not_zeroed() {
    let s = Scratch::new("h07g");
    let out = s.path().to_str().unwrap();
    let mut a = common(out, "h07g", &["--duration-s", "3", "--gpu", "--"]);
    a.extend([TARGET, "idle", "--duration-s", "3"]);
    let (code, stdout, stderr) = harness(&a);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let dir = s.run_dir();
    let summary = read(&dir, "summary.json");
    // idle test process has no GPU instance: must say so, and must not claim any engine/memory value.
    assert!(
        summary.contains("\"gpu\": \"NO_INSTANCE")
            || summary.contains("\"gpu\": \"UNAVAILABLE")
            || summary.contains("\"gpu\": \"ERROR"),
        "{summary}"
    );
    let gpu = read(&dir, "gpu.csv");
    assert_eq!(
        gpu.lines().count(),
        1,
        "only the header is allowed when the process has no GPU instance: {gpu}"
    );
}

/// Task 005 (A11R2): the summary reports the TOTAL tick cost (including the GPU read) with its split, the absolute interval
/// error, and every GPU read carries explicit start/end time stamps in `gpu_reads.csv`.
#[test]
fn a11r2_total_tick_cost_split_and_gpu_read_time_stamps_are_reported() {
    let s = Scratch::new("a11r2");
    let out = s.path().to_str().unwrap();
    let mut a = common(
        out,
        "a11r2",
        &[
            "--duration-s",
            "4",
            "--gpu",
            "--gpu-interval-ms",
            "1000",
            "--threads-interval-ms",
            "0",
            "--",
        ],
    );
    a.extend([TARGET, "idle", "--duration-s", "6"]);
    let (code, stdout, stderr) = harness(&a);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let dir = s.run_dir();
    let summary = read(&dir, "summary.json");
    for key in [
        "tick_total_cost_us_incl_gpu_read",
        "tick_total_cost_us_ticks_without_gpu_read",
        "tick_total_cost_us_first_half",
        "tick_total_cost_us_second_half",
        "interval_error_abs_ms",
    ] {
        assert!(
            summary.contains(&format!("\"{key}\": {{")),
            "{key}: {summary}"
        );
    }
    // threads are off in this profile and must be reported as such, never as zero
    assert!(summary.contains("DISABLED"), "{summary}");
    // GPU reads happened (cadence 1 s over 4 s), each one is stamped; the stamps strictly increase and the end follows the start
    let reads = read(&dir, "gpu_reads.csv");
    let rows: Vec<Vec<f64>> = reads
        .lines()
        .skip(1)
        .map(|l| {
            l.split(',')
                .map(|v| v.parse::<f64>().unwrap_or(f64::NAN))
                .collect()
        })
        .collect();
    assert!(rows.len() >= 3, "{reads}");
    for w in rows.windows(2) {
        assert!(w[1][2] > w[0][2], "read start times must increase: {reads}");
    }
    for r in &rows {
        assert_eq!(r.len(), 6, "{reads}");
        assert!(
            r[3] >= r[2] && r[4] > 0.0,
            "end >= start, cost > 0: {reads}"
        );
    }
    // every GPU read tick is counted in the "with" series, the others in the "without" series
    assert!(
        summary.contains("\"tick_total_cost_us_ticks_with_gpu_read\": {"),
        "{summary}"
    );
}

#[test]
fn h07_protected_system_process_is_handled_without_panic() {
    let snap = win::process_snapshot().unwrap();
    let Some(csrss) = snap
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case("csrss.exe"))
    else {
        eprintln!(
            "csrss.exe not found: permission scenario cannot be exercised on this machine (BLOCKED, not PASS)"
        );
        return;
    };
    let s = Scratch::new("h07p");
    let out = s.path().to_str().unwrap();
    let pid = csrss.pid.to_string();
    let (code, stdout, stderr) = harness(&[
        "monitor",
        "--pid",
        &pid,
        "--out",
        out,
        "--duration-s",
        "2",
        "--interval-ms",
        "200",
        "--warmup-s",
        "0",
    ]);
    // Either access is denied up front (exit 3) or it works with some metrics unavailable (exit 0): never a panic/crash.
    assert!(code == 0 || code == 3, "code={code}\n{stdout}\n{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
    if code == 0 {
        let dir = s.run_dir();
        let summary = read(&dir, "summary.json");
        assert!(summary.contains("\"availability\""), "{summary}");
        let csv = read(&dir, "samples.csv");
        for line in csv.lines().skip(1) {
            assert!(!line.is_empty());
        }
    } else {
        assert!(stderr.contains("access denied"), "{stderr}");
    }
}

#[test]
fn h08_cancel_stops_cleanly_saves_data_and_leaves_no_process() {
    let s = Scratch::new("h08");
    let out = s.path().to_str().unwrap().to_string();
    let cancel = s.path().join("cancel.flag");
    let mut child = Command::new(HARNESS)
        .args([
            "run",
            "--label",
            "h08",
            "--interval-ms",
            "100",
            "--warmup-s",
            "0",
            "--duration-s",
            "60",
            "--out",
            &out,
            "--cancel-file",
            cancel.to_str().unwrap(),
            "--",
            TARGET,
            "stable",
            "--mib",
            "8",
            "--duration-s",
            "60",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    std::fs::write(&cancel, b"stop").unwrap();
    let t0 = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "harness did not stop within 10 s after cancel"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(10), "cancelled runs exit with 10");
    let dir = s.run_dir();
    let summary = read(&dir, "summary.json");
    assert!(
        summary.contains("\"ended_reason\": \"cancelled\""),
        "{summary}"
    );
    assert!(csv_rows(&dir) >= 5, "rows={}", csv_rows(&dir));
    assert_dead(meta_pid(&dir));
}

#[test]
fn monitor_pid_mode_measures_an_existing_test_process_and_does_not_kill_it() {
    let s = Scratch::new("pid");
    let out = s.path().to_str().unwrap();
    let mut target = Command::new(TARGET)
        .args(["stable", "--mib", "16", "--duration-s", "20"])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let pid = target.id().to_string();
    let (code, stdout, stderr) = harness(&[
        "monitor",
        "--pid",
        &pid,
        "--label",
        "pid",
        "--out",
        out,
        "--duration-s",
        "3",
        "--interval-ms",
        "100",
        "--warmup-s",
        "0",
    ]);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let dir = s.run_dir();
    let summary = read(&dir, "summary.json");
    assert!(
        summary.contains("\"ended_reason\": \"duration_elapsed\""),
        "{summary}"
    );
    assert!(csv_rows(&dir) >= 20, "rows={}", csv_rows(&dir));
    assert!(
        target.try_wait().unwrap().is_none(),
        "pid mode must not terminate the monitored process"
    );
    // 16 MiB held: private bytes must be at least ~16 MiB in the CSV's last row
    let csv = read(&dir, "samples.csv");
    let header: Vec<&str> = csv.lines().next().unwrap().split(',').collect();
    let col = header.iter().position(|h| *h == "private_bytes").unwrap();
    let last: Vec<&str> = csv.lines().last().unwrap().split(',').collect();
    let pb: f64 = last[col].parse().unwrap();
    assert!(pb >= 16.0 * 1_048_576.0, "private_bytes={pb}");
    target.kill().unwrap();
    let _ = target.wait();
}

/// Result of reading the creation time of a process named by a snapshot entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Created {
    /// Running, created at this FILETIME.
    At(u64),
    /// Not running any more (no process, or only an exited process object).
    Gone,
    /// Running or unknown, but its creation time cannot be read: its identity cannot be confirmed.
    Unconfirmed,
    /// Opening the process was refused. Real descendants inherit the test's token and can always be opened with
    /// `PROCESS_QUERY_LIMITED_INFORMATION`, so a refused process can be part of the tree only if it runs the image of
    /// the tree ([`OWN_IMAGE`]); any other refused process (e.g. csrss.exe, whose parent id names an exited smss.exe)
    /// is foreign.
    Denied,
}

/// Image of every process of the test tree (`mf-target` starts copies of itself).
const OWN_IMAGE: &str = "mf-target.exe";

/// Leftover check over one process snapshot (L-270).
#[derive(Debug, Default)]
struct TreeVerdict {
    /// Running descendants of a known tree member: parent id matches AND created no earlier than that member.
    survivors: Vec<(win::ProcEntry, u64)>,
    /// Parent id matches a tree member, but the identity of the process cannot be confirmed (fails the check).
    unconfirmed: Vec<win::ProcEntry>,
    /// Parent id matches a tree member, but the process is older than that member: its parent id names an earlier,
    /// exited process whose id the system reused for the member (not part of the tree).
    stale: Vec<win::ProcEntry>,
    /// Parent id matches a tree member, opening was refused and the image is not the tree's: foreign, reported only.
    inaccessible: Vec<win::ProcEntry>,
}

impl TreeVerdict {
    fn clean(&self) -> bool {
        self.survivors.is_empty() && self.unconfirmed.is_empty()
    }
}

/// Running descendants, at every level, of the tree members `(pid, creation FILETIME)` recorded while the tree ran.
/// `th32ParentProcessID` only names the creator's id, which is unique only until the creator exits; a process cannot be
/// created before its creator, so an entry is a descendant only when its parent id matches a member AND its creation
/// time is not earlier than that member's. Never decided by the parent id alone; an unreadable identity fails closed.
fn surviving_descendants(
    snapshot: &[win::ProcEntry],
    members: &[(u32, u64)],
    created: &mut dyn FnMut(u32) -> Created,
) -> TreeVerdict {
    let mut v = TreeVerdict::default();
    let mut frontier: Vec<(u32, u64)> = members.to_vec();
    // Members are never reported themselves: the caller checks each tracked member through its own handle
    // (`wait_exited`) before this check, which covers the descendants that members found below them.
    let mut seen: std::collections::HashSet<u32> = members.iter().map(|m| m.0).collect();
    while let Some((parent, parent_created)) = frontier.pop() {
        for e in snapshot.iter().filter(|e| e.ppid == parent) {
            if !seen.insert(e.pid) {
                continue;
            }
            match created(e.pid) {
                Created::Gone => {}
                Created::Unconfirmed => v.unconfirmed.push(e.clone()),
                Created::Denied if e.name.eq_ignore_ascii_case(OWN_IMAGE) => {
                    v.unconfirmed.push(e.clone());
                }
                Created::Denied => v.inaccessible.push(e.clone()),
                Created::At(t) if t >= parent_created => {
                    v.survivors.push((e.clone(), t));
                    frontier.push((e.pid, t));
                }
                Created::At(_) => v.stale.push(e.clone()),
            }
        }
    }
    v
}

/// Creation time of a running process, read through its own handle.
fn creation_of(pid: u32) -> Created {
    match ProcessProbe::open(pid) {
        Ok(p) if p.exit_status().is_none() => Created::At(p.start_filetime()),
        Ok(_) | Err(ProbeError::NotFound | ProbeError::Exited { .. }) => Created::Gone,
        Err(ProbeError::AccessDenied) => Created::Denied,
        Err(_) => Created::Unconfirmed,
    }
}

/// `(pid, start_filetime)` of the target from the harness's `meta.json`, once the file is complete.
fn meta_target_identity(scratch: &Path) -> Option<(u32, u64)> {
    let dir = std::fs::read_dir(scratch)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_dir())?;
    let meta = std::fs::read_to_string(dir.join("meta.json")).ok()?;
    let target = meta.split("\"target\"").nth(1)?;
    let field = |name: &str| -> Option<u64> {
        target
            .split(&format!("\"{name}\": "))
            .nth(1)?
            .split([',', '\n'])
            .next()?
            .trim()
            .parse()
            .ok()
    };
    Some((u32::try_from(field("pid")?).ok()?, field("start_filetime")?))
}

/// Opens the running members found by `verdict` that are not tracked yet; a probe is kept only when the process it
/// opened has the creation time the check classified (so the handle refers to exactly that process).
fn track_survivors(verdict: &TreeVerdict, tracked: &mut Vec<ProcessProbe>) {
    for (e, t) in &verdict.survivors {
        if tracked.iter().any(|p| p.pid() == e.pid) {
            continue;
        }
        if let Ok(p) = ProcessProbe::open(e.pid)
            && p.start_filetime() == *t
            && p.exit_status().is_none()
        {
            tracked.push(p);
        }
    }
}

/// Kills `mf-harness` when the test ends early (a panic); after a normal exit `kill` is a harmless no-op.
struct HarnessGuard(std::process::Child);

impl Drop for HarnessGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_exited(p: &ProcessProbe, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if p.exit_status().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    p.exit_status().is_some()
}

#[test]
fn tree_monitoring_counts_children_and_kills_the_whole_tree() {
    let s = Scratch::new("tree");
    let out = s.path().to_str().unwrap();
    let mut a = common(out, "tree", &["--duration-s", "4", "--"]);
    a.extend([
        TARGET,
        "tree",
        "--children",
        "2",
        "--mib",
        "8",
        "--duration-s",
        "30",
    ]);
    let logs =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tree-logs-{}", std::process::id()));
    std::fs::create_dir_all(&logs).unwrap();
    let (out_log, err_log) = (logs.join("stdout.txt"), logs.join("stderr.txt"));
    let mut h = HarnessGuard(
        Command::new(HARNESS)
            .args(&a)
            .stdin(Stdio::null())
            .stdout(std::fs::File::create(&out_log).unwrap())
            .stderr(std::fs::File::create(&err_log).unwrap())
            .spawn()
            .expect("spawn mf-harness"),
    );
    // Identify the tree WHILE it runs: the target from meta.json (pid + creation time, held by a handle), its running
    // descendants by parent id AND creation order, each held by a handle that refers to exactly that process.
    let mut root: Option<(u32, u64, ProcessProbe)> = None;
    let mut kids: Vec<ProcessProbe> = Vec::new();
    let mut identified_while_running = false;
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end && h.0.try_wait().unwrap().is_none() {
        if root.is_none()
            && let Some((pid, start)) = meta_target_identity(s.path())
            && let Ok(p) = ProcessProbe::open(pid)
            && p.start_filetime() == start
        {
            root = Some((pid, start, p));
        }
        if let Some((pid, start, rp)) = &root {
            let mut members = vec![(*pid, *start)];
            members.extend(kids.iter().map(|k| (k.pid(), k.start_filetime())));
            let v = surviving_descendants(
                &win::process_snapshot().unwrap(),
                &members,
                &mut creation_of,
            );
            track_survivors(&v, &mut kids);
            if kids.len() >= 2 && rp.exit_status().is_none() {
                identified_while_running = h.0.try_wait().unwrap().is_none();
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(st) = h.0.try_wait().unwrap() {
            break st;
        }
        if Instant::now() >= deadline {
            let _ = h.0.kill();
            break h.0.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let stdout = std::fs::read_to_string(&out_log).unwrap_or_default();
    let stderr = std::fs::read_to_string(&err_log).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&logs);
    let code = status.code().unwrap_or(-1);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let (root_pid, root_start, root_probe) =
        root.expect("the target was identified from meta.json while it ran");
    assert!(
        identified_while_running && kids.len() == 2,
        "both children must be identified (pid + creation time) before the tree is ended: {} found",
        kids.len()
    );
    let dir = s.run_dir();
    let csv = read(&dir, "samples.csv");
    let header: Vec<&str> = csv.lines().next().unwrap().split(',').collect();
    let col = header.iter().position(|h| *h == "tree_procs").unwrap();
    let max_tree = csv
        .lines()
        .skip(1)
        .filter_map(|l| l.split(',').nth(col))
        .filter_map(|v| v.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    assert!(
        max_tree >= 3,
        "parent + 2 children expected, max tree_procs={max_tree}"
    );
    assert_eq!(meta_pid(&dir), root_pid);
    assert!(
        root_probe.image_name().eq_ignore_ascii_case(OWN_IMAGE),
        "the target image is {}",
        root_probe.image_name()
    );
    assert!(
        wait_exited(&root_probe, Duration::from_secs(5)),
        "the target {root_pid} is still running"
    );
    for k in &kids {
        assert!(
            wait_exited(k, Duration::from_secs(5)),
            "child {} (identified while the tree ran) is still running",
            k.pid()
        );
    }
    // No running descendant at any level of the target or of the identified children (identity by creation order;
    // processes whose parent id is merely a reused id are reported as stale, not as survivors).
    let mut members = vec![(root_pid, root_start)];
    members.extend(kids.iter().map(|k| (k.pid(), k.start_filetime())));
    let v = surviving_descendants(
        &win::process_snapshot().unwrap(),
        &members,
        &mut creation_of,
    );
    assert!(
        v.clean(),
        "descendants of the tree survived: {:?}; unconfirmed identity: {:?} (ignored - stale parent ids: {:?}; foreign inaccessible: {:?})",
        v.survivors,
        v.unconfirmed,
        v.stale,
        v.inaccessible
    );
}

/// Criterion strength with REAL processes (L-270): the same tree started WITHOUT a job, only its root ended, so both
/// children outlive it (they end at their own deadline); the leftover check must report exactly those children.
#[test]
fn the_leftover_check_reports_real_children_that_outlive_their_root() {
    let mut root = Command::new(TARGET)
        .args([
            "tree",
            "--children",
            "2",
            "--mib",
            "1",
            "--duration-s",
            "12",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mf-target");
    let rp = ProcessProbe::open(root.id()).expect("probe the root");
    let r = (root.id(), rp.start_filetime());
    let mut kids: Vec<ProcessProbe> = Vec::new();
    let end = Instant::now() + Duration::from_secs(5);
    while kids.len() < 2 && Instant::now() < end {
        let mut members = vec![r];
        members.extend(kids.iter().map(|k| (k.pid(), k.start_filetime())));
        let v = surviving_descendants(
            &win::process_snapshot().unwrap(),
            &members,
            &mut creation_of,
        );
        track_survivors(&v, &mut kids);
        std::thread::sleep(Duration::from_millis(50));
    }
    root.kill().unwrap();
    let _ = root.wait();
    assert!(rp.exit_status().is_some(), "the root has ended");
    assert_eq!(kids.len(), 2, "both children identified while the root ran");
    let v = surviving_descendants(&win::process_snapshot().unwrap(), &[r], &mut creation_of);
    let mut found: Vec<u32> = v.survivors.iter().map(|(e, _)| e.pid).collect();
    let mut expected: Vec<u32> = kids.iter().map(ProcessProbe::pid).collect();
    found.sort_unstable();
    expected.sort_unstable();
    // the children end by themselves (own deadline < 12 s); wait through the held handles before asserting
    let ended = kids.iter().all(|k| wait_exited(k, Duration::from_secs(20)));
    assert_eq!(
        found, expected,
        "real children that outlive their root must be reported as survivors"
    );
    assert!(!v.clean());
    assert!(ended, "the children ended at their own deadline");
}

fn entry(pid: u32, ppid: u32, name: &str) -> win::ProcEntry {
    win::ProcEntry {
        pid,
        ppid,
        threads: 1,
        name: name.into(),
    }
}

fn lookup(times: &[(u32, Created)]) -> impl FnMut(u32) -> Created + '_ {
    move |pid| {
        times
            .iter()
            .find(|(p, _)| *p == pid)
            .map_or(Created::Gone, |(_, c)| *c)
    }
}

fn pids(v: &[(win::ProcEntry, u64)]) -> Vec<u32> {
    let mut p: Vec<u32> = v.iter().map(|(e, _)| e.pid).collect();
    p.sort_unstable();
    p
}

/// L-270 as observed: a foreign process keeps the id of its long-exited creator, and the system later gave that id to
/// the test target. Older than the target, so it is not a descendant (the old check reported it as a survivor).
#[test]
fn a_stale_parent_id_from_a_reused_pid_is_not_a_descendant() {
    let snap = [entry(2656, 22216, "foreign.exe")];
    let v = surviving_descendants(
        &snap,
        &[(22216, 2_000)],
        &mut lookup(&[(2656, Created::At(1_000))]),
    );
    assert!(v.clean(), "{v:?}");
    assert_eq!(v.stale.len(), 1);
}

#[test]
fn a_reused_target_pid_still_reports_its_real_surviving_child() {
    let snap = [
        entry(2656, 22216, "foreign.exe"),
        entry(3000, 22216, "mf-target.exe"),
    ];
    let mut l = lookup(&[(2656, Created::At(1_000)), (3000, Created::At(2_500))]);
    let v = surviving_descendants(&snap, &[(22216, 2_000)], &mut l);
    assert_eq!(pids(&v.survivors), vec![3000]);
    assert_eq!(v.stale.len(), 1);
    assert!(!v.clean());
}

#[test]
fn a_real_child_created_with_or_after_its_parent_is_a_survivor() {
    let snap = [entry(10, 1, "a.exe"), entry(11, 1, "b.exe")];
    let mut l = lookup(&[(10, Created::At(2_000)), (11, Created::At(2_001))]);
    let v = surviving_descendants(&snap, &[(1, 2_000)], &mut l);
    assert_eq!(pids(&v.survivors), vec![10, 11]);
}

#[test]
fn descendants_are_found_at_every_level_and_through_exited_tracked_members() {
    // root 1 -> 10 (running) -> 20 (running) -> 30 (running); root 1 -> 11 (tracked, exited) -> 21 (running);
    // 22 names 10 as parent but is older than 10 (stale at the second level)
    let snap = [
        entry(10, 1, "c.exe"),
        entry(20, 10, "c.exe"),
        entry(30, 20, "c.exe"),
        entry(21, 11, "c.exe"),
        entry(22, 10, "other.exe"),
    ];
    let mut l = lookup(&[
        (10, Created::At(110)),
        (20, Created::At(120)),
        (30, Created::At(130)),
        (21, Created::At(121)),
        (22, Created::At(50)),
    ]);
    let v = surviving_descendants(&snap, &[(1, 100), (11, 111)], &mut l);
    assert_eq!(pids(&v.survivors), vec![10, 20, 21, 30]);
    assert_eq!(v.stale.iter().map(|e| e.pid).collect::<Vec<_>>(), vec![22]);
}

/// Review finding (MEDIUM): a protected foreign process whose parent id names an exited creator (csrss.exe -> smss.exe)
/// cannot be opened; it must not fail the check, while a refused process with the tree's own image must.
#[test]
fn a_refused_foreign_process_is_reported_but_a_refused_own_image_fails_the_check() {
    let foreign = [entry(50, 1, "csrss.exe")];
    let v = surviving_descendants(&foreign, &[(1, 100)], &mut lookup(&[(50, Created::Denied)]));
    assert!(v.clean(), "{v:?}");
    assert_eq!(v.inaccessible.len(), 1);
    let own = [entry(50, 1, "csrss.exe"), entry(51, 1, "MF-TARGET.EXE")];
    let mut l = lookup(&[(50, Created::Denied), (51, Created::Denied)]);
    let v = surviving_descendants(&own, &[(1, 100)], &mut l);
    assert_eq!(
        v.unconfirmed.iter().map(|e| e.pid).collect::<Vec<_>>(),
        vec![51]
    );
    assert!(
        !v.clean(),
        "a refused process with the tree's image cannot be ruled out"
    );
}

#[test]
fn an_unconfirmable_identity_fails_the_check_and_an_exited_one_does_not() {
    let snap = [entry(40, 1, "locked.exe"), entry(41, 1, "gone.exe")];
    let mut l = lookup(&[(40, Created::Unconfirmed), (41, Created::Gone)]);
    let v = surviving_descendants(&snap, &[(1, 100)], &mut l);
    assert!(v.survivors.is_empty());
    assert_eq!(
        v.unconfirmed.iter().map(|e| e.pid).collect::<Vec<_>>(),
        vec![40]
    );
    assert!(
        !v.clean(),
        "an identity that cannot be confirmed must not pass"
    );
}

#[test]
fn size_and_sample_limits_bound_the_output() {
    let s = Scratch::new("limits");
    let out = s.path().to_str().unwrap();
    let mut a = common(
        out,
        "lim",
        &[
            "--interval-ms",
            "50",
            "--duration-s",
            "30",
            "--max-samples",
            "5",
            "--",
        ],
    );
    a.extend([TARGET, "idle", "--duration-s", "30"]);
    let (code, _, err) = harness(&a);
    assert_eq!(code, 0, "{err}");
    let dir = s.run_dir();
    assert!(read(&dir, "summary.json").contains("\"ended_reason\": \"sample_limit\""));
    assert_eq!(csv_rows(&dir), 5);
    assert_dead(meta_pid(&dir));

    let s2 = Scratch::new("limits2");
    let out2 = s2.path().to_str().unwrap();
    let mut b = vec![
        "run",
        "--label",
        "lim2",
        "--interval-ms",
        "50",
        "--duration-s",
        "30",
        "--max-bytes",
        "4096",
        "--warmup-s",
        "0",
        "--out",
        out2,
        "--",
    ];
    b.extend([TARGET, "idle", "--duration-s", "30"]);
    let (code, _, err) = harness(&b);
    assert_eq!(code, 0, "{err}");
    let dir2 = s2.run_dir();
    assert!(read(&dir2, "summary.json").contains("\"ended_reason\": \"byte_limit\""));
    let size = std::fs::metadata(dir2.join("samples.csv")).unwrap().len();
    assert!(
        size < 4096 + 1024,
        "samples.csv grew to {size} bytes with a 4096 byte limit"
    );
}

#[test]
fn clean_removes_only_files_created_by_the_harness() {
    let s = Scratch::new("clean");
    let out = s.path().to_str().unwrap();
    let mut a = common(out, "cln", &["--duration-s", "2", "--"]);
    a.extend([TARGET, "idle", "--duration-s", "2"]);
    assert_eq!(harness(&a).0, 0);
    let dir = s.run_dir();
    std::fs::write(dir.join("keep-me.txt"), b"user file").unwrap();
    let (code, stdout, err) = harness(&["clean", "--run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "{stdout}{err}");
    assert!(
        dir.join("keep-me.txt").exists(),
        "foreign file must be preserved"
    );
    assert!(
        !dir.join("samples.csv").exists()
            && !dir.join("summary.json").exists()
            && !dir.join("meta.json").exists()
    );
    // refuses a directory that is not a harness run directory
    let foreign = s.path().join("foreign");
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("important.txt"), b"x").unwrap();
    let (code, _, _) = harness(&["clean", "--run", foreign.to_str().unwrap()]);
    assert_eq!(code, 4);
    assert!(foreign.join("important.txt").exists());
}

#[test]
fn analyze_subcommand_classifies_a_recorded_run() {
    let s = Scratch::new("analyze");
    let out = s.path().to_str().unwrap();
    let mut a = common(out, "ana", &["--duration-s", "4", "--"]);
    a.extend([TARGET, "stable", "--mib", "8", "--duration-s", "4"]);
    assert_eq!(harness(&a).0, 0);
    let dir = s.run_dir();
    // 4 s is far below the 120 s minimum window: the honest answer is INSUFFICIENT_DATA, never "no leak".
    let (code, stdout, err) = harness(&[
        "analyze",
        "--in",
        dir.to_str().unwrap(),
        "--warmup-s",
        "0",
        "--fail-on-growth",
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(stdout.contains("INSUFFICIENT_DATA"), "{stdout}");
    assert!(
        !stdout.contains("\"verdict\": \"STABLE\""),
        "a too-short run must not be reported as stable: {stdout}"
    );
}
