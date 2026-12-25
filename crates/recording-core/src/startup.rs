//! The start-up of a live recording as a measured, ordered sequence (Task 041, ADR 0071; L-261, L-275).
//!
//! Before Task 041 only the sum `arm_ms` was measured and the interface called the session "recording" at the first picture of the source. Here every
//! step that matters is stamped once, on one monotonic clock (`Instant`), relative to the start of the recording call:
//!
//! `spawn` (helper process started) -> `begin` (source started) -> `first_picture` -> `first_write_done` (the priming picture is in the helper's pipe) ->
//! `helper_ready` (the helper wrote a valid file header: its encoder is open) -> `t0_published` (the common time axis exists: the audio origin is set and the
//! session records) -> `first_slot_written` (the first picture after the priming picture reached the encoder).
//!
//! A started process, a first picture and an accepted pipe write are NOT readiness (the encoder opens only after the first picture and a write only blocks
//! until it did); readiness is the helper's own output (see [`header_is_valid`]). The clock is lock free (one atomic per step, set once, first one wins) and
//! costs next to nothing on the hot path: the writer reads the clock and tries one failing compare-and-swap per written frame (about 0.1 us; the review of
//! Task 041 corrected the earlier claim that only the first two frames touch it).

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// How far the start-up has got, as told to the source (and through it to the supervisor). `Ready` is internal and instantaneous: the recorder goes on to
/// `Recording` by itself, there is no user action between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StartupPhase {
    /// The priming picture is in the encoder's pipe; the encoder is opening (it needs that picture to open: ADR 0071 F1/F2).
    EncoderInitializing,
    /// The helper wrote a valid file header: the encoder is open and consuming.
    EncoderReady,
    /// The common time axis is published: from here content is kept on it and the audio is placed against it.
    Recording,
}

impl StartupPhase {
    /// The word of the worker's protocol line (`<WORD> ms=<since the start of the call>`).
    pub fn line_word(self) -> &'static str {
        match self {
            StartupPhase::EncoderInitializing => "ENCODER-INIT",
            StartupPhase::EncoderReady => "ENCODER-READY",
            StartupPhase::Recording => "RECORDING",
        }
    }
}

/// The steps between the encoder's readiness and the announcement of `Recording`, told to the source just BEFORE each one is taken
/// ([`crate::feed::FrameFeed::start_step`]). A seam for tests only: a test source uses it to hold the recorder at an exact point (a slow disk, a starved
/// thread) and to read the clock there. No product source reacts to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartStep {
    /// The manifest that says "recording" is written next to the real one and flushed to the disk (nothing says "recording" yet).
    PrepareManifest,
    /// That manifest is renamed over the real one.
    CommitManifest,
    /// The rename is done; the last look for a stop or the end of the source comes next.
    ManifestCommitted,
    /// The common time axis was published (the origin of the audio tracks is set); `Recording` is announced next.
    AxisPublished,
}

/// The stamped steps (the discriminant is the index into the clock).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Mark {
    Spawn = 0,
    Begin = 1,
    FirstPicture = 2,
    FirstWriteDone = 3,
    HelperReady = 4,
    T0Published = 5,
    FirstSlotWritten = 6,
}

const MARKS: usize = 7;

/// One stamp per step, in microseconds since `start` (+ 1, so that 0 means "not set"); the first stamp of a step wins.
#[derive(Debug)]
pub struct StartupClock {
    start: Instant,
    at: [AtomicU64; MARKS],
}

impl StartupClock {
    pub fn new(start: Instant) -> Self {
        StartupClock {
            start,
            at: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }

    pub fn mark(&self, m: Mark) {
        let us = u64::try_from(self.start.elapsed().as_micros()).unwrap_or(u64::MAX - 1);
        let _ =
            self.at[m as usize].compare_exchange(0, us + 1, Ordering::AcqRel, Ordering::Relaxed);
    }

    /// Microseconds since the start of the recording call, now.
    pub fn elapsed_us(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    /// Microseconds since the start of the call at which the step happened, `None` when it has not.
    pub fn get(&self, m: Mark) -> Option<u64> {
        match self.at[m as usize].load(Ordering::Acquire) {
            0 => None,
            v => Some(v - 1),
        }
    }

    pub fn snapshot(&self) -> StartupReport {
        StartupReport {
            spawn_us: self.get(Mark::Spawn),
            begin_us: self.get(Mark::Begin),
            first_picture_us: self.get(Mark::FirstPicture),
            first_write_done_us: self.get(Mark::FirstWriteDone),
            helper_ready_us: self.get(Mark::HelperReady),
            t0_published_us: self.get(Mark::T0Published),
            first_slot_written_us: self.get(Mark::FirstSlotWritten),
        }
    }
}

/// The measured start-up of one recording (all times in microseconds since the start of the recording call; `None` = the step never happened, e.g. a stop
/// during the preparation).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartupReport {
    pub spawn_us: Option<u64>,
    pub begin_us: Option<u64>,
    pub first_picture_us: Option<u64>,
    pub first_write_done_us: Option<u64>,
    pub helper_ready_us: Option<u64>,
    pub t0_published_us: Option<u64>,
    pub first_slot_written_us: Option<u64>,
}

impl StartupReport {
    /// The steps that happened are in the order of the contract (a step that did not happen is skipped).
    pub fn is_ordered(&self) -> bool {
        let steps = [
            self.spawn_us,
            self.begin_us,
            self.first_picture_us,
            self.first_write_done_us,
            self.helper_ready_us,
            self.t0_published_us,
            self.first_slot_written_us,
        ];
        let mut last = 0u64;
        for s in steps.into_iter().flatten() {
            if s < last {
                return false;
            }
            last = s;
        }
        true
    }

    /// The recording reached the state "recording" (the time axis was published).
    pub fn reached_recording(&self) -> bool {
        self.t0_published_us.is_some()
    }

    /// The step that must never be skipped: "recording" was announced only after the helper had proven itself ready.
    pub fn recording_after_ready(&self) -> bool {
        match (self.helper_ready_us, self.t0_published_us) {
            (Some(r), Some(t)) => t >= r,
            (None, Some(_)) => false,
            _ => true,
        }
    }

    /// Time the encoder needed to open: from the first picture of the source - which is the priming picture - to the helper's valid header. Includes the
    /// time the picture waited to enter the pipe (a helper that is still starting does not read it: `first_write_done` shows how long that was).
    pub fn init_us(&self) -> Option<u64> {
        Some(self.helper_ready_us?.saturating_sub(self.first_picture_us?))
    }

    /// Time from the helper's readiness to the publication of the time axis (the phase alignment of the slot grid).
    pub fn align_us(&self) -> Option<u64> {
        Some(self.t0_published_us?.saturating_sub(self.helper_ready_us?))
    }

    /// Everything before the recording: from the start of the call to the published axis. This is preparation, never recorded material.
    pub fn prepare_us(&self) -> Option<u64> {
        self.t0_published_us
    }
}

/// True when `path` starts with a valid MP4 header box: a size, then `ftyp`. This is what the encoder helper writes when its encoder is open and its muxer
/// initialised (E1 of Task 041: the file stays empty until then). A file that merely exists, or has some bytes, is not proof.
pub fn header_is_valid(path: &Path) -> bool {
    let mut b = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok()
        && &b[4..8] == b"ftyp"
        && u32::from_be_bytes([b[0], b[1], b[2], b[3]]) >= 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_stamp_of_a_step_wins_and_unset_steps_are_none() {
        let c = StartupClock::new(Instant::now());
        assert_eq!(c.get(Mark::HelperReady), None);
        c.mark(Mark::HelperReady);
        let first = c.get(Mark::HelperReady).expect("set");
        std::thread::sleep(std::time::Duration::from_millis(3));
        c.mark(Mark::HelperReady);
        assert_eq!(c.get(Mark::HelperReady), Some(first), "never overwritten");
        assert_eq!(c.snapshot().t0_published_us, None);
    }

    #[test]
    fn ordering_and_the_ready_before_recording_rule_are_checked() {
        let ok = StartupReport {
            spawn_us: Some(10),
            begin_us: Some(20),
            first_picture_us: Some(30),
            first_write_done_us: Some(40),
            helper_ready_us: Some(900),
            t0_published_us: Some(1000),
            first_slot_written_us: Some(1100),
        };
        assert!(ok.is_ordered() && ok.recording_after_ready() && ok.reached_recording());
        assert_eq!(ok.init_us(), Some(870));
        assert_eq!(ok.align_us(), Some(100));
        // "recording" before the helper was ready, or without any readiness at all, is a contract violation
        let early = StartupReport {
            t0_published_us: Some(500),
            ..ok
        };
        assert!(!early.recording_after_ready());
        let unready = StartupReport {
            helper_ready_us: None,
            ..ok
        };
        assert!(!unready.recording_after_ready());
        // a stop during the preparation: no axis, nothing violated
        let stopped = StartupReport {
            helper_ready_us: None,
            t0_published_us: None,
            first_slot_written_us: None,
            ..ok
        };
        assert!(
            stopped.is_ordered() && stopped.recording_after_ready() && !stopped.reached_recording()
        );
        let disordered = StartupReport {
            begin_us: Some(5),
            first_picture_us: Some(3),
            ..ok
        };
        assert!(!disordered.is_ordered());
    }

    #[test]
    fn only_a_real_mp4_header_counts_as_a_ready_helper() {
        let dir = std::env::temp_dir().join(format!("mf-startup-hdr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let p = dir.join("x.part");
        assert!(!header_is_valid(&p), "a missing file is not ready");
        std::fs::write(&p, b"").expect("write");
        assert!(!header_is_valid(&p), "an empty file is not ready");
        std::fs::write(&p, b"\0\0\0").expect("write");
        assert!(!header_is_valid(&p), "a short file is not ready");
        std::fs::write(&p, b"some bytes that are not a header").expect("write");
        assert!(
            !header_is_valid(&p),
            "bytes that merely exist are not ready"
        );
        let mut hdr = vec![0, 0, 0, 24];
        hdr.extend_from_slice(b"ftypisom");
        hdr.extend_from_slice(&[0u8; 12]);
        std::fs::write(&p, &hdr).expect("write");
        assert!(header_is_valid(&p));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
