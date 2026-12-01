//! `mf-source` — synthetic D3D11 window that generates frames with machine-readable ids (EXPERIMENTAL, P01-A).
//!
//! Usage: mf-source --ready-file F --log-file F [--w 1920 --h 1080 --fps 60 --duration-s 30 --mode animate|static|resize
//!                   --adapter-luid 0x00000000_0x0001XXXX --close-after-s N --borderless-monitor \\.\DISPLAYn]
//! The process has a hard deadline (`--duration-s`, at most 1300 s) and exits by itself.

#![deny(unsafe_code)]

use std::path::PathBuf;

use capture_poc::source::{Mode, SourceConfig, run};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |n: &str, d: f64| {
        arg(&args, n)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(d)
    };
    let mode = match arg(&args, "--mode").as_deref() {
        None | Some("animate") => Mode::Animate,
        Some("static") => Mode::Static,
        Some("resize") => Mode::Resize,
        Some(other) => {
            eprintln!("mf-source: unknown --mode {other:?}");
            std::process::exit(64);
        }
    };
    let duration_s = num("--duration-s", 30.0);
    if !(1.0..=1300.0).contains(&duration_s) {
        eprintln!("mf-source: --duration-s must be 1..=1300");
        std::process::exit(64);
    }
    let (Some(ready), Some(log)) = (arg(&args, "--ready-file"), arg(&args, "--log-file")) else {
        eprintln!("mf-source: --ready-file and --log-file are required");
        std::process::exit(64);
    };
    let cfg = SourceConfig {
        width: num("--w", 1920.0) as u32,
        height: num("--h", 1080.0) as u32,
        fps: (num("--fps", 60.0) as u32).clamp(1, 240),
        duration_s,
        mode,
        adapter_luid: arg(&args, "--adapter-luid"),
        ready_file: PathBuf::from(ready),
        log_file: PathBuf::from(log),
        close_after_s: arg(&args, "--close-after-s").and_then(|v| v.parse().ok()),
        borderless_on_monitor: arg(&args, "--borderless-monitor"),
        scene: arg(&args, "--scene").and_then(|v| capture_poc::scene::Scene::parse(&v)),
        phases: arg(&args, "--phases")
            .map(|v| {
                v.split(',')
                    .filter_map(|p| {
                        let (k, s) = p.split_once(':')?;
                        Some((k == "animate", s.parse::<f64>().ok()?))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    match run(&cfg) {
        Ok(s) => println!(
            "presented={} presented_fps={:.3} client={}x{} resizes={}",
            s.presented, s.presented_fps, s.client.0, s.client.1, s.resizes
        ),
        Err(e) => {
            eprintln!("mf-source: {e}");
            std::process::exit(2);
        }
    }
}
