//! `mf-gamedisc` — command-line front end of Game Discovery (Task 025). Read-only: it lists, explains and watches; it never captures, injects,
//! elevates or contacts the network. The only file it writes is the rules file, and only through `rules add|remove`.
//!
//! ```text
//! mf-gamedisc snapshot [--rules FILE] [--json] [--titles] [--all]
//! mf-gamedisc watch    [--rules FILE] [--interval-ms 1000] [--seconds 30] [--json] [--titles] [--pin-exe PATH]
//! mf-gamedisc installed [--json]
//! mf-gamedisc explain --pid N [--rules FILE]
//! mf-gamedisc rules list|add|remove [--rules FILE] …
//! ```
//! Window titles are private text: they are printed only with `--titles`.
#![deny(unsafe_code)]

use game_discovery::classify::{Candidate, Classifier, Kind};
use game_discovery::installed::{AdapterReport, AdapterStatus, InstalledIndex, RealFs, discover};
use game_discovery::json::quote;
use game_discovery::model::Snapshot;
use game_discovery::rules::{Matcher, Policy, Rule, RuleSet};
use game_discovery::tracker::{Event, Selection, Tracker, TrackerConfig};
use game_discovery::win;
use std::path::PathBuf;
use std::time::{Duration, Instant};

type Res<T> = Result<T, String>;

struct Args(Vec<String>);

impl Args {
    fn value(&self, key: &str) -> Option<&str> {
        self.0
            .windows(2)
            .find(|w| w[0] == key)
            .map(|w| w[1].as_str())
    }
    fn flag(&self, key: &str) -> bool {
        self.0.iter().any(|a| a == key)
    }
    fn num<T: std::str::FromStr>(&self, key: &str, default: T) -> Res<T> {
        match self.value(key) {
            None => Ok(default),
            Some(v) => v
                .parse()
                .map_err(|_| format!("{key}: not a valid number: {v}")),
        }
    }
}

fn default_rules_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("MomentForge").join("game-rules.mfr")
}

fn rules_path(a: &Args) -> PathBuf {
    a.value("--rules")
        .map(PathBuf::from)
        .unwrap_or_else(default_rules_path)
}

fn load_rules(a: &Args) -> Res<RuleSet> {
    RuleSet::load(&rules_path(a)).map_err(|e| e.to_string())
}

fn load_installed() -> (InstalledIndex, Vec<AdapterReport>) {
    discover(&RealFs, &win::discovery_env())
}

fn status_text(s: &AdapterStatus) -> String {
    match s {
        AdapterStatus::Verified { games } => format!("verified, {games} game(s)"),
        AdapterStatus::NotInstalled => "not installed".into(),
        AdapterStatus::Unsupported { reason } => format!("UNSUPPORTED — {reason}"),
        AdapterStatus::Failed(e) => format!("FAILED — {e}"),
    }
}

fn cand_json(c: &Candidate, titles: bool) -> String {
    let ev: Vec<String> = c.evidence.iter().map(|e| quote(&e.to_string())).collect();
    let notes: Vec<String> = c.notes.iter().map(|n| quote(&n.to_string())).collect();
    let win = match &c.window {
        Some(w) => format!(
            "{{\"hwnd\":{},\"class\":{},\"width\":{},\"height\":{},\"fullscreen_like\":{},\"minimized\":{},\"foreground\":{}{}}}",
            w.hwnd,
            quote(&w.class),
            w.width,
            w.height,
            w.fullscreen_like,
            w.minimized,
            w.foreground,
            if titles {
                format!(",\"title\":{}", quote(&w.title))
            } else {
                String::new()
            }
        ),
        None => "null".into(),
    };
    format!(
        "{{\"pid\":{},\"created\":{},\"exe\":{},\"path\":{},\"kind\":{},\"policy\":{},\"auto_eligible\":{},\"manual_eligible\":{},\"group_pid\":{},\"helpers\":{},\"evidence\":[{}],\"notes\":[{}],\"window\":{}}}",
        c.identity.pid,
        c.identity.created,
        quote(&c.exe_name),
        c.image_path
            .as_deref()
            .map(quote)
            .unwrap_or_else(|| "null".into()),
        quote(c.kind.as_str()),
        quote(c.policy.as_str()),
        c.auto_eligible,
        c.manual_eligible,
        c.group.pid,
        c.helper_total,
        ev.join(","),
        notes.join(","),
        win
    )
}

fn print_candidate(c: &Candidate, titles: bool) {
    // a launcher is never a source: its policy is not shown (it would only suggest that it could be recorded)
    let policy = if matches!(c.kind, Kind::Game | Kind::Possible) {
        c.policy.as_str()
    } else {
        "-"
    };
    let flag = if c.auto_eligible {
        "AUTO"
    } else if c.manual_eligible {
        "manual"
    } else {
        "-"
    };
    println!(
        "{:>7}  {:<8} {:<11} {:<6} {}{}",
        c.identity.pid,
        c.kind.as_str(),
        policy,
        flag,
        c.display_name(),
        if c.helper_total > 0 {
            format!("  (+{} helper process(es))", c.helper_total)
        } else {
            String::new()
        }
    );
    for e in &c.evidence {
        println!("{:>9}evidence: {e}", "");
    }
    for n in &c.notes {
        println!("{:>9}note: {n}", "");
    }
    if let (true, Some(w)) = (titles, &c.window) {
        println!(
            "{:>9}window: class '{}' title '{}' {}x{}{}",
            "",
            w.class,
            w.title,
            w.width,
            w.height,
            if w.foreground { " [foreground]" } else { "" }
        );
    }
}

fn cmd_snapshot(a: &Args) -> Res<()> {
    let rules = load_rules(a)?;
    let (installed, _) = load_installed();
    let t0 = Instant::now();
    let snap = win::take_snapshot();
    let t1 = Instant::now();
    let class = Classifier::new(&rules, &installed).classify(&snap);
    let t2 = Instant::now();
    let titles = a.flag("--titles");
    if a.flag("--json") {
        let items: Vec<String> = class
            .candidates
            .iter()
            .filter(|c| a.flag("--all") || c.kind != Kind::Launcher)
            .map(|c| cand_json(c, titles))
            .collect();
        println!(
            "{{\"processes\":{},\"windows\":{},\"capturable_windows\":{},\"complete\":{},\"snapshot_ms\":{:.2},\"classify_ms\":{:.2},\"candidates\":[{}]}}",
            class.stats.processes,
            class.stats.windows,
            class.stats.capturable_windows,
            snap.complete,
            (t1 - t0).as_secs_f64() * 1000.0,
            (t2 - t1).as_secs_f64() * 1000.0,
            items.join(",")
        );
        return Ok(());
    }
    println!(
        "{} processes, {} windows ({} capturable){}; snapshot {:.1} ms, classification {:.2} ms; {} rule(s), {} installed game(s) known",
        class.stats.processes,
        class.stats.windows,
        class.stats.capturable_windows,
        if snap.complete { "" } else { " — INCOMPLETE" },
        (t1 - t0).as_secs_f64() * 1000.0,
        (t2 - t1).as_secs_f64() * 1000.0,
        rules.len(),
        installed.len()
    );
    let shown: Vec<&Candidate> = class
        .candidates
        .iter()
        .filter(|c| a.flag("--all") || c.kind != Kind::Launcher)
        .collect();
    if shown.is_empty() {
        println!("no game candidates");
    }
    for c in shown {
        print_candidate(c, titles);
    }
    Ok(())
}

fn event_line(e: &Event, json: bool, ms: u64) -> String {
    let (kind, detail) = match e {
        Event::Started {
            identity,
            name,
            kind,
            auto_eligible,
        } => (
            "started",
            format!(
                "{identity} {name} kind={} auto_eligible={auto_eligible}",
                kind.as_str()
            ),
        ),
        Event::Ended {
            identity,
            name,
            reason,
        } => ("ended", format!("{identity} {name} reason={reason:?}")),
        Event::Reclassified {
            identity,
            kind,
            policy,
            auto_eligible,
        } => (
            "reclassified",
            format!(
                "{identity} kind={} policy={} auto_eligible={auto_eligible}",
                kind.as_str(),
                policy.as_str()
            ),
        ),
        Event::SelectionChanged { from, to } => (
            "selection",
            format!("{} -> {}", sel_text(from), sel_text(to)),
        ),
        Event::SnapshotIncomplete => ("snapshot-incomplete", "sessions kept".into()),
        Event::SessionLimit => ("session-limit", "new candidate ignored".into()),
    };
    if json {
        format!(
            "{{\"t_ms\":{ms},\"event\":{},\"detail\":{}}}",
            quote(kind),
            quote(&detail)
        )
    } else {
        format!("[{ms:>7} ms] {kind:<12} {detail}")
    }
}

fn sel_text(s: &Selection) -> String {
    match s {
        Selection::Idle => "idle".into(),
        Selection::Active { identity, via, .. } => format!("active {identity} via {via:?}"),
        Selection::Ambiguous(v) => format!(
            "AMBIGUOUS {}",
            v.iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ),
        Selection::PinnedUnavailable { .. } => "pinned app not running".into(),
    }
}

fn cmd_watch(a: &Args) -> Res<()> {
    let rules = load_rules(a)?;
    let (installed, _) = load_installed();
    let interval = Duration::from_millis(a.num("--interval-ms", 1000u64)?.clamp(100, 60_000));
    let seconds: u64 = a.num("--seconds", 30)?;
    let json = a.flag("--json");
    let mut tracker = Tracker::new(TrackerConfig::default());
    if let Some(p) = a.value("--pin-exe") {
        tracker.pin_app(p);
    }
    let end = Instant::now() + Duration::from_secs(seconds);
    let (mut snap_ms, mut class_ms): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    let mut next = Instant::now();
    let origin = Instant::now();
    let mut last_processes: usize;
    loop {
        let t0 = Instant::now();
        let snap: Snapshot = win::take_snapshot();
        let t1 = Instant::now();
        let class = Classifier::new(&rules, &installed).classify(&snap);
        let t2 = Instant::now();
        let events = tracker.update(&class, &snap);
        snap_ms.push((t1 - t0).as_secs_f64() * 1000.0);
        class_ms.push((t2 - t1).as_secs_f64() * 1000.0);
        for e in &events {
            println!(
                "{}",
                event_line(e, json, origin.elapsed().as_millis() as u64)
            );
        }
        last_processes = class.stats.processes;
        next += interval;
        let now = Instant::now();
        if now >= end {
            break;
        }
        if next > now {
            std::thread::sleep((next - now).min(end - now));
        } else {
            next = now; // we fell behind: do not burst to catch up
        }
    }
    let stat = |v: &mut Vec<f64>| -> (f64, f64, f64) {
        v.sort_by(|x, y| x.total_cmp(y));
        let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
        let p95 = v
            .get(((v.len() as f64 * 0.95).ceil() as usize).saturating_sub(1))
            .copied()
            .unwrap_or(0.0);
        (mean, p95, v.last().copied().unwrap_or(0.0))
    };
    let n = snap_ms.len();
    let (sm, sp, sx) = stat(&mut snap_ms);
    let (cm, cp, cx) = stat(&mut class_ms);
    let sessions = tracker.sessions().count();
    let stats = last_processes;
    if json {
        println!(
            "{{\"summary\":{{\"snapshots\":{n},\"interval_ms\":{},\"snapshot_ms\":{{\"mean\":{sm:.3},\"p95\":{sp:.3},\"max\":{sx:.3}}},\"classify_ms\":{{\"mean\":{cm:.3},\"p95\":{cp:.3},\"max\":{cx:.3}}},\"sessions\":{sessions},\"processes\":{stats}}}}}",
            interval.as_millis()
        );
    } else {
        println!(
            "-- {n} snapshots every {} ms; snapshot mean/p95/max {sm:.2}/{sp:.2}/{sx:.2} ms; classify {cm:.3}/{cp:.3}/{cx:.3} ms; {sessions} session(s) at the end; {stats} processes",
            interval.as_millis()
        );
    }
    Ok(())
}

fn cmd_installed(a: &Args) -> Res<()> {
    let (idx, reps) = load_installed();
    if a.flag("--json") {
        let r: Vec<String> = reps
            .iter()
            .map(|r| format!("{{\"store\":{},\"status\":{},\"stale_dropped\":{},\"tools_skipped\":{},\"unreadable\":{}}}", quote(r.store), quote(&status_text(&r.status)), r.stale_dropped, r.tools_skipped, r.unreadable))
            .collect();
        let g: Vec<String> = idx
            .games()
            .iter()
            .map(|g| {
                format!(
                    "{{\"store\":{},\"id\":{},\"name\":{},\"dir\":{}}}",
                    quote(g.store),
                    quote(&g.id),
                    quote(&g.name),
                    quote(&g.install_dir)
                )
            })
            .collect();
        println!(
            "{{\"adapters\":[{}],\"games\":[{}]}}",
            r.join(","),
            g.join(",")
        );
        return Ok(());
    }
    for r in &reps {
        println!(
            "{:<26} {}{}",
            r.store,
            status_text(&r.status),
            if r.stale_dropped + r.tools_skipped + r.unreadable > 0 {
                format!(
                    "  [stale {}, tools {}, unreadable {}]",
                    r.stale_dropped, r.tools_skipped, r.unreadable
                )
            } else {
                String::new()
            }
        );
    }
    for g in idx.games() {
        println!("  {:<12} {:<40} {}", g.store, g.name, g.install_dir);
    }
    Ok(())
}

fn cmd_explain(a: &Args) -> Res<()> {
    let pid: u32 = a
        .value("--pid")
        .ok_or("--pid N is required")?
        .parse()
        .map_err(|_| "--pid: not a number")?;
    let rules = load_rules(a)?;
    let (installed, _) = load_installed();
    let snap = win::take_snapshot();
    let p = snap
        .process(pid)
        .ok_or_else(|| format!("no process with PID {pid}"))?;
    let wins: Vec<&game_discovery::WindowInfo> =
        snap.windows.iter().filter(|w| w.pid == pid).collect();
    let parent = snap.process(p.parent_pid).map(|x| x.exe_name.as_str());
    let c = Classifier::new(&rules, &installed).classify_process(p, &wins, parent, snap.foreground);
    print_candidate(&c, a.flag("--titles"));
    if c.evidence.is_empty() {
        println!("{:>9}no evidence of any kind", "");
    }
    Ok(())
}

fn cmd_rules(a: &Args) -> Res<()> {
    let sub = a.0.first().map(String::as_str).unwrap_or("list");
    let rest = Args(a.0.iter().skip(1).cloned().collect());
    let path = rules_path(&rest);
    let mut set = RuleSet::load(&path).map_err(|e| e.to_string())?;
    match sub {
        "list" => {
            println!("{} ({} rule(s))", path.display(), set.len());
            for (i, r) in set.rules().iter().enumerate() {
                let m = &r.matcher;
                let mut parts = Vec::new();
                for (k, v) in [
                    ("exe_path", &m.exe_path),
                    ("dir", &m.dir),
                    ("exe_name", &m.exe_name),
                    ("window_class", &m.window_class),
                    ("title_prefix", &m.title_prefix),
                    ("parent_exe", &m.parent_exe),
                ] {
                    if let Some(v) = v {
                        parts.push(format!("{k}={v}"));
                    }
                }
                println!(
                    "{i:>3}  {:<11} '{}'  {}",
                    r.policy.as_str(),
                    r.label,
                    parts.join("  ")
                );
            }
        }
        "add" => {
            let policy = Policy::parse(rest.value("--policy").ok_or(
                "--policy auto|manual-only|ignore|block|video-only|audio-only is required",
            )?)
            .ok_or("--policy: unknown value")?;
            let mut m = Matcher {
                exe_path: rest.value("--exe-path").map(String::from),
                dir: rest.value("--dir").map(String::from),
                exe_name: rest.value("--exe-name").map(String::from),
                window_class: rest.value("--window-class").map(String::from),
                title_prefix: rest.value("--title-prefix").map(String::from),
                parent_exe: rest.value("--parent-exe").map(String::from),
            };
            let mut label = rest.value("--label").map(String::from);
            if let Some(exe) = rest.value("--from-exe") {
                // "add an application that is not running": by its executable (REQ-SRC-01 mode 4)
                let p = std::path::Path::new(exe);
                if !p.is_file() {
                    return Err(format!("--from-exe: not an existing file: {exe}"));
                }
                m.exe_path = Some(exe.to_string());
                label.get_or_insert_with(|| {
                    p.file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                });
            }
            let i = set
                .add(Rule {
                    label: label.unwrap_or_default(),
                    policy,
                    matcher: m,
                })
                .map_err(|e| e.to_string())?;
            set.save(&path).map_err(|e| e.to_string())?;
            println!("rule {i} added ({})", path.display());
        }
        "remove" => {
            let i: usize = rest
                .value("--index")
                .ok_or("--index N is required")?
                .parse()
                .map_err(|_| "--index: not a number")?;
            set.remove(i).ok_or("no such rule")?;
            set.save(&path).map_err(|e| e.to_string())?;
            println!("rule {i} removed ({})", path.display());
        }
        other => return Err(format!("unknown rules command '{other}' (list|add|remove)")),
    }
    Ok(())
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = argv.first().cloned() else {
        eprintln!(
            "usage: mf-gamedisc snapshot|watch|installed|explain|rules … (see the file header)"
        );
        std::process::exit(2);
    };
    let a = Args(argv.into_iter().skip(1).collect());
    let r = match cmd.as_str() {
        "snapshot" => cmd_snapshot(&a),
        "watch" => cmd_watch(&a),
        "installed" => cmd_installed(&a),
        "explain" => cmd_explain(&a),
        "rules" => cmd_rules(&a),
        other => Err(format!("unknown command '{other}'")),
    };
    if let Err(e) = r {
        eprintln!("mf-gamedisc: {e}");
        std::process::exit(1);
    }
}
