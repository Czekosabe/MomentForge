//! Playback clock (safe, pure). The master clock of this PoC is the system monotonic clock (QPC through `Instant`): there is NO audio device
//! in the PoC (the mixer output is silent), so synchronisation against a hardware audio clock is NOT examined (reported as such).

use std::time::{Duration, Instant};

/// Media time is in 100 ns units (Media Foundation).
pub const HNS_PER_S: i64 = 10_000_000;

/// Pausable, seekable clock with rate 1.0.
#[derive(Debug, Clone)]
pub struct Clock {
    base_wall: Instant,
    base_media: i64,
    paused: bool,
}

impl Clock {
    /// A paused clock at media time `media`.
    #[must_use]
    pub fn new(media: i64, now: Instant) -> Self {
        Self {
            base_wall: now,
            base_media: media,
            paused: true,
        }
    }

    /// Media time at `now`.
    #[must_use]
    pub fn media_at(&self, now: Instant) -> i64 {
        if self.paused {
            self.base_media
        } else {
            self.base_media
                + (now.saturating_duration_since(self.base_wall).as_nanos() / 100) as i64
        }
    }

    /// Starts or resumes running from the current media time.
    pub fn resume(&mut self, now: Instant) {
        if self.paused {
            self.base_wall = now;
            self.paused = false;
        }
    }

    /// Freezes the media time.
    pub fn pause(&mut self, now: Instant) {
        if !self.paused {
            self.base_media = self.media_at(now);
            self.base_wall = now;
            self.paused = true;
        }
    }

    /// Jumps to `media` (keeps the running/paused state).
    pub fn seek(&mut self, media: i64, now: Instant) {
        self.base_media = media;
        self.base_wall = now;
    }

    /// Wall-clock instant at which `media` is due (for a running clock); `None` when paused.
    #[must_use]
    pub fn wall_for(&self, media: i64) -> Option<Instant> {
        if self.paused {
            return None;
        }
        let d = (media - self.base_media).max(0) as u64 * 100;
        Some(self.base_wall + Duration::from_nanos(d))
    }

    /// Whether the clock is paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_clock_does_not_advance_and_running_clock_does() {
        let t0 = Instant::now();
        let mut c = Clock::new(5 * HNS_PER_S, t0);
        assert_eq!(c.media_at(t0 + Duration::from_secs(3)), 5 * HNS_PER_S);
        c.resume(t0);
        assert_eq!(c.media_at(t0 + Duration::from_secs(3)), 8 * HNS_PER_S);
        c.pause(t0 + Duration::from_secs(3));
        assert_eq!(c.media_at(t0 + Duration::from_secs(100)), 8 * HNS_PER_S);
        c.resume(t0 + Duration::from_secs(100));
        assert_eq!(c.media_at(t0 + Duration::from_secs(101)), 9 * HNS_PER_S);
    }

    #[test]
    fn seek_keeps_the_running_state_and_wall_for_is_consistent() {
        let t0 = Instant::now();
        let mut c = Clock::new(0, t0);
        assert!(c.wall_for(HNS_PER_S).is_none());
        c.resume(t0);
        c.seek(10 * HNS_PER_S, t0 + Duration::from_secs(1));
        assert_eq!(c.media_at(t0 + Duration::from_secs(2)), 11 * HNS_PER_S);
        let due = c.wall_for(12 * HNS_PER_S).expect("running");
        assert_eq!(due, t0 + Duration::from_secs(3));
        assert!(!c.is_paused());
    }
}
