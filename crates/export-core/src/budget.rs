//! The byte budget of a size-limited export.
//!
//! `available_bits_per_second = limit_bytes × 8 / duration_of_the_planned_output_file`, from which the following is subtracted: every audio track that
//! is written (at its own bit rate and for the length of this file), the container overhead and a reserve for the inexactness of the rate control. What
//! remains, divided by the duration, is the bit rate requested from the video encoder.
//!
//! The duration is the REAL duration of the planned output file (the sum of the selected ranges), never the length of the source film. Each output
//! file of a "separate files" export has its own budget.
//!
//! IMPORTANT: this is a first estimate that makes the first encode likely to fit. It is NOT a guarantee: only the measured size of the finished,
//! closed file decides (see [`crate::controller`]). The container overhead model and the reserve are inputs with a documented origin
//! ([`OverheadModel::PROPOSAL`], [`DEFAULT_RESERVE_PERMILLE`]); they are corrected from measurements (docs/PERFORMANCE.md) and a wrong value costs an
//! extra encode, never a file above the limit.

use crate::lang::MsgLang;
use crate::units::ByteLimit;

/// Container overhead (bytes) of a file: the sample tables and headers that are not picture or sound.
///
/// `PROPOSAL`: an a-priori estimate from the structure of MP4 (sample-size table 4 bytes per sample, time/composition tables, chunk offsets). It is
/// replaced by the value measured in EXP-06 (`file size − Σ packet sizes`), see the report of Phase 05-A.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverheadModel {
    /// Headers, `moov`, metadata.
    pub fixed_bytes: u64,
    /// Per video frame.
    pub per_video_frame_bytes: u32,
    /// Per audio packet (AAC: 1024 samples).
    pub per_audio_packet_bytes: u32,
}

impl OverheadModel {
    /// A-priori estimate, see the type documentation.
    pub const PROPOSAL: OverheadModel = OverheadModel {
        fixed_bytes: 8 * 1024,
        per_video_frame_bytes: 16,
        per_audio_packet_bytes: 10,
    };
}

/// Reserve for the inexactness of the rate control, in thousandths of the video payload. A starting value only: the controller does not rely on it.
pub const DEFAULT_RESERVE_PERMILLE: u32 = 30;

/// Samples in one AAC packet.
pub const AAC_FRAME_SAMPLES: u64 = 1024;

/// One audio track that is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioTrackBudget {
    /// Bit rate (kbit/s).
    pub kbps: u32,
    /// Sample rate.
    pub sample_rate: u32,
}

/// Input of the budget of ONE output file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetInput {
    /// The hard limit.
    pub limit: ByteLimit,
    /// Duration of the planned output file, in microseconds.
    pub duration_us: u64,
    /// Number of video frames that file will have (after the frame-rate decision).
    pub video_frames: u64,
    /// Every audio track written to the file.
    pub audio: Vec<AudioTrackBudget>,
    /// Overhead model.
    pub overhead: OverheadModel,
    /// Reserve (thousandths of the video payload).
    pub reserve_permille: u32,
    /// Lowest video bit rate (kbit/s) worth encoding: below it the result is refused instead of produced.
    pub min_video_kbps: u32,
}

/// The budget of one output file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// The limit.
    pub limit_bytes: u64,
    /// All audio tracks.
    pub audio_bytes: u64,
    /// Container overhead.
    pub container_bytes: u64,
    /// Reserve for rate-control inexactness.
    pub reserve_bytes: u64,
    /// What is left for the video payload.
    pub video_bytes: u64,
    /// Video bit rate to request (kbit/s, rounded down).
    pub video_kbps: u32,
    /// `limit × 8 / duration` (kbit/s, rounded down): the total available rate, for display.
    pub total_kbps: u64,
}

/// Why no budget exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetError {
    /// The output file has no duration.
    NoDuration,
    /// Audio and container alone need at least the limit.
    AudioAndOverheadExhaustLimit {
        /// Bytes needed by audio and container.
        needed_bytes: u64,
        /// The limit.
        limit_bytes: u64,
    },
    /// The rate left for the picture is below the minimum worth encoding.
    VideoBelowMinimum {
        /// What is left (kbit/s).
        available_kbps: u32,
        /// The minimum.
        min_kbps: u32,
    },
}

impl std::fmt::Display for BudgetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text(MsgLang::Pl))
    }
}

impl BudgetError {
    /// The message in the language the caller names.
    #[must_use]
    pub fn text(&self, lang: MsgLang) -> String {
        if lang == MsgLang::En {
            return self.english();
        }
        match self {
            BudgetError::NoDuration => "plik wynikowy nie ma długości".to_string(),
            BudgetError::AudioAndOverheadExhaustLimit {
                needed_bytes,
                limit_bytes,
            } => format!(
                "same ścieżki audio i narzut kontenera potrzebują {needed_bytes} B, a limit to {limit_bytes} B: zwiększ limit, skróć film, obniż bitrate audio lub wyłącz ścieżki"
            ),
            BudgetError::VideoBelowMinimum {
                available_kbps,
                min_kbps,
            } => format!(
                "na obraz zostaje {available_kbps} kbit/s, a minimum sensownego kodowania to {min_kbps} kbit/s: zwiększ limit, skróć film, obniż rozdzielczość lub bitrate audio"
            ),
        }
    }

    fn english(&self) -> String {
        match self {
            BudgetError::NoDuration => "the output file has no length".to_string(),
            BudgetError::AudioAndOverheadExhaustLimit {
                needed_bytes,
                limit_bytes,
            } => format!(
                "the sound tracks and the container overhead alone need {needed_bytes} B and the limit is {limit_bytes} B: raise the limit, shorten the film, lower the audio bit rate or leave tracks out"
            ),
            BudgetError::VideoBelowMinimum {
                available_kbps,
                min_kbps,
            } => format!(
                "{available_kbps} kbit/s are left for the picture and the lowest sensible encoding is {min_kbps} kbit/s: raise the limit, shorten the film, lower the resolution or the audio bit rate"
            ),
        }
    }
}

fn ceil_div(a: u128, b: u128) -> u128 {
    a.div_ceil(b)
}

/// Bytes an audio track of `kbps` needs for `duration_us` (rounded up).
#[must_use]
pub fn audio_bytes(kbps: u32, duration_us: u64) -> u64 {
    // kbit/s -> bytes/s = kbps * 1000 / 8 = kbps * 125
    u64::try_from(ceil_div(
        u128::from(kbps) * 125 * u128::from(duration_us),
        1_000_000,
    ))
    .unwrap_or(u64::MAX)
}

/// Computes the budget of one file.
pub fn compute(i: &BudgetInput) -> Result<Budget, BudgetError> {
    if i.duration_us == 0 {
        return Err(BudgetError::NoDuration);
    }
    let limit = u128::from(i.limit.bytes());
    let dur = u128::from(i.duration_us);
    let mut audio: u128 = 0;
    let mut audio_packets: u128 = 0;
    for t in &i.audio {
        audio += u128::from(audio_bytes(t.kbps, i.duration_us));
        // packets = ceil(samples / 1024), samples = sample_rate × duration
        let samples = ceil_div(u128::from(t.sample_rate) * dur, 1_000_000);
        audio_packets += ceil_div(samples, u128::from(AAC_FRAME_SAMPLES));
    }
    let container = u128::from(i.overhead.fixed_bytes)
        + u128::from(i.video_frames) * u128::from(i.overhead.per_video_frame_bytes)
        + audio_packets * u128::from(i.overhead.per_audio_packet_bytes);
    let non_video = audio + container;
    if non_video >= limit {
        return Err(BudgetError::AudioAndOverheadExhaustLimit {
            needed_bytes: u64::try_from(non_video).unwrap_or(u64::MAX),
            limit_bytes: i.limit.bytes(),
        });
    }
    let remaining = limit - non_video;
    let reserve = ceil_div(remaining * u128::from(i.reserve_permille), 1000);
    let video = remaining - reserve.min(remaining);
    // kbit/s = bytes × 8 × 10^6 / duration_us / 1000
    let video_kbps = u32::try_from(video * 8000 / dur).unwrap_or(u32::MAX);
    let total_kbps = u64::try_from(limit * 8000 / dur).unwrap_or(u64::MAX);
    if video_kbps < i.min_video_kbps {
        return Err(BudgetError::VideoBelowMinimum {
            available_kbps: video_kbps,
            min_kbps: i.min_video_kbps,
        });
    }
    Ok(Budget {
        limit_bytes: i.limit.bytes(),
        audio_bytes: u64::try_from(audio).unwrap_or(u64::MAX),
        container_bytes: u64::try_from(container).unwrap_or(u64::MAX),
        reserve_bytes: u64::try_from(reserve).unwrap_or(u64::MAX),
        video_bytes: u64::try_from(video).unwrap_or(u64::MAX),
        video_kbps,
        total_kbps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(limit: u64, secs: u64, audio: &[u32]) -> BudgetInput {
        BudgetInput {
            limit: ByteLimit::from_bytes(limit).unwrap(),
            duration_us: secs * 1_000_000,
            video_frames: secs * 60,
            audio: audio
                .iter()
                .map(|k| AudioTrackBudget {
                    kbps: *k,
                    sample_rate: 48_000,
                })
                .collect(),
            overhead: OverheadModel::PROPOSAL,
            reserve_permille: DEFAULT_RESERVE_PERMILLE,
            min_video_kbps: 100,
        }
    }

    #[test]
    fn the_budget_adds_up_to_at_most_the_limit() {
        let b = compute(&input(25_000_000, 60, &[160])).unwrap();
        assert!(
            b.audio_bytes + b.container_bytes + b.reserve_bytes + b.video_bytes <= b.limit_bytes
        );
        // 25 MB over 60 s = 3333 kbit/s in total; audio 160 kbit/s; video ~ 3 Mbit/s after overhead and reserve
        assert_eq!(b.total_kbps, 3333);
        assert!((2900..3200).contains(&b.video_kbps), "{}", b.video_kbps);
        assert_eq!(b.audio_bytes, 1_200_000);
    }

    #[test]
    fn the_real_duration_of_the_output_is_used_not_the_source_length() {
        let short = compute(&input(25_000_000, 10, &[160])).unwrap();
        let long = compute(&input(25_000_000, 60, &[160])).unwrap();
        assert!(
            short.video_kbps > long.video_kbps * 5,
            "{} vs {}",
            short.video_kbps,
            long.video_kbps
        );
    }

    #[test]
    fn every_extra_audio_track_takes_from_the_picture() {
        let one = compute(&input(25_000_000, 60, &[160])).unwrap();
        let three = compute(&input(25_000_000, 60, &[160, 160, 160])).unwrap();
        let five = compute(&input(25_000_000, 60, &[160; 5])).unwrap();
        assert!(three.video_kbps < one.video_kbps && five.video_kbps < three.video_kbps);
        assert_eq!(three.audio_bytes, 3 * one.audio_bytes);
        // the per-track rate matters, not only the count
        let cheap = compute(&input(25_000_000, 60, &[64, 64, 64])).unwrap();
        assert!(cheap.video_kbps > three.video_kbps);
    }

    #[test]
    fn mib_gives_more_room_than_mb() {
        let mb = compute(&input(25 * 1_000_000, 60, &[160])).unwrap();
        let mib = compute(&input(25 * 1_048_576, 60, &[160])).unwrap();
        assert!(mib.video_kbps > mb.video_kbps);
    }

    #[test]
    fn audio_and_overhead_that_use_up_the_limit_are_refused_before_encoding() {
        // 5 tracks x 160 kbit/s for 2000 s = 200 MB of audio against a 10 MB limit
        let e = compute(&input(10_000_000, 2000, &[160; 5])).unwrap_err();
        assert!(
            matches!(e, BudgetError::AudioAndOverheadExhaustLimit { .. }),
            "{e:?}"
        );
        // a limit that only the container header would exceed
        let tiny = BudgetInput {
            limit: ByteLimit::from_bytes(65_536).unwrap(),
            overhead: OverheadModel {
                fixed_bytes: 70_000,
                ..OverheadModel::PROPOSAL
            },
            ..input(65_536, 1, &[])
        };
        assert!(matches!(
            compute(&tiny),
            Err(BudgetError::AudioAndOverheadExhaustLimit { .. })
        ));
    }

    #[test]
    fn a_picture_rate_below_the_minimum_is_refused() {
        // 10 MB over 1 hour with one 160 kbit/s track: ~22 kbit/s for the picture
        let e = compute(&input(10_000_000, 3600, &[160])).unwrap_err();
        // 160 kbit/s of audio alone is 72 MB: audio exhausts it first
        assert!(
            matches!(e, BudgetError::AudioAndOverheadExhaustLimit { .. }),
            "{e:?}"
        );
        // without audio the picture gets 22 kbit/s, below the 100 kbit/s minimum
        let e = compute(&input(10_000_000, 3600, &[])).unwrap_err();
        assert!(
            matches!(e, BudgetError::VideoBelowMinimum { min_kbps: 100, .. }),
            "{e:?}"
        );
    }

    #[test]
    fn zero_duration_is_refused() {
        assert_eq!(
            compute(&input(25_000_000, 0, &[160])),
            Err(BudgetError::NoDuration)
        );
    }

    #[test]
    fn the_sum_never_exceeds_the_limit_for_many_inputs() {
        // deterministic pseudo-random inputs (no external crate); the identity is checked, not a sample of values
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut ok = 0;
        for _ in 0..5000 {
            let limit = 65_536 + next() % 5_000_000_000;
            let secs = 1 + next() % 7200;
            let n = (next() % 6) as usize;
            let audio: Vec<u32> = (0..n).map(|_| 32 + (next() % 480) as u32).collect();
            let mut i = input(limit, secs, &audio);
            i.duration_us = secs * 1_000_000 + next() % 1_000_000;
            i.reserve_permille = (next() % 200) as u32;
            if let Ok(b) = compute(&i) {
                ok += 1;
                assert!(
                    b.audio_bytes + b.container_bytes + b.reserve_bytes + b.video_bytes
                        <= b.limit_bytes,
                    "{i:?} {b:?}"
                );
                // the requested video rate never promises more video bytes than the budget allows (rounded down)
                let promised =
                    u128::from(b.video_kbps) * 1000 / 8 * u128::from(i.duration_us) / 1_000_000;
                assert!(promised <= u128::from(b.video_bytes), "{i:?} {b:?}");
            }
        }
        assert!(
            ok > 500,
            "the generator must produce feasible budgets too ({ok})"
        );
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        let i = BudgetInput {
            limit: ByteLimit::from_bytes(crate::units::MAX_LIMIT_BYTES).unwrap(),
            duration_us: u64::MAX / 4,
            video_frames: u64::MAX / 4,
            audio: vec![
                AudioTrackBudget {
                    kbps: 512,
                    sample_rate: 192_000
                };
                64
            ],
            overhead: OverheadModel::PROPOSAL,
            reserve_permille: 1000,
            min_video_kbps: 0,
        };
        let _ = compute(&i); // must return (Ok or Err), never panic
    }
}
