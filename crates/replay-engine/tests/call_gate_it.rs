//! Task 052: the launch counter (test tool, never part of the application) reserves slots atomically, passes exit codes through, refuses the launch after the
//! limit with a dummy program (a renamed `cmd.exe`, nothing of FFmpeg is started) and keeps the slot of a launch that failed to start.
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn setup(name: &str, limit: u32) -> (PathBuf, PathBuf, PathBuf) {
    let base = common::repo_root()
        .join("target")
        .join("tmp")
        .join(format!("gate-{name}-{}", std::process::id()));
    let base = common::fresh_dir_in(&base, "g");
    let real = base.join("real");
    std::fs::create_dir_all(&real).expect("unexpected failure in a test or example");
    let cmd = Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()))
        .join("System32")
        .join("cmd.exe");
    for n in ["ffmpeg.exe", "ffprobe.exe"] {
        std::fs::copy(&cmd, real.join(n)).expect("unexpected failure in a test or example");
    }
    let registry = base.join("calls");
    let (ffmpeg, _ffprobe) =
        common::install_gate(&base.join("gate"), &registry, limit, &real, "unit");
    (ffmpeg, registry, base)
}

fn run(gate: &Path, code: i32) -> i32 {
    Command::new(gate)
        .args(["/c", &format!("exit {code}")])
        .status()
        .expect("unexpected failure in a test or example")
        .code()
        .expect("unexpected failure in a test or example")
}

#[test]
fn the_launch_after_the_limit_is_refused_and_nothing_is_started() {
    let (gate, registry, _b) = setup("limit", 3);
    assert_eq!(run(&gate, 0), 0);
    assert_eq!(
        run(&gate, 3),
        3,
        "the exit code of the real program passes through"
    );
    assert_eq!(run(&gate, 0), 0);
    assert_eq!(common::launches_used(&registry), 3);
    assert_eq!(run(&gate, 0), 97, "the fourth launch is refused");
    assert_eq!(
        common::launches_used(&registry),
        3,
        "a refusal reserves nothing"
    );
    let rec = std::fs::read_to_string(registry.join("call-000002.rec"))
        .expect("unexpected failure in a test or example");
    assert!(
        rec.contains("kind=ffmpeg") && rec.contains("exit=3") && rec.contains("label=unit"),
        "{rec}"
    );
}

#[test]
fn parallel_launches_never_exceed_the_limit() {
    let (gate, registry, _b) = setup("parallel", 10);
    let hs: Vec<_> = (0..25)
        .map(|_| {
            let g = gate.clone();
            std::thread::spawn(move || run(&g, 0))
        })
        .collect();
    let codes: Vec<i32> = hs
        .into_iter()
        .map(|h| h.join().expect("unexpected failure in a test or example"))
        .collect();
    assert_eq!(codes.iter().filter(|c| **c == 0).count(), 10);
    assert_eq!(codes.iter().filter(|c| **c == 97).count(), 15);
    assert_eq!(common::launches_used(&registry), 10);
}

#[test]
fn a_launch_that_fails_to_start_keeps_its_slot() {
    let (gate, registry, base) = setup("failed", 2);
    std::fs::remove_file(base.join("real").join("ffmpeg.exe"))
        .expect("unexpected failure in a test or example");
    assert_eq!(run(&gate, 0), 98);
    assert_eq!(
        common::launches_used(&registry),
        1,
        "a failed attempt is a launch"
    );
    let rec = std::fs::read_to_string(registry.join("call-000001.rec"))
        .expect("unexpected failure in a test or example");
    assert!(rec.contains("not started"), "{rec}");
}

#[test]
fn a_gate_with_a_foreign_name_refuses_to_run() {
    let (gate, _registry, base) = setup("name", 2);
    let other = base.join("gate").join("other.exe");
    std::fs::copy(&gate, &other).expect("unexpected failure in a test or example");
    assert_eq!(
        Command::new(&other)
            .status()
            .expect("unexpected failure in a test or example")
            .code()
            .expect("unexpected failure in a test or example"),
        99
    );
}
