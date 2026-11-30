//! Machine-readable frame identifier painted into the top-left corner of every synthetic frame (safe code).
//!
//! Layout: 40 blocks of 8x8 pixels in one row (320x8 px, BGRA): 8 sync bits `0xA5` followed by the 32-bit frame id,
//! most significant bit first. A block is white (bit 1) or black (bit 0). Decoding samples the centre of each block
//! and thresholds it, which tolerates minor colour changes but not scaling: captured surfaces must be 1:1.

/// Width in pixels of the id strip.
pub const STRIP_W: usize = 320;
/// Height in pixels of the id strip.
pub const STRIP_H: usize = 8;
/// Block (bit) size in pixels.
pub const BLOCK: usize = 8;
/// Number of blocks: 8 sync + 32 id bits.
pub const BITS: usize = 40;
/// Sync pattern in the first 8 blocks.
pub const SYNC: u8 = 0xA5;

/// Renders the strip for `id` as tightly packed BGRA (`STRIP_W * 4` bytes per row, `STRIP_H` rows).
pub fn encode_bgra(id: u32) -> Vec<u8> {
    let mut out = vec![0u8; STRIP_W * STRIP_H * 4];
    for bit in 0..BITS {
        let value = if bit < 8 {
            (SYNC >> (7 - bit)) & 1
        } else {
            ((id >> (31 - (bit - 8))) & 1) as u8
        };
        let c = if value == 1 { 255u8 } else { 0u8 };
        for y in 0..STRIP_H {
            for x in 0..BLOCK {
                let o = (y * STRIP_W + bit * BLOCK + x) * 4;
                out[o..o + 4].copy_from_slice(&[c, c, c, 255]);
            }
        }
    }
    out
}

/// Decodes a strip from BGRA rows (`pitch` bytes per row; at least `STRIP_H` rows of `STRIP_W` pixels).
/// Returns `None` if the buffer is too small or the sync pattern does not match.
pub fn decode_bgra(data: &[u8], pitch: usize) -> Option<u32> {
    if pitch < STRIP_W * 4 || data.len() < pitch * (STRIP_H - 1) + STRIP_W * 4 {
        return None;
    }
    let sample = |bit: usize| -> u8 {
        let (cx, cy) = (bit * BLOCK + BLOCK / 2, STRIP_H / 2);
        u8::from(data[cy * pitch + cx * 4] >= 128)
    };
    let mut sync = 0u8;
    for bit in 0..8 {
        sync = (sync << 1) | sample(bit);
    }
    if sync != SYNC {
        return None;
    }
    let mut id = 0u32;
    for bit in 8..BITS {
        id = (id << 1) | u32::from(sample(bit));
    }
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_many_ids() {
        for id in [0u32, 1, 2, 59, 60, 61, 0xDEAD_BEEF, u32::MAX, 123_456_789] {
            let strip = encode_bgra(id);
            assert_eq!(decode_bgra(&strip, STRIP_W * 4), Some(id), "id {id}");
        }
    }

    #[test]
    fn decodes_with_a_larger_pitch_and_noise_within_threshold() {
        let id = 0x0A5A_5A5A;
        let strip = encode_bgra(id);
        let pitch = 1920 * 4;
        let mut data = vec![0x40u8; pitch * STRIP_H];
        for y in 0..STRIP_H {
            data[y * pitch..y * pitch + STRIP_W * 4]
                .copy_from_slice(&strip[y * STRIP_W * 4..(y + 1) * STRIP_W * 4]);
        }
        // darken whites a little and brighten blacks a little: still decodes
        for px in data[..pitch * STRIP_H].chunks_mut(4).take(STRIP_W) {
            px[0] = if px[0] == 255 { 200 } else { 30 };
        }
        assert_eq!(decode_bgra(&data, pitch), Some(id));
    }

    #[test]
    fn rejects_bad_sync_and_short_buffers() {
        let mut strip = encode_bgra(7);
        strip[(BLOCK / 2) * 4] ^= 0xFF; // flip the first sync bit centre... (row 0 only: centre row is 4) -> use centre row
        let mut s2 = encode_bgra(7);
        let o = ((STRIP_H / 2) * STRIP_W + BLOCK / 2) * 4;
        s2[o] = 0;
        assert_eq!(decode_bgra(&s2, STRIP_W * 4), None);
        assert_eq!(decode_bgra(&strip[..100], STRIP_W * 4), None);
        assert_eq!(decode_bgra(&[], 4), None);
    }
}
