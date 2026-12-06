//! Half-open time ranges `[start, end)`.

use crate::time::Time;

/// Why a range is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeError {
    /// `end <= start`: a range has a positive length.
    NotPositive,
}

impl std::fmt::Display for RangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a range must end after it starts")
    }
}

impl std::error::Error for RangeError {}

/// A half-open range `[start, end)` of exact times, `start < end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeRange {
    start: Time,
    end: Time,
}

impl TimeRange {
    /// A range; `end` must be later than `start`.
    pub fn new(start: Time, end: Time) -> Result<Self, RangeError> {
        if end <= start {
            return Err(RangeError::NotPositive);
        }
        Ok(TimeRange { start, end })
    }

    /// Inclusive start.
    #[must_use]
    pub fn start(self) -> Time {
        self.start
    }

    /// Exclusive end.
    #[must_use]
    pub fn end(self) -> Time {
        self.end
    }

    /// Length (exact).
    #[must_use]
    pub fn duration(self) -> Time {
        self.end.checked_sub(self.start).unwrap_or(Time::ZERO)
    }

    /// `start <= t < end`.
    #[must_use]
    pub fn contains(self, t: Time) -> bool {
        self.start <= t && t < self.end
    }

    /// True when the two ranges share at least one instant (touching ranges `[a,b)` `[b,c)` do NOT overlap).
    #[must_use]
    pub fn overlaps(self, o: TimeRange) -> bool {
        self.start < o.end && o.start < self.end
    }

    /// True when `self` ends exactly where `o` starts or the other way round.
    #[must_use]
    pub fn touches(self, o: TimeRange) -> bool {
        self.end == o.start || o.end == self.start
    }

    /// True when `o` lies completely inside `self`.
    #[must_use]
    pub fn encloses(self, o: TimeRange) -> bool {
        self.start <= o.start && o.end <= self.end
    }

    /// The smallest range containing both.
    #[must_use]
    pub fn union_hull(self, o: TimeRange) -> TimeRange {
        TimeRange {
            start: self.start.min(o.start),
            end: self.end.max(o.end),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(a: i64, b: i64) -> TimeRange {
        TimeRange::new(Time::from_millis(a), Time::from_millis(b)).unwrap()
    }

    #[test]
    fn positive_length_only() {
        assert_eq!(
            TimeRange::new(Time::from_secs(1), Time::from_secs(1)),
            Err(RangeError::NotPositive)
        );
        assert_eq!(
            TimeRange::new(Time::from_secs(2), Time::from_secs(1)),
            Err(RangeError::NotPositive)
        );
        assert_eq!(r(0, 1500).duration(), Time::from_millis(1500));
    }

    #[test]
    fn half_open_semantics() {
        let a = r(0, 1000);
        assert!(
            a.contains(Time::ZERO)
                && a.contains(Time::from_millis(999))
                && !a.contains(Time::from_millis(1000))
        );
        assert!(!a.overlaps(r(1000, 2000)), "touching ranges do not overlap");
        assert!(a.touches(r(1000, 2000)) && r(1000, 2000).touches(a) && !a.touches(r(1001, 2000)));
        assert!(a.overlaps(r(999, 2000)) && a.overlaps(r(-5, 1)) && a.overlaps(r(100, 200)));
        assert!(a.encloses(r(100, 200)) && !a.encloses(r(100, 1001)) && a.encloses(a));
        assert_eq!(a.union_hull(r(3000, 4000)), r(0, 4000));
    }
}
