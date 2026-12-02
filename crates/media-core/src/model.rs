//! Persistent, backend-independent description of a media file.
//!
//! Rule of the model: a value that the file does not state stays `None`/empty — nothing is guessed. `MetaState` records how complete the
//! description is, so a clip can be indexed (and listed) even when it cannot be probed fully or played.

/// Container family as identified from the file's own headers (not from its extension).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerKind {
    /// ISO base media (MP4, MOV, M4V).
    Mp4,
    /// Matroska.
    Matroska,
    /// WebM (Matroska with DocType `webm`).
    WebM,
}

impl ContainerKind {
    /// Stable text stored in the library database.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Matroska => "matroska",
            Self::WebM => "webm",
        }
    }
    /// Inverse of `as_str`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mp4" => Some(Self::Mp4),
            "matroska" => Some(Self::Matroska),
            "webm" => Some(Self::WebM),
            _ => None,
        }
    }
}

/// Frame timing class of the video track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameTiming {
    /// Constant frame rate.
    Cfr,
    /// Variable frame rate.
    Vfr,
    /// Not determined.
    Unknown,
}

/// How an audio track is identified inside its file.
///
/// Playback backends enumerate streams in an order that is not guaranteed to match the file (Media Foundation lists MP4 streams in reverse),
/// so future destructive operations or exports must never address "audio stream #n" of the backend. The container's own identity is stored
/// instead, together with how trustworthy it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackIdentity {
    /// Matroska `TrackUID`, unique within the file.
    ContainerUid,
    /// Container track id (MP4 `track_ID`, Matroska `TrackNumber`), unique and non-zero within the file.
    ContainerId,
    /// Ids are missing, zero or duplicated: the track can only be told apart by file order. Destructive use or export must be refused.
    Ambiguous,
}

impl TrackIdentity {
    /// Stable text stored in the library database.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ContainerUid => "uid",
            Self::ContainerId => "id",
            Self::Ambiguous => "ambiguous",
        }
    }
    /// Inverse of `as_str`.
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "uid" => Self::ContainerUid,
            "id" => Self::ContainerId,
            _ => Self::Ambiguous,
        }
    }
}

/// Video track facts.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoTrack {
    /// Normalised codec name (`h264`, `hevc`, `av1`, `vp9`, `vp8`, otherwise the lower-cased container codec id).
    pub codec: String,
    /// Width in pixels, if stated.
    pub width: Option<u32>,
    /// Height in pixels, if stated.
    pub height: Option<u32>,
    /// Nominal frame rate × 1000 (60 fps = 60000), if the container states one.
    pub fps_nominal_milli: Option<u32>,
    /// Timing class.
    pub timing: FrameTiming,
}

/// One audio track.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioTrack {
    /// Position among the audio tracks in FILE order (0-based). Informational, never an identity.
    pub ordinal: u32,
    /// Container track id (0 when the file states none).
    pub container_track_id: u64,
    /// Matroska `TrackUID`.
    pub track_uid: Option<u64>,
    /// How the track can be identified.
    pub identity: TrackIdentity,
    /// Normalised codec name (`aac`, `opus`, `ac3`, `mp3`, `flac`, `vorbis`, otherwise lower-cased container codec id).
    pub codec: String,
    /// Channels, if stated.
    pub channels: Option<u32>,
    /// Sample rate (Hz), if stated.
    pub sample_rate: Option<u32>,
    /// Language as written in the file.
    pub language: Option<String>,
    /// Track title written by the recorder.
    pub name: Option<String>,
}

/// How complete the metadata of a clip is. Stored as an integer; the numeric values are part of the database format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaState {
    /// Not probed yet (indexed from file-system facts only).
    Pending,
    /// Duration, video codec and size are known.
    Complete,
    /// Probed, but at least one of duration / video codec / size is unknown.
    Partial,
    /// The container is not one this probe understands (the file is still listed).
    Unsupported,
    /// The structure is damaged or cut off (unfinished recording, truncated copy).
    Damaged,
    /// The probe could not finish: I/O error, a safety limit was hit, timeout or cancellation.
    Error,
}

impl MetaState {
    /// Database value.
    #[must_use]
    pub fn as_i64(self) -> i64 {
        match self {
            Self::Pending => 0,
            Self::Complete => 1,
            Self::Partial => 2,
            Self::Unsupported => 3,
            Self::Damaged => 4,
            Self::Error => 5,
        }
    }
    /// Inverse of `as_i64` (unknown values read as `Error`, never as `Complete`).
    #[must_use]
    pub fn from_i64(v: i64) -> Self {
        match v {
            0 => Self::Pending,
            1 => Self::Complete,
            2 => Self::Partial,
            3 => Self::Unsupported,
            4 => Self::Damaged,
            _ => Self::Error,
        }
    }
    /// Short English label used by the UI/CLI.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Unsupported => "unsupported",
            Self::Damaged => "damaged",
            Self::Error => "error",
        }
    }
}

/// Everything the probe could establish about a file without decoding it.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaMetadata {
    /// Container family.
    pub container: ContainerKind,
    /// Duration in milliseconds, if the container states or implies it reliably.
    pub duration_ms: Option<u64>,
    /// Recording date (Unix ms) as written by the recorder in the container (`mvhd` creation time, Matroska `DateUTC`); distinct from the
    /// file-system creation/modification dates. `None` when the file states none or an implausible one.
    pub recorded_ms: Option<i64>,
    /// First video track.
    pub video: Option<VideoTrack>,
    /// Number of video tracks in the file.
    pub video_track_count: u32,
    /// Audio tracks in file order.
    pub audio: Vec<AudioTrack>,
    /// The file has more tracks than the probe limit; the surplus was ignored.
    pub tracks_truncated: bool,
    /// Human-readable notes about unknown or suspicious values (never empty when `state` is `Partial`).
    pub notes: Vec<String>,
}

impl MediaMetadata {
    /// Completeness class derived from the contents (`Complete` only when duration, video codec and size are all known).
    #[must_use]
    pub fn state(&self) -> MetaState {
        let v = self.video.as_ref();
        let ok = self.duration_ms.is_some()
            && v.is_some_and(|v| !v.codec.is_empty() && v.width.is_some() && v.height.is_some());
        if ok {
            MetaState::Complete
        } else {
            MetaState::Partial
        }
    }
    /// True when some audio track cannot be told apart from another by container identity.
    #[must_use]
    pub fn audio_mapping_ambiguous(&self) -> bool {
        self.audio
            .iter()
            .any(|a| a.identity == TrackIdentity::Ambiguous)
    }
}
