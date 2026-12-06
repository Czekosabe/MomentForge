//! EDIT-23/24 building blocks (Task 014): the helper runner against real child processes (cmd.exe, powershell.exe from System32).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use proc_job::{HelperEnd, HelperSpec, args, run_helper};

fn sys(name: &str) -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    if name == "powershell.exe" {
        PathBuf::from(root)
            .join(r"System32\WindowsPowerShell\v1.0")
            .join(name)
    } else {
        PathBuf::from(root).join("System32").join(name)
    }
}

fn cmd(script: &str) -> HelperSpec {
    HelperSpec::new(sys("cmd.exe"), args(["/d", "/c", script]))
}

#[test]
fn exit_code_and_lines_are_reported() {
    let mut lines = Vec::new();
    let o = run_helper(&cmd("echo one& echo two& exit 7"), &|| false, &mut |l| {
        lines.push(l.to_string());
    })
    .expect("run");
    assert_eq!(o.end, HelperEnd::Exited(7));
    assert_eq!(lines, vec!["one", "two"]);
    assert_eq!(o.lines, 2);
}

#[test]
fn stderr_is_kept_bounded() {
    let mut s = cmd("echo problem 1>&2& exit 1");
    s.max_stderr_bytes = 4;
    let o = run_helper(&s, &|| false, &mut |_| {}).expect("run");
    assert_eq!(o.end, HelperEnd::Exited(1));
    assert!(o.stderr_tail.len() <= 4, "{:?}", o.stderr_tail);
}

fn ping_alive(marker: &str) -> bool {
    let out = std::process::Command::new(sys("powershell.exe"))
        .args(["-NoProfile", "-Command"])
        .arg(format!(
            "@(Get-CimInstance Win32_Process -Filter \"Name='PING.EXE'\" | Where-Object {{ $_.CommandLine -like '*{marker}*' }}).Count"
        ))
        .output()
        .expect("powershell");
    String::from_utf8_lossy(&out.stdout).trim() != "0"
}

#[test]
fn cancel_terminates_the_whole_tree_quickly() {
    let marker = "127.66.55.44";
    let flag = AtomicBool::new(false);
    let started = Instant::now();
    let o = run_helper(
        &cmd(&format!("echo started& ping -n 60 {marker} >nul")),
        &|| {
            if started.elapsed() > Duration::from_millis(700) {
                flag.store(true, Ordering::SeqCst);
            }
            flag.load(Ordering::SeqCst)
        },
        &mut |_| {},
    )
    .expect("run");
    assert_eq!(o.end, HelperEnd::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert!(
        !ping_alive(marker),
        "the grandchild (ping) must die with the job"
    );
}

#[test]
fn timeout_terminates_the_helper() {
    let mut s = cmd("ping -n 60 127.66.55.43 >nul");
    s.timeout = Some(Duration::from_millis(600));
    let started = Instant::now();
    let o = run_helper(&s, &|| false, &mut |_| {}).expect("run");
    assert_eq!(o.end, HelperEnd::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(!ping_alive("127.66.55.43"));
}

#[test]
fn runaway_stdout_ends_the_helper() {
    let mut s =
        cmd("for /l %i in (1,1,2000000) do @echo xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx");
    s.max_stdout_bytes = 64 * 1024;
    let started = Instant::now();
    let o = run_helper(&s, &|| false, &mut |_| {}).expect("run");
    assert_eq!(o.end, HelperEnd::OutputLimit);
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_very_long_line_is_cut() {
    let mut s = HelperSpec::new(
        sys("powershell.exe"),
        args(["-NoProfile", "-Command", "'x' * 100000"]),
    );
    s.max_line_bytes = 64;
    let mut longest = 0;
    let o = run_helper(&s, &|| false, &mut |l| longest = longest.max(l.len())).expect("run");
    assert_eq!(o.end, HelperEnd::Exited(0));
    assert!(longest > 0 && longest <= 64, "{longest}");
}

#[test]
fn a_missing_program_is_an_error_not_a_hang() {
    let s = HelperSpec::new(sys("definitely-not-here.exe"), vec![]);
    assert!(run_helper(&s, &|| false, &mut |_| {}).is_err());
}
