//! The identity proof against REAL windows of our own test process (`mf-capwin`): the genuine test window is accepted, and windows that merely look
//! similar are refused for the right reason. No other window of the machine is touched.

use capture_win::identity::{TargetSpec, recheck, verify_target};
use proc_job::ProcessIdentity;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Window {
    child: Child,
    pid: u32,
    hwnd: u64,
    created: u64,
    nonce: String,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn nonce(tag: &str) -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{tag}{:016x}", t ^ u128::from(std::process::id()))
}

/// Starts the test window with `extra` arguments and waits for its READY line (pid, handle).
fn start(tag: &str, extra: &[&str]) -> Window {
    let n = nonce(tag);
    let mut child = Command::new(env!("CARGO_BIN_EXE_mf-capwin"))
        .args(["--nonce", &n, "--w", "640", "--h", "360", "--hz", "10"])
        .args(["--seconds", "40"])
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .expect("start mf-capwin");
    let out = child.stdout.take().expect("stdout");
    let mut lines = BufReader::new(out).lines();
    let deadline = Instant::now() + Duration::from_secs(20);
    let ready = loop {
        assert!(
            Instant::now() < deadline,
            "the test window did not become ready"
        );
        let l = lines.next().expect("window output ended").expect("read");
        if l.starts_with("READY") {
            break l;
        }
    };
    let get = |k: &str| {
        ready
            .split_whitespace()
            .find_map(|t| t.strip_prefix(&format!("{k}=")).map(str::to_string))
            .expect("field")
    };
    let pid: u32 = get("pid").parse().expect("pid");
    let hwnd: u64 = get("hwnd").parse().expect("hwnd");
    // keep reading so the window never blocks on a full pipe
    std::thread::spawn(move || for _ in lines {});
    let created = ProcessIdentity::of(pid).expect("process identity").start;
    Window {
        child,
        pid,
        hwnd,
        created,
        nonce: n,
    }
}

fn spec(w: &Window) -> TargetSpec {
    TargetSpec {
        pid: w.pid,
        hwnd: w.hwnd,
        created: w.created,
        nonce: w.nonce.clone(),
    }
}

#[test]
fn the_genuine_test_window_is_accepted_and_rechecks() {
    let w = start("ok", &[]);
    let b = verify_target(&spec(&w)).expect("the genuine window is accepted");
    assert_eq!((b.pid, b.hwnd, b.created), (w.pid, w.hwnd, w.created));
    assert!(recheck(b, &w.nonce).is_ok());
}

#[test]
fn a_window_of_another_class_with_the_exact_title_is_refused() {
    let w = start("cls", &["--class", "MfForeignClass"]);
    let e = verify_target(&spec(&w)).expect_err("another class must be refused");
    assert!(e.contains("window class"), "{e}");
}

#[test]
fn a_window_that_only_carries_the_nonce_in_another_title_is_refused() {
    let w = start("dec", &["--pattern", "decoy"]);
    let e = verify_target(&spec(&w)).expect_err("another title must be refused");
    assert!(e.contains("exact title"), "{e}");
}

#[test]
fn the_nonce_of_one_window_does_not_open_another_window() {
    let a = start("aaa", &[]);
    let b = start("bbb", &[]);
    let mut s = spec(&b);
    s.nonce = a.nonce.clone(); // b's handle and process with a's nonce
    let e = verify_target(&s).expect_err("must be refused");
    assert!(e.contains("exact title"), "{e}");
}

#[test]
fn a_window_that_disappears_after_the_check_fails_the_recheck() {
    let mut w = start("gone", &[]);
    let b = verify_target(&spec(&w)).expect("accepted");
    assert!(recheck(b, &w.nonce).is_ok());
    let _ = w.child.kill();
    let _ = w.child.wait();
    let e = recheck(b, &w.nonce).expect_err("a gone window must fail the recheck");
    assert!(e.contains("changed"), "{e}");
}

#[test]
fn a_recheck_with_another_nonce_fails() {
    let w = start("non", &[]);
    let b = verify_target(&spec(&w)).expect("accepted");
    assert!(recheck(b, "SomeOtherNonce0123456789").is_err());
}
