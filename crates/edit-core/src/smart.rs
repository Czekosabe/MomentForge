//! Planning of an EXPERIMENTAL "smart" save (Task 021, D-120): whole closed GOPs are copied, only the frames at the edges of a range are re-encoded.
//! Pure planning and qualification — no media is read or written here. Not a product feature: nothing in the application calls it, and a stream that is not
//! proven safe (`crate::gop`) is refused, never "mostly" copied.
//!
//! A range `[start, end)` keeps the frames whose presentation time lies inside it (the same frame semantics as [`crate::exact`]). With `k1` the first safe start at or
//! after the first kept frame and `k2` the last safe start at or before the end of the range (both from [`VideoIndex::clean_starts`], which is restricted to
//! IDR starts without leading pictures when the sample tables are known), the plan is `encode [first, k1)`, `copy [k1, k2)`, `encode [k2, end)`. When no whole GOP
//! fits inside (`k1 >= k2`, or there is no safe start) the whole range is one `encode` segment: still frame-accurate, nothing copied.

use crate::index::VideoIndex;
use crate::time::Time;

/// What a part of the result is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentKind {
    /// Decoded from the source and encoded again (profile, level and B-frame setting of the source).
    Encode,
    /// Compressed packets copied bit for bit (whole GOPs only).
    Copy,
}

/// One part of the result: frames `[first_rank, end_rank)` in presentation order of the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// Kind.
    pub kind: SegmentKind,
    /// First frame (presentation rank).
    pub first_rank: usize,
    /// One past the last frame.
    pub end_rank: usize,
    /// Short reason (`head`, `interior`, `tail`, `no-whole-gop-inside`, `no-safe-point`).
    pub why: &'static str,
}

impl Segment {
    /// Number of frames.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.end_rank - self.first_rank
    }
}

/// The plan of one range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartPlan {
    /// Segments in result order.
    pub segments: Vec<Segment>,
}

impl SmartPlan {
    /// Frames copied bit for bit.
    #[must_use]
    pub fn copied(&self) -> usize {
        self.sum(SegmentKind::Copy)
    }

    /// Frames decoded and encoded again.
    #[must_use]
    pub fn encoded(&self) -> usize {
        self.sum(SegmentKind::Encode)
    }

    fn sum(&self, k: SegmentKind) -> usize {
        self.segments
            .iter()
            .filter(|s| s.kind == k)
            .map(Segment::frames)
            .sum()
    }
}

/// Why a range cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmartError {
    /// The range contains no frame.
    EmptyRange,
}

/// Plans one range; see the module documentation. `video` should carry the proof-restricted clean starts (`VideoIndex::retain_clean_starts`).
pub fn plan_range(video: &VideoIndex, start: Time, end: Time) -> Result<SmartPlan, SmartError> {
    let n = video.len();
    let fa = video.first_at_or_after(start).map_or(n, |f| f.rank);
    let fb = video.first_at_or_after(end).map_or(n, |f| f.rank);
    if fb <= fa {
        return Err(SmartError::EmptyRange);
    }
    // at a clean start the decode index equals the presentation rank (everything before it is presented before it, everything after it after it)
    let k1 = video.clean_start_at_or_after(fa);
    let k2 = video.clean_start_at_or_before(fb);
    let mut segments = Vec::with_capacity(3);
    match (k1, k2) {
        (Some(k1), Some(k2)) if k1 < k2 => {
            if fa < k1 {
                segments.push(Segment {
                    kind: SegmentKind::Encode,
                    first_rank: fa,
                    end_rank: k1,
                    why: "head",
                });
            }
            segments.push(Segment {
                kind: SegmentKind::Copy,
                first_rank: k1,
                end_rank: k2,
                why: "interior",
            });
            if k2 < fb {
                segments.push(Segment {
                    kind: SegmentKind::Encode,
                    first_rank: k2,
                    end_rank: fb,
                    why: "tail",
                });
            }
        }
        (None, _) | (_, None) if video.clean_starts().is_empty() => {
            segments.push(Segment {
                kind: SegmentKind::Encode,
                first_rank: fa,
                end_rank: fb,
                why: "no-safe-point",
            });
        }
        _ => segments.push(Segment {
            kind: SegmentKind::Encode,
            first_rank: fa,
            end_rank: fb,
            why: "no-whole-gop-inside",
        }),
    }
    Ok(SmartPlan { segments })
}

/// Facts about the source that decide whether the experimental module may touch it at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceClass {
    /// MP4 / MOV container.
    pub mp4: bool,
    /// Video codec is H.264.
    pub h264: bool,
    /// 8-bit 4:2:0 (`yuv420p`).
    pub yuv420p_8bit: bool,
    /// Constant frame rate.
    pub cfr: bool,
    /// SDR (no PQ / HLG transfer).
    pub sdr: bool,
    /// Every sync sample proven an IDR start without leading pictures (`crate::gop`).
    pub closed_gop_proven: bool,
    /// Exactly one SPS and one PPS variant in the stream.
    pub single_parameter_set: bool,
    /// Number of audio tracks and whether every one is AAC.
    pub audio_tracks: usize,
    /// Every audio track is AAC.
    pub all_audio_aac: bool,
}

/// Why a source is not qualified (all reasons are listed; empty = qualified).
#[must_use]
pub fn refusal_reasons(c: &SourceClass) -> Vec<&'static str> {
    let mut r = Vec::new();
    if !c.mp4 {
        r.push("container is not MP4/MOV");
    }
    if !c.h264 {
        r.push("video codec is not H.264");
    }
    if !c.yuv420p_8bit {
        r.push("pixel format is not 8-bit 4:2:0");
    }
    if !c.cfr {
        r.push("frame rate is not constant");
    }
    if !c.sdr {
        r.push("transfer characteristics are not SDR");
    }
    if !c.closed_gop_proven {
        r.push("closed GOP with IDR-only access points is not proven from the sample tables");
    }
    if !c.single_parameter_set {
        r.push("more than one SPS/PPS variant in the source");
    }
    if c.audio_tracks > 0 && !c.all_audio_aac {
        r.push("an audio track is not AAC (re-encoding would change its codec)");
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::VideoIndex as Vi;
    use crate::testkit::{StreamShape, video_packets};
    use crate::time::TimeBase;

    fn video_index(s: &StreamShape) -> Vi {
        Vi::new(TimeBase::new(1, 15360).unwrap(), video_packets(s)).unwrap()
    }

    fn t(secs: f64) -> Time {
        Time::new((secs * 1000.0).round() as i128, 1000).unwrap()
    }

    fn closed(frames: usize, gop: usize, b: usize) -> VideoIndex {
        video_index(&StreamShape {
            frames,
            start_pts: 0,
            dur: 512,
            b_frames: b,
            gop,
            closed: true,
        })
    }

    #[test]
    fn edges_are_encoded_and_whole_gops_copied() {
        // 30 fps, GOP 30: IDR at 0, 30, 60, 90, ...; range 0.5 s .. 3.5 s = frames 15..105
        let v = closed(150, 30, 2);
        let p = plan_range(&v, t(0.5), t(3.5)).unwrap();
        let k: Vec<_> = p
            .segments
            .iter()
            .map(|s| (s.kind, s.first_rank, s.end_rank))
            .collect();
        assert_eq!(
            k,
            vec![
                (SegmentKind::Encode, 15, 30),
                (SegmentKind::Copy, 30, 90),
                (SegmentKind::Encode, 90, 105)
            ]
        );
        assert_eq!((p.copied(), p.encoded()), (60, 30));
    }

    #[test]
    fn a_range_on_safe_points_copies_everything() {
        let v = closed(150, 30, 0);
        let p = plan_range(&v, t(1.0), t(4.0)).unwrap();
        assert_eq!(p.segments.len(), 1);
        assert_eq!(
            (
                p.segments[0].kind,
                p.segments[0].first_rank,
                p.segments[0].end_rank
            ),
            (SegmentKind::Copy, 30, 120)
        );
    }

    #[test]
    fn a_range_inside_one_gop_is_encoded_completely() {
        let v = closed(150, 30, 2);
        let p = plan_range(&v, t(1.2), t(1.8)).unwrap();
        assert_eq!(p.segments.len(), 1);
        assert_eq!(
            (p.segments[0].kind, p.segments[0].why, p.copied()),
            (SegmentKind::Encode, "no-whole-gop-inside", 0)
        );
    }

    #[test]
    fn without_safe_starts_nothing_is_copied() {
        let mut v = closed(150, 30, 2);
        v.retain_clean_starts(|_| false);
        let p = plan_range(&v, t(0.5), t(3.5)).unwrap();
        assert_eq!(p.copied(), 0);
        assert_eq!(p.segments[0].why, "no-safe-point");
        assert_eq!(p.encoded(), 90);
    }

    #[test]
    fn open_gop_key_frames_are_never_copy_points() {
        let v = video_index(&StreamShape {
            frames: 150,
            start_pts: 0,
            dur: 512,
            b_frames: 2,
            gop: 30,
            closed: false,
        });
        let p = plan_range(&v, t(0.5), t(3.5)).unwrap();
        assert_eq!(
            p.copied(),
            0,
            "open-GOP key frames have leading pictures, so no whole GOP can be copied"
        );
    }

    #[test]
    fn empty_ranges_are_refused() {
        let v = closed(30, 30, 0);
        assert_eq!(plan_range(&v, t(0.5), t(0.5)), Err(SmartError::EmptyRange));
        assert_eq!(plan_range(&v, t(5.0), t(6.0)), Err(SmartError::EmptyRange));
    }

    #[test]
    fn qualification_lists_every_reason() {
        let ok = SourceClass {
            mp4: true,
            h264: true,
            yuv420p_8bit: true,
            cfr: true,
            sdr: true,
            closed_gop_proven: true,
            single_parameter_set: true,
            audio_tracks: 2,
            all_audio_aac: true,
        };
        assert!(refusal_reasons(&ok).is_empty());
        let bad = SourceClass {
            mp4: false,
            h264: false,
            yuv420p_8bit: false,
            cfr: false,
            sdr: false,
            closed_gop_proven: false,
            single_parameter_set: false,
            audio_tracks: 1,
            all_audio_aac: false,
        };
        assert_eq!(refusal_reasons(&bad).len(), 8);
        assert!(
            refusal_reasons(&SourceClass {
                all_audio_aac: false,
                audio_tracks: 0,
                ..ok
            })
            .is_empty(),
            "no audio at all is fine"
        );
    }
}
