#![forbid(unsafe_code)]
//! TEST TOOL (Task 036, Phase 06-H, ADR 0068 §9): the monitor path of the common source model with a SYNTHETIC topology and a SYNTHETIC picture source,
//! through the real recording engine (`SourceSlot` -> `UserSelectedMonitorPolicy` -> backend -> `SlotFeed` -> `run_live`) and a check of the decoded file.
//! It never reads the real display topology and never creates a capture item: the topology is a value of this program and the pictures are generated
//! numbered frames (`recording_core::synthetic`). Its results are evidence of category 3 (common engine with a synthetic source), never of real monitor
//! capture (category 4, NOT RUN). Never started by the product.
//!
//! ```text
//! mf-monitor-sim --scenario record|loss-same|loss-other|stale-grant|init-error|ambiguous|disconnect-before-start|id-reuse
//!                [--ffmpeg F --ffprobe P --out NEW_DIR] [--seconds 4] [--fps 30] [--mutate accept-other]
//! ```
//! Output: one JSON line; exit 0 when the scenario ended as its rule expects, 1 otherwise, 2 for a bad command line. `--mutate accept-other` is the
//! negative control of `loss-other`: the synthetic source records the OTHER monitor after a refused return, so the file check must fail.

use capture_win::arg_value;
use capture_win::monitor_list::{
    self, IdSalt, MonitorSys, RawGdiMonitor, RawSource, RawTarget, RawTopology, build_list,
};
use capture_win::source_monitor::{
    UserSelectedMonitorPolicy, monitor_candidate, take_issued_monitor_grant,
};
use recording_core::RecError;
use recording_core::encode::VideoEncoderKind;
use recording_core::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
use recording_core::pipeline::{SyntheticConfig, run_live};
use recording_core::session::{SourceBinding, StopReason};
use recording_core::source::{
    Backends, Candidate, CaptureBackend, Grant, MonitorIdentity, Refusal, SlotFeed, SlotState,
    SourceIdentity, SourceKind, SourceSlot,
};
use recording_core::time::Fps;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const W: u32 = 640;
const H: u32 = 360;
/// Pictures of the OTHER monitor carry numbers from here on (never expected in a file).
const OTHER_BASE: u32 = 0x0080_0000;
/// The frame at which the chosen monitor changes in the loss scenarios.
const LOSE_AT: u32 = 45;
const GRACE_MS: u64 = 1000;

/// Synthetic feeds dropped (resource release check).
static DROPPED: AtomicU32 = AtomicU32::new(0);

fn target(id: u32, path: &str, connector: u32) -> RawTarget {
    RawTarget {
        adapter_luid: 0x7000_0001,
        id,
        available: true,
        technology: 5,
        rotation: 1,
        refresh: (60_000, 1000),
        friendly: "Synthetic 24".into(),
        device_path: path.into(),
        edid: Some((0x1111, 0x2222)),
        connector,
    }
}

/// Two monitors with the same name and model on two connectors (the "identical names" case), 640x360 each.
fn topology() -> RawTopology {
    let src = |id: u32, n: u32, x: i32, t: RawTarget| RawSource {
        adapter_luid: 0x7000_0001,
        id,
        gdi_name: format!(r"\\.\DISPLAY{n}"),
        width: W,
        height: H,
        x,
        y: 0,
        targets: vec![t],
    };
    RawTopology {
        sources: vec![
            src(0, 1, 0, target(100, "syn-a", 1)),
            src(1, 2, W as i32, target(101, "syn-b", 2)),
        ],
        monitors: vec![
            RawGdiMonitor {
                hmonitor: 0x10,
                gdi_name: r"\\.\DISPLAY1".into(),
                primary: true,
                dpi: Some(96),
            },
            RawGdiMonitor {
                hmonitor: 0x20,
                gdi_name: r"\\.\DISPLAY2".into(),
                primary: false,
                dpi: Some(96),
            },
        ],
        problem: None,
    }
}

/// The synthetic topology: a value of this program, changed by the scenario.
struct SimSys(Mutex<RawTopology>);
impl MonitorSys for SimSys {
    fn read(&self) -> RawTopology {
        self.0.lock().map(|t| t.clone()).unwrap_or_default()
    }
}
impl SimSys {
    fn set(&self, t: RawTopology) {
        if let Ok(mut g) = self.0.lock() {
            *g = t;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Steady,
    /// At LOSE_AT the chosen monitor changes mode; after 400 ms it is back exactly as it was.
    LoseAndReturn,
    /// At LOSE_AT the chosen monitor is unplugged and ANOTHER monitor gets its handle.
    LoseToOther {
        mutate: bool,
    },
}

/// The SYNTHETIC monitor backend: opens a numbered-picture source for a grant of the monitor policy (one-time capability, fresh verification).
struct SimBackend {
    sys: Arc<SimSys>,
    salt: IdSalt,
    script: Script,
    fps: u32,
    fail_begin: bool,
    slot: Arc<Mutex<Option<Arc<Mutex<SourceSlot>>>>>,
}

impl CaptureBackend for SimBackend {
    fn kind(&self) -> SourceKind {
        SourceKind::Monitor
    }
    fn open(&self, grant: &Grant, _stop: Arc<AtomicBool>) -> Result<Box<dyn FrameFeed>, Refusal> {
        let SourceIdentity::Monitor(m) = grant.identity() else {
            return Err(Refusal::Unsupported("monitors only".into()));
        };
        if grant.policy() != UserSelectedMonitorPolicy::NAME || !take_issued_monitor_grant(m) {
            return Err(Refusal::NotAuthorized(
                "grant not issued by the monitor policy".into(),
            ));
        }
        monitor_list::verify(self.sys.as_ref(), self.salt, m)
            .map_err(|e| Refusal::IdentityChanged(e.to_string()))?;
        let binding = grant
            .identity()
            .session_binding()
            .ok_or(Refusal::Incomplete)?;
        Ok(Box::new(SimFeed {
            binding,
            identity: m.clone(),
            sys: Arc::clone(&self.sys),
            salt: self.salt,
            script: self.script,
            fail_begin: self.fail_begin,
            period: Duration::from_nanos(1_000_000_000 / u64::from(self.fps.max(1))),
            pool: None,
            next_at: None,
            index: 0,
            lost_at: None,
            changed: false,
            other: None,
            slot: Arc::clone(&self.slot),
            stats: FeedStats::default(),
            pending: Vec::new(),
        }))
    }
}

struct SimFeed {
    binding: SourceBinding,
    identity: MonitorIdentity,
    sys: Arc<SimSys>,
    salt: IdSalt,
    script: Script,
    fail_begin: bool,
    period: Duration,
    pool: Option<Arc<BufferPool>>,
    next_at: Option<Instant>,
    index: u32,
    lost_at: Option<Instant>,
    /// The scripted change of the topology happened (once).
    changed: bool,
    /// The binding of the monitor that took the handle (loss-other), once reported.
    other: Option<SourceBinding>,
    slot: Arc<Mutex<Option<Arc<Mutex<SourceSlot>>>>>,
    stats: FeedStats,
    pending: Vec<FeedEvent>,
}

impl Drop for SimFeed {
    fn drop(&mut self) {
        DROPPED.fetch_add(1, Ordering::SeqCst);
    }
}

impl SimFeed {
    /// The identity check of a monitor (as the live feed does with the real topology): only the same identity is valid.
    fn valid(&self) -> bool {
        monitor_list::verify(self.sys.as_ref(), self.salt, &self.identity).is_ok()
    }
    fn slot_active(&self) -> bool {
        self.slot
            .lock()
            .ok()
            .and_then(|s| s.as_ref().map(Arc::clone))
            .is_some_and(|s| {
                s.lock()
                    .is_ok_and(|s| matches!(s.state(), SlotState::Active))
            })
    }
}

impl FrameFeed for SimFeed {
    fn binding(&self) -> SourceBinding {
        self.binding
    }
    fn picture_size(&self) -> Option<(u32, u32)> {
        Some((W, H))
    }
    fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), RecError> {
        if self.fail_begin {
            return Err(RecError(
                "synthetic backend: device initialisation failed (scripted)".into(),
            ));
        }
        self.pool = Some(pool);
        self.next_at = Some(Instant::now());
        Ok(())
    }
    fn next(&mut self, timeout: Duration) -> FeedEvent {
        if let Some(e) = self.pending.pop() {
            return e;
        }
        let (Some(pool), Some(due)) = (self.pool.clone(), self.next_at) else {
            return FeedEvent::End;
        };
        let now = Instant::now();
        if now < due {
            std::thread::sleep((due - now).min(timeout));
            if Instant::now() < due {
                return FeedEvent::Idle;
            }
        }
        self.next_at = Some(due + self.period);
        // the scripted change of the topology
        if !self.changed && self.index == LOSE_AT {
            self.changed = true;
            match self.script {
                Script::Steady => {}
                Script::LoseAndReturn => {
                    let mut t = topology();
                    t.sources[0].width = 1280; // the chosen monitor (the first) changes its mode
                    self.sys.set(t);
                }
                Script::LoseToOther { .. } => {
                    let mut t = topology();
                    t.sources[0].targets[0] = target(105, "syn-other", 3); // unplugged; another monitor gets the same handle
                    self.sys.set(t);
                }
            }
        }
        if self.script == Script::LoseAndReturn
            && self
                .lost_at
                .is_some_and(|t| t.elapsed() > Duration::from_millis(400))
        {
            self.sys.set(topology());
        }
        let valid = self.valid();
        if !valid && self.lost_at.is_none() {
            self.lost_at = Some(Instant::now());
            if let Script::LoseToOther { .. } = self.script {
                // what answers to the handle now is another monitor: reported as such (the slot and the session must refuse it)
                let l = build_list(&self.sys.read(), self.salt);
                self.other = l
                    .entries
                    .iter()
                    .find(|e| e.identity.hmonitor == self.identity.hmonitor)
                    .and_then(|e| SourceIdentity::Monitor(e.identity.clone()).session_binding());
                if let Some(o) = self.other {
                    self.pending.push(FeedEvent::Returned(o));
                }
            }
            return FeedEvent::Lost;
        }
        if valid && self.lost_at.is_some() {
            self.lost_at = None;
            return FeedEvent::Returned(self.binding);
        }
        let number = if self.lost_at.is_some() {
            // lost: nothing of the chosen monitor exists. A correct engine never resumes on the other monitor; the negative control records it anyway.
            let accept = matches!(self.script, Script::LoseToOther { mutate: true })
                || (self.other.is_some() && self.slot_active());
            if !accept {
                return FeedEvent::Idle;
            }
            OTHER_BASE + self.index
        } else {
            self.index
        };
        let mut data = pool.take();
        recording_core::synthetic::fill_bgra(&mut data, W as usize, H as usize, number);
        self.index = self.index.wrapping_add(1);
        self.stats.delivered += 1;
        FeedEvent::Picture {
            data,
            at: Some(Instant::now()),
        }
    }
    fn stats(&self) -> FeedStats {
        self.stats
    }
}

fn json_str(s: &str) -> String {
    format!("{s:?}")
}

struct Args {
    scenario: String,
    ffmpeg: Option<PathBuf>,
    ffprobe: Option<PathBuf>,
    out: Option<PathBuf>,
    seconds: u64,
    fps: u32,
    mutate: bool,
}

fn chosen(list: &[Candidate], i: usize) -> Option<MonitorIdentity> {
    match &list.get(i)?.identity {
        SourceIdentity::Monitor(m) => Some(m.clone()),
        _ => None,
    }
}

/// select -> authorize -> start with the synthetic backend; `before_start` changes the topology between the grant and the start.
fn run(a: &Args) -> Result<(bool, String), String> {
    let salt = IdSalt::fresh();
    let sys = Arc::new(SimSys(Mutex::new(topology())));
    // the scenario's topology at discovery
    match a.scenario.as_str() {
        "ambiguous" => {
            let mut t = topology();
            t.sources[0].targets.push(target(102, "syn-c", 3)); // clone: one picture, two physical monitors
            sys.set(t);
        }
        "disconnect-before-start" | "id-reuse" | "stale-grant" => {}
        _ => {}
    }
    let list: Vec<Candidate> = monitor_list::list_monitors(sys.as_ref(), salt)
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| monitor_candidate(u32::try_from(i).unwrap_or(u32::MAX), e))
        .collect();
    let names_equal = list.len() == 2;
    let mut slot = SourceSlot::new().with_lost_grace_ms(GRACE_MS);
    let select = slot.select(&list, 0);
    if a.scenario == "ambiguous" {
        // a clone has no single physical target: its identity is partial (Incomplete) or it is unavailable - refused either way, never "the first one"
        let ok = matches!(select, Err(Refusal::Incomplete | Refusal::Unavailable(_)))
            && slot.selected().is_none();
        return Ok((
            ok,
            format!(
                "\"refused\":{},\"stage\":\"select\"",
                json_str(&format!("{select:?}"))
            ),
        ));
    }
    select.map_err(|r| format!("select: {r}"))?;
    let choice = chosen(&list, 0);
    match a.scenario.as_str() {
        "disconnect-before-start" => {
            let mut t = topology();
            t.sources[0].targets[0].available = false;
            sys.set(t);
        }
        "id-reuse" => {
            let mut t = topology();
            t.sources[0].targets[0] = target(105, "syn-other", 3); // the same handle now names another monitor
            sys.set(t);
        }
        _ => {}
    }
    let policy =
        UserSelectedMonitorPolicy::new(choice, Arc::clone(&sys) as Arc<dyn MonitorSys>, salt);
    let auth = slot.authorize(&policy);
    if matches!(a.scenario.as_str(), "disconnect-before-start" | "id-reuse") {
        let ok = auth.is_err() && slot.grant().is_none();
        return Ok((
            ok,
            format!(
                "\"refused\":{},\"stage\":\"authorize\"",
                json_str(&format!("{auth:?}"))
            ),
        ));
    }
    auth.map_err(|r| format!("authorize: {r}"))?;
    if a.scenario == "stale-grant" {
        let mut t = topology();
        t.sources[1].x = -(W as i32); // ANOTHER monitor moved: the verified topology changed after the grant
        sys.set(t);
    }
    let script = match a.scenario.as_str() {
        "loss-same" => Script::LoseAndReturn,
        "loss-other" => Script::LoseToOther { mutate: a.mutate },
        _ => Script::Steady,
    };
    let slot_handle = Arc::new(Mutex::new(None));
    let mut be = Backends::new();
    be.register(Box::new(SimBackend {
        sys: Arc::clone(&sys),
        salt,
        script,
        fps: a.fps,
        fail_begin: a.scenario == "init-error",
        slot: Arc::clone(&slot_handle),
    }))
    .map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let out = a.out.clone().ok_or("--out is required")?;
    let feed = match slot.start(&be, Arc::clone(&stop)) {
        Ok(f) => f,
        Err(r) => {
            let ok = a.scenario == "stale-grant"
                && matches!(r, Refusal::IdentityChanged(_))
                && !out.exists();
            return Ok((
                ok,
                format!(
                    "\"refused\":{},\"stage\":\"start\",\"created_something\":{}",
                    json_str(&r.to_string()),
                    out.exists()
                ),
            ));
        }
    };
    if a.scenario == "stale-grant" {
        return Ok((false, "\"refused\":null,\"stage\":\"none\"".into()));
    }
    let slot = Arc::new(Mutex::new(slot));
    if let Ok(mut h) = slot_handle.lock() {
        *h = Some(Arc::clone(&slot));
    }
    let feed = SlotFeed::new(feed, Arc::clone(&slot));
    let (ffmpeg, ffprobe) = (
        a.ffmpeg.clone().ok_or("--ffmpeg is required")?,
        a.ffprobe.clone().ok_or("--ffprobe is required")?,
    );
    let cfg = SyntheticConfig {
        ffmpeg: ffmpeg.clone(),
        out_dir: out.clone(),
        session: "monitor-sim".into(),
        width: W as usize,
        height: H as usize,
        fps: Fps::new(a.fps, 1).map_err(|e| e.to_string())?,
        total_frames: a.seconds * u64::from(a.fps),
        video_kbps: 4000,
        encoder: VideoEncoderKind::OpenH264,
        audio_tracks: 0,
        sample_rate: 48_000,
        paced: true,
        queue_capacity: 8,
        skip_frames: vec![],
        outage: None,
        lost_grace_ms: GRACE_MS,
        crash_after_frames: None,
        helper_dies_after_frames: None,
        encoder_stall_ms: 0,
        encoder_ready_ms: 0,
        audio_write_limit_bytes: None,
        hold_writer_until_source_done: false,
        audio_drift_correction: true,
        audio_placement_smoothing: true,
    };
    let r = run_live(&cfg, Box::new(feed));
    if let Ok(mut h) = slot_handle.lock() {
        *h = None; // the feed (and its handle to the slot) is gone: no cycle keeps anything alive
    }
    let dropped = DROPPED.load(Ordering::SeqCst);
    let r = match r {
        Ok(r) => r,
        Err(e) => {
            let ok = a.scenario == "init-error" && dropped == 1;
            return Ok((
                ok,
                format!(
                    "\"error\":{},\"feeds_dropped\":{dropped}",
                    json_str(&e.to_string())
                ),
            ));
        }
    };
    if a.scenario == "init-error" {
        // the engine reports a source that could not start as a fault of the recording (nothing recorded); the feed was released
        let ok = r.fault.is_some() && !r.complete() && r.frames_written == 0 && dropped == 1;
        return Ok((
            ok,
            format!(
                "\"error\":null,\"fault\":{},\"frames_written\":{},\"feeds_dropped\":{dropped}",
                json_str(r.fault.as_deref().unwrap_or("")),
                r.frames_written
            ),
        ));
    }
    let rejected_returns = slot
        .lock()
        .map(|s| s.counters().rejected_returns)
        .map_err(|_| "slot")?;
    let file = out.join("seg-000000.mp4");
    let facts =
        recording_core::verify::video_facts(&ffmpeg, &ffprobe, &file).map_err(|e| e.to_string())?;
    let indices: Vec<u32> = facts.indices.iter().flatten().copied().collect();
    let unreadable = facts.indices.iter().filter(|i| i.is_none()).count();
    let other_frames = indices.iter().filter(|&&i| i >= OTHER_BASE).count();
    let monotonic = indices.windows(2).all(|w| w[0] <= w[1]);
    let max_index = indices
        .iter()
        .copied()
        .filter(|&i| i < OTHER_BASE)
        .max()
        .unwrap_or(0);
    let s = &r.source_stats;
    let ok = match a.scenario.as_str() {
        "record" => {
            r.complete()
                && r.stop_reason == Some(StopReason::UserRequest)
                && other_frames == 0
                && unreadable == 0
                && monotonic
                && s.losses == 0
        }
        "loss-same" => {
            r.complete()
                && s.losses == 1
                && s.resumes == 1
                && s.rejected_rebinds == 0
                && other_frames == 0
                && unreadable == 0
                && monotonic
                && max_index > LOSE_AT
        }
        "loss-other" => {
            r.finalized
                && r.stop_reason == Some(StopReason::SourceGone)
                && s.resumes == 0
                && s.rejected_rebinds >= 1
                && rejected_returns >= 1
                && other_frames == 0
                && unreadable == 0
                && max_index < LOSE_AT
        }
        _ => false,
    } && dropped == 1
        && facts.width == W as usize
        && facts.height == H as usize;
    Ok((
        ok,
        format!(
            "\"identical_names\":{names_equal},\"finalized\":{},\"complete\":{},\"stop_reason\":{},\"frames_written\":{},\"decoded\":{},\"unreadable\":{unreadable},\"other_frames\":{other_frames},\"monotonic\":{monotonic},\"max_index\":{max_index},\"losses\":{},\"resumes\":{},\"rejected_rebinds\":{},\"slot_rejected_returns\":{},\"feeds_dropped\":{dropped},\"w\":{},\"h\":{},\"mutate\":{}",
            r.finalized,
            r.complete(),
            json_str(&format!("{:?}", r.stop_reason)),
            r.frames_written,
            facts.indices.len(),
            s.losses,
            s.resumes,
            s.rejected_rebinds,
            rejected_returns,
            facts.width,
            facts.height,
            a.mutate
        ),
    ))
}

fn main() -> ExitCode {
    let v: Vec<String> = std::env::args().skip(1).collect();
    let Some(scenario) = arg_value(&v, "--scenario") else {
        eprintln!("--scenario is required");
        return ExitCode::from(2);
    };
    let num = |k: &str, d: u64| arg_value(&v, k).and_then(|x| x.parse().ok()).unwrap_or(d);
    let a = Args {
        scenario: scenario.clone(),
        ffmpeg: arg_value(&v, "--ffmpeg").map(PathBuf::from),
        ffprobe: arg_value(&v, "--ffprobe").map(PathBuf::from),
        out: arg_value(&v, "--out").map(PathBuf::from),
        seconds: num("--seconds", 4).clamp(1, 60),
        fps: u32::try_from(num("--fps", 30).clamp(1, 60)).unwrap_or(30),
        mutate: arg_value(&v, "--mutate").as_deref() == Some("accept-other"),
    };
    match run(&a) {
        Ok((ok, fields)) => {
            println!(
                "{{\"tool\":\"mf-monitor-sim\",\"category\":\"3-engine-synthetic\",\"scenario\":{},{fields},\"ok\":{ok}}}",
                json_str(&scenario)
            );
            ExitCode::from(u8::from(!ok))
        }
        Err(e) => {
            println!(
                "{{\"tool\":\"mf-monitor-sim\",\"scenario\":{},\"error\":{},\"ok\":false}}",
                json_str(&scenario),
                json_str(&e)
            );
            ExitCode::from(1)
        }
    }
}
