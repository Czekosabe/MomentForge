//! Command line of `mf-harness`. Exit codes: 0 ok · 2 usage error · 3 target error (not found / access denied /
//! cannot start) · 4 output error · 5 GPU counters unavailable (`gpu-probe`) · 10 run cancelled · 20 growth detected
//! (`analyze --fail-on-growth`).

use std::path::PathBuf;

use crate::json::Json;
use crate::sampler::{self, Config, EndReason, RunError, Target};
use crate::win::{self, SpawnFault, SpawnMode, ThreadPolicy};

const HELP: &str = "mf-harness (EXPERIMENTAL P01-0) - process resource measurement harness

USAGE
  mf-harness run     [options] -- <program> [args...]   spawn a test process in a kill-on-close job, monitor its tree
  mf-harness monitor --pid <N> [options]                monitor an already running TEST process
  mf-harness analyze --in <run dir|samples.csv> [--warmup-s N] [--fail-on-growth]
  mf-harness gpu-probe --pid <N> [--samples K] [--interval-ms N]
  mf-harness clean   --run <run dir>                    delete only the files this tool created in that run dir
  mf-harness version

OPTIONS (run / monitor)
  --label <L>          run label (default run)           --interval-ms <N>  50..=60000 (default 1000)
  --duration-s <N>     1..=1200 (default 60)             --warmup-s <N>     warm-up excluded from trend analysis (default 60)
  --out <DIR>          base output dir (default perf-results)
  --gpu                also record per-process GPU counters (gpu.csv)
  --cancel-file <F>    cancel the run when this file appears
  --max-samples <N>    default 20000                      --max-bytes <N>    default 16777216
  --threads-interval-ms <N>  thread-count metric cadence (default 5000, 0 = off)   --threads-source auto|toolhelp
  --gpu-interval-ms <N>  GPU counter read cadence (default 0 = every tick); GPU read cost is reported separately
  --allow-long         allow durations up to 14400 s (owner consent required)
";

fn usage(msg: &str) -> i32 {
    eprintln!("mf-harness: {msg}\n\n{HELP}");
    2
}

struct Opts {
    cfg: Config,
    pid: Option<u32>,
    rest: Vec<String>,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut cfg = Config::default();
    let mut pid = None;
    let mut rest = Vec::new();
    let mut i = 0;
    let val = |i: usize, name: &str| {
        args.get(i + 1)
            .cloned()
            .ok_or_else(|| format!("{name} needs a value"))
    };
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--" => {
                rest = args[i + 1..].to_vec();
                break;
            }
            "--label" => {
                cfg.label = val(i, a)?;
                i += 1;
            }
            "--interval-ms" => {
                cfg.interval_ms = val(i, a)?
                    .parse()
                    .map_err(|_| "--interval-ms needs an integer".to_string())?;
                i += 1;
            }
            "--duration-s" => {
                cfg.duration_s = val(i, a)?
                    .parse()
                    .map_err(|_| "--duration-s needs an integer".to_string())?;
                i += 1;
            }
            "--warmup-s" => {
                cfg.warmup_s = val(i, a)?
                    .parse()
                    .map_err(|_| "--warmup-s needs a number".to_string())?;
                i += 1;
            }
            "--out" => {
                cfg.out_base = PathBuf::from(val(i, a)?);
                i += 1;
            }
            "--max-samples" => {
                cfg.max_samples = val(i, a)?
                    .parse()
                    .map_err(|_| "--max-samples needs an integer".to_string())?;
                i += 1;
            }
            "--max-bytes" => {
                cfg.max_bytes = val(i, a)?
                    .parse()
                    .map_err(|_| "--max-bytes needs an integer".to_string())?;
                i += 1;
            }
            "--cancel-file" => {
                cfg.cancel_file = Some(PathBuf::from(val(i, a)?));
                i += 1;
            }
            "--pid" => {
                pid = Some(
                    val(i, a)?
                        .parse()
                        .map_err(|_| "--pid needs an unsigned integer".to_string())?,
                );
                i += 1;
            }
            "--gpu" => cfg.gpu = true,
            "--gpu-interval-ms" => {
                cfg.gpu_interval_ms = val(i, a)?.parse().map_err(|_| {
                    "--gpu-interval-ms needs an integer (0 = every tick)".to_string()
                })?;
                i += 1;
            }
            "--allow-long" => cfg.allow_long = true,
            "--threads-interval-ms" => {
                cfg.threads_interval_ms = val(i, a)?
                    .parse()
                    .map_err(|_| "--threads-interval-ms needs an integer (0 = off)".to_string())?;
                i += 1;
            }
            "--threads-source" => {
                cfg.thread_policy = match val(i, a)?.as_str() {
                    "auto" => ThreadPolicy::Auto,
                    "toolhelp" => ThreadPolicy::ToolhelpOnly,
                    other => {
                        return Err(format!(
                            "--threads-source must be auto|toolhelp, got {other:?}"
                        ));
                    }
                };
                i += 1;
            }
            // Test-only switches (documented in docs/phases/PHASE_01_P01_0R_HARNESS_HARDENING.md): they exist to prove
            // the process-control guarantees; they are never needed in normal measurements.
            "--spawn-mode" => {
                cfg.spawn_mode = match val(i, a)?.as_str() {
                    "suspended" => SpawnMode::SuspendedAssign,
                    "legacy" => SpawnMode::LegacyAssignAfter,
                    other => {
                        return Err(format!(
                            "--spawn-mode must be suspended|legacy, got {other:?}"
                        ));
                    }
                };
                i += 1;
            }
            "--inject-fault" => {
                cfg.spawn_fault = match val(i, a)?.as_str() {
                    "assign" => SpawnFault::FailAssign,
                    "resume" => SpawnFault::FailResume,
                    "delay-assign" => SpawnFault::DelayAssign,
                    other => {
                        return Err(format!(
                            "--inject-fault must be assign|resume, got {other:?}"
                        ));
                    }
                };
                i += 1;
            }
            other => return Err(format!("unknown option {other:?}")),
        }
        i += 1;
    }
    Ok(Opts { cfg, pid, rest })
}

fn report(r: &sampler::RunResult) {
    println!("run_dir={}", r.run_dir.display());
    println!("ended={}", r.ended.as_str());
    println!("samples={}", r.samples);
    if let Some(c) = r.target_exit_code {
        println!("target_exit_code={c} (0x{c:08X})");
    }
    if let Json::Obj(fields) = &r.summary
        && let Some((_, Json::Obj(trends))) = fields.iter().find(|(k, _)| k == "trends")
    {
        for (name, t) in trends {
            if let Json::Obj(tf) = t
                && let Some((_, Json::Str(v))) = tf.iter().find(|(k, _)| k == "verdict")
            {
                println!("trend.{name}={v}");
            }
        }
    }
}

fn finish(result: Result<sampler::RunResult, RunError>) -> i32 {
    match result {
        Ok(r) => {
            report(&r);
            if r.ended == EndReason::Cancelled {
                10
            } else {
                0
            }
        }
        Err(e) => {
            eprintln!("mf-harness: {e}");
            match e {
                RunError::Config(_) => 2,
                RunError::Target(_) | RunError::Spawn(_) => 3,
                RunError::Output(_) => 4,
            }
        }
    }
}

/// Entry point of the `mf-harness` binary.
pub fn main_harness(args: &[String]) -> i32 {
    let Some(cmd) = args.first().map(String::as_str) else {
        return usage("missing command");
    };
    let rest = &args[1..];
    match cmd {
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            0
        }
        "version" | "--version" => {
            println!("mf-harness {}", sampler::TOOL_VERSION);
            0
        }
        "run" => {
            let o = match parse(rest) {
                Ok(o) => o,
                Err(e) => return usage(&e),
            };
            let Some((program, pargs)) = o.rest.split_first() else {
                return usage("run needs a program after --");
            };
            win::install_cancel_handler();
            finish(sampler::run(
                &o.cfg,
                Target::Spawn {
                    program: program.clone(),
                    args: pargs.to_vec(),
                },
            ))
        }
        "monitor" => {
            let o = match parse(rest) {
                Ok(o) => o,
                Err(e) => return usage(&e),
            };
            let Some(pid) = o.pid else {
                return usage("monitor needs --pid");
            };
            win::install_cancel_handler();
            finish(sampler::run(&o.cfg, Target::Pid(pid)))
        }
        "analyze" => {
            let mut input = None;
            let mut warmup = 60.0;
            let mut fail_on_growth = false;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--in" => {
                        input = rest.get(i + 1).cloned();
                        i += 1;
                    }
                    "--warmup-s" => match rest.get(i + 1).and_then(|v| v.parse::<f64>().ok()) {
                        Some(w) if w.is_finite() && w >= 0.0 => {
                            warmup = w;
                            i += 1;
                        }
                        _ => return usage("--warmup-s needs a non-negative number"),
                    },
                    "--fail-on-growth" => fail_on_growth = true,
                    other => return usage(&format!("unknown option {other:?}")),
                }
                i += 1;
            }
            let Some(input) = input else {
                return usage("analyze needs --in");
            };
            match sampler::analyze_file(&PathBuf::from(input), warmup, sampler::MAX_ANALYSIS_ROWS) {
                Ok(j) => {
                    let text = j.pretty();
                    print!("{text}");
                    if fail_on_growth && text.contains("\"verdict\": \"GROWING\"") {
                        20
                    } else {
                        0
                    }
                }
                Err(e) => {
                    eprintln!("mf-harness: {e}");
                    4
                }
            }
        }
        "gpu-probe" => gpu_probe(rest),
        "bench" => bench(rest),
        "clean" => {
            let dir = rest
                .iter()
                .position(|a| a == "--run")
                .and_then(|i| rest.get(i + 1));
            let Some(dir) = dir else {
                return usage("clean needs --run <dir>");
            };
            match sampler::clean_run_dir(&PathBuf::from(dir)) {
                Ok(n) => {
                    println!("removed_files={n}");
                    0
                }
                Err(e) => {
                    eprintln!("mf-harness: {e}");
                    4
                }
            }
        }
        other => usage(&format!("unknown command {other:?}")),
    }
}

/// Times each component of one sampling tick separately (H10 breakdown). Uses only this process and a scratch file.
fn bench(rest: &[String]) -> i32 {
    use crate::stats::{percentile_sorted, summarize};
    use std::io::Write;
    use std::time::Instant;
    let get = |name: &str| {
        rest.iter()
            .position(|a| a == name)
            .and_then(|i| rest.get(i + 1))
            .cloned()
    };
    let iterations = get("--iterations")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(200)
        .clamp(10, 5000);
    let dir = PathBuf::from(get("--dir").unwrap_or_else(|| "perf-results/bench".into()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("mf-harness: cannot create {}: {e}", dir.display());
        return 4;
    }
    let scratch = dir.join(format!("bench-{}.csv", std::process::id()));
    let Ok(probe) = win::ProcessProbe::open(std::process::id()) else {
        eprintln!("mf-harness: cannot open own process");
        return 3;
    };
    let Ok(file) = std::fs::File::create(&scratch) else {
        eprintln!("mf-harness: cannot create scratch file");
        return 4;
    };
    let mut w = std::io::BufWriter::new(file);
    let row = "0,1000.000,1700000000000,1234,133000000000000000,67108864,67108864,67108864,1500,0.1,0.5,100,5,10,10,1000,1000,100000000000,NA,NA,NA,NA,NA,NA,100,0.5";
    let mut thread_counter = win::ThreadCounter::new();
    let mut times: Vec<(&str, Vec<f64>)> = [
        "probe.sample()",
        "process_snapshot() [Toolhelp]",
        "disk_free_bytes()",
        "csv write (buffered, no flush)",
        "csv write + flush",
        "thread_counts() [NtQuerySystemInformation]",
    ]
    .into_iter()
    .map(|n| (n, Vec::with_capacity(iterations)))
    .collect();
    for _ in 0..iterations {
        let t = Instant::now();
        let _ = std::hint::black_box(probe.sample());
        times[0].1.push(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        let _ = std::hint::black_box(win::process_snapshot());
        times[1].1.push(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        let _ = std::hint::black_box(win::disk_free_bytes(&dir));
        times[2].1.push(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        let _ = writeln!(w, "{row}");
        times[3].1.push(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        let _ = writeln!(w, "{row}");
        let _ = w.flush();
        times[4].1.push(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        let _ = std::hint::black_box(thread_counter.counts());
        times[5].1.push(t.elapsed().as_secs_f64() * 1e6);
    }
    drop(w);
    let _ = std::fs::remove_file(&scratch);
    let _ = std::fs::remove_dir(&dir);
    println!("bench iterations={iterations} (microseconds)");
    for (name, v) in &times {
        let mut sorted = v.clone();
        sorted.sort_by(f64::total_cmp);
        if let Some(s) = summarize(v) {
            println!(
                "{name:<34} mean={:>9.1} p50={:>9.1} p95={:>9.1} max={:>9.1}",
                s.mean,
                percentile_sorted(&sorted, 50.0).unwrap_or(f64::NAN),
                s.p95,
                s.max
            );
        }
    }
    0
}

fn gpu_probe(rest: &[String]) -> i32 {
    use crate::gpu::{GpuCounters, GpuReading};
    let get = |name: &str| {
        rest.iter()
            .position(|a| a == name)
            .and_then(|i| rest.get(i + 1))
            .cloned()
    };
    let Some(pid) = get("--pid").and_then(|v| v.parse::<u32>().ok()) else {
        return usage("gpu-probe needs --pid <N>");
    };
    let samples = get("--samples")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(3)
        .clamp(2, 60);
    let interval = get("--interval-ms")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(1000)
        .clamp(100, 10_000);
    let mut g = match GpuCounters::open() {
        Ok(g) => g,
        Err(e) => {
            println!("gpu_counters=UNAVAILABLE reason={e}");
            return 5;
        }
    };
    for k in 0..samples {
        match g.read_for_pid(pid) {
            Ok(GpuReading::Priming) => {
                println!("sample={k} priming (first collection only primes rate counters)")
            }
            Ok(GpuReading::NoInstance) => println!(
                "sample={k} NO_INSTANCE for pid {pid} (counters work; process has no GPU instance; this is not 0)"
            ),
            Ok(GpuReading::Data { engines, memory }) => {
                for e in engines {
                    println!(
                        "sample={k} engine luid={} eng={} type={:?} util_pct={:.3}",
                        e.luid, e.engine, e.engtype, e.utilization_pct
                    );
                }
                for m in memory {
                    println!(
                        "sample={k} memory luid={} dedicated_bytes={:?} shared_bytes={:?}",
                        m.luid, m.dedicated_bytes, m.shared_bytes
                    );
                }
            }
            Err(e) => {
                println!("sample={k} ERROR {e}");
                return 5;
            }
        }
        if k + 1 < samples {
            std::thread::sleep(std::time::Duration::from_millis(interval));
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn parse_accepts_known_options_and_splits_command() {
        let o = parse(&a(
            "--label h01 --interval-ms 500 --duration-s 30 --gpu -- prog.exe x y",
        ))
        .unwrap();
        assert_eq!(o.cfg.label, "h01");
        assert_eq!(o.cfg.interval_ms, 500);
        assert!(o.cfg.gpu);
        assert_eq!(o.rest, a("prog.exe x y"));
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!(parse(&a("--interval-ms abc")).is_err());
        assert!(parse(&a("--bogus")).is_err());
        assert!(parse(&a("--pid")).is_err());
    }

    #[test]
    fn usage_errors_have_exit_code_2() {
        assert_eq!(main_harness(&[]), 2);
        assert_eq!(main_harness(&a("frobnicate")), 2);
        assert_eq!(main_harness(&a("run --interval-ms 1")), 2);
        assert_eq!(main_harness(&a("monitor")), 2);
    }
}
