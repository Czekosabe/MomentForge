//! A complete SYNTHETIC recording: controlled picture and tone sources -> bounded queue -> fixed-rate writer -> FFmpeg helper (video) and raw audio tracks ->
//! remux into a finished MP4 with a manifest. Nothing here captures a screen, a microphone or an application: the sources are generated, and their
//! properties (frame index in the picture, clicks in the audio) make every result checkable.
//!
//! Behaviours that are specified and tested:
//! * the writer keeps the output at a FIXED frame rate: a frame that never arrived (dropped by the queue or by the source) is replaced by a repeat of the
//!   previous picture and counted as `frames_duplicated`; audio is never stretched or cut, so A/V sync survives drops;
//! * the producer never blocks the capture clock in `paced` mode (queue policy `DropOldest`), and in unpaced mode (functional tests) it waits for room instead;
//! * a lost source: the session waits (bounded) for the SAME source, fills the gap, and stops safely when it does not come back; a different source that
//!   shows up is never adopted (`SourceStats::rejected_rebinds`);
//! * if the helper dies, the recorder stops writing, keeps everything already on disk and reports the fault - no silent success;
//! * after a crash the `.part` and the `.pcm` files are enough to rebuild a playable MP4 ([`recover_dir`]); the helper never outlives the recorder (Job Object).

use crate::RecError;
use crate::encode::{EncoderConfig, MuxSpec, VideoEncoder, VideoEncoderKind, mux_segment};
use crate::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
use crate::queue::{BoundedQueue, OverflowPolicy, PopResult, PushResult, QueueStats};
use crate::segments::{LedgerLimits, SegmentLedger};
use crate::session::{
    Event, Session, SessionPolicy, SourceBinding, SourceStats, State, StopReason,
};
use crate::synthetic::{self, ToneTrack};
use crate::time::Fps;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, TrySendError};
use std::time::{Duration, Instant};

/// Who shows up after an outage of the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReturnKind {
    /// The recorded process and window again: recording resumes.
    SameSource,
    /// A different window (or a recycled process id): it must be refused; the recording is never moved to it.
    OtherSource,
}

/// A simulated loss of the source: no pictures are delivered for `frames` frames starting at `start_frame`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outage {
    pub start_frame: u64,
    pub frames: u64,
    pub returns: Option<ReturnKind>,
}

#[derive(Debug, Clone)]
pub struct SyntheticConfig {
    pub ffmpeg: PathBuf,
    /// The folder of this recording; created if missing. Only files of this recording are created in it.
    pub out_dir: PathBuf,
    /// A plain name; it is stored in the manifest.
    pub session: String,
    pub width: usize,
    pub height: usize,
    pub fps: Fps,
    pub total_frames: u64,
    pub video_kbps: u32,
    pub encoder: VideoEncoderKind,
    pub audio_tracks: u32,
    pub sample_rate: u32,
    /// Real-time pacing (the capture clock never waits) or "as fast as the encoder accepts" (deterministic functional tests).
    pub paced: bool,
    pub queue_capacity: usize,
    /// Frame indices the simulated capture never delivers (a stalled source).
    pub skip_frames: Vec<u64>,
    /// A simulated loss of the source (see [`Outage`]).
    pub outage: Option<Outage>,
    /// How long (recording time) a lost source may take to come back before the recording stops.
    pub lost_grace_ms: u64,
    /// Simulate a crash: after this many frames were written, the helper is killed and nothing is finalised.
    pub crash_after_frames: Option<u64>,
    /// Fault injection: after this many frames the encoder helper is terminated from outside (it "dies"); the recorder must notice, stop and keep the data.
    pub helper_dies_after_frames: Option<u64>,
    /// How long one frame write may block before the stuck helper is terminated (0 = the default of the encoder module).
    pub encoder_stall_ms: u64,
    /// Fault injection (Task 026 final verification): every audio track file accepts this many bytes, then each write fails with "storage full".
    /// A controlled stand-in for a full volume: the real disk is never filled.
    pub audio_write_limit_bytes: Option<u64>,
    /// Test hook: the writer starts taking pictures only after the simulated source has delivered everything (so pictures from after a loss are
    /// already queued when the writer learns about the loss). Needs a queue that holds the whole recording; never used by the product.
    pub hold_writer_until_source_done: bool,
}

/// Upper bounds of the synthetic harness: memory stays bounded whatever the configuration says.
const MAX_WIDTH: usize = 7680;
const MAX_HEIGHT: usize = 4320;
const MAX_QUEUE_BYTES: usize = 1 << 30;

impl SyntheticConfig {
    fn cfg_timeline_ms(&self) -> u64 {
        self.fps.frame_start_ns(self.total_frames) / 1_000_000
    }
    pub fn part_path(&self) -> PathBuf {
        self.out_dir.join("seg-000000.mp4.part")
    }
    pub fn final_path(&self) -> PathBuf {
        self.out_dir.join("seg-000000.mp4")
    }
    pub fn pcm_paths(&self) -> Vec<PathBuf> {
        pcm_paths(&self.out_dir, self.audio_tracks)
    }
    pub fn manifest_path(&self) -> PathBuf {
        self.out_dir.join("manifest.txt")
    }
    fn validate(&self) -> Result<(), RecError> {
        synthetic::check_size(self.width, self.height)?;
        if self.width > MAX_WIDTH || self.height > MAX_HEIGHT {
            return Err(RecError(format!(
                "the picture is larger than {MAX_WIDTH}x{MAX_HEIGHT}"
            )));
        }
        let frame_bytes = self.width * self.height * 4;
        if self
            .queue_capacity
            .checked_mul(frame_bytes)
            .is_none_or(|b| b > MAX_QUEUE_BYTES)
        {
            return Err(RecError(
                "the queue would hold more than 1 GiB of pictures".into(),
            ));
        }
        if self.hold_writer_until_source_done
            && (self.paced
                || (self.queue_capacity as u64) < self.total_frames
                || self.cfg_timeline_ms() > 6_000)
        {
            return Err(RecError(
                "the writer hold needs an unpaced run, a queue as large as the recording and at most 6 s of timeline".into(),
            ));
        }
        if self.crash_after_frames == Some(0) || self.helper_dies_after_frames == Some(0) {
            return Err(RecError(
                "a fault injection point must be at least frame 1".into(),
            ));
        }
        if self.total_frames == 0 || self.total_frames > u64::from(u32::MAX) {
            return Err(RecError(
                "total_frames must be between 1 and u32::MAX".into(),
            ));
        }
        if self.audio_tracks > 0 && !(8_000..=192_000).contains(&self.sample_rate) {
            return Err(RecError(
                "the sample rate must be between 8000 and 192000".into(),
            ));
        }
        if !crate::segments::is_plain_file_name(&self.session) {
            return Err(RecError("the session name must be a plain name".into()));
        }
        if self.queue_capacity == 0 {
            return Err(RecError("the queue capacity must be positive".into()));
        }
        if let Some(o) = self.outage
            && (o.frames == 0
                || o.start_frame == 0
                || o.start_frame >= self.total_frames
                || o.frames > self.total_frames)
        {
            return Err(RecError("an outage must start after the first frame, inside the recording, and last at least one frame".into()));
        }
        Ok(())
    }
}

fn pcm_paths(dir: &Path, tracks: u32) -> Vec<PathBuf> {
    (0..tracks).map(|i| dir.join(format!("a{i}.pcm"))).collect()
}

/// One raw audio track file; with a limit it behaves like a volume that runs out of space (partial write, then `StorageFull` on every call).
struct PcmSink {
    file: File,
    remaining: Option<u64>,
}

impl Write for PcmSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match &mut self.remaining {
            None => self.file.write(buf),
            Some(0) => Err(std::io::Error::from(std::io::ErrorKind::StorageFull)),
            Some(left) => {
                let n = buf.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
                let written = self.file.write(&buf[..n])?;
                *left -= written as u64;
                Ok(written)
            }
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Creates the raw audio files with `create_new`. On a failure only the files THIS call has just created are removed: a file that is not ours
/// (it may have appeared after an earlier existence check, made by another process) is never touched.
fn create_pcm_files(
    paths: &[PathBuf],
    limit: Option<u64>,
) -> Result<(Vec<BufWriter<PcmSink>>, Vec<PathBuf>), RecError> {
    let mut files: Vec<BufWriter<PcmSink>> = Vec::new();
    let mut created: Vec<PathBuf> = Vec::new();
    for p in paths {
        match fs::OpenOptions::new().write(true).create_new(true).open(p) {
            Ok(f) => {
                created.push(p.clone());
                files.push(BufWriter::new(PcmSink {
                    file: f,
                    remaining: limit,
                }));
            }
            Err(e) => {
                drop(files);
                for q in &created {
                    let _ = fs::remove_file(q);
                }
                return Err(e.into());
            }
        }
    }
    Ok((files, created))
}
/// True for the errors a full volume produces (`ERROR_DISK_FULL` 112, `ERROR_HANDLE_DISK_FULL` 39, or `ErrorKind::StorageFull`; this crate runs on Windows, where 28 is NOT "no space").
fn is_disk_full(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::StorageFull || matches!(e.raw_os_error(), Some(112 | 39))
}

/// True when the log of the helper says that it could not write because the volume is full.
fn log_says_disk_full(log: &str) -> bool {
    let l = log.to_ascii_lowercase();
    l.contains("no space left on device") || l.contains("not enough space on the disk")
}

/// A picture the source delivered after the loss of the source belongs to a recording that has already been given up: it is never written.
fn belongs_to_recording(lost_ms: Option<u64>, frame_ms: u64) -> bool {
    lost_ms.is_none_or(|l| frame_ms < l)
}

#[derive(Debug, Clone)]
pub struct SyntheticReport {
    pub frames_expected: u64,
    /// Frames the source produced and offered to the queue.
    pub frames_offered: u64,
    /// Frames the source never produced (simulated stalls and outages).
    pub frames_skipped: u64,
    /// Frames lost in the queue (policy `DropOldest` while paced).
    pub frames_dropped_in_queue: u64,
    /// Frames written to the encoder that were repeats of the previous picture.
    pub frames_duplicated: u64,
    /// Frames written to the encoder (the output frame count).
    pub frames_written: u64,
    pub audio_samples_per_track: u64,
    pub queue: QueueStats,
    pub encoder_exit: Option<i32>,
    pub encoder_terminated: bool,
    pub mux_exit: Option<i32>,
    /// A finished MP4 exists and the manifest is closed. It may hold only a PREFIX of the planned recording when `fault` is set or `stop_reason` is not
    /// `UserRequest` (disk full, lost source): use [`SyntheticReport::complete`] to ask "finished without any fault".
    pub finalized: bool,
    pub crashed: bool,
    pub fault: Option<String>,
    pub final_bytes: u64,
    pub wall_ms: u64,
    pub final_state: State,
    /// Why the recording ended (`None` for a crash).
    pub stop_reason: Option<StopReason>,
    pub source_stats: SourceStats,
    pub log_tail: String,
    /// Live sources only: pictures that reached the recorder in the same output slot as a newer one (the CFR writer takes the newest of a slot).
    pub frames_superseded: u64,
    /// Live sources only: pictures taken from the source while the encoder was still opening (never part of the recording).
    pub warmup_discarded: u64,
    /// Live sources only: time from the start of capture to the moment the encoder was ready (the first picture is slot 0).
    pub arm_ms: u64,
    /// Live sources only: the counters of the source stage itself (zero for the built-in synthetic source).
    pub feed: FeedStats,
    /// The number of output slots the recording was planned for when it ended (live sources: where the stop request fell).
    pub frames_planned: u64,
}

impl SyntheticReport {
    /// True only for a recording that ended without any fault and was finalised.
    pub fn complete(&self) -> bool {
        self.finalized && self.fault.is_none()
    }
}

struct Frame {
    index: u64,
    data: Vec<u8>,
}

/// Messages of the simulated source about its own state; the times are positions on the recording timeline.
enum Ctl {
    Lost(u64),
    Tick(u64),
    Returned(SourceBinding, u64),
}

struct CloseOnDrop(Arc<BoundedQueue<Frame>>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close();
    }
}

fn apply_ctl(session: &mut Session, lost_ms: &mut Option<u64>, c: Ctl) {
    let _ = match c {
        Ctl::Lost(t) => {
            *lost_ms = Some(t);
            session.apply(Event::SourceLost, t)
        }
        Ctl::Tick(t) => session.apply(Event::Tick, t),
        Ctl::Returned(b, t) => session.apply(Event::SourceReturned(b), t),
    };
}

/// Runs one synthetic recording of one segment. See the module documentation.
pub fn run_synthetic(cfg: &SyntheticConfig) -> Result<SyntheticReport, RecError> {
    cfg.validate()?;
    run_inner(cfg, None)
}

/// Runs one recording of one segment from a LIVE source (Task 027): the same queue, writer, session, helper, remux and manifest as the synthetic
/// recording; only the origin of the pictures differs. `cfg.total_frames` is the longest the recording may be (the feed can end it earlier by
/// returning [`FeedEvent::End`]); `cfg.width`/`height` must equal the size of the pictures the feed delivers. The real-time policy always applies.
pub fn run_live(
    cfg: &SyntheticConfig,
    feed: Box<dyn FrameFeed>,
) -> Result<SyntheticReport, RecError> {
    cfg.validate()?;
    if !cfg.paced {
        return Err(RecError(
            "a live source is always recorded in real time (paced)".into(),
        ));
    }
    if cfg.outage.is_some() || !cfg.skip_frames.is_empty() {
        return Err(RecError(
            "simulated outages and skipped frames belong to the synthetic source only".into(),
        ));
    }
    run_inner(cfg, Some(feed))
}

fn run_inner(
    cfg: &SyntheticConfig,
    feed: Option<Box<dyn FrameFeed>>,
) -> Result<SyntheticReport, RecError> {
    fs::create_dir_all(&cfg.out_dir)?;
    let own_files: Vec<PathBuf> = [cfg.part_path(), cfg.final_path(), cfg.manifest_path()]
        .into_iter()
        .chain(cfg.pcm_paths())
        .collect();
    for p in &own_files {
        if p.exists() {
            return Err(RecError(format!(
                "{} already exists; refusing to reuse a recording folder",
                p.display()
            )));
        }
    }
    // the audio files are created first, with `create_new`: nothing existing can be truncated, and a failure here has started nothing yet
    let (mut pcm_files, created) = create_pcm_files(&cfg.pcm_paths(), cfg.audio_write_limit_bytes)?;
    let started = Instant::now();
    let me = proc_job::ProcessIdentity::current();
    let live = feed.is_some();
    let source = match &feed {
        Some(f) => f.binding(),
        None => SourceBinding {
            pid: me.pid,
            created: me.start,
            hwnd: 1,
        },
    };
    let other_source = SourceBinding { hwnd: 2, ..source };
    let timeline_ms = |frame: u64| cfg.fps.frame_start_ns(frame) / 1_000_000;
    let mut session = Session::new(SessionPolicy {
        lost_grace_ms: cfg.lost_grace_ms,
    });
    // nothing was recorded yet: a failure of the next steps removes exactly the files this call has created (never a foreign file)
    let remove_created = |pcm: Vec<BufWriter<PcmSink>>| {
        drop(pcm);
        for q in &created {
            let _ = fs::remove_file(q);
        }
        let _ = fs::remove_file(cfg.manifest_path());
    };
    if let Err(e) = session.apply(Event::Arm(source), 0) {
        remove_created(pcm_files);
        return Err(RecError(e.to_string()));
    }

    let mut ledger = SegmentLedger::new(LedgerLimits {
        max_bytes: u64::MAX,
        max_duration_ms: u64::MAX,
    });
    let started_ledger = ledger.open_segment("seg-000000.mp4").and_then(|seg| {
        ledger
            .save_manifest(&cfg.manifest_path(), &cfg.session)
            .map(|()| seg)
    });
    let seg = match started_ledger {
        Ok(seg) => seg,
        Err(e) => {
            remove_created(pcm_files);
            return Err(e);
        }
    };

    let enc_cfg = EncoderConfig {
        ffmpeg: cfg.ffmpeg.clone(),
        width: cfg.width,
        height: cfg.height,
        fps: cfg.fps,
        video_kbps: cfg.video_kbps,
        kind: cfg.encoder,
        fragment_seconds: 1,
        out_part: cfg.part_path(),
        log: cfg.out_dir.join("encoder.log"),
    };
    let mut encoder = match VideoEncoder::start(&enc_cfg) {
        Ok(e) => e,
        Err(e) => {
            let _ = session.apply(Event::Fault(e.to_string()), 0);
            // nothing was recorded: remove what this call has just created (checked above not to exist before)
            remove_created(pcm_files);
            return Err(e);
        }
    };
    if cfg.encoder_stall_ms != 0 {
        encoder.set_stall_ms(cfg.encoder_stall_ms);
    }
    let _ = session.apply(Event::Started, 0);

    let policy = if cfg.paced {
        OverflowPolicy::DropOldest
    } else {
        OverflowPolicy::RejectNew
    };
    let queue: Arc<BoundedQueue<Frame>> = Arc::new(BoundedQueue::new(cfg.queue_capacity, policy));
    let stop = Arc::new(AtomicBool::new(false));
    // Real-time start-up: the encoder opens (hardware sessions take about a second) only when the first picture reaches it. The clock of the
    // simulated capture therefore starts only after the first picture was delivered AND the helper has written the header of the file;
    // otherwise the start-up delay would be paid in lost frames (found by the first measurement of Task 026: 34 frames of a 8 s recording).
    let encoder_ready = Arc::new(AtomicBool::new(!cfg.paced));
    // the number of output slots the recording is planned for: the cap, unless a live source ends it earlier
    let planned = Arc::new(AtomicU64::new(cfg.total_frames));
    let pool = BufferPool::new(cfg.queue_capacity + 4, cfg.width * cfg.height * 4);
    let (ctl_tx, ctl_rx) = mpsc::sync_channel::<Ctl>(64);

    // ---------------- producer: the simulated capture
    let producer = {
        let (queue, stop) = (Arc::clone(&queue), Arc::clone(&stop));
        let ready = Arc::clone(&encoder_ready);
        let cfg = cfg.clone();
        let (planned, pool) = (Arc::clone(&planned), Arc::clone(&pool));
        std::thread::spawn(move || -> ProducerOut {
            // the writer must never wait for a producer that is gone, even when it panics
            let _close_on_exit = CloseOnDrop(Arc::clone(&queue));
            if let Some(feed) = feed {
                return live_producer(feed, &cfg, &queue, &stop, &ready, &ctl_tx, &planned, pool);
            }
            let mut t0 = Instant::now();
            let mut warmed = !cfg.paced;
            let (mut offered, mut skipped) = (0u64, 0u64);
            let ms = |f: u64| cfg.fps.frame_start_ns(f) / 1_000_000;
            // important messages are never dropped; they wait for room unless the recorder has stopped
            let send_important = |msg: Ctl| {
                let mut msg = Some(msg);
                while let Some(m) = msg.take() {
                    match ctl_tx.try_send(m) {
                        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
                        Err(TrySendError::Full(back)) => {
                            if !stop.load(Ordering::Relaxed) {
                                msg = Some(back);
                                std::thread::sleep(Duration::from_millis(1));
                            }
                        }
                    }
                }
            };
            let mut last_tick_ms = 0u64;
            let mut refused_source_active = false;
            for idx in 0..cfg.total_frames {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if cfg.paced {
                    let due = Duration::from_nanos(cfg.fps.frame_start_ns(idx));
                    if let Some(wait) = due.checked_sub(t0.elapsed()) {
                        std::thread::sleep(wait);
                    }
                }
                if let Some(o) = cfg.outage {
                    let end = o.start_frame + o.frames;
                    if idx == o.start_frame {
                        send_important(Ctl::Lost(ms(idx)));
                    }
                    if idx == end {
                        match o.returns {
                            Some(ReturnKind::SameSource) => {
                                send_important(Ctl::Returned(source, ms(idx)))
                            }
                            Some(ReturnKind::OtherSource) => {
                                refused_source_active = true;
                                send_important(Ctl::Returned(other_source, ms(idx)));
                            }
                            None => {}
                        }
                    }
                    let in_outage = idx >= o.start_frame
                        && (idx < end || o.returns.is_none() || refused_source_active);
                    if in_outage {
                        // nothing is recorded: not from the lost source (it is gone) and never from a different one
                        skipped += 1;
                        let t = ms(idx);
                        if t >= last_tick_ms + 100 {
                            last_tick_ms = t;
                            let _ = ctl_tx.try_send(Ctl::Tick(t)); // ticks are idempotent: losing one is harmless
                        }
                        continue;
                    }
                }
                if cfg.skip_frames.contains(&idx) {
                    skipped += 1;
                    continue;
                }
                let mut data = vec![0u8; cfg.width * cfg.height * 4];
                synthetic::fill_bgra(&mut data, cfg.width, cfg.height, idx as u32);
                let mut frame = Frame { index: idx, data };
                loop {
                    match queue.push(frame) {
                        PushResult::Accepted | PushResult::Evicted(_) => {
                            offered += 1;
                            if !warmed {
                                // wait for the helper to open its output, then start the clock as if this picture had just been due
                                while !ready.load(Ordering::Relaxed)
                                    && !stop.load(Ordering::Relaxed)
                                {
                                    std::thread::sleep(Duration::from_millis(1));
                                }
                                let due = Duration::from_nanos(cfg.fps.frame_start_ns(idx));
                                t0 = Instant::now().checked_sub(due).unwrap_or_else(Instant::now);
                                warmed = true;
                            }
                            break;
                        }
                        PushResult::Rejected(back) => {
                            // functional (unpaced) mode: wait for room instead of dropping
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            frame = back;
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        PushResult::Closed(_) => break,
                    }
                }
            }
            // a last position of the timeline, so that a source that never came back is judged against the grace period
            // even when periodic ticks were not delivered
            if cfg.outage.is_some() {
                send_important(Ctl::Tick(ms(cfg.total_frames)));
            }
            queue.close();
            ProducerOut {
                offered,
                skipped,
                ..ProducerOut::default()
            }
        })
    };

    // ---------------- writer: fixed-rate gap filling, audio on the same timeline
    let tones: Vec<ToneTrack> = (0..cfg.audio_tracks)
        .map(|i| ToneTrack::for_track(i, cfg.sample_rate))
        .collect();
    let mut audio_pos = 0u64;
    let mut chunk = Vec::new();
    let mut written = 0u64;
    let mut duplicated = 0u64;
    let mut last: Option<Vec<u8>> = None;
    let mut fault: Option<String> = None;
    let mut crashed = false;
    // set when a write failed because the volume is full: the recording then stops with `StopReason::DiskExhausted` (never retried)
    let disk_full = std::cell::Cell::new(false);
    let audio_error = |track: usize, e: std::io::Error| -> RecError {
        let full = is_disk_full(&e);
        if full {
            disk_full.set(true);
        }
        RecError(format!(
            "{}writing audio track {track} failed: {e}",
            if full { "disk full: " } else { "" }
        ))
    };

    let mut write_one = |data: &[u8],
                         encoder: &mut VideoEncoder,
                         written: &mut u64,
                         audio_pos: &mut u64|
     -> Result<(), RecError> {
        encoder.write_frame(data)?;
        *written += 1;
        // audio for exactly this frame interval of the timeline
        let end = (u128::from(cfg.fps.frame_start_ns(*written)) * u128::from(cfg.sample_rate)
            / 1_000_000_000) as u64;
        for (i, (t, f)) in tones.iter().zip(pcm_files.iter_mut()).enumerate() {
            chunk.clear();
            t.render_into(*audio_pos, end, &mut chunk);
            f.write_all(&chunk).map_err(|e| audio_error(i, e))?;
        }
        *audio_pos = end;
        if (*written).is_multiple_of(u64::from(cfg.fps.nominal())) {
            for (i, f) in pcm_files.iter_mut().enumerate() {
                f.flush().map_err(|e| audio_error(i, e))?;
            }
        }
        Ok(())
    };

    // writes one picture, first filling any gap before it with the previous picture
    macro_rules! write_with_gap_fill {
        ($frame:expr) => {{
            let frame: Frame = $frame;
            let mut result: Result<(), RecError> = Ok(());
            if frame.index >= written {
                while written < frame.index {
                    let fill = last.as_deref().unwrap_or(&frame.data);
                    if let Err(e) = write_one(fill, &mut encoder, &mut written, &mut audio_pos) {
                        result = Err(e);
                        break;
                    }
                    duplicated += 1;
                }
                if result.is_ok() {
                    result = write_one(&frame.data, &mut encoder, &mut written, &mut audio_pos);
                    // the picture before this one is no longer needed for gap filling: its buffer goes back to the source (live sources only)
                    if let Some(old) = last.replace(frame.data)
                        && live
                    {
                        pool.put(old);
                    }
                }
            }
            result
        }};
    }

    let mut lost_ms: Option<u64> = None;
    let mut helper_killed = false;

    // the source did not come back in time: no more pictures are accepted, and of those already queued only the ones
    // from BEFORE the loss are written (what the source produced later is not part of this recording)
    macro_rules! finish_after_loss {
        ($first:expr) => {{
            stop.store(true, Ordering::Relaxed);
            queue.close();
            let mut next: Option<Frame> = $first;
            loop {
                let f = match next.take() {
                    Some(f) => f,
                    None => match queue.pop_timeout(Duration::ZERO) {
                        PopResult::Item(f) => f,
                        _ => break,
                    },
                };
                if belongs_to_recording(lost_ms, timeline_ms(f.index)) {
                    if let Err(e) = write_with_gap_fill!(f) {
                        fault = Some(e.to_string());
                        break;
                    }
                }
            }
        }};
    }

    if cfg.hold_writer_until_source_done {
        while !producer.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    'outer: loop {
        if !encoder_ready.load(Ordering::Relaxed) {
            if fs::metadata(cfg.part_path()).is_ok_and(|m| m.len() > 0) {
                encoder_ready.store(true, Ordering::Relaxed);
            } else if started.elapsed() > Duration::from_secs(20) {
                fault = Some("the encoder helper did not open its output within 20 s".into());
                break 'outer;
            }
        }
        while let Ok(c) = ctl_rx.try_recv() {
            apply_ctl(&mut session, &mut lost_ms, c);
        }
        if matches!(session.state(), State::Stopping(_)) {
            finish_after_loss!(None);
            break 'outer;
        }
        let wait = if encoder_ready.load(Ordering::Relaxed) {
            50
        } else {
            3
        };
        match queue.pop_timeout(Duration::from_millis(wait)) {
            PopResult::Item(frame) => {
                // everything the source said before it pushed this picture is already in the channel
                while let Ok(c) = ctl_rx.try_recv() {
                    apply_ctl(&mut session, &mut lost_ms, c);
                }
                if matches!(session.state(), State::Stopping(_)) {
                    finish_after_loss!(Some(frame));
                    break 'outer;
                }
                if let Err(e) = write_with_gap_fill!(frame) {
                    fault = Some(e.to_string());
                    break 'outer;
                }
                if !helper_killed && cfg.helper_dies_after_frames.is_some_and(|n| written >= n) {
                    helper_killed = true;
                    encoder.terminate_helper();
                }
                if cfg.crash_after_frames.is_some_and(|n| written >= n) {
                    crashed = true;
                    break 'outer;
                }
            }
            PopResult::Timeout => {
                if !encoder.is_running() {
                    fault = Some("the encoder helper exited while recording".into());
                    break;
                }
            }
            PopResult::Closed => {
                // the producer is done; control messages sent just before it finished are still applied
                while let Ok(c) = ctl_rx.try_recv() {
                    apply_ctl(&mut session, &mut lost_ms, c);
                }
                break;
            }
        }
    }
    // the tail: frames the source never produced at the end of the recording (only while the source was healthy)
    if fault.is_none() && !crashed && session.state() == State::Recording {
        while written < planned.load(Ordering::Relaxed) {
            let Some(fill) = last.as_deref() else { break };
            if let Err(e) = write_one(fill, &mut encoder, &mut written, &mut audio_pos) {
                fault = Some(e.to_string());
                break;
            }
            duplicated += 1;
        }
    }
    stop.store(true, Ordering::Relaxed);
    queue.close();
    drop(ctl_rx);
    let produced = match producer.join() {
        Ok(v) => v,
        Err(_) => {
            fault.get_or_insert_with(|| "the capture thread panicked".into());
            ProducerOut::default()
        }
    };
    if let Some(why) = &produced.error {
        fault.get_or_insert_with(|| why.clone());
    }
    let (offered, skipped) = (produced.offered, produced.skipped);
    let qstats = queue.stats();
    for (i, f) in pcm_files.iter_mut().enumerate() {
        if let Err(e) = f.flush() {
            let err = audio_error(i, e);
            fault.get_or_insert(err.0);
        }
    }
    drop(pcm_files);

    let mut report = SyntheticReport {
        frames_expected: cfg.total_frames,
        frames_offered: offered,
        frames_skipped: skipped,
        // only the real-time policy drops; in the unpaced mode a refused push is retried, not lost
        frames_dropped_in_queue: if cfg.paced { qstats.dropped } else { 0 },
        frames_duplicated: duplicated,
        frames_written: written,
        audio_samples_per_track: audio_pos,
        queue: qstats,
        encoder_exit: None,
        encoder_terminated: false,
        mux_exit: None,
        finalized: false,
        crashed,
        fault: fault.clone(),
        final_bytes: 0,
        wall_ms: 0,
        final_state: session.state(),
        stop_reason: None,
        source_stats: session.source_stats(),
        log_tail: String::new(),
        frames_superseded: produced.superseded,
        warmup_discarded: produced.warmup_discarded,
        arm_ms: produced.arm_ms,
        feed: produced.feed,
        frames_planned: planned.load(Ordering::Relaxed),
    };

    if crashed {
        // a simulated crash: kill the helper, leave the files and the manifest exactly as they are
        encoder.kill();
        report.wall_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        return Ok(report);
    }

    // ---------------- orderly stop
    let end_ms = timeline_ms(written);
    // the helper is closed first: its log may say that it could not write because the volume is full
    let out = encoder.finish(Duration::from_secs(60));
    report.encoder_exit = out.exit_code;
    report.encoder_terminated = out.terminated;
    report.log_tail = out.log_tail;
    if let Some(why) = fault.clone()
        && !disk_full.get()
        && log_says_disk_full(&report.log_tail)
    {
        disk_full.set(true);
        let msg = format!("disk full: the encoder helper could not write ({why})");
        report.fault = Some(msg.clone());
        fault = Some(msg);
    }
    if disk_full.get() {
        let _ = session.apply(Event::DiskExhausted, end_ms);
    } else if let Some(why) = &fault {
        let _ = session.apply(Event::Fault(why.clone()), end_ms);
    } else {
        let _ = session.apply(Event::StopRequested, end_ms);
    }
    if let State::Stopping(r) = session.state() {
        report.stop_reason = Some(r);
    }
    let _ = session.apply(Event::EncoderDrained, end_ms);
    if report.encoder_exit != Some(0) && report.fault.is_none() {
        report.fault = Some(format!(
            "the encoder helper ended with {:?}",
            report.encoder_exit
        ));
    }

    if report.encoder_exit == Some(0) && cfg.part_path().exists() {
        // an error here (the remux could not even run, or the manifest could not be written) is NOT returned early: the report, the state machine
        // and the intermediates stay consistent, and nothing is called finished
        let mux = mux_segment(&MuxSpec {
            ffmpeg: &cfg.ffmpeg,
            part: &cfg.part_path(),
            pcm_tracks: &cfg.pcm_paths(),
            sample_rate: cfg.sample_rate,
            out: &cfg.final_path(),
            trim_to_shortest: false,
            log: &cfg.out_dir.join("mux.log"),
            timeout: Duration::from_secs(120),
        });
        match mux {
            Err(e) => {
                let full = log_says_disk_full(&e.0);
                report.fault.get_or_insert_with(|| {
                    format!(
                        "{}the remux could not run: {e}",
                        if full { "disk full: " } else { "" }
                    )
                });
            }
            Ok(mux) => {
                report.mux_exit = mux.exit_code;
                if mux.exit_code == Some(0) && cfg.final_path().exists() {
                    report.final_bytes =
                        fs::metadata(cfg.final_path()).map(|m| m.len()).unwrap_or(0);
                    // the intermediates of THIS recording are removed only after the finished file exists
                    if report.final_bytes > 0 {
                        // the manifest is closed first: a crash between the steps leaves a finished file that the manifest knows about
                        // (and intermediates that are merely redundant), never a manifest that still calls a finished file unfinished
                        let closed = ledger
                            .close_segment(seg, report.final_bytes, end_ms)
                            .and_then(|()| {
                                ledger.save_manifest(&cfg.manifest_path(), &cfg.session)
                            });
                        match closed {
                            Ok(()) => {
                                let _ = fs::remove_file(cfg.part_path());
                                for p in cfg.pcm_paths() {
                                    let _ = fs::remove_file(p);
                                }
                                report.finalized = true;
                            }
                            Err(e) => {
                                // the finished file exists, but the manifest still calls the segment open: the intermediates are kept
                                report.fault.get_or_insert_with(|| {
                                    format!("the manifest could not be closed: {e}")
                                });
                            }
                        }
                    } else {
                        report.fault.get_or_insert_with(|| {
                            "the finished file is empty or unreadable".to_string()
                        });
                    }
                } else {
                    let full = log_says_disk_full(&mux.log_tail);
                    report.fault.get_or_insert_with(|| {
                        format!(
                            "{}remux ended with {:?}: {}",
                            if full { "disk full: " } else { "" },
                            mux.exit_code,
                            mux.log_tail
                        )
                    });
                }
            }
        }
    }
    let _ = session.apply(
        if report.finalized {
            Event::Finalized
        } else {
            Event::Fault(
                report
                    .fault
                    .clone()
                    .unwrap_or_else(|| "not finalised".into()),
            )
        },
        end_ms,
    );
    report.final_state = session.state();
    report.source_stats = session.source_stats();
    report.wall_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(report)
}

/// What the producer thread hands back when it ends.
#[derive(Default)]
struct ProducerOut {
    offered: u64,
    skipped: u64,
    superseded: u64,
    warmup_discarded: u64,
    arm_ms: u64,
    feed: FeedStats,
    error: Option<String>,
}

/// Important messages are never dropped; they wait for room unless the recorder has stopped.
fn send_important(ctl_tx: &mpsc::SyncSender<Ctl>, stop: &AtomicBool, msg: Ctl) {
    let mut msg = Some(msg);
    while let Some(m) = msg.take() {
        match ctl_tx.try_send(m) {
            Ok(()) | Err(TrySendError::Disconnected(_)) => {}
            Err(TrySendError::Full(back)) => {
                if !stop.load(Ordering::Relaxed) {
                    msg = Some(back);
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }
}

/// The producer of a live source: it acts as the CFR clock. The first picture is slot 0 and is handed to the encoder at once (the helper opens when it
/// receives it); the clock starts when the helper is ready. From then on, at every slot boundary the NEWEST picture received since the previous boundary
/// is queued as that slot (older ones of the same slot are counted as superseded); a slot without a new picture queues nothing and the writer fills it
/// with a repeat. Loss and return of the source are reported to the session as they come, never interpreted here.
#[allow(clippy::too_many_arguments)]
fn live_producer(
    mut feed: Box<dyn FrameFeed>,
    cfg: &SyntheticConfig,
    queue: &Arc<BoundedQueue<Frame>>,
    stop: &AtomicBool,
    ready: &AtomicBool,
    ctl_tx: &mpsc::SyncSender<Ctl>,
    planned: &AtomicU64,
    pool: Arc<BufferPool>,
) -> ProducerOut {
    let mut out = ProducerOut::default();
    let ms = |f: u64| cfg.fps.frame_start_ns(f) / 1_000_000;
    let begun = Instant::now();
    let finish = |mut out: ProducerOut, feed: &dyn FrameFeed| {
        out.feed = feed.stats();
        queue.close();
        out
    };
    if let Err(e) = feed.begin(Arc::clone(&pool)) {
        out.error = Some(format!("the capture could not start: {e}"));
        planned.store(0, Ordering::Relaxed);
        return finish(out, feed.as_ref());
    }
    // What the source reports before the clock runs (while the first picture is awaited, the encoder opens and the phase is found) is NOT dropped: it is
    // forwarded to the session as soon as the timeline exists (None = source lost, Some(b) = a source with binding b is visible). Bounded: only the last 32 count.
    let mut early: Vec<Option<crate::session::SourceBinding>> = Vec::new();
    let note = |early: &mut Vec<Option<crate::session::SourceBinding>>, e: Option<_>| {
        if early.len() >= 32 {
            early.remove(0);
        }
        early.push(e);
    };
    // slot 0: the first picture that arrives
    let first = loop {
        if stop.load(Ordering::Relaxed) {
            return finish(out, feed.as_ref());
        }
        match feed.next(Duration::from_millis(20)) {
            FeedEvent::Picture { data, .. } => break data,
            FeedEvent::End => {
                planned.store(0, Ordering::Relaxed);
                return finish(out, feed.as_ref());
            }
            ev @ (FeedEvent::Idle | FeedEvent::Lost | FeedEvent::Returned(_)) => {
                match ev {
                    FeedEvent::Lost => note(&mut early, None),
                    FeedEvent::Returned(b) => note(&mut early, Some(b)),
                    _ => {}
                }
                if begun.elapsed() > Duration::from_secs(15) {
                    out.error = Some("the source delivered no picture within 15 s".into());
                    planned.store(0, Ordering::Relaxed);
                    return finish(out, feed.as_ref());
                }
            }
        }
    };
    match queue.push(Frame {
        index: 0,
        data: first,
    }) {
        PushResult::Accepted => out.offered += 1,
        PushResult::Evicted(old) => {
            out.offered += 1;
            pool.put(old.data);
        }
        PushResult::Rejected(_) | PushResult::Closed(_) => return finish(out, feed.as_ref()),
    }
    // the clock starts when the helper has opened its output; what the source delivered meanwhile is not part of the recording (counted)
    while !ready.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(1));
    }
    if stop.load(Ordering::Relaxed) {
        return finish(out, feed.as_ref());
    }
    let mut t0 = Instant::now();
    out.arm_ms = u64::try_from(begun.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut ended = false;
    let mut slots = Slots::default();
    loop {
        match feed.next(Duration::ZERO) {
            FeedEvent::Picture { data, .. } => {
                pool.put(data);
                out.warmup_discarded += 1;
            }
            FeedEvent::End => {
                ended = true;
                break;
            }
            FeedEvent::Idle => break,
            FeedEvent::Lost => note(&mut early, None),
            FeedEvent::Returned(b) => note(&mut early, Some(b)),
        }
    }
    // Phase alignment: the slot boundaries are placed where the source's pictures leave the most room: the boundary phase is the middle of the LARGEST
    // empty arc of the arrival phases (modulo the slot length) of the first few pictures. A source that runs at the output rate then keeps its pictures in
    // their own slots in spite of the jitter of the capture path (otherwise a picture flips to the neighbouring slot: one slot is repeated and one picture
    // is lost). A window shown through a compositor delivers a duplicate of a picture some milliseconds after it; aligning to ONE arrival could put the
    // boundary right where the next new picture arrives (observed: no loss in one run, 19 % in the next). It cannot fix a clock drift between the source
    // and the output; that stays a counted repeat.
    let dt_ns = cfg.fps.frame_start_ns(1).max(1);
    let mut aligned: Vec<(Vec<u8>, Option<Instant>, Instant)> = Vec::new();
    if !ended {
        let waited = Instant::now();
        while waited.elapsed() < Duration::from_millis(500) && !stop.load(Ordering::Relaxed) {
            if aligned.len() >= ALIGN_PICTURES
                || aligned
                    .first()
                    .is_some_and(|(_, _, a)| a.elapsed() > Duration::from_millis(300))
            {
                break;
            }
            match feed.next(Duration::from_millis(5)) {
                FeedEvent::Picture { data, at } => {
                    let arrived = at.unwrap_or_else(Instant::now);
                    aligned.push((data, at, arrived));
                }
                FeedEvent::End => {
                    ended = true;
                    break;
                }
                FeedEvent::Lost => note(&mut early, None),
                FeedEvent::Returned(b) => note(&mut early, Some(b)),
                FeedEvent::Idle => {}
            }
        }
    }
    if let Some(&(_, _, first_at)) = aligned.first() {
        let phases: Vec<u64> = aligned
            .iter()
            .map(|(_, _, a)| {
                u64::try_from(a.saturating_duration_since(first_at).as_nanos() % u128::from(dt_ns))
                    .unwrap_or(0)
            })
            .collect();
        let theta = i128::from(boundary_phase_ns(&phases, dt_ns));
        // the boundary grid theta + m * dt (relative to the first arrival), shifted so that the open slot contains "now"
        let elapsed = i128::try_from(first_at.elapsed().as_nanos()).unwrap_or(0);
        let m = (elapsed - theta).div_euclid(i128::from(dt_ns));
        let off = theta + m * i128::from(dt_ns);
        t0 = if off >= 0 {
            first_at + Duration::from_nanos(u64::try_from(off).unwrap_or(0))
        } else {
            first_at
                .checked_sub(Duration::from_nanos(u64::try_from(-off).unwrap_or(0)))
                .unwrap_or(first_at)
        };
        let first_deadline = t0 + Duration::from_nanos(dt_ns);
        for (data, at, _) in aligned {
            slots.offer(data, at, first_deadline, &pool, &mut out.superseded);
        }
    }
    let total = cfg.total_frames;
    let mut k = 1u64;
    let mut ever_lost = false;
    let mut last_tick_ms = 0u64;
    // the loss (or return) that happened before the clock ran belongs to the first slot after it; a loss starts the ticks that expire the grace period
    for e in early {
        match e {
            None => {
                ever_lost = true;
                send_important(ctl_tx, stop, Ctl::Lost(ms(1)));
            }
            Some(b) => send_important(ctl_tx, stop, Ctl::Returned(b, ms(1))),
        }
    }
    while k < total && !ended {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let deadline = t0 + Duration::from_nanos(cfg.fps.frame_start_ns(k));
        slots.rebalance(deadline, &pool, &mut out.superseded);
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            match feed.next((deadline - now).min(Duration::from_millis(5))) {
                FeedEvent::Picture { data, at } => {
                    slots.offer(data, at, deadline, &pool, &mut out.superseded);
                }
                FeedEvent::Lost => {
                    ever_lost = true;
                    send_important(ctl_tx, stop, Ctl::Lost(ms(k)));
                }
                FeedEvent::Returned(b) => send_important(ctl_tx, stop, Ctl::Returned(b, ms(k))),
                FeedEvent::Idle => {}
                FeedEvent::End => {
                    ended = true;
                    break;
                }
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
        }
        // The thread may have woken up after the deadline: whatever the source already holds is offered first, so that the STAMPS (not the moment this
        // thread got to look) decide which slot a picture belongs to. Bounded: the source holds only a few pictures.
        if !ended && !stop.load(Ordering::Relaxed) {
            for _ in 0..16 {
                match feed.next(Duration::ZERO) {
                    FeedEvent::Picture { data, at } => {
                        slots.offer(data, at, deadline, &pool, &mut out.superseded);
                    }
                    FeedEvent::Lost => {
                        ever_lost = true;
                        send_important(ctl_tx, stop, Ctl::Lost(ms(k)));
                    }
                    FeedEvent::Returned(b) => {
                        send_important(ctl_tx, stop, Ctl::Returned(b, ms(k)));
                    }
                    FeedEvent::Idle => break,
                    FeedEvent::End => {
                        ended = true;
                        break;
                    }
                }
            }
        }
        if ended || stop.load(Ordering::Relaxed) {
            break;
        }
        match slots.close_slot() {
            Some(data) => match queue.push(Frame { index: k, data }) {
                PushResult::Accepted => out.offered += 1,
                PushResult::Evicted(old) => {
                    out.offered += 1;
                    pool.put(old.data);
                }
                PushResult::Rejected(back) => pool.put(back.data),
                PushResult::Closed(back) => {
                    pool.put(back.data);
                    break;
                }
            },
            None => out.skipped += 1,
        }
        let t = ms(k);
        if ever_lost && t >= last_tick_ms + 100 {
            last_tick_ms = t;
            let _ = ctl_tx.try_send(Ctl::Tick(t)); // ticks are idempotent: losing one is harmless
        }
        k += 1;
    }
    if ended {
        planned.store(k, Ordering::Relaxed);
    }
    if ever_lost {
        send_important(ctl_tx, stop, Ctl::Tick(ms(k)));
    }
    finish(out, feed.as_ref())
}

/// How many pictures the phase alignment looks at.
const ALIGN_PICTURES: usize = 8;

/// The phase (nanoseconds after the first arrival, modulo `dt_ns`) at which the slot boundaries are placed: the middle of the largest empty arc between
/// the arrival phases on the circle of length `dt_ns`. One arrival (or none) gives the opposite side of the circle (the arrival in the middle of a slot).
fn boundary_phase_ns(phases: &[u64], dt_ns: u64) -> u64 {
    let mut p: Vec<u64> = phases.iter().map(|x| x % dt_ns).collect();
    p.sort_unstable();
    p.dedup();
    let Some(&first) = p.first() else {
        return dt_ns / 2;
    };
    let (mut best_start, mut best_len) = (first, 0u64);
    for (i, &start) in p.iter().enumerate() {
        let next = p.get(i + 1).copied().unwrap_or(first + dt_ns);
        let len = next - start;
        if len > best_len {
            best_len = len;
            best_start = start;
        }
    }
    (best_start + best_len / 2) % dt_ns
}
/// The candidates of the recorder's time slots (live sources). A picture belongs to the slot in which the capture produced it (`at`), NOT to the slot in
/// which the recorder's thread happened to receive it: a late wake-up or a GPU copy must not move a picture into the neighbouring slot (one repeated
/// slot and one lost picture). Pictures without a stamp belong to the slot that is open when they are received.
#[derive(Default)]
struct Slots {
    /// the newest picture of the open slot
    pending: Option<(Vec<u8>, Option<Instant>)>,
    /// the newest picture that was produced after the open slot ended
    ahead: Option<(Vec<u8>, Option<Instant>)>,
}

impl Slots {
    /// A picture received while the slot that ends at `deadline` is open.
    fn offer(
        &mut self,
        data: Vec<u8>,
        at: Option<Instant>,
        deadline: Instant,
        pool: &BufferPool,
        superseded: &mut u64,
    ) {
        let later = at.is_some_and(|t| t >= deadline);
        let place = if later {
            &mut self.ahead
        } else {
            &mut self.pending
        };
        if let Some((old, _)) = place.replace((data, at)) {
            pool.put(old);
            *superseded += 1;
        }
    }

    /// Called when a slot opens: a candidate that was produced after this slot ends is moved out of its way.
    fn rebalance(&mut self, deadline: Instant, pool: &BufferPool, superseded: &mut u64) {
        if let Some((data, at)) = self
            .pending
            .take_if(|(_, at)| at.is_some_and(|t| t >= deadline))
            && let Some((old, _)) = self.ahead.replace((data, at))
        {
            pool.put(old);
            *superseded += 1;
        }
    }

    /// The slot ends: its picture, and what was produced for the next slot becomes the next candidate.
    fn close_slot(&mut self) -> Option<Vec<u8>> {
        let chosen = self.pending.take().map(|(d, _)| d);
        self.pending = self.ahead.take();
        chosen
    }
}

/// Rebuilds a playable MP4 from the files a crashed recording left in `dir` (the `.part` file and the raw audio tracks that exist).
/// Writes a NEW file `recovered.mp4` and never overwrites; the `.part` and `.pcm` files stay.
pub fn recover_dir(
    ffmpeg: &Path,
    dir: &Path,
    audio_tracks: u32,
    sample_rate: u32,
) -> Result<(PathBuf, Option<i32>), RecError> {
    let out = dir.join("recovered.mp4");
    let part = dir.join("seg-000000.mp4.part");
    let pcm = pcm_paths(dir, audio_tracks);
    if let Some(missing) = pcm.iter().find(|p| !p.exists()) {
        // silently renumbering the tracks would put the wrong audio on the wrong track
        return Err(RecError(format!(
            "the audio track file {} is missing; refusing to recover with fewer tracks than requested",
            missing.display()
        )));
    }
    let o = mux_segment(&MuxSpec {
        ffmpeg,
        part: &part,
        pcm_tracks: &pcm,
        sample_rate,
        out: &out,
        trim_to_shortest: true,
        log: &dir.join("recover.log"),
        timeout: Duration::from_secs(120),
    })?;
    Ok((out, o.exit_code))
}

/// [`recover_dir`] for the folder of a configuration.
pub fn recover_segment(
    cfg: &SyntheticConfig,
    dir: &Path,
) -> Result<(PathBuf, Option<i32>), RecError> {
    recover_dir(&cfg.ffmpeg, dir, cfg.audio_tracks, cfg.sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> SyntheticConfig {
        SyntheticConfig {
            ffmpeg: PathBuf::from("ffmpeg.exe"),
            out_dir: std::env::temp_dir().join("mf-pipe-unit"),
            session: "s".into(),
            width: 640,
            height: 360,
            fps: Fps::new(30, 1).unwrap_or_else(|_| unreachable!()),
            total_frames: 30,
            video_kbps: 2000,
            encoder: VideoEncoderKind::OpenH264,
            audio_tracks: 1,
            sample_rate: 48_000,
            paced: false,
            queue_capacity: 4,
            skip_frames: vec![],
            outage: None,
            lost_grace_ms: 1000,
            crash_after_frames: None,
            helper_dies_after_frames: None,
            encoder_stall_ms: 0,
            audio_write_limit_bytes: None,
            hold_writer_until_source_done: false,
        }
    }

    #[test]
    fn a_full_volume_is_recognised_from_the_error_and_from_the_helper_log() {
        assert!(is_disk_full(&std::io::Error::from(
            std::io::ErrorKind::StorageFull
        )));
        assert!(is_disk_full(&std::io::Error::from_raw_os_error(112)));
        assert!(is_disk_full(&std::io::Error::from_raw_os_error(39)));
        assert!(!is_disk_full(&std::io::Error::from_raw_os_error(5))); // access denied is not a full disk
        assert!(!is_disk_full(&std::io::Error::from(
            std::io::ErrorKind::BrokenPipe
        )));
        assert!(log_says_disk_full(
            "av_interleaved_write_frame(): No space left on device"
        ));
        assert!(log_says_disk_full("There is NOT ENOUGH SPACE ON THE DISK."));
        assert!(!log_says_disk_full("Conversion failed!"));
    }

    #[test]
    fn a_limited_audio_file_stops_at_its_limit_and_never_retries_silently() {
        let dir = std::env::temp_dir().join(format!("mf-pcmsink-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let path = dir.join("a0.pcm");
        let mut sink = PcmSink {
            file: File::create(&path).unwrap_or_else(|e| panic!("{e}")),
            remaining: Some(10),
        };
        // a partial write first (like a volume with a few bytes left), then an error on every call
        assert_eq!(sink.write(&[7u8; 25]).unwrap_or(0), 10);
        for _ in 0..3 {
            let e = sink.write(&[7u8; 1]).err();
            assert!(e.as_ref().is_some_and(is_disk_full), "{e:?}");
        }
        drop(sink);
        assert_eq!(std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0), 10);
        let _ = std::fs::remove_file(&path); // the test's own file in its own temp folder
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_failed_creation_removes_only_the_files_it_created_itself() {
        let dir = std::env::temp_dir().join(format!("mf-pcmcreate-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let paths = pcm_paths(&dir, 3);
        // a1 and a2 belong to somebody else (they appeared after any earlier check); a0 is free
        for p in &paths[1..] {
            std::fs::write(p, b"precious").unwrap_or_else(|e| panic!("{e}"));
        }
        assert!(create_pcm_files(&paths, None).is_err());
        assert!(!paths[0].exists(), "the file it created itself is removed");
        for p in &paths[1..] {
            assert_eq!(std::fs::read(p).unwrap_or_default(), b"precious");
        }
        // the first one is foreign: nothing is created and NOTHING of the others is removed (the earlier code deleted every other path)
        let _ = std::fs::remove_file(&paths[2]); // the test's own files in its own temp folder
        std::fs::write(&paths[0], b"precious").unwrap_or_else(|e| panic!("{e}"));
        assert!(create_pcm_files(&paths, None).is_err());
        assert_eq!(std::fs::read(&paths[0]).unwrap_or_default(), b"precious");
        assert_eq!(std::fs::read(&paths[1]).unwrap_or_default(), b"precious");
        assert!(!paths[2].exists());
        for p in &paths {
            let _ = std::fs::remove_file(p);
        }
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn pictures_from_after_the_loss_are_never_part_of_the_recording() {
        assert!(belongs_to_recording(None, 5_000), "no loss: everything is");
        assert!(belongs_to_recording(Some(1_000), 999));
        assert!(
            !belongs_to_recording(Some(1_000), 1_000),
            "at the loss itself: no"
        );
        assert!(!belongs_to_recording(Some(1_000), 3_000));
    }

    #[test]
    fn configuration_is_validated_before_anything_is_created() {
        let mut c = base();
        c.width = 320;
        assert!(c.validate().is_err());
        let mut c = base();
        c.total_frames = 0;
        assert!(c.validate().is_err());
        let mut c = base();
        c.sample_rate = 10;
        assert!(c.validate().is_err());
        let mut c = base();
        c.session = "../x".into();
        assert!(c.validate().is_err());
        let mut c = base();
        c.queue_capacity = 0;
        assert!(c.validate().is_err());
        for bad in [
            Outage {
                start_frame: 0,
                frames: 5,
                returns: None,
            },
            Outage {
                start_frame: 5,
                frames: 0,
                returns: None,
            },
            Outage {
                start_frame: 30,
                frames: 5,
                returns: None,
            },
        ] {
            let mut c = base();
            c.outage = Some(bad);
            assert!(c.validate().is_err(), "{bad:?}");
        }
        // the test hook that makes the writer wait for the source can deadlock unless the queue holds the whole (short, unpaced) recording
        let mut c = base();
        c.hold_writer_until_source_done = true;
        assert!(c.validate().is_err(), "queue smaller than the recording");
        c.queue_capacity = 30;
        assert!(c.validate().is_ok());
        c.paced = true;
        assert!(c.validate().is_err(), "paced");
        c.paced = false;
        c.total_frames = 300; // 10 s of timeline: the control channel could fill up
        c.queue_capacity = 300;
        assert!(c.validate().is_err(), "too long");
        assert!(base().validate().is_ok());
        // an invalid configuration must not create the folder
        let mut c = base();
        c.out_dir = std::env::temp_dir().join(format!("mf-pipe-never-{}", std::process::id()));
        c.width = 100;
        assert!(run_synthetic(&c).is_err());
        assert!(!c.out_dir.exists());
    }

    fn pic(tag: u8) -> Vec<u8> {
        vec![tag; 4]
    }

    #[test]
    fn a_stamped_picture_belongs_to_the_slot_it_was_produced_in_not_the_slot_it_was_received_in() {
        let pool = BufferPool::new(4, 4);
        let t0 = Instant::now();
        let (slot1_end, slot2_end) = (
            t0 + Duration::from_millis(33),
            t0 + Duration::from_millis(66),
        );
        let mut sup = 0u64;
        let mut s = Slots::default();
        s.rebalance(slot1_end, &pool, &mut sup);
        // received while slot 1 is open, but produced inside slot 2 (the recorder's thread was late closing slot 1)
        s.offer(
            pic(2),
            Some(t0 + Duration::from_millis(40)),
            slot1_end,
            &pool,
            &mut sup,
        );
        s.offer(
            pic(1),
            Some(t0 + Duration::from_millis(20)),
            slot1_end,
            &pool,
            &mut sup,
        );
        assert_eq!(s.close_slot(), Some(pic(1)), "slot 1 gets ITS picture");
        s.rebalance(slot2_end, &pool, &mut sup);
        assert_eq!(
            s.close_slot(),
            Some(pic(2)),
            "slot 2 gets the picture produced in it"
        );
        assert_eq!(sup, 0, "nothing was replaced");
    }

    #[test]
    fn the_newest_picture_of_a_slot_wins_and_a_picture_for_a_later_slot_waits() {
        let pool = BufferPool::new(4, 4);
        let t0 = Instant::now();
        let end1 = t0 + Duration::from_millis(33);
        let end2 = t0 + Duration::from_millis(66);
        let mut sup = 0u64;
        let mut s = Slots::default();
        s.rebalance(end1, &pool, &mut sup);
        s.offer(
            pic(1),
            Some(t0 + Duration::from_millis(5)),
            end1,
            &pool,
            &mut sup,
        );
        s.offer(
            pic(2),
            Some(t0 + Duration::from_millis(25)),
            end1,
            &pool,
            &mut sup,
        );
        assert_eq!(
            sup, 1,
            "the older picture of the slot was replaced and counted"
        );
        // produced even later than slot 2: it must not be taken for slot 2
        s.offer(
            pic(9),
            Some(t0 + Duration::from_millis(70)),
            end1,
            &pool,
            &mut sup,
        );
        assert_eq!(s.close_slot(), Some(pic(2)));
        s.rebalance(end2, &pool, &mut sup);
        assert_eq!(s.close_slot(), None, "a picture of slot 3 is not slot 2's");
        s.rebalance(t0 + Duration::from_millis(99), &pool, &mut sup);
        assert_eq!(s.close_slot(), Some(pic(9)));
    }

    #[test]
    fn the_boundary_goes_into_the_largest_gap_between_arrivals() {
        let dt = 33_333_333u64;
        // a single arrival: the boundary half a slot later (the arrival is in the middle of a slot)
        assert_eq!(boundary_phase_ns(&[0], dt), dt / 2);
        assert_eq!(boundary_phase_ns(&[], dt), dt / 2);
        // a picture and its compositor duplicate 10 ms later: both must end up in one slot, the boundary in the 23 ms gap after the duplicate
        let b = boundary_phase_ns(&[0, 10_000_000, 0, 10_000_000], dt);
        assert!(b > 10_000_000 && b < dt, "{b}");
        assert_eq!(b, 10_000_000 + (dt - 10_000_000) / 2);
        // a duplicate 25 ms later: the largest gap is between the picture and its duplicate; the boundary falls there (one new picture per slot either way)
        let b = boundary_phase_ns(&[0, 25_000_000], dt);
        assert_eq!(b, 12_500_000);
        // arrivals spread evenly: any boundary is as good as another, but it never lands ON an arrival
        let b = boundary_phase_ns(&[0, 8_000_000, 16_000_000, 24_000_000], dt);
        assert!(![0, 8_000_000, 16_000_000, 24_000_000].contains(&b));
    }
    #[test]
    fn an_unstamped_picture_belongs_to_the_open_slot() {
        let pool = BufferPool::new(4, 4);
        let mut sup = 0u64;
        let mut s = Slots::default();
        let end = Instant::now() + Duration::from_millis(33);
        s.rebalance(end, &pool, &mut sup);
        s.offer(pic(3), None, end, &pool, &mut sup);
        assert_eq!(s.close_slot(), Some(pic(3)));
        assert_eq!(s.close_slot(), None);
    }
}
