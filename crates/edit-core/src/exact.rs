//! Planning an EXACT save (re-encoding), to the frame (Task 014, Phase 04-B).
//!
//! The selection is turned into whole frames with the same frame semantics as the fast cut ([`crate::fastcut`]): a range `[start, end)` contains the
//! frames whose PTS lies in it. The first frame is the first one at or after `start`, the last one is the last one before `end`; the picture span
//! of a segment is `[PTS of the first frame, end of the last frame)`. There is no "exact between two frames": a selection that does not fall on frame
//! boundaries is rounded to frames and the difference (never more than one frame at each boundary) is part of the plan and is shown to the user.
//!
//! The audio of a segment is cut to the SAME span as its picture, on the source clock (so the start offsets of the tracks are kept and every track of
//! a segment has the same length), and tracks that lie outside the span give silence of the span's length at the join. Pure arithmetic, no media.

use crate::edl::{Document, RangeId, SaveMode};
use crate::index::{FrameRef, VideoIndex};
use crate::range::TimeRange;
use crate::time::{Rounding, Time, TimeBase};

/// Why an exact save cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExactBlocker {
    /// Nothing is selected.
    NoRanges,
    /// No frame of the video lies inside the range (it is shorter than one frame period or outside the picture).
    NoFrameInRange {
        /// The range.
        id: RangeId,
    },
    /// The document refers to an audio track that the source does not have.
    TrackMissingInSource {
        /// Track id.
        track: String,
    },
    /// A time does not fit the exact arithmetic.
    Arithmetic {
        /// The range.
        id: RangeId,
    },
}

impl std::fmt::Display for ExactBlocker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExactBlocker::NoRanges => f.write_str("no range is selected"),
            ExactBlocker::NoFrameInRange { id } => {
                write!(f, "range #{} contains no video frame", id.0)
            }
            ExactBlocker::TrackMissingInSource { track } => {
                write!(f, "audio track {track} is not in the source file")
            }
            ExactBlocker::Arithmetic { id } => {
                write!(
                    f,
                    "range #{}: the time does not fit the exact arithmetic",
                    id.0
                )
            }
        }
    }
}

/// One audio track of the result.
#[derive(Debug, Clone, PartialEq)]
pub struct ExactTrack {
    /// Stable track id.
    pub id: String,
    /// Linear gain baked into the result (1.0 = unchanged). Only a track with `bake_gain` has another value.
    pub gain: f32,
}

/// One range of one output file.
#[derive(Debug, Clone, PartialEq)]
pub struct ExactSegment {
    /// The range it comes from.
    pub range_id: RangeId,
    /// What the user selected.
    pub requested: TimeRange,
    /// First frame of the segment.
    pub first_frame: FrameRef,
    /// Last frame of the segment.
    pub last_frame: FrameRef,
    /// Number of frames.
    pub frames: usize,
    /// PTS of the first frame (start of the picture span).
    pub start: Time,
    /// End of the last frame (end of the picture span).
    pub end: Time,
    /// Start of the picture span in ticks of the video time base.
    pub start_ticks: i64,
    /// End of the picture span in ticks of the video time base.
    pub end_ticks: i64,
    /// Where the segment starts in the output file.
    pub out_start: Time,
    /// `start − requested.start` (>= 0): selected time before the first frame that is not covered by a frame.
    pub start_delta: Time,
    /// `end − requested.end`: positive = the last frame extends beyond the selection (by less than a frame), negative = the selection is not covered up to its end.
    pub end_delta: Time,
}

impl ExactSegment {
    /// Duration of the picture span.
    #[must_use]
    pub fn duration(&self) -> Time {
        self.end.checked_sub(self.start).unwrap_or(Time::ZERO)
    }

    /// True when the selection falls exactly on frame boundaries (no difference at either end).
    #[must_use]
    pub fn is_frame_exact(&self) -> bool {
        self.start_delta == Time::ZERO && self.end_delta == Time::ZERO
    }
}

/// One output file of an exact save.
#[derive(Debug, Clone, PartialEq)]
pub struct ExactFilePlan {
    /// Position among the files (0-based).
    pub index: usize,
    /// Number of files of the save.
    pub of: usize,
    /// Segments in chronological order.
    pub segments: Vec<ExactSegment>,
    /// Duration of the file (sum of the picture spans).
    pub duration: Time,
}

/// The plan of an exact save.
#[derive(Debug, Clone, PartialEq)]
pub struct ExactSavePlan {
    /// Output files.
    pub files: Vec<ExactFilePlan>,
    /// Audio tracks written, in source order.
    pub tracks: Vec<ExactTrack>,
    /// Time base of the video stream.
    pub video_base: TimeBase,
    /// True when every boundary of every segment is on a frame boundary of the selection.
    pub frame_exact: bool,
}

impl ExactSavePlan {
    /// All segments of all files.
    pub fn segments(&self) -> impl Iterator<Item = &ExactSegment> {
        self.files.iter().flat_map(|f| f.segments.iter())
    }
}

fn plan_segment(
    video: &VideoIndex,
    id: RangeId,
    requested: TimeRange,
    out_start: Time,
) -> Result<ExactSegment, ExactBlocker> {
    let err = |_| ExactBlocker::Arithmetic { id };
    let first = video
        .first_at_or_after(requested.start())
        .ok_or(ExactBlocker::NoFrameInRange { id })?;
    let last = video
        .last_before(requested.end())
        .ok_or(ExactBlocker::NoFrameInRange { id })?;
    if last.rank < first.rank {
        return Err(ExactBlocker::NoFrameInRange { id });
    }
    let base = video.base();
    let start = Time::from_ticks(first.pts, base);
    let end = video.frame_end(last.rank);
    let start_delta = start
        .checked_sub(requested.start())
        .ok_or(ExactBlocker::Arithmetic { id })?;
    let end_delta = end
        .checked_sub(requested.end())
        .ok_or(ExactBlocker::Arithmetic { id })?;
    let end_ticks = end.to_ticks(base, Rounding::Ceil).map_err(err)?;
    Ok(ExactSegment {
        range_id: id,
        requested,
        first_frame: first,
        last_frame: last,
        frames: last.rank - first.rank + 1,
        start,
        end,
        start_ticks: first.pts,
        end_ticks,
        out_start,
        start_delta,
        end_delta,
    })
}

/// Plans the exact save of `doc` on `video`. `audio_ids` are the ids of the source's audio tracks in source order.
pub fn plan_exact_save(
    doc: &Document,
    video: &VideoIndex,
    audio_ids: &[String],
) -> Result<ExactSavePlan, Vec<ExactBlocker>> {
    let mut blockers = Vec::new();
    if doc.is_empty() {
        blockers.push(ExactBlocker::NoRanges);
    }
    let mut tracks: Vec<(usize, ExactTrack)> = Vec::new();
    for t in doc.tracks().iter().filter(|t| t.include_in_output) {
        match audio_ids.iter().position(|a| *a == t.id) {
            Some(pos) => tracks.push((
                pos,
                ExactTrack {
                    id: t.id.clone(),
                    gain: if t.bake_gain { t.preview_gain } else { 1.0 },
                },
            )),
            None => blockers.push(ExactBlocker::TrackMissingInSource {
                track: t.id.clone(),
            }),
        }
    }
    tracks.sort_by_key(|(p, _)| *p);
    let tracks: Vec<ExactTrack> = tracks.into_iter().map(|(_, t)| t).collect();

    let ranges: Vec<_> = doc.ranges().to_vec();
    let mut files: Vec<ExactFilePlan> = Vec::new();
    match doc.mode() {
        SaveMode::Joined => {
            let mut segs = Vec::new();
            let mut at = Time::ZERO;
            for e in &ranges {
                match plan_segment(video, e.id, e.range, at) {
                    Ok(s) => {
                        at = at.checked_add(s.duration()).unwrap_or(at);
                        segs.push(s);
                    }
                    Err(b) => blockers.push(b),
                }
            }
            if !segs.is_empty() {
                files.push(ExactFilePlan {
                    index: 0,
                    of: 1,
                    segments: segs,
                    duration: at,
                });
            }
        }
        SaveMode::Separate => {
            for (i, e) in ranges.iter().enumerate() {
                match plan_segment(video, e.id, e.range, Time::ZERO) {
                    Ok(s) => files.push(ExactFilePlan {
                        index: i,
                        of: ranges.len(),
                        duration: s.duration(),
                        segments: vec![s],
                    }),
                    Err(b) => blockers.push(b),
                }
            }
        }
    }
    if !blockers.is_empty() {
        return Err(blockers);
    }
    let frame_exact = files
        .iter()
        .flat_map(|f| f.segments.iter())
        .all(ExactSegment::is_frame_exact);
    Ok(ExactSavePlan {
        files,
        tracks,
        video_base: video.base(),
        frame_exact,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edl::SourceRef;
    use crate::index::VideoIndex;
    use crate::testkit::{StreamShape, video_packets};

    fn ms(v: i64) -> Time {
        Time::from_millis(v)
    }

    fn video(shape: &StreamShape) -> VideoIndex {
        VideoIndex::new(TimeBase::new(1, 15360).unwrap(), video_packets(shape)).unwrap()
    }

    fn doc(v: &VideoIndex, tracks: &[&str]) -> Document {
        Document::new(
            SourceRef {
                identity: "fp2-x".into(),
                size: 1,
                start: v.first_pts(),
                end: v.end_time(),
            },
            tracks.iter().map(|s| (*s).to_string()),
        )
    }

    fn ids(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn five_minute_film_joined_two_minutes_and_separate_two_times_one_minute() {
        let v = video(&StreamShape::cfr(5 * 60 * 30));
        let mut d = doc(&v, &["a", "b"]);
        d.add(ms(0), ms(60_000)).unwrap();
        d.add(ms(240_000), ms(300_000)).unwrap();
        let p = plan_exact_save(&d, &v, &ids(&["a", "b"])).unwrap();
        assert_eq!(p.files.len(), 1);
        assert_eq!(p.files[0].segments.len(), 2);
        assert_eq!(p.files[0].duration, ms(120_000));
        assert_eq!(p.files[0].segments[0].frames, 1800);
        assert_eq!(p.files[0].segments[1].frames, 1800);
        assert_eq!(p.files[0].segments[1].out_start, ms(60_000));
        assert!(p.frame_exact);
        assert_eq!(p.tracks.len(), 2);
        d.set_mode(SaveMode::Separate);
        let p = plan_exact_save(&d, &v, &ids(&["a", "b"])).unwrap();
        assert_eq!(p.files.len(), 2);
        assert!(
            p.files
                .iter()
                .all(|f| f.duration == ms(60_000) && f.of == 2)
        );
        assert!(
            p.files
                .iter()
                .all(|f| f.segments[0].out_start == Time::ZERO)
        );
    }

    #[test]
    fn a_start_between_frames_is_rounded_to_the_next_frame_and_the_difference_is_in_the_plan() {
        let v = video(&StreamShape::cfr(300));
        let mut d = doc(&v, &[]);
        // frame period 1/30 s = 33.333 ms; 1010 ms lies between frame 30 (1000 ms) and 31 (1033.333 ms); 2010 ms between 60 and 61
        d.add(ms(1_010), ms(2_010)).unwrap();
        let p = plan_exact_save(&d, &v, &[]).unwrap();
        let s = &p.files[0].segments[0];
        assert_eq!(s.start, Time::new(31, 30).unwrap());
        assert_eq!(s.first_frame.rank, 31);
        assert_eq!(s.last_frame.rank, 60);
        assert!(s.start_delta > Time::ZERO && s.start_delta < Time::new(1, 30).unwrap());
        assert!(s.end_delta > Time::ZERO && s.end_delta < Time::new(1, 30).unwrap());
        assert!(!s.is_frame_exact());
        assert!(!p.frame_exact);
        assert_eq!(s.frames, 30);
    }

    #[test]
    fn a_range_shorter_than_one_frame_without_a_frame_in_it_is_a_blocker() {
        let v = video(&StreamShape::cfr(300));
        let mut d = doc(&v, &[]);
        d.add(ms(1_001), ms(1_020)).unwrap();
        let e = plan_exact_save(&d, &v, &[]).unwrap_err();
        assert!(matches!(e[0], ExactBlocker::NoFrameInRange { .. }));
        let mut d = doc(&v, &[]);
        d.add(ms(1_000), ms(1_020)).unwrap();
        let p = plan_exact_save(&d, &v, &[]).unwrap();
        assert_eq!(p.files[0].segments[0].frames, 1, "a one-frame range works");
    }

    #[test]
    fn range_ending_at_the_end_of_the_film_and_b_frames_and_nonzero_start() {
        let shape = StreamShape {
            frames: 900,
            start_pts: 15360 * 3 / 2,
            dur: 512,
            b_frames: 2,
            gop: 60,
            closed: false,
        };
        let v = video(&shape);
        let mut d = doc(&v, &[]);
        d.add(v.end_time().checked_sub(ms(2_000)).unwrap(), v.end_time())
            .unwrap();
        let p = plan_exact_save(&d, &v, &[]).unwrap();
        let s = &p.files[0].segments[0];
        assert_eq!(s.end, v.end_time());
        assert_eq!(s.frames, 60);
        assert!(s.start >= v.first_pts());
        // the start is on the source clock, not reset to zero
        assert!(s.start_ticks > shape.start_pts);
    }

    #[test]
    fn track_settings_are_carried_and_unknown_tracks_block() {
        let v = video(&StreamShape::cfr(300));
        let mut d = doc(&v, &["a", "b", "c"]);
        d.add(ms(0), ms(2_000)).unwrap();
        d.set_include_in_output("b", false).unwrap();
        d.set_preview_gain("c", 0.5).unwrap();
        d.set_bake_gain("c", true).unwrap();
        let p = plan_exact_save(&d, &v, &ids(&["a", "b", "c"])).unwrap();
        assert_eq!(p.tracks.len(), 2, "b is excluded");
        assert_eq!(p.tracks[0].id, "a");
        assert!((p.tracks[0].gain - 1.0).abs() < 1e-6);
        assert!((p.tracks[1].gain - 0.5).abs() < 1e-6, "baked gain");
        let e = plan_exact_save(&d, &v, &ids(&["a", "b"])).unwrap_err();
        assert!(
            e.iter()
                .any(|b| matches!(b, ExactBlocker::TrackMissingInSource { track } if track == "c"))
        );
        let d0 = doc(&v, &[]);
        assert_eq!(
            plan_exact_save(&d0, &v, &[]).unwrap_err(),
            vec![ExactBlocker::NoRanges]
        );
    }

    #[test]
    fn preview_mute_does_not_remove_a_track_but_a_baked_gain_is_carried_only_when_asked() {
        let v = video(&StreamShape::cfr(300));
        let mut d = doc(&v, &["a"]);
        d.add(ms(0), ms(1_000)).unwrap();
        d.set_preview_muted("a", true).unwrap();
        d.set_preview_gain("a", 0.25).unwrap();
        let p = plan_exact_save(&d, &v, &ids(&["a"])).unwrap();
        assert_eq!(p.tracks.len(), 1);
        assert!(
            (p.tracks[0].gain - 1.0).abs() < 1e-6,
            "preview gain is not baked without bake_gain"
        );
    }
}
