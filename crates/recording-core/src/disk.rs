//! Free-space policy. The decision is a pure function; the probe of the real volume is injected (the production probe arrives with the capture step).

use std::io;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskPolicy {
    /// Space that must stay free for the system and other programs; the recorder never uses it.
    pub reserve_bytes: u64,
    /// Warn when fewer than this many seconds of recording fit.
    pub warn_horizon_s: u64,
    /// Stop safely when fewer than this many seconds fit (time to finalise the file).
    pub stop_horizon_s: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskVerdict {
    Ok,
    Warn {
        seconds_left: u64,
    },
    /// Stop now and finalise: continuing would risk a broken file.
    StopSafely,
}

/// `rate_bytes_per_s` is the expected write rate (see [`crate::size`]); zero means "nothing is being written".
pub fn assess(free_bytes: u64, rate_bytes_per_s: u64, p: &DiskPolicy) -> DiskVerdict {
    let usable = free_bytes.saturating_sub(p.reserve_bytes);
    if usable == 0 {
        return DiskVerdict::StopSafely;
    }
    if rate_bytes_per_s == 0 {
        return DiskVerdict::Ok;
    }
    let secs = usable / rate_bytes_per_s;
    if secs < p.stop_horizon_s {
        DiskVerdict::StopSafely
    } else if secs < p.warn_horizon_s {
        DiskVerdict::Warn { seconds_left: secs }
    } else {
        DiskVerdict::Ok
    }
}

/// Source of the free space of the volume that holds `path`.
pub trait FreeSpaceProbe {
    fn free_bytes(&self, path: &Path) -> io::Result<u64>;
}

/// A probe that returns a fixed number (tests and simulations of a full disk).
#[derive(Debug, Clone, Copy)]
pub struct FixedFreeSpace(pub u64);

impl FreeSpaceProbe for FixedFreeSpace {
    fn free_bytes(&self, _path: &Path) -> io::Result<u64> {
        Ok(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: DiskPolicy = DiskPolicy {
        reserve_bytes: 1000,
        warn_horizon_s: 60,
        stop_horizon_s: 5,
    };

    #[test]
    fn verdict_thresholds() {
        assert_eq!(assess(10_000, 10, &P), DiskVerdict::Ok); // 900 s
        assert_eq!(assess(1_600, 10, &P), DiskVerdict::Ok); // exactly 60 s: not below the warn horizon
        assert_eq!(
            assess(1_599, 10, &P),
            DiskVerdict::Warn { seconds_left: 59 }
        );
        assert_eq!(assess(1_050, 10, &P), DiskVerdict::Warn { seconds_left: 5 }); // exactly the stop horizon: still a warning
        assert_eq!(assess(1_049, 10, &P), DiskVerdict::StopSafely); // 4 s
    }

    #[test]
    fn reserve_is_never_used_and_zero_usable_stops() {
        assert_eq!(assess(1000, 10, &P), DiskVerdict::StopSafely);
        assert_eq!(assess(0, 0, &P), DiskVerdict::StopSafely);
        assert_eq!(assess(999, 0, &P), DiskVerdict::StopSafely);
        assert_eq!(
            assess(1001, 0, &P),
            DiskVerdict::Ok,
            "nothing is written, so nothing is at risk"
        );
    }

    #[test]
    fn the_fixed_probe_returns_its_value() {
        assert_eq!(FixedFreeSpace(7).free_bytes(Path::new("x")).ok(), Some(7));
    }
}
