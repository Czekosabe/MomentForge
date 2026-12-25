//! Test tool (Task 054, never distributed, never started by the product): a REAL OS process that hosts the replay engine on the built-in generator, so that a
//! test can kill it like a crash and start another one on the same folders. Nothing is captured; the source is the generator.
//!
//! Arguments: `--ffmpeg P --ffprobe P --root DIR --library DIR --clips DIR --history S --session N [--call-log P] [--export-budget BYTES]`.
//! Commands, one per line on stdin: `save <seconds>`, `stats`, `restart` (switch off and on: a new session), `stop` (clean end). Answers on stdout:
//! `READY`, `ACCEPTED <id> <t_us>`, `DONE <id> ok|fail <code> <path-or->`, `STATS state=<..> encoder_pid=<..> starts=<..> accepted=<..> pinned=<..> active=<..>`,
//! `STOPPED leftover=<n>`. When stdin ends the host stops cleanly.
use replay_engine::synth::SynthProvider;
use replay_engine::{EncoderKind, Engine, EngineConfig, ExportStrategy, SaveHandle};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter()
        .position(|x| x == name)
        .and_then(|i| a.get(i + 1).cloned())
}

fn say(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
    let _ = o.flush();
}

fn config() -> EngineConfig {
    let need = |k: &str| PathBuf::from(arg(k).unwrap_or_else(|| panic!("missing {k}")));
    let history: u64 = arg("--history").and_then(|v| v.parse().ok()).unwrap_or(30);
    EngineConfig {
        ffmpeg: need("--ffmpeg"),
        ffprobe: need("--ffprobe"),
        root: need("--root"),
        library_roots: vec![need("--library")],
        width: 640,
        height: 360,
        fps: 60,
        tracks: vec!["game".into(), "messenger".into(), "microphone".into()],
        video_kbps: 4000,
        encoder: EncoderKind::Nvenc,
        fragment_seconds: 1,
        history: Duration::from_secs(history),
        max_bytes: 400 * 1024 * 1024,
        max_segments: 200,
        max_saves: 4,
        tail_wait: Duration::from_secs(6),
        export_budget_bytes: arg("--export-budget")
            .and_then(|v| v.parse().ok())
            .unwrap_or(2 * 1024 * 1024 * 1024),
        call_log: arg("--call-log").map(PathBuf::from),
        keep_buffer: false,
        verify_encoder: true,
        strategy: ExportStrategy::Exact,
    }
}

fn start(session: u64) -> Engine {
    let (p, _ctl) = SynthProvider::new(640, 360, 60, 3, None, Duration::from_millis(1500), session);
    Engine::start(
        config(),
        Box::new(p.with_session((session % 250) as u8 + 1)),
    )
    .expect("engine start")
}

fn main() {
    let clips = PathBuf::from(arg("--clips").expect("--clips"));
    let mut session: u64 = arg("--session").and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut engine = start(session);
    let mut running: Vec<SaveHandle> = Vec::new();
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    say("READY");
    let mut input_open = true;
    loop {
        let mut still = Vec::new();
        for h in running.drain(..) {
            match h.try_report() {
                Some(r) if r.failure.is_none() && r.path.is_some() => say(&format!(
                    "DONE {} ok - {}",
                    h.id.0,
                    r.path
                        .as_ref()
                        .map_or(String::new(), |p| p.display().to_string())
                )),
                Some(r) => say(&format!(
                    "DONE {} fail {} -",
                    h.id.0,
                    r.failure.unwrap_or_default()
                )),
                None => still.push(h),
            }
        }
        running = still;
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                let mut it = line.split_whitespace();
                match it.next() {
                    Some("save") => {
                        let secs: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(10);
                        match engine.request_save(
                            std::time::Instant::now(),
                            Duration::from_secs(secs),
                            &clips,
                        ) {
                            Ok(h) => {
                                say(&format!("ACCEPTED {} {}", h.id.0, h.t_us));
                                running.push(h);
                            }
                            Err(e) => say(&format!("REFUSED {e:?}")),
                        }
                    }
                    Some("stats") => {
                        let s = engine.stats();
                        say(&format!(
                            "STATS state={:?} encoder_pid={:?} starts={} accepted={} pinned={} active={} available_ms={}",
                            engine.state(),
                            s.encoder_pid,
                            s.encoder_starts,
                            s.fragments_accepted,
                            s.pinned_segments,
                            s.active_saves,
                            s.available_history_us / 1000
                        ));
                    }
                    Some("restart") => {
                        let st = engine.stop(Duration::from_secs(30));
                        say(&format!("STOPPED leftover={}", st.leftover_files));
                        session += 1;
                        engine = start(session);
                        say("READY");
                    }
                    Some("stop") => break,
                    _ => {}
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                input_open = false;
            }
        }
        if !input_open && running.is_empty() {
            break;
        }
    }
    let st = engine.stop(Duration::from_secs(30));
    say(&format!("STOPPED leftover={}", st.leftover_files));
}
