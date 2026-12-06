//! Planning a **stream-copy** ("fast") cut of one range: which packets can be copied so that the result starts and ends cleanly, and how far that
//! is from what the user selected. Pure and testable: input is a [`VideoIndex`] / [`AudioIndex`], output is numbers. Nothing is changed silently.
//!
//! # Vocabulary
//!
//! * The **wanted span** of a half-open range `[start, end)` is the exact selection: from the first frame with PTS `>= start` up to the end of the
//!   last frame with PTS `< end`.
//! * A fast cut can only start at a **clean start** (a key frame no later frame in decode order is presented before) and can only end at a **split point**
//!   (every earlier packet is presented before every later one). Everything between is copied untouched. The cut therefore differs from the wanted
//!   span by whole frames, and the plan states the difference: [`FastCutPlan::lead_in_frames`], [`FastCutPlan::tail_frames`] and the time deltas.
//! * [`SnapPolicy::Cover`] never loses a selected frame (the cut is a superset); [`SnapPolicy::Inside`] never adds one (a subset).
//! * For presentation ranks the following holds and is what the planner relies on: at a split point `c` the packets `[0, c)` occupy exactly the
//!   presentation ranks `[0, c)`, so a clean start `K` has rank `K` and the cut `[K, c)` is a contiguous run of ranks.
//!
//! Audio is never cut inside a packet (that needs re-encoding): [`plan_audio_cut`] copies the packets whose START lies in the video cut and reports
//! the resulting silence at the start and the overshoot at the end.

use crate::index::{AudioIndex, VideoIndex};
use crate::range::TimeRange;
use crate::time::{Time, TimeError};

/// Which way an inexact boundary moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapPolicy {
    /// Superset: the cut starts at or before and ends at or after the wanted span (extra frames possible, none lost).
    Cover,
    /// Subset: the cut starts at or after and ends at or before the wanted span (frames may be lost, none added).
    Inside,
}

/// Why a range cannot be fast-cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FastCutError {
    /// No video frame has a PTS inside the range.
    NoFrameInRange,
    /// No key frame qualifies as a clean start (for [`SnapPolicy::Cover`]: none at or before the first wanted frame; for `Inside`: none at or after).
    /// Typical cause: an open-GOP stream whose key frames have leading pictures. Needs an exact (re-encoding) save.
    NoCleanStart,
    /// [`SnapPolicy::Inside`]: no whole cut fits inside the wanted span.
    NothingLeftAfterSnap,
    /// Time arithmetic failed.
    Time(TimeError),
}

impl std::fmt::Display for FastCutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FastCutError::NoFrameInRange => f.write_str("no video frame lies inside the selected range"),
            FastCutError::NoCleanStart => f.write_str(
                "no key frame allows a clean start of a fast cut here (the stream uses open GOPs or the range is too far from a key frame); an exact save is needed",
            ),
            FastCutError::NothingLeftAfterSnap => f.write_str("no complete cut lies inside the selected range"),
            FastCutError::Time(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FastCutError {}

impl From<TimeError> for FastCutError {
    fn from(e: TimeError) -> Self {
        FastCutError::Time(e)
    }
}

/// The video packets a fast cut copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoCut {
    /// Decode index of the first copied packet (a clean start).
    pub first_packet: usize,
    /// Decode index after the last copied packet (a split point).
    pub end_packet: usize,
    /// PTS of the first presented frame of the cut.
    pub first_pts: Time,
    /// End of the last presented frame of the cut.
    pub end: Time,
}

impl VideoCut {
    /// Number of frames.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.end_packet - self.first_packet
    }

    /// Presented duration.
    #[must_use]
    pub fn duration(&self) -> Time {
        self.end.checked_sub(self.first_pts).unwrap_or(Time::ZERO)
    }
}

/// The plan of one fast-cut range, with the exact difference from the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastCutPlan {
    /// What the user selected.
    pub requested: TimeRange,
    /// Snap direction used.
    pub policy: SnapPolicy,
    /// Start of the wanted (exact) span: PTS of the first frame at or after `requested.start`.
    pub wanted_first: Time,
    /// End of the wanted span: end of the last frame before `requested.end`.
    pub wanted_end: Time,
    /// The packets copied.
    pub video: VideoCut,
    /// `video.first_pts − wanted_first`: negative = the cut starts EARLIER (extra lead-in), positive = selected frames are missing at the start.
    pub start_delta: Time,
    /// `video.end − wanted_end`: positive = extra frames at the end, negative = selected frames are missing at the end.
    pub end_delta: Time,
    /// Frames the cut starts before the wanted span (positive) or after it (negative).
    pub lead_in_frames: i64,
    /// Frames the cut extends beyond the wanted span at the end (positive) or falls short (negative).
    pub tail_frames: i64,
}

impl FastCutPlan {
    /// True when the cut is exactly the selection (no frame added, none missing).
    #[must_use]
    pub fn is_exact(&self) -> bool {
        self.lead_in_frames == 0 && self.tail_frames == 0
    }
}

/// Plans the fast cut of `range` on `video` (see the module documentation for the rules).
pub fn plan_fast_cut(
    video: &VideoIndex,
    range: TimeRange,
    policy: SnapPolicy,
) -> Result<FastCutPlan, FastCutError> {
    let first = video
        .first_at_or_after(range.start())
        .ok_or(FastCutError::NoFrameInRange)?;
    let last = video
        .last_before(range.end())
        .ok_or(FastCutError::NoFrameInRange)?;
    if last.rank < first.rank {
        return Err(FastCutError::NoFrameInRange);
    }
    // ranks: wanted frames are [first.rank, last.rank]
    let n_start = first.rank;
    let n_end = last.rank + 1;
    let (k, c) = match policy {
        SnapPolicy::Cover => {
            let k = video
                .clean_start_at_or_before(n_start)
                .ok_or(FastCutError::NoCleanStart)?;
            (k, video.split_at_or_after(n_end))
        }
        SnapPolicy::Inside => {
            let k = video
                .clean_start_at_or_after(n_start)
                .ok_or(FastCutError::NoCleanStart)?;
            (k, video.split_at_or_before(n_end))
        }
    };
    if c <= k {
        return Err(FastCutError::NothingLeftAfterSnap);
    }
    // At split points the decode index of a clean start equals its presentation rank; the cut is the rank run [k, c).
    let first_pts = video.pts_time(video.frame_by_rank(k).map_or(0, |f| f.decode_index));
    let end = video.frame_end(c - 1);
    let wanted_first = video.pts_time(first.decode_index);
    let wanted_end = video.frame_end(last.rank);
    Ok(FastCutPlan {
        requested: range,
        policy,
        wanted_first,
        wanted_end,
        video: VideoCut {
            first_packet: k,
            end_packet: c,
            first_pts,
            end,
        },
        start_delta: first_pts
            .checked_sub(wanted_first)
            .ok_or(TimeError::Overflow)?,
        end_delta: end.checked_sub(wanted_end).ok_or(TimeError::Overflow)?,
        lead_in_frames: n_start as i64 - k as i64,
        tail_frames: (c - 1) as i64 - last.rank as i64,
    })
}

/// The audio packets copied for a video cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioCut {
    /// Track id.
    pub id: String,
    /// First copied packet.
    pub first_packet: usize,
    /// One past the last copied packet (`== first_packet` when the track has nothing in the cut, e.g. it starts later).
    pub end_packet: usize,
    /// Start of the first copied packet; `None` when empty.
    pub first_pts: Option<Time>,
    /// End of the last copied packet; `None` when empty.
    pub end: Option<Time>,
    /// `first packet start − video cut start`: the silence at the start of this track in the cut (never negative; `None` when empty).
    pub start_gap: Option<Time>,
    /// `last packet end − video cut end`: positive = the audio runs past the end of the video (less than one packet), negative = it stops early.
    pub end_overshoot: Option<Time>,
}

impl AudioCut {
    /// True when the track contributes no packet to this cut.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.first_packet == self.end_packet
    }
}

/// Audio packets for `cut`: those whose start lies in `[cut.first_pts, cut.end)`.
#[must_use]
pub fn plan_audio_cut(audio: &AudioIndex, cut: &VideoCut) -> AudioCut {
    let (a, b) = audio.packets_starting_in(cut.first_pts, cut.end);
    if a == b {
        return AudioCut {
            id: audio.id().to_string(),
            first_packet: a,
            end_packet: a,
            first_pts: None,
            end: None,
            start_gap: None,
            end_overshoot: None,
        };
    }
    let first = audio.packet_start(a);
    let end = audio.packet_end(b - 1);
    AudioCut {
        id: audio.id().to_string(),
        first_packet: a,
        end_packet: b,
        first_pts: Some(first),
        end: Some(end),
        start_gap: first.checked_sub(cut.first_pts),
        end_overshoot: end.checked_sub(cut.end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{StreamShape, audio_packets, video_packets};
    use crate::time::TimeBase;

    fn tb() -> TimeBase {
        TimeBase::new(1, 15360).unwrap()
    }

    fn at(frame: i64) -> Time {
        Time::from_ticks(frame * 512, tb())
    }

    fn rng(a: i64, b: i64) -> TimeRange {
        TimeRange::new(at(a), at(b)).unwrap()
    }

    fn ix(s: &StreamShape) -> VideoIndex {
        VideoIndex::new(tb(), video_packets(s)).unwrap()
    }

    #[test]
    fn exact_when_the_range_starts_on_a_key_frame_and_ends_on_a_frame_boundary_without_b_frames() {
        let v = ix(&StreamShape::cfr(300));
        for policy in [SnapPolicy::Cover, SnapPolicy::Inside] {
            let p = plan_fast_cut(&v, rng(30, 90), policy).unwrap();
            assert!(p.is_exact(), "{policy:?}: {p:?}");
            assert_eq!((p.video.first_packet, p.video.end_packet), (30, 90));
            assert_eq!(p.start_delta, Time::ZERO);
            assert_eq!(p.end_delta, Time::ZERO);
            assert_eq!(p.video.frames(), 60);
            assert_eq!(p.video.duration(), at(60));
        }
    }

    #[test]
    fn cover_adds_lead_in_and_inside_loses_frames_when_the_start_is_between_key_frames() {
        let v = ix(&StreamShape::cfr(300));
        let cover = plan_fast_cut(&v, rng(45, 75), SnapPolicy::Cover).unwrap();
        assert_eq!(cover.video.first_packet, 30);
        assert_eq!(
            cover.lead_in_frames, 15,
            "15 extra frames before the selection"
        );
        assert_eq!(cover.start_delta, at(-15));
        assert_eq!(cover.tail_frames, 0);
        assert!(!cover.is_exact());
        let inside = plan_fast_cut(&v, rng(45, 75), SnapPolicy::Inside).unwrap();
        assert_eq!(inside.video.first_packet, 60);
        assert_eq!(
            inside.lead_in_frames, -15,
            "15 selected frames are missing at the start"
        );
        assert_eq!(inside.start_delta, at(15));
        assert_eq!(
            (inside.video.first_packet, inside.video.end_packet),
            (60, 75)
        );
    }

    #[test]
    fn a_start_inside_a_frame_maps_to_the_next_frame_by_the_exact_semantics() {
        let v = ix(&StreamShape::cfr(300));
        let r = TimeRange::new(
            at(30).checked_add(Time::from_ticks(1, tb())).unwrap(),
            at(60),
        )
        .unwrap();
        // wanted: first frame with PTS >= start = frame 31 (frame 30 is shown before the range)
        let p = plan_fast_cut(&v, r, SnapPolicy::Cover).unwrap();
        assert_eq!(p.wanted_first, at(31));
        assert_eq!(p.video.first_packet, 30);
        assert_eq!(p.lead_in_frames, 1);
    }

    #[test]
    fn b_frames_force_the_end_to_a_split_point_and_the_plan_says_by_how_much() {
        // closed GOP 30, 2 B-frames: split points at 0, 1, 4, 7, 10, ... (1 mod 3) and at the GOP boundaries
        let v = ix(&StreamShape {
            b_frames: 2,
            ..StreamShape::cfr(300)
        });
        assert!(
            v.is_split_point(1)
                && v.is_split_point(4)
                && !v.is_split_point(2)
                && !v.is_split_point(3)
        );
        let cover = plan_fast_cut(&v, rng(30, 75), SnapPolicy::Cover).unwrap();
        assert_eq!(
            cover.video.end_packet, 76,
            "75 is not a split point; the next one is 76"
        );
        assert_eq!(cover.tail_frames, 1);
        assert_eq!(cover.end_delta, at(1));
        let inside = plan_fast_cut(&v, rng(30, 75), SnapPolicy::Inside).unwrap();
        assert_eq!(inside.video.end_packet, 73);
        assert_eq!(inside.tail_frames, -2);
        assert_eq!(inside.end_delta, at(-2));
        // an end on a split point is exact
        let exact = plan_fast_cut(&v, rng(30, 76), SnapPolicy::Cover).unwrap();
        assert!(exact.is_exact(), "{exact:?}");
    }

    #[test]
    fn open_gop_has_no_clean_start_so_the_plan_refuses_instead_of_producing_a_broken_start() {
        let v = ix(&StreamShape {
            b_frames: 2,
            closed: false,
            ..StreamShape::cfr(300)
        });
        assert_eq!(v.clean_starts(), &[0]);
        // Inside: no clean start at or after frame 45
        assert_eq!(
            plan_fast_cut(&v, rng(45, 120), SnapPolicy::Inside).unwrap_err(),
            FastCutError::NoCleanStart
        );
        // Cover falls back to the only clean start (frame 0): a huge lead-in that the plan reports, never hides
        let p = plan_fast_cut(&v, rng(45, 120), SnapPolicy::Cover).unwrap();
        assert_eq!(p.video.first_packet, 0);
        assert_eq!(p.lead_in_frames, 45);
        assert!(!p.is_exact());
    }

    #[test]
    fn a_non_key_first_packet_gives_no_clean_start() {
        let mut pk = video_packets(&StreamShape::cfr(60));
        pk[0].key = false;
        pk[30].key = false;
        let v = VideoIndex::new(tb(), pk).unwrap();
        assert_eq!(v.clean_starts().len(), 0);
        assert_eq!(
            plan_fast_cut(&v, rng(10, 20), SnapPolicy::Cover).unwrap_err(),
            FastCutError::NoCleanStart
        );
    }

    #[test]
    fn ranges_without_frames_and_beyond_the_media_are_reported() {
        let v = ix(&StreamShape::cfr(100));
        // inside the gap between two frames
        let r = TimeRange::new(
            at(10).checked_add(Time::from_ticks(1, tb())).unwrap(),
            at(11),
        )
        .unwrap();
        assert_eq!(
            plan_fast_cut(&v, r, SnapPolicy::Cover).unwrap_err(),
            FastCutError::NoFrameInRange
        );
        // after the end
        assert_eq!(
            plan_fast_cut(&v, rng(200, 300), SnapPolicy::Cover).unwrap_err(),
            FastCutError::NoFrameInRange
        );
        // end beyond the media: the cut ends at the last frame
        let p = plan_fast_cut(&v, rng(60, 500), SnapPolicy::Cover).unwrap();
        assert_eq!(p.video.end_packet, 100);
        assert_eq!(p.video.end, at(100));
        assert!(p.is_exact());
    }

    #[test]
    fn non_zero_and_negative_starts() {
        let s = StreamShape {
            start_pts: -1024,
            ..StreamShape::cfr(120)
        };
        let v = ix(&s);
        let r = TimeRange::new(
            Time::from_ticks(-1024, tb()),
            Time::from_ticks(-1024 + 30 * 512, tb()),
        )
        .unwrap();
        let p = plan_fast_cut(&v, r, SnapPolicy::Cover).unwrap();
        assert!(p.is_exact());
        assert!(p.video.first_pts.is_negative());
        // a 400 ms video offset: a range starting at 0 is before the first frame; the wanted span starts at the first frame
        let s = StreamShape {
            start_pts: 6144,
            ..StreamShape::cfr(120)
        };
        let v = ix(&s);
        let r = TimeRange::new(Time::ZERO, Time::from_ticks(6144 + 30 * 512, tb())).unwrap();
        let p = plan_fast_cut(&v, r, SnapPolicy::Cover).unwrap();
        assert_eq!(p.wanted_first, Time::from_ticks(6144, tb()));
        assert!(p.is_exact());
    }

    #[test]
    fn vfr_selection_follows_pts_not_a_nominal_rate() {
        // frames at 0,512,...,(9*512), a stall (10 periods), then frames again; key frames at 0 and at the first frame after the stall
        let mut pk = Vec::new();
        let mut t = 0i64;
        for i in 0..30 {
            if i == 10 {
                t += 5120;
            }
            pk.push(crate::index::PacketEntry {
                pts: Some(t),
                dts: Some(t),
                duration: 512,
                key: i == 0 || i == 10,
            });
            t += 512;
        }
        let v = VideoIndex::new(tb(), pk).unwrap();
        // a range inside the stall holds no frame
        let r = TimeRange::new(
            Time::from_ticks(9 * 512 + 600, tb()),
            Time::from_ticks(9 * 512 + 5000, tb()),
        )
        .unwrap();
        assert_eq!(
            plan_fast_cut(&v, r, SnapPolicy::Cover).unwrap_err(),
            FastCutError::NoFrameInRange
        );
        // a range covering the stall and the second part: frame 9 holds the stall (it stays on screen until the next PTS)
        let r = TimeRange::new(
            Time::from_ticks(9 * 512, tb()),
            Time::from_ticks(10 * 512 + 5120 + 5 * 512, tb()),
        )
        .unwrap();
        let p = plan_fast_cut(&v, r, SnapPolicy::Cover).unwrap();
        assert_eq!(p.video.first_packet, 0);
        assert_eq!(p.lead_in_frames, 9);
        assert_eq!(
            p.video.end_packet, 15,
            "frames 0..=14 have PTS before the range end; frame 15 starts exactly at it"
        );
    }

    /// Invariants of every plan, for many ranges, shapes and both policies.
    #[test]
    fn plans_are_contiguous_clean_and_cover_or_stay_inside() {
        let shapes = [
            StreamShape::cfr(400),
            StreamShape {
                b_frames: 2,
                ..StreamShape::cfr(400)
            },
            StreamShape {
                b_frames: 3,
                gop: 60,
                ..StreamShape::cfr(400)
            },
            StreamShape {
                b_frames: 1,
                gop: 6,
                ..StreamShape::cfr(400)
            },
            StreamShape {
                b_frames: 2,
                gop: 90,
                start_pts: 3000,
                ..StreamShape::cfr(400)
            },
            StreamShape {
                gop: 100_000,
                ..StreamShape::cfr(400)
            },
        ];
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next = move |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        for s in shapes {
            let v = ix(&s);
            for _ in 0..300 {
                let a = next(380) as i64;
                let b = a + 1 + next(60) as i64;
                let off = next(512) as i64;
                let start = Time::from_ticks(s.start_pts + a * 512 + off, tb());
                let end = Time::from_ticks(s.start_pts + b * 512 + next(512) as i64, tb());
                let Ok(range) = TimeRange::new(start, end) else {
                    continue;
                };
                for policy in [SnapPolicy::Cover, SnapPolicy::Inside] {
                    match plan_fast_cut(&v, range, policy) {
                        Ok(p) => {
                            let (k, c) = (p.video.first_packet, p.video.end_packet);
                            assert!(v.is_clean_start(k), "{s:?} {range:?} {policy:?}");
                            assert!(v.is_split_point(c));
                            assert!(c > k);
                            // contiguous ranks k..c
                            let mut ranks: Vec<usize> = (k..c).map(|i| v.rank_of(i)).collect();
                            ranks.sort_unstable();
                            assert_eq!(ranks, (k..c).collect::<Vec<_>>());
                            match policy {
                                SnapPolicy::Cover => {
                                    assert!(p.lead_in_frames >= 0 && p.tail_frames >= 0, "{p:?}")
                                }
                                SnapPolicy::Inside => {
                                    assert!(p.lead_in_frames <= 0 && p.tail_frames <= 0, "{p:?}")
                                }
                            }
                            assert_eq!(
                                p.is_exact(),
                                p.start_delta == Time::ZERO && p.end_delta == Time::ZERO
                            );
                        }
                        Err(
                            FastCutError::NoCleanStart
                            | FastCutError::NothingLeftAfterSnap
                            | FastCutError::NoFrameInRange,
                        ) => {}
                        Err(e) => panic!("{e}"),
                    }
                }
            }
        }
    }

    #[test]
    fn audio_cut_copies_packets_that_start_inside_and_reports_gap_and_overshoot() {
        let rate = TimeBase::new(1, 48_000).unwrap();
        let v = ix(&StreamShape::cfr(900)); // 30 s
        let a = AudioIndex::new("id:2", rate, audio_packets(0, 1024, 1400), None, None).unwrap();
        let p = plan_fast_cut(&v, rng(30, 90), SnapPolicy::Cover).unwrap(); // 1 s .. 3 s
        let ac = plan_audio_cut(&a, &p.video);
        assert!(!ac.is_empty());
        // video cut = [1 s, 3 s) = ticks [48000, 144000); packets of 1024 samples: the first starting at or after 48000 is #47 (48128),
        // the last starting before 144000 is #140 (143360, ends at 144384)
        assert_eq!((ac.first_packet, ac.end_packet), (47, 141));
        assert_eq!(ac.first_pts, Some(Time::from_ticks(47 * 1024, rate)));
        assert_eq!(
            ac.start_gap,
            Some(Time::from_ticks(128, rate)),
            "silence at the start: 128 samples = 2.7 ms, under one packet"
        );
        assert_eq!(
            ac.end_overshoot,
            Some(Time::from_ticks(384, rate)),
            "the audio runs 384 samples past the video end, under one packet"
        );
    }

    #[test]
    fn audio_offsets_0_500_1500_ms_keep_their_place_and_a_late_track_is_empty_in_an_early_cut() {
        let rate = TimeBase::new(1, 48_000).unwrap();
        let v = ix(&StreamShape::cfr(900));
        let early = plan_fast_cut(&v, rng(0, 30), SnapPolicy::Cover).unwrap(); // [0, 1 s)
        for (ms, expect_empty) in [(0i64, false), (500, false), (1500, true)] {
            let a =
                AudioIndex::new("t", rate, audio_packets(ms * 48, 1024, 1300), None, None).unwrap();
            let ac = plan_audio_cut(&a, &early.video);
            assert_eq!(ac.is_empty(), expect_empty, "offset {ms} ms");
            if !expect_empty {
                // the first copied packet starts exactly where the track starts (offset preserved relative to the video cut start)
                assert_eq!(ac.first_pts, Some(Time::from_millis(ms)));
                assert_eq!(ac.start_gap, Some(Time::from_millis(ms)));
            }
        }
        // a later cut that contains the 1.5 s offset: the track appears with its gap measured from the cut start
        let later = plan_fast_cut(&v, rng(30, 90), SnapPolicy::Cover).unwrap(); // [1 s, 3 s)
        let a =
            AudioIndex::new("t", rate, audio_packets(1500 * 48, 1024, 1300), None, None).unwrap();
        let ac = plan_audio_cut(&a, &later.video);
        assert_eq!(ac.first_pts, Some(Time::from_millis(1500)));
        assert_eq!(ac.start_gap, Some(Time::from_millis(500)));
    }
}
