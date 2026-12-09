//! Exact frame timing. Frame times are derived from the frame index with integer arithmetic, so a long recording never accumulates a rounding drift.

use crate::RecError;

/// A frame rate as an exact fraction (for example 30000/1001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fps {
    num: u32,
    den: u32,
}

impl Fps {
    /// Accepts 1..=240 frames per second.
    pub fn new(num: u32, den: u32) -> Result<Self, RecError> {
        if num == 0 || den == 0 {
            return Err(RecError(
                "frame rate numerator and denominator must be positive".into(),
            ));
        }
        if u64::from(num) > 240 * u64::from(den) {
            return Err(RecError("frame rate above 240 fps is not supported".into()));
        }
        Ok(Fps { num, den })
    }

    /// Whole frames per second (30 for 30/1), used for group-of-pictures sizing.
    pub fn nominal(self) -> u32 {
        self.num.div_ceil(self.den)
    }

    pub fn num(self) -> u32 {
        self.num
    }

    pub fn den(self) -> u32 {
        self.den
    }

    /// Start of frame `index` in nanoseconds, rounded UP (the frame is already due at that instant): `ceil(index * den * 1e9 / num)`.
    pub fn frame_start_ns(self, index: u64) -> u64 {
        let n = u128::from(self.num);
        let v = (u128::from(index) * u128::from(self.den) * 1_000_000_000).div_ceil(n);
        u64::try_from(v).unwrap_or(u64::MAX)
    }

    /// Index of the frame that is due at `ns` (the last frame whose start is at or before `ns`).
    pub fn frame_at_ns(self, ns: u64) -> u64 {
        let v = u128::from(ns) * u128::from(self.num) / (u128::from(self.den) * 1_000_000_000);
        u64::try_from(v).unwrap_or(u64::MAX)
    }

    pub fn as_f64(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// The text FFmpeg accepts for `-framerate`.
    pub fn to_ffmpeg(self) -> String {
        format!("{}/{}", self.num, self.den)
    }
}

/// Largest absolute difference between two lists of timestamps compared pairwise (`None` when either is empty). Used for A/V sync verdicts.
pub fn max_skew_ns(a: &[u64], b: &[u64]) -> Option<u64> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x.abs_diff(*y)).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_rates() {
        assert!(Fps::new(0, 1).is_err());
        assert!(Fps::new(30, 0).is_err());
        assert!(Fps::new(241, 1).is_err());
        assert!(Fps::new(240, 1).is_ok());
    }

    #[test]
    fn frame_times_do_not_drift_over_a_day() {
        let f = Fps::new(30000, 1001).unwrap_or_else(|_| unreachable!());
        let frames_per_day = 30000u64 * 86_400 / 1001;
        // exact: after 1001 frames exactly 1001*1001/30000 seconds have passed
        assert_eq!(f.frame_start_ns(30000), 1_001_000_000_000);
        let t = f.frame_start_ns(frames_per_day);
        assert!(t <= 86_400_000_000_000 && 86_400_000_000_000 - t < 40_000_000);
    }

    #[test]
    fn frame_at_is_the_inverse_of_frame_start() {
        let f = Fps::new(60, 1).unwrap_or_else(|_| unreachable!());
        for i in [0u64, 1, 2, 59, 60, 61, 12345] {
            assert_eq!(f.frame_at_ns(f.frame_start_ns(i)), i, "frame {i}");
            // one nanosecond before the next frame is still this frame
            assert_eq!(f.frame_at_ns(f.frame_start_ns(i + 1) - 1), i);
        }
    }

    #[test]
    fn nominal_rounds_up() {
        assert_eq!(Fps::new(30000, 1001).map(Fps::nominal), Ok(30));
        assert_eq!(Fps::new(60, 1).map(Fps::nominal), Ok(60));
    }

    #[test]
    fn skew_is_pairwise_and_empty_is_none() {
        assert_eq!(max_skew_ns(&[], &[1]), None);
        assert_eq!(max_skew_ns(&[10, 20, 30], &[12, 15, 30]), Some(5));
    }
}
