//! Multitrack mixer primitives (safe). Interleaved `f32`, `CH` channels, `RATE` Hz.
//!
//! POLICY (explicit): output = clamp(master * sum_j gain_j * sample_j). No automatic normalisation. Samples outside [-1, 1] are hard-clipped and
//! COUNTED (`clipped`), never hidden. Headroom is the caller's job. A gain change inside a block is applied as a linear ramp over that block (no
//! zipper noise, no click on mute); the ramp is part of the measured behaviour. Queues are bounded (`Ring`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use crate::model::{CH, RATE};

/// Largest accepted gain (linear). A larger value is clamped; the clipping counter still reports what the mix does.
pub const MAX_GAIN: f32 = 4.0;

/// Independent, lock-free controls of one track (or of the master).
#[derive(Debug)]
pub struct Ctl {
    gain_bits: AtomicU32,
    muted: AtomicBool,
}

impl Default for Ctl {
    fn default() -> Self {
        Self {
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(false),
        }
    }
}

impl Ctl {
    /// Sets the linear gain (0.0 = silence); NaN becomes 0, values above `MAX_GAIN` are clamped.
    pub fn set_gain(&self, g: f32) {
        let g = if g.is_nan() {
            0.0
        } else {
            g.clamp(0.0, MAX_GAIN)
        };
        self.gain_bits.store(g.to_bits(), Ordering::Relaxed);
    }
    /// The stored gain (also while muted).
    #[must_use]
    pub fn gain(&self) -> f32 {
        f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
    }
    /// Mutes or unmutes without losing the gain.
    pub fn set_muted(&self, m: bool) {
        self.muted.store(m, Ordering::Relaxed);
    }
    /// Whether the control is muted.
    #[must_use]
    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }
    /// Effective gain (0 when muted).
    #[must_use]
    pub fn effective_gain(&self) -> f32 {
        if self.muted() { 0.0 } else { self.gain() }
    }
}

/// Bounded sample queue; the producer waits for space with a timeout so that it can observe cancellation.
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

    /// Capacity in samples.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.cap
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

    /// Pops up to `out.len()` samples; returns the count.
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

    /// Drops up to `n` samples from the front; returns the count dropped.
    pub fn discard(&self, n: usize) -> usize {
        let Ok(mut q) = self.q.lock() else { return 0 };
        let n = n.min(q.len());
        q.drain(..n);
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

/// Mixes one block with per-track gains and a master gain that ramp linearly from `prev` to `next` across the block.
/// `inputs[j]` shorter than `out` counts as silence for the missing part. Returns the number of output samples that had to be clipped.
pub fn mix_ramped(
    inputs: &[&[f32]],
    prev: &[f32],
    next: &[f32],
    master: (f32, f32),
    out: &mut [f32],
) -> u64 {
    let frames = out.len() / CH;
    let mut clipped = 0u64;
    for f in 0..frames {
        let t = (f + 1) as f32 / frames as f32;
        let m = master.0 + (master.1 - master.0) * t;
        for c in 0..CH {
            let i = f * CH + c;
            let mut s = 0.0f32;
            for (j, inp) in inputs.iter().enumerate() {
                if let Some(v) = inp.get(i) {
                    let g0 = prev.get(j).copied().unwrap_or(0.0);
                    let g1 = next.get(j).copied().unwrap_or(0.0);
                    s += v * (g0 + (g1 - g0) * t);
                }
            }
            s *= m;
            if s > 1.0 {
                clipped += 1;
                s = 1.0;
            } else if s < -1.0 {
                clipped += 1;
                s = -1.0;
            }
            out[i] = s;
        }
    }
    clipped
}

/// Amplitude of the sinusoid of `freq` Hz in the interleaved block (left channel), Goertzel algorithm with a Hann window (coherent gain 0.5
/// compensated). A pure tone of amplitude `a` yields about `a`.
#[must_use]
pub fn goertzel_hann(interleaved: &[f32], freq: f32) -> f32 {
    let n = interleaved.len() / CH;
    if n < 2 {
        return 0.0;
    }
    let w = 2.0 * std::f32::consts::PI * freq / RATE as f32;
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
    fn independent_gain_and_mute_per_track_and_master() {
        let a = tone(300.0, 0.125, 4800);
        let b = tone(500.0, 0.125, 4800);
        let mut out = vec![0.0; a.len()];
        assert_eq!(
            mix_ramped(&[&a, &b], &[1.0, 1.0], &[1.0, 1.0], (1.0, 1.0), &mut out),
            0
        );
        assert!((goertzel_hann(&out, 300.0) - 0.125).abs() < 0.004);
        assert!((goertzel_hann(&out, 500.0) - 0.125).abs() < 0.004);
        mix_ramped(&[&a, &b], &[0.5, 0.0], &[0.5, 0.0], (1.0, 1.0), &mut out);
        assert!((goertzel_hann(&out, 300.0) - 0.0625).abs() < 0.004);
        assert!(goertzel_hann(&out, 500.0) < 0.004);
        mix_ramped(&[&a, &b], &[1.0, 1.0], &[1.0, 1.0], (0.5, 0.5), &mut out);
        assert!((goertzel_hann(&out, 300.0) - 0.0625).abs() < 0.004);
    }

    #[test]
    fn gain_ramp_is_linear_over_the_block_and_has_no_step() {
        let ones = vec![0.5f32; 480 * CH];
        let mut out = vec![0.0; 480 * CH];
        mix_ramped(&[&ones], &[1.0], &[0.0], (1.0, 1.0), &mut out);
        assert!(out[0] > 0.49, "starts at the previous gain");
        assert!(out[out.len() - 1].abs() < 1e-6, "ends at the new gain");
        let max_step = out
            .chunks(CH)
            .map(|c| c[0])
            .collect::<Vec<_>>()
            .windows(2)
            .map(|w| (w[0] - w[1]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_step < 0.01,
            "ramp step {max_step} would be audible as a click"
        );
    }

    #[test]
    fn eight_tracks_of_one_eighth_sum_to_full_scale_and_overgain_is_counted() {
        let tracks: Vec<Vec<f32>> = (0..8)
            .map(|i| tone(300.0 + 200.0 * i as f32, 0.125, 4800))
            .collect();
        let refs: Vec<&[f32]> = tracks.iter().map(Vec::as_slice).collect();
        let mut out = vec![0.0; 4800 * CH];
        assert_eq!(
            mix_ramped(&refs, &[1.0; 8], &[1.0; 8], (1.0, 1.0), &mut out),
            0
        );
        let clipped = mix_ramped(&refs, &[4.0; 8], &[4.0; 8], (1.0, 1.0), &mut out);
        assert!(clipped > 0, "over-gain must be counted, not hidden");
        assert!(out.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn controls_clamp_and_keep_the_gain_while_muted() {
        let c = Ctl::default();
        c.set_gain(f32::NAN);
        assert_eq!(c.gain(), 0.0);
        c.set_gain(100.0);
        assert_eq!(c.gain(), MAX_GAIN);
        c.set_gain(0.5);
        c.set_muted(true);
        assert_eq!(c.effective_gain(), 0.0);
        c.set_muted(false);
        assert!((c.effective_gain() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn ring_is_bounded_and_discard_drops_from_the_front() {
        let r = Ring::new(10);
        assert_eq!(r.push(&[1.0; 25]), 10);
        assert_eq!(r.push(&[1.0]), 0);
        assert_eq!(r.discard(4), 4);
        let mut o = [0.0; 3];
        assert_eq!(r.pop(&mut o), 3);
        assert_eq!(r.len(), 3);
        r.clear();
        assert!(r.is_empty());
    }
}
