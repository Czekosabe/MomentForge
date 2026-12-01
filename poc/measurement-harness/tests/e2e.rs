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
    let (code, stdout, stderr) = harness(&a);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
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
    let root = meta_pid(&dir);
    assert_dead(root);
    let leftover: Vec<_> = win::process_snapshot()
        .unwrap()
        .into_iter()
        .filter(|e| e.ppid == root)
        .collect();
    assert!(
        leftover.is_empty(),
        "children of the target survived: {leftover:?}"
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
