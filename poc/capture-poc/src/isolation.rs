//! A07R2-B (Task 005): change of the authorised synthetic source with process isolation. EXPERIMENTAL.
//!
//! Every change = the previous worker ends (confirmed) and a new worker starts for a NEW synthetic window (new HWND, new
//! generation, new process). The SUPERVISOR process is measured after every change: total handles, `ALPC Port`, `Job`,
//! `Process` and `File` (pipe) handles. Criteria (registered before the measurement): the handle/ALPC criteria of
//! `criteria` (warm-up 5, baseline afterwards, excursion <= 4, final <= baseline + 2, Theil–Sen trends, ALPC final not
//! above baseline) PLUS: every change ended `normal_end` with worker exit 0, 0 processes left in the job, 0 live frames and
//! leased textures reported by the worker, no `Job`/`Process` handle above the baseline at the end, `File` handles with a
//! Theil–Sen trend <= 0.02 and final <= baseline + 2, no `mf-worker`/`mf-source` process left, and an unauthorised request
//! (wrong generation) refused WITHOUT starting a worker.
//!
//! What is NOT established: GPU/kernel resources that the system keeps per process or per adapter cannot be attributed to
//! this PoC from application code; the report states what was measured (own handles, process existence) and what was not.

#![deny(unsafe_code)]

use std::path::PathBuf;
use std::time::Duration;

use mf_harness::json::Json;
use mf_harness::win::{ProcessProbe, process_snapshot};

use crate::criteria::{self, Check};
use crate::handles;
use crate::lifecycle::spawn_synthetic_source;
use crate::supervisor::{Reason, SessionSpec, run_session};

/// Parameters of one A07R2-B run.
#[derive(Debug, Clone)]
pub struct Params {
    /// Number of source changes (>= 13 so that the post-warm-up window has the minimum judged cycles).
    pub cycles: u32,
    /// Capture time of one session in seconds.
    pub cycle_s: f64,
    /// Output directory (ready files, reports).
    pub out_dir: PathBuf,
    /// `mf-source.exe`.
    pub source_exe: PathBuf,
    /// `mf-worker.exe`.
    pub worker_exe: PathBuf,
    /// Adapter LUID for source and capture.
    pub adapter_luid: Option<String>,
}

fn count(m: &std::collections::BTreeMap<String, usize>, k: &str) -> f64 {
    m.get(k).copied().unwrap_or(0) as f64
}

fn series(v: &[f64]) -> Json {
    Json::Arr(v.iter().map(|x| Json::Num(*x)).collect())
}

fn leftover_processes() -> Vec<String> {
    process_snapshot()
        .map(|all| {
            all.into_iter()
                .filter(|p| {
                    let n = p.name.to_ascii_lowercase();
                    n == "mf-worker.exe" || n == "mf-source.exe"
                })
                .map(|p| format!("{}:{}", p.name, p.pid))
                .collect()
        })
        .unwrap_or_default()
}

/// Runs the scenario and returns its report (with `verdict`).
#[allow(clippy::too_many_lines)] // one linear scenario driver
pub fn run_switch(p: &Params) -> Result<Json, String> {
    if p.cycles < (criteria::WARMUP_CYCLES + criteria::MIN_JUDGED_CYCLES) as u32 {
        return Err(format!(
            "--cycles must be >= {}",
            criteria::WARMUP_CYCLES + criteria::MIN_JUDGED_CYCLES
        ));
    }
    std::fs::create_dir_all(&p.out_dir).map_err(|e| format!("out dir: {e}"))?;
    crate::wgc::keep_process_mta();
    let probe = ProcessProbe::open(std::process::id()).map_err(|e| format!("self probe: {e}"))?;
    let (mut h, mut alpc, mut jobs, mut procs, mut files) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut outcomes: Vec<Json> = Vec::new();
    let mut unexpected = 0u32;
    let (mut live_left, mut leased_left, mut job_left, mut workers_started) =
        (0i64, 0u64, 0u64, 0u32);
    let mut pids_gone = true;
    let mut generations: Vec<String> = Vec::new();

    for c in 0..p.cycles {
        let (src, id) = spawn_synthetic_source(
            &p.source_exe,
            &p.out_dir,
            &format!("sw{c}"),
            p.cycle_s + 30.0,
            p.adapter_luid.as_deref(),
        )?;
        generations.push(format!("{:016X}", id.generation.unwrap_or(0)));
        let ready = p.out_dir.join(format!("ready-sw{c}.txt"));
        let mut spec = SessionSpec::new(
            p.worker_exe.clone(),
            ready,
            p.cycle_s,
            p.out_dir.join(format!("report-sw{c}.json")),
        );
        spec.worker_args = ["--sched-fps", "60", "--verify", "0"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let r = run_session(&spec);
        drop(src); // the synthetic window of this cycle ends here
        match r {
            Ok(o) => {
                workers_started += 1;
                let ok = o.reason == Reason::NormalEnd
                    && o.worker_exit_code == Some(0)
                    && o.exit_confirmed
                    && o.job_processes_left == 0;
                if !ok {
                    unexpected += 1;
                }
                if let Some((_, live, leased)) = &o.worker_ended {
                    live_left += live.abs();
                    leased_left += leased;
                } else {
                    unexpected += 1;
                }
                job_left += o.job_processes_left;
                if process_snapshot().is_ok_and(|s| {
                    s.iter().any(|e| {
                        e.pid == o.worker_pid && e.name.eq_ignore_ascii_case("mf-worker.exe")
                    })
                }) {
                    pids_gone = false;
                }
                outcomes.push(o.to_json());
            }
            Err(e) => {
                unexpected += 1;
                outcomes.push(Json::obj([("refused_or_failed", Json::str(e))]));
            }
        }
        std::thread::sleep(Duration::from_millis(100));
        let m = probe.sample().map_err(|e| format!("probe: {e}"))?;
        let by = handles::by_type(&handles::census());
        h.push(m.handles.unwrap_or(0) as f64);
        alpc.push(count(&by, "ALPC Port"));
        jobs.push(count(&by, "Job"));
        procs.push(count(&by, "Process"));
        files.push(count(&by, "File"));
    }
    // negative control: an unauthorised request (wrong generation) must be refused and must not start a worker
    let (src, _) = spawn_synthetic_source(
        &p.source_exe,
        &p.out_dir,
        "unauth",
        20.0,
        p.adapter_luid.as_deref(),
    )?;
    let mut bad = SessionSpec::new(
        p.worker_exe.clone(),
        p.out_dir.join("ready-unauth.txt"),
        3.0,
        p.out_dir.join("report-unauth.json"),
    );
    bad.expect_generation = Some(0x0123_4567_89AB_CDEF);
    let refused = run_session(&bad);
    drop(src);
    std::thread::sleep(Duration::from_millis(FINAL_SETTLE_MS));
    let end = probe.sample().map_err(|e| format!("probe: {e}"))?;
    let end_by = handles::by_type(&handles::census());
    let (end_h, end_alpc) = (end.handles.unwrap_or(0) as f64, count(&end_by, "ALPC Port"));
    let leftovers = leftover_processes();

    let mut checks = criteria::evaluate(&criteria::Series {
        handles: &h,
        alpc: &alpc,
        final_handles: end_h,
        final_alpc: end_alpc,
    });
    let w = criteria::WARMUP_CYCLES;
    let mut push = |name: &'static str, ok: bool, detail: String| {
        checks.push(Check { name, ok, detail });
    };
    push(
        "every_change_ended_normally_with_confirmed_exit",
        unexpected == 0 && workers_started == p.cycles,
        format!(
            "{unexpected} unexpected outcomes; workers started {workers_started} of {} cycles",
            p.cycles
        ),
    );
    push(
        "no_process_left_in_job_and_no_live_frames_or_leases",
        job_left == 0 && live_left == 0 && leased_left == 0 && pids_gone,
        format!(
            "job processes left {job_left}, live frames {live_left}, leased textures {leased_left}, worker pids gone {pids_gone}"
        ),
    );
    push(
        "job_handles_final_not_above_baseline",
        count(&end_by, "Job") <= jobs[w - 1],
        format!("baseline {}, final {}", jobs[w - 1], count(&end_by, "Job")),
    );
    push(
        "process_handles_final_not_above_baseline",
        count(&end_by, "Process") <= procs[w - 1],
        format!(
            "baseline {}, final {}",
            procs[w - 1],
            count(&end_by, "Process")
        ),
    );
    let ts_f = criteria::theil_sen(&files[w - 1..]);
    push(
        "pipe_file_handles_bounded",
        ts_f <= 0.02 && count(&end_by, "File") <= files[w - 1] + 2.0,
        format!(
            "Theil-Sen {ts_f:.4}/cycle, baseline {}, final {}",
            files[w - 1],
            count(&end_by, "File")
        ),
    );
    push(
        "no_worker_or_source_process_left",
        leftovers.is_empty(),
        format!("left: {leftovers:?}"),
    );
    push(
        "unauthorised_source_refused_without_starting_a_worker",
        refused.is_err()
            && leftover_processes()
                .iter()
                .all(|s| !s.starts_with("mf-worker")),
        match &refused {
            Ok(o) => format!("NOT refused: {}", o.reason.as_str()),
            Err(e) => e.clone(),
        },
    );
    push(
        "all_sources_were_distinct_windows",
        {
            let mut g = generations.clone();
            g.sort();
            g.dedup();
            g.len() == generations.len()
        },
        format!("{} distinct generations", generations.len()),
    );
    let ok = criteria::all_ok(&checks);
    Ok(Json::obj([
        ("scenario", Json::str("switch-isolated-r2")),
        ("cycles", Json::UInt(u64::from(p.cycles))),
        ("cycle_s", Json::Num(p.cycle_s)),
        ("warmup_cycles", Json::UInt(w as u64)),
        ("supervisor_handles_after_each_change", series(&h)),
        ("supervisor_alpc_after_each_change", series(&alpc)),
        ("supervisor_job_handles_after_each_change", series(&jobs)),
        (
            "supervisor_process_handles_after_each_change",
            series(&procs),
        ),
        ("supervisor_file_handles_after_each_change", series(&files)),
        ("handles_final_after_settle", Json::Num(end_h)),
        ("alpc_final_after_settle", Json::Num(end_alpc)),
        ("worker_outcomes", Json::Arr(outcomes)),
        (
            "gpu_and_kernel_resources",
            Json::str(
                "NOT attributable from application code: only own handles of the supervisor and the existence of worker/source processes were measured; GPU memory of a worker is released by the operating system when its process ends (not measured separately)",
            ),
        ),
        (
            "checks",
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
        ),
        ("verdict", Json::str(if ok { "PASS" } else { "FAIL" })),
    ]))
}

/// Settle time before the final measurement (same as the lifecycle scenarios).
const FINAL_SETTLE_MS: u64 = crate::lifecycle::FINAL_SETTLE_MS;
