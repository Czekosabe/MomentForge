//! Control layer of the playback PoC (safe): video decode thread, presenter, audio tracks + mixer. EXPERIMENTAL.
//!
//! * Everything is bounded: frame channel 3, audio ring 1 s per track, the window statistics are capped.
//! * SEEK is cancel-based: a seek bumps a generation counter; the decode thread abandons a stale seek/advance and frames of an older generation
//!   are dropped (counted), never queued behind the new request.
//! * The master clock is the system clock (there is no audio device in the PoC; the mixer output is silent).

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError, sync_channel,
};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use capture_poc::stream_stats::Hist;
use player::seek::{SeekMode, SeekReport, SeekSelector, Step};

use crate::clock::{Clock, HNS_PER_S};
use crate::media::{AudioSource, FrameSource, Gpu, HwEvidence, VFrame, VideoSource};
use crate::mixer::{BLOCK_FRAMES, CH, RATE, Ring, TrackCtl, goertzel_amplitude, mix_block};
use crate::sink::{IdReader, Presenter};

/// Shared clock.
pub type SharedClock = Arc<Mutex<Clock>>;

/// Longest wait for the video decode thread in `VideoPlayer::close`.
pub const CLOSE_LIMIT: Duration = Duration::from_secs(3);

/// Video decode threads that did not finish within `CLOSE_LIMIT` and were detached.
pub static DETACHED_VIDEO_THREADS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Creates a paused clock at `media`.
#[must_use]
pub fn new_clock(media: i64) -> SharedClock {
    Arc::new(Mutex::new(Clock::new(media, Instant::now())))
}

/// Control block shared with a decode thread.
#[derive(Debug, Default)]
pub struct Ctl {
    generation: AtomicU64,
    target: AtomicI64,
    /// `SeekMode` as 0 = fast, 1 = exact at-or-after, 2 = exact in-effect.
    mode: AtomicU8,
    /// When the newest seek was requested (for the elapsed time of its report).
    requested_at: Mutex<Option<Instant>>,
    /// Report of the newest seek (`None` until its first frame, or its end, has been delivered).
    report: Mutex<Option<SeekReport>>,
    stop: AtomicBool,
    /// The caller PROVED that every key frame of the stream is a clean start (no leading pictures, i.e. a closed GOP in effect; Task 020, L-142): the
    /// exact-seek preroll is then not needed. Unknown (the default) keeps the preroll, which PLY-03R showed to be needed for open-GOP streams.
    closed_gop: AtomicBool,
    /// Task 022 (L-150): how exact seeks are served for a gradual-refresh stream (`edit_core::gop::ExactSeekClass`): 0 = the usual positioning, 1 = only by
    /// sequential decoding from the first IDR, within [`SEQUENTIAL_EXACT_MAX_HNS`], 2 = refused (no IDR anchor).
    exact_restrict: AtomicU8,
    /// Exact seeks that had to step back because the backend landed after the target.
    pub seek_retries: AtomicU64,
    /// Seeks abandoned by the decode thread because a newer request arrived.
    pub seeks_cancelled: AtomicU64,
    /// Audio only: per track the last generation whose seek the audio thread has fully applied (queue emptied, source repositioned). The mixer waits
    /// for all of them before it reads again, otherwise samples of the OLD position are mixed at the NEW one (found by G09R, Task 008).
    acks: Vec<AtomicU64>,
}

impl Ctl {
    fn with_tracks(n: usize) -> Self {
        Self {
            acks: (0..n).map(|_| AtomicU64::new(0)).collect(),
            ..Self::default()
        }
    }

    /// True when every audio thread has applied generation `g`.
    fn all_acked(&self, g: u64) -> bool {
        self.acks.iter().all(|a| a.load(Ordering::SeqCst) >= g)
    }

    fn request(&self, target: i64, mode: SeekMode) {
        if let Ok(mut r) = self.report.lock() {
            *r = None;
        }
        if let Ok(mut t) = self.requested_at.lock() {
            *t = Some(Instant::now());
        }
        self.target.store(target, Ordering::SeqCst);
        self.mode.store(mode_code(mode), Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn publish(&self, make: impl FnOnce(f64) -> SeekReport) {
        let elapsed = self
            .requested_at
            .lock()
            .ok()
            .and_then(|t| t.map(|i| i.elapsed().as_secs_f64() * 1e3))
            .unwrap_or(0.0);
        if let Ok(mut r) = self.report.lock() {
            *r = Some(make(elapsed));
        }
    }
}

/// Default step back of every exact seek before the first positioning (ms). Measured, not derived (Task 012, PLY-03R): without it, an exact seek that
/// follows a fast seek in an OPEN-GOP stream delivered the right PTS with a damaged picture in about 1 % of the seeks (2 of 258, deterministic
/// positions); with 2.5 s of preroll the same 1824 seeks over 7 files had no mismatch, at a cost of roughly +110..150 ms per exact seek. It is a
/// mitigation tuned on synthetic material, not a guarantee for every stream.
pub const EXACT_PREROLL_MS: i64 = 2500;

/// Preroll in 100 ns; `MF_SEEK_PREROLL_MS` overrides it (experiments and the PLY-03R comparison only).
fn exact_preroll_hns() -> i64 {
    std::env::var("MF_SEEK_PREROLL_MS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(EXACT_PREROLL_MS)
        .clamp(0, 60_000)
        * 10_000
}

/// Task 022 (L-150): the farthest target (100 ns) an exact seek of a gradual-refresh stream may have; the decoder runs from the first IDR to the target, so
/// the cost is bounded by this distance (30 s of media). Farther targets are refused with an explicit outcome, never served with a wrong picture.
pub const SEQUENTIAL_EXACT_MAX_HNS: i64 = 30 * HNS_PER_S;

/// Most step-backs of one exact seek (each doubles the distance, so the whole clip is covered long before this).
const MAX_SEEK_RETRIES: u32 = 12;

fn mode_code(m: SeekMode) -> u8 {
    match m {
        SeekMode::Fast => 0,
        SeekMode::ExactAtOrAfter => 1,
        SeekMode::ExactInEffect => 2,
    }
}

fn mode_from(c: u8) -> SeekMode {
    match c {
        1 => SeekMode::ExactAtOrAfter,
        2 => SeekMode::ExactInEffect,
        _ => SeekMode::Fast,
    }
}

/// Outcome of handing a message to the presenter channel.
enum Flow {
    Sent,
    Stop,
    NewGeneration,
}

/// Sends one message, waiting while the (bounded) channel is full; gives up when the player stops or a newer seek arrives.
fn send_msg(tx: &SyncSender<Msg>, ctl: &Ctl, my_gen: u64, mut msg: Msg) -> Flow {
    loop {
        match tx.try_send(msg) {
            Ok(()) => return Flow::Sent,
            Err(TrySendError::Full(m)) => {
                msg = m;
                if ctl.stop.load(Ordering::SeqCst) {
                    return Flow::Stop;
                }
                if ctl.generation.load(Ordering::SeqCst) != my_gen {
                    return Flow::NewGeneration;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(TrySendError::Disconnected(_)) => return Flow::Stop,
        }
    }
}

enum Msg {
    Frame(Box<VFrame>),
    Eos(u64),
    Error(String),
}

type Counters = Arc<Mutex<(u64, u64)>>;

fn video_thread(
    mut src: Box<dyn FrameSource>,
    ctl: Arc<Ctl>,
    tx: SyncSender<Msg>,
    counters: Counters,
) {
    let _live = crate::live::Guard::new(&crate::live::THREADS);
    // Seek logic is the pure `SeekSelector` (crates/player): it sees only presentation timestamps (no nominal frame rate is consulted, so VFR and
    // irregular spacing are handled) and keeps at most ONE held frame here.
    let mut my_gen = ctl.generation.load(Ordering::SeqCst);
    let mut ended = false;
    let mut sel: Option<(SeekSelector, Option<VFrame>)> = None;
    // Exact seeks must see a frame at or before the target (or the true start of the stream): some demuxers land AFTER the requested time (e.g. on the
    // next key frame when the stream has a start offset), which would silently skip frames that exist. `back` is the current step back (100 ns);
    // `check_first` tells that the next frame is the first one after a (re)positioning.
    let preroll = exact_preroll_hns();
    // `MF_SEEK_PREROLL_MS` set = an experiment: the value is used as it is, whatever the caller proved about the stream
    let preroll_forced = std::env::var_os("MF_SEEK_PREROLL_MS").is_some();
    let (mut seek_target, mut seek_mode_now, mut back, mut check_first, mut retries) =
        (0i64, SeekMode::Fast, 0i64, false, 0u32);
    'outer: loop {
        if ctl.stop.load(Ordering::SeqCst) {
            break;
        }
        let g = ctl.generation.load(Ordering::SeqCst);
        if g != my_gen {
            my_gen = g;
            ended = false;
            let target = ctl.target.load(Ordering::SeqCst);
            let mode = mode_from(ctl.mode.load(Ordering::SeqCst));
            seek_target = target;
            seek_mode_now = mode;
            let restrict = if mode.is_exact() && !preroll_forced {
                ctl.exact_restrict.load(Ordering::SeqCst)
            } else {
                0
            };
            if restrict == 2 || (restrict == 1 && target > SEQUENTIAL_EXACT_MAX_HNS) {
                // gradual refresh, no bounded correct way: refuse (no frame), say so in the report
                ctl.publish(|ms| SeekReport {
                    target,
                    mode,
                    frame_pts: None,
                    outcome: player::seek::SeekOutcome::ExactUnavailable,
                    frames_skipped: 0,
                    elapsed_ms: ms,
                });
                sel = None;
                let _ = tx.send(Msg::Eos(my_gen));
                ended = true;
                continue 'outer;
            }
            back = if restrict == 1 {
                target // decode sequentially from the IDR at the start of the stream
            } else if !mode.is_exact() || (ctl.closed_gop.load(Ordering::SeqCst) && !preroll_forced)
            {
                0
            } else {
                preroll
            };
            retries = 0;
            let point = (target - back).max(0);
            check_first = mode.is_exact() && point > 0 && restrict != 1;
            if let Err(e) = src.seek(point) {
                let _ = tx.send(Msg::Error(e));
                break;
            }
            sel = Some((SeekSelector::new(mode, target), None));
        }
        if ended {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        loop {
            if ctl.stop.load(Ordering::SeqCst) {
                break 'outer;
            }
            if ctl.generation.load(Ordering::SeqCst) != my_gen {
                if sel.is_some() {
                    ctl.seeks_cancelled.fetch_add(1, Ordering::SeqCst);
                }
                continue 'outer;
            }
            match src.read_next() {
                Ok(Some(f)) => {
                    if let Ok(mut c) = counters.lock() {
                        *c = src.counters();
                    }
                    if check_first {
                        check_first = false;
                        if seek_mode_now.is_exact()
                            && f.ts > seek_target + player::seek::EXACT_TOLERANCE_HNS
                            && retries < MAX_SEEK_RETRIES
                        {
                            // landed after the target: step back and look again (the frame is dropped; nothing is held)
                            retries += 1;
                            back = (back * 2).max(HNS_PER_S / 2);
                            let point = (seek_target - back).max(0);
                            check_first = point > 0;
                            if let Some((_, held)) = sel.as_mut() {
                                *held = None;
                            }
                            if let Err(e) = src.seek(point) {
                                let _ = tx.send(Msg::Error(e));
                                break 'outer;
                            }
                            ctl.seek_retries.fetch_add(1, Ordering::SeqCst);
                            continue;
                        }
                    }
                    let mut out: Vec<VFrame> = Vec::with_capacity(2);
                    if let Some((s, held)) = sel.as_mut() {
                        match s.push(f.ts) {
                            Step::Drop => continue,
                            Step::Hold => {
                                *held = Some(f);
                                continue;
                            }
                            Step::Emit => {
                                ctl.publish(|ms| s.report(Some(f.ts), false, ms));
                                out.push(f);
                            }
                            Step::EmitHeldThenThis => {
                                if let Some(h) = held.take() {
                                    ctl.publish(|ms| s.report(Some(h.ts), false, ms));
                                    out.push(h);
                                }
                                out.push(f);
                            }
                        }
                        sel = None;
                    } else {
                        out.push(f);
                    }
                    for mut fr in out {
                        fr.generation = my_gen;
                        match send_msg(&tx, &ctl, my_gen, Msg::Frame(Box::new(fr))) {
                            Flow::Sent => {}
                            Flow::Stop => break 'outer,
                            Flow::NewGeneration => continue 'outer,
                        }
                    }
                    break;
                }
                Ok(None) => {
                    if let Some((mut s, held)) = sel.take() {
                        match (s.end_of_stream(), held) {
                            (Some(pts), Some(h)) => {
                                ctl.publish(|ms| s.report(Some(pts), true, ms));
                                let mut h = h;
                                h.generation = my_gen;
                                match send_msg(&tx, &ctl, my_gen, Msg::Frame(Box::new(h))) {
                                    Flow::Sent => {}
                                    Flow::Stop => break 'outer,
                                    Flow::NewGeneration => continue 'outer,
                                }
                            }
                            _ => ctl.publish(|ms| s.report(None, true, ms)),
                        }
                    }
                    let _ = tx.send(Msg::Eos(my_gen));
                    ended = true;
                    continue 'outer;
                }
                Err(e) => {
                    let _ = tx.send(Msg::Error(e));
                    break 'outer;
                }
            }
        }
    }
}

/// What happened to one message at the presenter.
#[derive(Debug, Clone, Copy)]
pub enum Event {
    /// Converted on the GPU; `lateness_ms` = presentation minus due time (paced mode), `id` = frame number from the strip (test mode).
    Presented {
        /// Media time of the frame.
        ts: i64,
        /// Lateness (ms), 0 when not paced.
        lateness_ms: f64,
        /// Frame number from the strip.
        id: Option<u32>,
    },
    /// More than one frame period late: not presented.
    DroppedLate,
    /// Decoded in system memory (software path): not presentable by the GPU presenter, counted.
    SystemMemory,
    /// Frame of an older generation (after a newer seek).
    Stale,
    /// End of stream of the current generation.
    EndOfStream,
    /// Nothing arrived within the timeout.
    Idle,
}

/// Counters of the video side.
#[derive(Debug)]
pub struct VideoStats {
    /// Presented frames.
    pub presented: u64,
    /// Late frames not presented.
    pub dropped_late: u64,
    /// Stale frames dropped.
    pub stale: u64,
    /// System-memory frames.
    pub system_memory: u64,
    /// Lateness of presented frames (ms; paced mode).
    pub lateness_ms: Hist,
    /// GPU submit time of the conversion per frame (ms).
    pub present_ms: Hist,
    /// Interval between presentations (ms; paced mode).
    pub interval_ms: Hist,
}

/// Video side: decode thread + presenter.
#[derive(Debug)]
pub struct VideoPlayer {
    ctl: Arc<Ctl>,
    rx: Receiver<Msg>,
    thread: Option<JoinHandle<()>>,
    presenter: Option<Presenter>,
    ids: Option<IdReader>,
    gpu: Gpu,
    /// Shared clock.
    pub clock: SharedClock,
    cur_gen: u64,
    /// The next frame of the current generation is the answer to a seek: it is shown even when the clock has moved past it while it was being
    /// decoded (found in Task 012: an exact seek during playback took ~400 ms and its frame was dropped as late, so the picture jumped ahead of the target).
    first_after_seek: bool,
    last_present: Option<Instant>,
    /// Frame period (100 ns).
    pub period: i64,
    /// Statistics.
    pub stats: VideoStats,
    /// Time to open (ms).
    pub open_ms: f64,
    /// Codec text.
    pub codec: String,
    /// Frame size.
    pub size: (u32, u32),
    /// Decoder evidence captured at open.
    pub evidence: HwEvidence,
    counters: Counters,
}

impl VideoPlayer {
    /// Opens `path`; `gpu` is used by the decoder (when `use_gpu_decode`) and by the presenter.
    pub fn open(
        path: &str,
        gpu: &Gpu,
        use_gpu_decode: bool,
        read_ids: bool,
        clock: SharedClock,
    ) -> Result<Self, String> {
        Self::open_scaled(path, gpu, use_gpu_decode, read_ids, clock, None, false)
    }

    /// Like `open`; with `out` the presenter scales the frame to that size on the GPU and, with `rgba`, produces R8G8B8A8 (window path, P01-H).
    pub fn open_scaled(
        path: &str,
        gpu: &Gpu,
        use_gpu_decode: bool,
        read_ids: bool,
        clock: SharedClock,
        out: Option<(u32, u32)>,
        rgba: bool,
    ) -> Result<Self, String> {
        let t0 = Instant::now();
        let src = VideoSource::open(path, if use_gpu_decode { Some(gpu) } else { None })?;
        let (size, fps, codec, evidence) =
            (src.size, src.fps, src.codec.clone(), src.evidence.clone());
        Self::open_source(
            Box::new(src),
            size,
            fps,
            codec,
            evidence,
            gpu,
            read_ids,
            clock,
            out,
            rgba,
            t0,
        )
    }

    /// Starts the player on any frame source (Media Foundation or an alternative backend): presenter, decode thread and control block are the
    /// same for every backend, so seek semantics, stale-frame rejection and bounded queues do not depend on the decoder.
    #[allow(clippy::too_many_arguments)]
    pub fn open_source(
        src: Box<dyn FrameSource>,
        size: (u32, u32),
        fps: (u32, u32),
        codec: String,
        evidence: HwEvidence,
        gpu: &Gpu,
        read_ids: bool,
        clock: SharedClock,
        out: Option<(u32, u32)>,
        rgba: bool,
        t0: Instant,
    ) -> Result<Self, String> {
        let fps = if fps.0 == 0 { (60, 1) } else { fps };
        let presenter = Presenter::new_scaled(gpu, size, fps, out.unwrap_or(size), rgba)?;
        let ids = if read_ids {
            Some(IdReader::new(gpu)?)
        } else {
            None
        };
        let ctl = Arc::new(Ctl::default());
        let (tx, rx) = sync_channel::<Msg>(3);
        let counters: Counters = Arc::new(Mutex::new((0, 0)));
        let (c2, k2) = (Arc::clone(&ctl), Arc::clone(&counters));
        let thread = std::thread::Builder::new()
            .name("mf-video-decode".into())
            .spawn(move || video_thread(src, c2, tx, k2))
            .map_err(|e| format!("thread: {e}"))?;
        Ok(Self {
            ctl,
            rx,
            thread: Some(thread),
            presenter: Some(presenter),
            ids,
            gpu: gpu.clone(),
            clock,
            cur_gen: 0,
            first_after_seek: false,
            last_present: None,
            period: HNS_PER_S * i64::from(fps.1) / i64::from(fps.0),
            stats: VideoStats {
                presented: 0,
                dropped_late: 0,
                stale: 0,
                system_memory: 0,
                lateness_ms: Hist::millis(),
                present_ms: Hist::millis(),
                interval_ms: Hist::millis(),
            },
            open_ms: t0.elapsed().as_secs_f64() * 1e3,
            codec,
            size,
            evidence,
            counters,
        })
    }

    /// (GPU frames, system-memory frames) delivered by the decoder so far.
    #[must_use]
    pub fn decoder_frames(&self) -> (u64, u64) {
        self.counters.lock().map_or((0, 0), |g| *g)
    }

    /// Requests a seek. `accurate = false` is [`SeekMode::Fast`] (nearest random-access point at or before `t`); `true` is
    /// [`SeekMode::ExactAtOrAfter`] (first frame with PTS not earlier than `t`). A newer request cancels an older one that has not finished.
    pub fn seek(&mut self, t: i64, accurate: bool) {
        self.seek_mode(
            t,
            if accurate {
                SeekMode::ExactAtOrAfter
            } else {
                SeekMode::Fast
            },
        );
    }

    /// Declares that EVERY key frame of the stream was proven to be a clean start (no leading pictures; closed GOP in effect). Exact seeks then skip
    /// the preroll step back (Task 020, L-142). Never call it on a guess: PLY-03R showed damaged pictures on open-GOP streams without the preroll.
    pub fn set_closed_gop(&self, closed: bool) {
        self.ctl.closed_gop.store(closed, Ordering::SeqCst);
    }

    /// Task 022 (L-150): applies the exact-seek class of the stream (see `edit_core::gop::ExactSeekClass`). `Standard` keeps the usual positioning.
    pub fn set_exact_class(&self, class: edit_core::gop::ExactSeekClass) {
        use edit_core::gop::ExactSeekClass as C;
        let code = match class {
            C::Standard => 0,
            C::SequentialFromStart => 1,
            C::Unavailable => 2,
        };
        self.ctl.exact_restrict.store(code, Ordering::SeqCst);
    }

    /// Requests a seek with explicit semantics (see `player::seek`).
    pub fn seek_mode(&mut self, t: i64, mode: SeekMode) {
        if let Ok(mut c) = self.clock.lock() {
            c.seek(t, Instant::now());
        }
        self.ctl.request(t, mode);
        self.cur_gen = self.ctl.generation.load(Ordering::SeqCst);
        self.first_after_seek = true;
        self.last_present = None;
    }

    /// Report of the newest seek once the decode thread has delivered its first frame (or found that none exists); `None` before that.
    #[must_use]
    pub fn seek_report(&self) -> Option<SeekReport> {
        self.ctl.report.lock().ok().and_then(|r| *r)
    }

    /// Seeks abandoned inside the decode thread.
    #[must_use]
    pub fn seeks_cancelled(&self) -> u64 {
        self.ctl.seeks_cancelled.load(Ordering::SeqCst)
    }

    /// Exact seeks that stepped back because the backend landed after the target.
    #[must_use]
    pub fn seek_retries(&self) -> u64 {
        self.ctl.seek_retries.load(Ordering::SeqCst)
    }

    /// Handles one message. With `paced` the frame waits for its due time (frames more than one period late are dropped).
    pub fn step(&mut self, timeout: Duration, paced: bool) -> Result<Event, String> {
        let msg = match self.rx.recv_timeout(timeout) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => return Ok(Event::Idle),
            Err(RecvTimeoutError::Disconnected) => return Err("video thread ended".into()),
        };
        match msg {
            Msg::Error(e) => Err(e),
            Msg::Eos(g) => Ok(if g == self.cur_gen {
                Event::EndOfStream
            } else {
                Event::Stale
            }),
            Msg::Frame(f) => {
                if f.generation != self.cur_gen {
                    self.stats.stale += 1;
                    return Ok(Event::Stale);
                }
                let Some((tex, sub)) = f.tex.as_ref() else {
                    self.stats.system_memory += 1;
                    return Ok(Event::SystemMemory);
                };
                let mut lateness = 0.0;
                if paced {
                    let due = self.clock.lock().ok().and_then(|c| c.wall_for(f.ts));
                    if let Some(due) = due {
                        loop {
                            let now = Instant::now();
                            if now >= due {
                                break;
                            }
                            let left = due - now;
                            if left > Duration::from_millis(2) {
                                std::thread::sleep(left - Duration::from_millis(1));
                            } else {
                                std::thread::yield_now();
                            }
                        }
                        lateness =
                            Instant::now().saturating_duration_since(due).as_secs_f64() * 1e3;
                        if lateness > self.period as f64 / 1e4 && !self.first_after_seek {
                            self.stats.dropped_late += 1;
                            return Ok(Event::DroppedLate);
                        }
                    }
                }
                let p0 = Instant::now();
                self.presenter
                    .as_mut()
                    .ok_or("player is closed")?
                    .present(tex, *sub)?;
                self.stats.present_ms.add(p0.elapsed().as_secs_f64() * 1e3);
                let id = self.ids.as_ref().and_then(|r| r.read(tex, *sub));
                self.stats.presented += 1;
                self.first_after_seek = false;
                if paced {
                    self.stats.lateness_ms.add(lateness);
                    let now = Instant::now();
                    if let Some(l) = self.last_present {
                        self.stats
                            .interval_ms
                            .add(now.duration_since(l).as_secs_f64() * 1e3);
                    }
                    self.last_present = Some(now);
                }
                Ok(Event::Presented {
                    ts: f.ts,
                    lateness_ms: lateness,
                    id,
                })
            }
        }
    }

    /// Reads the last converted frame back to the CPU (see `Presenter::read_back`); `Err` when the player is closed.
    pub fn read_back(&mut self, buf: &mut Vec<u8>) -> Result<(u32, u32), String> {
        self.presenter
            .as_mut()
            .ok_or("player is closed")?
            .read_back(buf)
    }

    /// Stops the decode thread and releases everything (idempotent).
    pub fn close(&mut self) {
        self.ctl.stop.store(true, Ordering::SeqCst);
        while !matches!(
            self.rx.try_recv(),
            Err(TryRecvError::Disconnected | TryRecvError::Empty)
        ) {}
        // Phase 03-A (decode isolation, minimal): the wait is BOUNDED. A decode thread blocked inside a native read cannot be cancelled from here;
        // after the limit it is detached and counted (`DETACHED_VIDEO_THREADS`) instead of freezing the caller forever. A timeout is not proof that
        // the native call stopped.
        if let Some(t) = self.thread.take() {
            let t0 = Instant::now();
            while !t.is_finished() && t0.elapsed() < CLOSE_LIMIT {
                std::thread::sleep(Duration::from_millis(2));
            }
            if t.is_finished() {
                let _ = t.join();
            } else {
                DETACHED_VIDEO_THREADS.fetch_add(1, Ordering::SeqCst);
            }
        }
        // MEASURED (Task 007, leak probe): Direct3D 11 releases the memory of a destroyed resource only when the immediate context is flushed
        // (a 1080p BGRA target stayed allocated, 8.5 MiB per instance, until a Flush). Release the presenter and the strip reader FIRST, then flush.
        if self.presenter.take().is_some() || self.ids.take().is_some() {
            self.gpu.flush();
        }
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.close();
    }
}

/// Scripted mixer event, applied exactly at a block boundary (deterministic).
#[derive(Debug, Clone, Copy)]
pub enum MixEvent {
    /// Mute / unmute a track.
    Mute(usize, bool),
    /// Set the gain of a track.
    Gain(usize, f32),
}

/// Mixer configuration.
#[derive(Debug, Clone, Default)]
pub struct MixerCfg {
    /// Pace the mixer on the clock (real time) instead of running as fast as the decoders deliver.
    pub realtime: bool,
    /// Events `(frame position, event)`, sorted by position.
    pub events: Vec<(u64, MixEvent)>,
    /// Stop after this many mixed frames (0 = until all tracks end).
    pub max_frames: u64,
    /// Record, per 100 ms window and track, the amplitude at the 8 position-coded candidate frequencies `300 + 200 k + 25 s` Hz (Task 008, G09R).
    pub position_probe: bool,
}

/// Statistics of the audio side.
#[derive(Debug)]
pub struct AudioStats {
    /// Frames mixed.
    pub mixed_frames: u64,
    /// Under-runs per track (a block was due but the ring had too little data; realtime only).
    pub underruns: Vec<u64>,
    /// The same, counted only after the first second of mixing (start-up excluded).
    pub underruns_after_1s: Vec<u64>,
    /// First 16 under-run events: (track, mixer position in ms).
    pub underrun_events: Vec<(usize, u64)>,
    /// Clipped output samples.
    pub clipped: u64,
    /// Goertzel amplitude of the track tones per 100 ms window (tone i = 300 + 200 i Hz); capped at 36 000 windows.
    pub windows: Vec<[f32; 8]>,
    /// Position-coded probe (`MixerCfg::position_probe`): (media position of the window start in frames, per track the 8 amplitudes); capped.
    pub pos_windows: Vec<(u64, Vec<[f32; 8]>)>,
    /// Queue depth of track 0 at every block (ms).
    pub ring_ms: Hist,
    /// First timestamp delivered by each track after the last seek (100 ns).
    pub first_ts: Vec<Option<i64>>,
    /// Mixing time per block (ms).
    pub block_ms: Hist,
    /// Mixer lateness against the clock (ms; realtime only).
    pub late_ms: Hist,
}

/// Pushes `data` into the bounded ring (waiting for space); `false` when stopped or when a newer seek generation superseded this data.
fn push_all(ring: &Ring, ctl: &Ctl, my_gen: u64, mut data: &[f32]) -> bool {
    while !data.is_empty() {
        if ctl.stop.load(Ordering::SeqCst) || ctl.generation.load(Ordering::SeqCst) != my_gen {
            return false;
        }
        let n = ring.push(data);
        data = &data[n..];
        if n == 0 {
            ring.wait_space(Duration::from_millis(5));
        }
    }
    true
}

/// Pushes `frames` frames of silence (bounded by the ring, like any other data); same return value as `push_all`.
fn push_silence(ring: &Ring, ctl: &Ctl, my_gen: u64, mut frames: u64) -> bool {
    let zeros = vec![0f32; 4800 * CH];
    while frames > 0 {
        let n = frames.min(4800) as usize;
        if !push_all(ring, ctl, my_gen, &zeros[..n * CH]) {
            return false;
        }
        frames -= n as u64;
    }
    true
}

/// Largest difference between the time stamp of a block and the continuation of the previous one that is NOT treated as a gap or an overlap (10 ms).
const PLACEMENT_TOLERANCE_FRAMES: u64 = 480;

/// Frame index of a time stamp on the common time axis (100 ns -> frames at the mixer rate).
fn frame_of(ts: i64) -> u64 {
    (ts.max(0) as u128 * u128::from(RATE) / HNS_PER_S as u128) as u64
}

fn audio_thread(
    i: usize,
    mut src: AudioSource,
    ctl: Arc<Ctl>,
    ring: Arc<Ring>,
    stats: Arc<Mutex<AudioStats>>,
    eof: Arc<Vec<AtomicBool>>,
    start: i64,
) {
    let _live = crate::live::Guard::new(&crate::live::THREADS);
    let mut my_gen = ctl.generation.load(Ordering::SeqCst);
    // Every block is placed at ITS OWN time stamp on the common time axis: `next_frame` is the position the next ring frame belongs to. A block that
    // starts later than that (a track whose audio starts late, a gap) is preceded by silence; a block that starts earlier (overlap, the part before a
    // seek target) is trimmed. Time stamps of a track are never zeroed, so real A/V offsets between tracks and the picture are preserved.
    let mut next_frame = frame_of(start);
    let mut first = true;
    if start > 0 && src.seek(start).is_err() {
        eof[i].store(true, Ordering::SeqCst);
    }
    loop {
        if ctl.stop.load(Ordering::SeqCst) {
            break;
        }
        let g = ctl.generation.load(Ordering::SeqCst);
        if g != my_gen {
            my_gen = g;
            ring.clear();
            eof[i].store(false, Ordering::SeqCst);
            let target = ctl.target.load(Ordering::SeqCst);
            next_frame = frame_of(target);
            first = true;
            if src.seek(target).is_err() {
                eof[i].store(true, Ordering::SeqCst);
            }
            // only now (queue emptied, source repositioned) may the mixer read this track again
            ctl.acks[i].store(g, Ordering::SeqCst);
        }
        if eof[i].load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        match src.read_next() {
            Ok(Some(b)) => {
                if first {
                    if let Ok(mut s) = stats.lock() {
                        s.first_ts[i] = Some(b.ts);
                    }
                    first = false;
                }
                let block_frame = frame_of(b.ts);
                let mut data: &[f32] = &b.data;
                // Container time stamps are only so precise (MKV: 1 ms, i.e. up to +-0.5 ms against the exact AAC frame grid): a difference within
                // `PLACEMENT_TOLERANCE_FRAMES` is treated as continuity (no insertion, no trimming), otherwise every block would be distorted.
                if block_frame > next_frame + PLACEMENT_TOLERANCE_FRAMES {
                    if !push_silence(&ring, &ctl, my_gen, block_frame - next_frame) {
                        continue;
                    }
                    next_frame = block_frame;
                } else if block_frame + PLACEMENT_TOLERANCE_FRAMES < next_frame {
                    let trim = ((next_frame - block_frame) as usize * CH).min(data.len());
                    data = &data[trim..];
                }
                if push_all(&ring, &ctl, my_gen, data) {
                    next_frame += (data.len() / CH) as u64;
                }
            }
            Ok(None) | Err(_) => eof[i].store(true, Ordering::SeqCst),
        }
    }
}

/// All audio tracks of one file with their mixer.
#[derive(Debug)]
pub struct AudioSet {
    ctl: Arc<Ctl>,
    /// Independent per-track controls.
    pub tracks: Vec<Arc<TrackCtl>>,
    rings: Vec<Arc<Ring>>,
    eof: Arc<Vec<AtomicBool>>,
    threads: Vec<JoinHandle<()>>,
    mixer: Option<JoinHandle<()>>,
    /// Statistics.
    pub stats: Arc<Mutex<AudioStats>>,
    clock: SharedClock,
    start: i64,
    /// Time to open all tracks (ms).
    pub open_ms: f64,
}

impl AudioSet {
    /// Opens `n` audio tracks of `path` and starts the decode threads (they fill the bounded rings).
    pub fn open(
        path: &str,
        n: usize,
        start: i64,
        clock: SharedClock,
        reverse: bool,
    ) -> Result<Self, String> {
        let t0 = Instant::now();
        let ctl = Arc::new(Ctl::with_tracks(n));
        ctl.target.store(start, Ordering::SeqCst);
        let stats = Arc::new(Mutex::new(AudioStats {
            mixed_frames: 0,
            underruns: vec![0; n],
            underruns_after_1s: vec![0; n],
            underrun_events: Vec::new(),
            clipped: 0,
            windows: Vec::new(),
            pos_windows: Vec::new(),
            ring_ms: Hist::millis(),
            first_ts: vec![None; n],
            block_ms: Hist::millis(),
            late_ms: Hist::millis(),
        }));
        let eof: Arc<Vec<AtomicBool>> = Arc::new((0..n).map(|_| AtomicBool::new(false)).collect());
        let (mut rings, mut tracks, mut threads) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..n {
            let src = AudioSource::open(path, i, reverse)?;
            let ring = Arc::new(Ring::new(RATE as usize * CH)); // 1 s per track
            let (c2, r2, s2, e2) = (
                Arc::clone(&ctl),
                Arc::clone(&ring),
                Arc::clone(&stats),
                Arc::clone(&eof),
            );
            threads.push(
                std::thread::Builder::new()
                    .name(format!("mf-audio-{i}"))
                    .spawn(move || audio_thread(i, src, c2, r2, s2, e2, start))
                    .map_err(|e| format!("thread: {e}"))?,
            );
            rings.push(ring);
            tracks.push(Arc::new(TrackCtl::default()));
        }
        Ok(Self {
            ctl,
            tracks,
            rings,
            eof,
            threads,
            mixer: None,
            stats,
            clock,
            start,
            open_ms: t0.elapsed().as_secs_f64() * 1e3,
        })
    }

    /// Starts the mixer thread.
    pub fn start_mixer(&mut self, cfg: MixerCfg) -> Result<(), String> {
        let (rings, tracks, ctl, stats, eof, clock, start) = (
            self.rings.clone(),
            self.tracks.clone(),
            Arc::clone(&self.ctl),
            Arc::clone(&self.stats),
            Arc::clone(&self.eof),
            Arc::clone(&self.clock),
            self.start,
        );
        self.mixer = Some(
            std::thread::Builder::new()
                .name("mf-mixer".into())
                .spawn(move || mixer_thread(rings, tracks, ctl, stats, eof, clock, cfg, start))
                .map_err(|e| format!("thread: {e}"))?,
        );
        Ok(())
    }

    /// Seeks all tracks (and the mixer position) to `t`; also moves the shared clock.
    pub fn seek(&self, t: i64) {
        if let Ok(mut c) = self.clock.lock() {
            c.seek(t, Instant::now());
        }
        self.ctl.request(t, SeekMode::ExactAtOrAfter);
    }

    /// Waits for the mixer to finish (all tracks ended or `max_frames` reached).
    pub fn join_mixer(&mut self) {
        if let Some(m) = self.mixer.take() {
            let _ = m.join();
        }
    }

    /// Stops everything.
    pub fn close(&mut self) {
        // stop first and let the mixer finish BEFORE the queues are emptied: clearing them first made the still-running mixer count a bogus
        // under-run at the very end of every run (found in the Task 007 shakedown)
        self.ctl.stop.store(true, Ordering::SeqCst);
        self.join_mixer();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        for r in &self.rings {
            r.clear();
        }
    }
}

impl Drop for AudioSet {
    fn drop(&mut self) {
        self.close();
    }
}

#[allow(clippy::too_many_arguments)]
fn mixer_thread(
    rings: Vec<Arc<Ring>>,
    tracks: Vec<Arc<TrackCtl>>,
    ctl: Arc<Ctl>,
    stats: Arc<Mutex<AudioStats>>,
    eof: Arc<Vec<AtomicBool>>,
    clock: SharedClock,
    cfg: MixerCfg,
    start: i64,
) {
    let _live = crate::live::Guard::new(&crate::live::THREADS);
    let n = rings.len();
    let block = BLOCK_FRAMES * CH;
    let mut pos_frames = (start.max(0) as u128 * u128::from(RATE) / HNS_PER_S as u128) as u64;
    let mut base_pos = pos_frames;
    let mut my_gen = ctl.generation.load(Ordering::SeqCst);
    let mut bufs = vec![vec![0f32; block]; n];
    let mut out = vec![0f32; block];
    let mut win: Vec<f32> = Vec::with_capacity(4800 * CH);
    let mut win_start_pos = pos_frames;
    let mut ev_idx = 0usize;
    loop {
        if ctl.stop.load(Ordering::SeqCst) {
            break;
        }
        let g = ctl.generation.load(Ordering::SeqCst);
        if g != my_gen {
            // wait (bounded) until every audio thread has emptied its queue for this generation, so no old-position sample is mixed
            let wait_start = Instant::now();
            while !ctl.all_acked(g)
                && !ctl.stop.load(Ordering::SeqCst)
                && ctl.generation.load(Ordering::SeqCst) == g
                && wait_start.elapsed() < Duration::from_secs(3)
            {
                std::thread::sleep(Duration::from_millis(1));
            }
            if ctl.generation.load(Ordering::SeqCst) != g {
                continue;
            }
            my_gen = g;
            pos_frames = (ctl.target.load(Ordering::SeqCst).max(0) as u128 * u128::from(RATE)
                / HNS_PER_S as u128) as u64;
            base_pos = pos_frames;
            win.clear();
            win_start_pos = pos_frames;
        }
        while ev_idx < cfg.events.len() && cfg.events[ev_idx].0 <= pos_frames {
            match cfg.events[ev_idx].1 {
                MixEvent::Mute(i, m) => {
                    if let Some(t) = tracks.get(i) {
                        t.set_muted(m);
                    }
                }
                MixEvent::Gain(i, v) => {
                    if let Some(t) = tracks.get(i) {
                        t.set_gain(v);
                    }
                }
            }
            ev_idx += 1;
        }
        if cfg.max_frames > 0 && pos_frames - base_pos >= cfg.max_frames {
            break;
        }
        let due_media = (u128::from(pos_frames) * HNS_PER_S as u128 / u128::from(RATE)) as i64;
        let mut late = 0.0;
        if cfg.realtime {
            loop {
                if ctl.stop.load(Ordering::SeqCst)
                    || ctl.generation.load(Ordering::SeqCst) != my_gen
                {
                    break;
                }
                let now_media = clock
                    .lock()
                    .map_or(due_media, |c| c.media_at(Instant::now()));
                if now_media >= due_media - 200_000 {
                    late = (now_media - due_media) as f64 / 1e4;
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            if ctl.generation.load(Ordering::SeqCst) != my_gen {
                continue;
            }
        }
        let t0 = Instant::now();
        let mut any = false;
        let mut under = vec![false; n];
        for i in 0..n {
            let mut got = rings[i].pop(&mut bufs[i]);
            if !cfg.realtime {
                // offline: wait (bounded) for the decoder instead of counting an under-run
                let mut waited = 0;
                while got < block
                    && !eof[i].load(Ordering::SeqCst)
                    && waited < 2000
                    && !ctl.stop.load(Ordering::SeqCst)
                {
                    std::thread::sleep(Duration::from_millis(1));
                    waited += 1;
                    got += rings[i].pop(&mut bufs[i][got..]);
                }
            } else if got < block && !eof[i].load(Ordering::SeqCst) {
                under[i] = true;
            }
            if got > 0 {
                any = true;
            }
            for v in bufs[i][got..].iter_mut() {
                *v = 0.0;
            }
        }
        if !any && eof.iter().all(|e| e.load(Ordering::SeqCst)) {
            break;
        }
        let gains: Vec<f32> = tracks.iter().map(|t| t.effective_gain()).collect();
        let refs: Vec<&[f32]> = bufs.iter().map(Vec::as_slice).collect();
        let clipped = mix_block(&refs, &gains, &mut out);
        if win.is_empty() {
            win_start_pos = pos_frames;
        }
        win.extend_from_slice(&out);
        let window_done = win.len() >= 4800 * CH;
        let mut amps = [0f32; 8];
        let mut probe_out: Option<(u64, Vec<[f32; 8]>)> = None;
        if window_done {
            for (k, a) in amps.iter_mut().enumerate().take(n.min(8)) {
                *a = goertzel_amplitude(&win, 300.0 + 200.0 * k as f32, RATE as f32);
            }
            if cfg.position_probe {
                let probe: Vec<[f32; 8]> = (0..n.min(8))
                    .map(|k| {
                        let mut a = [0f32; 8];
                        for (sg, v) in a.iter_mut().enumerate() {
                            *v = crate::mixer::goertzel_amplitude_hann(
                                &win,
                                300.0 + 200.0 * k as f32 + 25.0 * sg as f32,
                                RATE as f32,
                            );
                        }
                        a
                    })
                    .collect();
                probe_out = Some((win_start_pos, probe));
            }
            win.clear();
        }
        if let Ok(mut s) = stats.lock() {
            s.mixed_frames += BLOCK_FRAMES as u64;
            s.clipped += clipped;
            for (i, u) in under.iter().enumerate() {
                if *u {
                    s.underruns[i] += 1;
                    if s.underrun_events.len() < 16 {
                        s.underrun_events
                            .push((i, (pos_frames - base_pos) * 1000 / u64::from(RATE)));
                    }
                    if pos_frames - base_pos > u64::from(RATE) {
                        s.underruns_after_1s[i] += 1;
                    }
                }
            }
            if let Some(r) = rings.first() {
                s.ring_ms
                    .add((r.len() / CH) as f64 * 1000.0 / f64::from(RATE));
            }
            if window_done && s.windows.len() < 36_000 {
                s.windows.push(amps);
            }
            if let Some(p) = probe_out.take()
                && s.pos_windows.len() < 6_000
            {
                s.pos_windows.push(p);
            }
            s.block_ms.add(t0.elapsed().as_secs_f64() * 1e3);
            if cfg.realtime {
                s.late_ms.add(late.max(0.0));
            }
        }
        pos_frames += BLOCK_FRAMES as u64;
    }
}
