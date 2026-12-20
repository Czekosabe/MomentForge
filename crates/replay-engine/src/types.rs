//! Plain data of the engine: configuration, the media provider seam, status and errors.

use crate::avi::AUDIO_RATE;
use replay_buffer::{SaveId, SessionId, SourceKey};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderKind {
    /// NVIDIA hardware H.264 (the machine of the owner); verified by a real one-frame encode before a session starts.
    Nvenc,
    /// Software H.264 (CPU cost). Used only when the configuration asks for it explicitly: there is no automatic fallback.
    OpenH264,
}

impl EncoderKind {
    #[must_use]
    pub fn codec(self) -> &'static str {
        match self {
            EncoderKind::Nvenc => "h264_nvenc",
            EncoderKind::OpenH264 => "libopenh264",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// The pinned local FFmpeg (never downloaded, never given a network address).
    pub ffmpeg: PathBuf,
    /// The pinned local ffprobe (verification of finished clips).
    pub ffprobe: PathBuf,
    /// The folder that holds session folders. Must lie OUTSIDE every library root (L-324).
    pub root: PathBuf,
    /// The library roots the buffer must never be inside of (or contain).
    pub library_roots: Vec<PathBuf>,
    pub width: u32,
    pub height: u32,
    /// Frames per second; must divide 48000 (a slot carries a whole number of audio frames).
    pub fps: u32,
    /// Names of the independent audio tracks (their order = their stream order).
    pub tracks: Vec<String>,
    pub video_kbps: u32,
    pub encoder: EncoderKind,
    /// Seconds between key frames = the fragment length.
    pub fragment_seconds: u32,
    pub history: Duration,
    pub max_bytes: u64,
    pub max_segments: usize,
    pub max_saves: usize,
    /// How long an export may wait for the fragment that holds `T` to be closed.
    pub tail_wait: Duration,
    /// A cap on the bytes of exports in progress (temporary clip files).
    pub export_budget_bytes: u64,
    /// When set, every FFmpeg/ffprobe start appends one line here (the call budget of the experiments).
    pub call_log: Option<PathBuf>,
    /// Keep the session folder after `stop` (tests inspect it); the product deletes the private buffer.
    pub keep_buffer: bool,
    /// Confirm the encoder with a real one-frame encode before the session starts (one FFmpeg call).
    pub verify_encoder: bool,
    /// How a clip is cut (Task 050). Chosen from the measurements; the product never falls back to a more expensive strategy by itself.
    pub strategy: ExportStrategy,
}

/// How the clip of a Save Clip is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportStrategy {
    /// Whole fragments strictly inside `[T - X, T)` (the diagnostic control of Task 049; never exact, rejected as the default by ADR 0075).
    WholeFragments,
    /// Boundary processing: whole fragments are copied, at most one fragment at each end is re-encoded from a new IDR, the audio of every track is cut to the
    /// exact sample range and encoded once (no seams).
    Exact,
    /// Everything re-encoded in one pass: the exact reference of the measurements, expensive; never an automatic fallback.
    FullReencode,
}

impl EngineConfig {
    #[must_use]
    pub fn slot_audio_frames(&self) -> usize {
        (AUDIO_RATE / self.fps.max(1)) as usize
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        if self.fps == 0 || !AUDIO_RATE.is_multiple_of(self.fps) {
            return Err(EngineError::Config("fps must divide 48000"));
        }
        if self.width == 0
            || self.height == 0
            || !self.width.is_multiple_of(2)
            || !self.height.is_multiple_of(2)
        {
            return Err(EngineError::Config("the picture size must be even"));
        }
        if self.tracks.len() > 8 {
            return Err(EngineError::Config(
                "too many audio tracks for this engine build",
            ));
        }
        if self.fragment_seconds == 0 {
            return Err(EngineError::Config("fragment length"));
        }
        Ok(())
    }
}

/// One slot of the constant-frame-rate timeline: exactly one picture and exactly the audio frames of the slot for EVERY track (silence for a missing one).
#[derive(Debug)]
pub struct Slot {
    pub video: Vec<u8>,
    pub audio: Vec<Vec<u8>>,
}

#[derive(Debug)]
pub enum SlotResult {
    Slot(Slot),
    /// The source disappeared (the engine ends the session; it never picks another source).
    Lost(&'static str),
    /// The provider has no more material (a bounded synthetic run).
    Finished,
}

/// The seam between a source of pictures and sound and the engine. The provider paces itself: `next_slot` returns the slot that ended at
/// `origin + (n + 1) / fps` not earlier than that moment (a synthetic generator sleeps; the capture adapter returns what its fixed-rate writer produced).
pub trait MediaProvider: Send {
    /// The moment slot 0 begins on the monotonic clock: the origin of the session timeline.
    fn origin(&self) -> Instant;
    fn source(&self) -> SourceKey;
    fn next_slot(&mut self) -> SlotResult;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineState {
    Starting,
    Running,
    /// The provider reported the loss of its source; what was recorded stays available for saves until `stop`.
    SourceLost(&'static str),
    Stopping,
    Stopped,
    /// The encoder or the pipeline failed; the code is a stable identifier.
    Fault(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    Config(&'static str),
    RootInsideLibrary(String),
    Io(String),
    EncoderUnavailable(String),
    Spawn(String),
    NotRunning,
    Save(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for EngineError {}

#[derive(Debug, Clone, Default)]
pub struct EngineStats {
    pub frames_written: u64,
    pub audio_bytes: Vec<u64>,
    pub fragments_accepted: u64,
    pub fragments_rejected: u64,
    pub segments: usize,
    pub bytes: u64,
    pub pinned_segments: usize,
    pub active_saves: usize,
    pub evicted: u64,
    pub delete_failures: u64,
    pub pending_deletes: usize,
    pub ffmpeg_calls: u64,
    pub encoder_pid: Option<u32>,
    pub encoder_starts: u32,
    pub available_history_us: u64,
    pub last_fragment_age_ms: Option<u64>,
}

/// What an export reports. The request fields are fixed at the moment the command was ACCEPTED and never recomputed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReport {
    pub id: SaveId,
    pub session: SessionId,
    /// `T` and `X` on the session timeline, microseconds.
    pub t_us: u64,
    pub x_us: u64,
    /// What the clip covers on the session timeline (the whole fragments used).
    pub clip_from_us: u64,
    pub clip_to_us: u64,
    pub fragments: usize,
    pub video_samples: u64,
    pub path: Option<PathBuf>,
    pub bytes: u64,
    pub complete: bool,
    pub cause: Cause,
    /// Milliseconds from the acceptance of the command to the finished clip (or to the failure).
    pub ready_ms: u64,
    pub failure: Option<String>,
    pub strategy: ExportStrategy,
    /// The first and the last picture (slot numbers on the session axis) of the clip, per the frozen frame rule; `None` for whole fragments / failures.
    pub first_slot: Option<u64>,
    pub last_slot: Option<u64>,
    /// The true audio samples (session axis) the clip's audio covers: `(from, to)`.
    pub audio_true: Option<(u64, u64)>,
    /// The packet before the first wanted audio packet was available (the start of the audio is exact).
    pub audio_preroll: bool,
    /// Audio samples at the end that had not arrived (0 = complete).
    pub audio_tail_missing: u64,
    /// Milliseconds of the export itself (from the moment the range was readable to the published clip).
    pub export_ms: u64,
    /// FFmpeg processes the export started.
    pub processes: u32,
}

/// Why a clip is shorter than requested (never "full" when something is missing; a failure is never reported as a short buffer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    None,
    /// The history before the session began or before the oldest retained fragment.
    HistoryShort,
    /// The tail up to `T` did not arrive (the wait ended, the session stopped or the source was lost).
    TailNotArrived,
    /// Whole fragments only (diagnostic strategy): the clip is shorter than the range by less than one fragment at each end.
    FragmentRounding,
    /// The export itself failed: no clip was published.
    ExportFailed,
}
