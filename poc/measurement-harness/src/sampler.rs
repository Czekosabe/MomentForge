//! The sampling loop: attach to / spawn a test process, sample at a fixed cadence, write results incrementally to
//! disk with bounded in-memory state, classify trends and write `meta.json` / `samples.csv` / `summary.json`.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::analysis::{self, Analyzer};
use crate::csvio::{self, METRICS, Sample, idx};
use crate::gpu::{EngineReading, GpuCounters, GpuReading, MemoryReading};
use crate::json::Json;
use crate::win::{
    self, Job, ProbeError, ProcessProbe, SpawnFault, SpawnMode, ThreadPolicy, ThreadReader,
    TreeProbes,
};

/// Tool version recorded in every output.
pub const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Hard cap on the duration of one run (task limit: 20 minutes per real scenario).
pub const MAX_DURATION_S: u64 = 1200;
/// Cap with `allow_long` (needs the owner's consent for long measurements; see docs).
pub const MAX_DURATION_LONG_S: u64 = 14_400;
/// Maximum number of rows the `analyze` command will read (rows beyond are counted and the verdict is withheld).
pub const MAX_ANALYSIS_ROWS: u64 = 5_000_000;

/// What to monitor.
#[derive(Debug, Clone)]
pub enum Target {
    /// An already running process (test processes only). Never terminated by the harness.
    Pid(u32),
    /// Spawn a process inside a kill-on-close job object and monitor its whole tree.
    Spawn {
        /// Executable path.
        program: String,
        /// Arguments.
        args: Vec<String>,
    },
}

/// Run configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// Label used in the run directory name.
    pub label: String,
    /// Sampling interval in milliseconds (50..=60000).
    pub interval_ms: u64,
    /// Measurement length in seconds.
    pub duration_s: u64,
    /// Warm-up exclusion for the trend analysis, in seconds.
    pub warmup_s: f64,
    /// Base directory for run directories (default `perf-results`).
    pub out_base: PathBuf,
    /// Also record per-process GPU counters into `gpu.csv`.
    pub gpu: bool,
    /// Optional file whose appearance cancels the run (used by scripts/tests).
    pub cancel_file: Option<PathBuf>,
    /// Maximum number of samples written (bounds disk; memory is bounded independently by the analyzer).
    pub max_samples: usize,
    /// Maximum size of `samples.csv` in bytes.
    pub max_bytes: u64,
    /// Allow durations above [`MAX_DURATION_S`].
    pub allow_long: bool,
    /// Interval of the (expensive, auxiliary) thread-count metric in ms; `0` disables it. Default 5000.
    pub threads_interval_ms: u64,
    /// Cadence of the per-process GPU counter read in ms (needs the gpu option); 0 = every sampling tick (P01-0 behaviour).
    /// Task 004: a slower GPU cadence keeps the expensive PDH read off most ticks; its cost is reported separately.
    pub gpu_interval_ms: u64,
    /// Source policy for thread counts.
    pub thread_policy: ThreadPolicy,
    /// How a spawned child is placed into the job (default: create suspended, assign, resume).
    pub spawn_mode: SpawnMode,
    /// Test-only fault injection into process creation.
    pub spawn_fault: SpawnFault,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            label: "run".into(),
            interval_ms: 1000,
            duration_s: 60,
            warmup_s: 60.0,
            out_base: PathBuf::from("perf-results"),
            gpu: false,
            cancel_file: None,
            max_samples: 20_000,
            max_bytes: 16 * 1024 * 1024,
            allow_long: false,
            threads_interval_ms: 5000,
            gpu_interval_ms: 0,
            thread_policy: ThreadPolicy::Auto,
            spawn_mode: SpawnMode::SuspendedAssign,
            spawn_fault: SpawnFault::None,
        }
    }
}

impl Config {
    /// Validates user-supplied values. Invalid input is rejected, never clamped silently.
    pub fn validate(&self) -> Result<(), String> {
        if self.label.is_empty()
            || self.label.len() > 40
            || !self
                .label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!(
                "label must be 1-40 chars of [A-Za-z0-9_-], got {:?}",
                self.label
            ));
        }
        if !(50..=60_000).contains(&self.interval_ms) {
            return Err(format!(
                "interval must be 50..=60000 ms, got {}",
                self.interval_ms
            ));
        }
        let cap = if self.allow_long {
            MAX_DURATION_LONG_S
        } else {
            MAX_DURATION_S
        };
        if self.duration_s == 0 || self.duration_s > cap {
            return Err(format!(
                "duration must be 1..={cap} s (use --allow-long only with the owner's consent), got {}",
                self.duration_s
            ));
        }
        if !self.warmup_s.is_finite() || self.warmup_s < 0.0 {
            return Err(format!(
                "warm-up must be a non-negative number, got {}",
                self.warmup_s
            ));
        }
        if self.max_samples == 0 || self.max_samples > 5_000_000 {
            return Err(format!(
                "max-samples must be 1..=5000000, got {}",
                self.max_samples
            ));
        }
        if !(4096..=256 * 1024 * 1024).contains(&self.max_bytes) {
            return Err(format!(
                "max-bytes must be 4096..=268435456, got {}",
                self.max_bytes
            ));
        }
        if self.threads_interval_ms != 0
            && !(self.interval_ms..=3_600_000).contains(&self.threads_interval_ms)
        {
            return Err(format!(
                "threads-interval-ms must be 0 (off) or between the sampling interval ({}) and 3600000, got {}",
                self.interval_ms, self.threads_interval_ms
            ));
        }
        if self.gpu_interval_ms != 0
            && !(self.interval_ms..=3_600_000).contains(&self.gpu_interval_ms)
        {
            return Err(format!(
                "gpu-interval-ms must be 0 (every tick) or between the sampling interval ({}) and 3600000, got {}",
                self.interval_ms, self.gpu_interval_ms
            ));
        }
        Ok(())
    }
}

/// Why a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// The configured duration elapsed.
    DurationElapsed,
    /// The monitored process exited (normally or not).
    TargetExited,
    /// Cancelled by Ctrl+C / cancel file.
    Cancelled,
    /// `max_samples` reached.
    SampleLimit,
    /// `max_bytes` reached.
    ByteLimit,
}

impl EndReason {
    /// Stable identifier used in JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            EndReason::DurationElapsed => "duration_elapsed",
            EndReason::TargetExited => "target_exited",
            EndReason::Cancelled => "cancelled",
            EndReason::SampleLimit => "sample_limit",
            EndReason::ByteLimit => "byte_limit",
        }
    }
}

/// Failures that prevent a run from starting or from writing its results.
#[derive(Debug)]
pub enum RunError {
    /// Invalid configuration.
    Config(String),
    /// The target could not be probed.
    Target(ProbeError),
    /// Spawning the target failed (the child was terminated and never ran uncontrolled).
    Spawn(String),
    /// Output could not be written.
    Output(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Config(s) => write!(f, "invalid configuration: {s}"),
            RunError::Target(e) => write!(f, "target error: {e}"),
            RunError::Spawn(s) => write!(f, "cannot start target: {s}"),
            RunError::Output(s) => write!(f, "cannot write output: {s}"),
        }
    }
}

impl std::error::Error for RunError {}

/// Outcome of a completed run.
#[derive(Debug)]
pub struct RunResult {
    /// Directory holding the output files.
    pub run_dir: PathBuf,
    /// Why the run ended.
    pub ended: EndReason,
    /// Exit code of the monitored process if it exited during the run.
    pub target_exit_code: Option<u32>,
    /// Number of samples written.
    pub samples: u64,
    /// The summary that was written to `summary.json`.
    pub summary: Json,
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Windows version string from `cmd /c ver` (no unsafe, no identifying data).
pub fn os_version() -> String {
    Command::new("cmd")
        .args(["/c", "ver"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

fn logical_cpus() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

fn io_err(what: &str, path: &Path, e: &std::io::Error) -> RunError {
    RunError::Output(format!("{what} {}: {e}", path.display()))
}

/// Reads a `samples.csv` (or a run directory) **as a stream** and returns the analysis JSON. Memory use is bounded by
/// the analyzer (not by the file size). Damaged rows or input beyond `max_rows` withhold the trend verdicts.
pub fn analyze_file(path: &Path, warmup_s: f64, max_rows: u64) -> Result<Json, String> {
    let file = if path.is_dir() {
        path.join("samples.csv")
    } else {
        path.to_path_buf()
    };
    let f = File::open(&file).map_err(|e| format!("cannot open {}: {e}", file.display()))?;
    let mut an = Analyzer::default();
    let st = csvio::for_each_sample(std::io::BufReader::new(f), max_rows, |s| an.push(s))
        .map_err(|e| e.to_string())?;
    let complete = st.skipped == 0 && st.over_limit == 0;
    let reason = format!(
        "{} malformed row(s) skipped, {} row(s) beyond the {} row analysis limit",
        st.skipped, st.over_limit, max_rows
    );
    let (metrics, trends) = an.finish(warmup_s, complete, &reason);
    Ok(Json::obj([
        (
            "source",
            Json::str(
                file.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            ),
        ),
        ("samples_read", Json::UInt(st.rows)),
        (
            "data_integrity",
            Json::obj([
                (
                    "status",
                    Json::str(if complete { "COMPLETE" } else { "INCOMPLETE" }),
                ),
                ("rows_skipped_malformed", Json::UInt(st.skipped)),
                ("rows_beyond_analysis_limit", Json::UInt(st.over_limit)),
            ]),
        ),
        ("metrics", metrics),
        ("trends", trends),
    ]))
}

struct RunDir {
    path: PathBuf,
    files: Vec<String>,
}

impl RunDir {
    fn create(cfg: &Config) -> Result<Self, RunError> {
        let id = format!(
            "{}-{}-{}",
            cfg.label,
            now_unix_ms() / 1000,
            std::process::id()
        );
        let path = cfg.out_base.join(id);
        fs::create_dir_all(&path)
            .map_err(|e| io_err("cannot create output directory", &path, &e))?;
        Ok(Self {
            path,
            files: Vec::new(),
        })
    }

    fn write(&mut self, name: &str, content: &str) -> Result<(), RunError> {
        let p = self.path.join(name);
        fs::write(&p, content).map_err(|e| io_err("cannot write", &p, &e))?;
        if !self.files.iter().any(|f| f == name) {
            self.files.push(name.to_string());
        }
        Ok(())
    }
}

/// n / mean / p50 / p95 / p99 / max of a (bounded) series; `Null` when empty.
fn series_summary(v: &[f64]) -> Json {
    if v.is_empty() {
        return Json::Null;
    }
    let mut w = v.to_vec();
    w.sort_by(f64::total_cmp);
    let q = |p: f64| Json::opt(crate::stats::percentile_sorted(&w, p));
    Json::obj([
        ("n", Json::UInt(w.len() as u64)),
        ("mean", Json::Num(w.iter().sum::<f64>() / w.len() as f64)),
        ("p50", q(50.0)),
        ("p95", q(95.0)),
        ("p99", q(99.0)),
        ("max", Json::Num(w[w.len() - 1])),
    ])
}

/// Formats one GPU reading as `gpu.csv` rows (`t_mono_ms,pid,kind,luid,name,value`). Unavailable values are `NA`.
pub fn format_gpu_rows(
    t_ms: f64,
    pid: u32,
    engines: &[EngineReading],
    memory: &[MemoryReading],
) -> Vec<String> {
    let mut rows = Vec::with_capacity(engines.len() + 2 * memory.len());
    for e in engines {
        rows.push(format!(
            "{t_ms:.3},{pid},engine_util_pct,{},{}|{},{:.3}",
            e.luid, e.engine, e.engtype, e.utilization_pct
        ));
    }
    for m in memory {
        rows.push(format!(
            "{t_ms:.3},{pid},mem_dedicated_bytes,{},,{}",
            m.luid,
            m.dedicated_bytes.map_or("NA".into(), |v| v.to_string())
        ));
        rows.push(format!(
            "{t_ms:.3},{pid},mem_shared_bytes,{},,{}",
            m.luid,
            m.shared_bytes.map_or("NA".into(), |v| v.to_string())
        ));
    }
    rows
}

fn percent(delta_cpu_ms: f64, delta_wall_ms: f64) -> Option<f64> {
    (delta_wall_ms > 0.0).then(|| (delta_cpu_ms / delta_wall_ms * 100.0).max(0.0))
}

/// Runs one measurement. See module docs. Never leaves a spawned test process alive.
pub fn run(cfg: &Config, target: Target) -> Result<RunResult, RunError> {
    cfg.validate().map_err(RunError::Config)?;
    let cpus = logical_cpus();
    let mut dir = RunDir::create(cfg)?;
    let result = attach_and_run(cfg, &mut dir, target, cpus);
    if result.is_err() {
        // A failed run must not leave an empty output directory behind. `remove_dir` only succeeds when the
        // directory is empty, so partial data written before a late failure is never deleted.
        let _ = fs::remove_dir(&dir.path);
    }
    result
}

fn attach_and_run(
    cfg: &Config,
    dir: &mut RunDir,
    target: Target,
    cpus: usize,
) -> Result<RunResult, RunError> {
    let mut job: Option<Job> = None;
    let mut child: Option<std::process::Child> = None;
    let (probe, mode, command) = match &target {
        Target::Pid(pid) => (
            ProcessProbe::open(*pid).map_err(RunError::Target)?,
            "pid",
            String::new(),
        ),
        Target::Spawn { program, args } => {
            let j = Job::new_kill_on_close().map_err(|c| {
                RunError::Spawn(format!("cannot create job object (Win32 error {c})"))
            })?;
            let mut cmd = Command::new(program);
            cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null());
            let c = win::spawn_in_job(&j, &mut cmd, cfg.spawn_mode, cfg.spawn_fault)
                .map_err(|e| RunError::Spawn(format!("{program}: {e}")))?;
            let mut c = c;
            let pr = match ProcessProbe::open(c.id()) {
                Ok(p) => p,
                Err(e) => {
                    j.terminate(1);
                    let _ = c.wait();
                    return Err(RunError::Target(e));
                }
            };
            job = Some(j);
            child = Some(c);
            let cmd_text = std::iter::once(
                Path::new(program)
                    .file_name()
                    .map_or_else(|| program.clone(), |n| n.to_string_lossy().into_owned()),
            )
            .chain(args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ");
            (pr, "spawn", cmd_text)
        }
    };
    // Everything below must clean up the spawned process, whatever happens.
    let result = run_inner(cfg, dir, &probe, job.as_ref(), cpus, mode, &command);
    if let Some(j) = &job {
        j.terminate(0xC0DE);
    }
    if let Some(c) = &mut child {
        let _ = c.wait();
    }
    result
}

fn run_inner(
    cfg: &Config,
    dir: &mut RunDir,
    probe: &ProcessProbe,
    job: Option<&Job>,
    cpus: usize,
    mode: &str,
    command: &str,
) -> Result<RunResult, RunError> {
    let pid = probe.pid();
    let self_probe = ProcessProbe::open(std::process::id()).ok();
    let self_start = self_probe.as_ref().and_then(|p| p.sample().ok());
    let wall_start = Instant::now();

    let meta = Json::obj([
        ("tool", Json::str("mf-harness")),
        ("tool_version", Json::str(TOOL_VERSION)),
        (
            "build_profile",
            Json::str(if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }),
        ),
        ("os_version", Json::str(os_version())),
        ("logical_cpus", Json::UInt(cpus as u64)),
        (
            "config",
            Json::obj([
                ("label", Json::str(cfg.label.clone())),
                ("interval_ms", Json::UInt(cfg.interval_ms)),
                ("duration_s", Json::UInt(cfg.duration_s)),
                ("warmup_s", Json::Num(cfg.warmup_s)),
                ("max_samples", Json::UInt(cfg.max_samples as u64)),
                ("max_bytes", Json::UInt(cfg.max_bytes)),
                ("gpu", Json::Bool(cfg.gpu)),
                ("threads_interval_ms", Json::UInt(cfg.threads_interval_ms)),
                (
                    "thread_policy",
                    Json::str(format!("{:?}", cfg.thread_policy)),
                ),
                ("spawn_mode", Json::str(format!("{:?}", cfg.spawn_mode))),
            ]),
        ),
        (
            "target",
            Json::obj([
                ("mode", Json::str(mode)),
                ("pid", Json::UInt(u64::from(pid))),
                ("image", Json::str(probe.image_name())),
                ("start_filetime", Json::UInt(probe.start_filetime())),
                ("command", Json::str(command)),
                ("job_tree_monitoring", Json::Bool(job.is_some())),
            ]),
        ),
        (
            "cpu_percent_definition",
            Json::str(
                "cpu_pct_core: 100 = one logical CPU fully busy; cpu_pct_total = cpu_pct_core / logical_cpus",
            ),
        ),
        (
            "na_definition",
            Json::str("NA = metric unavailable for this sample (never zero)"),
        ),
        (
            "threads_definition",
            Json::str(
                "threads/tree_threads are read every threads_interval_ms; ticks without a read are NA (values are never carried forward); threads_t_ms is the time of the actual read",
            ),
        ),
    ]);
    dir.write("meta.json", &meta.pretty())?;

    let csv_path = dir.path.join("samples.csv");
    let mut csv = BufWriter::new(
        File::create(&csv_path).map_err(|e| io_err("cannot create", &csv_path, &e))?,
    );
    dir.files.push("samples.csv".into());
    let header = csvio::header();
    writeln!(csv, "{header}").map_err(|e| io_err("cannot write", &csv_path, &e))?;
    let mut bytes_written = header.len() as u64 + 1;

    let mut gpu: Option<GpuCounters> = None;
    let mut gpu_csv: Option<BufWriter<File>> = None;
    let mut gpu_reads_csv: Option<BufWriter<File>> = None;
    let mut availability: BTreeMap<String, String> = BTreeMap::new();
    if cfg.gpu {
        match GpuCounters::open() {
            Ok(g) => {
                let p = dir.path.join("gpu.csv");
                match File::create(&p) {
                    Ok(f) => {
                        let mut w = BufWriter::new(f);
                        let _ = writeln!(w, "t_mono_ms,pid,kind,luid,name,value");
                        gpu_csv = Some(w);
                        dir.files.push("gpu.csv".into());
                        // Task 005 (A11R2): explicit time stamps of every GPU read (start/end on the run clock), so a row
                        // of gpu.csv is never mistaken for a fresh observation of another tick.
                        let rp = dir.path.join("gpu_reads.csv");
                        if let Ok(rf) = File::create(&rp) {
                            let mut rw = BufWriter::new(rf);
                            let _ = writeln!(
                                rw,
                                "read_index,tick_index,read_start_ms,read_end_ms,cost_us,rows_written"
                            );
                            gpu_reads_csv = Some(rw);
                            dir.files.push("gpu_reads.csv".into());
                        }
                        gpu = Some(g);
                    }
                    Err(e) => {
                        availability.insert(
                            "gpu".into(),
                            format!("UNAVAILABLE: cannot create gpu.csv: {e}"),
                        );
                    }
                }
            }
            Err(e) => {
                availability.insert("gpu".into(), format!("UNAVAILABLE: {e}"));
            }
        }
    }

    let interval = Duration::from_millis(cfg.interval_ms);
    let threads_interval = Duration::from_millis(cfg.threads_interval_ms);
    let duration = Duration::from_secs(cfg.duration_s);
    let start = Instant::now();
    let mut next_tick = start;
    let mut next_threads = start;
    let mut analyzer = Analyzer::default();
    let mut tree = TreeProbes::default();
    let mut thread_reader = ThreadReader::new(cfg.thread_policy);
    let mut prev: Option<(f64, f64)> = None;
    let mut prev_t_ms: Option<f64> = None;
    let mut late_ticks = 0u64;
    let mut ended = EndReason::DurationElapsed;
    let mut exit_code: Option<u32> = None;
    let mut first_failures: BTreeMap<&'static str, u32> = BTreeMap::new();
    let mut ws_gt_peak_samples = 0u64;
    let mut ws_gt_peak_max_gap = 0u64;
    let mut gpu_rows = 0u64;
    let gpu_interval = Duration::from_millis(cfg.gpu_interval_ms);
    let mut next_gpu = start;
    // Bounded window of GPU read costs (first GPU_COST_WINDOW reads) plus exact count/sum/max of all reads.
    const GPU_COST_WINDOW: usize = 4096;
    let mut gpu_cost_window: Vec<f64> = Vec::new();
    let mut gpu_cost_window_capped = false;
    let (mut gpu_reads, mut gpu_cost_sum, mut gpu_cost_max) = (0u64, 0.0f64, 0.0f64);
    let mut written = 0u64;
    // Per-tick cost series (bounded by `max_samples`): total cost INCLUDING the GPU read, split by whether the tick read GPU.
    let mut tick_total_us: Vec<f64> = Vec::new();
    let mut tick_total_gpu_us: Vec<f64> = Vec::new();
    let mut tick_total_nogpu_us: Vec<f64> = Vec::new();
    let mut interval_abs_err_ms: Vec<f64> = Vec::new();
    let empty_threads: HashMap<u32, u32> = HashMap::new();

    'outer: loop {
        loop {
            if win::cancel_requested() || cfg.cancel_file.as_ref().is_some_and(|p| p.exists()) {
                ended = EndReason::Cancelled;
                break 'outer;
            }
            let now = Instant::now();
            if now >= next_tick {
                break;
            }
            std::thread::sleep((next_tick - now).min(Duration::from_millis(50)));
        }
        if start.elapsed() >= duration {
            break;
        }
        if written >= cfg.max_samples as u64 {
            ended = EndReason::SampleLimit;
            break;
        }
        if bytes_written >= cfg.max_bytes {
            ended = EndReason::ByteLimit;
            break;
        }

        let tick_began = Instant::now();
        let t_ms = start.elapsed().as_secs_f64() * 1000.0;
        let mut s = Sample::empty(written, t_ms, now_unix_ms(), pid, probe.start_filetime());
        match probe.sample() {
            Ok(m) => {
                s.v[idx::PRIVATE] = m.private_bytes.map(|v| v as f64);
                s.v[idx::WORKING_SET] = m.working_set.map(|v| v as f64);
                s.v[idx::PEAK_WS] = m.peak_working_set.map(|v| v as f64);
                if let Some(gap) = m.ws_exceeds_peak_bytes {
                    // L-13: raw values stay in the CSV; the inconsistent sample is only counted.
                    ws_gt_peak_samples += 1;
                    ws_gt_peak_max_gap = ws_gt_peak_max_gap.max(gap);
                }
                s.v[idx::CPU_TIME] = m.cpu_time_ms;
                s.v[idx::HANDLES] = m.handles.map(|v| v as f64);
                s.v[idx::IO_READ_OPS] = m.io_read_ops.map(|v| v as f64);
                s.v[idx::IO_WRITE_OPS] = m.io_write_ops.map(|v| v as f64);
                s.v[idx::IO_READ_BYTES] = m.io_read_bytes.map(|v| v as f64);
                s.v[idx::IO_WRITE_BYTES] = m.io_write_bytes.map(|v| v as f64);
                for (what, code) in m.failures {
                    first_failures.entry(what).or_insert(code);
                }
                if let (Some(cpu), Some((pt, pc))) = (m.cpu_time_ms, prev) {
                    let core = percent(cpu - pc, t_ms - pt);
                    s.v[idx::CPU_PCT_CORE] = core;
                    s.v[idx::CPU_PCT_TOTAL] = core.map(|c| c / cpus as f64);
                }
                if let Some(cpu) = m.cpu_time_ms {
                    prev = Some((t_ms, cpu));
                }
            }
            Err(ProbeError::Exited { code }) => {
                exit_code = code;
                ended = EndReason::TargetExited;
                break;
            }
            Err(e) => {
                first_failures.entry("probe").or_insert(match e {
                    ProbeError::Os { code, .. } => code,
                    _ => 0,
                });
            }
        }

        // Thread counts: auxiliary metric on its own cadence. A tick that does not read it leaves it NA.
        let mut thread_map: Option<HashMap<u32, u32>> = None;
        if cfg.threads_interval_ms > 0 && Instant::now() >= next_threads {
            let read_t_ms = start.elapsed().as_secs_f64() * 1000.0;
            let t0 = Instant::now();
            match thread_reader.read() {
                Ok((map, _source)) => {
                    s.v[idx::THREADS_T] = Some(read_t_ms);
                    s.v[idx::THREADS_COST] = Some(t0.elapsed().as_secs_f64() * 1e6);
                    if let Some(n) = map.get(&pid) {
                        s.v[idx::THREADS] = Some(f64::from(*n));
                    }
                    thread_map = Some(map);
                }
                Err(status) => {
                    first_failures
                        .entry("threads(all sources failed)")
                        .or_insert(status);
                }
            }
            next_threads += threads_interval;
            if next_threads < Instant::now() {
                next_threads = Instant::now() + threads_interval;
            }
        }
        if let Some(j) = job {
            match tree.sample(j, thread_map.as_ref().unwrap_or(&empty_threads)) {
                Ok(t) => {
                    s.v[idx::TREE_PROCS] = Some(t.procs as f64);
                    s.v[idx::TREE_PRIVATE] = t.private_bytes.map(|v| v as f64);
                    s.v[idx::TREE_WS] = t.working_set.map(|v| v as f64);
                    s.v[idx::TREE_HANDLES] = t.handles.map(|v| v as f64);
                    s.v[idx::TREE_THREADS] = if thread_map.is_some() {
                        t.threads.map(|v| v as f64)
                    } else {
                        None
                    };
                    s.v[idx::TREE_CPU] = j.cpu_time_ms();
                    if t.truncated {
                        first_failures
                            .entry("tree(truncated: more than 64 processes)")
                            .or_insert(0);
                    }
                }
                Err(code) => {
                    first_failures.entry("tree").or_insert(code);
                }
            }
        }
        s.v[idx::DISK_FREE] = win::disk_free_bytes(&dir.path).map(|v| v as f64);
        if let Some(prev_t) = prev_t_ms {
            s.v[idx::INTERVAL_ERR] = Some((t_ms - prev_t) - cfg.interval_ms as f64);
        }
        prev_t_ms = Some(t_ms);

        // GPU (long format, only rows that belong to this PID — never whole-adapter values). Its own cadence
        // (`gpu_interval_ms`, 0 = every tick) and its own cost: the tick cost below EXCLUDES this read.
        let mut gpu_read_us: Option<f64> = None;
        let gpu_due = cfg.gpu_interval_ms == 0 || Instant::now() >= next_gpu;
        if gpu_due && let (Some(g), Some(w)) = (gpu.as_mut(), gpu_csv.as_mut()) {
            let gpu_t0 = Instant::now();
            let gpu_read_start_ms = start.elapsed().as_secs_f64() * 1000.0;
            let rows_before = gpu_rows;
            if cfg.gpu_interval_ms > 0 {
                next_gpu += gpu_interval;
                if next_gpu < Instant::now() {
                    next_gpu = Instant::now() + gpu_interval;
                }
            }
            match g.read_for_pid(pid) {
                Ok(GpuReading::Data { engines, memory }) => {
                    availability.insert(
                        "gpu".into(),
                        "OK: GPU instances found for the process".into(),
                    );
                    for row in format_gpu_rows(t_ms, pid, &engines, &memory) {
                        let _ = writeln!(w, "{row}");
                        gpu_rows += 1;
                    }
                    if gpu_rows >= 2_000_000 {
                        gpu = None;
                        availability.insert("gpu".into(), "STOPPED: gpu row limit reached".into());
                    }
                }
                Ok(GpuReading::NoInstance) => {
                    availability.entry("gpu".into()).or_insert_with(|| "NO_INSTANCE: counters work, but the process had no GPU instance (not zero)".into());
                }
                Ok(GpuReading::Priming) => {}
                Err(e) => {
                    availability.insert("gpu".into(), format!("ERROR: {e}"));
                    gpu = None;
                }
            }
            let us = gpu_t0.elapsed().as_secs_f64() * 1e6;
            gpu_read_us = Some(us);
            if let Some(w) = gpu_reads_csv.as_mut() {
                let _ = writeln!(
                    w,
                    "{},{},{:.3},{:.3},{:.1},{}",
                    gpu_reads,
                    written,
                    gpu_read_start_ms,
                    start.elapsed().as_secs_f64() * 1000.0,
                    us,
                    gpu_rows - rows_before
                );
            }
            if gpu_cost_window.len() < GPU_COST_WINDOW {
                gpu_cost_window.push(us);
            } else {
                gpu_cost_window_capped = true;
            }
            gpu_reads += 1;
            gpu_cost_sum += us;
            gpu_cost_max = gpu_cost_max.max(us);
        }

        // Tick cost WITHOUT the GPU read (the GPU read cost is reported separately in `sampling.gpu_read_cost_us`).
        s.v[idx::COST_US] =
            Some((tick_began.elapsed().as_secs_f64() * 1e6 - gpu_read_us.unwrap_or(0.0)).max(0.0));
        let row = s.to_row();
        writeln!(csv, "{row}").map_err(|e| io_err("cannot write", &csv_path, &e))?;
        csv.flush()
            .map_err(|e| io_err("cannot flush", &csv_path, &e))?;
        bytes_written += row.len() as u64 + 1;
        analyzer.push(&s);
        written += 1;
        let total_us = tick_began.elapsed().as_secs_f64() * 1e6;
        tick_total_us.push(total_us);
        if gpu_read_us.is_some() {
            tick_total_gpu_us.push(total_us);
        } else {
            tick_total_nogpu_us.push(total_us);
        }
        if let Some(e) = s.v[idx::INTERVAL_ERR] {
            interval_abs_err_ms.push(e.abs());
        }

        next_tick += interval;
        let now = Instant::now();
        if next_tick < now {
            late_ticks += 1;
            next_tick = now;
        }
    }
    let _ = csv.flush();
    if let Some(w) = gpu_csv.as_mut() {
        let _ = w.flush();
    }
    if let Some(w) = gpu_reads_csv.as_mut() {
        let _ = w.flush();
    }

    if exit_code.is_none()
        && ended != EndReason::TargetExited
        && let Some(code) = probe.exit_status()
    {
        exit_code = code;
        if ended == EndReason::DurationElapsed {
            ended = EndReason::TargetExited;
        }
    }

    let (metrics, trends) = analyzer.finish(cfg.warmup_s, true, "");
    for (i, name) in METRICS.iter().enumerate() {
        let sparse_ok = *name == "threads"
            || *name == "threads_t_ms"
            || *name == "threads_cost_us"
            || *name == "tree_threads";
        if analyzer.rows() > 0
            && !analyzer.had_value(i)
            && !availability.contains_key(*name)
            && !(sparse_ok && cfg.threads_interval_ms == 0)
            && !name.starts_with("tree_")
        {
            availability.insert((*name).to_string(), "UNAVAILABLE for every sample".into());
        }
    }
    if cfg.threads_interval_ms == 0 {
        availability.insert(
            "threads".into(),
            "DISABLED (--threads-interval-ms 0)".into(),
        );
    } else {
        availability.insert(
            "threads".into(),
            format!(
                "read every {} ms; {}",
                cfg.threads_interval_ms,
                thread_reader.note()
            ),
        );
    }
    for (what, code) in &first_failures {
        availability
            .entry(format!("api:{what}"))
            .or_insert_with(|| {
                format!("first failure: Win32 error / NTSTATUS {code} (0x{code:08X})")
            });
    }
    let wall_s = wall_start.elapsed().as_secs_f64();
    let self_end = self_probe.as_ref().and_then(|p| p.sample().ok());
    let self_json = match (self_start, self_end) {
        (Some(a), Some(b)) => {
            let cpu_ms = b.cpu_time_ms.zip(a.cpu_time_ms).map(|(e, s)| e - s);
            Json::obj([
                ("cpu_time_ms", Json::opt(cpu_ms)),
                (
                    "cpu_pct_of_one_core",
                    Json::opt(cpu_ms.and_then(|c| percent(c, wall_s * 1000.0))),
                ),
                (
                    "cpu_pct_of_machine",
                    Json::opt(
                        cpu_ms
                            .and_then(|c| percent(c, wall_s * 1000.0))
                            .map(|p| p / cpus as f64),
                    ),
                ),
                (
                    "peak_working_set_bytes",
                    Json::opt(b.peak_working_set.map(|v| v as f64)),
                ),
                (
                    "private_bytes_end",
                    Json::opt(b.private_bytes.map(|v| v as f64)),
                ),
                ("handles_end", Json::opt(b.handles.map(|v| v as f64))),
            ])
        }
        _ => Json::str("UNAVAILABLE"),
    };
    let sj = |s: Option<crate::stats::Summary>| {
        s.map_or(Json::Null, |x| analysis::summary_json(&x, false))
    };
    let summary = Json::obj([
        ("tool_version", Json::str(TOOL_VERSION)),
        ("ended_reason", Json::str(ended.as_str())),
        (
            "target_exit_code",
            exit_code.map_or(Json::Null, |c| Json::UInt(u64::from(c))),
        ),
        (
            "target_exit_code_hex",
            exit_code.map_or(Json::Null, |c| Json::str(format!("0x{c:08X}"))),
        ),
        ("samples", Json::UInt(written)),
        ("measured_duration_s", Json::Num(analyzer.duration_s())),
        ("harness_wall_s", Json::Num(wall_s)),
        ("interval_ms", Json::UInt(cfg.interval_ms)),
        ("metrics", metrics),
        ("trends", trends),
        (
            "sampling",
            Json::obj([
                ("sample_cost_us", sj(analyzer.descriptive(idx::COST_US))),
                (
                    "abs_interval_error_ms",
                    sj(analyzer.descriptive(idx::INTERVAL_ERR)),
                ),
                ("threads_read_cost_us", sj(analyzer.threads_cost())),
                ("late_ticks_skipped", Json::UInt(late_ticks)),
                (
                    "tick_total_cost_us_incl_gpu_read",
                    series_summary(&tick_total_us),
                ),
                (
                    "tick_total_cost_us_ticks_with_gpu_read",
                    series_summary(&tick_total_gpu_us),
                ),
                (
                    "tick_total_cost_us_ticks_without_gpu_read",
                    series_summary(&tick_total_nogpu_us),
                ),
                (
                    "tick_total_cost_us_first_half",
                    series_summary(&tick_total_us[..tick_total_us.len() / 2]),
                ),
                (
                    "tick_total_cost_us_second_half",
                    series_summary(&tick_total_us[tick_total_us.len() / 2..]),
                ),
                (
                    "interval_error_abs_ms",
                    series_summary(&interval_abs_err_ms),
                ),
                ("gpu_interval_ms", Json::UInt(cfg.gpu_interval_ms)),
                ("gpu_reads", Json::UInt(gpu_reads)),
                (
                    "gpu_read_cost_us",
                    if gpu_reads == 0 {
                        Json::Null
                    } else {
                        let mut w = gpu_cost_window.clone();
                        w.sort_by(f64::total_cmp);
                        Json::obj([
                            ("n_all_reads", Json::UInt(gpu_reads)),
                            ("mean_all_reads", Json::Num(gpu_cost_sum / gpu_reads as f64)),
                            ("max_all_reads", Json::Num(gpu_cost_max)),
                            ("window_n", Json::UInt(w.len() as u64)),
                            ("window_capped", Json::Bool(gpu_cost_window_capped)),
                            (
                                "window_p50",
                                Json::opt(crate::stats::percentile_sorted(&w, 50.0)),
                            ),
                            (
                                "window_p95",
                                Json::opt(crate::stats::percentile_sorted(&w, 95.0)),
                            ),
                        ])
                    },
                ),
                // L-13: samples where the OS returned WorkingSetSize > PeakWorkingSetSize (raw values kept).
                ("ws_gt_peak_samples", Json::UInt(ws_gt_peak_samples)),
                ("ws_gt_peak_max_gap_bytes", Json::UInt(ws_gt_peak_max_gap)),
            ]),
        ),
        ("harness_self", self_json),
        (
            "availability",
            Json::Obj(
                availability
                    .into_iter()
                    .map(|(k, v)| (k, Json::Str(v)))
                    .collect(),
            ),
        ),
        ("output_bytes_samples_csv", Json::UInt(bytes_written)),
        ("gpu_rows", Json::UInt(gpu_rows)),
        (
            "files",
            Json::Arr(
                dir.files
                    .iter()
                    .map(|f| Json::str(f.clone()))
                    .chain(std::iter::once(Json::str("summary.json")))
                    .collect(),
            ),
        ),
    ]);
    dir.write("summary.json", &summary.pretty())?;
    Ok(RunResult {
        run_dir: dir.path.clone(),
        ended,
        target_exit_code: exit_code,
        samples: written,
        summary,
    })
}

/// Deletes the files a run created (as listed in its `summary.json`), then the directory if empty.
/// Refuses anything that is not a harness run directory (`meta.json` must exist) or lists path separators.
pub fn clean_run_dir(dir: &Path) -> Result<usize, String> {
    if !dir.join("meta.json").is_file() {
        return Err(format!(
            "{} is not a harness run directory (no meta.json)",
            dir.display()
        ));
    }
    let mut names: Vec<String> = vec![
        "meta.json".into(),
        "samples.csv".into(),
        "gpu.csv".into(),
        "summary.json".into(),
    ];
    if let Ok(text) = fs::read_to_string(dir.join("summary.json")) {
        for part in text.split('"') {
            if part.ends_with(".csv") || part.ends_with(".json") {
                names.push(part.to_string());
            }
        }
    }
    names.sort();
    names.dedup();
    let mut removed = 0;
    for n in names {
        if n.contains(['/', '\\']) || n.contains("..") {
            continue;
        }
        let p = dir.join(&n);
        if p.is_file() && fs::remove_file(&p).is_ok() {
            removed += 1;
        }
    }
    let _ = fs::remove_dir(dir); // only succeeds when empty: files we did not create are left untouched
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_interval_validation_accepts_zero_and_slower_than_sampling_only() {
        let base = Config {
            interval_ms: 1000,
            ..Config::default()
        };
        for (gpu_ms, ok) in [
            (0, true),
            (999, false),
            (1000, true),
            (5000, true),
            (3_600_001, false),
        ] {
            let c = Config {
                gpu_interval_ms: gpu_ms,
                ..base.clone()
            };
            assert_eq!(c.validate().is_ok(), ok, "gpu_interval_ms={gpu_ms}");
        }
    }

    #[test]
    fn config_validation_rejects_bad_values() {
        let ok = Config::default();
        assert!(ok.validate().is_ok());
        for bad in [
            Config {
                interval_ms: 0,
                ..Config::default()
            },
            Config {
                interval_ms: 49,
                ..Config::default()
            },
            Config {
                interval_ms: 60_001,
                ..Config::default()
            },
            Config {
                duration_s: 0,
                ..Config::default()
            },
            Config {
                duration_s: MAX_DURATION_S + 1,
                ..Config::default()
            },
            Config {
                warmup_s: -1.0,
                ..Config::default()
            },
            Config {
                warmup_s: f64::NAN,
                ..Config::default()
            },
            Config {
                max_samples: 0,
                ..Config::default()
            },
            Config {
                max_samples: 5_000_001,
                ..Config::default()
            },
            Config {
                max_bytes: 10,
                ..Config::default()
            },
            Config {
                label: "bad label!".into(),
                ..Config::default()
            },
            Config {
                label: String::new(),
                ..Config::default()
            },
            Config {
                threads_interval_ms: 500,
                ..Config::default()
            },
            Config {
                threads_interval_ms: 3_600_001,
                ..Config::default()
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        assert!(
            Config {
                duration_s: MAX_DURATION_S + 1,
                allow_long: true,
                ..Config::default()
            }
            .validate()
            .is_ok()
        );
        assert!(
            Config {
                threads_interval_ms: 0,
                ..Config::default()
            }
            .validate()
            .is_ok(),
            "0 disables the thread metric"
        );
    }

    #[test]
    fn gpu_rows_are_per_pid_long_format_and_keep_unavailable_values_as_na() {
        let engines = [EngineReading {
            luid: "0x00000000_0x00011420".into(),
            engine: "6".into(),
            engtype: "Video Codec 0".into(),
            utilization_pct: 12.5,
        }];
        let memory = [
            MemoryReading {
                luid: "0x00000000_0x00011420".into(),
                dedicated_bytes: Some(1_048_576),
                shared_bytes: None,
            },
            MemoryReading {
                luid: "0x00000000_0x000122C1".into(),
                dedicated_bytes: None,
                shared_bytes: Some(4096),
            },
        ];
        let rows = format_gpu_rows(1500.0, 4242, &engines, &memory);
        assert_eq!(rows.len(), 1 + 2 * 2);
        assert_eq!(
            rows[0],
            "1500.000,4242,engine_util_pct,0x00000000_0x00011420,6|Video Codec 0,12.500"
        );
        assert_eq!(
            rows[1],
            "1500.000,4242,mem_dedicated_bytes,0x00000000_0x00011420,,1048576"
        );
        assert_eq!(
            rows[2], "1500.000,4242,mem_shared_bytes,0x00000000_0x00011420,,NA",
            "an unavailable value must be NA, never 0"
        );
        assert!(rows[3].ends_with(",,NA") && rows[4].ends_with(",,4096"));
        assert!(
            rows.iter().all(|r| r.split(',').count() == 6),
            "fixed 6-column schema: {rows:?}"
        );
    }

    #[test]
    fn percent_handles_zero_wall_time() {
        assert_eq!(percent(10.0, 0.0), None);
        assert_eq!(percent(50.0, 100.0), Some(50.0));
        assert_eq!(
            percent(-1.0, 100.0),
            Some(0.0),
            "tiny negative deltas from clock granularity clamp to 0"
        );
    }
}
