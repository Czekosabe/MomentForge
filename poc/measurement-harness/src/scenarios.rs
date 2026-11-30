//! `mf-target`: controlled test processes for validating the harness. Safe code only (std).
//!
//! Safety limits are hard-coded and cannot be exceeded from the command line:
//! total deliberately held memory <= 256 MiB, deliberately held extra handles <= 256, lifetime <= 1300 s.
//! Every scenario ends by itself at its deadline (no process can outlive its `--duration-s`).

use std::fs::File;
use std::time::{Duration, Instant};

/// Maximum total memory a scenario may deliberately hold.
pub const MAX_MIB: u64 = 256;
/// Maximum number of extra kernel handles a scenario may hold.
pub const MAX_HANDLES: u64 = 256;
/// Maximum lifetime of a scenario.
pub const MAX_DURATION_S: u64 = 1300;
/// Maximum number of child processes in the `tree` scenario.
pub const MAX_CHILDREN: u64 = 4;

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn num(args: &[String], name: &str, default: f64) -> Result<f64, String> {
    match opt(args, name) {
        None => Ok(default),
        Some(v) => v
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite() && *x >= 0.0)
            .ok_or_else(|| format!("{name} needs a non-negative number, got {v:?}")),
    }
}

fn touched(bytes: usize) -> Vec<u8> {
    // Non-zero fill forces the pages to be committed *and written* (a zero-filled allocation could stay untouched).
    let v = vec![0xA5u8; bytes];
    std::hint::black_box(&v);
    v
}

fn mib(n: f64) -> usize {
    (n * 1_048_576.0) as usize
}

/// Sleeps until `until` or at most `step`, returning false once the deadline has passed.
fn nap(until: Instant, step: Duration) -> bool {
    let now = Instant::now();
    if now >= until {
        return false;
    }
    std::thread::sleep((until - now).min(step));
    Instant::now() < until
}

/// Entry point; returns the process exit code. `exit` and `crash` end the process themselves.
pub fn main_target(args: &[String]) -> i32 {
    match run(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("mf-target: {e}");
            64
        }
    }
}

fn run(args: &[String]) -> Result<i32, String> {
    let scenario = args.first().map(String::as_str).ok_or(
        "usage: mf-target <stable|leak|warmup|cycle|handles|tree|exit|crash|idle> [options]",
    )?;
    let rest = &args[1..];
    let duration_s = num(rest, "--duration-s", 60.0)?;
    if duration_s < 1.0 || duration_s > MAX_DURATION_S as f64 {
        return Err(format!("--duration-s must be 1..={MAX_DURATION_S}"));
    }
    let end = Instant::now() + Duration::from_secs_f64(duration_s);
    let second = Duration::from_secs(1);

    match scenario {
        "idle" => while nap(end, second) {},
        "stable" => {
            let m = num(rest, "--mib", 64.0)?;
            check_mib(m)?;
            let block = touched(mib(m));
            while nap(end, second) {}
            std::hint::black_box(&block);
        }
        "leak" => {
            let base = num(rest, "--base-mib", 16.0)?;
            let rate = num(rest, "--mib-per-min", 1.0)?;
            let max = num(rest, "--max-mib", 128.0)?;
            check_mib(base)?;
            check_mib(max)?;
            let per_tick = mib(rate / 60.0);
            let mut held: Vec<Vec<u8>> = vec![touched(mib(base))];
            let mut total = mib(base);
            let cap = mib(max);
            while nap(end, second) {
                if total + per_tick <= cap && per_tick > 0 {
                    held.push(touched(per_tick));
                    total += per_tick;
                }
            }
            std::hint::black_box(&held);
        }
        "warmup" => {
            let limit = num(rest, "--limit-mib", 64.0)?;
            let ramp = num(rest, "--ramp-s", 60.0)?.max(1.0);
            check_mib(limit)?;
            let step = mib(limit / ramp);
            let cap = mib(limit);
            let mut held: Vec<Vec<u8>> = Vec::new();
            let mut total = 0usize;
            while nap(end, second) {
                if total < cap {
                    let n = step.min(cap - total).max(1);
                    held.push(touched(n));
                    total += n;
                }
            }
            std::hint::black_box(&held);
        }
        "cycle" => {
            let m = num(rest, "--mib", 32.0)?;
            let period = num(rest, "--period-s", 20.0)?.max(2.0);
            check_mib(m)?;
            let half = Duration::from_secs_f64(period / 2.0);
            while Instant::now() < end {
                let block = touched(mib(m));
                let until = (Instant::now() + half).min(end);
                while nap(until, second) {}
                std::hint::black_box(&block);
                drop(block);
                let until = (Instant::now() + half).min(end);
                while nap(until, second) {}
            }
        }
        "handles" => {
            let per_min = num(rest, "--per-min", 20.0)?;
            let max = num(rest, "--max", 128.0)?;
            if max > MAX_HANDLES as f64 {
                return Err(format!("--max must be <= {MAX_HANDLES}"));
            }
            if per_min <= 0.0 {
                return Err("--per-min must be > 0".into());
            }
            let every = Duration::from_secs_f64(60.0 / per_min);
            let mut held: Vec<File> = Vec::new();
            let mut next = Instant::now() + every;
            while nap(end, Duration::from_millis(200)) {
                if Instant::now() >= next && (held.len() as f64) < max {
                    held.push(File::open("NUL").map_err(|e| format!("cannot open NUL: {e}"))?);
                    next += every;
                }
            }
            drop(held); // all handles released explicitly before exit
        }
        "tree" => {
            let n = num(rest, "--children", 2.0)? as u64;
            let m = num(rest, "--mib", 16.0)?;
            if n > MAX_CHILDREN {
                return Err(format!("--children must be <= {MAX_CHILDREN}"));
            }
            check_mib(m * (n as f64 + 1.0))?;
            let me = std::env::current_exe().map_err(|e| e.to_string())?;
            let remaining = end
                .saturating_duration_since(Instant::now())
                .as_secs()
                .max(1);
            let mut kids = Vec::new();
            for _ in 0..n {
                let c = std::process::Command::new(&me)
                    .args([
                        "stable",
                        "--mib",
                        &m.to_string(),
                        "--duration-s",
                        &remaining.to_string(),
                    ])
                    .spawn()
                    .map_err(|e| format!("cannot spawn child: {e}"))?;
                kids.push(c);
            }
            let own = touched(mib(m));
            while nap(end, second) {}
            std::hint::black_box(&own);
            for mut k in kids {
                let _ = k.kill();
                let _ = k.wait();
            }
        }
        "spawn-tree" => {
            // P01-0R: a process that creates children IMMEDIATELY after it starts (before anything else), recursively and
            // within hard limits (depth <= 3, fan-out <= 3, at most 15 processes). Every process has its own deadline.
            let depth = num(rest, "--depth", 2.0)? as u64;
            let fanout = num(rest, "--fanout", 2.0)? as u64;
            if depth > 3 || fanout > 3 {
                return Err("--depth and --fanout must be <= 3".into());
            }
            let total: u64 = (0..=depth).map(|k| fanout.pow(k as u32)).sum();
            if total > 15 {
                return Err(format!(
                    "the tree would contain {total} processes (limit 15)"
                ));
            }
            let me = std::env::current_exe().map_err(|e| e.to_string())?;
            let remaining = end
                .saturating_duration_since(Instant::now())
                .as_secs()
                .max(1);
            let mut kids = Vec::new();
            if depth > 0 {
                for _ in 0..fanout {
                    let mut c = std::process::Command::new(&me);
                    c.args([
                        "spawn-tree",
                        "--depth",
                        &(depth - 1).to_string(),
                        "--fanout",
                        &fanout.to_string(),
                        "--duration-s",
                        &remaining.to_string(),
                    ]);
                    if let Some(d) = opt(rest, "--pid-dir") {
                        c.args(["--pid-dir", d]);
                    }
                    kids.push(c.spawn().map_err(|e| format!("cannot spawn child: {e}"))?);
                }
            }
            if let Some(d) = opt(rest, "--pid-dir") {
                // marker file named after this PID: lets tests prove that every process of the tree is gone afterwards
                let _ = std::fs::write(
                    std::path::Path::new(d).join(format!("{}.pid", std::process::id())),
                    b"",
                );
            }
            while nap(end, second) {}
            for mut k in kids {
                let _ = k.kill();
                let _ = k.wait();
            }
        }
        "exit" => {
            let after = num(rest, "--after-s", 5.0)?;
            let code = num(rest, "--code", 0.0)? as i32;
            let until = Instant::now() + Duration::from_secs_f64(after.min(duration_s));
            while nap(until, second) {}
            std::process::exit(code);
        }
        "crash" => {
            let after = num(rest, "--after-s", 5.0)?;
            let until = Instant::now() + Duration::from_secs_f64(after.min(duration_s));
            while nap(until, second) {}
            // Unexpected termination of THIS test process only (abnormal exit code, no cleanup).
            std::process::abort();
        }
        other => return Err(format!("unknown scenario {other:?}")),
    }
    Ok(0)
}

fn check_mib(m: f64) -> Result<(), String> {
    if m > MAX_MIB as f64 {
        Err(format!(
            "memory request {m} MiB exceeds the hard limit of {MAX_MIB} MiB"
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn hard_limits_are_enforced() {
        assert!(run(&a("stable --mib 257")).is_err());
        assert!(run(&a("leak --max-mib 300")).is_err());
        assert!(run(&a("handles --max 257")).is_err());
        assert!(run(&a("stable --duration-s 1301")).is_err());
        assert!(run(&a("stable --duration-s 0")).is_err());
        assert!(run(&a("tree --children 5")).is_err());
        assert!(run(&a("bogus")).is_err());
        assert!(run(&[]).is_err());
        assert!(run(&a("stable --mib nope")).is_err());
    }

    #[test]
    fn short_scenarios_complete_with_exit_zero() {
        assert_eq!(run(&a("idle --duration-s 1")).unwrap(), 0);
        assert_eq!(run(&a("stable --mib 4 --duration-s 1")).unwrap(), 0);
        assert_eq!(
            run(&a("handles --per-min 600 --max 3 --duration-s 1")).unwrap(),
            0
        );
    }
}
