//! Metadata probe: container structure → `MediaMetadata`. No decoding. All failures are explicit, classified errors.

use crate::budget::{Budget, CancelToken};
use crate::container::{self, ContainerInfo, ContainerLimits, Timing, TrackKind, TrackMeta};
use crate::model::{
    AudioTrack, ContainerKind, FrameTiming, MediaMetadata, MetaState, TrackIdentity, VideoTrack,
};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

/// Why a file could not be described.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    /// Operating-system I/O error (access denied, vanished, sharing violation, …).
    Io(String),
    /// A format this probe does not understand. The file stays listed.
    NotSupported(String),
    /// A supported container with a damaged, cut-off or inconsistent structure.
    Damaged(String),
    /// A safety limit (memory/work) was hit.
    LimitExceeded(String),
    /// Stopped by the cancel token.
    Cancelled,
    /// Stopped by the deadline.
    TimedOut,
}

impl ProbeError {
    /// The metadata state recorded for a file that failed with this error.
    #[must_use]
    pub fn meta_state(&self) -> MetaState {
        match self {
            Self::NotSupported(_) => MetaState::Unsupported,
            Self::Damaged(_) => MetaState::Damaged,
            Self::Io(_) | Self::LimitExceeded(_) | Self::Cancelled | Self::TimedOut => {
                MetaState::Error
            }
        }
    }
    /// True when the failure says nothing settled about the file, so the scanner must retry it next time.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Io(_) | Self::Cancelled | Self::TimedOut)
    }
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(s) => write!(f, "I/O error: {s}"),
            Self::NotSupported(s) => write!(f, "not supported: {s}"),
            Self::Damaged(s) => write!(f, "damaged: {s}"),
            Self::LimitExceeded(s) => write!(f, "limit exceeded: {s}"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::TimedOut => f.write_str("timed out"),
        }
    }
}

impl std::error::Error for ProbeError {}

/// Limits of one probe.
#[derive(Debug, Clone)]
pub struct ProbeLimits {
    /// Wall-clock budget for one file.
    pub timeout: Duration,
    /// Structural limits.
    pub container: ContainerLimits,
}

impl Default for ProbeLimits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            container: ContainerLimits::default(),
        }
    }
}

/// Normalises a container video codec id (MP4 FourCC / Matroska `CodecID`).
#[must_use]
pub fn normalize_video_codec(raw: &str) -> String {
    let l = raw.trim().to_ascii_lowercase();
    match l.as_str() {
        "avc1" | "avc3" | "v_mpeg4/iso/avc" => "h264".to_string(),
        "hvc1" | "hev1" | "v_mpegh/iso/hevc" => "hevc".to_string(),
        "av01" | "v_av1" => "av1".to_string(),
        "vp09" | "v_vp9" => "vp9".to_string(),
        "vp08" | "v_vp8" => "vp8".to_string(),
        _ => l,
    }
}

/// Normalises a container audio codec id.
#[must_use]
pub fn normalize_audio_codec(raw: &str) -> String {
    let l = raw.trim().to_ascii_lowercase();
    if l.starts_with("a_aac") {
        return "aac".into();
    }
    match l.as_str() {
        "mp4a" => "aac".to_string(),
        "opus" | "a_opus" => "opus".to_string(),
        "ac-3" | "a_ac3" => "ac3".to_string(),
        "ec-3" | "a_eac3" => "eac3".to_string(),
        ".mp3" | "mp3 " | "a_mpeg/l3" => "mp3".to_string(),
        "flac" | "a_flac" => "flac".to_string(),
        "a_vorbis" => "vorbis".to_string(),
        _ => l,
    }
}

fn fps_milli(t: &TrackMeta) -> Option<u32> {
    t.nominal_fps
        .or(t.average_fps)
        .filter(|f| f.is_finite() && *f > 0.0 && *f < 100_000.0)
        .map(|f| (f * 1000.0).round() as u32)
}

fn seconds_to_ms(s: f64) -> Option<u64> {
    (s.is_finite() && s > 0.0 && s < 1.0e9).then(|| (s * 1000.0).round() as u64)
}

/// Turns the container description into the persistent model.
#[must_use]
pub fn describe(info: &ContainerInfo) -> MediaMetadata {
    let mut notes = info.notes.clone();
    let videos: Vec<&TrackMeta> = info
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video)
        .collect();
    let audios: Vec<&TrackMeta> = info
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .collect();
    let video = videos.first().map(|t| {
        let size = t.size.filter(|(w, h)| *w > 0 && *h > 0);
        VideoTrack {
            codec: normalize_video_codec(&t.codec),
            width: size.map(|s| s.0),
            height: size.map(|s| s.1),
            fps_nominal_milli: fps_milli(t),
            timing: match t.timing {
                Timing::Cfr => FrameTiming::Cfr,
                Timing::Vfr => FrameTiming::Vfr,
                _ => FrameTiming::Unknown,
            },
        }
    });
    // identity: ids must be present, non-zero and unique within the file, otherwise file order is all that tells tracks apart
    let ids: Vec<u64> = audios.iter().map(|t| t.id).collect();
    let uids: Vec<Option<u64>> = audios.iter().map(|t| t.uid).collect();
    let ids_ok =
        ids.iter().all(|i| *i != 0) && ids.iter().collect::<HashSet<_>>().len() == ids.len();
    let uids_ok = uids.iter().all(|u| u.is_some_and(|u| u != 0))
        && uids.iter().flatten().collect::<HashSet<_>>().len() == uids.len();
    let audio: Vec<AudioTrack> = audios
        .iter()
        .enumerate()
        .map(|(k, t)| AudioTrack {
            ordinal: u32::try_from(k).unwrap_or(u32::MAX),
            container_track_id: t.id,
            track_uid: t.uid,
            identity: if uids_ok {
                TrackIdentity::ContainerUid
            } else if ids_ok {
                TrackIdentity::ContainerId
            } else {
                TrackIdentity::Ambiguous
            },
            codec: normalize_audio_codec(&t.codec),
            channels: t.channels.filter(|c| *c > 0),
            sample_rate: t.sample_rate.filter(|r| *r > 0),
            language: t.language.clone(),
            name: t.name.clone(),
        })
        .collect();
    if audio.iter().any(|a| a.identity == TrackIdentity::Ambiguous) {
        notes.push(
            "audio track identity is ambiguous (missing, zero or duplicate track ids)".into(),
        );
    }
    let duration_ms = info.duration_s.and_then(seconds_to_ms).or_else(|| {
        videos
            .first()
            .and_then(|t| t.duration_s)
            .and_then(seconds_to_ms)
    });
    if info.tracks_truncated {
        notes.push("more tracks than the probe limit; the surplus is ignored".into());
    }
    if info.scan_truncated {
        notes.push("timing statistics come from a bounded sample of the file".into());
    }
    match &video {
        None => notes.push("no video track".into()),
        Some(v) => {
            if v.width.is_none() {
                notes.push("video size not stated".into());
            }
            if v.fps_nominal_milli.is_none() {
                notes.push("frame rate not stated".into());
            }
        }
    }
    if duration_ms.is_none() {
        notes.push("duration not stated".into());
    }
    MediaMetadata {
        container: info.kind,
        duration_ms,
        recorded_ms: info.created_unix_s.and_then(|s| s.checked_mul(1000)),
        video,
        video_track_count: u32::try_from(videos.len()).unwrap_or(u32::MAX),
        audio,
        tracks_truncated: info.tracks_truncated,
        notes,
    }
}

/// Probes a file: opens it read-only, reads its structure within the limits and describes it.
///
/// # Errors
/// See `ProbeError`.
pub fn probe_file(
    path: &Path,
    limits: &ProbeLimits,
    cancel: Option<&CancelToken>,
) -> Result<MediaMetadata, ProbeError> {
    let bud = Budget::new(limits.timeout, cancel.cloned());
    bud.check()?;
    let file = std::fs::File::open(path).map_err(|e| ProbeError::Io(e.to_string()))?;
    let len = file
        .metadata()
        .map_err(|e| ProbeError::Io(e.to_string()))?
        .len();
    let info = container::read_container(file, len, &limits.container, &bud)?;
    Ok(describe(&info))
}

/// Structural pre-check for a playback backend (see `container::quick_check`), applied to a path.
///
/// # Errors
/// See `ProbeError`.
pub fn quick_check_file(path: &Path) -> Result<ContainerKind, ProbeError> {
    let file = std::fs::File::open(path).map_err(|e| ProbeError::Io(e.to_string()))?;
    let len = file
        .metadata()
        .map_err(|e| ProbeError::Io(e.to_string()))?
        .len();
    let lim = ProbeLimits::default();
    let bud = Budget::new(lim.timeout, None);
    container::quick_check(file, len, &lim.container, &bud)
}
