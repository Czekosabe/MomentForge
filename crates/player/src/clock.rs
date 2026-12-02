//! Presentation clock (safe, pure).
//!
//! `AudioClock` is the single answer to "what media time is being heard now". Its input is the number of frames the output device has PLAYED since
//! the last reset (written minus buffered), supplied by the output thread. Between two updates the clock extrapolates with the wall clock, but only
//! by at most `EXTRAPOLATION_CAP_MS`: when the device stalls (under-run, device removed) the clock stops advancing instead of running ahead of the
//! sound. The value returned to callers is monotonic inside one generation (seek); a seek starts a new generation and may jump.
//!
//! This clock measures what the software hands to the device and what the device reports as consumed. It is NOT an independent proof of the
//! physical synchronisation of loudspeakers and monitor (output latency of the endpoint is outside this measurement).

use std::time::Instant;

use crate::model::{HNS_PER_S, RATE, frame_of, hns_of};

/// Largest extrapolation between two device updates.
pub const EXTRAPOLATION_CAP_MS: u64 = 25;

/// Audio-master clock.
#[derive(Debug, Clone)]
pub struct AudioClock {
    /// Media frame that corresponds to `played == 0` of the current generation.
    base_frame: u64,
    played: u64,
    updated: Instant,
    running: bool,
    last_returned: i64,
    generation: u64,
}

impl AudioClock {
    /// A stopped clock positioned at `media` (100 ns).
    #[must_use]
    pub fn new(media: i64, now: Instant) -> Self {
        Self {
            base_frame: frame_of(media),
            played: 0,
            updated: now,
            running: false,
            last_returned: hns_of(frame_of(media)),
            generation: 0,
        }
    }

    /// Starts a new generation at `media`: the device buffer was flushed, `played` restarts at 0. The monotonic guard is released.
    pub fn reset(&mut self, media: i64, now: Instant) {
        self.base_frame = frame_of(media);
        self.played = 0;
        self.updated = now;
        self.last_returned = hns_of(self.base_frame);
        self.generation += 1;
    }

    /// Records the frames played since the last reset (never decreases inside a generation).
    pub fn update(&mut self, played: u64, now: Instant) {
        if played >= self.played {
            self.played = played;
        }
        self.updated = now;
    }

    /// Whether the clock extrapolates between updates (playing) or stays where the device is (paused).
    pub fn set_running(&mut self, running: bool, now: Instant) {
        if running && !self.running {
            self.updated = now;
        }
        self.running = running;
    }

    /// Generation counter (incremented by `reset`).
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Media time (100 ns) at `now`; monotonic inside a generation.
    pub fn media_at(&mut self, now: Instant) -> i64 {
        let extra_ns = if self.running {
            let e = now.saturating_duration_since(self.updated);
            u64::try_from(e.as_nanos())
                .unwrap_or(u64::MAX)
                .min(EXTRAPOLATION_CAP_MS * 1_000_000)
        } else {
            0
        };
        let extra_frames = extra_ns * u64::from(RATE) / 1_000_000_000;
        let v = hns_of(self.base_frame + self.played + extra_frames);
        if v > self.last_returned {
            self.last_returned = v;
        }
        self.last_returned
    }

    /// Media time without extrapolation and without touching the monotonic guard (for reports).
    #[must_use]
    pub fn device_media(&self) -> i64 {
        hns_of(self.base_frame + self.played)
    }
}

/// Wall-clock offset (ms) of `media` against a reference position; positive when `media` is ahead.
#[must_use]
pub fn skew_ms(media: i64, reference: i64) -> f64 {
    (media - reference) as f64 * 1000.0 / HNS_PER_S as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn position_follows_played_frames_and_extrapolation_is_capped() {
        let t0 = Instant::now();
        let mut c = AudioClock::new(2 * HNS_PER_S, t0);
        c.set_running(true, t0);
        c.update(4800, t0); // 100 ms played
        let p = c.media_at(t0);
        assert_eq!(p, 2 * HNS_PER_S + HNS_PER_S / 10);
        // 10 ms later without an update: extrapolates 10 ms
        let p2 = c.media_at(t0 + Duration::from_millis(10));
        assert_eq!(p2 - p, HNS_PER_S / 100);
        // a stalled device: one second later the clock moved by the cap only
        let p3 = c.media_at(t0 + Duration::from_secs(1));
        assert_eq!(p3 - p, (EXTRAPOLATION_CAP_MS as i64) * HNS_PER_S / 1000);
    }

    #[test]
    fn paused_clock_stays_on_the_device_position() {
        let t0 = Instant::now();
        let mut c = AudioClock::new(0, t0);
        c.update(48_000, t0);
        assert_eq!(c.media_at(t0 + Duration::from_secs(5)), HNS_PER_S);
        c.set_running(true, t0 + Duration::from_secs(5));
        assert_eq!(c.media_at(t0 + Duration::from_secs(5)), HNS_PER_S);
    }

    #[test]
    fn media_time_is_monotonic_inside_a_generation_and_seek_may_jump_back() {
        let t0 = Instant::now();
        let mut c = AudioClock::new(0, t0);
        c.set_running(true, t0);
        c.update(9600, t0);
        let a = c.media_at(t0 + Duration::from_millis(20));
        // a late, smaller device report must not move the clock backwards
        c.update(9600, t0 + Duration::from_millis(21));
        let b = c.media_at(t0 + Duration::from_millis(21));
        assert!(b >= a);
        let g = c.generation();
        c.reset(HNS_PER_S, t0 + Duration::from_millis(30));
        assert_eq!(c.generation(), g + 1);
        assert_eq!(c.media_at(t0 + Duration::from_millis(30)), HNS_PER_S);
    }

    #[test]
    fn skew_is_signed_milliseconds() {
        assert!((skew_ms(HNS_PER_S / 100, 0) - 10.0).abs() < 1e-9);
        assert!((skew_ms(0, HNS_PER_S / 50) + 20.0).abs() < 1e-9);
    }
}
