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
use crate::audio::{self, AudioFeed, AudioTrackReport, TrackControl};
use crate::encode::{EncoderConfig, MuxSpec, VideoEncoder, VideoEncoderKind, mux_segment};
use crate::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
use crate::queue::{BoundedQueue, OverflowPolicy, PopResult, PushResult, QueueStats};
use crate::segments::{LedgerLimits, Phase, PreparedManifest, SegmentLedger, writing_path};
use crate::session::{
    Event, Session, SessionPolicy, SourceBinding, SourceStats, State, StopReason,
};
use crate::startup::{self, Mark, StartStep, StartupClock, StartupPhase, StartupReport};
use crate::synthetic::{self, ToneTrack};
use crate::time::Fps;
use crate::trace::{self, Stage};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, TrySendError};
use std::sync::{Arc, OnceLock};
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
    /// How long the encoder's start-up may take (a valid file header after the priming picture; 0 = 20 s, [`DEFAULT_ENCODER_READY_MS`]); tests set a short
    /// one (Task 041, ADR 0071).
    pub encoder_ready_ms: u64,
    /// Fault injection (Task 026 final verification): every audio track file accepts this many bytes, then each write fails with "storage full".
    /// A controlled stand-in for a full volume: the real disk is never filled.
    pub audio_write_limit_bytes: Option<u64>,
    /// Test hook: the writer starts taking pictures only after the simulated source has delivered everything (so pictures from after a loss are
    /// already queued when the writer learns about the loss). Needs a queue that holds the whole recording; never used by the product.
    pub hold_writer_until_source_done: bool,
    /// Correct the clock drift of captured audio sources by resampling (Task 030; see `audio`): on by default in every caller, off only for a
    /// placement-only control measurement.
    pub audio_drift_correction: bool,
    /// Smooth the edges of placement events of captured audio tracks (Task 031, L-240; `audio::Placer::with_smoothing`): on by default in every caller,
    /// off only for the comparison measurement of plain placement.
    pub audio_placement_smoothing: bool,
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

/// The file that records the format of captured raw tracks (Task 029), read by a recovery.
pub const AUDIO_FORMAT_FILE: &str = "audio.fmt";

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
    /// Live sources only: DIFFERENT pictures dropped by the slot stage because more than two were ready for one slot (the source is faster than the output, or the
    /// recorder stalled): intended selection / thinning, counted (before Task 028 this also counted every older picture of a slot, with the loss of a unique picture
    /// whenever two arrived in one slot; see `frames_identical_merged` and the smoothing queue of `Slots`).
    pub frames_superseded: u64,
    /// Live sources only: deliveries that looked identical to a picture still waiting and replaced it (a compositor delivers an unchanged picture again at every
    /// refresh): nothing was lost - the newest copy was kept.
    pub frames_identical_merged: u64,
    /// Live sources only: pictures still waiting in the slot stage when the recording ended, and pictures the encoder queue refused. With these the delivery
    /// of the source is accounted completely: delivered = offered + superseded + identical_merged + warmup_discarded + pending_at_end + refused.
    pub frames_pending_at_end: u64,
    pub frames_refused: u64,
    /// Live sources only: pictures taken from the source while the encoder was still opening and not recorded.
    pub warmup_discarded: u64,
    /// Live sources only (Task 028 round 4, L-223): 1 when the NEWEST warm-up picture was recorded as slot 1, because nothing produced after arming was ready
    /// for that slot and it differed from slot 0 (a window that changed while the encoder opened and then stood still); it is counted in `frames_offered`.
    pub warmup_carried: u64,
    /// Live sources only: what the exact comparison behind the duplicate detection did and cost (Task 028 round 3, L-220).
    pub dedup: DedupStats,
    /// Live sources only: time from the start of capture to the moment the encoder was ready (the first picture is slot 0).
    pub arm_ms: u64,
    /// Live sources only: the counters of the source stage itself (zero for the built-in synthetic source).
    pub feed: FeedStats,
    /// The number of output slots the recording was planned for when it ended (live sources: where the stop request fell).
    pub frames_planned: u64,
    /// Length of the written video in nanoseconds (the timeline every captured track is cut or padded to).
    pub video_ns: u64,
    /// Captured audio tracks (Task 029; empty for the synthetic tones), in track order.
    pub audio_tracks: Vec<AudioTrackReport>,
    /// Live sources: the moment of output slot 0 (the origin of the timeline of the file), for measurements against an external clock.
    pub origin: Option<Instant>,
    /// Live sources (Task 041, ADR 0071): the measured start-up, step by step. `arm_ms` stays as it was; here the sum is split and the moment of the
    /// published time axis ("recording") is stamped.
    pub startup: StartupReport,
}

impl SyntheticReport {
    /// True only for a recording that ended without any fault, was finalised and holds at least one picture (Task 028: a session that ended before the source
    /// delivered anything produces no file worth the name and must not pass as a recording). A recording of a single picture is valid but degenerate
    /// ([`SyntheticReport::is_degenerate`]); the length is always the number of frames the clock really produced (`frames_planned == frames_written`).
    pub fn complete(&self) -> bool {
        self.finalized && self.fault.is_none() && self.frames_written > 0
    }

    /// Fewer than two pictures: the session ended before its clock produced a timeline (stop while the encoder opened or the phase was found).
    pub fn is_degenerate(&self) -> bool {
        self.frames_written < 2
    }

    /// Every captured audio track is fully accounted (see `crate::audio`) and, for a finalised recording, exactly as long as the video.
    pub fn audio_accounted(&self) -> bool {
        let video_frames = audio::frames_of(Duration::from_nanos(self.video_ns));
        self.audio_tracks.iter().all(|t| {
            t.counters.accounted() && (!self.finalized || t.counters.file_frames == video_frames)
        })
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
    run_inner(cfg, None, Vec::new())
}

/// Runs one recording of one segment from a LIVE source (Task 027): the same queue, writer, session, helper, remux and manifest as the synthetic
/// recording; only the origin of the pictures differs. `cfg.total_frames` is the longest the recording may be (the feed can end it earlier by
/// returning [`FeedEvent::End`]); `cfg.width`/`height` must equal the size of the pictures the feed delivers. The real-time policy always applies.
pub fn run_live(
    cfg: &SyntheticConfig,
    feed: Box<dyn FrameFeed>,
) -> Result<SyntheticReport, RecError> {
    run_live_with_audio(cfg, feed, Vec::new())
}

/// [`run_live`] with captured audio (Task 029): one track per feed, in order, on the timeline of the video (see `crate::audio`). `cfg.audio_tracks` must
/// equal the number of feeds and `cfg.sample_rate` must be [`audio::RATE`]; the synthetic tones are not written. The feeds are started before the video
/// encoder; a feed that cannot start refuses the whole recording before anything was recorded.
pub fn run_live_with_audio(
    cfg: &SyntheticConfig,
    feed: Box<dyn FrameFeed>,
    audio_feeds: Vec<Box<dyn AudioFeed>>,
) -> Result<SyntheticReport, RecError> {
    cfg.validate()?;
    if !audio_feeds.is_empty()
        && (cfg.audio_tracks as usize != audio_feeds.len() || cfg.sample_rate != audio::RATE)
    {
        return Err(RecError(format!(
            "captured audio needs audio_tracks = the number of feeds ({}) and a sample rate of {}",
            audio_feeds.len(),
            audio::RATE
        )));
    }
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
    run_inner(cfg, Some(feed), audio_feeds)
}

fn run_inner(
    cfg: &SyntheticConfig,
    feed: Option<Box<dyn FrameFeed>>,
    mut audio_feeds: Vec<Box<dyn AudioFeed>>,
) -> Result<SyntheticReport, RecError> {
    fs::create_dir_all(&cfg.out_dir)?;
    let captured = !audio_feeds.is_empty();
    let fmt_path = cfg.out_dir.join(AUDIO_FORMAT_FILE);
    let own_files: Vec<PathBuf> = [
        cfg.part_path(),
        cfg.final_path(),
        cfg.manifest_path(),
        writing_path(&cfg.manifest_path())?,
        fmt_path.clone(),
    ]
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
    let (mut pcm_files, mut created) =
        create_pcm_files(&cfg.pcm_paths(), cfg.audio_write_limit_bytes)?;
    if captured {
        // the format of the raw tracks, for a recovery after a crash (a captured track is stereo, a synthetic one mono)
        let w = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&fmt_path)
            .and_then(|mut f| writeln!(f, "s16le {} {}", audio::RATE, audio::CHANNELS));
        if let Err(e) = w {
            drop(pcm_files);
            for q in &created {
                let _ = fs::remove_file(q);
            }
            return Err(e.into());
        }
        created.push(fmt_path.clone());
        // the sources start before the video encoder (an activation takes time); one that cannot start refuses the recording
        for i in 0..audio_feeds.len() {
            if let Err(e) = audio_feeds[i].begin() {
                for f in &mut audio_feeds {
                    f.stop();
                }
                drop(pcm_files);
                for q in &created {
                    let _ = fs::remove_file(q);
                }
                return Err(RecError(format!(
                    "the audio source {} could not start: {e}",
                    audio_feeds[i].label()
                )));
            }
        }
    }
    // stops the audio sources on every early return below (idempotent)
    let stop_audio = |feeds: &mut Vec<Box<dyn AudioFeed>>| {
        for f in feeds.iter_mut() {
            f.stop();
        }
    };
    let started = Instant::now();
    let clock = Arc::new(StartupClock::new(started));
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
        if let Ok(tmp) = writing_path(&cfg.manifest_path()) {
            let _ = fs::remove_file(tmp); // (was not there when this call began)
        }
    };
    if let Err(e) = session.apply(Event::Arm(source), 0) {
        stop_audio(&mut audio_feeds);
        remove_created(pcm_files);
        return Err(RecError(e.to_string()));
    }

    let mut ledger = SegmentLedger::new(LedgerLimits {
        max_bytes: u64::MAX,
        max_duration_ms: u64::MAX,
    });
    // Task 041 (L-291): a live session is "preparing" until the time axis exists; what it leaves before that is warm-up material, never a clip. The
    // manifest says so on disk from the first moment (a crash in the preparation must not leave something a recovery would rebuild into a clip).
    if live {
        ledger.set_phase(Phase::Preparing);
    }
    let started_ledger = ledger.open_segment("seg-000000.mp4").and_then(|seg| {
        ledger
            .save_manifest(&cfg.manifest_path(), &cfg.session)
            .map(|()| seg)
    });
    let seg = match started_ledger {
        Ok(seg) => seg,
        Err(e) => {
            stop_audio(&mut audio_feeds);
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
        Ok(e) => {
            clock.mark(Mark::Spawn);
            e
        }
        Err(e) => {
            let _ = session.apply(Event::Fault(e.to_string()), 0);
            // nothing was recorded: remove what this call has just created (checked above not to exist before)
            stop_audio(&mut audio_feeds);
            remove_created(pcm_files);
            return Err(e);
        }
    };
    if cfg.encoder_stall_ms != 0 {
        encoder.set_stall_ms(cfg.encoder_stall_ms);
    }
    let stall_limit = encoder.stall_limit_handle();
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
    // the moment of output slot 0 (live sources): the origin of the captured audio tracks
    let origin: Arc<OnceLock<Instant>> = Arc::new(OnceLock::new());
    let track_ctl = Arc::new(TrackControl::default());
    // ---------------- captured audio: one thread places and writes every track
    let (tone_files, audio_worker) = if captured {
        let (origin, ctl) = (Arc::clone(&origin), Arc::clone(&track_ctl));
        let drift_correction = cfg.audio_drift_correction;
        let smoothing = if cfg.audio_placement_smoothing {
            audio::DEFAULT_SMOOTHING_FRAMES
        } else {
            0
        };
        let files = std::mem::take(&mut pcm_files);
        let feeds = std::mem::take(&mut audio_feeds);
        let h = std::thread::Builder::new()
            .name("mf-audio-tracks".into())
            .spawn(move || {
                audio::run_tracks(
                    feeds,
                    files,
                    &origin,
                    &ctl,
                    audio::DEFAULT_TOLERANCE_FRAMES,
                    drift_correction,
                    smoothing,
                )
            });
        match h {
            Ok(h) => (Vec::new(), Some(h)),
            Err(e) => {
                // the feeds and the track files went down with the closure (the feeds stop when dropped); nothing was recorded
                let why = format!("the audio thread could not start: {e}");
                let _ = session.apply(Event::Fault(why.clone()), 0);
                encoder.kill();
                let _ = fs::remove_file(cfg.part_path());
                remove_created(Vec::new());
                return Err(RecError(why));
            }
        }
    } else {
        (std::mem::take(&mut pcm_files), None)
    };
    let mut pcm_files = tone_files;
    // whatever way this function is left (a panic included), the track thread is told to give up: it never waits for a target that will not come.
    // On the orderly paths the thread has been joined before this guard drops, so it changes nothing there.
    struct AbortTracksOnDrop(Arc<TrackControl>);
    impl Drop for AbortTracksOnDrop {
        fn drop(&mut self) {
            self.0.abort.store(true, Ordering::Relaxed);
        }
    }
    let _abort_tracks = AbortTracksOnDrop(Arc::clone(&track_ctl));

    // ---------------- producer: the simulated capture
    let producer = {
        let (queue, stop) = (Arc::clone(&queue), Arc::clone(&stop));
        let ready = Arc::clone(&encoder_ready);
        let cfg = cfg.clone();
        let (planned, pool) = (Arc::clone(&planned), Arc::clone(&pool));
        let origin = Arc::clone(&origin);
        let clock = Arc::clone(&clock);
        let stall_limit = Arc::clone(&stall_limit);
        std::thread::spawn(move || -> ProducerOut {
            // the writer must never wait for a producer that is gone, even when it panics
            let _close_on_exit = CloseOnDrop(Arc::clone(&queue));
            if let Some(feed) = feed {
                return live_producer(
                    feed,
                    &cfg,
                    &queue,
                    &stop,
                    &ready,
                    &ctl_tx,
                    &planned,
                    pool,
                    &origin,
                    &clock,
                    &stall_limit,
                );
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
    let tones: Vec<ToneTrack> = (0..if captured { 0 } else { cfg.audio_tracks })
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
        let t_write = Instant::now();
        encoder.write_frame(data)?;
        if trace::enabled() {
            trace::emit(
                Stage::Written,
                trace::picture_id(data, cfg.width),
                *written as i64,
                i64::try_from(t_write.elapsed().as_micros()).unwrap_or(i64::MAX),
                0,
            );
        }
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
                    // start-up stamps (first-wins, one atomic each): the priming picture is in the helper's pipe; the first picture after it too
                    if result.is_ok() {
                        if written >= 1 {
                            clock.mark(Mark::FirstWriteDone);
                        }
                        if written >= 2 {
                            clock.mark(Mark::FirstSlotWritten);
                        }
                    }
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

    let ready_limit = if cfg.encoder_ready_ms != 0 {
        Duration::from_millis(cfg.encoder_ready_ms)
    } else {
        Duration::from_millis(DEFAULT_ENCODER_READY_MS)
    };
    'outer: loop {
        if !encoder_ready.load(Ordering::Relaxed) {
            // ready = the helper's own output proves its encoder is open: a valid file header (ADR 0071); a started process, a first picture and an
            // accepted pipe write prove nothing (the encoder opens only after the first picture, and a write only blocks until it did)
            if startup::header_is_valid(&cfg.part_path()) && encoder.is_running() {
                clock.mark(Mark::HelperReady);
                encoder_ready.store(true, Ordering::Relaxed);
            } else if clock.get(Mark::FirstWriteDone).is_some_and(|us| {
                started.elapsed().saturating_sub(Duration::from_micros(us)) > ready_limit
            }) {
                // measured from the moment the priming picture was in the helper's pipe: the time the source needs for its first picture is its own
                // (bounded) limit in the producer
                fault = Some(format!(
                    "the encoder helper did not write a valid file header (encoder start-up) within {} ms",
                    ready_limit.as_millis()
                ));
                break 'outer;
            } else if started.elapsed() > ready_limit + Duration::from_secs(35) {
                // the last resort, whatever happened before the priming picture reached the pipe (first-picture limit 15 s + write stall 20 s + start-up
                // limit): a start-up never waits for ever, even if a later change broke the order of the priming picture and the wait
                fault =
                    Some("the recording did not start (encoder start-up never completed)".into());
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
        // a captured audio track could not be written: the recording stops (a full volume is never retried)
        if let Some(why) = track_ctl
            .fault
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            if track_ctl.disk_full.load(Ordering::Relaxed) {
                disk_full.set(true);
            }
            fault = Some(why);
            break 'outer;
        }
        let wait = if encoder_ready.load(Ordering::Relaxed) {
            50
        } else {
            3
        };
        let waiting_since = Instant::now();
        match queue.pop_timeout(Duration::from_millis(wait)) {
            PopResult::Item(frame) => {
                if trace::enabled() {
                    trace::emit(
                        Stage::Popped,
                        frame.index as i64,
                        i64::try_from(waiting_since.elapsed().as_micros()).unwrap_or(i64::MAX),
                        queue.len() as i64,
                        queue.capacity() as i64,
                    );
                }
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
    // the captured tracks end at exactly the length of the video (the worker drains its sources meanwhile, in parallel with the encoder below)
    let video_ns = cfg.fps.frame_start_ns(written);
    if crashed {
        track_ctl.abort.store(true, Ordering::Relaxed);
    } else {
        *track_ctl
            .target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(audio::frames_of(Duration::from_nanos(video_ns)));
    }
    let join_audio = |h: Option<std::thread::JoinHandle<Vec<AudioTrackReport>>>,
                      fault: &mut Option<String>|
     -> Vec<AudioTrackReport> {
        match h.map(std::thread::JoinHandle::join) {
            None => Vec::new(),
            Some(Ok(r)) => r,
            Some(Err(_)) => {
                fault.get_or_insert_with(|| "the audio thread panicked".into());
                Vec::new()
            }
        }
    };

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
        frames_identical_merged: produced.identical_merged,
        frames_pending_at_end: produced.pending_at_end,
        frames_refused: produced.refused,
        warmup_discarded: produced.warmup_discarded,
        warmup_carried: produced.warmup_carried,
        dedup: produced.dedup,
        arm_ms: produced.arm_ms,
        feed: produced.feed,
        frames_planned: planned.load(Ordering::Relaxed),
        video_ns,
        audio_tracks: Vec::new(),
        origin: origin.get().copied(),
        startup: clock.snapshot(),
    };

    if crashed {
        report.audio_tracks = join_audio(audio_worker, &mut report.fault);
        // a simulated crash: kill the helper, leave the files and the manifest exactly as they are
        encoder.kill();
        report.wall_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        return Ok(report);
    }

    // ---------------- orderly stop
    let end_ms = timeline_ms(written);
    // the helper is closed first: its log may say that it could not write because the volume is full. A helper that never proved itself ready (no valid
    // header) holds at most the priming picture: a stop or failure in the preparation does not wait for it as for an encoder that is flushing a recording
    // (Task 041, L-285: a hung start-up would otherwise keep the cancelled start for the full minute); it is then ended through its Job Object.
    let finish_wait = if encoder_ready.load(Ordering::Relaxed) {
        Duration::from_secs(60)
    } else {
        Duration::from_millis(CANCEL_FINISH_MS)
    };
    let out = encoder.finish(finish_wait);
    report.audio_tracks = join_audio(audio_worker, &mut fault);
    // a track written beyond the end of the video (its source was lost and the video timeline was not filled) is cut back to the video's length
    for (rep, path) in report.audio_tracks.iter().zip(cfg.pcm_paths()) {
        // only ever SHORTENED, and not for a track whose writing failed (its file is short for a reason that is reported, never padded with zeros)
        if rep.counters.trimmed_frames > 0 && rep.fault.is_none() {
            let len = rep.counters.file_frames * u64::try_from(audio::BYTES_PER_FRAME).unwrap_or(4);
            let shorten = |f: fs::File| match f.metadata() {
                Ok(m) if m.len() > len => f.set_len(len),
                Ok(_) => Ok(()),
                Err(e) => Err(e),
            };
            if let Err(e) = fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .and_then(shorten)
            {
                fault.get_or_insert(format!(
                    "cutting captured audio track {} back to the video length failed: {e}",
                    rep.label
                ));
            }
        }
    }
    if let Some(why) = track_ctl
        .fault
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
    {
        if track_ctl.disk_full.load(Ordering::Relaxed) {
            disk_full.set(true);
        }
        fault.get_or_insert(why);
    }
    if report.fault.is_none() {
        report.fault.clone_from(&fault);
    }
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

    // Task 041 (L-291): a live session that never reached the time axis recorded NOTHING. Its file holds the priming picture (and no more): it is not
    // published under the name of a recording, so no library, scanner or restart can ever show it as a clip. The files removed are exactly the ones THIS
    // call created (the folder was checked to hold none of them before; a foreign or earlier file is never in this list), decided by the proof that the
    // session never recorded - not by a name, a duration or a number of pictures. The manifest is written first: a crash between the steps leaves
    // material that is classified as preparation-only, never as a recoverable recording.
    let never_recorded = live && !report.startup.reached_recording();
    if !never_recorded {
        // the session recorded (or is not a live one): its manifest must say so when the segment is closed below
        ledger.set_phase(Phase::Recording);
    }
    if never_recorded {
        ledger.set_phase(Phase::NeverRecorded);
        match ledger.save_manifest(&cfg.manifest_path(), &cfg.session) {
            Ok(()) => {
                let _ = fs::remove_file(cfg.part_path());
                for p in cfg.pcm_paths() {
                    let _ = fs::remove_file(p);
                }
                if captured {
                    let _ = fs::remove_file(&fmt_path);
                }
            }
            Err(e) => {
                // the manifest could not say it: nothing is removed (the safe direction), and the fault is told
                report.fault.get_or_insert_with(|| {
                    format!("the manifest could not record that the session never recorded: {e}")
                });
            }
        }
    } else if report.encoder_exit == Some(0) && cfg.part_path().exists() {
        // an error here (the remux could not even run, or the manifest could not be written) is NOT returned early: the report, the state machine
        // and the intermediates stay consistent, and nothing is called finished
        let mux = mux_segment(&MuxSpec {
            ffmpeg: &cfg.ffmpeg,
            part: &cfg.part_path(),
            pcm_tracks: &cfg.pcm_paths(),
            sample_rate: cfg.sample_rate,
            channels: if captured { audio::CHANNELS } else { 1 },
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
                                if captured {
                                    let _ = fs::remove_file(&fmt_path);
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
        if report.finalized || (never_recorded && report.fault.is_none()) {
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
    /// deliveries that looked identical to a waiting picture and replaced it (the compositor repeats an unchanged picture): not a loss
    identical_merged: u64,
    /// pictures still waiting in the slot stage when the recording ended (accounted, not lost by the recorder)
    pending_at_end: u64,
    /// pictures the encoder queue refused (it was closed, or rejected the push)
    refused: u64,
    warmup_discarded: u64,
    /// 1 when the newest warm-up picture was recorded as slot 1 (L-223)
    warmup_carried: u64,
    dedup: DedupStats,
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

/// Remembers a loss (`None`) or a return of the source seen before the clock runs; bounded: beyond 32 the oldest goes.
fn note(early: &mut Vec<Option<SourceBinding>>, e: Option<SourceBinding>) {
    if early.len() >= 32 {
        early.remove(0);
    }
    early.push(e);
}

/// Does `work` (the disk's part of the start-up, which can take seconds on a busy machine) on a short-lived thread and reads the source meanwhile: its pictures
/// are warm-up, an end is remembered. Returns when the work is done, whatever the source does.
fn while_reading<T: Send>(
    feed: &mut dyn FrameFeed,
    stop: &AtomicBool,
    ended: &mut bool,
    early: &mut Vec<Option<SourceBinding>>,
    warm: &mut WarmUp,
    pool: &BufferPool,
    work: impl FnOnce() -> Result<T, RecError> + Send,
) -> Result<T, RecError> {
    std::thread::scope(|s| {
        let worker = std::thread::Builder::new()
            .name("mf-manifest".into())
            .spawn_scoped(s, work)?;
        while !worker.is_finished() {
            if *ended || stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            match feed.next(Duration::from_millis(2)) {
                FeedEvent::Picture { data, at } => warm.discard(data, at, pool),
                FeedEvent::End => *ended = true,
                FeedEvent::Lost => note(early, None),
                FeedEvent::Returned(b) => note(early, Some(b)),
                FeedEvent::Idle => {}
            }
        }
        worker
            .join()
            .unwrap_or_else(|_| Err(RecError("the manifest thread panicked".into())))
    })
}

/// Prepares the manifest of a live session with another phase (`Recording`: the phase line disappears, a manifest without it means "recording").
fn manifest_with_phase(cfg: &SyntheticConfig, phase: Phase) -> Result<PreparedManifest, RecError> {
    let limits = LedgerLimits {
        max_bytes: u64::MAX,
        max_duration_ms: u64::MAX,
    };
    let (mut ledger, session) = SegmentLedger::load_manifest(&cfg.manifest_path(), limits)?;
    ledger.set_phase(phase);
    ledger.prepare_manifest(&cfg.manifest_path(), &session)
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
    origin: &OnceLock<Instant>,
    clock: &StartupClock,
    stall_limit: &AtomicU64,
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
    clock.mark(Mark::Begin);
    // What the source reports before the clock runs (while the first picture is awaited, the encoder opens and the phase is found) is NOT dropped: it is
    // forwarded to the session as soon as the timeline exists (None = source lost, Some(b) = a source with binding b is visible). Bounded: only the last 32 count.
    let mut early: Vec<Option<SourceBinding>> = Vec::new();
    // slot 0: the first picture that arrives
    let first = loop {
        if stop.load(Ordering::Relaxed) {
            return finish(out, feed.as_ref());
        }
        match feed.next(Duration::from_millis(20)) {
            FeedEvent::Picture { data, .. } => {
                clock.mark(Mark::FirstPicture);
                break data;
            }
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
    // L-223: an exact copy of slot 0 (the original goes to the encoder), only to tell whether the newest warm-up picture shows something else. One picture,
    // freed when slot 1 has closed.
    let mut slot0 = first.clone();
    let slot0_fp = fingerprint(&slot0, cfg.width * 4);
    match queue.push(Frame {
        index: 0,
        data: first,
    }) {
        PushResult::Accepted => out.offered += 1,
        PushResult::Evicted(old) => {
            out.offered += 1;
            pool.put(old.data);
        }
        PushResult::Rejected(b) | PushResult::Closed(b) => {
            out.refused += 1;
            pool.put(b.data);
            return finish(out, feed.as_ref());
        }
    }
    // Start-up phase 2 (ADR 0071): the priming picture is in the encoder's pipe, the encoder opens. It needs that picture to open, so the picture goes
    // BEFORE the wait below; waiting for readiness first would wait for a helper that waits for us.
    feed.phase(StartupPhase::EncoderInitializing, clock.elapsed_us());
    // the clock starts when the helper has proven itself ready (valid file header); what the source delivers meanwhile is not part of the recording
    // (counted as warm-up). The source is polled while waiting, so that a stop, a loss or the end of the source during the preparation is seen at once
    // (before Task 041 the wait did not look at the source at all: a stop during the encoder's start-up was only noticed after it, up to the 20 s limit).
    let mut ended = false;
    // the newest warm-up picture is held back (L-223, see `WarmUp`); all others are returned and counted
    let mut warm = WarmUp::default();
    while !ready.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
        match feed.next(Duration::from_millis(5)) {
            FeedEvent::Picture { data, at } => warm.discard(data, at, &pool),
            FeedEvent::End => {
                ended = true;
                break;
            }
            FeedEvent::Lost => note(&mut early, None),
            FeedEvent::Returned(b) => note(&mut early, Some(b)),
            FeedEvent::Idle => {}
        }
    }
    if (ended || stop.load(Ordering::Relaxed)) && !ready.load(Ordering::Relaxed) {
        // the preparation is cancelled while the helper has not proved itself ready: the writer may be blocked in the write of the priming picture to a helper
        // that does not read its input; its stall limit (15 s) must not decide how long the cancel takes - the same bound as the finish of a helper that never
        // became ready (L-289, independent review L2)
        stall_limit.fetch_min(CANCEL_FINISH_MS, Ordering::Relaxed);
    }
    if stop.load(Ordering::Relaxed) {
        // what was read during the wait is accounted (every delivery is in exactly one counter) and its buffers go back
        warm.release(&pool);
        out.warmup_discarded = warm.discarded;
        return finish(out, feed.as_ref());
    }
    if ready.load(Ordering::Relaxed) {
        feed.phase(StartupPhase::EncoderReady, clock.elapsed_us());
    }
    // The manifest that says "recording" is written and flushed NOW, under its temporary name (L-384): a busy disk can take seconds for it, and that time
    // belongs to the preparation. Were it spent after the time axis was chosen, the source's short queue would overflow and the beginning would be lost.
    // The source is read all the while: its queue is short, and the last change of a window that then stands still must not be dropped in it.
    let mut start_manifest = None;
    if !ended {
        let slow = feed.start_step(StartStep::PrepareManifest);
        let written = while_reading(
            feed.as_mut(),
            stop,
            &mut ended,
            &mut early,
            &mut warm,
            &pool,
            || {
                std::thread::sleep(slow);
                manifest_with_phase(cfg, Phase::Recording)
            },
        );
        match written {
            Ok(m) => start_manifest = Some(m),
            Err(e) => {
                out.error = Some(format!("the manifest could not record the start: {e}"));
                planned.store(0, Ordering::Relaxed);
                warm.release(&pool);
                out.warmup_discarded = warm.discarded;
                return finish(out, feed.as_ref());
            }
        }
    }
    let mut t0 = Instant::now();
    out.arm_ms = u64::try_from(begun.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut slots = Slots {
        width: cfg.width,
        ..Slots::default()
    };
    // Everything the source delivered before this moment is warm-up and is discarded, however many stages of its own it passed (a source with a copy thread
    // may still hold several pictures that are as old as the encoder's start-up). The drain therefore waits a few milliseconds for the next event instead of
    // stopping at the first empty read, ends at the first picture that was produced AFTER this moment (it is kept: it is the first picture of the phase
    // search) and is bounded in iterations (4096) and in time (250 ms). A source without stamps (`at` = None) cannot be told apart: it is drained until its first
    // empty read, as before.
    let drain_from = Instant::now();
    let drain_until = drain_from + Duration::from_millis(250);
    let mut carry: Option<(Vec<u8>, Option<Instant>)> = None;
    // once a stamped (stale) picture was seen, an empty read does not end the drain: more of them may still be in the source's own stages (a copy takes
    // milliseconds); only a fresh picture, the end of the source or the time/iteration bound does
    let mut stale_seen = false;
    // (a source that ended during the wait is not read again: its behaviour after the end is unspecified)
    for _ in 0..(if ended { 0 } else { 4096 }) {
        if Instant::now() >= drain_until {
            break;
        }
        match feed.next(Duration::from_millis(8)) {
            FeedEvent::Picture { data, at } => {
                if at.is_some_and(|a| a >= drain_from) {
                    carry = Some((data, at));
                    break;
                }
                stale_seen |= at.is_some();
                warm.discard(data, at, &pool);
            }
            FeedEvent::End => {
                ended = true;
                break;
            }
            FeedEvent::Idle if !stale_seen => break,
            FeedEvent::Idle => {}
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
    let mut aligned: Vec<(Vec<u8>, Option<Instant>, Instant, u64)> = Vec::new();
    let mut align_merged = 0u64;
    let mut dedup = DedupStats::default();
    if let Some((data, at)) = carry.take() {
        let arrived = at.unwrap_or_else(Instant::now);
        let fp = fingerprint(&data, cfg.width * 4);
        aligned.push((data, at, arrived, fp));
    }
    if !ended {
        let waited = Instant::now();
        while waited.elapsed() < Duration::from_millis(500) && !stop.load(Ordering::Relaxed) {
            if aligned.len() >= ALIGN_PICTURES
                || aligned
                    .first()
                    .is_some_and(|(_, _, a, _)| a.elapsed() > Duration::from_millis(300))
            {
                break;
            }
            match feed.next(Duration::from_millis(5)) {
                FeedEvent::Picture { data, at } => {
                    if at.is_some_and(|a| a < drain_from) {
                        // produced before the clock was armed: warm-up, never the anchor of the phase search
                        warm.discard(data, at, &pool);
                        continue;
                    }
                    let arrived = at.unwrap_or_else(Instant::now);
                    let fp = fingerprint(&data, cfg.width * 4);
                    // the compositor delivers an unchanged picture again at every refresh: only the FIRST delivery of a picture says when it appeared
                    // (a copy that looks identical replaces the earlier data; the stamp stays), so the phase below is found from different pictures
                    if let Some(last) = aligned.last_mut()
                        && last.3 == fp
                        && dedup.same(&last.0, &data)
                    {
                        pool.put(std::mem::replace(&mut last.0, data));
                        align_merged += 1;
                    } else {
                        aligned.push((data, at, arrived, fp));
                    }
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
    // the phase of the slot grid: how far after the first arrival the boundaries lie (modulo the slot length)
    let grid = aligned.first().map(|&(_, _, first_at, _)| {
        let phases: Vec<u64> = aligned
            .iter()
            .map(|(_, _, a, _)| {
                u64::try_from(a.saturating_duration_since(first_at).as_nanos() % u128::from(dt_ns))
                    .unwrap_or(0)
            })
            .collect();
        (first_at, boundary_phase_ns(&phases, dt_ns))
    });
    // They all lie before the axis chosen below: a picture produced BEFORE t0 belongs to no slot of the recording (slot 0 is the first picture, taken
    // earlier); offering it would let it take slot 1 and leave a permanent one-slot carry that removes the smoothing margin (review of Task 028). Warm-up.
    for (data, at, _, _) in aligned {
        warm.discard(data, at, &pool);
    }
    // Commit first, choose the axis afterwards (L-384). The manifest says "recording" BEFORE anyone is told so (L-291): a crash from here on leaves
    // material a recovery may rebuild. A manifest that cannot be replaced ends the start (nothing is announced; the session stays "preparing" and
    // removes only its warm-up material). Not when the source ended or a stop came during the preparation: that session never recorded.
    let mut committed = false;
    let mut fresh: Vec<(Vec<u8>, Option<Instant>)> = Vec::new();
    if !ended
        && !stop.load(Ordering::Relaxed)
        && let Some(m) = start_manifest.take()
    {
        let slow = feed.start_step(StartStep::CommitManifest);
        let renamed = while_reading(
            feed.as_mut(),
            stop,
            &mut ended,
            &mut early,
            &mut warm,
            &pool,
            || {
                std::thread::sleep(slow);
                m.commit()
            },
        );
        if let Err(e) = renamed {
            out.error = Some(format!("the manifest could not record the start: {e}"));
            planned.store(0, Ordering::Relaxed);
            warm.release(&pool);
            out.warmup_discarded = warm.discarded;
            out.identical_merged = align_merged;
            return finish(out, feed.as_ref());
        }
        committed = true;
        std::thread::sleep(feed.start_step(StartStep::ManifestCommitted));
        // The axis is the next boundary of the grid AFTER the source was emptied. Not the slot that is open now: if this thread did not run for a while, the
        // source's short queue was full of old pictures and dropped the first ones of that slot. When the thread wakes up more than a slot after the chosen
        // boundary, the same may have happened again: another boundary is chosen (bounded).
        for _ in 0..AXIS_ATTEMPTS {
            for (data, at) in fresh.drain(..) {
                warm.discard(data, at, &pool);
            }
            // empty: a picture produced after this look began, or a source that has nothing (a stale one means more may still be on their way through the
            // source's own stages; a window that stands still delivers no fresh one, and then nothing is being dropped either: 100 ms are enough)
            let look = Instant::now();
            let mut stale = false;
            while !ended
                && !stop.load(Ordering::Relaxed)
                && look.elapsed() < Duration::from_millis(100)
            {
                match feed.next(Duration::from_millis(8)) {
                    FeedEvent::Picture { data, at } => {
                        let new = at.is_some_and(|a| a >= look);
                        stale |= at.is_some();
                        warm.discard(data, at, &pool);
                        if new {
                            break;
                        }
                    }
                    FeedEvent::Idle if !stale => break,
                    FeedEvent::Idle => {}
                    FeedEvent::End => ended = true,
                    FeedEvent::Lost => note(&mut early, None),
                    FeedEvent::Returned(b) => note(&mut early, Some(b)),
                }
            }
            t0 = Instant::now();
            if let Some((first_at, theta)) = grid {
                let elapsed = i128::try_from(first_at.elapsed().as_nanos()).unwrap_or(0);
                let off = next_boundary_ns(elapsed, i128::from(theta), i128::from(dt_ns));
                t0 = first_at + Duration::from_nanos(u64::try_from(off).unwrap_or(0));
            }
            // wait for it, still reading: an end or a stop up to the last moment means that the session never recorded. The last read comes after t0.
            let mut waiting = true;
            while waiting && !ended && !stop.load(Ordering::Relaxed) {
                let left = t0.saturating_duration_since(Instant::now());
                waiting = !left.is_zero();
                match feed.next(left.min(Duration::from_millis(5))) {
                    FeedEvent::Picture { data, at } => {
                        // of a source without stamps the moment the picture was received decides
                        if at.unwrap_or_else(Instant::now) < t0 {
                            warm.discard(data, at, &pool);
                        } else {
                            fresh.push((data, at));
                        }
                    }
                    FeedEvent::End => ended = true,
                    FeedEvent::Lost => note(&mut early, None),
                    FeedEvent::Returned(b) => note(&mut early, Some(b)),
                    FeedEvent::Idle => {}
                }
            }
            if ended || stop.load(Ordering::Relaxed) || t0.elapsed() <= Duration::from_nanos(dt_ns)
            {
                break;
            }
        }
    }
    let records = committed && !ended && !stop.load(Ordering::Relaxed);
    if records {
        trace::emit(
            Stage::Armed,
            grid.map_or(0, |g| g.1 as i64),
            fresh.len() as i64,
            trace::since_epoch_ns(t0),
            dt_ns as i64,
        );
        // Start-up phase 4 (ADR 0071): slot 0 of the output is at t0, the origin of the captured audio tracks (Task 029); content is kept against it from
        // here. This (and not the first picture of the source, not the start of the helper process, not the wait for the pipe) is the moment the session
        // may be called "recording", and nothing that can wait stands between the two.
        let _ = origin.set(t0);
        clock.mark(Mark::T0Published);
        let _ = feed.start_step(StartStep::AxisPublished);
        feed.phase(StartupPhase::Recording, clock.elapsed_us());
    } else if committed {
        // the disk says "recording" for a session that never will: put it back at once, not only when the encoder has finished (a crash in between must not
        // leave warm-up material that looks like a recording). Should this fail, the end of the session writes "never recorded" again.
        let _ = manifest_with_phase(cfg, Phase::Preparing).and_then(PreparedManifest::commit);
    }
    for (data, at) in fresh {
        if records {
            slots.offer(data, at, &pool, &mut out.superseded);
        } else {
            warm.discard(data, at, &pool);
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
    slots.open_first_slot(t0, cfg.fps);
    while k < total && !ended {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let deadline = t0 + Duration::from_nanos(cfg.fps.frame_start_ns(k));
        slots.slot = k;
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            match feed.next((deadline - now).min(Duration::from_millis(5))) {
                FeedEvent::Picture { data, at } => {
                    offer_live(
                        &mut slots,
                        &mut warm,
                        &mut slot0,
                        data,
                        at,
                        &pool,
                        &mut out.superseded,
                    );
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
                        offer_live(
                            &mut slots,
                            &mut warm,
                            &mut slot0,
                            data,
                            at,
                            &pool,
                            &mut out.superseded,
                        );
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
        if k == 1 {
            if carry_warm_up(
                &mut slots, &mut warm, &slot0, slot0_fp, &mut dedup, deadline, &pool,
            ) {
                out.warmup_carried = 1;
            }
            slot0.clear();
            slot0.shrink_to_fit();
        }
        match slots.close_slot(deadline, &pool, &mut out.superseded) {
            Some(data) => {
                let id = if trace::enabled() {
                    trace::picture_id(&data, cfg.width)
                } else {
                    -1
                };
                match queue.push(Frame { index: k, data }) {
                    PushResult::Accepted => {
                        out.offered += 1;
                        trace::emit(Stage::Queued, id, k as i64, 0, -1);
                    }
                    PushResult::Evicted(old) => {
                        out.offered += 1;
                        if trace::enabled() {
                            trace::emit(
                                Stage::Queued,
                                id,
                                k as i64,
                                1,
                                trace::picture_id(&old.data, cfg.width),
                            );
                        }
                        pool.put(old.data);
                    }
                    PushResult::Rejected(back) => {
                        trace::emit(Stage::Queued, id, k as i64, 2, -1);
                        out.refused += 1;
                        pool.put(back.data);
                    }
                    PushResult::Closed(back) => {
                        trace::emit(Stage::Queued, id, k as i64, 3, -1);
                        out.refused += 1;
                        pool.put(back.data);
                        break;
                    }
                }
            }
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
    warm.release(&pool);
    out.warmup_discarded = warm.discarded;
    out.identical_merged = slots.merged + align_merged;
    dedup.absorb(&slots.stats);
    dedup.retained_bytes = slots.last.capacity() as u64;
    out.dedup = dedup;
    out.pending_at_end = slots.pending();
    finish(out, feed.as_ref())
}

/// How many pictures the phase alignment looks at.
const ALIGN_PICTURES: usize = 8;

/// How long a helper that never became ready is given to finish after its input was closed, when the preparation ends (a stop, the end or the loss of the
/// source, a fault): its start-up is cancelled, not flushed (ADR 0071). A helper that is ready is waited for as before (60 s).
pub const CANCEL_FINISH_MS: u64 = 5_000;

/// How long the encoder helper may take to write a valid file header after the priming picture was delivered (ADR 0071): measured start-ups take 0.2-1.6 s
/// (E1 and 30 recordings of Task 040); beyond this the start-up is a fault ("encoder start-up timed out"), never an endless wait.
pub const DEFAULT_ENCODER_READY_MS: u64 = 20_000;

/// Where the slot grid lies relative to the first arrival: the boundary grid is `theta + m * dt` (all in nanoseconds after the first arrival), shifted by whole
/// slots so that the slot that is open "now" (`elapsed` after the first arrival) contains `elapsed`: `off <= elapsed < off + dt`, `off = theta (mod dt)`.
/// `off` is negative when the grid has to start before the first arrival.
fn grid_offset_ns(elapsed: i128, theta: i128, dt: i128) -> i128 {
    let m = (elapsed - theta).div_euclid(dt);
    theta + m * dt
}

/// The first boundary of that grid after `elapsed`: where the time axis starts (L-384).
fn next_boundary_ns(elapsed: i128, theta: i128, dt: i128) -> i128 {
    grid_offset_ns(elapsed, theta, dt) + dt
}

/// How many times the start of the axis is chosen again when the recorder's thread did not run in time for it (L-384).
const AXIS_ATTEMPTS: usize = 8;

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
/// How many different pictures the smoothing queue holds at most (the bound of the slot stage; its buffers belong to the bounded [`BufferPool`] cycle).
const MAX_PENDING: usize = 3;

/// A cheap fingerprint of a picture: FNV-1a over a sparse, evenly spread sample (64 rows x 64 words of a BGRA picture whose row is `row_bytes` long; a picture
/// too small for that is hashed completely). It is only a PRE-FILTER: different fingerprints prove that two pictures differ, equal fingerprints prove nothing
/// (a change that misses every sampled word looks identical). Wherever the slot stage is about to treat two deliveries as the same picture it therefore
/// compares their contents exactly ([`DedupStats::same`]) - the sparse fingerprint alone never discards a picture (Task 028 round 3, L-220).
fn fingerprint(data: &[u8], row_bytes: usize) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |w: u64| {
        h ^= w;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    if row_bytes < 512 || data.len() < row_bytes * 64 {
        for c in data.chunks(8) {
            let mut b = [0u8; 8];
            b[..c.len()].copy_from_slice(c);
            mix(u64::from_le_bytes(b));
        }
    } else {
        let rows = data.len() / row_bytes;
        let words = row_bytes / 8;
        let (row_step, word_step) = ((rows / 64).max(1), (words / 64).max(1));
        for r in (0..rows).step_by(row_step) {
            for w in (0..words).step_by(word_step) {
                let o = r * row_bytes + w * 8;
                if let Some(b) = data.get(o..o + 8).and_then(|s| <[u8; 8]>::try_from(s).ok()) {
                    mix(u64::from_le_bytes(b));
                }
            }
        }
    }
    h ^ data.len() as u64
}

/// Exact equality of two byte buffers: the standard slice comparison (Task 028 round 4, L-225). For bytes it is a length check (different lengths differ
/// without reading anything) and one `memcmp`, which stops at the first difference and is fast in every build profile. The hand-written word loop it replaces
/// was about ten times slower without optimisation (debug test builds), which starved the slot clock under load; its small edge in release did not justify a
/// second implementation of equality.
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a == b
}

/// What the exact comparison behind the duplicate detection did and cost (Task 028 round 3, L-220). A comparison runs only when the sparse fingerprints of
/// two pictures are equal; `fingerprint_collisions` counts those that turned out to be DIFFERENT pictures, i.e. the pictures the sparse fingerprint alone
/// would have thrown away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DedupStats {
    pub exact_compares: u64,
    pub fingerprint_collisions: u64,
    pub compare_ns_total: u64,
    pub compare_ns_max: u64,
    /// copies of the picture a slot took (kept to compare later deliveries against it) and their time
    pub retain_copies: u64,
    pub retain_ns_total: u64,
    pub retain_ns_max: u64,
    /// size of the one retained picture buffer (the whole memory cost of the exact comparison)
    pub retained_bytes: u64,
}

impl DedupStats {
    /// Whether two pictures with equal sparse fingerprints are really the same picture: same length and the same bytes. Pictures here are tightly packed BGRA
    /// (`width * 4` per row, no padding: the sources hand over `width * height * 4` bytes), so comparing the whole buffers compares exactly the pixels.
    fn same(&mut self, a: &[u8], b: &[u8]) -> bool {
        let t = Instant::now();
        let eq = same_bytes(a, b);
        let ns = u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.exact_compares += 1;
        self.compare_ns_total = self.compare_ns_total.saturating_add(ns);
        self.compare_ns_max = self.compare_ns_max.max(ns);
        if !eq {
            self.fingerprint_collisions += 1;
        }
        eq
    }

    fn absorb(&mut self, o: &DedupStats) {
        self.exact_compares += o.exact_compares;
        self.fingerprint_collisions += o.fingerprint_collisions;
        self.compare_ns_total = self.compare_ns_total.saturating_add(o.compare_ns_total);
        self.compare_ns_max = self.compare_ns_max.max(o.compare_ns_max);
        self.retain_copies += o.retain_copies;
        self.retain_ns_total = self.retain_ns_total.saturating_add(o.retain_ns_total);
        self.retain_ns_max = self.retain_ns_max.max(o.retain_ns_max);
    }
}

/// The pictures the source delivered before the clock was armed (warm-up, D-171). They are never queued as they come (that let stale pictures take slots and
/// leave a permanent carry after a slow encoder start: D-171, B-1); only the NEWEST of them is held back, because it is the content of the source at the moment
/// the clock started. A window that changed while the encoder opened and then stands still delivers nothing more (the capture delivers on change), so without
/// it the recording would show the older slot-0 picture until the next change (L-223). It is used at most once, for slot 1, and only when no picture produced
/// after arming is ready for that slot and it differs from slot 0 (see `live_producer`); every other warm-up picture is returned to the pool and counted.
#[derive(Default)]
struct WarmUp {
    newest: Option<(Vec<u8>, Option<Instant>)>,
    /// warm-up pictures returned to the pool (the report's `warmup_discarded`)
    discarded: u64,
}

impl WarmUp {
    /// A picture produced before arming: it replaces the held one when it is not older (pictures without a stamp count in order of arrival).
    fn discard(&mut self, data: Vec<u8>, at: Option<Instant>, pool: &BufferPool) {
        let newer = match (&self.newest, at) {
            (Some((_, Some(held))), Some(new)) => new >= *held,
            _ => true,
        };
        let loser = if newer {
            self.newest.replace((data, at)).map(|(d, _)| d)
        } else {
            Some(data)
        };
        if let Some(d) = loser {
            pool.put(d);
            self.discarded += 1;
        }
    }

    /// The held picture, if any, for the caller to use or to give back with [`WarmUp::give_back`].
    fn take(&mut self) -> Option<Vec<u8>> {
        self.newest.take().map(|(d, _)| d)
    }

    /// A taken picture that is not used after all: returned and counted.
    fn give_back(&mut self, data: Vec<u8>, pool: &BufferPool) {
        pool.put(data);
        self.discarded += 1;
    }

    /// The end of the recording or of the start-up: whatever is still held is returned and counted.
    fn release(&mut self, pool: &BufferPool) {
        if let Some(d) = self.take() {
            self.give_back(d, pool);
        }
    }
}

/// L-223, decided once when slot 1 (the open slot of `slots`) is about to close at `deadline`: slot 1 shows the source as it was when the clock started. When
/// no picture produced after arming is ready for it, that is the newest warm-up picture - unless it shows slot 0 again (then the writer's repeat is exactly
/// right). Used at most once; it fills a slot that would otherwise be a repeat, so it adds no carry that would not happen anyway (D-171). If the queue already
/// holds [`MAX_PENDING`] later pictures, it is one longer only until `close_slot` takes this one. Known limit (Task 028 review, round 4): a stale picture
/// (`at` < t0) that reaches the slot loop only after the drain and the alignment (a backlog longer than ~750 ms) is ready for slot 1 and wins over this one.
/// Returns whether the warm-up picture was carried; otherwise a held one is returned to the pool and counted.
fn carry_warm_up(
    slots: &mut Slots,
    warm: &mut WarmUp,
    slot0: &[u8],
    slot0_fp: u64,
    dedup: &mut DedupStats,
    deadline: Instant,
    pool: &BufferPool,
) -> bool {
    let Some(w) = warm.take() else {
        return false;
    };
    let fp = fingerprint(&w, slots.width * 4);
    if slots.ready_before(deadline) != 0 || (fp == slot0_fp && dedup.same(slot0, &w)) {
        warm.give_back(w, pool);
        return false;
    }
    if trace::enabled() {
        trace::emit(
            Stage::Offered,
            trace::picture_id(&w, slots.width),
            slots.slot as i64,
            0,
            -1,
        );
    }
    slots.queue.push_front(Pending {
        data: w,
        at: None,
        fp,
    });
    true
}

/// The intake of the slot stage once it runs: [`Slots::offer`], and when that set aside the only picture of slot 1 (L-371), the picture buffer that was kept
/// only in case slot 1 had none of its own goes back to the pool - the newest warm-up picture (counted as discarded), or without one the copy of slot 0. So the
/// number of live picture buffers does not grow and nothing new is allocated.
/// While slot 1 is open, a picture from before the axis is still warm-up: the source's own stages can hand one over a moment after the last look at them, and
/// it must not take slot 1 from the first fresh one (L-384; before, a known limit of L-223).
fn offer_live(
    slots: &mut Slots,
    warm: &mut WarmUp,
    slot0: &mut Vec<u8>,
    data: Vec<u8>,
    at: Option<Instant>,
    pool: &BufferPool,
    superseded: &mut u64,
) {
    if slots.is_older_than_the_axis(at) {
        if slots.held.is_some() {
            warm.give_back(data, pool); // slot 1 has its own picture: nothing older is needed any more
        } else {
            warm.discard(data, at, pool);
        }
        return;
    }
    if slots.offer(data, at, pool, superseded) {
        match warm.take() {
            Some(w) => warm.give_back(w, pool),
            None => pool.put(std::mem::take(slot0)),
        }
    }
}

/// One picture waiting for a slot.
struct Pending {
    data: Vec<u8>,
    /// when the capture produced it (the FIRST delivery of this picture); `None`: it belongs to whatever slot is open
    at: Option<Instant>,
    fp: u64,
}

/// The pictures waiting for the recorder's time slots (live sources). It is a small, bounded smoothing queue, not a "newest wins" cell.
///
/// Why: a window shown through the compositor does not arrive at an even pace. Measured (Task 028, 1080p60 test window, 144 Hz display): the first delivery of
/// consecutive pictures is up to ~11 ms off its ideal moment (quantisation to the display refresh plus callback jitter) while a slot is 16.7 ms; a source that
/// runs at the output rate has no phase margin, so two pictures fell into one slot and the next slot got none: ONE UNIQUE PICTURE LOST AND ONE REPEATED (0.6-31 %
/// per run, every picture having been displayed and delivered). Therefore:
///  * deliveries that look identical to the newest waiting picture (the compositor delivers the same picture again at every refresh) replace it (newest copy
///    kept, earliest stamp kept) - nothing is lost, nothing is counted as a loss (`merged`);
///  * a slot takes the OLDEST picture that was produced before it ended; a second picture of the same slot simply waits for the next slot (at most one
///    slot late, order preserved) instead of being thrown away;
///  * only when MORE THAN TWO different pictures are ready for one slot (the source is faster than the output, or the recorder stalled) are the oldest ones
///    dropped and counted (`superseded`: intended selection / thinning); the queue never holds more than [`MAX_PENDING`] pictures;
///  * one exception, for slot 1 only (L-371): when the recorder wakes up late just after the start, the later pictures would push out the ONLY picture produced
///    inside slot 1, and slot 1 would be left with an older warm-up picture. That one picture is set aside (`held`) until slot 1 closes, in the place of the
///    buffer that was kept only for that case (see [`offer_live`]). Later slots have no such rule.
///
/// A picture is never used before it was produced (the stamp decides, not the moment the recorder's thread got to look); one stamped later than the
/// closing slot waits. Pictures without a stamp belong to the open slot.
#[derive(Default)]
struct Slots {
    queue: std::collections::VecDeque<Pending>,
    /// picture width and the index of the open slot: only used to fingerprint and to label trace events (Task 028)
    width: usize,
    slot: u64,
    /// identical deliveries that replaced an earlier copy of the same picture (or repeated the picture the previous slot took)
    merged: u64,
    /// fingerprint of the picture the last closed slot took: a compositor repeat of it that arrives AFTER the slot closed is not a new picture
    last_fp: Option<u64>,
    /// An exact copy of that picture (the original goes to the encoder queue and is gone when the repeat arrives). One buffer, allocated at the first
    /// slot and reused: the whole memory cost of the exact comparison. It is private - never handed to the pool - so a reused pool buffer cannot change it.
    last: Vec<u8>,
    stats: DedupStats,
    /// L-371: (`t0`, end of slot 1) from the start of the slot stage until slot 1 closes
    first_slot: Option<(Instant, Instant)>,
    /// L-371: the only picture produced inside slot 1, set aside instead of being pushed out of the queue
    held: Option<Pending>,
}

impl Slots {
    /// The slot grid starts at `t0` and slot 1 is open (L-371: until it closes, its only picture is protected).
    fn open_first_slot(&mut self, t0: Instant, fps: Fps) {
        self.first_slot = Some((t0, t0 + Duration::from_nanos(fps.frame_start_ns(1))));
    }

    /// Whether a picture stamped `at` was produced before the axis, asked while slot 1 is open.
    fn is_older_than_the_axis(&self, at: Option<Instant>) -> bool {
        matches!((self.first_slot, at), (Some((t0, _)), Some(a)) if a < t0)
    }

    /// Whether `old`, about to be pushed out of the full queue while a picture stamped `incoming` arrives, is the only picture produced inside slot 1: its
    /// stamp lies in [`t0`, end) and every picture that would stay is stamped at or after the end. A picture without a stamp proves nothing either way.
    fn is_only_picture_of_slot_1(&self, old: &Pending, incoming: Option<Instant>) -> bool {
        let Some((t0, end)) = self.first_slot else {
            return false;
        };
        self.held.is_none()
            && old.at.is_some_and(|a| a >= t0 && a < end)
            && self
                .queue
                .iter()
                .map(|p| p.at)
                .chain([incoming])
                .all(|a| a.is_some_and(|a| a >= end))
    }

    /// Pictures still waiting when the recording ends (the queue and a picture set aside for slot 1).
    fn pending(&self) -> u64 {
        self.queue.len() as u64 + u64::from(self.held.is_some())
    }

    /// A picture received from the source. Returns true when it made the slot stage set the only picture of slot 1 aside (L-371).
    fn offer(
        &mut self,
        data: Vec<u8>,
        at: Option<Instant>,
        pool: &BufferPool,
        superseded: &mut u64,
    ) -> bool {
        let tracing = trace::enabled();
        let id = if tracing {
            trace::picture_id(&data, self.width)
        } else {
            -1
        };
        if tracing {
            trace::emit(
                Stage::Offered,
                id,
                self.slot as i64,
                0,
                at.map_or(-1, trace::since_epoch_ns),
            );
        }
        let fp = fingerprint(&data, self.width * 4);
        if self.queue.is_empty() && self.last_fp == Some(fp) && self.stats.same(&self.last, &data) {
            // a repeated delivery of the picture the previous slot already took (equal sparse fingerprint AND equal contents): nothing new, nothing lost
            // (the slot that has nothing new is a counted repeat). A picture whose fingerprint matches but whose contents differ is a NEW picture.
            if tracing {
                trace::emit(Stage::Superseded, id, self.slot as i64, id, 1);
            }
            pool.put(data);
            self.merged += 1;
            return false;
        }
        if let Some(back) = self.queue.back_mut()
            && back.fp == fp
            && self.stats.same(&back.data, &data)
        {
            // the same picture again (equal contents): the newest copy replaces the older one, the first stamp (when the picture was produced) stays
            let old = std::mem::replace(&mut back.data, data);
            if tracing {
                trace::emit(
                    Stage::Superseded,
                    trace::picture_id(&old, self.width),
                    self.slot as i64,
                    id,
                    0,
                );
            }
            pool.put(old);
            self.merged += 1;
            return false;
        }
        let mut set_aside = false;
        if self.queue.len() >= MAX_PENDING
            && let Some(old) = self.queue.pop_front()
        {
            if self.is_only_picture_of_slot_1(&old, at) {
                self.held = Some(old);
                set_aside = true;
            } else {
                if tracing {
                    trace::emit(
                        Stage::Superseded,
                        trace::picture_id(&old.data, self.width),
                        self.slot as i64,
                        -1,
                        0,
                    );
                }
                pool.put(old.data);
                *superseded += 1;
            }
        }
        self.queue.push_back(Pending { data, at, fp });
        set_aside
    }

    /// How many waiting pictures (from the oldest) were produced before `deadline`, i.e. are candidates for the slot that ends then.
    fn ready_before(&self, deadline: Instant) -> usize {
        self.queue
            .iter()
            .take_while(|p| p.at.is_none_or(|t| t < deadline))
            .count()
    }

    /// The slot that ends at `deadline` closes: the oldest picture produced before it (see the type documentation), or `None` (the writer repeats).
    fn close_slot(
        &mut self,
        deadline: Instant,
        pool: &BufferPool,
        superseded: &mut u64,
    ) -> Option<Vec<u8>> {
        // slot 1 is decided now: the picture set aside for it is its oldest candidate again (one longer than MAX_PENDING only until it is taken below)
        self.first_slot = None;
        if let Some(p) = self.held.take() {
            self.queue.push_front(p);
        }
        let mut ready = self.ready_before(deadline);
        // more than two pictures for one slot: the source is faster than the output (or the recorder stalled): keep the newest two, count the rest
        while ready > 2 {
            if let Some(old) = self.queue.pop_front() {
                if trace::enabled() {
                    trace::emit(
                        Stage::Superseded,
                        trace::picture_id(&old.data, self.width),
                        self.slot as i64,
                        -2,
                        0,
                    );
                }
                pool.put(old.data);
                *superseded += 1;
            }
            ready -= 1;
        }
        let chosen = if ready == 0 {
            None
        } else {
            self.queue.pop_front().map(|p| {
                self.last_fp = Some(p.fp);
                if self.queue.is_empty() {
                    // The copy matters only while the queue is empty: with a newer picture waiting, a repeat is compared with THAT picture (`offer`), and
                    // when it is taken in its turn, it is copied then.
                    let t = Instant::now();
                    self.last.clear();
                    self.last.extend_from_slice(&p.data);
                    let ns = u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    self.stats.retain_copies += 1;
                    self.stats.retain_ns_total = self.stats.retain_ns_total.saturating_add(ns);
                    self.stats.retain_ns_max = self.stats.retain_ns_max.max(ns);
                }
                // (with a newer picture still waiting, `offer` compares a repeat with THAT picture; `last` is read only while the queue is empty, and the
                // pop that empties the queue always refreshes it)
                p.data
            })
        };
        if trace::enabled() {
            let id = chosen
                .as_deref()
                .map_or(-1, |d| trace::picture_id(d, self.width));
            trace::emit(Stage::Chosen, id, self.slot as i64, 0, 0);
        }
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
    // a session whose manifest says it never reached "recording" holds warm-up material only: it is never rebuilt into a clip (L-291). A folder without a
    // manifest, with a damaged one or with one that says "recording" is recovered as before (the safe direction is to keep).
    if let Ok((l, _)) = SegmentLedger::load_manifest(
        &dir.join("manifest.txt"),
        LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        },
    ) && l.phase() != Phase::Recording
    {
        return Err(RecError(
            "the session never reached the recording state: its files are warm-up material, not a recording".into(),
        ));
    }
    let pcm = pcm_paths(dir, audio_tracks);
    // a captured recording (Task 029) wrote the format of its raw tracks next to them; without that file the tracks are the synthetic mono ones
    let (sample_rate, channels) = match fs::read_to_string(dir.join(AUDIO_FORMAT_FILE)) {
        Err(_) => (sample_rate, 1),
        Ok(t) => {
            let f: Vec<&str> = t.split_whitespace().collect();
            match (
                f.first(),
                f.get(1).and_then(|v| v.parse::<u32>().ok()),
                f.get(2).and_then(|v| v.parse::<u32>().ok()),
            ) {
                (Some(&"s16le"), Some(r), Some(c))
                    if (8_000..=192_000).contains(&r) && (1..=8).contains(&c) =>
                {
                    (r, c)
                }
                _ => {
                    return Err(RecError(format!(
                        "{AUDIO_FORMAT_FILE} is not understood: {t:?}"
                    )));
                }
            }
        }
    };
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
        channels,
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
            encoder_ready_ms: 0,
            audio_write_limit_bytes: None,
            hold_writer_until_source_done: false,
            audio_drift_correction: true,
            audio_placement_smoothing: true,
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

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_picture_is_never_used_before_it_was_produced() {
        let pool = BufferPool::new(4, 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = Slots::default();
        s.offer(pic(1), Some(t0 + ms(5)), &pool, &mut sup);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(pic(1)));
        // produced inside slot 3, received while slot 2 closes: slot 2 must repeat, slot 3 gets it
        s.offer(pic(9), Some(t0 + ms(70)), &pool, &mut sup);
        assert_eq!(
            s.close_slot(t0 + ms(66), &pool, &mut sup),
            None,
            "a picture of slot 3 is not slot 2's"
        );
        assert_eq!(s.close_slot(t0 + ms(99), &pool, &mut sup), Some(pic(9)));
        assert_eq!(sup, 0, "nothing was dropped");
    }

    #[test]
    fn two_different_pictures_of_one_slot_are_both_kept_in_order() {
        // The case that lost a unique picture before Task 028: the first deliveries of two consecutive pictures fall into ONE slot (jitter of the
        // display path), the next slot gets none. Now the second waits for the next slot: no loss, same order, at most one slot late.
        let pool = BufferPool::new(4, 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = Slots::default();
        s.offer(pic(1), Some(t0 + ms(5)), &pool, &mut sup);
        s.offer(pic(2), Some(t0 + ms(25)), &pool, &mut sup);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(pic(1)));
        assert_eq!(s.close_slot(t0 + ms(66), &pool, &mut sup), Some(pic(2)));
        assert_eq!(s.close_slot(t0 + ms(99), &pool, &mut sup), None);
        assert_eq!(sup, 0, "no picture was dropped, none counted as superseded");
    }

    #[test]
    fn a_delivery_identical_to_the_waiting_picture_replaces_it_and_is_not_a_loss() {
        let pool = BufferPool::new(4, 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = Slots::default();
        // the compositor delivers the same picture at every refresh
        s.offer(pic(1), Some(t0 + ms(5)), &pool, &mut sup);
        s.offer(pic(1), Some(t0 + ms(12)), &pool, &mut sup);
        s.offer(pic(1), Some(t0 + ms(19)), &pool, &mut sup);
        assert_eq!(s.queue.len(), 1, "one picture, not three");
        assert_eq!(s.merged, 2);
        assert_eq!(sup, 0, "merging identical deliveries is not a drop");
        assert_eq!(pool.idle(), 2, "the replaced copies went back to the pool");
        // the stamp of the picture is the FIRST delivery: it is ready for a slot that ended 10 ms after it appeared
        assert_eq!(s.close_slot(t0 + ms(10), &pool, &mut sup), Some(pic(1)));
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), None);
    }

    #[test]
    fn more_than_two_ready_pictures_are_thinned_and_counted_and_the_queue_stays_bounded() {
        let pool = BufferPool::new(8, 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = Slots::default();
        // a source faster than the output: four different pictures before the slot ends. The queue holds at most MAX_PENDING (the first is pushed out: counted).
        for (i, tag) in [1u8, 2, 3, 4].into_iter().enumerate() {
            s.offer(pic(tag), Some(t0 + ms(1 + i as u64)), &pool, &mut sup);
            assert!(s.queue.len() <= MAX_PENDING);
        }
        assert_eq!(sup, 1, "picture 1 was pushed out by the bound");
        // three are ready: the oldest is thinned (counted), then the older of the newest two is taken; the newest one waits
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(pic(3)));
        assert_eq!(sup, 2);
        assert_eq!(s.close_slot(t0 + ms(66), &pool, &mut sup), Some(pic(4)));
        // a long burst never grows the queue
        for tag in 10..60u8 {
            s.offer(pic(tag), Some(t0 + ms(70)), &pool, &mut sup);
            assert!(s.queue.len() <= MAX_PENDING);
        }
        assert_eq!(sup, 2 + 47, "every picture beyond the bound is counted");
    }

    #[test]
    fn a_repeat_of_the_picture_the_previous_slot_took_is_not_a_new_picture() {
        // the compositor repeats picture 1 AFTER its slot closed: it must not take the next slot and push picture 2 back (the carry that thins pictures later)
        let pool = BufferPool::new(4, 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = Slots::default();
        s.offer(pic(1), Some(t0 + ms(5)), &pool, &mut sup);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(pic(1)));
        s.offer(pic(1), Some(t0 + ms(36)), &pool, &mut sup); // late repeat
        s.offer(pic(2), Some(t0 + ms(40)), &pool, &mut sup);
        assert_eq!(s.merged, 1);
        assert_eq!(s.queue.len(), 1, "only the new picture waits");
        assert_eq!(s.close_slot(t0 + ms(66), &pool, &mut sup), Some(pic(2)));
        assert_eq!(sup, 0);
    }

    // ---- Task 028 round 3, L-220: the sparse fingerprint is a pre-filter, equality is decided by the contents ----

    const LW: usize = 1280;
    const LH: usize = 720;

    /// A flat grey 1280x720 BGRA picture: every sparse-fingerprint sample reads the same words.
    fn flat() -> Vec<u8> {
        let mut v = vec![0u8; LW * LH * 4];
        for p in v.as_chunks_mut::<4>().0 {
            *p = [64, 64, 64, 255];
        }
        v
    }

    fn slots_for_large() -> Slots {
        Slots {
            width: LW,
            ..Slots::default()
        }
    }

    /// Sets the pixel (x, y) to white.
    fn poke(v: &mut [u8], x: usize, y: usize) {
        let o = (y * LW + x) * 4;
        v[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
    }

    #[test]
    fn the_sparse_fingerprint_really_misses_changes_between_its_rows_and_columns() {
        // the premise of every test below: these pairs are DIFFERENT pictures with the SAME sparse fingerprint
        let a = flat();
        let mut b = flat();
        poke(&mut b, 7, 5); // row 5 is not a multiple of the row step (11), column 7 is not on the word grid
        assert_ne!(a, b);
        assert_eq!(fingerprint(&a, LW * 4), fingerprint(&b, LW * 4));
        // rows are sampled at multiples of 11 (297 and 308): an 8 x 8 object strictly between them is invisible to the fingerprint
        let mut d = flat();
        for y in 298..307 {
            for x in 401..409 {
                poke(&mut d, x, y);
            }
        }
        assert_ne!(a, d);
        assert_eq!(fingerprint(&a, LW * 4), fingerprint(&d, LW * 4));
    }

    #[test]
    fn the_local_pattern_is_invisible_to_the_real_fingerprint_at_every_tested_size() {
        use crate::synthetic::fill_local_bgra;
        for (w, h) in [(1920usize, 1080usize), (1280, 720), (640, 360)] {
            let mut a = vec![0u8; w * h * 4];
            let mut b = vec![0u8; w * h * 4];
            assert!(fill_local_bgra(&mut a, w, h, 1000));
            assert!(fill_local_bgra(&mut b, w, h, 1001));
            assert_ne!(a, b, "{w}x{h}: different pictures");
            assert_eq!(
                fingerprint(&a, w * 4),
                fingerprint(&b, w * 4),
                "{w}x{h}: the sparse fingerprint must not see the local cells"
            );
        }
    }

    #[test]
    fn a_single_changed_pixel_outside_the_sample_grid_after_a_taken_picture_is_a_new_picture() {
        let pool = BufferPool::new(4, LW * LH * 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = slots_for_large();
        let a = flat();
        let mut b = flat();
        poke(&mut b, 7, 5);
        s.offer(a.clone(), Some(t0 + ms(5)), &pool, &mut sup);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(a.clone()));
        // the next delivery differs from the taken picture only in one pixel the fingerprint never reads
        s.offer(b.clone(), Some(t0 + ms(40)), &pool, &mut sup);
        assert_eq!(
            s.merged, 0,
            "a changed picture must not be discarded as a repeat"
        );
        assert_eq!(s.stats.fingerprint_collisions, 1);
        assert_eq!(s.close_slot(t0 + ms(66), &pool, &mut sup), Some(b.clone()));
        // and a genuine repeat of it is still recognised (exact contents)
        s.offer(b.clone(), Some(t0 + ms(70)), &pool, &mut sup);
        assert_eq!(s.merged, 1);
        assert_eq!(sup, 0);
    }

    #[test]
    fn a_small_object_changing_between_waiting_pictures_keeps_both_pictures() {
        let pool = BufferPool::new(4, LW * LH * 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = slots_for_large();
        let a = flat();
        let mut d = flat();
        for y in 298..307 {
            for x in 401..409 {
                poke(&mut d, x, y);
            }
        }
        assert_eq!(fingerprint(&a, LW * 4), fingerprint(&d, LW * 4));
        s.offer(a.clone(), Some(t0 + ms(5)), &pool, &mut sup);
        s.offer(d.clone(), Some(t0 + ms(8)), &pool, &mut sup); // the previous code replaced `a` with `d`: `a` was never recorded
        assert_eq!(s.queue.len(), 2, "both pictures wait for their own slot");
        assert_eq!(s.merged, 0);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(a));
        assert_eq!(s.close_slot(t0 + ms(66), &pool, &mut sup), Some(d));
        assert_eq!(sup, 0);
    }

    #[test]
    fn a_counter_in_the_gaps_of_the_grid_is_recorded_picture_by_picture() {
        use crate::synthetic::{fill_local_bgra, read_local_index};
        let pool = BufferPool::new(6, LW * LH * 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = slots_for_large();
        let mut seen = Vec::new();
        let mut buf = vec![0u8; LW * LH * 4];
        let mut first_fp = None;
        for n in 0..12u32 {
            assert!(fill_local_bgra(&mut buf, LW, LH, 1000 + n));
            let fp = fingerprint(&buf, LW * 4);
            assert_eq!(
                *first_fp.get_or_insert(fp),
                fp,
                "all counter pictures share one fingerprint"
            );
            // every picture is delivered three times (the compositor refreshes faster than the counter changes), one slot per picture
            for r in 0..3u64 {
                s.offer(
                    buf.clone(),
                    Some(t0 + ms(33 * u64::from(n) + 2 + r * 3)),
                    &pool,
                    &mut sup,
                );
            }
            let got = s
                .close_slot(t0 + ms(33 * (u64::from(n) + 1)), &pool, &mut sup)
                .expect("a picture for every slot");
            seen.push(read_local_index(LH, |x, y| got[(y * LW + x) * 4]));
        }
        let want: Vec<_> = (0..12u32).map(|n| Some(1000 + n)).collect();
        assert_eq!(
            seen, want,
            "every counter value reaches the recording, in order"
        );
        assert_eq!(sup, 0);
        assert_eq!(
            s.merged, 24,
            "only the true repeats (2 of 3 deliveries) were merged"
        );
        assert!(s.stats.fingerprint_collisions >= 11);
    }

    #[test]
    fn identical_deliveries_are_merged_and_cost_one_exact_comparison_each() {
        let pool = BufferPool::new(4, LW * LH * 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = slots_for_large();
        let a = flat();
        s.offer(a.clone(), Some(t0 + ms(5)), &pool, &mut sup);
        s.offer(a.clone(), Some(t0 + ms(9)), &pool, &mut sup);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(a.clone()));
        s.offer(a.clone(), Some(t0 + ms(40)), &pool, &mut sup);
        assert_eq!(s.merged, 2);
        assert_eq!(s.stats.exact_compares, 2);
        assert_eq!(s.stats.fingerprint_collisions, 0);
        assert_eq!(s.stats.retain_copies, 1);
        assert!(s.queue.is_empty());
    }

    #[test]
    fn the_exact_comparison_tells_every_kind_of_difference_apart() {
        // an independent reference (byte by byte), so the test does not compare the implementation with itself
        let reference =
            |a: &[u8], b: &[u8]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x == y);
        // lengths around word (8) and page (4096) boundaries and a whole 1080p BGRA picture; a difference of one bit at the first, a middle and the last
        // byte; equal copies; a longer buffer with an equal prefix
        for len in [
            0usize,
            1,
            7,
            8,
            9,
            4095,
            4096,
            4097,
            8191,
            8192,
            8193,
            12_345,
            1920 * 1080 * 4,
        ] {
            let a: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
            assert!(same_bytes(&a, &a.clone()), "len {len}");
            for at in [0usize, len / 2, len.saturating_sub(1)] {
                if len == 0 {
                    continue;
                }
                let mut b = a.clone();
                b[at] ^= 0x01;
                assert!(!same_bytes(&a, &b), "len {len} diff at {at}");
                assert_eq!(same_bytes(&a, &b), reference(&a, &b));
            }
            let mut longer = a.clone();
            longer.push(0);
            assert!(!same_bytes(&a, &longer), "len {len} vs +1");
            assert!(!same_bytes(&longer, &a), "len +1 vs {len}");
        }
        // the statistics around it: an equal pair is not a collision, a different pair with an equal sparse fingerprint is one
        let mut st = DedupStats::default();
        let a = vec![0x40u8; 1920 * 1080 * 4];
        let mut b = a.clone();
        b[1920 * 4 * 7 + 100] = 0x41; // row 7 is not sampled by the sparse fingerprint
        assert_eq!(fingerprint(&a, 1920 * 4), fingerprint(&b, 1920 * 4));
        assert!(st.same(&a, &a.clone()));
        assert!(!st.same(&a, &b));
        assert_eq!((st.exact_compares, st.fingerprint_collisions), (2, 1));
    }

    #[test]
    fn a_late_repeat_of_an_older_picture_while_a_newer_one_waits_is_kept_not_dropped() {
        // slot takes picture a while b waits; a late repeat of `a` is not a repeat of the newest picture (b), so it is kept and waits behind b (a counted
        // repeat of content, never a lost picture)
        let pool = BufferPool::new(4, LW * LH * 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = slots_for_large();
        let a = flat();
        let mut b = flat();
        poke(&mut b, 7, 5);
        s.offer(a.clone(), Some(t0 + ms(5)), &pool, &mut sup);
        s.offer(b.clone(), Some(t0 + ms(20)), &pool, &mut sup);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(a.clone()));
        s.offer(a.clone(), Some(t0 + ms(40)), &pool, &mut sup);
        assert_eq!(
            s.queue.len(),
            2,
            "the late repeat of the older picture is kept (not provably a repeat of the newest)"
        );
        assert_eq!(s.merged, 0);
    }

    #[test]
    fn pictures_of_different_size_are_never_the_same_picture() {
        let mut st = DedupStats::default();
        assert!(!st.same(&[1u8; 64], &[1u8; 68]));
        assert!(!st.same(&[], &[1u8]));
        assert!(st.same(&[], &[]));
        assert!(st.same(&[3u8; 16], &[3u8; 16]));
        assert_eq!(st.fingerprint_collisions, 2);
    }

    #[test]
    fn a_reused_pool_buffer_cannot_change_what_a_repeat_is_compared_with() {
        let pool = BufferPool::new(4, LW * LH * 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = slots_for_large();
        let a = flat();
        s.offer(a.clone(), Some(t0 + ms(5)), &pool, &mut sup);
        let taken = s.close_slot(t0 + ms(33), &pool, &mut sup).expect("picture");
        // the encoder is done with the buffer, the pool hands it out again and the source overwrites it with something else
        let mut reused = taken;
        reused.fill(0xEE);
        pool.put(reused);
        // a repeat of the ORIGINAL picture is still a repeat; a picture equal to the overwritten buffer is a new one
        s.offer(a.clone(), Some(t0 + ms(40)), &pool, &mut sup);
        assert_eq!(s.merged, 1);
        s.offer(vec![0xEE; LW * LH * 4], Some(t0 + ms(45)), &pool, &mut sup);
        assert_eq!(s.merged, 1);
        assert_eq!(s.queue.len(), 1);
    }

    #[test]
    fn a_late_changed_picture_after_a_stall_is_still_recorded() {
        // the slot stage is late (stall): the changed picture arrives only after several slots closed with nothing new; it must not be lost as a repeat
        let pool = BufferPool::new(4, LW * LH * 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = slots_for_large();
        let a = flat();
        let mut b = flat();
        poke(&mut b, 3, 9);
        s.offer(a.clone(), Some(t0 + ms(5)), &pool, &mut sup);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), Some(a));
        for k in 2..6u64 {
            assert_eq!(s.close_slot(t0 + ms(33 * k), &pool, &mut sup), None);
        }
        s.offer(b.clone(), Some(t0 + ms(33 * 5 + 4)), &pool, &mut sup);
        assert_eq!(s.close_slot(t0 + ms(33 * 6), &pool, &mut sup), Some(b));
        assert_eq!(s.merged, 0);
    }

    #[test]
    fn an_unstamped_picture_belongs_to_the_open_slot() {
        let pool = BufferPool::new(4, 4);
        let mut sup = 0u64;
        let mut s = Slots::default();
        let end = Instant::now() + ms(33);
        s.offer(pic(3), None, &pool, &mut sup);
        assert_eq!(s.close_slot(end, &pool, &mut sup), Some(pic(3)));
        assert_eq!(s.close_slot(end, &pool, &mut sup), None);
    }

    #[test]
    fn the_fingerprint_tells_a_new_picture_from_a_repeat() {
        // too small for sampling: hashed completely
        assert_eq!(fingerprint(&pic(1), 0), fingerprint(&pic(1), 0));
        assert_ne!(fingerprint(&pic(1), 0), fingerprint(&pic(2), 0));
        // a real-sized picture: 640x64, rows of 2560 bytes
        let (w, h) = (640usize, 64usize);
        let mut a = vec![7u8; w * h * 4];
        let b = a.clone();
        assert_eq!(fingerprint(&a, w * 4), fingerprint(&b, w * 4));
        a[0] = 8; // first row, first word: always sampled
        assert_ne!(fingerprint(&a, w * 4), fingerprint(&b, w * 4));
        // a different size is a different picture even when the sampled words agree
        assert_ne!(
            fingerprint(&vec![7u8; w * 4 * 70], w * 4),
            fingerprint(&vec![7u8; w * 4 * 80], w * 4)
        );
    }

    #[test]
    fn the_grid_offset_keeps_the_open_slot_around_now_for_any_phase() {
        let dt = 16_666_667i128;
        // exact boundaries: elapsed exactly on a boundary opens the next slot (off == elapsed)
        assert_eq!(grid_offset_ns(0, 0, dt), 0);
        assert_eq!(grid_offset_ns(dt, 0, dt), dt);
        assert_eq!(grid_offset_ns(dt - 1, 0, dt), 0);
        // theta later than now: the grid starts BEFORE the first arrival (negative offset), the open slot still contains now
        assert_eq!(grid_offset_ns(5_000_000, 12_000_000, dt), 12_000_000 - dt);
        assert!(grid_offset_ns(5_000_000, 12_000_000, dt) < 0);
        // theta earlier than now, now several slots later (a slow encoder start)
        let off = grid_offset_ns(400_000_000, 3_000_000, dt);
        assert!(off <= 400_000_000 && 400_000_000 < off + dt);
        assert_eq!((off - 3_000_000).rem_euclid(dt), 0);
        // extreme values do not overflow and keep the invariants
        for (e, th) in [
            (0i128, dt - 1),
            (1, 0),
            (i128::from(u64::MAX), 7),
            (500_000_000, dt - 1),
            (123_456_789_012, 8_333_333),
        ] {
            let off = grid_offset_ns(e, th, dt);
            assert!(off <= e && e < off + dt, "e {e} th {th} off {off}");
            assert_eq!((off - th).rem_euclid(dt), 0);
        }
    }

    #[test]
    fn the_phase_from_arrivals_becomes_a_grid_that_keeps_every_arrival_inside_its_own_slot() {
        // arrivals every 16.67 ms with the compositor duplicate 7 ms later; the same arithmetic as the producer (phase -> theta -> grid)
        let dt = 16_666_667u64;
        let first = 0u64;
        let phases: Vec<u64> = [0u64, 7_000_000, 16_666_667, 23_666_667, 33_333_334]
            .iter()
            .map(|a| (a - first) % dt)
            .collect();
        let theta = i128::from(boundary_phase_ns(&phases, dt));
        // now = just after the 5th arrival
        let off = grid_offset_ns(34_000_000, theta, i128::from(dt));
        // each new picture (0, 16.67, 33.33 ms) must fall into its own slot and its duplicate into the SAME slot
        let slot = |t: i128| (t - off).div_euclid(i128::from(dt));
        assert_eq!(slot(0), slot(7_000_000));
        assert_eq!(slot(16_666_667), slot(23_666_667));
        assert_ne!(slot(0), slot(16_666_667));
        assert_ne!(slot(16_666_667), slot(33_333_334));
    }

    #[test]
    fn consecutive_picture_numbers_never_share_a_fingerprint() {
        use crate::synthetic::fill_bgra;
        let (w, h) = (640usize, 360usize);
        let mut seen = std::collections::HashSet::new();
        let mut buf = vec![0u8; w * h * 4];
        for n in 0..3000u32 {
            fill_bgra(&mut buf, w, h, n);
            assert!(
                seen.insert(fingerprint(&buf, w * 4)),
                "picture {n} looks like an earlier one to the fingerprint"
            );
        }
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

    // ---- Task 028, L-225: deterministic replay of the slot stage on a virtual clock ----------------------------------------------------------------
    //
    // The integration test `a_stamped_source_at_the_output_rate_...` runs the real producer thread against a scripted, stamped source; its result also
    // depends on when that thread gets the CPU. Here the SAME delivery schedule is driven through the production slot stage (`Slots`, `WarmUp`,
    // `boundary_phase_ns`, `grid_offset_ns`, `fingerprint`, the exact comparison) by the reading pattern of `live_producer` on a virtual clock: no thread,
    // no sleep, the same result on every run. Stalls of the recorder's thread are injected explicitly.

    /// The pictures of one replay, built once (the slot stage only compares and fingerprints them): the numbered pattern of the integration test at the
    /// smallest size that keeps the SPARSE fingerprint path (>= 512 bytes per row, >= 64 rows), or the local pattern (every picture has the same
    /// fingerprint) at the smallest size that supports it.
    struct Pics {
        w: usize,
        h: usize,
        local: bool,
        v: Vec<Vec<u8>>,
    }

    impl Pics {
        fn new(count: u32, local: bool) -> Pics {
            let (w, h) = if local {
                (crate::synthetic::MIN_WIDTH, 256)
            } else {
                (crate::synthetic::MIN_WIDTH, crate::synthetic::MIN_HEIGHT)
            };
            let v = (0..count)
                .map(|n| {
                    let mut b = vec![0u8; w * h * 4];
                    if local {
                        assert!(crate::synthetic::fill_local_bgra(&mut b, w, h, n));
                    } else {
                        crate::synthetic::fill_bgra(&mut b, w, h, n);
                    }
                    b
                })
                .collect();
            Pics { w, h, local, v }
        }
        /// Eight-byte pictures that are their own number (hashed completely by the fingerprint): for sweeps over many schedules.
        fn tiny(count: u32) -> Self {
            Pics {
                w: 2,
                h: 1,
                local: false,
                v: (0..count)
                    .map(|n| {
                        let mut b = vec![0u8; 8];
                        b[..4].copy_from_slice(&n.to_le_bytes());
                        b
                    })
                    .collect(),
            }
        }
        fn id(&self, d: &[u8]) -> u32 {
            if let Ok(b) = <[u8; 8]>::try_from(d) {
                let [a, b, c, e, ..] = b;
                return u32::from_le_bytes([a, b, c, e]);
            }
            let id = if self.local {
                crate::synthetic::read_local_index(self.h, |x, y| d[(y * self.w + x) * 4])
            } else {
                u32::try_from(trace::picture_id(d, self.w)).ok()
            };
            id.unwrap_or_else(|| panic!("a picture without a readable number"))
        }
    }

    /// The schedule of the integration test's `StampedFeed` (the same arithmetic): picture n at `first + n * period + lag(n)`, never before the previous
    /// picture's last delivery (+0.5 ms), each delivered again after every gap of `dups`. (microseconds after `begin`, picture number), sorted by time.
    fn stamped_schedule(
        hz: f64,
        pictures: u32,
        first_at_us: u64,
        lags_us: &[u64],
        dups_us: &[u64],
    ) -> Vec<(u64, u32)> {
        let period_us = (1_000_000.0 / hz) as u64;
        let mut d = Vec::new();
        let mut last_end = 0u64;
        for n in 0..pictures {
            let nominal =
                first_at_us + u64::from(n) * period_us + lags_us[n as usize % lags_us.len()];
            let at = nominal.max(last_end + 500);
            d.push((at, n));
            last_end = at;
            for g in dups_us {
                d.push((at + g, n));
                last_end = last_end.max(at + g);
            }
        }
        d.sort_by_key(|x| x.0);
        d
    }

    /// The jitter of the integration test: a wandering lag of 0..22 ms (two thirds of a 30 fps slot), at most 6 ms between neighbours.
    const L225_LAGS: [u64; 14] = [
        0, 6_000, 12_000, 18_000, 22_000, 16_000, 10_000, 4_000, 9_000, 15_000, 20_000, 13_000,
        7_000, 2_000,
    ];

    fn l225_schedule() -> Vec<(u64, u32)> {
        stamped_schedule(30.0, 160, 30_000, &L225_LAGS, &[7_000, 14_000])
    }

    #[derive(Debug, Default)]
    struct Replay {
        /// the picture number of every output slot (slot 0 first); a slot without a picture repeats the previous number
        file: Vec<u32>,
        repeats: u64,
        offered: u64,
        superseded: u64,
        merged: u64,
        warmup: u64,
        carried: u64,
        pending: u64,
        /// deliveries the recorder read
        read: u64,
        /// where the slot grid starts (nanoseconds after `begin`)
        t0_ns: u64,
    }

    impl Replay {
        /// every delivery the recorder read is in exactly one place (the identity of the report)
        fn accounted(&self) -> bool {
            self.read == self.offered + self.superseded + self.merged + self.warmup + self.pending
        }
        /// pictures that are not in the file between the first picture of slot 1 and the last one (the gaps of the sequence)
        fn missing(&self) -> u64 {
            self.file
                .windows(2)
                .skip(1)
                .map(|w| u64::from(w[1].saturating_sub(w[0]).saturating_sub(1)))
                .sum()
        }
    }

    /// The reading pattern of `live_producer` on a virtual clock (nanoseconds after `begin`):
    ///  * slot 0 is the first delivery; nothing is read until the encoder is ready (`ready_us`);
    ///  * the warm-up drain: everything delivered before readiness is warm-up; it ends at the first delivery after readiness (bounded: 250 ms);
    ///  * the phase alignment: from that delivery on, up to `ALIGN_PICTURES` different pictures (identical consecutive deliveries are merged), at most
    ///    300 ms after the first; then `t0` from `boundary_phase_ns` / `next_boundary_ns` (the next boundary, L-384); everything produced before it is warm-up;
    ///  * slot k: deliveries are read when they arrive until the boundary, then up to 16 already delivered ones, the warm-up carry for slot 1 (L-223),
    ///    then `close_slot`.
    ///
    /// `stalls` = (start, length) in microseconds after `begin`, sorted, not overlapping: the recorder's thread does not run; it then continues where it
    /// was (overdue boundaries close at once, each after reading at most 16 deliveries). Stamps are the delivery moments, as in the window capture.
    ///
    /// Model limits (review, Task 028): reading costs no time (in a debug build the real drain of a long start-up backlog takes time, which can move `t0`
    /// by whole slots); stalls are modelled only at readiness and in the slot loop; a source silent for 250 ms after readiness skips the alignment here
    /// (production keeps looking for up to 500 ms); a delivery stamped after the 300 ms alignment age is never read by the alignment here. The tested
    /// schedules (a delivery at least every 33 ms, alignment done by its eight pictures in < 270 ms) never reach these cases.
    fn replay_live(
        pics: &Pics,
        deliveries: &[(u64, u32)],
        ready_us: u64,
        total: u64,
        stalls: &[(u64, u64)],
    ) -> Replay {
        replay_at(fps30(), pics, deliveries, ready_us, total, stalls)
    }

    fn fps30() -> Fps {
        Fps::new(30, 1).unwrap_or_else(|_| unreachable!())
    }

    /// [`replay_live`] with the output rate as a parameter; the slot boundaries are those of the production clock (`Fps::frame_start_ns`).
    fn replay_at(
        fps: Fps,
        pics: &Pics,
        deliveries: &[(u64, u32)],
        ready_us: u64,
        total: u64,
        stalls: &[(u64, u64)],
    ) -> Replay {
        let base = Instant::now();
        let st = |ns: u64| base + Duration::from_nanos(ns);
        let us = |u: u64| u * 1000;
        let wake = |mut t: u64| {
            for &(s, len) in stalls {
                if t >= us(s) && t < us(s + len) {
                    t = us(s + len);
                }
            }
            t
        };
        let (rw, frame) = (pics.w, pics.w * pics.h * 4);
        let pool = BufferPool::new(16, frame);
        let dt = fps.frame_start_ns(1);
        let picture = |n: u32| -> Vec<u8> { pics.v[n as usize].clone() };
        let mut out = Replay::default();
        let mut slots = Slots {
            width: rw,
            ..Slots::default()
        };
        let mut warm = WarmUp::default();
        let mut dedup = DedupStats::default();
        let mut i = 0usize;
        // slot 0
        let (t_first, n0) = deliveries[0];
        let slot0 = picture(n0);
        let slot0_fp = fingerprint(&slot0, rw * 4);
        out.file.push(n0);
        out.offered += 1;
        out.read += 1;
        i += 1;
        // the encoder becomes ready; the warm-up drain
        let mut now = wake(us(ready_us.max(t_first)));
        let drain_from = now;
        let mut carry: Option<(u64, u32)> = None;
        while i < deliveries.len() {
            let (t, n) = deliveries[i];
            if us(t) < drain_from {
                warm.discard(picture(n), Some(st(us(t))), &pool);
            } else if us(t) < drain_from + us(250_000) {
                carry = Some((t, n));
                now = us(t);
            } else {
                break;
            }
            out.read += 1;
            i += 1;
            if carry.is_some() {
                break;
            }
        }
        // the phase alignment
        let mut aligned: Vec<(Vec<u8>, u64, u64)> = Vec::new(); // (data, stamp ns, fingerprint)
        if let Some((t, n)) = carry {
            let d = picture(n);
            let fp = fingerprint(&d, rw * 4);
            aligned.push((d, us(t), fp));
        }
        let mut align_merged = 0u64;
        if let Some(first_at) = aligned.first().map(|a| a.1) {
            while aligned.len() < ALIGN_PICTURES && i < deliveries.len() {
                let (t, n) = deliveries[i];
                // the loop looks at the age of the first arrival at least every 5 ms: past 300 ms it stops before reading a later delivery
                if us(t) > first_at + us(300_000) {
                    now = now.max(first_at + us(300_001));
                    break;
                }
                now = us(t);
                let d = picture(n);
                let fp = fingerprint(&d, rw * 4);
                out.read += 1;
                i += 1;
                if let Some(last) = aligned.last_mut()
                    && last.2 == fp
                    && dedup.same(&last.0, &d)
                {
                    last.0 = d;
                    align_merged += 1;
                } else {
                    aligned.push((d, us(t), fp));
                }
            }
        }
        let mut t0 = now;
        if let Some(first_at) = aligned.first().map(|a| a.1) {
            let phases: Vec<u64> = aligned.iter().map(|a| (a.1 - first_at) % dt).collect();
            let theta = i128::from(boundary_phase_ns(&phases, dt));
            let off = next_boundary_ns(i128::from(now - first_at), theta, i128::from(dt));
            t0 = u64::try_from(i128::from(first_at) + off).unwrap_or(0);
            for (d, at, _) in aligned {
                warm.discard(d, Some(st(at)), &pool);
            }
            while let Some(&(t, n)) = deliveries.get(i).filter(|x| us(x.0) < t0) {
                warm.discard(picture(n), Some(st(us(t))), &pool);
                out.read += 1;
                i += 1;
            }
            now = wake(t0);
        }
        out.t0_ns = t0;
        slots.open_first_slot(st(t0), fps);
        let mut slot0_copy = slot0.clone();
        // the slots
        for k in 1..total {
            let deadline = t0 + fps.frame_start_ns(k);
            slots.slot = k;
            loop {
                if now >= deadline {
                    break;
                }
                let next = deliveries.get(i).map(|x| us(x.0));
                match next {
                    Some(t) if t < deadline => {
                        let woke = wake(now.max(t));
                        if woke >= deadline {
                            now = woke;
                            break;
                        }
                        now = woke;
                        let (ta, n) = deliveries[i];
                        offer_live(
                            &mut slots,
                            &mut warm,
                            &mut slot0_copy,
                            picture(n),
                            Some(st(us(ta))),
                            &pool,
                            &mut out.superseded,
                        );
                        out.read += 1;
                        i += 1;
                    }
                    _ => {
                        now = wake(deadline);
                        break;
                    }
                }
            }
            for _ in 0..16 {
                match deliveries.get(i) {
                    Some(&(ta, n)) if us(ta) <= now => {
                        offer_live(
                            &mut slots,
                            &mut warm,
                            &mut slot0_copy,
                            picture(n),
                            Some(st(us(ta))),
                            &pool,
                            &mut out.superseded,
                        );
                        out.read += 1;
                        i += 1;
                    }
                    _ => break,
                }
            }
            if k == 1
                && carry_warm_up(
                    &mut slots,
                    &mut warm,
                    &slot0_copy,
                    slot0_fp,
                    &mut dedup,
                    st(deadline),
                    &pool,
                )
            {
                out.carried = 1;
            }
            match slots.close_slot(st(deadline), &pool, &mut out.superseded) {
                Some(d) => {
                    out.file.push(pics.id(&d));
                    out.offered += 1;
                }
                None => {
                    let last = out.file.last().copied().unwrap_or(n0);
                    out.file.push(last);
                    out.repeats += 1;
                }
            }
        }
        warm.release(&pool);
        out.warmup = warm.discarded;
        out.merged = slots.merged + align_merged;
        out.pending = slots.pending();
        out
    }

    /// The exactness that the real-time integration test can only bound: without a stall of the recorder's thread, the jittered, repeated schedule is
    /// recorded picture by picture - nothing thinned, nothing repeated, every picture once and in order, every delivery accounted for - for ANY encoder
    /// start-up (the moment of readiness moves the phase alignment over the whole jitter cycle).
    #[test]
    fn a_jittered_and_repeated_schedule_at_the_output_rate_is_recorded_exactly_for_any_encoder_start()
     {
        let d = l225_schedule();
        let pics = Pics::new(160, false);
        let mut starts: Vec<u64> = (60_000..=1_500_000).step_by(37_000).collect();
        starts.extend([31_000, 45_000, 1_234_567]);
        for ready in starts {
            let r = replay_live(&pics, &d, ready, 90, &[]);
            assert_eq!(r.file.len(), 90, "ready {ready}: {r:?}");
            assert_eq!(
                r.superseded, 0,
                "ready {ready}: nothing may be thinned: {r:?}"
            );
            assert_eq!(
                r.repeats, 0,
                "ready {ready}: nothing may be repeated: {r:?}"
            );
            assert_eq!(r.file[0], 0);
            assert!(
                r.file.windows(2).skip(1).all(|w| w[1] == w[0] + 1),
                "ready {ready}: every picture once, in order: {:?}",
                r.file
            );
            assert!(r.accounted(), "ready {ready}: {r:?}");
            assert!(r.merged > 0, "the repeated deliveries were merged: {r:?}");
        }
    }

    /// The same with pictures that differ ONLY between the rows of the sparse fingerprint (every picture has the same fingerprint: a fingerprint
    /// collision at every delivery): the exact comparison keeps every picture, merges only the true repeats.
    #[test]
    fn a_schedule_whose_pictures_all_collide_in_the_fingerprint_is_recorded_exactly() {
        let d = l225_schedule();
        let pics = Pics::new(160, true);
        for ready in [90_000u64, 410_000, 777_000] {
            let r = replay_live(&pics, &d, ready, 90, &[]);
            assert_eq!(r.superseded, 0, "ready {ready}: {r:?}");
            assert_eq!(r.repeats, 0, "ready {ready}: {r:?}");
            assert!(
                r.file.windows(2).skip(1).all(|w| w[1] == w[0] + 1),
                "ready {ready}: {:?}",
                r.file
            );
            assert!(r.accounted(), "{r:?}");
            // two repeated deliveries per picture, and every read delivery of a recorded picture after slot 0 beyond its first one was merged
            assert!(r.merged >= 2 * 80, "{r:?}");
        }
    }

    /// Larger jitter: a lag that jumps by up to 30 ms between neighbours (nearly a whole slot) - pictures fall into a neighbour's slot and are carried at
    /// most one slot late; still nothing is thinned or lost.
    #[test]
    fn a_lag_jumping_almost_a_whole_slot_carries_pictures_but_loses_none() {
        let d = stamped_schedule(30.0, 160, 30_000, &[0, 30_000, 0, 30_000, 15_000], &[7_000]);
        let pics = Pics::new(160, false);
        for ready in [120_000u64, 333_000, 900_000] {
            let r = replay_live(&pics, &d, ready, 90, &[]);
            assert_eq!(r.superseded, 0, "ready {ready}: {r:?}");
            assert_eq!(r.missing(), 0, "ready {ready}: {:?}", r.file);
            assert!(r.file.windows(2).all(|w| w[1] >= w[0]), "{:?}", r.file);
            assert!(r.accounted(), "{r:?}");
            assert!(r.pending <= MAX_PENDING as u64, "{r:?}");
        }
    }

    /// A picture stamped exactly ON a slot boundary belongs to the next slot (a stamp equal to the deadline is not "before" it).
    #[test]
    fn a_picture_stamped_exactly_on_a_boundary_belongs_to_the_next_slot() {
        let pool = BufferPool::new(4, 4);
        let t0 = Instant::now();
        let mut sup = 0u64;
        let mut s = Slots::default();
        s.offer(pic(1), Some(t0 + ms(33)), &pool, &mut sup);
        assert_eq!(s.ready_before(t0 + ms(33)), 0);
        assert_eq!(s.close_slot(t0 + ms(33), &pool, &mut sup), None);
        assert_eq!(s.close_slot(t0 + ms(66), &pool, &mut sup), Some(pic(1)));
        assert_eq!(sup, 0);
    }

    /// The thinning of a stalled recorder thread (L-225): when the thread does not run for g microseconds it catches up and more pictures wait than the
    /// queue keeps - the DESIGNED, counted answer. For every stall length and phase: the thinned pictures are exactly the pictures missing from the file,
    /// none is silent, order is kept, every delivery is accounted for, each thinned picture leaves at most one repeated slot, and the thinning is bounded by
    /// ceil(g / slot).
    #[test]
    fn a_stall_of_the_recorder_thread_is_thinned_in_order_counted_and_bounded_by_its_length() {
        let d = l225_schedule();
        let pics = Pics::new(160, false);
        let slot_us = 33_334u64;
        let mut seen_thinning = false;
        for len_ms in (0..=600u64).step_by(20) {
            for phase in (0..33_000u64).step_by(6_600) {
                let start = 1_000_000 + phase;
                let stalls = [(start, len_ms * 1000)];
                let r = replay_live(&pics, &d, 150_000, 90, &stalls);
                let ctx = format!("stall {len_ms} ms at {start} us");
                assert!(r.accounted(), "{ctx}: {r:?}");
                assert_eq!(
                    r.missing(),
                    r.superseded,
                    "{ctx}: every missing picture is a counted one: {:?} {r:?}",
                    r.file
                );
                assert!(
                    r.file.windows(2).all(|w| w[1] >= w[0]),
                    "{ctx}: {:?}",
                    r.file
                );
                assert!(r.repeats <= r.superseded, "{ctx}: {r:?}");
                assert!(
                    r.superseded <= (len_ms * 1000).div_ceil(slot_us),
                    "{ctx}: thinning beyond the stall bound: {r:?}"
                );
                if len_ms == 0 {
                    assert_eq!((r.superseded, r.repeats), (0, 0), "{ctx}: {r:?}");
                }
                seen_thinning |= r.superseded > 0;
            }
        }
        assert!(
            seen_thinning,
            "a long stall must thin (otherwise this test proves nothing)"
        );
    }

    /// L-371 (057F), the coordinator's control data: a 30 Hz source with exact stamps, the encoder ready after 266.7 ms, the recorder's thread stopped from
    /// 570 ms (just after t0, about 546.7 ms; slot 1 ends about 580.0 ms; picture 16 is stamped 563.3 ms). Slot 1 has one picture of its own, 16.
    fn l371_replay(pause_us: u64) -> Replay {
        let d = stamped_schedule(30.0, 400, 30_000, &[0], &[]);
        let stalls: &[(u64, u64)] = if pause_us == 0 {
            &[]
        } else {
            &[(570_000, pause_us)]
        };
        // (ready one slot earlier than in 057F: since L-384 the axis starts at the NEXT boundary, so this keeps the control data's t0)
        let r = replay_live(&Pics::tiny(400), &d, 266_667, 90, stalls);
        assert_eq!(r.t0_ns / 100_000, 5_466, "the control data's axis: {r:?}");
        r
    }

    /// The expectations are worked out by hand from the stamps: a slot takes the oldest waiting picture produced before it ends; at most three wait; the
    /// only picture of slot 1 must not be the one given up. After 175 ms pictures 19, 20, 21 wait, so 17 and 18 are lost (counted) and slots 2 and 3 repeat.
    #[test]
    fn a_stall_just_after_the_start_does_not_cost_slot_1_its_only_picture() {
        for (pause_us, expected, thinned) in [
            (0_u64, [16_u32, 17, 18, 19, 20], 0_u64),
            (90_000, [16, 17, 18, 19, 20], 0),
            (100_000, [16, 17, 18, 19, 20], 0),
            (175_000, [16, 16, 16, 19, 20], 2),
        ] {
            let r = l371_replay(pause_us);
            assert!(r.accounted(), "pause {pause_us}: {r:?}");
            assert_eq!(r.file.get(1..6), Some(&expected[..]), "pause {pause_us}");
            assert_eq!(r.carried, 0, "pause {pause_us}: a fresh picture existed");
            assert_eq!(r.superseded, thinned, "pause {pause_us}: {r:?}");
        }
    }

    /// Whatever the length and place of one stall around the start: when the source delivered a picture inside slot 1 and the recorder read it, slot 1
    /// shows a picture produced inside slot 1 (never a warm-up picture, never a later one).
    #[test]
    fn slot_1_shows_a_picture_of_its_own_whenever_the_source_delivered_one() {
        let d = stamped_schedule(30.0, 400, 30_000, &[0], &[]);
        let pics = Pics::tiny(400);
        let slot_ns = fps30().frame_start_ns(1);
        for ready in [62_000_u64, 300_000] {
            for start in (ready..ready + 420_000).step_by(3_000) {
                for len_ms in (0..=600_u64).step_by(7) {
                    let r = replay_live(&pics, &d, ready, 30, &[(start, len_ms * 1000)]);
                    let own: Vec<u32> = d
                        .iter()
                        .filter(|x| x.0 * 1000 >= r.t0_ns && x.0 * 1000 < r.t0_ns + slot_ns)
                        .map(|x| x.1)
                        .collect();
                    let ctx = format!("ready {ready}, stall {len_ms} ms at {start} us");
                    assert!(r.accounted(), "{ctx}: {r:?}");
                    assert!(
                        own.is_empty() || r.file.get(1).is_some_and(|n| own.contains(n)),
                        "{ctx}: slot 1 = {:?}, its own {own:?}",
                        r.file.get(1)
                    );
                }
            }
        }
    }

    /// A slot stage with slot 1 open whose queue holds three pictures (numbers 1, 2, 3) with the given stamps, in nanoseconds relative to `t0`
    /// (`None`: no stamp), and then receives picture 4. Slot 1 ends 33 333 334 ns after `t0`.
    fn l371_overflow(stamps: [Option<i64>; 3], incoming: Option<i64>) -> (Slots, u64, bool) {
        let pool = BufferPool::new(8, 4);
        let t0 = Instant::now() + ms(1_000);
        let at = |o: Option<i64>| {
            o.map(|o| {
                if o < 0 {
                    t0 - Duration::from_nanos(o.unsigned_abs())
                } else {
                    t0 + Duration::from_nanos(o.unsigned_abs())
                }
            })
        };
        let mut s = Slots::default();
        s.open_first_slot(t0, fps30());
        let mut superseded = 0u64;
        for (n, o) in stamps.into_iter().enumerate() {
            assert!(!s.offer(pic(n as u8 + 1), at(o), &pool, &mut superseded));
        }
        let aside = s.offer(pic(4), at(incoming), &pool, &mut superseded);
        assert!(s.queue.len() <= MAX_PENDING);
        (s, superseded, aside)
    }

    #[test]
    fn only_the_single_stamped_picture_of_slot_1_is_set_aside() {
        const END: i64 = 33_333_334; // end of slot 1 (30 frames per second, rounded up like the production clock)
        let later = |n: i64| Some(END + n * 1_000_000);
        let rest = [later(1), later(2)];
        // (stamp of the oldest waiting picture, the other two, the incoming one) -> set aside?
        for (name, oldest, others, incoming, expected) in [
            ("at t0", Some(0), rest, later(3), true),
            ("1 ns before t0: warm-up", Some(-1), rest, later(3), false),
            ("1 ns before the end", Some(END - 1), rest, later(3), true),
            (
                "exactly at the end: next slot",
                Some(END),
                rest,
                later(3),
                false,
            ),
            ("1 ns after the end", Some(END + 1), rest, later(3), false),
            (
                "the others exactly at the end",
                Some(5),
                [Some(END), Some(END)],
                Some(END),
                true,
            ),
            (
                "a second picture of slot 1 waits",
                Some(5),
                [Some(END - 1), later(2)],
                later(3),
                false,
            ),
            (
                "the incoming one is of slot 1",
                Some(5),
                rest,
                Some(END - 1),
                false,
            ),
            ("oldest without a stamp", None, rest, later(3), false),
            ("incoming without a stamp", Some(5), rest, None, false),
            (
                "a waiting one without a stamp",
                Some(5),
                [None, later(2)],
                later(3),
                false,
            ),
            (
                "stamps out of order",
                Some(5),
                [later(2), Some(7)],
                later(3),
                false,
            ),
        ] {
            let (s, superseded, aside) = l371_overflow([oldest, others[0], others[1]], incoming);
            assert_eq!(aside, expected, "{name}");
            assert_eq!(s.held.is_some(), expected, "{name}");
            assert_eq!(superseded, u64::from(!expected), "{name}");
            assert_eq!(
                s.pending(),
                3 + u64::from(expected),
                "{name}: nothing is lost unseen"
            );
        }
    }

    /// One picture can be set aside, once: further overflow thins as before; after slot 1 closed there is no such rule; a repeated delivery never overflows.
    #[test]
    fn a_picture_is_set_aside_once_and_only_while_slot_1_is_open() {
        let pool = BufferPool::new(8, 4);
        let t0 = Instant::now() + ms(1_000);
        let fps = fps30();
        let mut superseded = 0u64;
        let mut s = Slots::default();
        s.open_first_slot(t0, fps);
        for (n, at) in [(1_u8, 10_u64), (2, 40), (3, 70)] {
            assert!(!s.offer(pic(n), Some(t0 + ms(at)), &pool, &mut superseded));
        }
        // the same picture as the newest waiting one: merged, no overflow
        assert!(!s.offer(pic(3), Some(t0 + ms(71)), &pool, &mut superseded));
        assert_eq!((s.queue.len(), superseded, s.merged), (3, 0, 1));
        assert!(s.offer(pic(4), Some(t0 + ms(100)), &pool, &mut superseded));
        for (n, at) in [(5_u8, 130_u64), (6, 160)] {
            assert!(!s.offer(pic(n), Some(t0 + ms(at)), &pool, &mut superseded));
        }
        assert_eq!(
            (superseded, s.pending()),
            (2, 4),
            "pictures 2 and 3 were thinned"
        );
        let end = |k: u64| t0 + Duration::from_nanos(fps.frame_start_ns(k));
        assert_eq!(s.close_slot(end(1), &pool, &mut superseded), Some(pic(1)));
        assert_eq!((s.queue.len(), s.held.is_none()), (3, true));
        // slot 2 is not slot 1: a single picture of its own is pushed out like any other
        let mut s = Slots::default();
        s.open_first_slot(t0, fps);
        assert_eq!(s.close_slot(end(1), &pool, &mut superseded), None);
        for (n, at) in [(1_u8, 40_u64), (2, 70), (3, 100)] {
            assert!(!s.offer(pic(n), Some(t0 + ms(at)), &pool, &mut superseded));
        }
        assert!(!s.offer(pic(4), Some(t0 + ms(130)), &pool, &mut superseded));
    }

    /// The picture set aside takes the place of the buffer that was kept only in case slot 1 had none: the newest warm-up picture, or without one the
    /// copy of slot 0. Either way one buffer goes back to the pool at once and the live buffers do not grow.
    #[test]
    fn setting_a_picture_aside_returns_the_reserve_buffer_of_slot_1() {
        let t0 = Instant::now() + ms(1_000);
        for with_warm_up in [true, false] {
            let pool = BufferPool::new(8, 4);
            let mut warm = WarmUp::default();
            if with_warm_up {
                warm.discard(pic(9), Some(t0 - ms(5)), &pool);
            }
            let mut slot0 = pic(8);
            let mut superseded = 0u64;
            let mut s = Slots::default();
            s.open_first_slot(t0, fps30());
            let live = |s: &Slots, warm: &WarmUp, slot0: &Vec<u8>| {
                s.pending() + u64::from(warm.newest.is_some()) + u64::from(!slot0.is_empty())
            };
            for (n, at) in [(1_u8, 10_u64), (2, 40), (3, 70)] {
                offer_live(
                    &mut s,
                    &mut warm,
                    &mut slot0,
                    pic(n),
                    Some(t0 + ms(at)),
                    &pool,
                    &mut superseded,
                );
            }
            let (before, idle) = (live(&s, &warm, &slot0), pool.idle());
            offer_live(
                &mut s,
                &mut warm,
                &mut slot0,
                pic(4),
                Some(t0 + ms(100)),
                &pool,
                &mut superseded,
            );
            assert!(s.held.is_some(), "warm-up {with_warm_up}");
            // the incoming picture became a live buffer and the reserve left: as many as before it came, one of them back in the pool
            assert_eq!(live(&s, &warm, &slot0), before, "warm-up {with_warm_up}");
            assert_eq!(pool.idle(), idle + 1, "warm-up {with_warm_up}");
            assert!(warm.newest.is_none());
            assert_eq!(slot0.is_empty(), !with_warm_up);
            assert_eq!(warm.discarded, u64::from(with_warm_up), "counted once");
            assert_eq!(superseded, 0);
            // the recording ends before slot 1 closes (stop or end of the source): the picture set aside is accounted as pending
            assert_eq!(s.pending(), 4);
        }
    }

    /// L-384: the axis starts on the source's grid, after "now", at most one slot later - also when "now" is exactly on a boundary or before the grid.
    #[test]
    fn the_axis_starts_at_the_next_boundary_of_the_grid() {
        let dt = 33_333_333i128;
        for theta in [0, 1, 16_000_000, dt - 1] {
            for elapsed in [0, 1, theta, theta + dt, 5 * dt - 1, 2_000_000_000] {
                let b = next_boundary_ns(elapsed, theta, dt);
                assert!(b > elapsed && b <= elapsed + dt, "{theta} {elapsed}: {b}");
                assert_eq!((b - theta).rem_euclid(dt), 0, "{theta} {elapsed}: {b}");
            }
        }
    }

    /// The failing run of the final Strict (2026-12-10): `frames_superseded` 7 with `frames_duplicated` 7 and `frames_skipped` 7 - reproduced exactly by
    /// one stall of the recorder's thread of 0.31-0.33 s, and by no schedule without a stall (see the test above): the pattern of a starved
    /// thread, not of a defect of the slot stage.
    #[test]
    fn the_failing_strict_report_is_the_pattern_of_one_stall_of_the_recorder_thread() {
        let d = l225_schedule();
        let pics = Pics::new(160, false);
        // one stall at 1.5 s: up to 0.30 s it stays within the old limit of the integration test (6), from about 0.31 s it gives exactly the failing report
        // (ready one slot earlier than in the first version: since L-384 the axis starts at the next boundary; the axis itself is the same)
        let r = replay_live(&pics, &d, 116_667, 90, &[(1_500_000, 300_000)]);
        assert_eq!((r.superseded, r.repeats, r.missing()), (6, 6, 6), "{r:?}");
        let r = replay_live(&pics, &d, 116_667, 90, &[(1_500_000, 320_000)]);
        assert_eq!((r.superseded, r.repeats), (7, 7), "{r:?}");
        assert_eq!(r.missing(), 7, "{:?}", r.file);
        assert!(r.accounted(), "{r:?}");
        assert_eq!(r.file.len(), 90);
    }
}
