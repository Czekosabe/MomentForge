//! Multitrack audio mixer (safe). Format: interleaved `f32`, 2 channels, 48 000 Hz.
//!
//! POLICY (explicit, Task 007): linear sum of `gain_i * sample_i`; **no automatic normalisation**; the master gain is 1.0; the result is
//! **hard-clipped to [-1, 1]** and every clipped sample is COUNTED (`clipped`), never hidden. Headroom is therefore the caller's job: eight tracks
//! of the 1/8-amplitude test tone sum to exactly 1.0 (full scale, no clipping). Under-run of a track (no data when a block is due) contributes
//! silence and is counted (`underruns`). Queues are bounded (`Ring`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// Sample rate of the mixer.
pub const RATE: u32 = 48_000;
/// Channels (interleaved).
pub const CH: usize = 2;
/// Frames per mixer block (10 ms).
pub const BLOCK_FRAMES: usize = 480;

/// Independent, lock-free controls of one track.
#[derive(Debug)]
pub struct TrackCtl {
    gain_bits: AtomicU32,
    muted: AtomicBool,
}

impl Default for TrackCtl {
    fn default() -> Self {
        Self {
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(false),
        }
    }
}

impl TrackCtl {
    /// Sets the linear gain (0.0 = silence).
    pub fn set_gain(&self, g: f32) {
        self.gain_bits
            .store(g.max(0.0).to_bits(), Ordering::Relaxed);
    }
    /// Mutes or unmutes without losing the gain.
    pub fn set_muted(&self, m: bool) {
        self.muted.store(m, Ordering::Relaxed);
    }
    /// Effective gain (0 when muted).
    #[must_use]
    pub fn effective_gain(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
        }
    }
}

/// Bounded sample queue (producer blocks when full, with a timeout so that it can observe cancellation).
#[derive(Debug)]
pub struct Ring {
    q: Mutex<VecDeque<f32>>,
    space: Condvar,
    cap: usize,
}

impl Ring {
    /// Ring of `cap_samples` interleaved samples.
    #[must_use]
    pub fn new(cap_samples: usize) -> Self {
        Self {
            q: Mutex::new(VecDeque::with_capacity(cap_samples)),
            space: Condvar::new(),
            cap: cap_samples,
        }
    }

    /// Pushes as many samples as fit; returns how many were taken (0 = full).
    pub fn push(&self, data: &[f32]) -> usize {
        let Ok(mut q) = self.q.lock() else { return 0 };
        let n = (self.cap - q.len()).min(data.len());
        q.extend(data[..n].iter().copied());
        n
    }

    /// Waits up to `d` for free space.
    pub fn wait_space(&self, d: Duration) {
        if let Ok(q) = self.q.lock()
            && q.len() >= self.cap
        {
            let _ = self.space.wait_timeout(q, d);
        }
    }

    /// Pops up to `out.len()` samples into `out`; returns the count.
    pub fn pop(&self, out: &mut [f32]) -> usize {
        let Ok(mut q) = self.q.lock() else { return 0 };
        let n = out.len().min(q.len());
        for o in out.iter_mut().take(n) {
            *o = q.pop_front().unwrap_or(0.0);
        }
        drop(q);
        self.space.notify_all();
        n
    }

    /// Drops everything (seek / stop).
    pub fn clear(&self) {
        if let Ok(mut q) = self.q.lock() {
            q.clear();
        }
        self.space.notify_all();
    }

    /// Queued samples.
    #[must_use]
    pub fn len(&self) -> usize {
        self.q.lock().map_or(0, |q| q.len())
    }

    /// No samples queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Mixes one block: `out[i] = clamp(sum_j gains[j] * inputs[j][i])`. Missing input samples (shorter slices) count as silence. Returns the number of
/// output samples that had to be clipped.
pub fn mix_block(inputs: &[&[f32]], gains: &[f32], out: &mut [f32]) -> u64 {
    let mut clipped = 0u64;
    for (i, o) in out.iter_mut().enumerate() {
        let mut s = 0.0f32;
        for (inp, g) in inputs.iter().zip(gains) {
            if let Some(v) = inp.get(i) {
                s += v * g;
            }
        }
        if s > 1.0 {
            clipped += 1;
            s = 1.0;
        } else if s < -1.0 {
            clipped += 1;
            s = -1.0;
        }
        *o = s;
    }
    clipped
}

/// Amplitude of the sinusoid of `freq` Hz in the interleaved stereo block (left channel), Goertzel algorithm. A pure tone of amplitude `a`
/// yields about `a` for a window of whole periods.
#[must_use]
pub fn goertzel_amplitude(interleaved: &[f32], freq: f32, rate: f32) -> f32 {
    let n = interleaved.len() / CH;
    if n == 0 {
        return 0.0;
    }
    let w = 2.0 * std::f32::consts::PI * freq / rate;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for i in 0..n {
        let x = interleaved[i * CH];
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    2.0 * power.max(0.0).sqrt() / n as f32
}

/// Like `goertzel_amplitude`, but with a Hann window (coherent gain 0.5 compensated): the side lobes of the rectangular window leak about 13% of a
/// tone 25 Hz away into a 100 ms analysis, which made neighbouring position-coded candidates look like stale data (found in the G09R shakedown).
#[must_use]
pub fn goertzel_amplitude_hann(interleaved: &[f32], freq: f32, rate: f32) -> f32 {
    let n = interleaved.len() / CH;
    if n < 2 {
        return 0.0;
    }
    let w = 2.0 * std::f32::consts::PI * freq / rate;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    let denom = (n - 1) as f32;
    for i in 0..n {
        let hann = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / denom).cos();
        let x = interleaved[i * CH] * hann;
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    4.0 * power.max(0.0).sqrt() / n as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f32, amp: f32, frames: usize) -> Vec<f32> {
        let mut v = Vec::with_capacity(frames * CH);
        for n in 0..frames {
            let s = amp * (2.0 * std::f32::consts::PI * freq * n as f32 / RATE as f32).sin();
            v.push(s);
            v.push(s);
        }
        v
    }

    #[test]
    fn hann_goertzel_reads_amplitude_and_rejects_the_neighbour_candidate() {
        let v = tone(700.0, 0.125, 4800);
        let own = goertzel_amplitude_hann(&v, 700.0, RATE as f32);
        let neighbour = goertzel_amplitude_hann(&v, 675.0, RATE as f32);
        let rect_neighbour = goertzel_amplitude(&v, 675.0, RATE as f32);
        assert!((own - 0.125).abs() < 0.003, "own {own}");
        assert!(neighbour < 0.006, "hann neighbour {neighbour}");
        assert!(
            rect_neighbour > 0.012,
            "the rectangular window leaks {rect_neighbour}"
        );
    }

    #[test]
    fn goertzel_finds_the_right_tone_and_ignores_others() {
        let t = tone(700.0, 0.125, 4800);
        assert!((goertzel_amplitude(&t, 700.0, 48_000.0) - 0.125).abs() < 0.005);
        assert!(goertzel_amplitude(&t, 1300.0, 48_000.0) < 0.005);
    }

    #[test]
    fn mix_sums_applies_gain_and_mute_independently() {
        let a = tone(300.0, 0.125, 4800);
        let b = tone(500.0, 0.125, 4800);
        let mut out = vec![0.0; a.len()];
        assert_eq!(mix_block(&[&a, &b], &[1.0, 1.0], &mut out), 0);
        assert!((goertzel_amplitude(&out, 300.0, 48_000.0) - 0.125).abs() < 0.005);
        assert!((goertzel_amplitude(&out, 500.0, 48_000.0) - 0.125).abs() < 0.005);
        mix_block(&[&a, &b], &[0.5, 0.0], &mut out);
        assert!((goertzel_amplitude(&out, 300.0, 48_000.0) - 0.0625).abs() < 0.005);
        assert!(goertzel_amplitude(&out, 500.0, 48_000.0) < 0.005);
    }

    #[test]
    fn eight_test_tones_sum_to_full_scale_without_clipping_and_overgain_is_counted() {
        let tracks: Vec<Vec<f32>> = (0..8)
            .map(|i| tone(300.0 + 200.0 * i as f32, 0.125, 4800))
            .collect();
        let refs: Vec<&[f32]> = tracks.iter().map(Vec::as_slice).collect();
        let mut out = vec![0.0; 4800 * CH];
        // eight in-phase-at-peak sines of 1/8 amplitude never exceed 1.0 (the sum of amplitudes)
        assert_eq!(mix_block(&refs, &[1.0; 8], &mut out), 0);
        assert!(out.iter().all(|v| v.abs() <= 1.0));
        let clipped = mix_block(&refs, &[4.0; 8], &mut out);
        assert!(clipped > 0, "over-gain must be counted, not hidden");
        assert!(
            out.iter().all(|v| v.abs() <= 1.0),
            "hard clip keeps the output in range"
        );
    }

    #[test]
    fn short_input_counts_as_silence_and_ring_is_bounded() {
        let a = [0.5f32; 4];
        let mut out = [0.0f32; 8];
        mix_block(&[&a], &[1.0], &mut out);
        assert_eq!(&out[..4], &[0.5; 4]);
        assert_eq!(&out[4..], &[0.0; 4]);
        let r = Ring::new(10);
        assert_eq!(r.push(&[1.0; 25]), 10, "producer cannot exceed the bound");
        assert_eq!(r.push(&[1.0]), 0);
        let mut o = [0.0; 4];
        assert_eq!(r.pop(&mut o), 4);
        assert_eq!(r.len(), 6);
        r.clear();
        assert!(r.is_empty());
    }

    #[test]
    fn track_controls_are_independent() {
        let c = TrackCtl::default();
        assert!((c.effective_gain() - 1.0).abs() < 1e-6);
        c.set_gain(0.5);
        c.set_muted(true);
        assert_eq!(c.effective_gain(), 0.0);
        c.set_muted(false);
        assert!(
            (c.effective_gain() - 0.5).abs() < 1e-6,
            "unmute restores the previous gain"
        );
    }
}
