//! P01-0R thread-count metric tests (task §5). Criteria written before the first run:
//! * the thread count is read on its own cadence; ticks without a read leave `threads`/`tree_threads` NA — a value is
//!   never carried forward — and `threads_t_ms` is set exactly on the rows that carry a fresh `threads` value;
//! * `--threads-interval-ms 0` disables the metric (all NA, availability says DISABLED);
//! * the documented-API fallback (Toolhelp) works when the ntdll function is absent or the policy asks for it, and the
//!   availability note names the source; with Auto the preferred source is used only after validation;
//! * no row ever reports 0 threads for a running process.

use std::path::Path;
use std::process::{Command, Stdio};

use mf_harness::win::{ThreadCounter, ThreadPolicy, ThreadReader, ThreadSource};

const HARNESS: &str = env!("CARGO_BIN_EXE_mf-harness");
const TARGET: &str = env!("CARGO_BIN_EXE_mf-target");

fn run(name: &str, extra: &[&str]) -> (std::path::PathBuf, String) {
    let out =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let o = out.to_string_lossy().into_owned();
    let mut a = vec![
        "run",
        "--label",
        "tc",
        "--interval-ms",
        "100",
        "--duration-s",
        "4",
        "--warmup-s",
        "0",
        "--out",
        &o,
    ];
    a.extend_from_slice(extra);
    a.extend(["--", TARGET, "stable", "--mib", "4", "--duration-s", "10"]);
    let r = Command::new(HARNESS)
        .args(&a)
        .stdin(Stdio::null())
        .output()
        .expect("harness");
    assert_eq!(
        r.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&r.stderr)
    );
    let dir = std::fs::read_dir(&out)
        .expect("out")
        .filter_map(Result::ok)
        .next()
        .expect("run dir")
        .path();
    let summary = std::fs::read_to_string(dir.join("summary.json")).expect("summary");
    (dir, summary)
}

fn column(dir: &Path, name: &str) -> Vec<Option<f64>> {
    let csv = std::fs::read_to_string(dir.join("samples.csv")).expect("csv");
    let head: Vec<&str> = csv.lines().next().expect("header").split(',').collect();
    let col = head
        .iter()
        .position(|h| *h == name)
        .unwrap_or_else(|| panic!("column {name}"));
    csv.lines()
        .skip(1)
        .map(|l| l.split(',').nth(col).and_then(|v| v.parse::<f64>().ok()))
        .collect()
}

#[test]
fn threads_are_sparse_fresh_and_never_carried_forward() {
    let (dir, summary) = run("sparse", &["--threads-interval-ms", "1000"]);
    let threads = column(&dir, "threads");
    let stamp = column(&dir, "threads_t_ms");
    let rows = threads.len();
    let fresh = threads.iter().flatten().count();
    assert!(rows >= 30, "rows={rows}");
    assert!(
        (3..=6).contains(&fresh),
        "about 1 read per second in 4 s, got {fresh} of {rows} rows"
    );
    for (t, s) in threads.iter().zip(&stamp) {
        assert_eq!(
            t.is_some(),
            s.is_some(),
            "threads and threads_t_ms must be present on exactly the same rows"
        );
        if let Some(v) = t {
            assert!(*v >= 1.0, "a running process cannot have {v} threads");
        }
    }
    assert!(summary.contains("read every 1000 ms"), "{summary}");
    let _ = std::fs::remove_dir_all(dir.parent().expect("parent"));
}

#[test]
fn threads_can_be_disabled() {
    let (dir, summary) = run("off", &["--threads-interval-ms", "0"]);
    assert!(column(&dir, "threads").iter().all(Option::is_none));
    assert!(column(&dir, "threads_t_ms").iter().all(Option::is_none));
    assert!(summary.contains("DISABLED"), "{summary}");
    let _ = std::fs::remove_dir_all(dir.parent().expect("parent"));
}

#[test]
fn toolhelp_policy_is_reported_and_produces_values() {
    let (dir, summary) = run(
        "toolhelp",
        &[
            "--threads-interval-ms",
            "1000",
            "--threads-source",
            "toolhelp",
        ],
    );
    assert!(summary.contains("Toolhelp fallback in use"), "{summary}");
    assert!(column(&dir, "threads").iter().flatten().count() >= 3);
    let _ = std::fs::remove_dir_all(dir.parent().expect("parent"));
}

#[test]
fn reader_falls_back_when_ntdll_function_is_missing() {
    let mut r = ThreadReader::with_counter(ThreadCounter::without_ntdll(), ThreadPolicy::Auto);
    let (map, source) = r.read().expect("fallback read");
    assert_eq!(source, ThreadSource::Toolhelp);
    assert!(map.get(&std::process::id()).copied().unwrap_or(0) >= 1);
    assert!(r.note().contains("not found"), "{}", r.note());
}

#[test]
fn auto_policy_uses_ntquery_only_after_validation() {
    let mut r = ThreadReader::new(ThreadPolicy::Auto);
    let (map, source) = r.read().expect("read");
    assert!(map.get(&std::process::id()).copied().unwrap_or(0) >= 1);
    match source {
        ThreadSource::NtQuery => assert!(r.note().contains("validated"), "{}", r.note()),
        ThreadSource::Toolhelp => assert!(r.note().contains("fallback"), "{}", r.note()),
    }
}
