//! `mf-capture` — WGC / DXGI capture runner and GPU inventory (EXPERIMENTAL, P01-A).
//!
//! Commands:
//!   inventory
//!   wgc  --ready-file F [--duration-s N --buffers N --queue N --verify 0|1 --sink-delay-ms N --adapter-luid L
//!                        --frame-log F --source-log F --out F --inject device|session-start --cycles N]
//!   dxgi --monitor \\.\DISPLAYn [--duration-s N --timeout-ms N --verify 0|1 --simulate-access-lost-after N --out F]
//!   compare --source-log F --frame-log F --start-qpc N --stop-qpc N --qpc-freq N [--out F]   (run after the source exited)
//! Exit codes: 0 ok · 2 failure (message on stderr) · 64 usage.

use std::path::{Path, PathBuf};

use capture_poc::dxgi_dup::{DxgiConfig, run as run_dxgi};
use capture_poc::identity::SourceIdentity;
use capture_poc::scheduler::{Policy, Rate};
use capture_poc::wgc::{ItemMode, SchedSpec, WgcConfig, run as run_wgc};
use capture_poc::{compare, gpuinfo};
use mf_harness::json::Json;
use mf_harness::win::ProcessProbe;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn read_ready(path: &Path) -> Result<SourceIdentity, String> {
    capture_poc::identity::from_ready_file(path)
}

fn emit(out: Option<String>, j: &Json) {
    let text = j.pretty();
    match out {
        Some(p) => {
            if let Err(e) = std::fs::write(&p, &text) {
                eprintln!("mf-capture: cannot write {p}: {e}");
                std::process::exit(2);
            }
        }
        None => print!("{text}"),
    }
}

fn main() {
    // Per-monitor DPI awareness: monitor rectangles and window sizes are reported in real pixels, not DPI-virtualised ones.
    // SAFETY: plain call without pointers; failure (awareness already set) is harmless.
    let _ = unsafe {
        windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        eprintln!("usage: mf-capture inventory|wgc|dxgi ...");
        std::process::exit(64);
    };
    let num = |n: &str, d: f64| {
        arg(&args, n)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(d)
    };
    let out = arg(&args, "--out");
    match cmd {
        "inventory" => match gpuinfo::enumerate() {
            Ok(list) => emit(out, &gpuinfo::inventory_json(&list)),
            Err(e) => {
                eprintln!("mf-capture: inventory failed: {e}");
                std::process::exit(2);
            }
        },
        "wgc" => {
            let Some(ready) = arg(&args, "--ready-file") else {
                eprintln!("mf-capture: --ready-file required");
                std::process::exit(64);
            };
            let mut identity = match read_ready(Path::new(&ready)) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("mf-capture: {e}");
                    std::process::exit(2);
                }
            };
            // test hook for A06R: a wrong expected generation must make the session refuse to start
            if let Some(g) = arg(&args, "--expect-generation") {
                identity.generation = u64::from_str_radix(g.trim_start_matches("0x"), 16).ok();
            }
            if arg(&args, "--no-generation-check").is_some_and(|v| v == "1") {
                identity.generation = None;
            }
            let cycles = num("--cycles", 1.0) as u32;
            let mk = |dur: f64| {
                let mut c = WgcConfig::new(identity, dur);
                c.adapter_luid = arg(&args, "--adapter-luid");
                c.buffers = num("--buffers", 3.0) as i32;
                c.verify_ids = arg(&args, "--verify").is_none_or(|v| v != "0");
                c.sink_delay_ms = num("--sink-delay-ms", 0.0) as u64;
                c.queue_cap = num("--queue", 2.0) as usize;
                c.frame_log = arg(&args, "--frame-log").map(PathBuf::from);
                c.frame_log_max_lines = num("--frame-log-max-lines", 2_000_000.0) as u64;
                c.inject = arg(&args, "--inject");
                c.item_mode = match arg(&args, "--item-mode").as_deref() {
                    Some("direct") => ItemMode::Direct,
                    Some("reuse") => ItemMode::Reuse,
                    _ if arg(&args, "--reuse-item").is_some_and(|v| v == "1") => ItemMode::Reuse,
                    _ => ItemMode::Direct, // P01-A behaviour unless asked otherwise
                };
                c.sta = arg(&args, "--sta").is_some_and(|v| v == "1");
                if let Some(after) =
                    arg(&args, "--cancel-after-s").and_then(|v| v.parse::<f64>().ok())
                {
                    // test hook (A09R/A06R): cooperative cancellation that arrives while the session is running
                    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let f2 = flag.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs_f64(after.max(0.0)));
                        f2.store(true, std::sync::atomic::Ordering::SeqCst);
                    });
                    c.cancel = Some(flag);
                }
                c.sched = arg(&args, "--sched-fps").and_then(|v| {
                    let (n, d) = v.split_once('/').unwrap_or((v.as_str(), "1"));
                    Some(SchedSpec {
                        rate: Rate {
                            num: n.parse().ok()?,
                            den: d.parse().ok()?,
                        },
                        policy: if arg(&args, "--sched-policy").is_some_and(|p| p == "vfr") {
                            Policy::Vfr
                        } else {
                            Policy::Cfr
                        },
                    })
                });
                c
            };
            let duration = num("--duration-s", 10.0);
            if !(0.5..=1200.0).contains(&duration) {
                eprintln!("mf-capture: --duration-s must be 0.5..=1200");
                std::process::exit(64);
            }
            if cycles > 1 {
                // A07: repeated start/stop in ONE process; resources are sampled before/after every cycle
                let probe = ProcessProbe::open(std::process::id()).ok();
                let mut rows = Vec::new();
                for c in 0..cycles {
                    let before = probe.as_ref().and_then(|p| p.sample().ok());
                    let r = run_wgc(&mk(duration));
                    let after = probe.as_ref().and_then(|p| p.sample().ok());
                    let ok = r.is_ok();
                    let frames = r.as_ref().ok().map(|j| {
                        j.pretty()
                            .lines()
                            .find(|l| l.contains("\"frames_processed\""))
                            .unwrap_or("")
                            .trim()
                            .to_string()
                    });
                    rows.push(Json::obj([
                        ("cycle", Json::UInt(u64::from(c))),
                        ("ok", Json::Bool(ok)),
                        ("error", Json::str(r.err().unwrap_or_default())),
                        ("frames_line", Json::str(frames.unwrap_or_default())),
                        (
                            "private_bytes_after",
                            Json::opt(
                                after
                                    .as_ref()
                                    .and_then(|m| m.private_bytes)
                                    .map(|v| v as f64),
                            ),
                        ),
                        (
                            "handles_after",
                            Json::opt(after.as_ref().and_then(|m| m.handles).map(|v| v as f64)),
                        ),
                        (
                            "working_set_after",
                            Json::opt(after.as_ref().and_then(|m| m.working_set).map(|v| v as f64)),
                        ),
                        (
                            "private_bytes_before",
                            Json::opt(
                                before
                                    .as_ref()
                                    .and_then(|m| m.private_bytes)
                                    .map(|v| v as f64),
                            ),
                        ),
                        (
                            "handles_before",
                            Json::opt(before.as_ref().and_then(|m| m.handles).map(|v| v as f64)),
                        ),
                    ]));
                }
                emit(out, &Json::obj([("cycles", Json::Arr(rows))]));
                return;
            }
            let single_cfg = mk(duration);
            let on_thread = arg(&args, "--on-thread").is_some_and(|v| v == "1");
            let single = if on_thread {
                std::thread::spawn(move || run_wgc(&single_cfg))
                    .join()
                    .unwrap_or_else(|_| Err("capture thread panicked".into()))
            } else {
                run_wgc(&single_cfg)
            };
            match single {
                Ok(j) => {
                    let mut fields = match j {
                        Json::Obj(f) => f,
                        other => vec![("result".into(), other)],
                    };
                    if let (Some(sl), Some(fl)) =
                        (arg(&args, "--source-log"), arg(&args, "--frame-log"))
                    {
                        let get = |k: &str| {
                            fields.iter().find(|(n, _)| n == k).and_then(|(_, v)| {
                                if let Json::Num(x) = v {
                                    Some(*x as i64)
                                } else {
                                    None
                                }
                            })
                        };
                        if let (Some(a), Some(b), Some(f)) =
                            (get("start_qpc"), get("stop_qpc"), get("qpc_freq"))
                        {
                            match compare::compare(Path::new(&sl), Path::new(&fl), a, b, f) {
                                Ok(c) => fields.push(("comparison_with_source_log".into(), c)),
                                Err(e) => fields.push(("comparison_error".into(), Json::Str(e))),
                            }
                        }
                    }
                    emit(out, &Json::Obj(fields));
                }
                Err(e) => {
                    eprintln!("mf-capture: {e}");
                    std::process::exit(2);
                }
            }
        }
        "dxgi" => {
            let Some(monitor) = arg(&args, "--monitor") else {
                eprintln!("mf-capture: --monitor required");
                std::process::exit(64);
            };
            let duration = num("--duration-s", 10.0);
            if !(0.5..=600.0).contains(&duration) {
                eprintln!("mf-capture: --duration-s must be 0.5..=600");
                std::process::exit(64);
            }
            let cfg = DxgiConfig {
                monitor,
                duration_s: duration,
                timeout_ms: (num("--timeout-ms", 100.0) as u32).clamp(1, 5000),
                verify_ids: arg(&args, "--verify").is_none_or(|v| v != "0"),
                simulate_access_lost_after: arg(&args, "--simulate-access-lost-after")
                    .and_then(|v| v.parse().ok()),
                frame_log: arg(&args, "--frame-log").map(PathBuf::from),
            };
            match run_dxgi(&cfg) {
                Ok(mut j) => {
                    if let (Some(sl), Some(fl), Json::Obj(fields)) = (
                        arg(&args, "--source-log"),
                        arg(&args, "--frame-log"),
                        &mut j,
                    ) {
                        let get = |k: &str| {
                            fields.iter().find(|(n, _)| n == k).and_then(|(_, v)| {
                                if let Json::Num(x) = v {
                                    Some(*x as i64)
                                } else {
                                    None
                                }
                            })
                        };
                        if let (Some(a), Some(b), Some(f)) =
                            (get("start_qpc"), get("stop_qpc"), get("qpc_freq"))
                        {
                            // DXGI frame log has LastPresentTime in column 2 and the id in column 3: same layout as WGC logs
                            match compare::compare(Path::new(&sl), Path::new(&fl), a, b, f) {
                                Ok(c) => fields.push(("comparison_with_source_log".into(), c)),
                                Err(e) => fields.push(("comparison_error".into(), Json::Str(e))),
                            }
                        }
                    }
                    emit(out, &j);
                }
                Err(e) => {
                    eprintln!("mf-capture: {e}");
                    std::process::exit(2);
                }
            }
        }
        "leakprobe" => {
            // Diagnostic: repeats creation/release of the resources of one stage and records the handle count per cycle.
            let (Some(ready), Some(stage)) = (arg(&args, "--ready-file"), arg(&args, "--stage"))
            else {
                eprintln!("mf-capture: --ready-file and --stage required");
                std::process::exit(64);
            };
            let identity = match read_ready(Path::new(&ready)) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("mf-capture: {e}");
                    std::process::exit(2);
                }
            };
            let cycles = (num("--cycles", 20.0) as u32).clamp(2, 200);
            let mut cfg = WgcConfig::new(identity, 1.0);
            cfg.adapter_luid = arg(&args, "--adapter-luid");
            cfg.verify_ids = false;
            let probe = ProcessProbe::open(std::process::id()).ok();
            let settle_ms = num("--settle-ms", 100.0) as u64;
            let final_settle_ms = num("--final-settle-ms", 0.0) as u64;
            let mut handles = Vec::new();
            let mut census_base: Option<Vec<capture_poc::handles::OwnHandle>> = None;
            for c in 0..cycles {
                if let Err(e) = capture_poc::wgc::probe_stage(&cfg, &stage) {
                    eprintln!("mf-capture: stage {stage}: {e}");
                    std::process::exit(2);
                }
                std::thread::sleep(std::time::Duration::from_millis(settle_ms)); // let deferred destruction settle
                handles.push(Json::opt(
                    probe
                        .as_ref()
                        .and_then(|p| p.sample().ok())
                        .and_then(|m| m.handles)
                        .map(|v| v as f64),
                ));
                if c == 2 {
                    census_base = Some(capture_poc::handles::census()); // after 3 warm-up cycles
                }
            }
            if final_settle_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(final_settle_ms));
            }
            let end_count = probe
                .as_ref()
                .and_then(|p| p.sample().ok())
                .and_then(|m| m.handles);
            let end = capture_poc::handles::census();
            let mut fields = vec![
                ("stage".to_string(), Json::str(stage)),
                ("cycles".into(), Json::UInt(u64::from(cycles))),
                ("handles_after_each_cycle".into(), Json::Arr(handles)),
                (
                    "handles_after_final_settle".into(),
                    Json::opt(end_count.map(|v| v as f64)),
                ),
                ("final_settle_ms".into(), Json::UInt(final_settle_ms)),
                (
                    "item_destroyed_after_release_alive_freed_unsupported".into(),
                    {
                        let (a, f, u) = capture_poc::wgc::probe_weak_counters();
                        Json::Arr(vec![Json::UInt(a), Json::UInt(f), Json::UInt(u)])
                    },
                ),
            ];
            if let Some(base) = census_base {
                let (b, e) = (
                    capture_poc::handles::by_type(&base),
                    capture_poc::handles::by_type(&end),
                );
                let d = capture_poc::handles::diff_by_type(&b, &e);
                fields.push((
                    "census_diff_by_type_cycle3_to_end".into(),
                    Json::Obj(
                        d.into_iter()
                            .map(|(k, v)| (k, Json::Num(v as f64)))
                            .collect(),
                    ),
                ));
                let known: std::collections::HashSet<usize> =
                    base.iter().map(|h| h.value).collect();
                let new: Vec<String> = end
                    .iter()
                    .filter(|h| !known.contains(&h.value))
                    .map(|h| format!("0x{:X}:{}", h.value, h.type_name))
                    .collect();
                fields.push((
                    "census_new_handle_values_since_cycle3".into(),
                    Json::Arr(new.into_iter().map(Json::Str).collect()),
                ));
                fields.push(("census_total_end".into(), Json::UInt(end.len() as u64)));
            }
            emit(out, &Json::Obj(fields));
        }
        "lifecycle" => {
            // Repeated start/stop scenarios in ONE process with a handle census (A07R). Spawns its own mf-source windows.
            let (Some(scenario), Some(dir)) = (arg(&args, "--scenario"), arg(&args, "--out-dir"))
            else {
                eprintln!("mf-capture: --scenario and --out-dir required");
                std::process::exit(64);
            };
            let source_exe = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("mf-source.exe")))
                .unwrap_or_else(|| PathBuf::from("mf-source.exe"));
            let params = capture_poc::lifecycle::Params {
                scenario,
                cycles: num("--cycles", 20.0) as u32,
                cycle_s: num("--cycle-s", 1.5),
                out_dir: PathBuf::from(dir),
                source_exe,
                adapter_luid: arg(&args, "--adapter-luid"),
            };
            match capture_poc::lifecycle::run_scenario(&params) {
                Ok(j) => emit(out, &j),
                Err(e) => {
                    eprintln!("mf-capture: {e}");
                    std::process::exit(2);
                }
            }
        }
        "a04r2" => {
            // Offline A04R2 analysis (static image and timeline) from the source log, the slot log and the delivery log.
            let need = |n: &str| match arg(&args, n) {
                Some(v) => v,
                None => {
                    eprintln!("mf-capture: {n} required");
                    std::process::exit(64);
                }
            };
            let read = |n: &str| match std::fs::read_to_string(need(n)) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("mf-capture: {n}: {e}");
                    std::process::exit(2);
                }
            };
            let (rn, rd) = arg(&args, "--rate")
                .and_then(|v| {
                    let (n, d) = v.split_once('/').unwrap_or((v.as_str(), "1"));
                    Some((n.parse::<u32>().ok()?, d.parse::<u32>().ok()?))
                })
                .unwrap_or((60, 1));
            let params = capture_poc::phases::Params {
                freq: need("--qpc-freq").parse().unwrap_or(10_000_000),
                num: rn.max(1),
                den: rd.max(1),
            };
            let src = capture_poc::phases::parse_source_log(&read("--source-log"));
            let slots = capture_poc::phases::parse_slot_log(&read("--slot-log"));
            let deliveries = capture_poc::phases::parse_frame_log(&read("--frame-log"));
            // `--policy a04r3` = Task 006 rule (<= 0.1 % skipped slots, runs <= 2, bounded frame-age drift); default = A04R2 strict
            let policy = match arg(&args, "--policy").as_deref() {
                Some("a04r3") => capture_poc::phases::SkipPolicy::A04R3,
                _ => capture_poc::phases::SkipPolicy::STRICT,
            };
            match capture_poc::phases::analyze_with(&src, &slots, &deliveries, params, policy) {
                Ok(r) => emit(out, &r.to_json()),
                Err(e) => {
                    eprintln!("mf-capture: a04r2: {e}");
                    std::process::exit(2);
                }
            }
        }
        "compare" => {
            // Offline comparison after the source has exited (its per-frame log is written when it ends).
            let need = |n: &str| match arg(&args, n) {
                Some(v) => v,
                None => {
                    eprintln!("mf-capture: {n} required");
                    std::process::exit(64);
                }
            };
            let int = |n: &str| match need(n).parse::<i64>() {
                Ok(v) => v,
                Err(_) => {
                    eprintln!("mf-capture: {n} must be an integer");
                    std::process::exit(64);
                }
            };
            let (sl, fl) = (need("--source-log"), need("--frame-log"));
            match compare::compare(
                Path::new(&sl),
                Path::new(&fl),
                int("--start-qpc"),
                int("--stop-qpc"),
                int("--qpc-freq"),
            ) {
                Ok(j) => emit(out, &j),
                Err(e) => {
                    eprintln!("mf-capture: {e}");
                    std::process::exit(2);
                }
            }
        }
        other => {
            eprintln!("mf-capture: unknown command {other:?}");
            std::process::exit(64);
        }
    }
}
