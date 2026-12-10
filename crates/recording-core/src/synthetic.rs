//! Controlled synthetic sources with measurable properties.
//!
//! Picture: BGRA frames whose top rows carry the 32-bit frame index as flat black/white 16x16 blocks (and the inverted bits in the row below, as a check),
//! under a moving gradient so the encoder has real motion to work on. The index survives lossy H.264 because the blocks are large and flat.
//!
//! Audio: mono 48 kHz s16le tones (a different frequency per track) with a loud 10 ms CLICK at every whole second of the timeline. A click is placed at the
//! exact sample of the timeline second, so the audio/video offset of a finished file is the distance between the click and the picture of frame `k * fps`.

use crate::RecError;

pub const BLOCK: usize = 16;
pub const INDEX_BITS: usize = 32;
/// The smallest picture that can carry the index.
pub const MIN_WIDTH: usize = BLOCK * INDEX_BITS;
pub const MIN_HEIGHT: usize = BLOCK * 4;

pub fn check_size(width: usize, height: usize) -> Result<(), RecError> {
    if width < MIN_WIDTH
        || height < MIN_HEIGHT
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
    {
        return Err(RecError(format!(
            "the synthetic picture must be at least {MIN_WIDTH}x{MIN_HEIGHT} with even sides, got {width}x{height}"
        )));
    }
    Ok(())
}

/// Fills a BGRA buffer (`width * height * 4` bytes) with frame number `index`.
pub fn fill_bgra(buf: &mut [u8], width: usize, height: usize, index: u32) {
    debug_assert_eq!(buf.len(), width * height * 4);
    let shift = (index as usize).wrapping_mul(3);
    for y in 0..height {
        let row = &mut buf[y * width * 4..(y + 1) * width * 4];
        if y < BLOCK * 2 {
            // index rows: bit i (most significant first) in block i; the second block row holds the inverted bits
            let inverted = y >= BLOCK;
            for x in 0..width {
                let bit_idx = x / BLOCK;
                let v = if bit_idx < INDEX_BITS {
                    let bit = (index >> (INDEX_BITS - 1 - bit_idx)) & 1 == 1;
                    if bit != inverted { 255 } else { 0 }
                } else {
                    128
                };
                let p = &mut row[x * 4..x * 4 + 4];
                p[0] = v;
                p[1] = v;
                p[2] = v;
                p[3] = 255;
            }
        } else {
            for x in 0..width {
                let p = &mut row[x * 4..x * 4 + 4];
                p[0] = ((x + shift) & 255) as u8;
                p[1] = ((y * 2 + shift / 3) & 255) as u8;
                p[2] = 96;
                p[3] = 255;
            }
        }
    }
}

/// Width of one bit cell of the LOCAL pattern (see [`fill_local_bgra`]).
pub const LOCAL_CELL_W: usize = 16;
/// The local pattern needs this many rows between two rows sampled by the slot stage's sparse fingerprint (smaller pictures are hashed too densely).
pub const LOCAL_MIN_STEP: usize = 4;

/// The distance between two rows the sparse fingerprint of the slot stage reads (`rows / 64`, at least 1; see `pipeline::fingerprint`).
pub fn sparse_row_step(height: usize) -> usize {
    (height / 64).max(1)
}

/// Whether [`fill_local_bgra`] can place the pattern between sampled rows of a picture this tall and wide.
pub fn local_pattern_supported(width: usize, height: usize) -> bool {
    sparse_row_step(height) >= LOCAL_MIN_STEP && width >= LOCAL_CELL_W * INDEX_BITS
}

/// The two free bands of the local pattern: (rows of the data bits, rows of the inverted bits), each as `first_row..end_row`, lying strictly BETWEEN rows
/// that the sparse fingerprint samples.
fn local_bands(height: usize) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let step = sparse_row_step(height);
    ((3 * step + 1)..(4 * step), (5 * step + 1)..(6 * step))
}

/// Fills a BGRA buffer with a picture whose ONLY content is frame number `index`, drawn in two small bands of bit cells (data bits and inverted bits, cells
/// [`LOCAL_CELL_W`] wide) that lie between rows read by the sparse fingerprint. Every other pixel is the same flat grey. Two such pictures with different
/// indices therefore have the SAME sparse fingerprint: a recorder that treated "same fingerprint" as "same picture" would record only the first one
/// (Task 028 round 3, L-220). The cells are large enough to survive lossy coding. Returns `false` (buffer untouched) when the picture is too small.
pub fn fill_local_bgra(buf: &mut [u8], width: usize, height: usize, index: u32) -> bool {
    if !local_pattern_supported(width, height) || buf.len() != width * height * 4 {
        return false;
    }
    for p in buf.as_chunks_mut::<4>().0 {
        *p = [64, 64, 64, 255];
    }
    let (data_rows, inv_rows) = local_bands(height);
    for (rows, inverted) in [(data_rows, false), (inv_rows, true)] {
        for bit_idx in 0..INDEX_BITS {
            let bit = (index >> (INDEX_BITS - 1 - bit_idx)) & 1 == 1;
            let v = if bit != inverted { 255u8 } else { 0u8 };
            for y in rows.clone() {
                for x in bit_idx * LOCAL_CELL_W..(bit_idx + 1) * LOCAL_CELL_W {
                    let o = (y * width + x) * 4;
                    buf[o] = v;
                    buf[o + 1] = v;
                    buf[o + 2] = v;
                }
            }
        }
    }
    true
}

/// Reads the index of a LOCAL pattern picture back from a luma plane (`None` when the inverted band does not match, which also catches a picture that is
/// not a local pattern picture).
pub fn read_local_index(height: usize, luma: impl Fn(usize, usize) -> u8) -> Option<u32> {
    if sparse_row_step(height) < LOCAL_MIN_STEP {
        return None;
    }
    let (data_rows, inv_rows) = local_bands(height);
    let (y_top, y_bottom) = (
        (data_rows.start + data_rows.end) / 2,
        (inv_rows.start + inv_rows.end) / 2,
    );
    let mut index = 0u32;
    for i in 0..INDEX_BITS {
        let x = i * LOCAL_CELL_W + LOCAL_CELL_W / 2;
        let top = luma(x, y_top) >= 128;
        let bottom = luma(x, y_bottom) >= 128;
        if top == bottom {
            return None;
        }
        index = (index << 1) | u32::from(top);
    }
    Some(index)
}

/// Reads the frame index back from a luma plane. `luma(x, y)` returns the luma at a pixel; `None` when the picture is not an index picture
/// (the inverted row does not match, which also catches a blurred or scaled picture).
pub fn read_index(luma: impl Fn(usize, usize) -> u8) -> Option<u32> {
    let mut index = 0u32;
    for i in 0..INDEX_BITS {
        let x = i * BLOCK + BLOCK / 2;
        let top = luma(x, BLOCK / 2) >= 128;
        let bottom = luma(x, BLOCK + BLOCK / 2) >= 128;
        if top == bottom {
            return None;
        }
        index = (index << 1) | u32::from(top);
    }
    Some(index)
}

// ---------------------------------------------------------------- audio

pub const CLICK_MS: u64 = 10;

#[derive(Debug, Clone, Copy)]
pub struct ToneTrack {
    pub sample_rate: u32,
    pub freq_hz: f32,
}

impl ToneTrack {
    /// Track `n` gets its own frequency (220 Hz steps), so tracks can be told apart after mixing or muxing.
    pub fn for_track(n: u32, sample_rate: u32) -> Self {
        ToneTrack {
            sample_rate,
            freq_hz: 220.0 * (1.0 + (n % 16) as f32),
        }
    }

    /// Sample at position `pos` of the timeline: a quiet tone, and a full-scale click during the first `CLICK_MS` of every whole second.
    pub fn sample(&self, pos: u64) -> i16 {
        let sr = u64::from(self.sample_rate);
        let in_second = pos % sr;
        if in_second < sr * CLICK_MS / 1000 {
            // a 2 kHz square burst at near full scale: unmistakable, sharp, and well inside the passband of a lossy audio codec
            return if (in_second / 12).is_multiple_of(2) {
                29_000
            } else {
                -29_000
            };
        }
        let t = pos as f32 / self.sample_rate as f32;
        ((t * self.freq_hz * std::f32::consts::TAU).sin() * 2_500.0) as i16
    }

    /// Appends the little-endian samples `[from, to)` to `out`.
    pub fn render_into(&self, from: u64, to: u64, out: &mut Vec<u8>) {
        out.reserve(((to.saturating_sub(from)) * 2) as usize);
        for pos in from..to {
            out.extend_from_slice(&self.sample(pos).to_le_bytes());
        }
    }
}

/// Times (seconds) at which a click starts in `samples` (s16le mono): the first sample at or above half scale after at least 200 ms below it.
pub fn click_onsets(samples: &[i16], sample_rate: u32) -> Vec<f64> {
    let quiet_needed = (u64::from(sample_rate) / 5) as usize;
    let mut out = Vec::new();
    let mut quiet = quiet_needed; // the very first click may start at sample 0
    for (i, s) in samples.iter().enumerate() {
        if s.unsigned_abs() >= 16_384 {
            if quiet >= quiet_needed {
                out.push(i as f64 / f64::from(sample_rate));
            }
            quiet = 0;
        } else {
            quiet = quiet.saturating_add(1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_round_trips_for_many_values() {
        let (w, h) = (640usize, 360usize);
        let mut buf = vec![0u8; w * h * 4];
        for index in [
            0u32,
            1,
            2,
            255,
            256,
            65_535,
            1_000_000,
            0x8000_0001,
            u32::MAX,
        ] {
            fill_bgra(&mut buf, w, h, index);
            let got = read_index(|x, y| buf[(y * w + x) * 4]);
            assert_eq!(got, Some(index));
        }
    }

    #[test]
    fn a_picture_without_the_pattern_is_not_an_index_picture() {
        assert_eq!(read_index(|_, _| 128), None);
        assert_eq!(read_index(|x, y| ((x + y) & 255) as u8), None);
    }

    #[test]
    fn a_damaged_check_row_is_detected() {
        let (w, h) = (640usize, 360usize);
        let mut buf = vec![0u8; w * h * 4];
        fill_bgra(&mut buf, w, h, 12_345);
        // flip one bit of the CHECK row only
        let (x, y) = (5 * BLOCK + 3, BLOCK + BLOCK / 2);
        for dx in 0..BLOCK {
            let p = (y * w + (x - 3 + dx)) * 4;
            buf[p] = 255 - buf[p];
        }
        assert_eq!(read_index(|x, y| buf[(y * w + x) * 4]), None);
    }

    #[test]
    fn consecutive_frames_differ_below_the_index_rows() {
        let (w, h) = (640usize, 360usize);
        let mut a = vec![0u8; w * h * 4];
        let mut b = vec![0u8; w * h * 4];
        fill_bgra(&mut a, w, h, 10);
        fill_bgra(&mut b, w, h, 11);
        let skip = w * BLOCK * 2 * 4;
        assert_ne!(a[skip..], b[skip..], "the picture must move");
    }

    #[test]
    fn local_pattern_round_trips_and_is_flat_outside_its_cells() {
        for (w, h) in [(1280usize, 720usize), (1920, 1080), (640, 360)] {
            assert!(local_pattern_supported(w, h), "{w}x{h}");
            let mut buf = vec![0u8; w * h * 4];
            for index in [0u32, 1, 2, 255, 65_535, 0x8000_0001, u32::MAX] {
                assert!(fill_local_bgra(&mut buf, w, h, index));
                assert_eq!(
                    read_local_index(h, |x, y| buf[(y * w + x) * 4]),
                    Some(index),
                    "{w}x{h} {index}"
                );
            }
            // every row the sparse fingerprint reads is flat grey: the pattern is invisible to it
            let step = sparse_row_step(h);
            for r in (0..h).step_by(step) {
                assert!(
                    buf[r * w * 4..(r + 1) * w * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| *p == [64, 64, 64, 255]),
                    "row {r} of {w}x{h} must be flat"
                );
            }
        }
    }

    #[test]
    fn local_pattern_refuses_pictures_that_are_too_small() {
        let (w, h) = (640usize, 128usize);
        let mut buf = vec![7u8; w * h * 4];
        assert!(!local_pattern_supported(w, h));
        assert!(!fill_local_bgra(&mut buf, w, h, 1));
        assert!(
            buf.iter().all(|&b| b == 7),
            "an unsupported size leaves the buffer untouched"
        );
        assert_eq!(read_local_index(h, |_, _| 0), None);
    }

    #[test]
    fn size_checks() {
        assert!(check_size(640, 360).is_ok());
        assert!(check_size(1920, 1080).is_ok());
        assert!(check_size(320, 240).is_err());
        assert!(check_size(641, 360).is_err());
        assert!(check_size(640, 63).is_err());
    }

    #[test]
    fn clicks_sit_on_exact_timeline_seconds_and_are_found() {
        let t = ToneTrack::for_track(0, 48_000);
        let mut bytes = Vec::new();
        t.render_into(0, 48_000 * 3 + 1000, &mut bytes);
        let samples: Vec<i16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c))
            .collect();
        let onsets = click_onsets(&samples, 48_000);
        assert_eq!(onsets, vec![0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn rendering_in_pieces_equals_rendering_at_once() {
        let t = ToneTrack::for_track(3, 48_000);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        t.render_into(0, 10_000, &mut a);
        for (f, to) in [(0u64, 1234u64), (1234, 5000), (5000, 10_000)] {
            t.render_into(f, to, &mut b);
        }
        assert_eq!(a, b);
    }

    #[test]
    fn tracks_have_distinct_frequencies() {
        let f: Vec<f32> = (0..8)
            .map(|n| ToneTrack::for_track(n, 48_000).freq_hz)
            .collect();
        let mut s = f.clone();
        s.sort_by(f32::total_cmp);
        s.dedup();
        assert_eq!(s.len(), 8);
    }

    #[test]
    fn a_silent_or_quiet_stream_has_no_clicks() {
        assert!(click_onsets(&vec![0i16; 48_000], 48_000).is_empty());
        assert!(click_onsets(&vec![2_000i16; 48_000], 48_000).is_empty());
    }
}
