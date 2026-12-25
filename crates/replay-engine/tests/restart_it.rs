//! Task 054: crash, restart and failure of REAL OS processes (the host example: the engine on the built-in generator; nothing is captured).
//!
//! The host is killed while an export is running, its leftovers are damaged on top (a corrupted init segment, a lost index), and a new host starts on the
//! same folders. The library must hold only finished clips, the earlier good clip must be byte-identical, no process of the dead host may outlive it, and the
//! new session must hold nothing of the old one. Then the history encoder of the new host is killed (an own child, by the pid the host reports), the session
//! must report a fault and the explicit restart must give a working session again.
mod common;

use replay_engine::verify::{check_sequence, read_frames};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

fn host_exe() -> PathBuf {
    let me = std::env::current_exe().expect("exe");
    for a in me.ancestors() {
        for sub in ["examples", "release/examples", "debug/examples"] {
            let p = a.join(sub).join("replay_host.exe");
            if p.is_file() {
                return p;
            }
        }
    }
    panic!("build the host first: cargo build --release -p replay-engine --example replay_host");
}

struct Host {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    lines: Vec<String>,
}

impl Host {
    fn spawn(cfg: &replay_engine::EngineConfig, clips: &Path, session: u64) -> Host {
        let mut child = Command::new(host_exe())
            .arg("--ffmpeg")
            .arg(&cfg.ffmpeg)
            .arg("--ffprobe")
            .arg(&cfg.ffprobe)
            .arg("--root")
            .arg(&cfg.root)
            .arg("--library")
            .arg(&cfg.library_roots[0])
            .arg("--clips")
            .arg(clips)
            .args(["--history", "30", "--session", &session.to_string()])
            .args(cfg.call_log.iter().flat_map(|p| {
                [
                    std::ffi::OsString::from("--call-log"),
                    p.clone().into_os_string(),
                ]
            }))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("host");
        let out = child.stdout.take().expect("stdout");
        let stdin = child.stdin.take().expect("stdin");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Host {
            child,
            stdin,
            rx,
            lines: Vec::new(),
        }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").expect("send");
        self.stdin.flush().expect("flush");
    }

    /// The next line that starts with `prefix` (other lines are kept in `lines`).
    fn wait(&mut self, prefix: &str, limit: Duration) -> String {
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left.max(Duration::from_millis(1))) {
                Ok(l) if l.starts_with(prefix) => return l,
                Ok(l) => self.lines.push(l),
                Err(_) => panic!("no '{prefix}' within {limit:?}; saw {:?}", self.lines),
            }
        }
    }

    fn stats(&mut self) -> String {
        self.send("stats");
        self.wait("STATS", Duration::from_secs(10))
    }

    fn wait_history(&mut self, ms: u64, limit: Duration) {
        let end = Instant::now() + limit;
        loop {
            let s = self.stats();
            let got: u64 = s
                .split("available_ms=")
                .nth(1)
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            if got >= ms {
                return;
            }
            assert!(
                Instant::now() < end,
                "history {got} ms < {ms} ms in time: {s}"
            );
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split(&format!("{key}="))
        .nth(1)
        .and_then(|v| v.split_whitespace().next())
        .unwrap_or("")
}

fn processes_named(name: &str) -> usize {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("IMAGENAME eq {name}"), "/NH"])
        .output()
        .expect("tasklist");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.to_ascii_lowercase().contains(&name.to_ascii_lowercase()))
        .count()
}

fn files_below(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                files_below(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

/// The path of a DONE <id> ok - <path> line (the path may hold spaces).
fn path_of(line: &str) -> String {
    line.splitn(5, ' ').nth(4).expect("path").trim().to_string()
}

fn hash_of(p: &Path) -> u64 {
    replay_engine::isobmff::fnv1a(&std::fs::read(p).expect("read"))
}

#[test]
#[ignore = "real FFmpeg/NVENC, real host processes, ~4 minutes; scripts/test-replay-engine.ps1 -Target restart"]
fn a_crashed_host_leaves_the_library_clean_and_the_next_one_starts_fresh_then_an_encoder_failure_ends_only_its_session()
 {
    let work = common::work_dir("restart");
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let cfg = common::config(&work.join("buffer"), &library, &call_log);
    let ffmpeg_before = processes_named("ffmpeg.exe");

    // ---- host 1: one good clip, then a crash during the next export
    let mut h1 = Host::spawn(&cfg, &clips, 1);
    h1.wait("READY", Duration::from_secs(30));
    h1.wait_history(22_000, Duration::from_secs(60));
    h1.send("save 8");
    let acc = h1.wait("ACCEPTED", Duration::from_secs(10));
    let id_a = acc.split_whitespace().nth(1).expect("id").to_string();
    let done = h1.wait("DONE", Duration::from_secs(120));
    assert!(done.contains(" ok "), "{done}");
    let a_path = PathBuf::from(path_of(&done));
    assert!(
        a_path.is_file(),
        "clip A is not at the reported path: {done}"
    );
    let a_hash = hash_of(&a_path);
    println!("RESTART clip A {id_a}: {a_path:?} hash {a_hash:016x}");
    h1.send("save 15");
    h1.wait("ACCEPTED", Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(1200));
    h1.child.kill().expect("kill the host (a crash)");
    let _ = h1.child.wait();
    // no process of the dead host may outlive it: the Job Object ends the encoder and the export processes
    let end = Instant::now() + Duration::from_secs(15);
    while processes_named("ffmpeg.exe") > ffmpeg_before && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(250));
    }
    let orphans = processes_named("ffmpeg.exe").saturating_sub(ffmpeg_before);
    println!("RESTART orphaned ffmpeg processes after the crash: {orphans}");
    assert_eq!(orphans, 0, "no orphaned process of the crashed host");
    let mut all = Vec::new();
    files_below(&library, &mut all);
    let names: Vec<String> = all
        .iter()
        .map(|p| p.file_name().expect("n").to_string_lossy().to_string())
        .collect();
    println!("RESTART library after the crash: {names:?}");
    assert_eq!(
        all.len(),
        1,
        "only the finished clip is in the library: {names:?}"
    );
    assert_eq!(all[0], a_path);
    assert_eq!(hash_of(&a_path), a_hash, "the good clip is byte-identical");

    // ---- damage the leftovers of the dead host on top: a corrupted init segment and a lost index
    let damaged_at = Instant::now();
    let mut leftovers = Vec::new();
    files_below(&work.join("buffer"), &mut leftovers);
    println!("RESTART stale buffer files: {}", leftovers.len());
    assert!(
        !leftovers.is_empty(),
        "the crash left the private buffer behind (that is what the restart must handle)"
    );
    for p in &leftovers {
        match p.file_name().and_then(|n| n.to_str()) {
            Some("init.mp4") => std::fs::write(p, b"damaged init").expect("damage"),
            Some(n) if n.starts_with("index") => std::fs::remove_file(p).expect("remove index"),
            _ => {}
        }
    }

    // ---- host 2 on the same folders: starts fresh, never publishes anything of the old session
    let mut h2 = Host::spawn(&cfg, &clips, 2);
    h2.wait("READY", Duration::from_secs(30));
    h2.wait_history(22_000, Duration::from_secs(60));
    let stale_left = {
        let mut v = Vec::new();
        files_below(&work.join("buffer"), &mut v);
        v.iter().filter(|p| leftovers.contains(p)).count()
    };
    // A leftover folder written less than 30 s ago may belong to ANOTHER running instance: the sweep leaves it alone (guard::sweep_stale). So right after
    // a crash the leftovers stay on disk (bounded: the history limit) until a later start; they are never reused and never published.
    println!(
        "RESTART stale files still present right after the quick restart (protected by the 30 s rule): {stale_left}"
    );
    assert!(
        stale_left > 0,
        "the 30 s protection of a possibly running instance is part of the contract"
    );
    h2.send("save 8");
    h2.wait("ACCEPTED", Duration::from_secs(10));
    let done = h2.wait("DONE", Duration::from_secs(120));
    assert!(done.contains(" ok "), "{done}");
    let c_path = PathBuf::from(path_of(&done));
    let frames = read_frames(&cfg.ffmpeg, &c_path, Some(&call_log)).expect("decode C");
    let seq = check_sequence(&frames);
    let session_number: u64 = 2; // the second session of this folder
    let session2 = (session_number % 250) as u8 + 1;
    println!(
        "RESTART clip C: {seq:?}, sessions {:?}",
        frames
            .iter()
            .map(|f| f.session)
            .collect::<std::collections::BTreeSet<_>>()
    );
    assert_eq!(
        (seq.gaps, seq.repeats, seq.unreadable, seq.out_of_order),
        (0, 0, 0, 0)
    );
    assert!(
        frames.iter().all(|f| f.session == Some(session2)),
        "nothing of the dead session is in the new clip"
    );
    assert_eq!(
        hash_of(&a_path),
        a_hash,
        "clip A is untouched by the restart"
    );

    // ---- the history encoder of host 2 is killed (an own child, by the pid the host reports)
    let st = h2.stats();
    let pid = field(&st, "encoder_pid")
        .trim_start_matches("Some(")
        .trim_end_matches(')')
        .to_string();
    assert!(pid.parse::<u32>().is_ok(), "{st}");
    let _ = Command::new("taskkill")
        .args(["/PID", &pid, "/F"])
        .output()
        .expect("taskkill");
    let end = Instant::now() + Duration::from_secs(20);
    let faulted = loop {
        let s = h2.stats();
        if s.contains("Fault") || Instant::now() > end {
            break s;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    println!("RESTART after the encoder was killed: {faulted}");
    assert!(
        faulted.contains("Fault"),
        "a killed encoder is a fault, never a quiet success: {faulted}"
    );
    assert_eq!(
        field(&faulted, "starts"),
        "1",
        "the history encoder is not restarted inside a session"
    );
    // the explicit restart (the user switches it off and on) gives a working session; by now the leftovers are older than 30 s and are swept
    std::thread::sleep(Duration::from_secs(36).saturating_sub(damaged_at.elapsed()));
    h2.send("restart");
    h2.wait("STOPPED", Duration::from_secs(60));
    h2.wait("READY", Duration::from_secs(30));
    h2.wait_history(14_000, Duration::from_secs(60));
    let stale_after = {
        let mut v = Vec::new();
        files_below(&work.join("buffer"), &mut v);
        v.iter().filter(|p| leftovers.contains(p)).count()
    };
    println!("RESTART stale files of the first (dead) session after a later start: {stale_after}");
    assert_eq!(
        stale_after, 0,
        "the stale session is removed by a later start"
    );
    h2.send("save 6");
    h2.wait("ACCEPTED", Duration::from_secs(10));
    let done = h2.wait("DONE", Duration::from_secs(120));
    assert!(done.contains(" ok "), "{done}");
    let fin = h2.stats();
    assert_eq!(
        (field(&fin, "pinned"), field(&fin, "active")),
        ("0", "0"),
        "{fin}"
    );
    h2.send("stop");
    let stopped = h2.wait("STOPPED", Duration::from_secs(60));
    assert_eq!(stopped.trim(), "STOPPED leftover=0");
    let _ = h2.child.wait();

    // ---- the end state: only finished clips, A byte-identical, no orphan, a rescan of the folder sees nothing technical
    let mut all = Vec::new();
    files_below(&library, &mut all);
    let names: Vec<String> = all
        .iter()
        .map(|p| p.file_name().expect("n").to_string_lossy().to_string())
        .collect();
    println!("RESTART final library: {names:?}");
    assert_eq!(
        all.len(),
        3,
        "A, C and the clip after the explicit restart: {names:?}"
    );
    assert!(
        names
            .iter()
            .all(|n| n.ends_with(".mp4") && !n.starts_with('.') && !n.contains(".part")),
        "{names:?}"
    );
    assert_eq!(hash_of(&a_path), a_hash);
    assert_eq!(
        processes_named("ffmpeg.exe").saturating_sub(ffmpeg_before),
        0,
        "no orphan at the end"
    );
}
