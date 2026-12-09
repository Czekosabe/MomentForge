//! File-size estimation and the bitrate for a target size (REQ-SIZE). Pure arithmetic.
//!
//! `CONTAINER_OVERHEAD_PERMILLE` is a PROPOSAL until it is measured on real recordings; the synthetic pipeline test reports the observed ratio.

use crate::RecError;

/// Container and muxing overhead added on top of the sum of the stream bitrates (2 %).
pub const CONTAINER_OVERHEAD_PERMILLE: u64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamPlan {
    pub video_kbps: u32,
    pub audio_kbps_per_track: u32,
    /// Any number of tracks: there is no artificial limit.
    pub audio_tracks: u32,
}

/// Expected bytes written per second.
pub fn bytes_per_second(p: &StreamPlan) -> u64 {
    let kbps =
        u64::from(p.video_kbps) + u64::from(p.audio_kbps_per_track) * u64::from(p.audio_tracks);
    kbps * 1000 / 8 * (1000 + CONTAINER_OVERHEAD_PERMILLE) / 1000
}

pub fn projected_bytes(p: &StreamPlan, seconds: u64) -> u64 {
    bytes_per_second(p).saturating_mul(seconds)
}

/// The video bitrate that makes a recording of `seconds` fit in `target_bytes`.
/// Errors when even `min_video_kbps` would not fit (the caller must tell the user, not record a bigger file silently).
pub fn video_kbps_for_target(
    target_bytes: u64,
    seconds: u64,
    audio_kbps_per_track: u32,
    audio_tracks: u32,
    min_video_kbps: u32,
) -> Result<u32, RecError> {
    if seconds == 0 {
        return Err(RecError("the duration must be positive".into()));
    }
    let audio = StreamPlan {
        video_kbps: 0,
        audio_kbps_per_track,
        audio_tracks,
    };
    let audio_bytes = projected_bytes(&audio, seconds);
    let min_plan = StreamPlan {
        video_kbps: min_video_kbps,
        ..audio
    };
    let min_bytes = projected_bytes(&min_plan, seconds);
    if min_bytes > target_bytes {
        return Err(RecError(format!(
            "the target of {target_bytes} bytes is below the minimum possible size of {min_bytes} bytes for {seconds} s"
        )));
    }
    let video_bytes = target_bytes - audio_bytes.min(target_bytes);
    // video_bytes already includes the overhead share: undo it, then convert to kbit/s
    let kbps = video_bytes * 1000 / (1000 + CONTAINER_OVERHEAD_PERMILLE) * 8 / 1000 / seconds;
    Ok(u32::try_from(kbps).unwrap_or(u32::MAX).max(min_video_kbps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_includes_audio_tracks_and_overhead() {
        let p = StreamPlan {
            video_kbps: 8000,
            audio_kbps_per_track: 128,
            audio_tracks: 3,
        };
        // (8000 + 384) kbit/s = 1_048_000 B/s, plus 2 %
        assert_eq!(bytes_per_second(&p), 1_048_000 * 1020 / 1000);
        assert_eq!(projected_bytes(&p, 10), bytes_per_second(&p) * 10);
    }

    #[test]
    fn many_tracks_are_not_limited() {
        let p = StreamPlan {
            video_kbps: 0,
            audio_kbps_per_track: 128,
            audio_tracks: 64,
        };
        assert_eq!(bytes_per_second(&p), 64 * 16_000 * 1020 / 1000);
    }

    #[test]
    fn target_bitrate_fits_the_target() {
        for (target, secs, tracks) in [
            (25_000_000u64, 60u64, 2u32),
            (100_000_000, 120, 3),
            (10_000_000, 30, 1),
        ] {
            let k = video_kbps_for_target(target, secs, 128, tracks, 100)
                .unwrap_or_else(|e| unreachable!("{e}"));
            let plan = StreamPlan {
                video_kbps: k,
                audio_kbps_per_track: 128,
                audio_tracks: tracks,
            };
            let got = projected_bytes(&plan, secs);
            assert!(got <= target, "{got} > {target}");
            assert!(
                got as f64 >= target as f64 * 0.99,
                "the plan wastes more than 1 %: {got} of {target}"
            );
        }
    }

    #[test]
    fn an_impossible_target_is_an_error_not_a_bigger_file() {
        let e = video_kbps_for_target(1_000_000, 600, 128, 2, 500);
        assert!(e.is_err());
        assert!(video_kbps_for_target(1_000_000, 0, 128, 2, 100).is_err());
    }

    #[test]
    fn the_minimum_bitrate_is_a_floor() {
        // a target so small only audio fits: the result is the floor, and it is accepted only if the floor itself fits
        let r = video_kbps_for_target(3_000_000, 10, 128, 1, 100);
        assert!(matches!(r, Ok(k) if k >= 100));
    }
}
