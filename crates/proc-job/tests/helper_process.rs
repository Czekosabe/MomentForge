//! EDIT-23/24 building blocks (Task 014): the helper runner against real child processes (cmd.exe, powershell.exe from System32).

#![allow(unsafe_code)] // one read-only call, see docs/UNSAFE_INVENTORY.md

use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use proc_job::{HelperEnd, HelperSpec, Job, JobAccounting, args, run_helper, spawn_in_job};
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::Threading::GetProcessTimes;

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

/// CPU time of one process in units of 100 ns, as `GetProcessTimes` states it: the reference for the accounting of a job. Nothing of `proc-job` is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuTimes {
    user: u64,
    kernel: u64,
}

impl CpuTimes {
    fn of(process: BorrowedHandle<'_>) -> Result<Self, String> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut ended, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the borrowed handle is open for the whole call (an invalid one is answered with an error); the four out-pointers refer to live locals.
        let ok = unsafe {
            GetProcessTimes(
                process.as_raw_handle(),
                &raw mut created,
                &raw mut ended,
                &raw mut kernel,
                &raw mut user,
            )
        };
        if ok == 0 {
            return Err(format!(
                "GetProcessTimes: {}",
                std::io::Error::last_os_error()
            ));
        }
        let units = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        Ok(CpuTimes {
            user: units(user),
            kernel: units(kernel),
        })
    }

    fn total_ms(self) -> u64 {
        (self.user + self.kernel) / UNITS_PER_MS
    }
}

const UNITS_PER_MS: u64 = 10_000;
/// What the accounting has to show.
const REQUIRED_MS: u64 = 400;
/// The worker is stopped a little above that, by the reference and never by the reading under test.
const WORK_MS: u64 = 450;
/// The least of each kind, user and kernel.
const EACH_KIND_MS: u64 = 60;
/// How long Windows may take to charge that time. How fast it does is not what this test is about (L-382: 109 ms were once charged for a loop of 700 ms).
const WORK_LIMIT: Duration = Duration::from_secs(10);
/// The console host that Windows starts next to a console program belongs to the job as well and has a cost of its own.
const CONSOLE_HOST_MS: u64 = 100;

/// The accounting of a job whose worker is at rest against two reference readings around it, each time on its own.
fn agrees(before: CpuTimes, got: &JobAccounting, after: CpuTimes) -> Result<(), String> {
    for (what, low, got_ms, high) in [
        ("user", before.user, got.user_ms, after.user),
        ("kernel", before.kernel, got.kernel_ms, after.kernel),
    ] {
        let (low, high) = (low / UNITS_PER_MS, high / UNITS_PER_MS + CONSOLE_HOST_MS);
        if !(low..=high).contains(&got_ms) {
            return Err(format!(
                "{what} time {got_ms} ms is not within {low}..={high} ms: {got:?}, reference {before:?} .. {after:?}"
            ));
        }
    }
    Ok(())
}

/// Every kind of wrong reading is seen (made-up numbers), and a reading that failed is an error and not a zero.
#[test]
fn the_comparison_with_the_reference_sees_wrong_readings() {
    let times = |user_ms, kernel_ms| CpuTimes {
        user: user_ms * UNITS_PER_MS,
        kernel: kernel_ms * UNITS_PER_MS,
    };
    let got = |user_ms, kernel_ms| JobAccounting {
        user_ms,
        kernel_ms,
        ..JobAccounting::default()
    };
    let reference = times(300, 150);
    let verdict = |a: JobAccounting| agrees(reference, &a, reference);
    assert_eq!(verdict(got(300, 150)), Ok(()));
    assert_eq!(verdict(got(315, 165)), Ok(()), "with the console host");
    for (what, wrong) in [
        ("nothing read", got(0, 0)),
        ("stuck at an earlier value", got(100, 50)),
        ("another process", got(600, 300)),
        ("100 ns units taken for ms", got(3_000_000, 1_500_000)),
        ("microseconds taken for ms", got(300_000, 150_000)),
        ("seconds taken for ms", got(0, 0)),
        ("ten times too small", got(30, 15)),
        ("without the kernel time", got(300, 0)),
        ("without the user time", got(0, 150)),
        ("both added into one", got(450, 0)),
        ("exchanged", got(150, 300)),
    ] {
        assert!(verdict(wrong).is_err(), "{what}: {wrong:?}");
    }
    let file = std::fs::File::open(std::env::current_exe().expect("exe")).expect("open");
    let e = CpuTimes::of(file.as_handle()).expect_err("a file is not a process");
    assert!(e.contains("GetProcessTimes"), "{e}");
}

/// Set ONLY for the workers of the test below: the file the worker writes at the end.
const WORKER: &str = "MF_PROC_JOB_CPU_WORKER";
const AT_REST: &str = "MF-WORKER-AT-REST";

/// The worker process: uses CPU in user and in kernel mode until it is told to rest, then writes 3 MB, starts one child and ends.
fn cpu_worker(file: &std::path::Path) {
    let rest = AtomicBool::new(false);
    let mut line = String::new();
    // one thread for each kind of time: long reads, because Windows charges only a part of the time of many short system calls (measured, L-382)
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut x = 1u64;
            while !rest.load(Ordering::Relaxed) {
                for _ in 0..200_000 {
                    x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005) + 1);
                }
            }
        });
        s.spawn(|| {
            let exe = std::env::current_exe().expect("exe");
            while !rest.load(Ordering::Relaxed) {
                std::hint::black_box(std::fs::read(&exe).expect("read"));
            }
        });
        let told = std::io::stdin().read_line(&mut line);
        rest.store(true, Ordering::Relaxed);
        assert!(told.expect("told to rest") > 0, "the test is gone");
    });
    println!("{AT_REST}");
    assert!(std::io::stdin().read_line(&mut line).expect("told to end") > 0);
    std::fs::write(file, vec![0u8; 3_000_000]).expect("write");
    let child = std::process::Command::new(sys("cmd.exe"))
        .args(["/d", "/c", "exit 0"])
        .status();
    assert!(child.expect("child").success());
}

/// A worker in a job of its own (dropping the job ends the worker).
struct Worker {
    job: Job,
    child: Child,
    lines: Receiver<String>,
}

impl Worker {
    fn start(file: &std::path::Path) -> Self {
        let job = Job::new_kill_on_close().expect("job");
        let empty = job.accounting().expect("accounting of an empty job");
        assert_eq!(empty, JobAccounting::default());
        let mut c = std::process::Command::new(std::env::current_exe().expect("exe"));
        c.args([
            "--exact",
            "the_job_accounting_reports_cpu_io_and_processes_after_the_process_ended",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(WORKER, file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
        let mut child = spawn_in_job(&job, &mut c).expect("spawn");
        let out = BufReader::new(child.stdout.take().expect("stdout"));
        let (to, lines) = channel();
        // ends with the worker, at the latest when its job is dropped
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                let _ = to.send(line);
            }
        });
        Worker { job, child, lines }
    }

    fn times(&self) -> CpuTimes {
        CpuTimes::of(self.child.as_handle()).expect("reference reading")
    }

    fn tell(&mut self) {
        let to = self.child.stdin.as_mut().expect("stdin");
        to.write_all(b"next\n").expect("tell the worker");
    }

    /// Lets the worker run until the REFERENCE shows `ms`, then puts it to rest.
    fn work_until(&mut self, ms: u64) {
        let started = Instant::now();
        // both kinds have to be there, or a reading without one of them could not be told apart
        let enough =
            |t: CpuTimes| t.total_ms() >= ms && t.user.min(t.kernel) >= EACH_KIND_MS * UNITS_PER_MS;
        while !enough(self.times()) {
            assert!(
                started.elapsed() < WORK_LIMIT,
                "the trial could not be set up: Windows charged {:?} instead of {ms} ms within {WORK_LIMIT:?}; this says nothing about the accounting",
                self.times()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        self.tell();
        while !(self.lines.recv_timeout(WORK_LIMIT))
            .expect("the worker comes to rest in time")
            .contains(AT_REST)
        {}
    }

    /// Lets the worker finish; bounded like every other step.
    fn finish(&mut self) {
        self.tell();
        let started = Instant::now();
        let status = loop {
            if let Some(s) = self.child.try_wait().expect("wait") {
                break s;
            }
            assert!(started.elapsed() < WORK_LIMIT, "the worker does not end");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(status.success(), "{status}");
    }
}

/// Task 052: the accounting of a job is cumulative, survives the end of the process, counts its CPU and its I/O and counts a process that started a child.
/// L-382: the times are compared with `GetProcessTimes` of the same process, not with the length of a loop: how much CPU Windows gives or charges within a
/// fixed time is not a property of this code.
#[test]
fn the_job_accounting_reports_cpu_io_and_processes_after_the_process_ended() {
    if let Some(file) = std::env::var_os(WORKER) {
        return cpu_worker(std::path::Path::new(&file));
    }
    let dir = std::env::temp_dir().join(format!("mf-job-acct-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut measured = Worker::start(&dir.join("out.bin"));
    let mut other = Worker::start(&dir.join("other.bin"));
    measured.work_until(WORK_MS);
    // the second worker always does clearly more, so at least one of its times cannot pass for that of the first one
    other.work_until(measured.times().total_ms() + WORK_MS);

    let read = |w: &Worker| {
        let before = w.times();
        let got = w.job.accounting().expect("accounting");
        (before, got, w.times())
    };
    let (before, at_rest, after) = read(&measured);
    println!("measured {before:?} {at_rest:?} {after:?}");
    agrees(before, &at_rest, after).expect("the accounting of the measured process");
    assert!(
        at_rest.user_ms > 0 && at_rest.kernel_ms > 0,
        "the worker used both kinds of time: {at_rest:?}"
    );
    let (other_before, other_got, other_after) = read(&other);
    agrees(other_before, &other_got, other_after).expect("the accounting of the other process");
    assert!(
        agrees(other_before, &at_rest, other_after).is_err(),
        "the times of another process are not taken for its own: {at_rest:?} {other_before:?}"
    );

    measured.finish();
    let end = measured.times();
    let a = measured.job.accounting().expect("accounting after the end");
    println!("after the end {end:?} {a:?}");
    assert!(
        a.user_ms + a.kernel_ms >= REQUIRED_MS,
        "the work is counted: {a:?}"
    );
    assert!(
        a.user_ms >= end.user / UNITS_PER_MS && a.kernel_ms >= end.kernel / UNITS_PER_MS,
        "nothing is lost when the process ends: {a:?} {end:?}"
    );
    assert!(
        a.write_bytes >= 3_000_000,
        "the file write is counted: {a:?}"
    );
    assert!(
        a.total_processes >= 2,
        "the child process is counted: {a:?}"
    );
    drop((measured, other));
    let _ = std::fs::remove_dir_all(&dir);
}
