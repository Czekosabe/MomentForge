//! Fake capture worker for the supervisor integration tests (Task 005): speaks the control protocol without touching any
//! source, window or GPU. Mode (`--fake <mode>`): normal | lose-source | crash | hang | ignore-stop | init-error |
//! garbage | spawn-child (`--child-pid-file F`). `--duration-s N` is honoured like the real worker.

#![deny(unsafe_code)]

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use capture_poc::ipc::{WorkerMsg, format_msg};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn send_raw(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
    let _ = o.flush();
}

fn send(m: &WorkerMsg) {
    send_raw(&format_msg(m));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = arg(&args, "--fake").unwrap_or_else(|| "normal".into());
    let duration = arg(&args, "--duration-s")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(2.0);
    send(&WorkerMsg::Hello {
        pid: std::process::id(),
    });
    if mode == "init-error" {
        send(&WorkerMsg::Error("injected initialisation failure".into()));
        std::process::exit(2);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicU64::new(0));
    let t0 = Instant::now();
    if mode != "ignore-stop" && mode != "hang" {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 64];
            let mut stdin = std::io::stdin().lock();
            loop {
                match stdin.read(&mut b) {
                    Ok(0) | Err(_) => {
                        stop.store(true, Ordering::SeqCst);
                        return;
                    }
                    Ok(n) => {
                        if String::from_utf8_lossy(&b[..n]).contains("STOP") {
                            stop.store(true, Ordering::SeqCst);
                        }
                    }
                }
            }
        });
    }
    {
        let progress = progress.clone();
        std::thread::spawn(move || {
            loop {
                send(&WorkerMsg::Heartbeat {
                    progress: progress.load(Ordering::Relaxed),
                    elapsed_ms: t0.elapsed().as_millis() as u64,
                });
                std::thread::sleep(Duration::from_millis(100));
            }
        });
    }
    let mut child = None;
    if mode == "spawn-child"
        && let Some(f) = arg(&args, "--child-pid-file")
    {
        let c = std::process::Command::new("cmd.exe")
            .args(["/c", "ping", "-n", "60", "127.0.0.1", ">nul"])
            .stdout(std::process::Stdio::null())
            .spawn();
        if let Ok(c) = c {
            let _ = std::fs::write(f, c.id().to_string());
            child = Some(c);
        }
    }
    if mode == "garbage" {
        send_raw("not a protocol line");
        send_raw(&"x".repeat(5000));
        send_raw("HB nope");
    }
    loop {
        if mode == "crash" && t0.elapsed() > Duration::from_millis(300) {
            std::process::abort();
        }
        if (mode == "hang" || mode == "ignore-stop") && t0.elapsed() > Duration::from_millis(300) {
            // stuck: no progress and no reaction to STOP; only termination ends it
            loop {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        if mode == "lose-source" && t0.elapsed() > Duration::from_millis(300) {
            send(&WorkerMsg::Ended {
                reason: "window_gone".into(),
                live_frames: 0,
                leased_textures: 0,
            });
            std::process::exit(0);
        }
        progress.fetch_add(1, Ordering::Relaxed);
        if stop.load(Ordering::SeqCst) {
            send(&WorkerMsg::Ended {
                reason: "cancelled".into(),
                live_frames: 0,
                leased_textures: 0,
            });
            drop(child);
            std::process::exit(0);
        }
        if t0.elapsed().as_secs_f64() >= duration {
            send(&WorkerMsg::Ended {
                reason: "duration_elapsed".into(),
                live_frames: 0,
                leased_textures: 0,
            });
            drop(child);
            std::process::exit(0);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
