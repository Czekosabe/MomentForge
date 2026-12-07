//! Packet indexes: what an editor needs to know about the streams of a file, derived **only from the container's packets**
//! (no decoding, no backend). All timestamps are integer ticks of the stream's own time base (see [`crate::time`]).
//!
//! Three different questions are answered separately and never mixed (they have different answers in the presence of B-frames, VFR and GOP structure):
//!
//! 1. [`VideoIndex::frame_in_effect`] — the frame on screen at an instant (the last frame whose PTS is not later than the instant).
//! 2. [`VideoIndex::first_at_or_after`] — the first frame whose PTS is not earlier than the instant (the first frame of a fragment that starts there).
//! 3. [`VideoIndex::decode_start_for`] — the packet at which decoding must start to reproduce a given frame, and
//!    [`VideoIndex::is_clean_start`] — a packet at which a *copy* of the stream may start without any frame that depends on earlier data.

use crate::time::{Rounding, Time, TimeBase, TimeError};

/// Upper bound on the packets of one stream that an index accepts (about 9 h of 60 fps video): memory stays bounded.
pub const MAX_PACKETS: usize = 2_000_000;

/// One video packet as the demuxer delivers it (**decode order**).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketEntry {
    /// Presentation timestamp (ticks of the stream time base); `None` = the container does not state it.
    pub pts: Option<i64>,
    /// Decoding timestamp (ticks); `None` = not stated (treated as the PTS where a DTS is needed).
    pub dts: Option<i64>,
    /// Duration (ticks; 0 = not stated).
    pub duration: i64,
    /// The container flags the packet as a random-access point (key frame).
    pub key: bool,
}

/// Why a stream cannot be indexed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexError {
    /// No packets.
    Empty,
    /// Packet `packet` (decode order) has no PTS: presentation order is ambiguous, so no frame-accurate operation is possible.
    MissingPts {
        /// Decode-order position.
        packet: usize,
    },
    /// Two packets share a PTS.
    DuplicatePts {
        /// The repeated PTS.
        pts: i64,
    },
    /// More than [`MAX_PACKETS`] packets.
    TooManyPackets,
    /// Audio packets are not in strictly increasing PTS order.
    NonMonotonic {
        /// Position of the first offending packet.
        packet: usize,
    },
    /// A time conversion failed.
    Time(TimeError),
}

impl std::fmt::Display for IndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IndexError::Empty => f.write_str("the stream has no packets"),
            IndexError::MissingPts { packet } => {
                write!(f, "packet {packet} has no presentation timestamp")
            }
            IndexError::DuplicatePts { pts } => {
                write!(f, "two packets share the presentation timestamp {pts}")
            }
            IndexError::TooManyPackets => write!(f, "more than {MAX_PACKETS} packets"),
            IndexError::NonMonotonic { packet } => {
                write!(f, "packet {packet} is not later than the previous one")
            }
            IndexError::Time(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for IndexError {}

impl From<TimeError> for IndexError {
    fn from(e: TimeError) -> Self {
        IndexError::Time(e)
    }
}

/// A frame located in the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRef {
    /// Position of the frame's packet in decode order.
    pub decode_index: usize,
    /// Position in presentation order.
    pub rank: usize,
    /// PTS (ticks).
    pub pts: i64,
}

/// Result of [`VideoIndex::frame_in_effect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameLookup {
    /// The instant is before the first frame: nothing is on screen yet.
    BeforeFirst,
    /// This frame is on screen.
    Frame(FrameRef),
    /// The instant is at or after the end of the last frame (`pts + duration`): nothing is on screen any more. The last frame is attached.
    PastEnd(FrameRef),
}

/// The video stream of a file as packets (decode order) plus derived presentation order and split points.
#[derive(Debug, Clone)]
pub struct VideoIndex {
    base: TimeBase,
    packets: Vec<PacketEntry>,
    /// presentation rank -> decode index
    order: Vec<u32>,
    /// decode index -> presentation rank
    rank: Vec<u32>,
    /// `prefix_max[i]` = largest PTS among `packets[0..=i]`
    prefix_max: Vec<i64>,
    /// `suffix_min[i]` = smallest PTS among `packets[i..]`; `suffix_min[len]` = `i64::MAX`
    suffix_min: Vec<i64>,
    /// decode indexes of the packets flagged as key frames
    keys: Vec<u32>,
    /// decode indexes of the key frames that are also clean starts
    clean: Vec<u32>,
}

impl VideoIndex {
    /// Builds the index of a stream whose packets are given in decode order.
    pub fn new(base: TimeBase, packets: Vec<PacketEntry>) -> Result<Self, IndexError> {
        if packets.is_empty() {
            return Err(IndexError::Empty);
        }
        if packets.len() > MAX_PACKETS {
            return Err(IndexError::TooManyPackets);
        }
        let n = packets.len();
        let mut pts = Vec::with_capacity(n);
        for (i, p) in packets.iter().enumerate() {
            pts.push(p.pts.ok_or(IndexError::MissingPts { packet: i })?);
        }
        let mut order: Vec<u32> = (0..n as u32).collect();
        order.sort_by_key(|&i| pts[i as usize]);
        if let Some(w) = order
            .windows(2)
            .find(|w| pts[w[0] as usize] == pts[w[1] as usize])
        {
            return Err(IndexError::DuplicatePts {
                pts: pts[w[0] as usize],
            });
        }
        let mut rank = vec![0u32; n];
        for (r, &i) in order.iter().enumerate() {
            rank[i as usize] = r as u32;
        }
        let mut prefix_max = Vec::with_capacity(n);
        let mut m = i64::MIN;
        for &p in &pts {
            m = m.max(p);
            prefix_max.push(m);
        }
        let mut suffix_min = vec![i64::MAX; n + 1];
        for i in (0..n).rev() {
            suffix_min[i] = suffix_min[i + 1].min(pts[i]);
        }
        let keys: Vec<u32> = (0..n as u32).filter(|&i| packets[i as usize].key).collect();
        let mut idx = VideoIndex {
            base,
            packets,
            order,
            rank,
            prefix_max,
            suffix_min,
            keys,
            clean: Vec::new(),
        };
        idx.clean = idx
            .keys
            .iter()
            .copied()
            .filter(|&k| idx.is_clean_start(k as usize))
            .collect();
        Ok(idx)
    }

    /// The stream time base.
    #[must_use]
    pub fn base(&self) -> TimeBase {
        self.base
    }

    /// Number of packets (= frames).
    #[must_use]
    pub fn len(&self) -> usize {
        self.packets.len()
    }

    /// Always false (an index has at least one packet).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }

    /// Packet at a decode-order position.
    #[must_use]
    pub fn packet(&self, decode_index: usize) -> Option<&PacketEntry> {
        self.packets.get(decode_index)
    }

    /// PTS (ticks) of the packet at a decode-order position (the index guarantees every packet has one).
    #[must_use]
    pub fn pts(&self, decode_index: usize) -> i64 {
        self.packets[decode_index].pts.unwrap_or(0)
    }

    /// DTS used to seek to a packet: the stated DTS, else the PTS.
    #[must_use]
    pub fn seek_dts(&self, decode_index: usize) -> i64 {
        self.packets[decode_index]
            .dts
            .unwrap_or_else(|| self.pts(decode_index))
    }

    /// PTS of the packet as an exact instant.
    #[must_use]
    pub fn pts_time(&self, decode_index: usize) -> Time {
        Time::from_ticks(self.pts(decode_index), self.base)
    }

    fn frame_at_rank(&self, rank: usize) -> FrameRef {
        let d = self.order[rank] as usize;
        FrameRef {
            decode_index: d,
            rank,
            pts: self.pts(d),
        }
    }

    /// PTS of the first frame in presentation order (the video may start after 0 and may be negative).
    #[must_use]
    pub fn first_pts(&self) -> Time {
        self.pts_time(self.order[0] as usize)
    }

    /// When the frame of presentation rank `rank` stops being on screen: the PTS of the next frame (so a VFR stall belongs to the frame before it),
    /// for the last frame its own `pts + duration`.
    #[must_use]
    pub fn frame_end(&self, rank: usize) -> Time {
        if rank + 1 < self.order.len() {
            self.pts_time(self.order[rank + 1] as usize)
        } else {
            let d = self.order[rank] as usize;
            Time::from_ticks(
                self.pts(d).saturating_add(self.packets[d].duration),
                self.base,
            )
        }
    }

    /// End of the last frame.
    #[must_use]
    pub fn end_time(&self) -> Time {
        self.frame_end(self.order.len() - 1)
    }

    /// Number of frames whose PTS is earlier than `t`.
    fn count_before(&self, t: Time) -> usize {
        self.order
            .partition_point(|&d| self.pts_time(d as usize) < t)
    }

    /// Number of frames whose PTS is not later than `t`.
    fn count_not_after(&self, t: Time) -> usize {
        self.order
            .partition_point(|&d| self.pts_time(d as usize) <= t)
    }

    /// (1) The frame on screen at `t`.
    #[must_use]
    pub fn frame_in_effect(&self, t: Time) -> FrameLookup {
        let n = self.count_not_after(t);
        if n == 0 {
            return FrameLookup::BeforeFirst;
        }
        let f = self.frame_at_rank(n - 1);
        if t >= self.frame_end(n - 1) {
            FrameLookup::PastEnd(f)
        } else {
            FrameLookup::Frame(f)
        }
    }

    /// (2) The first frame whose PTS is not earlier than `t`; `None` when `t` is after the last frame's PTS.
    #[must_use]
    pub fn first_at_or_after(&self, t: Time) -> Option<FrameRef> {
        let n = self.count_before(t);
        (n < self.order.len()).then(|| self.frame_at_rank(n))
    }

    /// The last frame whose PTS is earlier than `t` (the last frame of a half-open fragment ending at `t`).
    #[must_use]
    pub fn last_before(&self, t: Time) -> Option<FrameRef> {
        let n = self.count_before(t);
        (n > 0).then(|| self.frame_at_rank(n - 1))
    }

    /// The frame with a given PTS (ticks), if any.
    #[must_use]
    pub fn frame_with_pts(&self, pts: i64) -> Option<FrameRef> {
        let r = self
            .order
            .binary_search_by_key(&pts, |&d| self.pts(d as usize))
            .ok()?;
        Some(self.frame_at_rank(r))
    }

    /// The frame at presentation rank `rank`.
    #[must_use]
    pub fn frame_by_rank(&self, rank: usize) -> Option<FrameRef> {
        (rank < self.order.len()).then(|| self.frame_at_rank(rank))
    }

    /// Presentation rank of a decode-order packet.
    #[must_use]
    pub fn rank_of(&self, decode_index: usize) -> usize {
        self.rank[decode_index] as usize
    }

    /// True when the stream can be cut **before** packet `i` (decode order; `i` may equal `len`): every packet before `i` is presented before every packet
    /// from `i` on. At such a point the two halves are independent in presentation time (no frame of the first half is shown after a frame of the second,
    /// which is what a B-frame reordering across the cut would cause).
    #[must_use]
    pub fn is_split_point(&self, i: usize) -> bool {
        let n = self.packets.len();
        i == 0 || i >= n || self.prefix_max[i - 1] < self.suffix_min[i]
    }

    /// True when a copy of the stream may **start** at packet `i`: a key frame that is a split point (everything before it is presented before it) and
    /// that has **no leading pictures** (no packet decoded after it is presented before it). An open-GOP key frame — its leading B-frames are decoded after
    /// it, shown before it and depend on the previous GOP — is therefore NOT a clean start, although the cut before it is a valid split point.
    #[must_use]
    pub fn is_clean_start(&self, i: usize) -> bool {
        i < self.packets.len()
            && self.packets[i].key
            && self.is_split_point(i)
            && self.pts(i) <= self.suffix_min[i + 1]
    }

    /// The largest split point `<= i` (0 always qualifies).
    #[must_use]
    pub fn split_at_or_before(&self, i: usize) -> usize {
        let mut c = i.min(self.packets.len());
        while c > 0 && !self.is_split_point(c) {
            c -= 1;
        }
        c
    }

    /// The smallest split point `>= i` (`len` always qualifies).
    #[must_use]
    pub fn split_at_or_after(&self, i: usize) -> usize {
        let n = self.packets.len();
        let mut c = i.min(n);
        while c < n && !self.is_split_point(c) {
            c += 1;
        }
        c
    }

    /// Decode indexes of every clean start, ascending.
    #[must_use]
    pub fn clean_starts(&self) -> &[u32] {
        &self.clean
    }

    /// Removes from the clean starts every packet for which `keep(decode_index)` is false (Task 021, L-146): the sample tables prove that a flagged key
    /// frame is not an IDR start (non-IDR I / recovery point) or has leading pictures although the timestamps look clean. Never adds a clean start.
    pub fn retain_clean_starts(&mut self, keep: impl Fn(usize) -> bool) {
        self.clean.retain(|&i| keep(i as usize));
    }

    /// True when the stream has at least one key frame and EVERY key frame is a clean start (no leading pictures): a closed GOP in effect, so decoding may
    /// begin at any key frame without a step back (Task 020, seek preroll).
    #[must_use]
    pub fn all_keys_clean(&self) -> bool {
        !self.keys.is_empty() && self.keys.len() == self.clean.len()
    }

    /// The last clean start at or before decode index `i`.
    #[must_use]
    pub fn clean_start_at_or_before(&self, i: usize) -> Option<usize> {
        let n = self.clean.partition_point(|&k| k as usize <= i);
        (n > 0).then(|| self.clean[n - 1] as usize)
    }

    /// The first clean start at or after decode index `i`.
    #[must_use]
    pub fn clean_start_at_or_after(&self, i: usize) -> Option<usize> {
        let n = self.clean.partition_point(|&k| (k as usize) < i);
        (n < self.clean.len()).then(|| self.clean[n] as usize)
    }

    /// (3) Where decoding must start to reproduce the frame at decode index `i`: the nearest key frame at or before `i` that the frame does not
    /// precede in presentation order (an open-GOP leading picture needs the previous key frame, not the one after which it is decoded).
    #[must_use]
    pub fn decode_start_for(&self, i: usize) -> Option<usize> {
        let pts_i = self.pts(i);
        let mut n = self.keys.partition_point(|&k| k as usize <= i);
        while n > 0 {
            let k = self.keys[n - 1] as usize;
            if self.pts(k) <= pts_i {
                return Some(k);
            }
            n -= 1;
        }
        None
    }

    /// Largest PTS among `packets[from..to]` (decode order); `None` for an empty range.
    #[must_use]
    pub fn max_pts_in(&self, from: usize, to: usize) -> Option<i64> {
        (from < to.min(self.packets.len())).then(|| {
            (from..to.min(self.packets.len()))
                .map(|i| self.pts(i))
                .max()
                .unwrap_or(0)
        })
    }

    /// Smallest PTS among `packets[from..to]`.
    #[must_use]
    pub fn min_pts_in(&self, from: usize, to: usize) -> Option<i64> {
        (from < to.min(self.packets.len())).then(|| {
            (from..to.min(self.packets.len()))
                .map(|i| self.pts(i))
                .min()
                .unwrap_or(0)
        })
    }
}

/// One audio packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioPacket {
    /// Start (ticks of the stream time base).
    pub pts: i64,
    /// Duration (ticks).
    pub duration: i64,
}

/// A hole (positive length) or an overlap (negative length) between two consecutive audio packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Discontinuity {
    /// Where the previous packet ends.
    pub at: Time,
    /// `next.start - previous.end`: positive = silence is missing, negative = packets overlap.
    pub length: Time,
}

/// What the editor knows about the placement of one audio track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioTiming {
    /// Stable track identifier (never a role).
    pub id: String,
    /// PTS of the first packet (container time); `None` for a track with no packets.
    pub first_pts: Option<Time>,
    /// End of the last packet.
    pub end: Option<Time>,
    /// Holes and overlaps larger than the tolerance.
    pub discontinuities: Vec<Discontinuity>,
    /// Samples the decoder must drop at the start (encoder delay / priming) when the container states it.
    pub skip_start_samples: Option<u32>,
    /// Padding samples at the end when the container states it.
    pub skip_end_samples: Option<u32>,
}

/// Where an audio track starts relative to the first video frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOffset {
    /// `audio first PTS − video first PTS` (positive: the audio starts later). Exact.
    Known(Time),
    /// Not determinable. **Never** replaced by zero: operations that depend on it (a save that keeps this track) are refused.
    Unknown(&'static str),
}

impl AudioTiming {
    /// Placement of the track against the video's first frame.
    #[must_use]
    pub fn offset_vs_video(&self, video_first: Time) -> StartOffset {
        match self.first_pts {
            Some(a) => match a.checked_sub(video_first) {
                Some(d) => StartOffset::Known(d),
                None => StartOffset::Unknown("time overflow"),
            },
            None => StartOffset::Unknown("the track has no packets"),
        }
    }
}

/// An audio stream as packets (strictly increasing PTS).
#[derive(Debug, Clone)]
pub struct AudioIndex {
    id: String,
    base: TimeBase,
    packets: Vec<AudioPacket>,
    skip_start: Option<u32>,
    skip_end: Option<u32>,
}

impl AudioIndex {
    /// Builds an audio index. An empty track is allowed (its timing is then `Unknown`).
    pub fn new(
        id: impl Into<String>,
        base: TimeBase,
        packets: Vec<AudioPacket>,
        skip_start: Option<u32>,
        skip_end: Option<u32>,
    ) -> Result<Self, IndexError> {
        if packets.len() > MAX_PACKETS * 4 {
            return Err(IndexError::TooManyPackets);
        }
        if let Some(i) = packets.windows(2).position(|w| w[1].pts <= w[0].pts) {
            return Err(IndexError::NonMonotonic { packet: i + 1 });
        }
        Ok(AudioIndex {
            id: id.into(),
            base,
            packets,
            skip_start,
            skip_end,
        })
    }

    /// Track id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Time base.
    #[must_use]
    pub fn base(&self) -> TimeBase {
        self.base
    }

    /// Packets.
    #[must_use]
    pub fn packets(&self) -> &[AudioPacket] {
        &self.packets
    }

    /// Start of packet `i` as an exact instant.
    #[must_use]
    pub fn packet_start(&self, i: usize) -> Time {
        Time::from_ticks(self.packets[i].pts, self.base)
    }

    /// End of packet `i`.
    #[must_use]
    pub fn packet_end(&self, i: usize) -> Time {
        let p = self.packets[i];
        Time::from_ticks(p.pts.saturating_add(p.duration), self.base)
    }

    /// Timing summary. `tolerance_ticks` is the largest hole/overlap (in ticks of the stream) still treated as continuous (container rounding).
    #[must_use]
    pub fn timing(&self, tolerance_ticks: i64) -> AudioTiming {
        let mut d = Vec::new();
        for (i, w) in self.packets.windows(2).enumerate() {
            let end = w[0].pts.saturating_add(w[0].duration);
            let gap = w[1].pts - end;
            if gap.abs() > tolerance_ticks {
                d.push(Discontinuity {
                    at: Time::from_ticks(end, self.base),
                    length: Time::from_ticks(gap, self.base),
                });
            }
            let _ = i;
        }
        AudioTiming {
            id: self.id.clone(),
            first_pts: (!self.packets.is_empty()).then(|| self.packet_start(0)),
            end: (!self.packets.is_empty()).then(|| self.packet_end(self.packets.len() - 1)),
            discontinuities: d,
            skip_start_samples: self.skip_start,
            skip_end_samples: self.skip_end,
        }
    }

    /// Range `[first, end)` of packet indexes whose START lies in `[from, to)` (the audio rule of a copy: a packet is never cut, so a packet that starts
    /// before `from` is not included even if it extends into the range).
    #[must_use]
    pub fn packets_starting_in(&self, from: Time, to: Time) -> (usize, usize) {
        let a = self
            .packets
            .partition_point(|p| Time::from_ticks(p.pts, self.base) < from);
        let b = self
            .packets
            .partition_point(|p| Time::from_ticks(p.pts, self.base) < to);
        (a, b.max(a))
    }
}

/// Convenience used by tests and the planner: ticks of `t` in a base, rounding towards the tick at or after.
pub fn ceil_ticks(t: Time, base: TimeBase) -> Result<i64, TimeError> {
    t.to_ticks(base, Rounding::Ceil)
}

#[cfg(test)]
mod tests {
    /// Task 021 (L-146): a key frame that the sample tables show to be unsafe stops being a clean start, and `all_keys_clean` follows; nothing is ever added.
    #[test]
    fn retain_clean_starts_only_removes() {
        let base = TimeBase::new(1, 30).unwrap();
        let pk = |pts: i64, key: bool| PacketEntry {
            pts: Some(pts),
            dts: Some(pts),
            duration: 1,
            key,
        };
        let mut v = VideoIndex::new(
            base,
            vec![pk(0, true), pk(1, false), pk(2, true), pk(3, false)],
        )
        .unwrap();
        assert_eq!(v.clean_starts(), &[0, 2]);
        assert!(v.all_keys_clean());
        v.retain_clean_starts(|i| i != 2);
        assert_eq!(v.clean_starts(), &[0]);
        assert!(!v.all_keys_clean());
        assert_eq!(v.clean_start_at_or_before(3), Some(0));
        v.retain_clean_starts(|_| true);
        assert_eq!(
            v.clean_starts(),
            &[0],
            "retaining never brings a removed start back"
        );
    }

    use super::*;
    use crate::testkit::{StreamShape, video_packets};

    fn tb() -> TimeBase {
        TimeBase::new(1, 15360).unwrap()
    }

    fn ix(shape: &StreamShape) -> VideoIndex {
        VideoIndex::new(tb(), video_packets(shape)).unwrap()
    }

    #[test]
    fn rejects_empty_missing_and_duplicate_pts() {
        assert_eq!(
            VideoIndex::new(tb(), vec![]).unwrap_err(),
            IndexError::Empty
        );
        let mut p = video_packets(&StreamShape::cfr(10));
        p[3].pts = None;
        assert_eq!(
            VideoIndex::new(tb(), p).unwrap_err(),
            IndexError::MissingPts { packet: 3 }
        );
        let mut p = video_packets(&StreamShape::cfr(10));
        let dup = p[2].pts;
        p[5].pts = dup;
        assert!(matches!(
            VideoIndex::new(tb(), p).unwrap_err(),
            IndexError::DuplicatePts { .. }
        ));
    }

    #[test]
    fn cfr_without_b_frames_decode_order_equals_presentation_order() {
        let v = ix(&StreamShape::cfr(100));
        assert_eq!(v.len(), 100);
        for i in 0..100 {
            assert_eq!(v.rank_of(i), i);
        }
        assert_eq!(v.first_pts(), Time::ZERO);
        // 100 frames of 512 ticks = 100 * 512 / 15360 s
        assert_eq!(v.end_time(), Time::from_ticks(100 * 512, tb()));
        // every key frame is a clean start; every position is a split point
        assert!((0..=100).all(|i| v.is_split_point(i)));
        assert_eq!(v.clean_starts().len(), 4); // GOP 30: 0, 30, 60, 90
    }

    #[test]
    fn frame_in_effect_vs_first_at_or_after_differ_between_frames() {
        let v = ix(&StreamShape::cfr(100));
        let mid = Time::from_ticks(10 * 512 + 100, tb()); // inside frame 10
        match v.frame_in_effect(mid) {
            FrameLookup::Frame(f) => assert_eq!(f.pts, 10 * 512),
            o => panic!("{o:?}"),
        }
        assert_eq!(v.first_at_or_after(mid).unwrap().pts, 11 * 512);
        // exactly on a frame: both are that frame
        let on = Time::from_ticks(10 * 512, tb());
        assert_eq!(v.first_at_or_after(on).unwrap().pts, 10 * 512);
        assert!(matches!(v.frame_in_effect(on), FrameLookup::Frame(f) if f.pts == 10 * 512));
        // last_before is the frame that ends a half-open fragment
        assert_eq!(v.last_before(on).unwrap().pts, 9 * 512);
        assert_eq!(v.last_before(Time::ZERO), None);
    }

    #[test]
    fn before_first_and_past_end_are_explicit() {
        let s = StreamShape {
            start_pts: 400 * 15360 / 1000,
            ..StreamShape::cfr(30)
        };
        let v = ix(&s);
        assert_eq!(v.frame_in_effect(Time::ZERO), FrameLookup::BeforeFirst);
        assert_eq!(v.first_at_or_after(Time::ZERO).unwrap().pts, s.start_pts);
        let end = v.end_time();
        assert!(matches!(v.frame_in_effect(end), FrameLookup::PastEnd(_)));
        let just_before = end.checked_sub(Time::from_ticks(1, tb())).unwrap();
        assert!(matches!(
            v.frame_in_effect(just_before),
            FrameLookup::Frame(_)
        ));
        assert_eq!(v.first_at_or_after(end), None);
    }

    #[test]
    fn b_frames_reorder_and_presentation_lookups_follow_pts_not_decode_order() {
        let v = ix(&StreamShape {
            b_frames: 2,
            ..StreamShape::cfr(60)
        });
        // decode order I0 P3 B1 B2 ...: packet 1 (P3) is presented AFTER packets 2 and 3
        assert!(v.pts(1) > v.pts(2) && v.pts(1) > v.pts(3));
        assert_eq!(v.rank_of(1), 3);
        // first PTS is the I frame's, 0, although its DTS is negative
        assert_eq!(v.first_pts(), Time::ZERO);
        assert!(
            v.packet(0).unwrap().dts.unwrap() < 0,
            "mp4 style negative DTS of the first packet"
        );
        // presentation order is dense
        for r in 0..60 {
            assert_eq!(v.frame_by_rank(r).unwrap().pts, (r as i64) * 512);
        }
    }

    #[test]
    fn closed_gop_has_split_points_at_each_key_and_every_key_is_a_clean_start() {
        let v = ix(&StreamShape {
            b_frames: 2,
            gop: 30,
            closed: true,
            ..StreamShape::cfr(120)
        });
        assert_eq!(v.clean_starts().len(), 4);
        for &k in v.clean_starts() {
            assert!(v.is_clean_start(k as usize));
        }
    }

    #[test]
    fn open_gop_keys_are_not_clean_starts_except_the_first() {
        let v = ix(&StreamShape {
            b_frames: 2,
            gop: 30,
            closed: false,
            ..StreamShape::cfr(120)
        });
        // 4 key frames, but only the first (no leading pictures) is a clean start
        assert_eq!(v.keys.len(), 4);
        assert_eq!(v.clean_starts(), &[0]);
        let k = v.keys[1] as usize;
        assert!(!v.is_clean_start(k));
        // the cut BEFORE the key is a valid split point (presentation order separates cleanly) ...
        assert!(v.is_split_point(k));
        // ... but the key has leading pictures: packets decoded after it are shown before it, and they need the previous GOP
        assert!(
            v.suffix_min[k + 1] < v.pts(k),
            "leading B-frames are decoded after the key but shown before it"
        );
    }

    #[test]
    fn all_keys_clean_is_true_only_for_closed_gops() {
        let closed = ix(&StreamShape {
            b_frames: 2,
            gop: 30,
            closed: true,
            ..StreamShape::cfr(120)
        });
        assert!(closed.all_keys_clean());
        let open = ix(&StreamShape {
            b_frames: 2,
            gop: 30,
            closed: false,
            ..StreamShape::cfr(120)
        });
        assert!(!open.all_keys_clean(), "an open GOP keeps the seek preroll");
    }

    #[test]
    fn decode_start_for_leading_pictures_uses_the_previous_key() {
        let v = ix(&StreamShape {
            b_frames: 2,
            gop: 30,
            closed: false,
            ..StreamShape::cfr(120)
        });
        let k1 = v.keys[1] as usize; // second key frame (open GOP)
        // the key frame itself decodes from itself
        assert_eq!(v.decode_start_for(k1), Some(k1));
        // a leading B-frame: decoded after k1, presented before it
        let leading = (k1 + 1..v.len()).find(|&i| v.pts(i) < v.pts(k1)).unwrap();
        assert_eq!(v.decode_start_for(leading), Some(v.keys[0] as usize));
        // a trailing frame after the key decodes from the key
        let after = (k1 + 1..v.len()).find(|&i| v.pts(i) > v.pts(k1)).unwrap();
        assert_eq!(v.decode_start_for(after), Some(k1));
    }

    #[test]
    fn vfr_frame_end_is_the_next_pts_so_a_stall_belongs_to_the_frame_before_it() {
        // frames at 0, 512, 1024, then a stall of 10 frame periods
        let pk: Vec<PacketEntry> = [0i64, 512, 1024, 1024 + 5120, 1024 + 5120 + 512]
            .iter()
            .enumerate()
            .map(|(i, &p)| PacketEntry {
                pts: Some(p),
                dts: Some(p),
                duration: 512,
                key: i == 0,
            })
            .collect();
        let v = VideoIndex::new(tb(), pk).unwrap();
        let in_stall = Time::from_ticks(3000, tb());
        assert!(matches!(v.frame_in_effect(in_stall), FrameLookup::Frame(f) if f.pts == 1024));
        assert_eq!(v.first_at_or_after(in_stall).unwrap().pts, 1024 + 5120);
        assert_eq!(v.frame_end(2), Time::from_ticks(1024 + 5120, tb()));
    }

    #[test]
    fn negative_timestamps_are_ordinary() {
        let s = StreamShape {
            start_pts: -2048,
            ..StreamShape::cfr(20)
        };
        let v = ix(&s);
        assert!(v.first_pts().is_negative());
        assert_eq!(v.first_at_or_after(Time::from_secs(-1)).unwrap().pts, -2048);
        assert_eq!(v.last_before(Time::ZERO).unwrap().pts, -512);
    }

    #[test]
    fn clean_start_navigation_at_or_before_and_after() {
        let v = ix(&StreamShape::cfr(100));
        assert_eq!(v.clean_start_at_or_before(0), Some(0));
        assert_eq!(v.clean_start_at_or_before(29), Some(0));
        assert_eq!(v.clean_start_at_or_before(30), Some(30));
        assert_eq!(v.clean_start_at_or_before(99), Some(90));
        assert_eq!(v.clean_start_at_or_after(1), Some(30));
        assert_eq!(v.clean_start_at_or_after(30), Some(30));
        assert_eq!(v.clean_start_at_or_after(91), None);
    }

    #[test]
    fn long_gop_is_one_clean_start() {
        let v = ix(&StreamShape {
            gop: 100_000,
            ..StreamShape::cfr(5_000)
        });
        assert_eq!(v.clean_starts(), &[0]);
        assert_eq!(v.clean_start_at_or_before(4_999), Some(0));
        assert_eq!(v.clean_start_at_or_after(1), None);
    }

    #[test]
    fn audio_index_requires_monotonic_pts_and_reports_discontinuities_and_offset() {
        let b = TimeBase::new(1, 48_000).unwrap();
        let pk: Vec<AudioPacket> = (0..100)
            .map(|i| AudioPacket {
                pts: i * 1024,
                duration: 1024,
            })
            .collect();
        let a = AudioIndex::new("id:2", b, pk.clone(), Some(1024), None).unwrap();
        let t = a.timing(2);
        assert!(t.discontinuities.is_empty());
        assert_eq!(t.first_pts, Some(Time::ZERO));
        assert_eq!(t.end, Some(Time::from_ticks(100 * 1024, b)));
        assert_eq!(t.skip_start_samples, Some(1024));
        // a hole of 4800 samples (100 ms) and an overlap of 100 samples
        let mut pk2 = pk.clone();
        for p in pk2.iter_mut().skip(50) {
            p.pts += 4800;
        }
        for p in pk2.iter_mut().skip(80) {
            p.pts -= 100;
        }
        let t = AudioIndex::new("x", b, pk2, None, None).unwrap().timing(2);
        assert_eq!(t.discontinuities.len(), 2);
        assert_eq!(t.discontinuities[0].length, Time::from_ticks(4800, b));
        assert_eq!(t.discontinuities[1].length, Time::from_ticks(-100, b));
        let mut bad = pk;
        bad[10].pts = bad[9].pts;
        assert_eq!(
            AudioIndex::new("b", b, bad, None, None).unwrap_err(),
            IndexError::NonMonotonic { packet: 10 }
        );
    }

    #[test]
    fn audio_offset_is_known_exactly_or_unknown_never_zero_by_default() {
        let b = TimeBase::new(1, 48_000).unwrap();
        for offset_ms in [0i64, 500, 1500] {
            let start = offset_ms * 48;
            let pk: Vec<AudioPacket> = (0..10)
                .map(|i| AudioPacket {
                    pts: start + i * 1024,
                    duration: 1024,
                })
                .collect();
            let t = AudioIndex::new("a", b, pk, None, None).unwrap().timing(2);
            assert_eq!(
                t.offset_vs_video(Time::ZERO),
                StartOffset::Known(Time::from_millis(offset_ms))
            );
            // against a video that starts at 400 ms (the sk_offset shape) the audio is EARLIER by 400 ms when its own offset is 0
            assert_eq!(
                t.offset_vs_video(Time::from_millis(400)),
                StartOffset::Known(Time::from_millis(offset_ms - 400))
            );
        }
        let empty = AudioIndex::new("e", b, vec![], None, None)
            .unwrap()
            .timing(2);
        assert!(matches!(
            empty.offset_vs_video(Time::ZERO),
            StartOffset::Unknown(_)
        ));
    }

    #[test]
    fn audio_packets_starting_in_a_half_open_range() {
        let b = TimeBase::new(1, 48_000).unwrap();
        let pk: Vec<AudioPacket> = (0..100)
            .map(|i| AudioPacket {
                pts: i * 1024,
                duration: 1024,
            })
            .collect();
        let a = AudioIndex::new("a", b, pk, None, None).unwrap();
        // [1024, 3072) in ticks: packets 1 and 2 start inside; packet 3 starts exactly at the end (excluded); packet 0 ends exactly at the start
        let r = a.packets_starting_in(Time::from_ticks(1024, b), Time::from_ticks(3072, b));
        assert_eq!(r, (1, 3));
        // a start inside packet 1 excludes packet 1 (packets are never cut)
        let r = a.packets_starting_in(Time::from_ticks(1025, b), Time::from_ticks(3072, b));
        assert_eq!(r, (2, 3));
        assert_eq!(
            a.packets_starting_in(Time::from_secs(100), Time::from_secs(200)),
            (100, 100)
        );
    }
}
