//! What the installed components can REALLY do, and the rejection of everything else BEFORE any expensive encoding starts.
//!
//! The table below is an evidence table, not a wish list: an entry is [`Verification::Verified`] only with the id of the scenario that demonstrated
//! it on this build (the id is part of the entry and is shown in the reports). A combination that exists in the model but was not demonstrated is
//! [`Verification::NotVerified`] and is refused as "not available yet", never offered because its name appears in a menu. A request that the table
//! forbids by construction (WebM with H.264) is [`Verification::Unsupported`] with the reason. AV1 and Opus are NOT "unsupported by the build" (the pinned
//! FFmpeg contains libraries for them): they are [`Verification::NotVerified`], because no scenario of this project demonstrated them.
//!
//! Evidence is bound to a BUILD and a MACHINE (Task 016): [`Capabilities::resolve`] takes what the computer really offers ([`Environment`]: the FFmpeg
//! version, the encoders that exist, the encoders that really start here) and withdraws every entry that does not hold on this machine. The table says what
//! was demonstrated on the evidence machine; it is not a promise about every GPU, and the size limit never depends on it (the file is measured).

use crate::lang::MsgLang;
use std::fmt;

use crate::request::{
    AudioCodec, Container, EncoderPreference, ExportRequest, QualityMode, VideoCodec,
};

/// Whether something was demonstrated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// Demonstrated on this build by the scenario with this id.
    Verified(&'static str),
    /// Exists in principle, was not demonstrated: refused until it is.
    NotVerified,
    /// Not possible in this build (reason).
    Unsupported(&'static str),
}

impl Verification {
    /// True for [`Verification::Verified`].
    #[must_use]
    pub fn is_verified(self) -> bool {
        matches!(self, Verification::Verified(_))
    }
}

/// Encoder identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncoderId {
    /// `h264_nvenc`.
    H264Nvenc,
    /// `h264_mf` (Media Foundation).
    H264Mf,
    /// `hevc_nvenc`.
    HevcNvenc,
}

impl EncoderId {
    /// FFmpeg encoder name.
    #[must_use]
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            EncoderId::H264Nvenc => "h264_nvenc",
            EncoderId::H264Mf => "h264_mf",
            EncoderId::HevcNvenc => "hevc_nvenc",
        }
    }
}

/// What one encoder can do. `quality` / `bitrate` / `max_size` are the three rate-control promises of [`QualityMode`]; an encoder that ignores a
/// mode must not be listed as supporting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderCap {
    /// Identity.
    pub id: EncoderId,
    /// Codec it writes.
    pub codec: VideoCodec,
    /// Constant-quality control ([`QualityMode::Preferred`]).
    pub quality: Verification,
    /// Target bit rate ([`QualityMode::TargetBitrate`]).
    pub bitrate: Verification,
    /// Size-limited export ([`QualityMode::MaxSize`]): needs a bit-rate control that follows its target closely enough for three corrections.
    pub max_size: Verification,
    /// Smallest and largest picture it accepts (width, height).
    pub min_size: (u32, u32),
    /// Largest picture.
    pub max_size_px: (u32, u32),
    /// Hardware engine activity demonstrated by a counter of the engine itself (not by a successful initialisation).
    pub hardware: Verification,
}

impl EncoderCap {
    fn mode(&self, q: &QualityMode) -> Verification {
        match q {
            QualityMode::Preferred(_) => self.quality,
            QualityMode::TargetBitrate { .. } => self.bitrate,
            QualityMode::MaxSize(_) => self.max_size,
        }
    }
}

/// The capability table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Encoders in order of preference for `Auto`.
    pub encoders: Vec<EncoderCap>,
    /// False when the FFmpeg build in use is not the one the evidence was gathered with ([`EVIDENCE_FFMPEG_PREFIX`]): then no container pair is verified.
    pub evidence_build_ok: bool,
    /// MEASUREMENT ONLY (`mf-edittool --experimental-capabilities`): entries that are not verified are treated as verified so that the scenario that is meant
    /// to verify them can run. The product never sets it; every result produced this way is labelled as an experiment.
    pub experimental: bool,
}

impl Capabilities {
    /// The table of this build. Entries change only together with the scenario that justifies them (ADR 0035/0036); see docs/phases/PHASE_05_A_EXPORT_ENGINE.md.
    #[must_use]
    pub fn builtin() -> Self {
        Capabilities {
            experimental: false,
            evidence_build_ok: true,
            encoders: vec![
                EncoderCap {
                    id: EncoderId::H264Nvenc,
                    codec: VideoCodec::H264,
                    quality: Verification::Verified("EDIT-15..20 (Task 014)"),
                    bitrate: Verification::Verified("EXP-CAP-01 (Task 016, normal path)"),
                    max_size: Verification::Verified("EXP-CAP-01 (Task 016, normal path)"),
                    min_size: (146, 146),
                    max_size_px: (4096, 4096),
                    hardware: Verification::Verified(
                        "ENC-01 (Task 014): VideoEncode engine counter",
                    ),
                },
                EncoderCap {
                    id: EncoderId::H264Mf,
                    codec: VideoCodec::H264,
                    quality: Verification::Verified("EDIT-15..20 (Task 014)"),
                    bitrate: Verification::NotVerified,
                    max_size: Verification::NotVerified,
                    min_size: (64, 64),
                    max_size_px: (4096, 4096),
                    hardware: Verification::NotVerified,
                },
                EncoderCap {
                    id: EncoderId::HevcNvenc,
                    codec: VideoCodec::Hevc,
                    quality: Verification::Verified("EXP-FMT-01 (Task 016, normal path)"),
                    bitrate: Verification::Verified("EXP-FMT-01 (Task 016, normal path)"),
                    max_size: Verification::Verified("EXP-FMT-01 (Task 016, normal path)"),
                    min_size: (144, 144),
                    max_size_px: (8192, 8192),
                    hardware: Verification::NotVerified,
                },
            ],
        }
    }

    /// The same table with every `NotVerified` entry treated as verified, for the scenario that is meant to verify it (see [`Capabilities::experimental`]).
    #[must_use]
    pub fn into_experimental(mut self) -> Self {
        let up = |v: &mut Verification| {
            if *v == Verification::NotVerified {
                *v = Verification::Verified("EXPERIMENT (not verified)");
            }
        };
        for e in &mut self.encoders {
            up(&mut e.quality);
            up(&mut e.bitrate);
            up(&mut e.max_size);
        }
        self.experimental = true;
        self
    }

    /// Whether the muxer can hold this pair, and whether that was demonstrated.
    #[must_use]
    pub fn container_allows(&self, c: Container, v: VideoCodec, a: AudioCodec) -> Verification {
        let mut r = self.container_allows_verified(c, v, a);
        if !self.evidence_build_ok && matches!(r, Verification::Verified(_)) {
            r = Verification::NotVerified;
        }
        if self.experimental && r == Verification::NotVerified {
            return Verification::Verified("EXPERIMENT (not verified)");
        }
        r
    }

    fn container_allows_verified(
        &self,
        c: Container,
        v: VideoCodec,
        a: AudioCodec,
    ) -> Verification {
        match (c, v, a) {
            (Container::Mp4, VideoCodec::H264, AudioCodec::Aac) => {
                Verification::Verified("EDIT-15..20 (Task 014)")
            }
            (
                Container::Mp4 | Container::Matroska,
                VideoCodec::H264 | VideoCodec::Hevc,
                AudioCodec::Aac,
            ) => Verification::Verified("EXP-FMT-01 (Task 016, normal path)"),
            (Container::WebM, VideoCodec::H264 | VideoCodec::Hevc, _)
            | (Container::WebM, _, AudioCodec::Aac) => Verification::Unsupported(
                "WebM holds only VP8/VP9/AV1 video and Vorbis/Opus audio, not H.264/HEVC or AAC",
            ),
            // not "impossible in this build": the pinned FFmpeg contains libraries for them, but no scenario of this project demonstrated them
            (Container::WebM, _, _) | (_, VideoCodec::Av1, _) | (_, _, AudioCodec::Opus) => {
                Verification::NotVerified
            }
        }
    }
}

/// FFmpeg version the evidence of [`Capabilities::builtin`] was gathered with (the pinned LGPL build).
pub const EVIDENCE_FFMPEG_PREFIX: &str = "n8.1.3";

/// What this computer and the FFmpeg build really offer (read by the editor; plain data so that this crate needs no media code).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Environment {
    /// Version token of `ffmpeg -version` (`n8.1.3-1018-g945159fc5b-20261130`).
    pub ffmpeg_version: String,
    /// Encoder names present in the build (`h264_nvenc` ...).
    pub encoders_present: Vec<String>,
    /// Encoders that really started on this computer (a 0.1 s test encode succeeded).
    pub encoders_working: Vec<String>,
}

impl Capabilities {
    /// The table as it holds on THIS computer: an encoder that is not in the build, or does not start here, loses every entry; a different FFmpeg build than
    /// the one the evidence was gathered with turns every verified entry back into "not verified".
    #[must_use]
    pub fn resolve(mut self, env: &Environment) -> Self {
        let same_build = env.ffmpeg_version.starts_with(EVIDENCE_FFMPEG_PREFIX);
        self.evidence_build_ok = same_build;
        for e in &mut self.encoders {
            let name = e.id.ffmpeg_name();
            let down = |v: &mut Verification, to: Verification| *v = to;
            if !env.encoders_present.iter().any(|n| n == name) {
                let gone = Verification::Unsupported(NOT_IN_BUILD);
                for v in [
                    &mut e.quality,
                    &mut e.bitrate,
                    &mut e.max_size,
                    &mut e.hardware,
                ] {
                    down(v, gone);
                }
            } else if !env.encoders_working.iter().any(|n| n == name) {
                let gone = Verification::Unsupported(DOES_NOT_START);
                for v in [
                    &mut e.quality,
                    &mut e.bitrate,
                    &mut e.max_size,
                    &mut e.hardware,
                ] {
                    down(v, gone);
                }
            } else if !same_build {
                for v in [
                    &mut e.quality,
                    &mut e.bitrate,
                    &mut e.max_size,
                    &mut e.hardware,
                ] {
                    if matches!(v, Verification::Verified(_)) {
                        down(v, Verification::NotVerified);
                    }
                }
            }
        }
        self
    }
}

/// What is known about the source (filled by the scan of the editor; plain data, so that this crate needs no media code).
#[derive(Debug, Clone, PartialEq)]
pub struct SourceVideo {
    /// Codec name (`h264`, `hevc` ...).
    pub codec: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bits per colour component.
    pub bit_depth: u8,
    /// True when the stream is HDR (PQ or HLG transfer, or BT.2020 primaries).
    pub hdr: bool,
    /// True when the chroma format is 4:2:0.
    pub chroma_420: bool,
    /// Nominal frame rate (average) as a fraction.
    pub fps: (u32, u32),
    /// True when frame times are not on one constant grid.
    pub variable_rate: bool,
    /// Highest instantaneous rate in thousandths of a frame per second (only for a variable-rate source).
    pub peak_fps_milli: Option<u32>,
}

/// One audio track of the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceAudio {
    /// Stable id.
    pub id: String,
    /// Sample rate.
    pub sample_rate: u32,
    /// Channels.
    pub channels: u16,
}

/// The source as the export sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// The picture.
    pub video: SourceVideo,
    /// All audio tracks (which of them are written is decided by the edit document).
    pub audio: Vec<SourceAudio>,
}

/// One reason a request cannot be executed. All reasons are collected, so the person sees everything to change at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The container cannot hold the codec pair.
    IncompatibleCombination {
        /// Explanation.
        why: String,
    },
    /// Possible in principle, not demonstrated on this build.
    NotVerified {
        /// What.
        what: String,
    },
    /// No encoder for this codec / this encoder preference.
    NoEncoder {
        /// Why.
        why: String,
    },
    /// The source cannot be exported without a conversion the application does not do.
    SourceNotSupported {
        /// Why.
        why: String,
    },
    /// A numeric parameter is outside the allowed range.
    OutOfRange {
        /// What and the allowed range.
        what: String,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text(MsgLang::Pl))
    }
}

impl Problem {
    /// The message in the language the caller names; the explanation inside is the one [`validate_in`] wrote for the same language.
    #[must_use]
    pub fn text(&self, lang: MsgLang) -> String {
        let en = lang == MsgLang::En;
        match self {
            Problem::IncompatibleCombination { why } if en => {
                format!("Combination not allowed: {why}")
            }
            Problem::IncompatibleCombination { why } => format!("Niedozwolona kombinacja: {why}"),
            Problem::NotVerified { what } if en => format!(
                "Not available: {what} has not been verified in this version (it is not offered until it passes a test)"
            ),
            Problem::NotVerified { what } => format!(
                "Niedostępne: {what} nie zostało zweryfikowane w tej wersji (nie jest oferowane, dopóki nie przejdzie testu)"
            ),
            Problem::NoEncoder { why } if en => format!("No encoder: {why}"),
            Problem::NoEncoder { why } => format!("Brak kodera: {why}"),
            Problem::SourceNotSupported { why } if en => format!("Source not supported: {why}"),
            Problem::SourceNotSupported { why } => format!("Źródło nieobsługiwane: {why}"),
            Problem::OutOfRange { what } if en => format!("Value out of range: {what}"),
            Problem::OutOfRange { what } => format!("Wartość poza zakresem: {what}"),
        }
    }
}

/// The reasons the table itself stores (`Verification::Unsupported`) are fixed texts; the two Polish ones have an English form.
fn table_reason(why: &'static str, lang: MsgLang) -> &'static str {
    match why {
        NOT_IN_BUILD if lang == MsgLang::En => "the FFmpeg version in use has no such encoder",
        DOES_NOT_START if lang == MsgLang::En => {
            "the encoder does not start on this computer (no suitable hardware or driver)"
        }
        other => other,
    }
}

const NOT_IN_BUILD: &str = "tego kodera nie ma w używanej wersji FFmpeg";
const DOES_NOT_START: &str =
    "koder nie uruchamia się na tym komputerze (brak odpowiedniego sprzętu lub sterownika)";

/// The request after validation: the encoder is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validated {
    /// The encoder that will be used (chosen here, never changed later without telling).
    pub encoder: EncoderCap,
}

/// Smallest and largest video bit rate (kbit/s) accepted for a manual target.
pub const VIDEO_KBPS_RANGE: (u32, u32) = (100, 150_000);
/// Smallest and largest audio bit rate per track (kbit/s).
pub const AUDIO_KBPS_RANGE: (u32, u32) = (32, 512);

/// Checks `req` against the source and the table. `Ok` only when nothing is wrong; otherwise EVERY problem is returned and nothing is started.
pub fn validate(
    req: &ExportRequest,
    source: &Source,
    caps: &Capabilities,
) -> Result<Validated, Vec<Problem>> {
    validate_in(req, source, caps, MsgLang::Pl)
}

/// [`validate`] with the explanations in the language the caller names.
pub fn validate_in(
    req: &ExportRequest,
    source: &Source,
    caps: &Capabilities,
    lang: MsgLang,
) -> Result<Validated, Vec<Problem>> {
    let en = lang == MsgLang::En;
    let mut problems = Vec::new();

    // source: no implicit colour conversion, no silent codec change
    let v = &source.video;
    // H.264 since Task 014; HEVC (Main, 8-bit, SDR, 4:2:0 - the checks below stay in force) since Task 024 (HEVC-EXP-R)
    if !matches!(v.codec.as_str(), "h264" | "hevc") {
        problems.push(Problem::SourceNotSupported {
            why: if en {
                format!(
                    "the source video is {} (export in this version takes H.264 and HEVC sources; fast save works for other codecs)",
                    v.codec
                )
            } else {
                format!(
                    "wideo źródłowe to {} (eksport w tej wersji obsługuje źródła H.264 i HEVC; zapis szybki działa dla innych kodeków)",
                    v.codec
                )
            },
        });
    }
    if v.bit_depth != 8 {
        problems.push(Problem::SourceNotSupported {
            why: if en {
                format!(
                    "{} bits per component; converting to 8 bits would change how the film looks and is not done silently",
                    v.bit_depth
                )
            } else {
                format!(
                    "{} bitów na składową; konwersja do 8 bitów zmieniłaby wygląd filmu i nie jest wykonywana niejawnie",
                    v.bit_depth
                )
            },
        });
    }
    if v.hdr {
        problems.push(Problem::SourceNotSupported {
            why: if en {
                "HDR film; converting to SDR would change how it looks and is not supported".into()
            } else {
                "film HDR; konwersja do SDR zmieniłaby wygląd i nie jest obsługiwana".into()
            },
        });
    }
    if !v.chroma_420 {
        problems.push(Problem::SourceNotSupported {
            why: if en {
                "chroma format other than 4:2:0; it is not converted silently".into()
            } else {
                "format próbkowania barw inny niż 4:2:0; konwersja nie jest wykonywana niejawnie"
                    .into()
            },
        });
    }

    // combination: container x codecs
    match caps.container_allows(req.container, req.video_codec, req.audio_codec) {
        Verification::Verified(_) => {}
        Verification::NotVerified => problems.push(Problem::NotVerified {
            what: format!(
                "{} + {} + AAC",
                req.container.label(),
                req.video_codec.label()
            ),
        }),
        Verification::Unsupported(why) => problems.push(Problem::IncompatibleCombination {
            why: format!(
                "{} + {} ({})",
                req.container.label(),
                req.video_codec.label(),
                table_reason(why, lang)
            ),
        }),
    }

    // numbers
    if req.max_attempts == 0 || req.max_attempts > crate::request::MAX_ATTEMPTS {
        problems.push(Problem::OutOfRange {
            what: if en {
                format!(
                    "number of encoding attempts {} (allowed 1..={})",
                    req.max_attempts,
                    crate::request::MAX_ATTEMPTS
                )
            } else {
                format!(
                    "liczba prób kodowania {} (dozwolone 1..={})",
                    req.max_attempts,
                    crate::request::MAX_ATTEMPTS
                )
            },
        });
    }
    let (alo, ahi) = AUDIO_KBPS_RANGE;
    let mut audio_rates = vec![(
        if en { "default" } else { "domyślny" }.to_string(),
        req.audio_kbps,
    )];
    audio_rates.extend(req.audio_overrides.iter().cloned());
    for (t, k) in audio_rates {
        if !(alo..=ahi).contains(&k) {
            problems.push(Problem::OutOfRange {
                what: if en {
                    format!("audio bit rate {k} kbit/s ({t}), allowed {alo}..={ahi}")
                } else {
                    format!("bitrate audio {k} kbit/s ({t}), dozwolone {alo}..={ahi}")
                },
            });
        }
    }
    if let QualityMode::TargetBitrate { video_kbps } = req.quality {
        let (lo, hi) = VIDEO_KBPS_RANGE;
        if !(lo..=hi).contains(&video_kbps) {
            problems.push(Problem::OutOfRange {
                what: if en {
                    format!("picture bit rate {video_kbps} kbit/s, allowed {lo}..={hi}")
                } else {
                    format!("bitrate obrazu {video_kbps} kbit/s, dozwolone {lo}..={hi}")
                },
            });
        }
    }

    // encoder: the first verified one for the codec and the rate-control mode asked for
    let candidates: Vec<&EncoderCap> = caps
        .encoders
        .iter()
        .filter(|e| e.codec == req.video_codec)
        .filter(|e| match req.encoder {
            EncoderPreference::Auto => true,
            EncoderPreference::Nvenc => matches!(e.id, EncoderId::H264Nvenc | EncoderId::HevcNvenc),
            EncoderPreference::MediaFoundation => e.id == EncoderId::H264Mf,
        })
        .collect();
    let chosen = candidates
        .iter()
        .find(|e| e.mode(&req.quality).is_verified());
    if chosen.is_none() {
        if let Some(first) = candidates.first() {
            let mode = match (en, req.quality) {
                (false, QualityMode::Preferred(_)) => "sterowanie jakością",
                (false, QualityMode::TargetBitrate { .. }) => "docelowy bitrate",
                (false, QualityMode::MaxSize(_)) => "limit rozmiaru pliku",
                (true, QualityMode::Preferred(_)) => "quality control",
                (true, QualityMode::TargetBitrate { .. }) => "target bit rate",
                (true, QualityMode::MaxSize(_)) => "file size limit",
            };
            problems.push(Problem::NotVerified {
                what: if en {
                    format!(
                        "{mode} for the encoder {} (the encoder does not provide it in a verified way)",
                        first.id.ffmpeg_name()
                    )
                } else {
                    format!(
                        "{mode} dla kodera {} (koder go nie zapewnia w zweryfikowany sposób)",
                        first.id.ffmpeg_name()
                    )
                },
            });
        } else {
            problems.push(Problem::NoEncoder {
                why: if en {
                    format!(
                        "no encoder of this version writes {} with the chosen encoder settings",
                        req.video_codec.label()
                    )
                } else {
                    format!(
                        "żaden koder tej wersji nie zapisuje {} z wybranymi ustawieniami kodera",
                        req.video_codec.label()
                    )
                },
            });
        }
    }

    match (problems.is_empty(), chosen) {
        (true, Some(e)) => Ok(Validated {
            encoder: (**e).clone(),
        }),
        _ => Err(problems),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::{QualityProfile, ResolutionChoice};
    use crate::units::ByteLimit;

    pub(crate) fn src() -> Source {
        Source {
            video: SourceVideo {
                codec: "h264".into(),
                width: 1920,
                height: 1080,
                bit_depth: 8,
                hdr: false,
                chroma_420: true,
                fps: (60, 1),
                variable_rate: false,
                peak_fps_milli: None,
            },
            audio: vec![SourceAudio {
                id: "track:1".into(),
                sample_rate: 48_000,
                channels: 2,
            }],
        }
    }

    /// A table in which every H.264 NVENC mode is verified (what the scenarios EXP-05/06 establish), for the model tests.
    pub(crate) fn all_verified() -> Capabilities {
        let mut c = Capabilities::builtin();
        c.encoders[0].bitrate = Verification::Verified("test");
        c.encoders[0].max_size = Verification::Verified("test");
        c
    }

    fn env(version: &str, present: &[&str], working: &[&str]) -> Environment {
        Environment {
            ffmpeg_version: version.into(),
            encoders_present: present.iter().map(|s| (*s).into()).collect(),
            encoders_working: working.iter().map(|s| (*s).into()).collect(),
        }
    }

    #[test]
    fn resolve_keeps_the_evidence_on_the_evidence_build_with_working_encoders() {
        let all = ["h264_nvenc", "hevc_nvenc", "h264_mf"];
        let c = Capabilities::builtin().resolve(&env("n8.1.3-1018-gabc", &all, &all));
        assert!(c.evidence_build_ok);
        let r = ExportRequest {
            container: Container::Matroska,
            video_codec: VideoCodec::Hevc,
            ..ExportRequest::default()
        };
        assert_eq!(
            validate(&r, &src(), &c).map(|v| v.encoder.id),
            Ok(EncoderId::HevcNvenc)
        );
    }

    #[test]
    fn resolve_withdraws_an_encoder_that_is_missing_or_does_not_start_here() {
        let hevc = ExportRequest {
            video_codec: VideoCodec::Hevc,
            ..ExportRequest::default()
        };
        // present in the build but does not start on this computer (no suitable hardware or driver)
        let c = Capabilities::builtin().resolve(&env(
            "n8.1.3",
            &["h264_nvenc", "hevc_nvenc"],
            &["h264_nvenc"],
        ));
        assert!(validate(&hevc, &src(), &c).is_err());
        assert!(validate(&ExportRequest::default(), &src(), &c).is_ok());
        // absent from the build
        let c = Capabilities::builtin().resolve(&env("n8.1.3", &["h264_nvenc"], &["h264_nvenc"]));
        assert!(validate(&hevc, &src(), &c).is_err());
        // nothing starts: even the default request is refused (no encoder), never offered
        let c = Capabilities::builtin().resolve(&env("n8.1.3", &[], &[]));
        assert!(validate(&ExportRequest::default(), &src(), &c).is_err());
    }

    #[test]
    fn another_ffmpeg_build_turns_every_verified_entry_back_into_not_verified() {
        let all = ["h264_nvenc", "hevc_nvenc", "h264_mf"];
        let c = Capabilities::builtin().resolve(&env("n9.0.0", &all, &all));
        assert!(!c.evidence_build_ok);
        assert!(
            !c.container_allows(Container::Mp4, VideoCodec::H264, AudioCodec::Aac)
                .is_verified()
        );
        assert!(validate(&ExportRequest::default(), &src(), &c).is_err());
        // an empty probe (the program could not be asked) is not the evidence build either
        let c = Capabilities::builtin().resolve(&Environment::default());
        assert!(validate(&ExportRequest::default(), &src(), &c).is_err());
    }

    #[test]
    fn the_default_request_is_valid_with_the_builtin_table() {
        let r = validate(&ExportRequest::default(), &src(), &Capabilities::builtin());
        assert_eq!(r.map(|v| v.encoder.id), Ok(EncoderId::H264Nvenc));
    }

    #[test]
    fn webm_with_h264_is_rejected_by_name() {
        let r = ExportRequest {
            container: Container::WebM,
            ..ExportRequest::default()
        };
        let err = validate(&r, &src(), &Capabilities::builtin()).unwrap_err();
        assert!(err.iter().any(
            |p| matches!(p, Problem::IncompatibleCombination { why } if why.contains("WebM"))
        ));
    }

    #[test]
    fn av1_and_opus_are_in_the_model_but_never_available() {
        for r in [
            ExportRequest {
                video_codec: VideoCodec::Av1,
                ..ExportRequest::default()
            },
            ExportRequest {
                audio_codec: AudioCodec::Opus,
                ..ExportRequest::default()
            },
        ] {
            assert!(validate(&r, &src(), &all_verified()).is_err());
        }
    }

    #[test]
    fn an_unverified_combination_is_refused_not_offered() {
        // AV1 and Opus are "not verified" (the pinned build has libraries for them, no scenario demonstrated them) - not "impossible in this build"
        for r in [
            ExportRequest {
                video_codec: VideoCodec::Av1,
                ..ExportRequest::default()
            },
            ExportRequest {
                audio_codec: AudioCodec::Opus,
                ..ExportRequest::default()
            },
            ExportRequest {
                container: Container::WebM,
                video_codec: VideoCodec::Av1,
                audio_codec: AudioCodec::Opus,
                ..ExportRequest::default()
            },
        ] {
            let err = validate(&r, &src(), &Capabilities::builtin()).unwrap_err();
            assert!(
                err.iter().any(|p| matches!(p, Problem::NotVerified { .. })),
                "{err:?}"
            );
        }
    }

    #[test]
    fn size_limit_and_bitrate_modes_are_refused_while_the_encoder_has_no_verified_control() {
        let limit = ByteLimit::from_bytes(25_000_000).unwrap();
        // the builtin table holds the evidence of Task 016 for NVENC; a table WITHOUT it (another build / encoder) refuses both modes
        let mut without = Capabilities::builtin();
        without.encoders[0].bitrate = Verification::NotVerified;
        without.encoders[0].max_size = Verification::NotVerified;
        for q in [
            QualityMode::MaxSize(limit),
            QualityMode::TargetBitrate { video_kbps: 4000 },
        ] {
            let r = ExportRequest {
                quality: q,
                ..ExportRequest::default()
            };
            assert!(validate(&r, &src(), &without).is_err(), "{q:?}");
            assert!(validate(&r, &src(), &all_verified()).is_ok(), "{q:?}");
            assert!(
                validate(&r, &src(), &Capabilities::builtin()).is_ok(),
                "{q:?}"
            );
        }
    }

    #[test]
    fn the_media_foundation_encoder_is_not_chosen_for_a_mode_only_nvenc_verified() {
        let r = ExportRequest {
            encoder: EncoderPreference::MediaFoundation,
            quality: QualityMode::MaxSize(ByteLimit::from_bytes(25_000_000).unwrap()),
            ..ExportRequest::default()
        };
        assert!(validate(&r, &src(), &all_verified()).is_err());
    }

    #[test]
    fn hdr_ten_bit_non420_and_other_codecs_are_refused_without_conversion() {
        for mutate in [
            (|s: &mut Source| s.video.hdr = true) as fn(&mut Source),
            |s| s.video.bit_depth = 10,
            |s| s.video.chroma_420 = false,
            |s| s.video.codec = "av1".into(),
            |s| s.video.codec = "vp9".into(),
        ] {
            let mut s = src();
            mutate(&mut s);
            let err = validate(&ExportRequest::default(), &s, &all_verified()).unwrap_err();
            assert!(
                err.iter()
                    .any(|p| matches!(p, Problem::SourceNotSupported { .. })),
                "{err:?}"
            );
        }
    }

    /// Task 024: an 8-bit SDR 4:2:0 HEVC source is exported like an H.264 one (to H.264 or HEVC); the colour checks apply to it unchanged.
    #[test]
    fn a_plain_hevc_source_is_accepted_and_its_colour_limits_stay() {
        let mut s = src();
        s.video.codec = "hevc".into();
        for codec in [
            crate::request::VideoCodec::H264,
            crate::request::VideoCodec::Hevc,
        ] {
            let r = ExportRequest {
                video_codec: codec,
                ..ExportRequest::default()
            };
            assert!(validate(&r, &s, &all_verified()).is_ok(), "{codec:?}");
        }
        for mutate in [
            (|s: &mut Source| s.video.hdr = true) as fn(&mut Source),
            |s| s.video.bit_depth = 10,
            |s| s.video.chroma_420 = false,
        ] {
            let mut bad = s.clone();
            mutate(&mut bad);
            let err = validate(&ExportRequest::default(), &bad, &all_verified()).unwrap_err();
            assert!(
                err.iter()
                    .any(|p| matches!(p, Problem::SourceNotSupported { .. })),
                "{err:?}"
            );
        }
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let r = ExportRequest {
            container: Container::WebM,
            audio_kbps: 8,
            max_attempts: 9,
            quality: QualityMode::TargetBitrate { video_kbps: 5 },
            ..ExportRequest::default()
        };
        let mut s = src();
        s.video.hdr = true;
        let err = validate(&r, &s, &all_verified()).unwrap_err();
        assert!(err.len() >= 5, "{err:?}");
    }

    #[test]
    fn out_of_range_numbers_are_refused() {
        for r in [
            ExportRequest {
                audio_kbps: 600,
                ..ExportRequest::default()
            },
            ExportRequest {
                max_attempts: 0,
                ..ExportRequest::default()
            },
            ExportRequest {
                max_attempts: 4,
                ..ExportRequest::default()
            },
            ExportRequest {
                audio_overrides: vec![("track:1".into(), 10)],
                ..ExportRequest::default()
            },
            ExportRequest {
                quality: QualityMode::TargetBitrate { video_kbps: 99 },
                ..ExportRequest::default()
            },
        ] {
            assert!(validate(&r, &src(), &all_verified()).is_err(), "{r:?}");
        }
        let ok = ExportRequest {
            quality: QualityMode::Preferred(QualityProfile::High),
            resolution: ResolutionChoice::MaxHeight(720),
            ..ExportRequest::default()
        };
        assert!(validate(&ok, &src(), &all_verified()).is_ok());
    }
}
