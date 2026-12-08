//! End-to-end tests against the REAL Windows process and window lists, using `mf-fakewin` (a small non-activating window with a chosen class and
//! title) renamed to look like a game executable. No real game is started, the foreground window of the user is never touched, nothing is captured.
//!
//! Every fake process is owned by a guard that kills and reaps it, and every temporary file lives in a folder this test created.

use game_discovery::classify::{Classifier, Evidence, Kind};
use game_discovery::installed::InstalledIndex;
use game_discovery::model::ProcessIdentity;
use game_discovery::rules::{Matcher, Policy, Rule, RuleSet};
use game_discovery::tracker::{EndReason, Event, Tracker, TrackerConfig};
use game_discovery::win;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct Fake {
    child: Child,
    pid: u32,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("mf-gd-e2e-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create temp dir");
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // only the folder this test created (name prefix and temp-dir parent are checked)
        let ok = self.0.starts_with(std::env::temp_dir())
            && self
                .0
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("mf-gd-e2e-"));
        if ok {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// Copy the fixture to `<dir>/<exe_name>` and start it with the given class/title; returns once its window is visible.
fn spawn_fake(
    dir: &Path,
    exe_name: &str,
    class: &str,
    title: &str,
    seconds: u32,
    x: i32,
    y: i32,
) -> Fake {
    let target = dir.join(exe_name);
    std::fs::copy(env!("CARGO_BIN_EXE_mf-fakewin"), &target).expect("copy fixture");
    let mut child = Command::new(&target)
        .args([
            "--class",
            class,
            "--title",
            title,
            "--seconds",
            &seconds.to_string(),
            "--x",
            &x.to_string(),
            "--y",
            &y.to_string(),
            "--w",
            "400",
            "--h",
            "240",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start fixture");
    let pid = child.id();
    let out = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(out).read_line(&mut line);
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(Duration::from_secs(15)).unwrap_or_default();
    let fake = Fake { child, pid };
    assert!(
        line.starts_with("READY"),
        "the fixture window did not become visible: '{line}'"
    );
    fake
}

fn snapshot_has(pid: u32) -> bool {
    win::take_snapshot().windows.iter().any(|w| w.pid == pid)
}

fn dir_rule(dir: &Path, policy: Policy) -> RuleSet {
    let mut r = RuleSet::new();
    r.add(Rule {
        label: "e2e".into(),
        policy,
        matcher: Matcher {
            dir: Some(dir.to_string_lossy().into_owned()),
            ..Matcher::default()
        },
    })
    .expect("rule");
    r
}

#[test]
fn minecraft_java_is_recognised_from_real_process_and_window_and_another_java_program_is_not() {
    let td = TempDir::new("mc");
    let mc = spawn_fake(&td.0, "javaw.exe", "GLFW30", "Minecraft 1.21.1", 25, 40, 40);
    let td2 = TempDir::new("ide");
    let ide = spawn_fake(
        &td2.0,
        "javaw.exe",
        "SunAwtFrame",
        "Some Java IDE",
        25,
        80,
        80,
    );
    assert!(snapshot_has(mc.pid) && snapshot_has(ide.pid));
    let snap = win::take_snapshot();
    let class = Classifier::new(&RuleSet::new(), &InstalledIndex::default()).classify(&snap);
    let m = class
        .candidates
        .iter()
        .find(|c| c.identity.pid == mc.pid)
        .expect("Minecraft candidate");
    assert_eq!(m.kind, Kind::Game);
    assert!(m.evidence.contains(&Evidence::MinecraftJava));
    assert!(m.auto_eligible, "{:?}", m.notes);
    assert!(
        m.identity.is_complete(),
        "creation time of a normal process must be readable"
    );
    assert_eq!(m.window.as_ref().map(|w| w.class.as_str()), Some("GLFW30"));
    assert!(
        class.candidates.iter().all(|c| c.identity.pid != ide.pid),
        "a Java program that is not Minecraft must not become a candidate"
    );
}

#[test]
fn lifecycle_start_stability_and_exit_on_the_real_system() {
    let td = TempDir::new("life");
    let rules = dir_rule(&td.0, Policy::Auto);
    let installed = InstalledIndex::default();
    let cfg = TrackerConfig {
        min_stable_ms: 400,
        focus_hysteresis_ms: 400,
        ..TrackerConfig::default()
    };
    let mut tracker = Tracker::new(cfg);
    let fake = spawn_fake(
        &td.0,
        "mygame.exe",
        "UnityWndClass",
        "My Game",
        40,
        120,
        120,
    );
    let mut started: Option<ProcessIdentity> = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && started.is_none() {
        let snap = win::take_snapshot();
        let class = Classifier::new(&rules, &installed).classify(&snap);
        for e in tracker.update(&class, &snap) {
            if let Event::Started { identity, .. } = e
                && identity.pid == fake.pid
            {
                started = Some(identity);
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let id = started.expect("the fake game must be reported as started");
    assert!(id.is_complete());
    // the started session is a real, automatically eligible game with a window (the global selection may belong to a game the user runs)
    let sess = tracker.session(id).expect("the started session exists");
    assert!(sess.auto_eligible && sess.window.is_some() && sess.kind == Kind::Game);
    // kill it: Ended(ProcessExited) must arrive on the next complete snapshot
    drop(fake);
    let mut ended = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && !ended {
        let snap = win::take_snapshot();
        let class = Classifier::new(&rules, &installed).classify(&snap);
        ended = tracker.update(&class, &snap).iter().any(|e| matches!(e, Event::Ended { identity, reason: EndReason::ProcessExited, .. } if *identity == id));
        std::thread::sleep(Duration::from_millis(150));
    }
    assert!(ended, "the exit of the process must be noticed");
    assert!(tracker.session(id).is_none());
}

#[test]
fn two_simultaneous_games_are_two_independent_candidates_and_restart_gets_a_new_identity() {
    let td = TempDir::new("two");
    let rules = dir_rule(&td.0, Policy::Auto);
    let a = spawn_fake(&td.0, "gamea.exe", "ClsA", "Game A", 40, 150, 150);
    let b = spawn_fake(&td.0, "gameb.exe", "ClsB", "Game B", 40, 190, 190);
    let snap = win::take_snapshot();
    let class = Classifier::new(&rules, &InstalledIndex::default()).classify(&snap);
    let ca = class
        .candidates
        .iter()
        .find(|c| c.identity.pid == a.pid)
        .expect("A");
    let cb = class
        .candidates
        .iter()
        .find(|c| c.identity.pid == b.pid)
        .expect("B");
    assert!(ca.auto_eligible && cb.auto_eligible);
    assert_ne!(ca.group, cb.group);
    let first = ca.identity;
    drop(a);
    // the same executable started again: another process, another creation time (and normally another PID)
    let a2 = spawn_fake(&td.0, "gamea.exe", "ClsA", "Game A", 40, 150, 150);
    let snap = win::take_snapshot();
    let class = Classifier::new(&rules, &InstalledIndex::default()).classify(&snap);
    let ca2 = class
        .candidates
        .iter()
        .find(|c| c.identity.pid == a2.pid)
        .expect("A again");
    assert_ne!(
        ca2.identity, first,
        "a restarted game must never look like the old process"
    );
    assert!(
        class.candidates.iter().all(|c| c.identity != first),
        "the old process is gone from the list"
    );
}

#[test]
fn rules_survive_a_restart_and_block_wins_on_the_real_system() {
    let td = TempDir::new("rules");
    let file = td.0.join("rules.mfr");
    let mut rules = dir_rule(&td.0, Policy::Auto);
    rules
        .add(Rule {
            label: "no".into(),
            policy: Policy::Block,
            matcher: Matcher {
                exe_name: Some("blocked.exe".into()),
                ..Matcher::default()
            },
        })
        .expect("block");
    rules.save(&file).expect("save");
    let reloaded = RuleSet::load(&file).expect("load after the 'restart'");
    assert_eq!(reloaded, rules);
    let ok = spawn_fake(&td.0, "fine.exe", "C1", "Fine", 30, 100, 300);
    let bl = spawn_fake(&td.0, "blocked.exe", "C2", "Blocked", 30, 140, 300);
    let snap = win::take_snapshot();
    let class = Classifier::new(&reloaded, &InstalledIndex::default()).classify(&snap);
    assert!(
        class
            .candidates
            .iter()
            .find(|c| c.identity.pid == ok.pid)
            .is_some_and(|c| c.auto_eligible)
    );
    let b = class
        .candidates
        .iter()
        .find(|c| c.identity.pid == bl.pid)
        .expect("listed");
    assert_eq!(b.policy, Policy::Block);
    assert!(!b.auto_eligible && !b.manual_eligible);
}

#[test]
fn polling_does_not_leak_handles_and_stays_cheap() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    fn handles() -> u32 {
        let mut n = 0u32;
        // SAFETY: the pseudo-handle of the current process is always valid; `n` is a live out-parameter.
        unsafe {
            GetProcessHandleCount(GetCurrentProcess(), &mut n);
        }
        n
    }
    let rules = RuleSet::new();
    let installed = InstalledIndex::default();
    let _warm = win::take_snapshot();
    let before = handles();
    let mut worst = Duration::ZERO;
    let mut total = Duration::ZERO;
    const N: u32 = 300;
    for _ in 0..N {
        let t = Instant::now();
        let snap = win::take_snapshot();
        let _ = Classifier::new(&rules, &installed).classify(&snap);
        let d = t.elapsed();
        total += d;
        worst = worst.max(d);
    }
    let after = handles();
    assert!(
        after <= before + 3,
        "handle leak: {before} -> {after} over {N} snapshots"
    );
    assert!(
        total / N < Duration::from_millis(100),
        "mean {:?} per snapshot is far above the measured scale",
        total / N
    );
    assert!(worst < Duration::from_secs(2), "worst {worst:?}");
}
