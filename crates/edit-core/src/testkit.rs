//! Deterministic synthetic packet lists for tests (and for dependent crates' tests): the shapes of real recordings — CFR, B-frame reordering,
//! closed and open GOP, non-zero and negative start — without any media file. Not used in production code paths.

use crate::index::{AudioPacket, PacketEntry};

/// Shape of a synthetic video stream (time base is the caller's; `dur` is the frame period in its ticks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamShape {
    /// Number of frames.
    pub frames: usize,
    /// PTS of the first presented frame (ticks).
    pub start_pts: i64,
    /// Frame period (ticks). 512 ticks of 1/15360 = 30 fps.
    pub dur: i64,
    /// B-frames between anchors (0 = IPPP, decode order = presentation order).
    pub b_frames: usize,
    /// Distance between key frames in frames (a multiple of `b_frames + 1` for the open layout).
    pub gop: usize,
    /// `true`: closed GOPs (IDR; no leading pictures). `false`: open GOP (the B-frames before a key frame are decoded after it).
    pub closed: bool,
}

impl StreamShape {
    /// 30 fps (512 ticks of 1/15360), GOP 30, closed, no B-frames, starting at 0.
    #[must_use]
    pub fn cfr(frames: usize) -> Self {
        StreamShape {
            frames,
            start_pts: 0,
            dur: 512,
            b_frames: 0,
            gop: 30,
            closed: true,
        }
    }
}

/// Decode order of display positions `0..frames` for a shape.
fn decode_order(s: &StreamShape) -> Vec<usize> {
    let b = s.b_frames;
    let mut out = Vec::with_capacity(s.frames);
    // pushes the frames `lo..hi` (display positions) in decode order: groups of `b + 1` (anchor first, then its B-frames), a short tail in order
    let group_run = |out: &mut Vec<usize>, lo: usize, hi: usize| {
        let mut p = lo;
        while p < hi {
            if p + b < hi {
                out.push(p + b);
                out.extend(p..p + b);
                p += b + 1;
            } else {
                out.extend(p..hi);
                break;
            }
        }
    };
    if s.closed {
        let mut g = 0;
        while g < s.frames {
            let end = (g + s.gop.max(1)).min(s.frames);
            out.push(g); // the IDR
            group_run(&mut out, g + 1, end);
            g = end;
        }
    } else {
        out.push(0);
        group_run(&mut out, 1, s.frames);
    }
    out
}

/// Video packets in decode order, with PTS/DTS (DTS = decode position − `b_frames` frame periods, so the first DTS is negative like in an MP4).
#[must_use]
pub fn video_packets(s: &StreamShape) -> Vec<PacketEntry> {
    let order = decode_order(s);
    let delay = s.b_frames as i64;
    order
        .iter()
        .enumerate()
        .map(|(i, &q)| PacketEntry {
            pts: Some(s.start_pts + q as i64 * s.dur),
            dts: Some(s.start_pts + (i as i64 - delay) * s.dur),
            duration: s.dur,
            key: q % s.gop.max(1) == 0,
        })
        .collect()
}

/// AAC-like audio packets: `count` packets of `frame` samples starting at `start` (ticks of 1/rate).
#[must_use]
pub fn audio_packets(start: i64, frame: i64, count: usize) -> Vec<AudioPacket> {
    (0..count as i64)
        .map(|i| AudioPacket {
            pts: start + i * frame,
            duration: frame,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_order_is_a_permutation_with_expected_ibbp_layout() {
        for (b, gop, closed, n) in [
            (0, 30, true, 100),
            (2, 30, true, 100),
            (2, 30, false, 100),
            (3, 60, true, 130),
            (1, 6, false, 50),
        ] {
            let s = StreamShape {
                b_frames: b,
                gop,
                closed,
                ..StreamShape::cfr(n)
            };
            let mut o = decode_order(&s);
            o.sort_unstable();
            assert_eq!(
                o,
                (0..n).collect::<Vec<_>>(),
                "b={b} gop={gop} closed={closed}"
            );
        }
        let s = StreamShape {
            b_frames: 2,
            gop: 30,
            closed: false,
            ..StreamShape::cfr(10)
        };
        assert_eq!(decode_order(&s), vec![0, 3, 1, 2, 6, 4, 5, 9, 7, 8]);
        let s = StreamShape {
            b_frames: 2,
            gop: 30,
            closed: true,
            ..StreamShape::cfr(9)
        };
        // closed: I0 | P3 B1 B2 | P6 B4 B5 | tail P7 P8
        assert_eq!(decode_order(&s), vec![0, 3, 1, 2, 6, 4, 5, 7, 8]);
    }

    #[test]
    fn pts_never_precede_dts() {
        let s = StreamShape {
            b_frames: 2,
            gop: 30,
            closed: false,
            ..StreamShape::cfr(120)
        };
        assert!(video_packets(&s).iter().all(|p| p.pts >= p.dts));
    }
}
