//! `mf-supervisor` — capture supervisor of the process-isolation model (Task 005, D-022; EXPERIMENTAL).
//!
//! Commands:
//!   run    --ready-file F --duration-s N --report F --out F [--worker-exe P --expect-generation HEX --cancel-after-s N
//!          --timeout-s N --kill-after-s N --grace-ms N --stall-ms N --no-job --die-after-s N] [-- <extra worker args>]
//!   switch --cycles N --cycle-s S --out-dir D --out F [--worker-exe P --source-exe P --adapter-luid L]   (A07R2-B)
//! Exit codes: 0 the session ran and its outcome was written (the OUTCOME is judged by the caller) · 2 the session was
//! refused or could not be started · 64 usage.

#![deny(unsafe_code)]

use std::path::PathBuf;
use std::time::Duration;

use capture_poc::isolation;
use capture_poc::supervisor::{SessionSpec, run_session};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn sibling(name: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn emit(out: Option<String>, text: &str) {
    match out {
        Some(p) => {
            if let Err(e) = std::fs::write(&p, text) {
                eprintln!("mf-supervisor: cannot write {p}: {e}");
                std::process::exit(2);
            }
        }
        None => print!("{text}"),
    }
}

fn main() {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let (args, extra): (Vec<String>, Vec<String>) = match all.iter().position(|a| a == "--") {
        Some(i) => (all[..i].to_vec(), all[i + 1..].to_vec()),
        None => (all.clone(), Vec::new()),
    };
    let secs = |n: &str| {
        arg(&args, n)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| *v >= 0.0)
            .map(Duration::from_secs_f64)
    };
    let out = arg(&args, "--out");
    match args.first().map(String::as_str) {
        Some("run") => {
            let (Some(ready), Some(report)) = (arg(&args, "--ready-file"), arg(&args, "--report"))
            else {
                eprintln!("mf-supervisor: --ready-file and --report required");
                std::process::exit(64);
            };
            let duration = arg(&args, "--duration-s")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(10.0);
            let worker =
                arg(&args, "--worker-exe").map_or_else(|| sibling("mf-worker.exe"), PathBuf::from);
            let mut spec = SessionSpec::new(
                worker,
                PathBuf::from(ready),
                duration,
                PathBuf::from(report),
            );
            spec.expect_generation = arg(&args, "--expect-generation")
                .and_then(|g| u64::from_str_radix(g.trim_start_matches("0x"), 16).ok());
            spec.worker_args = extra;
            spec.cancel_after = secs("--cancel-after-s");
            spec.timeout = secs("--timeout-s");
            spec.kill_after = secs("--kill-after-s");
            if let Some(ms) = arg(&args, "--grace-ms").and_then(|v| v.parse::<u64>().ok()) {
                spec.grace = Duration::from_millis(ms);
            }
            if let Some(ms) = arg(&args, "--stall-ms").and_then(|v| v.parse::<u64>().ok()) {
                spec.stall = Duration::from_millis(ms);
            }
            spec.use_job = !args.iter().any(|a| a == "--no-job");
            if let Some(d) = secs("--die-after-s") {
                // supervisor-crash test: an abrupt end (no destructors, no cleanup) while the worker is running
                std::thread::spawn(move || {
                    std::thread::sleep(d);
                    std::process::abort();
                });
            }
            match run_session(&spec) {
                Ok(o) => emit(out, &o.to_json().pretty()),
                Err(e) => {
                    eprintln!("mf-supervisor: {e}");
                    std::process::exit(2);
                }
            }
        }
        Some("switch") => {
            let Some(dir) = arg(&args, "--out-dir") else {
                eprintln!("mf-supervisor: --out-dir required");
                std::process::exit(64);
            };
            let p = isolation::Params {
                cycles: arg(&args, "--cycles")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(20),
                cycle_s: arg(&args, "--cycle-s")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(2.0),
                out_dir: PathBuf::from(dir),
                source_exe: arg(&args, "--source-exe")
                    .map_or_else(|| sibling("mf-source.exe"), PathBuf::from),
                worker_exe: arg(&args, "--worker-exe")
                    .map_or_else(|| sibling("mf-worker.exe"), PathBuf::from),
                adapter_luid: arg(&args, "--adapter-luid"),
            };
            match isolation::run_switch(&p) {
                Ok(j) => emit(out, &j.pretty()),
                Err(e) => {
                    eprintln!("mf-supervisor: {e}");
                    std::process::exit(2);
                }
            }
        }
        _ => {
            eprintln!("usage: mf-supervisor run|switch ...");
            std::process::exit(64);
        }
    }
}
