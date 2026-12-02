//! Playback engine: one decode thread per audio track (bounded ring each), one output thread that mixes into an `AudioOutput`, and the audio-master
//! clock. Everything is bounded and observable; nothing waits forever.
//!
//! Guarantees (each one is tested in this crate with deterministic doubles, and measured again with the real backends by `mf-playtool`):
//! * **Seek generations.** `seek` bumps a generation under the clock lock; decode threads empty their ring and reposition before they acknowledge;
//!   the output thread mixes no track that has not acknowledged the generation, and resets the device buffer. Nothing of an older generation reaches
//!   the device after the reset and the position never reports an older generation's progress.
//! * **Time-true placement.** Every decoded block is placed at its own time stamp (silence before a late start, trimming of overlap), so track offsets
//!   and AAC pre-roll are preserved. A track that under-runs is NOT allowed to slip: frames it missed are discarded when data arrives (counted).
//! * **Audio master clock.** Position = frames the device has played (written minus buffered), see `clock`.
//! * **Failures are contained.** A track that fails or stalls (no return from a read within `read_timeout`) is excluded and reported; a failing
//!   output device switches the engine to a silent wall-time output at the current position (the picture keeps its clock) and reports it.
//! * **Bounded shutdown.** `shutdown(timeout)` waits at most `timeout`; threads that do not finish (a blocked native call cannot be cancelled from
//!   here) are detached and COUNTED. A timeout is not proof that the native call stopped.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::clock::AudioClock;
use crate::mixer::{Ctl, Ring, mix_ramped};
use crate::model::{BLOCK_FRAMES, CH, RATE, TrackInfo, frame_of, hns_of};
use crate::sim::SilentOutput;

/// Decoded interleaved stereo `f32` at `RATE` Hz with the time stamp of its first frame (100 ns).
#[derive(Debug)]
pub struct AudioBlock {
    /// Presentation time of the first frame.
    pub ts: i64,
    /// Interleaved samples.
    pub data: Vec<f32>,
}

/// A source of decoded audio for one track (a backend adapter or a test double). `read` may block; the engine never calls it from the output
/// thread.
pub trait TrackSource: Send + std::fmt::Debug {
    /// Repositions to (about) `t`; blocks decoded before `t` are trimmed by the engine.
    fn seek(&mut self, t: i64) -> Result<(), String>;
    /// Next block; `Ok(None)` at the end of the track.
    fn read(&mut self) -> Result<Option<AudioBlock>, String>;
}

/// An audio output (WASAPI endpoint, simulated device, silent clock).
pub trait AudioOutput: Send + std::fmt::Debug {
    /// Human-readable name (endpoint name or "silent").
    fn name(&self) -> String;
    /// Capacity of the device buffer in frames.
    fn buffer_frames(&self) -> usize;
    /// Frames written but not yet played.
    fn buffered_frames(&mut self) -> Result<usize, String>;
    /// Writes interleaved samples; the caller guarantees that they fit into the free space.
    fn write(&mut self, interleaved: &[f32]) -> Result<(), String>;
    /// Starts (or resumes) consumption.
    fn start(&mut self) -> Result<(), String>;
    /// Stops consumption; buffered frames stay buffered.
    fn stop(&mut self) -> Result<(), String>;
    /// Stops and discards all buffered frames.
    fn reset(&mut self) -> Result<(), String>;
}

/// A track handed to the engine: its metadata and either a ready source or the reason why it cannot be played.
#[derive(Debug)]
pub struct TrackSlot {
    /// Metadata.
    pub info: TrackInfo,
    /// Decoder, or the reason the track is unavailable.
    pub source: Result<Box<dyn TrackSource>, String>,
}

/// Engine limits and timings. Every value is explicit.
#[derive(Debug, Clone)]
pub struct EngineCfg {
    /// Decoded audio kept per track (ms).
    pub ring_ms: u32,
    /// Largest amount buffered in the device (ms); bounds the latency of seek and mute.
    pub target_buffer_ms: u32,
    /// Audio gathered per track before playback (re)starts (ms).
    pub prime_ms: u32,
    /// Longest wait for priming (ms).
    pub prime_timeout_ms: u32,
    /// A read that does not return within this time marks the track as stalled (ms).
    pub read_timeout_ms: u32,
    /// Largest number of tracks (resource limit, not a product limit).
    pub max_tracks: usize,
    /// Clip duration (100 ns) for clamping and end detection; 0 = unknown.
    pub duration: i64,
}

impl Default for EngineCfg {
    fn default() -> Self {
        Self {
            ring_ms: 1000,
            target_buffer_ms: 100,
            prime_ms: 120,
            prime_timeout_ms: 1000,
            read_timeout_ms: 3000,
            max_tracks: 64,
            duration: 0,
        }
    }
}

/// State of one track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackStatus {
    /// Decoding and mixed.
    Ready,
    /// The track reached its end.
    Ended,
    /// Could not be opened or failed while decoding; excluded from the mix.
    Failed(String),
    /// A read has not returned within the timeout; excluded until it returns.
    Stalled,
}

/// Transport state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineState {
    /// Not playing.
    Paused,
    /// Playing.
    Playing,
    /// The end of every playable track was reached and played out.
    Ended,
}

/// Notification for the UI (poll with `poll_events`; the queue is bounded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Playback reached the end.
    Ended,
    /// A track failed; the others continue.
    TrackFailed(usize, String),
    /// A read did not return in time.
    TrackStalled(usize),
    /// A stalled read returned.
    TrackRecovered(usize),
    /// The output device failed; playback continues silently at the same position.
    DeviceFailed(String),
}

const MAX_EVENTS: usize = 256;

/// Per-track snapshot.
#[derive(Debug, Clone)]
pub struct TrackSnapshot {
    /// Stored gain (also while muted).
    pub gain: f32,
    /// Muted.
    pub muted: bool,
    /// Status.
    pub status: TrackStatus,
    /// Blocks for which the ring had less data than needed while the track was still running.
    pub underruns: u64,
    /// Frames discarded to keep the track aligned after an under-run.
    pub dropped_frames: u64,
    /// Frames queued in the ring.
    pub ring_frames: usize,
    /// Time stamp (100 ns) of the first block the track delivered after the last seek.
    pub first_ts: Option<i64>,
}

/// Engine snapshot for the UI and for reports.
#[derive(Debug, Clone)]
pub struct EngineSnapshot {
    /// Transport state.
    pub state: EngineState,
    /// Position (100 ns), monotonic inside a generation.
    pub position: i64,
    /// Seek generation.
    pub generation: u64,
    /// Master gain / mute.
    pub master_gain: f32,
    /// Master muted.
    pub master_muted: bool,
    /// Tracks.
    pub tracks: Vec<TrackSnapshot>,
    /// Name of the output in use.
    pub output: String,
    /// The output failed and the engine plays silently.
    pub output_degraded: bool,
    /// Mixed frames since the engine started.
    pub mixed_frames: u64,
    /// Output samples that had to be clipped.
    pub clipped: u64,
    /// Times the device ran dry while playing (device under-runs).
    pub device_underruns: u64,
    /// Longest time spent mixing one block (ms).
    pub max_block_ms: f64,
}

#[derive(Debug, Default)]
struct Stats {
    mixed_frames: u64,
    clipped: u64,
    device_underruns: u64,
    max_block_ms: f64,
}

#[derive(Debug)]
struct TrackShared {
    ctl: Ctl,
    ring: Ring,
    eof: AtomicBool,
    ack: AtomicU64,
    status: Mutex<TrackStatus>,
    read_started: Mutex<Option<Instant>>,
    underruns: AtomicU64,
    dropped: AtomicU64,
    first_ts: AtomicI64,
}

const NO_TS: i64 = i64::MIN;

#[derive(Debug)]
struct Shared {
    cfg: EngineCfg,
    generation: AtomicU64,
    target: AtomicI64,
    stop: AtomicBool,
    playing: AtomicBool,
    ended: AtomicBool,
    master: Ctl,
    tracks: Vec<Arc<TrackShared>>,
    clock: Mutex<AudioClock>,
    stats: Mutex<Stats>,
    events: Mutex<VecDeque<Event>>,
    output: Mutex<(String, bool)>,
}

impl Shared {
    fn push_event(&self, e: Event) {
        if let Ok(mut q) = self.events.lock() {
            if q.len() >= MAX_EVENTS {
                q.pop_front();
            }
            q.push_back(e);
        }
    }

    fn set_status(&self, i: usize, s: TrackStatus) {
        if let Ok(mut st) = self.tracks[i].status.lock() {
            *st = s;
        }
    }

    fn status(&self, i: usize) -> TrackStatus {
        self.tracks[i]
            .status
            .lock()
            .map_or(TrackStatus::Stalled, |s| s.clone())
    }

    /// Starts a new generation at `target`: the clock is reset under its lock so that a late device report of the old generation is ignored.
    fn begin_seek(&self, target: i64) -> u64 {
        let target = target.max(0);
        let Ok(mut clock) = self.clock.lock() else {
            return self.generation.load(Ordering::SeqCst);
        };
        self.target.store(target, Ordering::SeqCst);
        let g = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.ended.store(false, Ordering::SeqCst);
        let now = Instant::now();
        clock.reset(target, now);
        // The position stays exactly at the target until the device has really restarted (the output thread sets `running` again when it starts the
        // device after priming). Otherwise the clock would extrapolate up to its cap while nothing is playing and the first frame of the target
        // would be judged "late".
        clock.set_running(false, now);
        g
    }
}

/// Result of `Engine::shutdown`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownReport {
    /// Threads that finished and were joined.
    pub joined: usize,
    /// Threads still running when the time ran out (detached; a blocked native call cannot be cancelled from here).
    pub detached: usize,
    /// Time spent waiting (ms).
    pub waited_ms: u64,
}

/// The engine handle owned by the player session.
#[derive(Debug)]
pub struct Engine {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    infos: Vec<TrackInfo>,
}

fn decode_thread(i: usize, mut src: Box<dyn TrackSource>, sh: Arc<Shared>, start: i64) {
    let t = Arc::clone(&sh.tracks[i]);
    // Always start from generation 0: a seek issued right after `Engine::start` (before this thread ran) must still be seen and acknowledged.
    let mut my_gen = 0u64;
    let mut next_frame = frame_of(start);
    let mut first = true;
    if start > 0 && src.seek(start).is_err() {
        t.eof.store(true, Ordering::SeqCst);
    }
    let silence = vec![0f32; 4800 * CH];
    loop {
        if sh.stop.load(Ordering::SeqCst) {
            return;
        }
        let g = sh.generation.load(Ordering::SeqCst);
        if g != my_gen {
            my_gen = g;
            t.ring.clear();
            t.eof.store(false, Ordering::SeqCst);
            if sh.status(i) == TrackStatus::Ended {
                sh.set_status(i, TrackStatus::Ready);
            }
            t.first_ts.store(NO_TS, Ordering::SeqCst);
            let target = sh.target.load(Ordering::SeqCst);
            next_frame = frame_of(target);
            first = true;
            if let Err(e) = src.seek(target) {
                t.eof.store(true, Ordering::SeqCst);
                if !matches!(sh.status(i), TrackStatus::Failed(_)) {
                    sh.set_status(i, TrackStatus::Failed(format!("seek: {e}")));
                    sh.push_event(Event::TrackFailed(i, format!("seek: {e}")));
                }
            }
            t.ack.store(g, Ordering::SeqCst);
        }
        if t.eof.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        if let Ok(mut s) = t.read_started.lock() {
            *s = Some(Instant::now());
        }
        let r = src.read();
        if let Ok(mut s) = t.read_started.lock() {
            *s = None;
        }
        if sh.status(i) == TrackStatus::Stalled {
            sh.set_status(i, TrackStatus::Ready);
            sh.push_event(Event::TrackRecovered(i));
        }
        match r {
            Ok(Some(b)) => {
                if sh.generation.load(Ordering::SeqCst) != my_gen {
                    continue; // data of an older generation: dropped
                }
                if first {
                    t.first_ts.store(b.ts, Ordering::SeqCst);
                    first = false;
                }
                let block_frame = frame_of(b.ts);
                let mut data: &[f32] = &b.data;
                // Container time stamps are only so precise: within one mixer block the data counts as continuous.
                let tol = BLOCK_FRAMES as u64;
                if block_frame > next_frame + tol {
                    let mut gap = block_frame - next_frame;
                    while gap > 0 {
                        let n = gap.min(4800) as usize;
                        if !push_all(&t.ring, &sh, my_gen, &silence[..n * CH]) {
                            break;
                        }
                        gap -= n as u64;
                    }
                    if gap > 0 {
                        continue;
                    }
                    next_frame = block_frame;
                } else if block_frame + tol < next_frame {
                    let trim = ((next_frame - block_frame) as usize * CH).min(data.len());
                    data = &data[trim..];
                }
                if push_all(&t.ring, &sh, my_gen, data) {
                    next_frame += (data.len() / CH) as u64;
                }
            }
            Ok(None) => {
                t.eof.store(true, Ordering::SeqCst);
                if sh.status(i) == TrackStatus::Ready {
                    sh.set_status(i, TrackStatus::Ended);
                }
            }
            Err(e) => {
                t.eof.store(true, Ordering::SeqCst);
                sh.set_status(i, TrackStatus::Failed(e.clone()));
                sh.push_event(Event::TrackFailed(i, e));
            }
        }
    }
}

fn push_all(ring: &Ring, sh: &Shared, my_gen: u64, mut data: &[f32]) -> bool {
    while !data.is_empty() {
        if sh.stop.load(Ordering::SeqCst) || sh.generation.load(Ordering::SeqCst) != my_gen {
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

struct OutState {
    out: Box<dyn AudioOutput>,
    written: u64,
    base_frame: u64,
    started: bool,
    primed: bool,
    prime_deadline: Instant,
    read_frame: Vec<u64>,
    prev_gains: Vec<f32>,
    prev_master: f32,
    my_gen: u64,
    was_empty: bool,
}

fn output_thread(sh: Arc<Shared>, out: Box<dyn AudioOutput>, start: i64) {
    let n = sh.tracks.len();
    let base = frame_of(start);
    let mut st = OutState {
        out,
        written: 0,
        base_frame: base,
        started: false,
        primed: false,
        prime_deadline: Instant::now() + Duration::from_millis(u64::from(sh.cfg.prime_timeout_ms)),
        read_frame: vec![base; n],
        prev_gains: (0..n).map(|i| sh.tracks[i].ctl.effective_gain()).collect(),
        prev_master: sh.master.effective_gain(),
        my_gen: 0, // same reason as in `decode_thread`: a seek before this thread ran must be applied
        was_empty: false,
    };
    let block = BLOCK_FRAMES * CH;
    let mut bufs = vec![vec![0f32; block]; n];
    let mut mixed = vec![0f32; block];
    let target_frames = (u64::from(sh.cfg.target_buffer_ms) * u64::from(RATE) / 1000) as usize;
    let prime_samples = (u64::from(sh.cfg.prime_ms) * u64::from(RATE) / 1000) as usize * CH;
    let _ = st.out.reset();
    loop {
        if sh.stop.load(Ordering::SeqCst) {
            let _ = st.out.reset();
            return;
        }
        watchdog(&sh);
        let g = sh.generation.load(Ordering::SeqCst);
        if g != st.my_gen && !apply_generation(&sh, &mut st, g) {
            continue;
        }
        if !sh.playing.load(Ordering::SeqCst) {
            if st.started {
                if st.out.stop().is_err() {
                    degrade(&sh, &mut st, "stop failed");
                }
                st.started = false;
            }
            if let Ok(mut c) = sh.clock.lock() {
                c.set_running(false, Instant::now());
            }
            std::thread::sleep(Duration::from_millis(3));
            continue;
        }
        if !st.primed {
            let ready = (0..n).all(|i| {
                let t = &sh.tracks[i];
                !playable(&sh, i)
                    || t.ack.load(Ordering::SeqCst) != g
                    || t.eof.load(Ordering::SeqCst)
                    || t.ring.len() >= prime_samples.min(t.ring.capacity())
            });
            if !ready && Instant::now() < st.prime_deadline {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            st.primed = true;
        }
        if !st.started {
            // Controls changed while stopped (or before the first start) take effect WITHOUT a ramp from a stale value.
            for (i, p) in st.prev_gains.iter_mut().enumerate() {
                *p = sh.tracks[i].ctl.effective_gain();
            }
            st.prev_master = sh.master.effective_gain();
            if let Err(e) = st.out.start() {
                degrade(&sh, &mut st, &format!("start: {e}"));
                continue;
            }
            st.started = true;
            if let Ok(mut c) = sh.clock.lock() {
                c.set_running(true, Instant::now());
            }
        }
        let mut buffered = match st.out.buffered_frames() {
            Ok(b) => b,
            Err(e) => {
                degrade(&sh, &mut st, &format!("position: {e}"));
                continue;
            }
        };
        let cap = st.out.buffer_frames();
        // The generation is re-checked before EVERY block: a seek that arrives while this loop runs must not let later blocks pop data of the new
        // generation from the rings under the old one (found by the rapid-seek test: ~100 ms of the target was lost).
        while buffered + BLOCK_FRAMES <= target_frames
            && cap.saturating_sub(buffered) >= BLOCK_FRAMES
            && !finished_mixing(&sh, &st)
            && sh.generation.load(Ordering::SeqCst) == st.my_gen
        {
            let t0 = Instant::now();
            mix_next_block(&sh, &mut st, &mut bufs, &mut mixed, g);
            if let Err(e) = st.out.write(&mixed) {
                degrade(&sh, &mut st, &format!("write: {e}"));
                break;
            }
            st.written += BLOCK_FRAMES as u64;
            buffered += BLOCK_FRAMES;
            if let Ok(mut s) = sh.stats.lock() {
                s.mixed_frames += BLOCK_FRAMES as u64;
                let ms = t0.elapsed().as_secs_f64() * 1e3;
                if ms > s.max_block_ms {
                    s.max_block_ms = ms;
                }
            }
        }
        let after = match st.out.buffered_frames() {
            Ok(b) => b,
            Err(e) => {
                degrade(&sh, &mut st, &format!("position: {e}"));
                continue;
            }
        };
        let played = st.written.saturating_sub(after as u64);
        if let Ok(mut c) = sh.clock.lock()
            && sh.generation.load(Ordering::SeqCst) == st.my_gen
        {
            c.update(played, Instant::now());
        }
        let all_done = finished_mixing(&sh, &st);
        if after == 0 && !all_done {
            if !st.was_empty
                && let Ok(mut s) = sh.stats.lock()
            {
                s.device_underruns += 1;
            }
            st.was_empty = true;
        } else {
            st.was_empty = false;
        }
        if all_done && after == 0 && !sh.ended.load(Ordering::SeqCst) {
            sh.ended.store(true, Ordering::SeqCst);
            sh.playing.store(false, Ordering::SeqCst);
            if let Ok(mut c) = sh.clock.lock() {
                c.set_running(false, Instant::now());
            }
            sh.push_event(Event::Ended);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn playable(sh: &Shared, i: usize) -> bool {
    matches!(sh.status(i), TrackStatus::Ready | TrackStatus::Ended)
}

/// Nothing is left to mix. With a known duration: the next block starts at or after the end of the clip (silence after the last audio sample is
/// still played so that the audio clock reaches the end together with the picture). Without a duration: every playable track has ended and its ring
/// is empty; when no track is playable at all, the engine never declares the end by itself (the picture decides).
fn finished_mixing(sh: &Shared, st: &OutState) -> bool {
    if sh.cfg.duration > 0 {
        return st.base_frame + st.written >= frame_of(sh.cfg.duration);
    }
    let any = (0..sh.tracks.len()).any(|i| playable(sh, i));
    any && (0..sh.tracks.len()).all(|i| {
        let t = &sh.tracks[i];
        !playable(sh, i) || (t.eof.load(Ordering::SeqCst) && t.ring.is_empty())
    })
}

fn watchdog(sh: &Shared) {
    let limit = Duration::from_millis(u64::from(sh.cfg.read_timeout_ms));
    for (i, t) in sh.tracks.iter().enumerate() {
        let started = t.read_started.lock().ok().and_then(|g| *g);
        if let Some(s) = started
            && s.elapsed() > limit
            && sh.status(i) == TrackStatus::Ready
        {
            sh.set_status(i, TrackStatus::Stalled);
            sh.push_event(Event::TrackStalled(i));
        }
    }
}

/// Applies a seek generation on the output thread; `false` = a newer generation arrived meanwhile (caller loops).
fn apply_generation(sh: &Shared, st: &mut OutState, g: u64) -> bool {
    // Silence FIRST: the old device buffer (up to `target_buffer_ms`) must not keep playing while the decoders reposition.
    if st.out.reset().is_err() {
        degrade(sh, st, "reset failed");
        return false;
    }
    st.started = false;
    let wait_start = Instant::now();
    loop {
        if sh.stop.load(Ordering::SeqCst) || sh.generation.load(Ordering::SeqCst) != g {
            return false;
        }
        let acked = (0..sh.tracks.len())
            .all(|i| sh.tracks[i].ack.load(Ordering::SeqCst) >= g || !playable(sh, i));
        if acked || wait_start.elapsed() > Duration::from_secs(3) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let target = sh.target.load(Ordering::SeqCst);
    st.written = 0;
    st.base_frame = frame_of(target);
    st.read_frame = vec![st.base_frame; sh.tracks.len()];
    st.prev_gains = (0..sh.tracks.len())
        .map(|i| sh.tracks[i].ctl.effective_gain())
        .collect();
    st.prev_master = sh.master.effective_gain();
    st.primed = false;
    st.started = false;
    st.was_empty = false;
    st.prime_deadline = Instant::now() + Duration::from_millis(u64::from(sh.cfg.prime_timeout_ms));
    st.my_gen = g;
    true
}

/// The output failed: continue at the current position with a silent wall-time output; the picture keeps its clock.
fn degrade(sh: &Shared, st: &mut OutState, reason: &str) {
    let pos = sh.clock.lock().map_or(0, |c| c.device_media());
    st.out = Box::new(SilentOutput::new());
    if let Ok(mut o) = sh.output.lock() {
        *o = ("cisza (urządzenie niedostępne)".to_string(), true);
    }
    sh.push_event(Event::DeviceFailed(reason.to_string()));
    sh.begin_seek(pos);
}

fn mix_next_block(
    sh: &Shared,
    st: &mut OutState,
    bufs: &mut [Vec<f32>],
    mixed: &mut [f32],
    g: u64,
) {
    let block = BLOCK_FRAMES * CH;
    let mixed_pos = st.base_frame + st.written;
    let n = sh.tracks.len();
    for i in 0..n {
        let t = &sh.tracks[i];
        let b = &mut bufs[i];
        let mut got = 0usize;
        // strictly the generation being mixed: a track that already acknowledged a NEWER one holds data of another position
        if playable(sh, i) && t.ack.load(Ordering::SeqCst) == g {
            // alignment: frames the track missed in earlier blocks are discarded as soon as they are available
            if st.read_frame[i] < mixed_pos {
                let lag = (mixed_pos - st.read_frame[i]) as usize;
                let d = t.ring.discard(lag * CH) / CH;
                st.read_frame[i] += d as u64;
                t.dropped.fetch_add(d as u64, Ordering::Relaxed);
            }
            if st.read_frame[i] == mixed_pos {
                got = t.ring.pop(b);
                st.read_frame[i] += (got / CH) as u64;
                if got < block && !t.eof.load(Ordering::SeqCst) {
                    t.underruns.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        for v in b[got..].iter_mut() {
            *v = 0.0;
        }
    }
    let next: Vec<f32> = (0..n).map(|i| sh.tracks[i].ctl.effective_gain()).collect();
    let master = (st.prev_master, sh.master.effective_gain());
    let refs: Vec<&[f32]> = bufs.iter().map(Vec::as_slice).collect();
    let clipped = mix_ramped(&refs, &st.prev_gains, &next, master, mixed);
    st.prev_gains = next;
    st.prev_master = master.1;
    if clipped > 0
        && let Ok(mut s) = sh.stats.lock()
    {
        s.clipped += clipped;
    }
}

impl Engine {
    /// Starts the engine paused at `start`. Tracks whose source is an error are kept (visible, unavailable). More than `cfg.max_tracks` tracks is
    /// an error (explicit resource limit).
    pub fn start(
        slots: Vec<TrackSlot>,
        output: Box<dyn AudioOutput>,
        start: i64,
        cfg: EngineCfg,
    ) -> Result<Self, String> {
        if slots.len() > cfg.max_tracks {
            return Err(format!(
                "{} tracks exceed the limit of {} (resource limit)",
                slots.len(),
                cfg.max_tracks
            ));
        }
        let ring_samples = (u64::from(cfg.ring_ms) * u64::from(RATE) / 1000) as usize * CH;
        let mut infos = Vec::new();
        let mut sources = Vec::new();
        let mut tracks = Vec::new();
        for s in slots {
            let status = match &s.source {
                Ok(_) => TrackStatus::Ready,
                Err(e) => TrackStatus::Failed(e.clone()),
            };
            tracks.push(Arc::new(TrackShared {
                ctl: Ctl::default(),
                ring: Ring::new(ring_samples),
                eof: AtomicBool::new(s.source.is_err()),
                ack: AtomicU64::new(0),
                status: Mutex::new(status),
                read_started: Mutex::new(None),
                underruns: AtomicU64::new(0),
                dropped: AtomicU64::new(0),
                first_ts: AtomicI64::new(NO_TS),
            }));
            infos.push(s.info);
            sources.push(s.source);
        }
        let name = output.name();
        let shared = Arc::new(Shared {
            cfg,
            generation: AtomicU64::new(0),
            target: AtomicI64::new(start.max(0)),
            stop: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            master: Ctl::default(),
            tracks,
            clock: Mutex::new(AudioClock::new(start.max(0), Instant::now())),
            stats: Mutex::new(Stats::default()),
            events: Mutex::new(VecDeque::new()),
            output: Mutex::new((name, false)),
        });
        let mut threads = Vec::new();
        for (i, src) in sources.into_iter().enumerate() {
            if let Ok(src) = src {
                let sh = Arc::clone(&shared);
                threads.push(
                    std::thread::Builder::new()
                        .name(format!("mf-audio-{i}"))
                        .spawn(move || decode_thread(i, src, sh, start.max(0)))
                        .map_err(|e| format!("thread: {e}"))?,
                );
            }
        }
        let sh = Arc::clone(&shared);
        threads.push(
            std::thread::Builder::new()
                .name("mf-audio-out".into())
                .spawn(move || output_thread(sh, output, start.max(0)))
                .map_err(|e| format!("thread: {e}"))?,
        );
        Ok(Self {
            shared,
            threads,
            infos,
        })
    }

    /// Track metadata in file order.
    #[must_use]
    pub fn tracks(&self) -> &[TrackInfo] {
        &self.infos
    }

    /// Starts or resumes playback (from the start when the end was reached).
    pub fn play(&self) {
        if self.shared.ended.load(Ordering::SeqCst) {
            self.shared.begin_seek(0);
        }
        self.shared.playing.store(true, Ordering::SeqCst);
    }

    /// Pauses; the position stays where the device is.
    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::SeqCst);
        if let Ok(mut c) = self.shared.clock.lock() {
            c.set_running(false, Instant::now());
        }
    }

    /// Stops: pauses and returns to the start.
    pub fn stop(&self) {
        self.pause();
        self.shared.begin_seek(0);
    }

    /// Seeks to `t` (clamped to the clip when the duration is known). A newer seek supersedes an older one that is still being applied.
    pub fn seek(&self, t: i64) {
        let d = self.shared.cfg.duration;
        let t = if d > 0 { t.clamp(0, d) } else { t.max(0) };
        self.shared.begin_seek(t);
    }

    /// Sets the gain of track `i` (ignored for an unknown index).
    pub fn set_gain(&self, i: usize, g: f32) {
        if let Some(t) = self.shared.tracks.get(i) {
            t.ctl.set_gain(g);
        }
    }

    /// Mutes or unmutes track `i`.
    pub fn set_muted(&self, i: usize, m: bool) {
        if let Some(t) = self.shared.tracks.get(i) {
            t.ctl.set_muted(m);
        }
    }

    /// Master gain.
    pub fn set_master_gain(&self, g: f32) {
        self.shared.master.set_gain(g);
    }

    /// Master mute.
    pub fn set_master_muted(&self, m: bool) {
        self.shared.master.set_muted(m);
    }

    /// Current position (100 ns); clamped to the duration when known.
    #[must_use]
    pub fn position(&self) -> i64 {
        let p = self
            .shared
            .clock
            .lock()
            .map_or(0, |mut c| c.media_at(Instant::now()));
        let d = self.shared.cfg.duration;
        if d > 0 { p.min(d) } else { p }
    }

    /// Device-reported position without extrapolation (for the sync report).
    #[must_use]
    pub fn device_position(&self) -> i64 {
        self.shared.clock.lock().map_or(0, |c| c.device_media())
    }

    /// Drains the notifications.
    #[must_use]
    pub fn poll_events(&self) -> Vec<Event> {
        self.shared
            .events
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default()
    }

    /// Snapshot for the UI and reports.
    #[must_use]
    pub fn snapshot(&self) -> EngineSnapshot {
        let sh = &self.shared;
        let state = if sh.ended.load(Ordering::SeqCst) {
            EngineState::Ended
        } else if sh.playing.load(Ordering::SeqCst) {
            EngineState::Playing
        } else {
            EngineState::Paused
        };
        let tracks = (0..sh.tracks.len())
            .map(|i| {
                let t = &sh.tracks[i];
                let ts = t.first_ts.load(Ordering::SeqCst);
                TrackSnapshot {
                    gain: t.ctl.gain(),
                    muted: t.ctl.muted(),
                    status: sh.status(i),
                    underruns: t.underruns.load(Ordering::Relaxed),
                    dropped_frames: t.dropped.load(Ordering::Relaxed),
                    ring_frames: t.ring.len() / CH,
                    first_ts: (ts != NO_TS).then_some(ts),
                }
            })
            .collect();
        let (mixed_frames, clipped, device_underruns, max_block_ms) =
            sh.stats.lock().map_or((0, 0, 0, 0.0), |s| {
                (
                    s.mixed_frames,
                    s.clipped,
                    s.device_underruns,
                    s.max_block_ms,
                )
            });
        let (output, output_degraded) = sh
            .output
            .lock()
            .map_or((String::new(), false), |o| o.clone());
        EngineSnapshot {
            state,
            position: self.position(),
            generation: sh.generation.load(Ordering::SeqCst),
            master_gain: sh.master.gain(),
            master_muted: sh.master.muted(),
            tracks,
            output,
            output_degraded,
            mixed_frames,
            clipped,
            device_underruns,
            max_block_ms,
        }
    }

    /// Stops the engine and waits at most `timeout` for its threads. Threads that do not finish are detached and counted.
    pub fn shutdown(mut self, timeout: Duration) -> ShutdownReport {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.playing.store(false, Ordering::SeqCst);
        let t0 = Instant::now();
        let total = self.threads.len();
        while t0.elapsed() < timeout && self.threads.iter().any(|h| !h.is_finished()) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut joined = 0;
        for h in self.threads.drain(..) {
            if h.is_finished() {
                let _ = h.join();
                joined += 1;
            }
        }
        ShutdownReport {
            joined,
            detached: total - joined,
            waited_ms: u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }

    /// Duration used for clamping (100 ns; 0 = unknown).
    #[must_use]
    pub fn duration(&self) -> i64 {
        self.shared.cfg.duration
    }

    /// Frame-exact helper: media time of the frame index.
    #[must_use]
    pub fn hns_of_frame(frame: u64) -> i64 {
        hns_of(frame)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // A dropped engine must not hang the caller: stop, wait briefly, detach the rest.
        self.shared.stop.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(500)
            && self.threads.iter().any(|h| !h.is_finished())
        {
            std::thread::sleep(Duration::from_millis(2));
        }
        for h in self.threads.drain(..) {
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}
