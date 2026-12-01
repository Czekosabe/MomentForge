//! Capture worker (Task 005, D-022): the process that owns ONE authorised capture source. EXPERIMENTAL.
//!
//! Responsibilities (docs/adr/0008-capture-process-isolation.md): COM/WinRT + D3D11 initialisation, the MTA anchor, one
//! `GraphicsCaptureItem` for the verified source, Windows Graphics Capture, the frame scheduler with its bounded texture
//! pool, loss-of-source monitoring, release of its own resources and a controlled exit. It lives exactly as long as one
//! authorised session and never restarts itself. No video frames leave the process: the control channel ([`crate::ipc`])
//! carries only `STOP`, heartbeats and the final status.
//!
//! Exit codes: 0 the session ended with an explicit reason (also cancellation and loss of the source) · 2 the session could
//! not run (initialisation error, unauthorised source) · 64 usage error. A crash has the operating system's exit code.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use mf_harness::json::Json;

use crate::identity::{self, SourceIdentity};
use crate::ipc::{HEARTBEAT_MS, WorkerMsg, format_msg};
use crate::scheduler::{Policy, Rate};
use crate::wgc::{ItemMode, SchedSpec, WgcConfig, run};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn send(m: &WorkerMsg) {
    let mut out = std::io::stdout().lock();
    // a closed pipe means the supervisor is gone: the stdin watcher handles that, so write errors are ignored here
    let _ = writeln!(out, "{}", format_msg(m));
    let _ = out.flush();
}

/// Looks up a (nested) numeric field of a report.
fn num_at(j: &Json, path: &[&str]) -> Option<f64> {
    let mut cur = j;
    for key in path {
        let Json::Obj(fields) = cur else { return None };
        cur = &fields.iter().find(|(k, _)| k == key)?.1;
    }
    match cur {
        Json::Num(x) => Some(*x),
        Json::UInt(x) => Some(*x as f64),
        _ => None,
    }
}

fn str_at(j: &Json, key: &str) -> Option<String> {
    if let Json::Obj(fields) = j
        && let Some((_, Json::Str(s))) = fields.iter().find(|(k, _)| k == key)
    {
        return Some(s.clone());
    }
    None
}

/// Parses `--sched-fps N[/D]`.
fn parse_rate(v: &str) -> Option<Rate> {
    let (n, d) = v.split_once('/').unwrap_or((v, "1"));
    let (num, den) = (n.parse::<u32>().ok()?, d.parse::<u32>().ok()?);
    (num > 0 && den > 0).then_some(Rate { num, den })
}

/// Worker entry point; returns the process exit code.
#[must_use]
pub fn main(args: &[String]) -> i32 {
    let started = Instant::now();
    send(&WorkerMsg::Hello {
        pid: std::process::id(),
    });
    let Some(ready) = arg(args, "--ready-file") else {
        send(&WorkerMsg::Error("--ready-file required".into()));
        return 64;
    };
    let duration = arg(args, "--duration-s")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(10.0);
    if !(0.5..=1200.0).contains(&duration) {
        send(&WorkerMsg::Error("--duration-s must be 0.5..=1200".into()));
        return 64;
    }
    let mut id: SourceIdentity = match identity::from_ready_file(std::path::Path::new(&ready)) {
        Ok(v) => v,
        Err(e) => {
            send(&WorkerMsg::Error(format!("source: {e}")));
            return 2;
        }
    };
    if let Some(g) = arg(args, "--expect-generation") {
        id.generation = u64::from_str_radix(g.trim_start_matches("0x"), 16).ok();
    }
    // authorisation: a worker never starts for a source whose generation is unknown (the supervisor passes it explicitly)
    if id.generation.is_none() && arg(args, "--allow-unverified-source").is_none_or(|v| v != "1") {
        send(&WorkerMsg::Error(
            "unauthorised source: no expected generation".into(),
        ));
        return 2;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let supervisor_lost = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicU64::new(0));
    let finished = Arc::new(AtomicBool::new(false));

    // control channel: `STOP` cancels; end of input means the supervisor is gone
    {
        let (cancel, lost) = (cancel.clone(), supervisor_lost.clone());
        std::thread::spawn(move || {
            let mut stdin = std::io::stdin().lock();
            let mut buf = [0u8; 128];
            let mut tail = String::new();
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        lost.store(true, Ordering::SeqCst);
                        cancel.store(true, Ordering::SeqCst);
                        return;
                    }
                    Ok(n) => {
                        tail.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if tail.contains("STOP") {
                            cancel.store(true, Ordering::SeqCst);
                        }
                        if tail.len() > 64 {
                            let cut = tail.len() - 32;
                            tail = tail.split_off(cut);
                        }
                    }
                }
            }
        });
    }
    // heartbeat: progress of the capture loop, not just "the process exists"
    {
        let (progress, finished) = (progress.clone(), finished.clone());
        std::thread::spawn(move || {
            while !finished.load(Ordering::SeqCst) {
                send(&WorkerMsg::Heartbeat {
                    progress: progress.load(Ordering::Relaxed),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                });
                std::thread::sleep(Duration::from_millis(HEARTBEAT_MS));
            }
        });
    }
    // test faults (never used in normal operation)
    let mut hang_after = None;
    if let Some(f) = arg(args, "--fault") {
        if let Some(ms) = f
            .strip_prefix("crash-after-ms=")
            .and_then(|v| v.parse::<u64>().ok())
        {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                // an abrupt crash while frames are being received: no destructors, no report
                std::process::abort();
            });
        } else if let Some(ms) = f
            .strip_prefix("hang-after-ms=")
            .and_then(|v| v.parse::<u64>().ok())
        {
            hang_after = Some(ms);
        } else {
            send(&WorkerMsg::Error(format!("unknown --fault {f}")));
            return 64;
        }
    }

    let num = |n: &str, d: f64| {
        arg(args, n)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(d)
    };
    let mut cfg = WgcConfig::new(id, duration);
    cfg.adapter_luid = arg(args, "--adapter-luid");
    cfg.buffers = num("--buffers", 3.0) as i32;
    cfg.queue_cap = num("--queue", 2.0) as usize;
    cfg.verify_ids = arg(args, "--verify").is_none_or(|v| v != "0");
    cfg.sink_delay_ms = num("--sink-delay-ms", 0.0) as u64;
    cfg.frame_log = arg(args, "--frame-log").map(PathBuf::from);
    cfg.slot_log = arg(args, "--slot-log").map(PathBuf::from);
    cfg.frame_log_max_lines = num("--frame-log-max-lines", 2_000_000.0) as u64;
    cfg.inject = arg(args, "--inject");
    cfg.item_mode = ItemMode::Reuse;
    cfg.cancel = Some(cancel);
    cfg.progress = Some(progress);
    cfg.test_hang_after_ms = hang_after;
    cfg.sched = arg(args, "--sched-fps").and_then(|v| {
        Some(SchedSpec {
            rate: parse_rate(&v)?,
            policy: if arg(args, "--sched-policy").is_some_and(|p| p == "vfr") {
                Policy::Vfr
            } else {
                Policy::Cfr
            },
        })
    });
    if arg(args, "--sched-fps").is_some() && cfg.sched.is_none() {
        send(&WorkerMsg::Error("invalid --sched-fps".into()));
        return 64;
    }

    // hardware encoding (P01-D): --encode h264|hevc --rc cqp:Q|vbr:MEAN:MAX|cbr:BPS [--gop N --enc-dir D --enc-label L --enc-max-bytes N]
    if let Some(c) = arg(args, "--encode") {
        let (Some(codec), Some(rc), Some(rate)) = (
            crate::mfenc::Codec::parse(&c),
            arg(args, "--rc").and_then(|v| crate::mfenc::RateControl::parse(&v)),
            cfg.sched.map(|s| (s.rate.num, s.rate.den)),
        ) else {
            send(&WorkerMsg::Error(
                "invalid --encode/--rc (or --sched-fps missing)".into(),
            ));
            return 64;
        };
        cfg.encode = Some(crate::encode_pipeline::EncodeSpec {
            codec,
            rc,
            gop: num("--gop", 120.0) as u32,
            dir: PathBuf::from(
                arg(args, "--enc-dir").unwrap_or_else(|| "perf-results/task006/encode".into()),
            ),
            label: arg(args, "--enc-label").unwrap_or_else(|| "worker".into()),
            fps: rate,
            max_bytes: num("--enc-max-bytes", 3.0 * 1024.0 * 1024.0 * 1024.0) as u64,
            vendor_id: 0,
            luid: None,
            submit_wait_ms: num("--enc-submit-wait-ms", 2.0) as u64,
            low_latency: arg(args, "--enc-low-latency").map(|v| v != "0"),
            test_vendor_override: arg(args, "--enc-test-vendor")
                .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()),
            test_stall_ms: num("--enc-test-stall-ms", 0.0) as u64,
        });
    }
    let result = run(&cfg);
    finished.store(true, Ordering::SeqCst);
    match result {
        Ok(report) => {
            if let Some(p) = arg(args, "--report")
                && let Err(e) = std::fs::write(&p, report.pretty())
            {
                send(&WorkerMsg::Error(format!("cannot write report {p}: {e}")));
                return 2;
            }
            let mut reason = str_at(&report, "stop_reason").unwrap_or_else(|| "unknown".into());
            if supervisor_lost.load(Ordering::SeqCst) && reason == "cancelled" {
                reason = "supervisor_lost".into();
            }
            send(&WorkerMsg::Ended {
                reason,
                live_frames: num_at(&report, &["frames_live_at_end"]).unwrap_or(0.0) as i64,
                leased_textures: num_at(&report, &["texture_pool", "leased_at_end"]).unwrap_or(0.0)
                    as u64,
            });
            0
        }
        Err(e) => {
            send(&WorkerMsg::Error(e));
            2
        }
    }
}
