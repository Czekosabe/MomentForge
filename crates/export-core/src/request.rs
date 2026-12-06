//! The export request: what the person asked for. Nothing here says whether it can be done (see [`crate::caps`]) or how (see [`crate::plan`]).
//!
//! What to export (the whole film, one range, several joined ranges, several separate files) and the audio tracks (which are written, with which
//! gain) are NOT repeated here: they live in the edit document of `edit-core` (one timeline model, one audio-settings model, ADR 0025). The export
//! request only adds the parameters of the output file.

use crate::units::ByteLimit;

/// Output container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Container {
    /// MP4 (the verified default).
    Mp4,
    /// Matroska (.mkv).
    Matroska,
    /// WebM. In the model so that the compatibility table can say NO to it by name; no encoder of this build writes it.
    WebM,
}

impl Container {
    /// File extension without the dot.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Matroska => "mkv",
            Container::WebM => "webm",
        }
    }

    /// FFmpeg muxer name.
    #[must_use]
    pub fn muxer(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Matroska => "matroska",
            Container::WebM => "webm",
        }
    }

    /// Name shown to the person.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Container::Mp4 => "MP4",
            Container::Matroska => "MKV (Matroska)",
            Container::WebM => "WebM",
        }
    }
}

/// Video codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    /// H.264 / AVC (the verified default).
    H264,
    /// H.265 / HEVC.
    Hevc,
    /// AV1. In the model for the same reason as [`Container::WebM`].
    Av1,
}

impl VideoCodec {
    /// Name shown to the person.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264",
            VideoCodec::Hevc => "HEVC (H.265)",
            VideoCodec::Av1 => "AV1",
        }
    }
}

/// Audio codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    /// AAC-LC.
    Aac,
    /// Opus. In the model only so that the table can refuse `MP4 + Opus` etc. by name.
    Opus,
}

/// What happens to the audio tracks that the edit document keeps (REQ-EXP-03). Muting a track in the preview is NOT the same as leaving it out of the
/// export: the tracks that are written are the ones selected in the document, whatever the mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AudioMode {
    /// Every selected track is written as its own stream; nothing is mixed (the default).
    #[default]
    Separate,
    /// All selected tracks are summed into ONE stream. Each track's own gain is applied first and the real offsets are kept; there is NO normalisation
    /// and no automatic gain: only a peak limiter acts, and only when the sum would exceed full scale (so that it is not clipped).
    Mix,
    /// No audio stream at all.
    None,
}

impl AudioMode {
    /// All modes in display order.
    pub const ALL: [AudioMode; 3] = [AudioMode::Separate, AudioMode::Mix, AudioMode::None];

    /// Name shown to the person.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            AudioMode::Separate => "osobne ścieżki",
            AudioMode::Mix => "jeden miks",
            AudioMode::None => "bez dźwięku",
        }
    }
}

/// Sample rate of the stream that [`AudioMode::Mix`] writes (every selected track is converted to it before summing).
pub const MIX_SAMPLE_RATE: u32 = 48_000;

/// Which encoder family may be used. `Auto` = the preferred verified one for the codec (hardware first), never a silent change at run time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncoderPreference {
    /// The first verified encoder of [`crate::caps::Capabilities`] for the requested codec.
    Auto,
    /// NVIDIA NVENC.
    Nvenc,
    /// Media Foundation.
    MediaFoundation,
}

/// Output resolution choice. Never larger than the source (never enlarged), aspect ratio always kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionChoice {
    /// Exactly the source size.
    Source,
    /// At most this many lines (1080, 720, 480, 360 ...); a source that is smaller keeps its size.
    MaxHeight(u32),
}

/// Output frame-rate choice. Never higher than the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpsChoice {
    /// Every source frame keeps its own time (no constant-rate conversion).
    Source,
    /// At most this many frames per second (60, 30 ...); a lower-rate source keeps its rate. A higher-rate source is converted to a
    /// CONSTANT rate, which the plan states explicitly.
    AtMost(u32),
}

/// Named quality profile of [`QualityMode::Preferred`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityProfile {
    /// Highest quality of the three, largest file.
    High,
    /// Balanced.
    Balanced,
    /// Smaller file, visibly lower quality in busy scenes.
    Compact,
}

impl QualityProfile {
    /// Constant-quality value of the encoder scale used by the exact save (`cq`, 0..=51, lower = better).
    #[must_use]
    pub fn cq(self) -> u8 {
        match self {
            QualityProfile::High => 19,
            QualityProfile::Balanced => 23,
            QualityProfile::Compact => 28,
        }
    }
}

/// How the quality / size trade-off is controlled. Exactly one of three DIFFERENT promises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityMode {
    /// Preferred quality: the encoder aims at a quality, the size is whatever it comes to. No size promise at all.
    Preferred(QualityProfile),
    /// Target bit rate of the picture (kbit/s). The size is approximately `(video + audio) × duration` and is NOT a limit.
    TargetBitrate {
        /// Video bit rate in kbit/s.
        video_kbps: u32,
    },
    /// Maximum file size: a file is accepted ONLY when its measured size in bytes is at most the limit.
    MaxSize(ByteLimit),
}

/// The whole request.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportRequest {
    /// Output container.
    pub container: Container,
    /// Video codec.
    pub video_codec: VideoCodec,
    /// Audio codec.
    pub audio_codec: AudioCodec,
    /// Which encoder family.
    pub encoder: EncoderPreference,
    /// Resolution.
    pub resolution: ResolutionChoice,
    /// Frame rate.
    pub fps: FpsChoice,
    /// Quality / size control.
    pub quality: QualityMode,
    /// What happens to the selected audio tracks.
    pub audio_mode: AudioMode,
    /// Audio bit rate per track (kbit/s) unless overridden (in [`AudioMode::Mix`] the rate of the one mixed stream).
    pub audio_kbps: u32,
    /// Per-track audio bit-rate overrides: `(track id, kbit/s)`.
    pub audio_overrides: Vec<(String, u32)>,
    /// Encodes per file at most (1..=3; 3 unless the owner approved another explicit limit).
    pub max_attempts: u8,
}

/// Hard ceiling of [`ExportRequest::max_attempts`] (Task 015 §18).
pub const MAX_ATTEMPTS: u8 = 3;

impl Default for ExportRequest {
    /// The verified default: H.264 + AAC in MP4, source size and rate, balanced quality.
    fn default() -> Self {
        ExportRequest {
            container: Container::Mp4,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            encoder: EncoderPreference::Auto,
            resolution: ResolutionChoice::Source,
            fps: FpsChoice::Source,
            quality: QualityMode::Preferred(QualityProfile::Balanced),
            audio_mode: AudioMode::Separate,
            audio_kbps: 160,
            audio_overrides: Vec::new(),
            max_attempts: MAX_ATTEMPTS,
        }
    }
}

impl ExportRequest {
    /// Audio bit rate (kbit/s) of the track `id`.
    #[must_use]
    pub fn audio_kbps_of(&self, id: &str) -> u32 {
        self.audio_overrides
            .iter()
            .find(|(t, _)| t == id)
            .map_or(self.audio_kbps, |(_, k)| *k)
    }
}

/// A general-purpose preset (Phase 05-A): only generic combinations; there is deliberately NO platform preset (limits of external services change and
/// were not verified against their documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// Balanced quality, source size and rate.
    PreferredQuality,
    /// Small file: 720p, at most 30 fps, compact quality.
    CompactFile,
    /// 1080p at most 60 fps, high quality.
    Hd1080p60,
    /// 1080p at most 30 fps.
    Hd1080p30,
    /// 720p at most 30 fps.
    Hd720p30,
}

impl Preset {
    /// All presets in display order.
    pub const ALL: [Preset; 5] = [
        Preset::PreferredQuality,
        Preset::CompactFile,
        Preset::Hd1080p60,
        Preset::Hd1080p30,
        Preset::Hd720p30,
    ];

    /// Name shown to the person.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Preset::PreferredQuality => "Preferowana jakość",
            Preset::CompactFile => "Kompaktowy plik",
            Preset::Hd1080p60 => "1080p60",
            Preset::Hd1080p30 => "1080p30",
            Preset::Hd720p30 => "720p30",
        }
    }

    /// The request this preset stands for (a start; every field can be changed afterwards). The custom size limit is not a preset: it is the
    /// quality mode [`QualityMode::MaxSize`] chosen on any of them.
    #[must_use]
    pub fn request(self) -> ExportRequest {
        let base = ExportRequest::default();
        match self {
            Preset::PreferredQuality => base,
            Preset::CompactFile => ExportRequest {
                resolution: ResolutionChoice::MaxHeight(720),
                fps: FpsChoice::AtMost(30),
                quality: QualityMode::Preferred(QualityProfile::Compact),
                audio_kbps: 128,
                ..base
            },
            Preset::Hd1080p60 => ExportRequest {
                resolution: ResolutionChoice::MaxHeight(1080),
                fps: FpsChoice::AtMost(60),
                quality: QualityMode::Preferred(QualityProfile::High),
                ..base
            },
            Preset::Hd1080p30 => ExportRequest {
                resolution: ResolutionChoice::MaxHeight(1080),
                fps: FpsChoice::AtMost(30),
                ..base
            },
            Preset::Hd720p30 => ExportRequest {
                resolution: ResolutionChoice::MaxHeight(720),
                fps: FpsChoice::AtMost(30),
                ..base
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_the_verified_h264_aac_mp4() {
        let r = ExportRequest::default();
        assert_eq!(
            (r.container, r.video_codec, r.audio_codec),
            (Container::Mp4, VideoCodec::H264, AudioCodec::Aac)
        );
        assert_eq!(r.max_attempts, MAX_ATTEMPTS);
        assert_eq!(MAX_ATTEMPTS, 3);
    }

    #[test]
    fn per_track_audio_override_wins_over_the_default() {
        let r = ExportRequest {
            audio_overrides: vec![("track:3".into(), 64)],
            ..ExportRequest::default()
        };
        assert_eq!(r.audio_kbps_of("track:3"), 64);
        assert_eq!(r.audio_kbps_of("track:2"), 160);
    }

    #[test]
    fn presets_never_enlarge_and_never_name_a_platform() {
        for p in Preset::ALL {
            let r = p.request();
            assert!(matches!(r.container, Container::Mp4));
            assert!(!p.label().to_lowercase().contains("discord"));
            assert!(!p.label().to_lowercase().contains("youtube"));
            if let ResolutionChoice::MaxHeight(h) = r.resolution {
                assert!(
                    h <= 1080,
                    "a preset only limits, it never asks for more than 1080"
                );
            }
        }
        assert_eq!(Preset::Hd720p30.request().fps, FpsChoice::AtMost(30));
        assert_eq!(Preset::Hd1080p60.request().fps, FpsChoice::AtMost(60));
    }
}
