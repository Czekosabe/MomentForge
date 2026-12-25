//! Test tool (Task 052, never distributed): a counting gate placed in front of FFmpeg / ffprobe.
//!
//! The gate is copied as `ffmpeg.exe` / `ffprobe.exe` into a folder together with a `gate.cfg` sidecar. It reserves one launch slot ATOMICALLY (`create_new` of
//! `<registry>/call-NNNNNN.rec`), refuses to start the real program once the limit is used up (exit code 97, nothing started) and otherwise starts the real
//! program with inherited standard streams, then records the exit code and wall time. Children, control reads, failed attempts and repeats are all launches,
//! and a launch that failed to start still keeps its slot. The application never sees this tool: the limit belongs to the test harness only.
//!
//! gate.cfg lines: `registry=<dir>`, `limit=<n>`, `real_dir=<dir with the real ffmpeg.exe / ffprobe.exe>`, `label=<text>`.
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let me = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => return refuse(&format!("current_exe: {e}")),
    };
    let kind = me
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if kind != "ffmpeg" && kind != "ffprobe" {
        return refuse(&format!(
            "the gate must be named ffmpeg or ffprobe, not '{kind}'"
        ));
    }
    let cfg_path = me.with_file_name("gate.cfg");
    let cfg = match std::fs::read_to_string(&cfg_path) {
        Ok(t) => t,
        Err(e) => return refuse(&format!("gate.cfg: {e}")),
    };
    let get = |k: &str| {
        cfg.lines().find_map(|l| {
            l.strip_prefix(&format!("{k}="))
                .map(|v| v.trim().to_string())
        })
    };
    let (Some(registry), Some(limit), Some(real_dir)) =
        (get("registry"), get("limit"), get("real_dir"))
    else {
        return refuse("gate.cfg needs registry, limit and real_dir");
    };
    let label = get("label").unwrap_or_default();
    let Ok(limit) = limit.parse::<u32>() else {
        return refuse("limit is not a number");
    };
    let registry = PathBuf::from(registry);
    if std::fs::create_dir_all(&registry).is_err() {
        return refuse("registry folder");
    }
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let args: Vec<String> = std::env::args().skip(1).collect();
    // atomic reservation: the first free number up to the limit; `create_new` fails when another process holds it
    let mut slot: Option<(u32, std::fs::File)> = None;
    for n in 1..=limit {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(registry.join(format!("call-{n:06}.rec")))
        {
            Ok(f) => {
                slot = Some((n, f));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return refuse(&format!("registry: {e}")),
        }
    }
    let Some((n, mut rec)) = slot else {
        eprintln!(
            "CALL-LIMIT-REACHED: all {limit} launches of this task are used; {kind} was not started"
        );
        return 97;
    };
    let _ = writeln!(
        rec,
        "slot={n}\nkind={kind}\nlabel={label}\nstarted_unix_ms={started}\npid={}\nargc={}",
        std::process::id(),
        args.len()
    );
    let real = PathBuf::from(real_dir).join(format!("{kind}.exe"));
    let t0 = Instant::now();
    let status = Command::new(&real)
        .args(&args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();
    let wall = t0.elapsed().as_millis();
    let (code, note) = match status {
        Ok(s) => (s.code().unwrap_or(-1), "ran".to_string()),
        Err(e) => (98, format!("not started: {e}")),
    };
    let _ = writeln!(rec, "exit={code}\nwall_ms={wall}\nnote={note}");
    code
}

fn refuse(msg: &str) -> i32 {
    eprintln!("CALL-GATE-ERROR: {msg}");
    99
}
