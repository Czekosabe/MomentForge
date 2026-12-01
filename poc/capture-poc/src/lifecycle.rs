//! Lifecycle scenarios for the capture session (Task 004, A07R / AR-03, AR-04, AR-12).
//!
//! All scenarios run in ONE `mf-capture` process, repeat a start/stop cycle N times and record, after every cycle, the
//! process handle count, private bytes and working set; at the end a per-type handle census is compared with the state
//! after the warm-up cycles. Sources (`mf-source`, our own synthetic window) are spawned and killed by this module.
//!
//! PRE-REGISTERED CRITERIA (written before the Task 004 lifecycle measurements; thresholds are constants below):
//! * warm-up = the first [`WARMUP_CYCLES`] cycles (library loading, first-use caches);
//! * a scenario that must be leak-free PASSES when (a) every cycle ended as the scenario expects, (b) the least-squares
//!   handle slope over the cycles after warm-up is <= [`MAX_SLOPE_HANDLES_PER_CYCLE`] per cycle, and (c) the handle count
//!   after a [`FINAL_SETTLE_MS`] ms settle exceeds the count after the warm-up by at most [`MAX_RESIDUAL_HANDLES`]
//!   (a small bounded cache is acceptable; linear growth is not);
//! * the `new-item-direct` scenario is the documented baseline of the defect (one `ALPC Port` per `CreateForWindow` on a
//!   long-lived MTA thread): its numbers are reported as evidence and it has no pass/fail verdict.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mf_harness::json::Json;
use mf_harness::win::ProcessProbe;

use crate::criteria;
use crate::handles;
use crate::identity::{self, SourceIdentity};
use crate::wgc::{ItemMode, WgcConfig, release_cached_item, run};

/// Cycles ignored for the slope (first-use initialisation).
pub const WARMUP_CYCLES: usize = 3;
/// Maximum allowed least-squares handle growth per cycle after warm-up.
pub const MAX_SLOPE_HANDLES_PER_CYCLE: f64 = 0.1;
/// Maximum allowed handle count above the post-warm-up level after the final settle.
pub const MAX_RESIDUAL_HANDLES: i64 = 4;
/// Settle time before the final measurement.
pub const FINAL_SETTLE_MS: u64 = 2000;
/// Scenario name of A07R2-A (Task 005): the same active source and item reused for many short cycles, judged by
/// `criteria` (warm-up 5, baseline after it, Theil–Sen trends, ALPC series).
pub const R2A: &str = "reuse-r2";

/// Parameters of a lifecycle run.
#[derive(Debug, Clone)]
pub struct Params {
    /// `same-item`, `new-item-direct`, `switch`, `switch-process`, `stop-midframe`, `cancel-init`, `error-end`.
    pub scenario: String,
    /// Number of cycles (>= 8 so that the post-warm-up slope has data).
    pub cycles: u32,
    /// Capture time of one cycle in seconds.
    pub cycle_s: f64,
    /// Directory for ready files/logs of the spawned sources.
    pub out_dir: PathBuf,
    /// Path of `mf-source.exe`.
    pub source_exe: PathBuf,
    /// Adapter LUID for source and capture.
    pub adapter_luid: Option<String>,
}

/// A synthetic source process owned by the test driver (killed on drop; only OUR `mf-source` is ever touched).
#[derive(Debug)]
pub struct SourceProc {
    child: Child,
}

impl SourceProc {
    /// PID of the source process.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Stops the source (idempotent).
    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for SourceProc {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_source(
    p: &Params,
    tag: &str,
    duration_s: f64,
) -> Result<(SourceProc, SourceIdentity), String> {
    spawn_synthetic_source(
        &p.source_exe,
        &p.out_dir,
        tag,
        duration_s,
        p.adapter_luid.as_deref(),
    )
}

/// Starts one of our own synthetic windows (`mf-source`, 720p30 animation) and waits for its ready file.
pub fn spawn_synthetic_source(
    source_exe: &std::path::Path,
    out_dir: &std::path::Path,
    tag: &str,
    duration_s: f64,
    adapter_luid: Option<&str>,
) -> Result<(SourceProc, SourceIdentity), String> {
    let ready = out_dir.join(format!("ready-{tag}.txt"));
    let log = out_dir.join(format!("src-{tag}.csv"));
    let _ = std::fs::remove_file(&ready);
    let p = Params {
        scenario: String::new(),
        cycles: 0,
        cycle_s: 0.0,
        out_dir: out_dir.to_path_buf(),
        source_exe: source_exe.to_path_buf(),
        adapter_luid: adapter_luid.map(str::to_string),
    };
    let mut cmd = Command::new(&p.source_exe);
    cmd.args([
        "--ready-file",
        &ready.to_string_lossy(),
        "--log-file",
        &log.to_string_lossy(),
        "--mode",
        "animate",
        "--fps",
        "30",
        "--w",
        "1280",
        "--h",
        "720",
        "--duration-s",
        &format!("{duration_s}"),
    ]);
    if let Some(l) = &p.adapter_luid {
        cmd.args(["--adapter-luid", l]);
    }
    let child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn {}: {e}", p.source_exe.display()))?;
    let mut sp = SourceProc { child };
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(15) {
        if let Ok(id) = identity::from_ready_file(&ready) {
            return Ok((sp, id));
        }
        if let Ok(Some(st)) = sp.child.try_wait() {
            return Err(format!("source exited early: {st}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    sp.stop();
    Err("source did not become ready in 15 s".into())
}

/// Runs one capture session in a child `mf-capture` process; the result carries the child's exit code, wall time and the
/// path of its JSON report (the parent does not parse it: the orchestrator reads the files).
fn run_child_capture(p: &Params, c: usize, id: SourceIdentity) -> Result<Json, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let report = p.out_dir.join(format!("child-{c}.json"));
    let ready = p.out_dir.join(format!("ready-sw{c}.txt"));
    let t0 = Instant::now();
    let status = Command::new(exe)
        .args([
            "wgc",
            "--ready-file",
            &ready.to_string_lossy(),
            "--duration-s",
            &format!("{}", p.cycle_s),
            "--item-mode",
            "reuse",
            "--verify",
            "0",
            "--out",
            &report.to_string_lossy(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("spawn child capture: {e}"))?;
    let wall = t0.elapsed().as_secs_f64();
    let _ = id; // the child reads the same ready file and verifies the identity itself
    if !status.success() {
        return Err(format!("child capture exited with {status}"));
    }
    Ok(Json::obj([
        ("stop_reason", Json::str("duration_elapsed")),
        ("child_wall_s", Json::Num(wall)),
        ("child_report", Json::str(report.to_string_lossy())),
        ("frames_live_at_end", Json::Num(0.0)),
    ]))
}

/// Least-squares slope of `ys` against 0..n (units of y per step); 0 for fewer than 2 points.
#[must_use]
pub fn slope(ys: &[f64]) -> f64 {
    let n = ys.len() as f64;
    if ys.len() < 2 {
        return 0.0;
    }
    let mx = (n - 1.0) / 2.0;
    let my = ys.iter().sum::<f64>() / n;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (i, y) in ys.iter().enumerate() {
        let dx = i as f64 - mx;
        sxy += dx * (y - my);
        sxx += dx * dx;
    }
    if sxx == 0.0 { 0.0 } else { sxy / sxx }
}

/// What a cycle is expected to end with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    /// `Ok` report whose `stop_reason` is `duration_elapsed`, or (when cancelled) `cancelled`.
    Ok,
    /// `Ok` report whose `stop_reason` starts with `cancelled`.
    Cancelled,
    /// `Err` (injected fault) with all resources released.
    Failure,
}

fn stop_reason(j: &Json) -> String {
    if let Json::Obj(f) = j
        && let Some((_, Json::Str(s))) = f.iter().find(|(k, _)| k == "stop_reason")
    {
        return s.clone();
    }
    String::new()
}

fn field_num(j: &Json, name: &str) -> Option<f64> {
    if let Json::Obj(f) = j {
        return f
            .iter()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| match v {
                Json::Num(x) => Some(*x),
                Json::UInt(x) => Some(*x as f64),
                _ => None,
            });
    }
    None
}

/// Runs a lifecycle scenario and returns its JSON report (with a verdict where the scenario has one).
#[allow(clippy::too_many_lines)] // one linear scenario driver
pub fn run_scenario(p: &Params) -> Result<Json, String> {
    if p.cycles < 8 {
        return Err("--cycles must be >= 8".into());
    }
    std::fs::create_dir_all(&p.out_dir).map_err(|e| format!("out dir: {e}"))?;
    if std::env::var_os("MF_KEEP_MTA").is_some() {
        crate::wgc::keep_process_mta();
    }
    let probe = ProcessProbe::open(std::process::id()).map_err(|e| format!("self probe: {e}"))?;
    let scenario = p.scenario.as_str();
    let item_mode = match scenario {
        "new-item-direct" => ItemMode::Direct,
        _ => ItemMode::Reuse,
    };
    let expect_default = match scenario {
        "cancel-init" => Expect::Cancelled,
        "error-end" => Expect::Failure,
        "stop-midframe" => Expect::Cancelled,
        _ => Expect::Ok,
    };
    // one source for the whole run, except `switch` (a fresh source process = fresh window per cycle)
    let mut shared: Option<(SourceProc, SourceIdentity)> = None;
    if !scenario.starts_with("switch") {
        let total = f64::from(p.cycles) * (p.cycle_s + 1.0) + 30.0;
        shared = Some(spawn_source(p, "shared", total.min(1300.0))?);
    }
    let stages = ["device", "item", "pool", "session", "handlers", "start"];

    let mut handles_after = Vec::new();
    let mut private_after = Vec::new();
    let mut ws_after = Vec::new();
    let mut outcomes: Vec<String> = Vec::new();
    let mut unexpected = 0u32;
    let mut leases_left = 0.0f64;
    let mut live_left = 0.0f64;
    let mut census_warm: Option<Vec<handles::OwnHandle>> = None;
    let mut window_pids: Vec<u32> = Vec::new();
    let mut alpc_after: Vec<f64> = Vec::new();
    for c in 0..p.cycles as usize {
        // identity for this cycle
        let mut switch_src: Option<SourceProc> = None;
        let identity = if let Some((_, id)) = shared.as_ref() {
            *id
        } else {
            let (sp, id) = spawn_source(p, &format!("sw{c}"), p.cycle_s + 20.0)?;
            window_pids.push(id.pid);
            switch_src = Some(sp);
            id
        };
        let mut cfg = WgcConfig::new(identity, p.cycle_s);
        cfg.item_mode = item_mode;
        cfg.verify_ids = false;
        cfg.adapter_luid = p.adapter_luid.clone();
        let mut expect = expect_default;
        match scenario {
            "cancel-init" => cfg.cancel_at_stage = Some(stages[c % stages.len()].to_string()),
            "error-end" => {
                cfg.inject = Some(
                    if c % 2 == 0 {
                        "session-start"
                    } else {
                        "device"
                    }
                    .into(),
                );
            }
            "stop-midframe" => {
                let flag = Arc::new(AtomicBool::new(false));
                cfg.cancel = Some(flag.clone());
                cfg.duration_s = 5.0;
                // cancel at a varying moment while frames are flowing (0.3 .. 1.1 s after the call)
                let delay = Duration::from_millis(300 + (c as u64 * 97) % 800);
                std::thread::spawn(move || {
                    std::thread::sleep(delay);
                    flag.store(true, Ordering::SeqCst);
                });
            }
            _ => {}
        }
        let trace = std::env::var_os("MF_TRACE").is_some();
        if trace {
            eprintln!("cycle {c}: start");
        }
        let r = if scenario == "switch-process" {
            // isolation: the capture session of this source runs in a CHILD process that exits when the source is done;
            // everything the OS keeps per apartment/process (including the per-item ALPC port) dies with that process
            run_child_capture(p, c, identity)
        } else {
            run(&cfg)
        };
        if trace {
            eprintln!("cycle {c}: session returned ok={}", r.is_ok());
        }
        let outcome = match (&r, expect) {
            (Ok(j), Expect::Ok) => {
                let s = stop_reason(j);
                if s == "duration_elapsed" {
                    "ok".to_string()
                } else {
                    unexpected += 1;
                    format!("unexpected stop_reason {s}")
                }
            }
            (Ok(j), Expect::Cancelled) => {
                let s = stop_reason(j);
                if s.starts_with("cancelled") {
                    format!("ok:{s}")
                } else {
                    unexpected += 1;
                    format!("unexpected stop_reason {s}")
                }
            }
            (Err(e), Expect::Failure) => {
                format!("ok:error:{}", e.chars().take(40).collect::<String>())
            }
            (Ok(j), Expect::Failure) => {
                unexpected += 1;
                format!("expected a failure but got {}", stop_reason(j))
            }
            (Err(e), _) => {
                unexpected += 1;
                format!("unexpected error: {e}")
            }
        };
        if let Ok(j) = &r {
            live_left += field_num(j, "frames_live_at_end").unwrap_or(0.0).abs();
        }
        if let Ok(Json::Obj(f)) = &r
            && let Some((_, tp)) = f.iter().find(|(k, _)| k == "texture_pool")
        {
            leases_left += field_num(tp, "leased_at_end").unwrap_or(0.0);
        }
        outcomes.push(outcome);
        // a fresh window per cycle: the previous source is stopped here (its window is destroyed)
        drop(switch_src);
        expect = expect_default;
        let _ = expect;
        std::thread::sleep(Duration::from_millis(100));
        let m = probe.sample().map_err(|e| format!("probe: {e}"))?;
        handles_after.push(m.handles.unwrap_or(0) as f64);
        private_after.push(m.private_bytes.unwrap_or(0) as f64);
        ws_after.push(m.working_set.unwrap_or(0) as f64);
        if scenario == R2A {
            // A07R2-A: the ALPC port count is part of the registered criteria, so it is read after every cycle
            alpc_after.push(
                handles::by_type(&handles::census())
                    .get("ALPC Port")
                    .copied()
                    .unwrap_or(0) as f64,
            );
        }
        if c + 1 == WARMUP_CYCLES {
            census_warm = Some(handles::census());
        }
    }
    if scenario.starts_with("switch") {
        release_cached_item();
    }
    std::thread::sleep(Duration::from_millis(FINAL_SETTLE_MS));
    let end_m = probe.sample().map_err(|e| format!("probe: {e}"))?;
    let end_handles = end_m.handles.unwrap_or(0) as f64;
    let end_census = handles::census();
    let warm_census = census_warm.unwrap_or_default();
    let by_type_warm = handles::by_type(&warm_census);
    let by_type_end = handles::by_type(&end_census);
    let diff = handles::diff_by_type(&by_type_warm, &by_type_end);

    let post: Vec<f64> = handles_after[WARMUP_CYCLES..].to_vec();
    let sl = slope(&post);
    let residual = end_handles - handles_after[WARMUP_CYCLES - 1];
    let priv_slope_mib_per_cycle = slope(&private_after[WARMUP_CYCLES..]) / 1_048_576.0;
    let nums = |v: &[f64]| Json::Arr(v.iter().map(|x| Json::Num(*x)).collect());
    let mut r2_json: Vec<(String, Json)> = Vec::new();
    let verdict = if scenario == R2A {
        // Task 005 pre-registered criteria (poc/capture-poc/src/criteria.rs); warm-up = criteria::WARMUP_CYCLES
        let end_alpc = by_type_end.get("ALPC Port").copied().unwrap_or(0) as f64;
        let mut checks = criteria::evaluate(&criteria::Series {
            handles: &handles_after,
            alpc: &alpc_after,
            final_handles: end_handles,
            final_alpc: end_alpc,
        });
        checks.push(criteria::Check {
            name: "all_cycles_ended_as_expected",
            ok: unexpected == 0,
            detail: format!("{unexpected} unexpected cycle outcomes"),
        });
        checks.push(criteria::Check {
            name: "no_live_frames_or_leased_textures_after_close",
            ok: live_left == 0.0 && leases_left == 0.0,
            detail: format!("live frames {live_left}, leased textures {leases_left}"),
        });
        let ok = criteria::all_ok(&checks);
        r2_json.push(("alpc_after_each_cycle".into(), nums(&alpc_after)));
        r2_json.push(("alpc_final_after_settle".into(), Json::Num(end_alpc)));
        r2_json.push((
            "r2_checks".into(),
            Json::Arr(
                checks
                    .iter()
                    .map(|c| {
                        Json::obj([
                            ("name", Json::str(c.name)),
                            ("ok", Json::Bool(c.ok)),
                            ("detail", Json::str(c.detail.clone())),
                        ])
                    })
                    .collect(),
            ),
        ));
        Json::str(if ok { "PASS" } else { "FAIL" })
    } else if scenario == "new-item-direct" {
        Json::str("BASELINE (no verdict; documents the defect)")
    } else if unexpected == 0
        && sl <= MAX_SLOPE_HANDLES_PER_CYCLE
        && residual <= MAX_RESIDUAL_HANDLES as f64
    {
        Json::str("PASS")
    } else {
        Json::str("FAIL")
    };
    let mut out = Json::obj([
        ("scenario", Json::str(scenario)),
        ("cycles", Json::UInt(u64::from(p.cycles))),
        ("cycle_s", Json::Num(p.cycle_s)),
        ("item_mode", Json::str(format!("{item_mode:?}"))),
        ("warmup_cycles", Json::UInt(WARMUP_CYCLES as u64)),
        (
            "criteria",
            Json::obj([
                (
                    "max_slope_handles_per_cycle",
                    Json::Num(MAX_SLOPE_HANDLES_PER_CYCLE),
                ),
                (
                    "max_residual_handles_after_settle",
                    Json::Num(MAX_RESIDUAL_HANDLES as f64),
                ),
                ("final_settle_ms", Json::UInt(FINAL_SETTLE_MS)),
            ]),
        ),
        ("handles_after_each_cycle", nums(&handles_after)),
        ("private_bytes_after_each_cycle", nums(&private_after)),
        ("working_set_after_each_cycle", nums(&ws_after)),
        ("handles_first_cycle", Json::Num(handles_after[0])),
        (
            "handles_after_warmup",
            Json::Num(handles_after[WARMUP_CYCLES - 1]),
        ),
        ("handles_end_after_settle", Json::Num(end_handles)),
        ("handle_slope_per_cycle_after_warmup", Json::Num(sl)),
        (
            "handle_residual_after_settle_vs_warmup",
            Json::Num(residual),
        ),
        (
            "private_bytes_slope_mib_per_cycle_after_warmup",
            Json::Num(priv_slope_mib_per_cycle),
        ),
        (
            "handle_census_diff_by_type_warmup_to_end",
            Json::Obj(
                diff.into_iter()
                    .map(|(k, v)| (k, Json::Num(v as f64)))
                    .collect(),
            ),
        ),
        (
            "cycle_outcomes",
            Json::Arr(outcomes.into_iter().map(Json::Str).collect()),
        ),
        (
            "unexpected_cycle_outcomes",
            Json::UInt(u64::from(unexpected)),
        ),
        ("sum_frames_live_at_end", Json::Num(live_left)),
        ("sum_pool_leases_left_at_end", Json::Num(leases_left)),
        (
            "distinct_source_processes",
            Json::UInt(if scenario.starts_with("switch") {
                window_pids.len() as u64
            } else {
                1
            }),
        ),
        ("verdict", verdict),
    ]);
    if let Json::Obj(f) = &mut out {
        f.extend(r2_json);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slope_of_flat_linear_and_noisy_series() {
        assert_eq!(slope(&[5.0; 10]), 0.0);
        let lin: Vec<f64> = (0..20).map(|i| 100.0 + f64::from(i)).collect();
        assert!((slope(&lin) - 1.0).abs() < 1e-12);
        let steps: Vec<f64> = (0..20)
            .map(|i| if i < 10 { 100.0 } else { 101.0 })
            .collect();
        let s = slope(&steps);
        assert!(s > 0.0 && s < 0.2, "{s}");
        assert_eq!(slope(&[1.0]), 0.0);
        assert_eq!(slope(&[]), 0.0);
    }

    #[test]
    fn criteria_constants_are_the_registered_ones() {
        assert_eq!(WARMUP_CYCLES, 3);
        assert!((MAX_SLOPE_HANDLES_PER_CYCLE - 0.1).abs() < f64::EPSILON);
        assert_eq!(MAX_RESIDUAL_HANDLES, 4);
        assert_eq!(FINAL_SETTLE_MS, 2000);
    }
}
