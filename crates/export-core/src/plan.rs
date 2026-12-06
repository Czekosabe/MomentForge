//! The export plan: the request, the source and the planned output files combined into what is shown to the person BEFORE anything is encoded, and
//! what the executor then follows. Pure: building a plan starts no process and touches no file.
//!
//! An estimate and a guarantee are different things and are kept in different fields ([`SizeEstimate`]): only a size-limited export has a guaranteed
//! maximum, and even then it is the guarantee about the file that is ACCEPTED (measured after encoding), not a prediction.

use crate::budget::{
    AAC_FRAME_SAMPLES, AudioTrackBudget, Budget, BudgetError, BudgetInput,
    DEFAULT_RESERVE_PERMILLE, OverheadModel, audio_bytes,
};
use crate::caps::{Capabilities, EncoderCap, Problem, Source, validate};
use crate::geometry::{FpsPlan, Geometry, GeometryError, compute as compute_geometry};
use crate::request::{ExportRequest, QualityMode};

/// Lowest video bit rate (kbit/s) worth encoding in a size-limited export (below it the picture is not usable at any resolution a person chooses).
pub const MIN_VIDEO_KBPS: u32 = 100;
/// Upper bound of the video rate of the quality-controlled mode (kbit/s), as in the exact save of Phase 04-B.
pub const QUALITY_MAXRATE_KBPS: u32 = 40_000;

/// One output file as planned by the edit core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInput {
    /// Position among the files.
    pub index: usize,
    /// Duration of the picture span of this file (microseconds), the sum of its ranges.
    pub duration_us: u64,
}

/// One audio track that will be written (chosen in the edit document).
#[derive(Debug, Clone, PartialEq)]
pub struct TrackInput {
    /// Stable id.
    pub id: String,
    /// Sample rate.
    pub sample_rate: u32,
    /// Gain baked into the result (1.0 = unchanged).
    pub gain: f32,
}

/// How the encoder is told to control the rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateControl {
    /// Constant quality (`cq`), capped by `maxrate_kbps`. No size promise.
    Quality {
        /// Constant-quality value (lower = better).
        cq: u8,
        /// Upper bound of the video rate (kbit/s).
        maxrate_kbps: u32,
    },
    /// Target video rate. Not a limit.
    Bitrate {
        /// kbit/s.
        video_kbps: u32,
    },
    /// Starting rate of a size-limited export; the controller lowers it if the measured file is too large.
    SizeLimited {
        /// First video rate (kbit/s).
        initial_video_kbps: u32,
        /// Hard limit (bytes).
        limit_bytes: u64,
    },
}

/// What can be said about the size of one output file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeEstimate {
    /// Expected size (an estimate, not a promise), if one can be given.
    pub expected_bytes: Option<u64>,
    /// An upper bound used for the free-space check (rate bounds × duration + overhead).
    pub upper_bound_bytes: u64,
    /// A size that the ACCEPTED file never exceeds (size-limited export only).
    pub guaranteed_max_bytes: Option<u64>,
}

/// One output file of the plan.
#[derive(Debug, Clone, PartialEq)]
pub struct FilePlan {
    /// Position.
    pub index: usize,
    /// Duration (microseconds).
    pub duration_us: u64,
    /// Video frames expected (after the frame-rate decision).
    pub video_frames: u64,
    /// Rate control.
    pub rate: RateControl,
    /// Budget (size-limited export only).
    pub budget: Option<Budget>,
    /// Size statements.
    pub size: SizeEstimate,
}

/// An audio track of the result with its rate.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioOut {
    /// Track id.
    pub id: String,
    /// Bit rate (kbit/s).
    pub kbps: u32,
    /// Baked gain.
    pub gain: f32,
}

/// The plan.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportPlan {
    /// The request it was made from.
    pub request: ExportRequest,
    /// The encoder chosen (never changed silently later).
    pub encoder: EncoderCap,
    /// Picture size and frame rate.
    pub geometry: Geometry,
    /// Audio tracks written.
    pub audio: Vec<AudioOut>,
    /// Output files.
    pub files: Vec<FilePlan>,
}

/// Why no plan was made. Nothing has been encoded.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanError {
    /// The request cannot be executed (all reasons).
    Invalid(Vec<Problem>),
    /// The picture cannot be written at a valid size.
    Geometry(GeometryError),
    /// A file's budget does not exist.
    Budget {
        /// Which file.
        file_index: usize,
        /// Why.
        error: BudgetError,
    },
    /// There is nothing to export.
    NoFiles,
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::Invalid(ps) => {
                for (i, p) in ps.iter().enumerate() {
                    if i > 0 {
                        f.write_str("; ")?;
                    }
                    write!(f, "{p}")?;
                }
                Ok(())
            }
            PlanError::Geometry(g) => write!(f, "Rozmiar obrazu: {g}"),
            PlanError::Budget { file_index, error } => {
                write!(f, "Plik {}: {error}", file_index + 1)
            }
            PlanError::NoFiles => f.write_str("Nie ma czego eksportować (brak zakresów)"),
        }
    }
}

/// Frames a file of `duration_us` has at the output rate.
fn frames_for(duration_us: u64, src_fps: (u32, u32), fps: FpsPlan) -> u64 {
    let (n, d) = match fps {
        FpsPlan::Passthrough => (u64::from(src_fps.0.max(1)), u64::from(src_fps.1.max(1))),
        FpsPlan::Constant { num, den } => (u64::from(num), u64::from(den.max(1))),
    };
    u64::try_from((u128::from(duration_us) * u128::from(n)).div_ceil(1_000_000 * u128::from(d)))
        .unwrap_or(u64::MAX)
}

/// Builds the plan, or says why not. Does everything that can be decided without encoding, so an impossible request is refused BEFORE the first byte.
pub fn build(
    req: &ExportRequest,
    source: &Source,
    caps: &Capabilities,
    files: &[FileInput],
    tracks: &[TrackInput],
    overhead: OverheadModel,
) -> Result<ExportPlan, PlanError> {
    if files.is_empty() {
        return Err(PlanError::NoFiles);
    }
    let validated = validate(req, source, caps).map_err(PlanError::Invalid)?;
    let geometry = compute_geometry(&source.video, req.resolution, req.fps, &validated.encoder)
        .map_err(PlanError::Geometry)?;
    let audio: Vec<AudioOut> = tracks
        .iter()
        .map(|t| AudioOut {
            id: t.id.clone(),
            kbps: req.audio_kbps_of(&t.id),
            gain: t.gain,
        })
        .collect();
    let mut out = Vec::new();
    for f in files {
        let frames = frames_for(f.duration_us, source.video.fps, geometry.fps);
        let secs_up = f.duration_us.div_ceil(1_000_000).max(1);
        let audio_total: u64 = audio
            .iter()
            .map(|a| audio_bytes(a.kbps, f.duration_us))
            .sum();
        let packets: u64 = tracks
            .iter()
            .map(|t| {
                (u128::from(t.sample_rate) * u128::from(f.duration_us))
                    .div_ceil(1_000_000)
                    .div_ceil(u128::from(AAC_FRAME_SAMPLES)) as u64
            })
            .sum();
        let container = overhead.fixed_bytes
            + frames * u64::from(overhead.per_video_frame_bytes)
            + packets * u64::from(overhead.per_audio_packet_bytes);
        let (rate, budget, size) = match req.quality {
            QualityMode::Preferred(p) => (
                RateControl::Quality {
                    cq: p.cq(),
                    maxrate_kbps: QUALITY_MAXRATE_KBPS,
                },
                None,
                SizeEstimate {
                    expected_bytes: None,
                    upper_bound_bytes: (u64::from(QUALITY_MAXRATE_KBPS) * 125 * secs_up
                        + audio_total
                        + container)
                        * 102
                        / 100,
                    guaranteed_max_bytes: None,
                },
            ),
            QualityMode::TargetBitrate { video_kbps } => {
                let video = u64::from(video_kbps) * 125 * secs_up;
                (
                    RateControl::Bitrate { video_kbps },
                    None,
                    SizeEstimate {
                        expected_bytes: Some(video + audio_total + container),
                        upper_bound_bytes: (video * 125 / 100) + audio_total + container,
                        guaranteed_max_bytes: None,
                    },
                )
            }
            QualityMode::MaxSize(limit) => {
                let b = crate::budget::compute(&BudgetInput {
                    limit,
                    duration_us: f.duration_us,
                    video_frames: frames,
                    audio: audio
                        .iter()
                        .zip(tracks)
                        .map(|(a, t)| AudioTrackBudget {
                            kbps: a.kbps,
                            sample_rate: t.sample_rate,
                        })
                        .collect(),
                    overhead,
                    reserve_permille: DEFAULT_RESERVE_PERMILLE,
                    min_video_kbps: MIN_VIDEO_KBPS,
                })
                .map_err(|e| PlanError::Budget {
                    file_index: f.index,
                    error: e,
                })?;
                (
                    RateControl::SizeLimited {
                        initial_video_kbps: b.video_kbps,
                        limit_bytes: limit.bytes(),
                    },
                    Some(b),
                    SizeEstimate {
                        expected_bytes: Some(b.video_bytes + b.audio_bytes + b.container_bytes),
                        upper_bound_bytes: limit.bytes(),
                        guaranteed_max_bytes: Some(limit.bytes()),
                    },
                )
            }
        };
        out.push(FilePlan {
            index: f.index,
            duration_us: f.duration_us,
            video_frames: frames,
            rate,
            budget,
            size,
        });
    }
    Ok(ExportPlan {
        request: req.clone(),
        encoder: validated.encoder,
        geometry,
        audio,
        files: out,
    })
}

fn fmt_fps(source: (u32, u32), plan: FpsPlan) -> String {
    let show = |n: u32, d: u32| -> String {
        if d <= 1 {
            format!("{n}")
        } else {
            format!("{:.2}", f64::from(n) / f64::from(d))
        }
    };
    match plan {
        FpsPlan::Passthrough => format!(
            "{} FPS (jak w źródle, bez konwersji na stałą liczbę klatek)",
            show(source.0, source.1.max(1))
        ),
        FpsPlan::Constant { num, den } => format!(
            "{} FPS (stała liczba klatek, jawna konwersja z {} FPS; klatki są pomijane)",
            show(num, den),
            show(source.0, source.1.max(1))
        ),
    }
}

fn fmt_mib(b: u64) -> String {
    format!(
        "{:.1} MiB ({:.1} MB)",
        b as f64 / 1_048_576.0,
        b as f64 / 1_000_000.0
    )
}

impl ExportPlan {
    /// Total duration of all files (microseconds).
    #[must_use]
    pub fn total_duration_us(&self) -> u64 {
        self.files.iter().map(|f| f.duration_us).sum()
    }

    /// Label/value rows for the summary shown before the export (Polish, the language of the interface). The caller adds source, number of ranges and the
    /// destination folder, which this crate does not know.
    #[must_use]
    pub fn summary_rows(&self, source_fps: (u32, u32)) -> Vec<(String, String)> {
        let r = &self.request;
        let mut rows = vec![
            (
                "Format".to_string(),
                format!("{} (.{})", r.container.label(), r.container.extension()),
            ),
            (
                "Kodek".to_string(),
                format!(
                    "{} ({}) + AAC",
                    r.video_codec.label(),
                    self.encoder.id.ffmpeg_name()
                ),
            ),
            (
                "Rozdzielczość".to_string(),
                format!(
                    "{}×{}{}",
                    self.geometry.width,
                    self.geometry.height,
                    if self.geometry.scaled {
                        " (przeskalowane z zachowaniem proporcji)"
                    } else {
                        " (jak w źródle)"
                    }
                ),
            ),
            ("FPS".to_string(), fmt_fps(source_fps, self.geometry.fps)),
        ];
        if self.geometry.kept_source_because_not_enlarging {
            rows.push((
                "Uwaga".to_string(),
                "żądana rozdzielczość lub FPS były wyższe niż w źródle; nie są zwiększane"
                    .to_string(),
            ));
        }
        rows.push((
            "Ścieżki audio".to_string(),
            if self.audio.is_empty() {
                "brak (wszystkie wyłączone)".to_string()
            } else {
                self.audio
                    .iter()
                    .map(|a| {
                        format!(
                            "{} {} kbit/s{}",
                            a.id,
                            a.kbps,
                            if (a.gain - 1.0).abs() > f32::EPSILON {
                                format!(", wzmocnienie ×{:.2}", a.gain)
                            } else {
                                String::new()
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            },
        ));
        rows.push((
            "Tryb jakości".to_string(),
            match r.quality {
                QualityMode::Preferred(_) => "preferowana jakość (rozmiar zależy od treści; bez limitu)".to_string(),
                QualityMode::TargetBitrate { video_kbps } => format!(
                    "docelowy bitrate obrazu {video_kbps} kbit/s (to NIE jest limit rozmiaru)"
                ),
                QualityMode::MaxSize(l) => format!(
                    "maksymalny rozmiar pliku {}; plik jest zapisywany tylko jeśli po zakończeniu ma nie więcej bajtów, do {} prób na plik",
                    l.describe(),
                    r.max_attempts
                ),
            },
        ));
        let total_expected: Option<u64> = self.files.iter().map(|f| f.size.expected_bytes).sum();
        rows.push((
            "Szacowany rozmiar".to_string(),
            match total_expected {
                Some(b) => format!("ok. {} — ESTYMACJA, nie gwarancja", fmt_mib(b)),
                None => "nieznany z góry (zależy od treści) — górna granica do kontroli miejsca na dysku: ".to_string()
                    + &fmt_mib(self.files.iter().map(|f| f.size.upper_bound_bytes).sum()),
            },
        ));
        if let QualityMode::MaxSize(l) = r.quality {
            rows.push((
                "Maksymalny rozmiar".to_string(),
                format!(
                    "{} dla KAŻDEGO pliku — gwarantowany tylko dla pliku zaakceptowanego po pomiarze rzeczywistej liczby bajtów",
                    l.describe()
                ),
            ));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caps::{SourceAudio, SourceVideo, Verification};
    use crate::request::{Container, FpsChoice, QualityProfile, ResolutionChoice};
    use crate::units::ByteLimit;

    fn source(fps: (u32, u32)) -> Source {
        Source {
            video: SourceVideo {
                codec: "h264".into(),
                width: 1920,
                height: 1080,
                bit_depth: 8,
                hdr: false,
                chroma_420: true,
                fps,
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

    fn caps() -> Capabilities {
        let mut c = Capabilities::builtin();
        c.encoders[0].bitrate = Verification::Verified("test");
        c.encoders[0].max_size = Verification::Verified("test");
        c
    }

    fn tracks(n: usize) -> Vec<TrackInput> {
        (1..=n)
            .map(|i| TrackInput {
                id: format!("track:{i}"),
                sample_rate: 48_000,
                gain: 1.0,
            })
            .collect()
    }

    fn files(durs_s: &[u64]) -> Vec<FileInput> {
        durs_s
            .iter()
            .enumerate()
            .map(|(i, s)| FileInput {
                index: i,
                duration_us: s * 1_000_000,
            })
            .collect()
    }

    fn limit_req(bytes: u64) -> ExportRequest {
        ExportRequest {
            quality: QualityMode::MaxSize(ByteLimit::from_bytes(bytes).unwrap()),
            ..ExportRequest::default()
        }
    }

    #[test]
    fn a_size_limited_plan_has_a_guaranteed_maximum_and_an_estimate_apart() {
        let p = build(
            &limit_req(25_000_000),
            &source((60, 1)),
            &caps(),
            &files(&[60]),
            &tracks(1),
            OverheadModel::PROPOSAL,
        )
        .unwrap();
        let f = &p.files[0];
        assert_eq!(f.size.guaranteed_max_bytes, Some(25_000_000));
        assert!(
            f.size.expected_bytes.unwrap() < 25_000_000,
            "the estimate is below the limit (reserve)"
        );
        assert!(matches!(
            f.rate,
            RateControl::SizeLimited {
                limit_bytes: 25_000_000,
                ..
            }
        ));
        assert!(f.budget.is_some());
    }

    #[test]
    fn other_modes_never_claim_a_guarantee() {
        for q in [
            QualityMode::Preferred(QualityProfile::Balanced),
            QualityMode::TargetBitrate { video_kbps: 4000 },
        ] {
            let r = ExportRequest {
                quality: q,
                ..ExportRequest::default()
            };
            let p = build(
                &r,
                &source((60, 1)),
                &caps(),
                &files(&[30]),
                &tracks(1),
                OverheadModel::PROPOSAL,
            )
            .unwrap();
            assert_eq!(p.files[0].size.guaranteed_max_bytes, None, "{q:?}");
        }
        let r = ExportRequest {
            quality: QualityMode::Preferred(QualityProfile::Balanced),
            ..ExportRequest::default()
        };
        let p = build(
            &r,
            &source((60, 1)),
            &caps(),
            &files(&[30]),
            &tracks(1),
            OverheadModel::PROPOSAL,
        )
        .unwrap();
        assert_eq!(
            p.files[0].size.expected_bytes, None,
            "quality mode cannot predict a size"
        );
    }

    #[test]
    fn each_separate_file_has_its_own_budget_from_its_own_duration() {
        let p = build(
            &limit_req(25_000_000),
            &source((60, 1)),
            &caps(),
            &files(&[10, 60, 120]),
            &tracks(2),
            OverheadModel::PROPOSAL,
        )
        .unwrap();
        let k: Vec<u32> = p
            .files
            .iter()
            .map(|f| f.budget.unwrap().video_kbps)
            .collect();
        assert!(k[0] > k[1] && k[1] > k[2], "{k:?}");
    }

    #[test]
    fn the_frame_rate_decision_changes_the_frame_count_used_for_the_overhead() {
        let r = ExportRequest {
            fps: FpsChoice::AtMost(30),
            ..limit_req(25_000_000)
        };
        let p60 = build(
            &limit_req(25_000_000),
            &source((60, 1)),
            &caps(),
            &files(&[60]),
            &tracks(1),
            OverheadModel::PROPOSAL,
        )
        .unwrap();
        let p30 = build(
            &r,
            &source((60, 1)),
            &caps(),
            &files(&[60]),
            &tracks(1),
            OverheadModel::PROPOSAL,
        )
        .unwrap();
        assert_eq!(p60.files[0].video_frames, 3600);
        assert_eq!(p30.files[0].video_frames, 1800);
    }

    #[test]
    fn an_impossible_limit_is_refused_before_encoding() {
        let e = build(
            &limit_req(10_000_000),
            &source((60, 1)),
            &caps(),
            &files(&[1800]),
            &tracks(5),
            OverheadModel::PROPOSAL,
        )
        .unwrap_err();
        assert!(
            matches!(e, PlanError::Budget { file_index: 0, .. }),
            "{e:?}"
        );
        assert!(e.to_string().contains("Plik 1"));
    }

    #[test]
    fn an_invalid_request_lists_every_reason_and_builds_nothing() {
        let r = ExportRequest {
            container: Container::WebM,
            ..limit_req(25_000_000)
        };
        let e = build(
            &r,
            &source((60, 1)),
            &Capabilities::builtin(),
            &files(&[60]),
            &tracks(1),
            OverheadModel::PROPOSAL,
        )
        .unwrap_err();
        match e {
            PlanError::Invalid(ps) => assert!(ps.len() >= 2, "{ps:?}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            build(
                &limit_req(25_000_000),
                &source((60, 1)),
                &caps(),
                &[],
                &tracks(1),
                OverheadModel::PROPOSAL
            ),
            Err(PlanError::NoFiles)
        ));
    }

    #[test]
    fn the_summary_separates_estimate_from_guarantee_and_names_both_units() {
        let p = build(
            &limit_req(25_000_000),
            &source((60, 1)),
            &caps(),
            &files(&[60]),
            &tracks(2),
            OverheadModel::PROPOSAL,
        )
        .unwrap();
        let rows = p.summary_rows((60, 1));
        let text = rows
            .iter()
            .map(|(a, b)| format!("{a}: {b}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("ESTYMACJA, nie gwarancja"), "{text}");
        assert!(text.contains("Maksymalny rozmiar"), "{text}");
        assert!(text.contains("25.00 MB") && text.contains("MiB"), "{text}");
        assert!(
            text.contains("track:1") && text.contains("track:2"),
            "{text}"
        );
        assert!(text.contains("H.264") && text.contains("MP4"), "{text}");
    }

    #[test]
    fn a_resolution_and_fps_downgrade_is_visible_in_the_summary() {
        let r = ExportRequest {
            resolution: ResolutionChoice::MaxHeight(720),
            fps: FpsChoice::AtMost(30),
            ..ExportRequest::default()
        };
        let p = build(
            &r,
            &source((60, 1)),
            &caps(),
            &files(&[60]),
            &tracks(1),
            OverheadModel::PROPOSAL,
        )
        .unwrap();
        let text = p
            .summary_rows((60, 1))
            .into_iter()
            .map(|(a, b)| format!("{a}: {b}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("1280×720"), "{text}");
        assert!(text.contains("jawna konwersja"), "{text}");
        assert!(!text.contains("Maksymalny rozmiar"));
    }
}
