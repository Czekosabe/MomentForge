//! Deterministic test doubles: a silent real-time output (also the fallback when a device fails), a simulated device that records exactly what it
//! played and can be made to fail, and a position-coded tone source. The tone of track `k` in the 100 ms segment `s` (media time) has the frequency
//! `300 + 200 k + 25 (s mod 8)` Hz and amplitude 0.125, so a captured window tells BOTH the track and the media position it came from: stale audio
//! after a seek, shifted tracks and wrong offsets are visible without any knowledge of the decoder.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::engine::{AudioBlock, AudioOutput, TrackSource};
use crate::mixer::goertzel_hann;
use crate::model::{CH, RATE, frame_of, hns_of};

/// Frames per tone segment (100 ms).
pub const SEGMENT_FRAMES: u64 = 4800;
/// Amplitude of the test tones.
pub const TONE_AMPLITUDE: f32 = 0.125;

/// Frequency of track `k` in the segment containing media frame `f`.
#[must_use]
pub fn tone_hz(k: usize, f: u64) -> f32 {
    300.0 + 200.0 * k as f32 + 25.0 * ((f / SEGMENT_FRAMES) % 8) as f32
}

/// Which of the 8 candidate segments `(s mod 8)` a captured window of track `k` carries, or `None` when the window is (nearly) silent or
/// ambiguous. The window should cover one whole segment (4800 frames) for the neighbouring candidates (25 Hz apart) to be rejected.
#[must_use]
pub fn detect_segment(window: &[f32], k: usize) -> Option<usize> {
    let amps: Vec<f32> = (0..8)
        .map(|s| goertzel_hann(window, 300.0 + 200.0 * k as f32 + 25.0 * s as f32))
        .collect();
    let (best, a) = amps
        .iter()
        .copied()
        .enumerate()
        .max_by(|x, y| x.1.total_cmp(&y.1))?;
    if a < TONE_AMPLITUDE * 0.5 {
        return None;
    }
    let second = amps
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, _)| *i != best)
        .map(|(_, v)| v)
        .fold(0.0f32, f32::max);
    (second < a * 0.5).then_some(best)
}

/// A real-time output that plays nothing: it consumes written frames at the device rate and reports them as played. Used for tests, for
/// "no sound" playback and as the fallback when a device fails.
#[derive(Debug)]
pub struct SilentOutput {
    queued: f64,
    started: bool,
    last: Instant,
}

impl Default for SilentOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl SilentOutput {
    /// A stopped silent output with an empty buffer.
    #[must_use]
    pub fn new() -> Self {
        Self {
            queued: 0.0,
            started: false,
            last: Instant::now(),
        }
    }

    fn consume(&mut self) {
        let now = Instant::now();
        if self.started {
            let el = now.saturating_duration_since(self.last).as_secs_f64();
            self.queued = (self.queued - el * f64::from(RATE)).max(0.0);
        }
        self.last = now;
    }
}

impl AudioOutput for SilentOutput {
    fn name(&self) -> String {
        "cisza".into()
    }
    fn buffer_frames(&self) -> usize {
        RATE as usize / 5
    }
    fn buffered_frames(&mut self) -> Result<usize, String> {
        self.consume();
        Ok(self.queued as usize)
    }
    fn write(&mut self, interleaved: &[f32]) -> Result<(), String> {
        self.consume();
        self.queued += (interleaved.len() / CH) as f64;
        Ok(())
    }
    fn start(&mut self) -> Result<(), String> {
        self.consume();
        self.started = true;
        Ok(())
    }
    fn stop(&mut self) -> Result<(), String> {
        self.consume();
        self.started = false;
        Ok(())
    }
    fn reset(&mut self) -> Result<(), String> {
        self.consume();
        self.queued = 0.0;
        self.started = false;
        Ok(())
    }
}

/// Shared state of a `SimOutput`; tests keep a clone of the handle.
#[derive(Debug, Default)]
pub struct SimState {
    /// Everything the device PLAYED (consumed), interleaved, bounded by `capture_cap` samples.
    pub played: Vec<f32>,
    /// Samples written (including those never played).
    pub written_samples: u64,
    /// Number of `reset` calls.
    pub resets: u64,
    /// Number of `write` calls.
    pub writes: u64,
    /// `write` fails from this call number on (1-based).
    pub fail_write_from: Option<u64>,
    /// `start` fails.
    pub fail_start: bool,
    /// Device speed relative to its nominal rate (1.0 = exact; 1.0005 = 0.05 % fast).
    pub rate_scale: f64,
    /// Marks: index into `played` at the time of each `reset`.
    pub reset_marks: Vec<usize>,
    /// Upper bound of `played` (samples).
    pub capture_cap: usize,
}

/// Cloneable handle to the state of a `SimOutput`.
#[derive(Debug, Clone)]
pub struct SimHandle(pub Arc<Mutex<SimState>>);

impl SimHandle {
    /// Runs `f` with the state locked.
    pub fn with<R>(&self, f: impl FnOnce(&mut SimState) -> R) -> Option<R> {
        self.0.lock().ok().map(|mut g| f(&mut g))
    }
}

/// A simulated device with a real-time consumer that records what it played.
#[derive(Debug)]
pub struct SimOutput {
    st: Arc<Mutex<SimState>>,
    pending: VecDeque<f32>,
    started: bool,
    last: Instant,
    frac: f64,
}

impl SimOutput {
    /// Creates the device and its handle (capture bounded to `capture_secs` seconds).
    #[must_use]
    pub fn new(capture_secs: u32) -> (Self, SimHandle) {
        let st = Arc::new(Mutex::new(SimState {
            rate_scale: 1.0,
            capture_cap: capture_secs as usize * RATE as usize * CH,
            ..SimState::default()
        }));
        (
            Self {
                st: Arc::clone(&st),
                pending: VecDeque::new(),
                started: false,
                last: Instant::now(),
                frac: 0.0,
            },
            SimHandle(st),
        )
    }

    fn consume(&mut self) {
        let now = Instant::now();
        if self.started {
            let scale = self.st.lock().map_or(1.0, |s| s.rate_scale);
            let el = now.saturating_duration_since(self.last).as_secs_f64();
            self.frac += el * f64::from(RATE) * scale;
            let n = (self.frac as usize).min(self.pending.len() / CH);
            self.frac -= n as f64;
            if n > 0
                && let Ok(mut s) = self.st.lock()
            {
                for _ in 0..n * CH {
                    let v = self.pending.pop_front().unwrap_or(0.0);
                    if s.played.len() < s.capture_cap {
                        s.played.push(v);
                    }
                }
            }
            if self.pending.is_empty() {
                self.frac = 0.0;
            }
        }
        self.last = now;
    }
}

impl AudioOutput for SimOutput {
    fn name(&self) -> String {
        "symulowane urządzenie".into()
    }
    fn buffer_frames(&self) -> usize {
        RATE as usize / 5
    }
    fn buffered_frames(&mut self) -> Result<usize, String> {
        self.consume();
        Ok(self.pending.len() / CH)
    }
    fn write(&mut self, interleaved: &[f32]) -> Result<(), String> {
        self.consume();
        if let Ok(mut s) = self.st.lock() {
            s.writes += 1;
            if s.fail_write_from.is_some_and(|n| s.writes >= n) {
                return Err("simulated write failure".into());
            }
            s.written_samples += interleaved.len() as u64;
        }
        self.pending.extend(interleaved.iter().copied());
        Ok(())
    }
    fn start(&mut self) -> Result<(), String> {
        self.consume();
        if self.st.lock().is_ok_and(|s| s.fail_start) {
            return Err("simulated start failure".into());
        }
        self.started = true;
        Ok(())
    }
    fn stop(&mut self) -> Result<(), String> {
        self.consume();
        self.started = false;
        Ok(())
    }
    fn reset(&mut self) -> Result<(), String> {
        self.consume();
        self.pending.clear();
        self.started = false;
        self.frac = 0.0;
        if let Ok(mut s) = self.st.lock() {
            s.resets += 1;
            let at = s.played.len();
            s.reset_marks.push(at);
        }
        Ok(())
    }
}

/// Behaviour switches of a `ToneSource` (all off by default).
#[derive(Debug, Clone, Default)]
pub struct ToneFaults {
    /// Every `read` takes this long.
    pub read_delay: Option<Duration>,
    /// From the n-th read on, `read` fails.
    pub fail_from_read: Option<u64>,
    /// From the n-th read on, `read` blocks until the flag is cleared (or 60 s pass): a hung native call.
    pub hang_from_read: Option<u64>,
    /// Releases a hung read when set to `false`.
    pub hang_flag: Option<Arc<AtomicBool>>,
    /// `seek` fails.
    pub fail_seek: bool,
}

/// Position-coded tone track with a known start offset and AAC-like block grid.
#[derive(Debug)]
pub struct ToneSource {
    k: usize,
    total: u64,
    offset: u64,
    block: u64,
    next: u64,
    reads: u64,
    faults: ToneFaults,
}

impl ToneSource {
    /// Track `k` of `total_frames` frames whose audio starts at `offset_frames`; blocks of `block_frames` frames (1024 like AAC).
    #[must_use]
    pub fn new(k: usize, total_frames: u64, offset_frames: u64, block_frames: u64) -> Self {
        Self {
            k,
            total: total_frames,
            offset: offset_frames,
            block: block_frames.max(1),
            next: offset_frames,
            reads: 0,
            faults: ToneFaults::default(),
        }
    }

    /// Adds fault injection.
    #[must_use]
    pub fn with_faults(mut self, f: ToneFaults) -> Self {
        self.faults = f;
        self
    }
}

impl TrackSource for ToneSource {
    fn seek(&mut self, t: i64) -> Result<(), String> {
        if self.faults.fail_seek {
            return Err("simulated seek failure".into());
        }
        let f = frame_of(t);
        self.next = if f <= self.offset {
            self.offset
        } else {
            self.offset + (f - self.offset) / self.block * self.block
        };
        Ok(())
    }

    fn read(&mut self) -> Result<Option<AudioBlock>, String> {
        self.reads += 1;
        if let Some(d) = self.faults.read_delay {
            std::thread::sleep(d);
        }
        if self.faults.fail_from_read.is_some_and(|n| self.reads >= n) {
            return Err("simulated decode failure".into());
        }
        if self.faults.hang_from_read.is_some_and(|n| self.reads >= n)
            && let Some(flag) = &self.faults.hang_flag
        {
            let t0 = Instant::now();
            while flag.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if self.next >= self.total {
            return Ok(None);
        }
        let n = self.block.min(self.total - self.next);
        let mut data = Vec::with_capacity(n as usize * CH);
        for f in self.next..self.next + n {
            let s = TONE_AMPLITUDE
                * (2.0 * std::f32::consts::PI * tone_hz(self.k, f) * (f % 1_000_000) as f32
                    / RATE as f32)
                    .sin();
            data.push(s);
            data.push(s);
        }
        let b = AudioBlock {
            ts: hns_of(self.next),
            data,
        };
        self.next += n;
        Ok(Some(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_source_is_position_coded_and_seek_snaps_to_the_block_grid() {
        let mut s = ToneSource::new(1, 48_000, 0, 1024);
        s.seek(hns_of(10_000)).unwrap();
        let b = s.read().unwrap().unwrap();
        assert_eq!(frame_of(b.ts), 9216, "floor to the 1024 grid");
        let mut late = ToneSource::new(0, 48_000, 2400, 1024);
        let b = late.read().unwrap().unwrap();
        assert_eq!(
            frame_of(b.ts),
            2400,
            "a late track starts at its own offset"
        );
    }

    #[test]
    fn detect_segment_reads_the_segment_of_the_right_track_only() {
        let mut v = Vec::new();
        for f in 4800u64..9600 {
            let s = TONE_AMPLITUDE
                * (2.0 * std::f32::consts::PI * tone_hz(2, f) * f as f32 / RATE as f32).sin();
            v.push(s);
            v.push(s);
        }
        assert_eq!(detect_segment(&v, 2), Some(1));
        assert_eq!(
            detect_segment(&v, 3),
            None,
            "another track's tone is not this track"
        );
        assert_eq!(detect_segment(&vec![0.0; 9600], 2), None);
    }

    #[test]
    fn sim_output_records_only_what_was_consumed_and_reset_discards_the_rest() {
        let (mut o, h) = SimOutput::new(10);
        o.reset().unwrap();
        o.write(&vec![0.5; 4800 * CH]).unwrap();
        o.start().unwrap();
        std::thread::sleep(Duration::from_millis(60));
        assert!(o.buffered_frames().unwrap() < 4800, "consumes in real time");
        o.reset().unwrap();
        assert_eq!(o.buffered_frames().unwrap(), 0);
        let played = h.with(|s| s.played.len()).unwrap();
        assert!(played > 0 && played < 4800 * CH, "played {played}");
    }

    #[test]
    fn silent_output_consumes_in_real_time() {
        let mut o = SilentOutput::new();
        o.write(&vec![0.0; 9600 * CH]).unwrap();
        assert_eq!(
            o.buffered_frames().unwrap(),
            9600,
            "not started: nothing is consumed"
        );
        o.start().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let b = o.buffered_frames().unwrap();
        assert!(b < 9600 && b > 4000, "buffered {b}");
    }
}
