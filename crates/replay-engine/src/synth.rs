//! A controlled, directly generating source for tests and for the non-distributed integration target: numbered pictures and three distinguishable audio
//! tracks, paced on the monotonic clock. It reads no screen, no window, no microphone and no system sound.
//!
//! **Picture:** a flat dark grey 1080p-class frame with a moving block (so the encoder has something to do) and two bands of cells in the top-left corner:
//! the frame word of pattern v2 ([`PATTERN_VERSION`]: 24-bit absolute frame number, 8-bit session id and an 8-bit CRC; cell width [`CELL`] px, one band for the
//! bits and one for the inverted bits, so a damaged or scaled picture is detected; 40 cells = 640 px) and the action marker (8-bit number, same structure, 0 = no marker; a marker is also a large white square on the right so it is "visible").
//!
//! **Audio (per track, mono duplicated to both channels):** a 20 ms burst in the track's own window of every 100 ms period (0-20 / 33-53 / 66-86 ms), its
//! frequency `500 + 100 * (period mod 40)` Hz identifies the period, so the absolute content time of any piece of audio is known from the audio itself.

use crate::types::{MediaProvider, Slot, SlotResult};
use replay_buffer::{SourceKey, SourceKind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Name of the frame pattern. v1 (Task 049-051) carried only the low 16 bits of the frame number: the number repeated after 65 536 frames (18 min 12.27 s at
/// 60 FPS), so material older by exactly that amount was indistinguishable. v2 carries the ABSOLUTE number, the session and a check, and the detectors
/// compare absolute numbers, never numbers modulo anything. Proofs recorded before Task 052 are v1 ([`PatternVersion::V1`]).
pub const PATTERN_VERSION: &str = "mf-replay-pattern/2";
pub const CELL: usize = 16;
/// Bits of the absolute frame number in v2 (16 777 216 pictures = 77.6 h at 60 FPS; one 8 h session needs 1 728 000).
pub const NUMBER_BITS: usize = 24;
pub const SESSION_BITS: usize = 8;
pub const CHECK_BITS: usize = 8;
/// Cells of the frame band (v2): number + session + check.
pub const FRAME_BITS: usize = NUMBER_BITS + SESSION_BITS + CHECK_BITS;
/// Cells of the frame band of the old pattern (v1: low 16 bits of the number only).
pub const V1_FRAME_BITS: usize = 16;
/// The first frame number that no longer fits the pattern (a provider ends there instead of repeating numbers).
pub const NUMBER_LIMIT: u64 = 1 << NUMBER_BITS;

/// The pattern generation a detector reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternVersion {
    /// Old proofs: 16-bit number modulo 65 536, no session, no check.
    V1,
    /// Current: absolute number, session id, CRC-8.
    V2,
}

/// CRC-8 (polynomial 0x07, initial value 0) of the four bytes `[n >> 16, n >> 8, n, session]`.
#[must_use]
pub fn frame_check(number: u32, session: u8) -> u8 {
    let mut crc = 0u8;
    for b in [
        (number >> 16) as u8,
        (number >> 8) as u8,
        number as u8,
        session,
    ] {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// The 40-bit frame word of a picture: `number(24) | session(8) | crc(8)`. `number` must be below [`NUMBER_LIMIT`] (the caller never wraps it silently).
#[must_use]
pub fn encode_frame_word(number: u32, session: u8) -> u64 {
    (u64::from(number & (NUMBER_LIMIT as u32 - 1)) << 16)
        | (u64::from(session) << 8)
        | u64::from(frame_check(number & (NUMBER_LIMIT as u32 - 1), session))
}

/// Decodes a 40-bit frame word; `None` when the CRC does not match (a damaged or foreign picture).
#[must_use]
pub fn decode_frame_word(word: u64) -> Option<(u32, u8)> {
    let number = ((word >> 16) & (NUMBER_LIMIT - 1)) as u32;
    let session = ((word >> 8) & 0xFF) as u8;
    (u8::try_from(word & 0xFF).ok()? == frame_check(number, session)).then_some((number, session))
}
pub const MARKER_BITS: usize = 8;
/// Rows of the frame-number band, of the inverted band, and the same for the marker (each `BAND` rows high).
pub const BAND: usize = 16;

/// Window (start, end) in seconds inside every 100 ms period for track `t`.
#[must_use]
pub fn burst_window(track: usize) -> (f64, f64) {
    [(0.0, 0.020), (0.033, 0.053), (0.066, 0.086)][track % 3]
}

#[must_use]
pub fn period_frequency(period: u64) -> f64 {
    500.0 + 100.0 * (period % 40) as f64
}

/// Shared controls of a running generator.
#[derive(Debug, Default)]
pub struct SynthControl {
    /// The marker currently shown (0 = none); changes apply from the next slot that is generated.
    marker: AtomicU64,
    /// The number of slots generated so far (the next slot to generate).
    next_slot: AtomicU64,
    lose_at_slot: AtomicU64,
    /// Extra delay (ms) before each slot is returned: simulates a slow provider.
    slot_delay_ms: AtomicU64,
    /// Tracks silenced from now on (bit mask): a lost audio source gives silence of the same length.
    silenced: AtomicU64,
    log: Mutex<Vec<(u64, u64)>>,
    /// Makes "read the marker and claim the slot" and "read the next slot and change the marker" atomic against each other.
    gate: Mutex<()>,
}

impl SynthControl {
    /// Sets the marker and returns the first slot that will carry it.
    pub fn set_marker(&self, id: u8) -> u64 {
        let _gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let from = self.next_slot.load(Ordering::SeqCst);
        self.marker.store(u64::from(id), Ordering::SeqCst);
        let mut l = self.log.lock().unwrap_or_else(|e| e.into_inner());
        l.push((from, u64::from(id)));
        from
    }
    #[must_use]
    pub fn next_slot(&self) -> u64 {
        self.next_slot.load(Ordering::SeqCst)
    }
    /// The source disappears when slot `n` would be generated.
    pub fn lose_at(&self, n: u64) {
        self.lose_at_slot.store(n + 1, Ordering::SeqCst);
    }
    pub fn set_slot_delay_ms(&self, ms: u64) {
        self.slot_delay_ms.store(ms, Ordering::SeqCst);
    }
    pub fn silence_track(&self, t: usize) {
        self.silenced.fetch_or(1 << t, Ordering::SeqCst);
    }
    /// `(first slot, marker)` changes in order.
    #[must_use]
    pub fn marker_log(&self) -> Vec<(u64, u64)> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[derive(Debug)]
pub struct SynthProvider {
    origin: Instant,
    width: usize,
    height: usize,
    fps: u32,
    tracks: usize,
    total: Option<u64>,
    base: Vec<u8>,
    ctl: Arc<SynthControl>,
    token: u64,
    session: u8,
    /// Absolute number of the first slot (0 normally); slot timing counts from it.
    first_slot: u64,
    noise_rows: usize,
    rng: u64,
}

impl SynthProvider {
    /// `start_in` delays slot 0 (the encoder start-up is then not part of the timeline); `total` bounds the run.
    #[must_use]
    pub fn new(
        width: usize,
        height: usize,
        fps: u32,
        tracks: usize,
        total: Option<u64>,
        start_in: Duration,
        token: u64,
    ) -> (Self, Arc<SynthControl>) {
        assert!(
            width >= FRAME_BITS * CELL,
            "the frame pattern needs at least {} px of width",
            FRAME_BITS * CELL
        );
        let ctl = Arc::new(SynthControl::default());
        let mut base = vec![0u8; width * height * 4];
        for p in base.as_chunks_mut::<4>().0 {
            *p = [48, 48, 48, 255];
        }
        (
            Self {
                origin: Instant::now() + start_in,
                width,
                height,
                fps,
                tracks,
                total,
                base,
                ctl: Arc::clone(&ctl),
                token,
                session: (token % 255) as u8 + 1,
                first_slot: 0,
                noise_rows: 0,
                rng: 0x9E37_79B9_7F4A_7C15,
            },
            ctl,
        )
    }

    /// Sets the session id that every picture carries (1..=255 recommended; the default is derived from the source token).
    #[must_use]
    pub fn with_session(mut self, session: u8) -> Self {
        self.session = session;
        self
    }

    /// Starts the numbering at absolute slot `first` (tests of the end of a long session without waiting for it); the slot clock still starts at the origin.
    #[must_use]
    pub fn with_first_slot(mut self, first: u64) -> Self {
        self.first_slot = first;
        self.ctl.next_slot.store(first, Ordering::SeqCst);
        self
    }

    /// The picture of absolute slot `n` with `marker` (a test hook: encode chosen numbers without running the clock).
    pub fn picture_bgra(&mut self, n: u64, marker: u8) -> Vec<u8> {
        self.picture(n, u64::from(marker))
    }

    /// Rows of pseudo-random picture content per frame (a cheap way to give the encoder real work).
    #[must_use]
    pub fn with_noise_rows(mut self, rows: usize) -> Self {
        self.noise_rows = rows.min(self.height.saturating_sub(4 * BAND + 8));
        self
    }

    fn put_cells_wide(
        buf: &mut [u8],
        width: usize,
        row0: usize,
        bits: usize,
        value: u64,
        inverted: bool,
    ) {
        for i in 0..bits {
            let bit = (value >> (bits - 1 - i)) & 1 == 1;
            let v = if bit != inverted { 255u8 } else { 0u8 };
            for y in row0..row0 + BAND {
                let o = (y * width + i * CELL) * 4;
                for x in 0..CELL {
                    let p = o + x * 4;
                    buf[p] = v;
                    buf[p + 1] = v;
                    buf[p + 2] = v;
                }
            }
        }
    }

    fn put_cells(
        buf: &mut [u8],
        width: usize,
        row0: usize,
        bits: usize,
        value: u32,
        inverted: bool,
    ) {
        for i in 0..bits {
            let bit = (value >> (bits - 1 - i)) & 1 == 1;
            let v = if bit != inverted { 255u8 } else { 0u8 };
            for y in row0..row0 + BAND {
                let o = (y * width + i * CELL) * 4;
                for x in 0..CELL {
                    let p = o + x * 4;
                    buf[p] = v;
                    buf[p + 1] = v;
                    buf[p + 2] = v;
                }
            }
        }
    }

    fn picture(&mut self, n: u64, marker: u64) -> Vec<u8> {
        let mut buf = self.base.clone();
        let w = self.width;
        // the ABSOLUTE number: `next_slot` ends the run before this would wrap (see NUMBER_LIMIT)
        let word = encode_frame_word(n as u32, self.session);
        Self::put_cells_wide(&mut buf, w, 0, FRAME_BITS, word, false);
        Self::put_cells_wide(&mut buf, w, BAND, FRAME_BITS, word, true);
        Self::put_cells(&mut buf, w, 2 * BAND, MARKER_BITS, marker as u32, false);
        Self::put_cells(&mut buf, w, 3 * BAND, MARKER_BITS, marker as u32, true);
        if marker != 0 {
            // a large, unmistakable square on the right edge
            let side = (self.height / 4).min(w / 4);
            for y in 0..side {
                let o = (y * w + (w - side)) * 4;
                for x in 0..side {
                    let p = o + x * 4;
                    buf[p..p + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
        }
        // a moving block: the encoder has motion to code
        let bx = (n as usize * 7) % (w.saturating_sub(64).max(1));
        let by =
            4 * BAND + 8 + (n as usize * 3) % (self.height.saturating_sub(4 * BAND + 80).max(1));
        for y in by..by + 64 {
            let o = (y * w + bx) * 4;
            for x in 0..64 {
                let p = o + x * 4;
                buf[p..p + 4].copy_from_slice(&[(n & 255) as u8, 200, 60, 255]);
            }
        }
        if self.noise_rows > 0 {
            let start = (self.height - self.noise_rows) * w * 4;
            let mut s = self.rng ^ n;
            for chunk in buf[start..].as_chunks_mut::<8>().0.iter_mut() {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                chunk.copy_from_slice(&s.to_le_bytes());
            }
            self.rng = s;
        }
        buf
    }

    fn audio(&self, track: usize, n: u64) -> Vec<u8> {
        let silenced = self.ctl.silenced.load(Ordering::SeqCst) & (1 << track) != 0;
        audio_slot_bytes(self.fps, track, n, silenced)
    }
}

/// The synthetic audio of one track for slot `n`: stereo `s16le`, the burst of `burst_window(track)` in every 100 ms period (silent when `silenced`). Public so
/// that a non-distributed test target can inject the controlled tracks into another provider (the window adapter) without borrowing a generator's clock.
#[must_use]
pub fn audio_slot_bytes(fps: u32, track: usize, n: u64, silenced: bool) -> Vec<u8> {
    {
        let per = (48_000 / fps) as u64;
        let first = n * per;
        let mut out = Vec::with_capacity(per as usize * 4);
        let (a, b) = burst_window(track);
        for s in first..first + per {
            let period = s / 4800;
            let within = (s % 4800) as f64 / 48_000.0;
            let v = if !silenced && within >= a && within < b {
                let t = s as f64 / 48_000.0;
                (0.6 * (2.0 * std::f64::consts::PI * period_frequency(period) * t).sin() * 32_000.0)
                    as i16
            } else {
                0
            };
            let le = v.to_le_bytes();
            out.extend_from_slice(&[le[0], le[1], le[0], le[1]]);
        }
        out
    }
}

impl MediaProvider for SynthProvider {
    fn origin(&self) -> Instant {
        self.origin
    }

    fn source(&self) -> SourceKey {
        SourceKey {
            kind: SourceKind::Synthetic,
            token: self.token,
        }
    }

    fn next_slot(&mut self) -> SlotResult {
        let n = self.ctl.next_slot.load(Ordering::SeqCst);
        if self.total.is_some_and(|t| n - self.first_slot >= t) || n >= NUMBER_LIMIT {
            return SlotResult::Finished;
        }
        // the slot begins at origin + n/fps: wait for its start, generate it, then wait for its end (the slot is complete only then)
        let k = n - self.first_slot;
        let start = self.origin + Duration::from_secs_f64(k as f64 / f64::from(self.fps));
        let end = self.origin + Duration::from_secs_f64((k + 1) as f64 / f64::from(self.fps));
        if let Some(d) = start.checked_duration_since(Instant::now()) {
            std::thread::sleep(d);
        }
        let lose = self.ctl.lose_at_slot.load(Ordering::SeqCst);
        if lose != 0 && n + 1 >= lose {
            return SlotResult::Lost("synthetic-source-lost");
        }
        let marker = {
            let _gate = self.ctl.gate.lock().unwrap_or_else(|e| e.into_inner());
            self.ctl.next_slot.store(n + 1, Ordering::SeqCst);
            self.ctl.marker.load(Ordering::SeqCst)
        };
        let video = self.picture(n, marker);
        let audio = (0..self.tracks).map(|t| self.audio(t, n)).collect();
        let delay = self.ctl.slot_delay_ms.load(Ordering::SeqCst);
        if delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
        if let Some(d) = end.checked_duration_since(Instant::now()) {
            std::thread::sleep(d);
        }
        SlotResult::Slot(Slot { video, audio })
    }
}
