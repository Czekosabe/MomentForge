//! From an edit [`Document`] and the facts of the source file to a **fast-save plan**: for every output file, which video and audio packets are copied,
//! where they land, and — stated, never hidden — how far each boundary is from the selection.
//!
//! The plan refuses (with a list of [`Blocker`]s) whenever a fast save would be wrong or ambiguous: no range, an included audio track whose placement is
//! unknown (never replaced by zero), a baked gain (needs re-encoding), a range that has no clean start (open GOP), a track that is not in the source.
//! A plan with inexact boundaries is a valid plan, but [`FastSavePlan::exact`] is `false` and the caller must show the differences and obtain the
//! user's acceptance before writing.

use crate::edl::{Document, RangeId, SaveMode};
use crate::fastcut::{
    AudioCut, FastCutError, FastCutPlan, SnapPolicy, plan_audio_cut, plan_fast_cut,
};
use crate::index::{AudioIndex, StartOffset, VideoIndex};
use crate::time::Time;

/// The packet-level facts of a source file (from a demuxer scan, no decoding).
#[derive(Debug, Clone)]
pub struct SourceFacts {
    /// Video stream.
    pub video: VideoIndex,
    /// Audio tracks that could be indexed.
    pub audio: Vec<AudioIndex>,
    /// Audio tracks that exist but could not be indexed (id, reason): their placement is unknown.
    pub unindexed: Vec<(String, &'static str)>,
}

/// Why a fast save cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocker {
    /// Nothing is selected.
    NoRanges,
    /// An included audio track whose start relative to the video is unknown.
    UnknownAudioOffset {
        /// Track id.
        track: String,
        /// Reason.
        why: &'static str,
    },
    /// An included track has a baked gain: that needs re-encoding of the track, so a stream copy would not match the user's setting.
    BakedGain {
        /// Track id.
        track: String,
    },
    /// The document refers to a track the source does not have.
    TrackMissingInSource {
        /// Track id.
        track: String,
    },
    /// One range cannot be cut without re-encoding.
    Range {
        /// The range.
        id: RangeId,
        /// Why.
        error: FastCutError,
    },
}

impl std::fmt::Display for Blocker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Blocker::NoRanges => f.write_str("no range is selected"),
            Blocker::UnknownAudioOffset { track, why } => write!(
                f,
                "the position of audio track {track} against the video is unknown ({why})"
            ),
            Blocker::BakedGain { track } => write!(
                f,
                "track {track}: applying the gain to the saved file needs re-encoding (exact save)"
            ),
            Blocker::TrackMissingInSource { track } => {
                write!(f, "audio track {track} is not in the source file")
            }
            Blocker::Range { id, error } => write!(f, "range #{}: {error}", id.0),
        }
    }
}

/// Something worth telling the user about a segment that does not block the save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// The track has a hole or an overlap inside the copied span (copied as it is).
    AudioDiscontinuity {
        /// Track id.
        track: String,
        /// Where the previous packet ends.
        at: Time,
        /// Hole (positive) or overlap (negative).
        length: Time,
    },
    /// The track has no packet in this segment (for instance it starts later).
    AudioEmpty {
        /// Track id.
        track: String,
    },
}

/// One range of one output file.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentPlan {
    /// The range it comes from.
    pub range_id: RangeId,
    /// Video cut and its difference from the selection.
    pub cut: FastCutPlan,
    /// Audio of every included track.
    pub audio: Vec<AudioCut>,
    /// Where the first frame of the segment lands in the output file.
    pub out_start: Time,
    /// Notes.
    pub notes: Vec<Note>,
}

/// One output file.
#[derive(Debug, Clone, PartialEq)]
pub struct FilePlan {
    /// Position among the files (0-based) and their number.
    pub index: usize,
    /// Number of files of the save.
    pub of: usize,
    /// Segments in chronological order.
    pub segments: Vec<SegmentPlan>,
    /// Video duration of the file (sum of the real cuts).
    pub video_duration: Time,
}

/// The plan of a fast save.
#[derive(Debug, Clone, PartialEq)]
pub struct FastSavePlan {
    /// Output files.
    pub files: Vec<FilePlan>,
    /// Ids of the audio tracks written, in source order.
    pub tracks: Vec<String>,
    /// True when every boundary of every segment equals the selection (no frame added, none missing).
    pub exact: bool,
    /// Snap direction used.
    pub policy: SnapPolicy,
}

impl FastSavePlan {
    /// All segments of all files.
    pub fn segments(&self) -> impl Iterator<Item = &SegmentPlan> {
        self.files.iter().flat_map(|f| f.segments.iter())
    }
}

/// Plans a fast save of `doc` on `facts`.
pub fn plan_fast_save(
    doc: &Document,
    facts: &SourceFacts,
    policy: SnapPolicy,
) -> Result<FastSavePlan, Vec<Blocker>> {
    let mut blockers = Vec::new();
    if doc.is_empty() {
        blockers.push(Blocker::NoRanges);
    }
    let video_first = facts.video.first_pts();
    // tracks written: the document's included tracks
    let mut tracks: Vec<&AudioIndex> = Vec::new();
    for t in doc.tracks().iter().filter(|t| t.include_in_output) {
        if t.bake_gain {
            blockers.push(Blocker::BakedGain {
                track: t.id.clone(),
            });
        }
        if let Some(a) = facts.audio.iter().find(|a| a.id() == t.id) {
            match a.timing(2).offset_vs_video(video_first) {
                StartOffset::Known(_) => tracks.push(a),
                StartOffset::Unknown(why) => blockers.push(Blocker::UnknownAudioOffset {
                    track: t.id.clone(),
                    why,
                }),
            }
        } else if let Some((_, why)) = facts.unindexed.iter().find(|(id, _)| *id == t.id) {
            blockers.push(Blocker::UnknownAudioOffset {
                track: t.id.clone(),
                why,
            });
        } else {
            blockers.push(Blocker::TrackMissingInSource {
                track: t.id.clone(),
            });
        }
    }
    // order the written tracks like the source
    tracks.sort_by_key(|a| facts.audio.iter().position(|x| x.id() == a.id()));

    let mut cuts = Vec::new();
    for e in doc.ranges() {
        match plan_fast_cut(&facts.video, e.range, policy) {
            Ok(p) => cuts.push((e.id, p)),
            Err(error) => blockers.push(Blocker::Range { id: e.id, error }),
        }
    }
    if !blockers.is_empty() {
        return Err(blockers);
    }

    let build_segment = |id: RangeId, cut: FastCutPlan, out_start: Time| -> SegmentPlan {
        let mut notes = Vec::new();
        let audio: Vec<AudioCut> = tracks
            .iter()
            .map(|a| {
                let ac = plan_audio_cut(a, &cut.video);
                if ac.is_empty() {
                    notes.push(Note::AudioEmpty {
                        track: a.id().to_string(),
                    });
                } else if let (Some(f), Some(e)) = (ac.first_pts, ac.end) {
                    for d in a.timing(2).discontinuities {
                        if d.at >= f && d.at <= e {
                            notes.push(Note::AudioDiscontinuity {
                                track: a.id().to_string(),
                                at: d.at,
                                length: d.length,
                            });
                        }
                    }
                }
                ac
            })
            .collect();
        SegmentPlan {
            range_id: id,
            cut,
            audio,
            out_start,
            notes,
        }
    };

    let exact = cuts.iter().all(|(_, c)| c.is_exact());
    let files = match doc.mode() {
        SaveMode::Joined => {
            let mut at = Time::ZERO;
            let mut segs = Vec::new();
            for (id, cut) in cuts {
                let d = cut.video.duration();
                segs.push(build_segment(id, cut, at));
                at = at.checked_add(d).unwrap_or(at);
            }
            vec![FilePlan {
                index: 0,
                of: 1,
                segments: segs,
                video_duration: at,
            }]
        }
        SaveMode::Separate => {
            let n = cuts.len();
            cuts.into_iter()
                .enumerate()
                .map(|(i, (id, cut))| {
                    let d = cut.video.duration();
                    FilePlan {
                        index: i,
                        of: n,
                        segments: vec![build_segment(id, cut, Time::ZERO)],
                        video_duration: d,
                    }
                })
                .collect()
        }
    };
    Ok(FastSavePlan {
        files,
        tracks: tracks.iter().map(|a| a.id().to_string()).collect(),
        exact,
        policy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edl::SourceRef;
    use crate::index::AudioIndex;
    use crate::testkit::{StreamShape, audio_packets, video_packets};
    use crate::time::TimeBase;

    fn tb() -> TimeBase {
        TimeBase::new(1, 15360).unwrap()
    }

    fn ms(v: i64) -> Time {
        Time::from_millis(v)
    }

    /// 5 minutes, 30 fps, GOP 30 (1 s), no B-frames; three audio tracks starting at 0, 500 and 1500 ms.
    fn facts(shape: StreamShape) -> SourceFacts {
        let rate = TimeBase::new(1, 48_000).unwrap();
        let n = 5 * 60 * 48_000 / 1024 + 10;
        SourceFacts {
            video: VideoIndex::new(tb(), video_packets(&shape)).unwrap(),
            audio: [("id:2", 0i64), ("id:3", 500), ("id:4", 1500)]
                .iter()
                .map(|(id, off)| {
                    AudioIndex::new(*id, rate, audio_packets(off * 48, 1024, n), None, None)
                        .unwrap()
                })
                .collect(),
            unindexed: vec![],
        }
    }

    fn five_minutes() -> StreamShape {
        StreamShape::cfr(5 * 60 * 30)
    }

    fn document(f: &SourceFacts) -> Document {
        Document::new(
            SourceRef {
                identity: "fp2-x".into(),
                size: 1,
                start: f.video.first_pts(),
                end: f.video.end_time(),
            },
            f.audio.iter().map(|a| a.id().to_string()),
        )
    }

    #[test]
    fn five_minute_film_two_ranges_joined_and_separate() {
        let f = facts(five_minutes());
        let mut d = document(&f);
        d.add(ms(0), ms(60_000)).unwrap();
        d.add(ms(240_000), ms(300_000)).unwrap();
        // joined: one 2-minute file
        let p = plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap();
        assert!(
            p.exact,
            "both ranges start on a key frame and end on a frame boundary"
        );
        assert_eq!(p.files.len(), 1);
        assert_eq!(p.files[0].segments.len(), 2);
        assert_eq!(
            p.files[0].segments[1].out_start,
            ms(60_000),
            "the second segment follows the first"
        );
        assert_eq!(p.files[0].video_duration, ms(120_000));
        assert_eq!(p.tracks, vec!["id:2", "id:3", "id:4"]);
        // separate: two one-minute files, each starting at 0
        d.set_mode(SaveMode::Separate);
        let p = plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap();
        assert_eq!(p.files.len(), 2);
        assert!(p.files.iter().all(|x| x.video_duration == ms(60_000)
            && x.segments.len() == 1
            && x.segments[0].out_start == Time::ZERO));
        assert_eq!(
            (p.files[0].index, p.files[0].of, p.files[1].index),
            (0, 2, 1)
        );
    }

    #[test]
    fn audio_offsets_survive_into_the_plan_and_a_late_track_is_noted_empty() {
        let f = facts(five_minutes());
        let mut d = document(&f);
        d.add(ms(0), ms(1000)).unwrap();
        let p = plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap();
        let seg = &p.files[0].segments[0];
        assert!(!seg.audio[0].is_empty() && !seg.audio[1].is_empty());
        assert!(
            seg.audio[2].is_empty(),
            "the 1500 ms track has nothing in [0, 1 s)"
        );
        assert_eq!(seg.audio[1].first_pts, Some(ms(500)));
        assert!(
            seg.notes
                .iter()
                .any(|n| matches!(n, Note::AudioEmpty { track } if track == "id:4"))
        );
    }

    #[test]
    fn inexact_boundaries_are_flagged_with_the_difference() {
        let f = facts(five_minutes());
        let mut d = document(&f);
        d.add(ms(1500), ms(4500)).unwrap(); // starts between key frames
        let p = plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap();
        assert!(!p.exact);
        let c = &p.files[0].segments[0].cut;
        assert_eq!(c.lead_in_frames, 15);
        assert_eq!(c.start_delta, ms(-500));
        let p = plan_fast_save(&d, &f, SnapPolicy::Inside).unwrap();
        assert!(!p.exact);
        assert_eq!(p.files[0].segments[0].cut.lead_in_frames, -15);
    }

    #[test]
    fn blockers_are_explicit_and_complete() {
        let f = facts(five_minutes());
        let d = document(&f);
        assert_eq!(
            plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap_err(),
            vec![Blocker::NoRanges]
        );
        let mut d = document(&f);
        d.add(ms(0), ms(1000)).unwrap();
        d.set_bake_gain("id:3", true).unwrap();
        let e = plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap_err();
        assert_eq!(
            e,
            vec![Blocker::BakedGain {
                track: "id:3".into()
            }]
        );
        // excluding the baked track removes the blocker: the exclusion is permanent, the gain no longer matters
        d.set_include_in_output("id:3", false).unwrap();
        let p = plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap();
        assert_eq!(p.tracks, vec!["id:2", "id:4"]);
        // preview mute is NOT exclusion
        let mut d = document(&f);
        d.add(ms(0), ms(1000)).unwrap();
        d.set_preview_muted("id:2", true).unwrap();
        assert_eq!(
            plan_fast_save(&d, &f, SnapPolicy::Cover)
                .unwrap()
                .tracks
                .len(),
            3
        );
        // unknown / unindexed offset blocks; zero is never substituted
        let mut f2 = facts(five_minutes());
        let lost = f2.audio.remove(1);
        f2.unindexed.push((
            lost.id().to_string(),
            "the demuxer could not scan the track",
        ));
        let mut d = document(&f);
        d.add(ms(0), ms(1000)).unwrap();
        let e = plan_fast_save(&d, &f2, SnapPolicy::Cover).unwrap_err();
        assert!(matches!(&e[0], Blocker::UnknownAudioOffset { track, .. } if track == "id:3"));
        // ... unless that track is excluded from the output
        d.set_include_in_output("id:3", false).unwrap();
        assert!(plan_fast_save(&d, &f2, SnapPolicy::Cover).is_ok());
        // a track the source does not have
        let mut d = Document::new(d.source().clone(), ["id:9".to_string()]);
        d.add(ms(0), ms(1000)).unwrap();
        assert_eq!(
            plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap_err(),
            vec![Blocker::TrackMissingInSource {
                track: "id:9".into()
            }]
        );
    }

    #[test]
    fn open_gop_streams_block_ranges_that_have_no_clean_start() {
        let f = facts(StreamShape {
            b_frames: 2,
            closed: false,
            ..five_minutes()
        });
        let mut d = document(&f);
        let a = d.add(ms(10_000), ms(20_000)).unwrap();
        let e = plan_fast_save(&d, &f, SnapPolicy::Inside).unwrap_err();
        assert_eq!(
            e,
            vec![Blocker::Range {
                id: a,
                error: FastCutError::NoCleanStart
            }]
        );
        assert!(e[0].to_string().contains("exact save"));
    }

    #[test]
    fn an_empty_audio_track_is_an_unknown_offset_not_zero() {
        let rate = TimeBase::new(1, 48_000).unwrap();
        let mut f = facts(five_minutes());
        f.audio
            .push(AudioIndex::new("id:7", rate, vec![], None, None).unwrap());
        let mut d = document(&f);
        d.add(ms(0), ms(1000)).unwrap();
        let e = plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap_err();
        assert!(matches!(&e[0], Blocker::UnknownAudioOffset { track, .. } if track == "id:7"));
    }

    #[test]
    fn audio_discontinuities_inside_a_segment_are_reported_not_hidden() {
        let rate = TimeBase::new(1, 48_000).unwrap();
        let mut f = facts(five_minutes());
        let mut pk = audio_packets(0, 1024, 3000);
        for p in pk.iter_mut().skip(100) {
            p.pts += 9600; // a 200 ms hole after packet 99 (≈ 2.13 s)
        }
        f.audio[0] = AudioIndex::new("id:2", rate, pk, None, None).unwrap();
        let mut d = document(&f);
        d.add(ms(0), ms(5000)).unwrap();
        let p = plan_fast_save(&d, &f, SnapPolicy::Cover).unwrap();
        assert!(p.files[0].segments[0].notes.iter().any(|n| matches!(n, Note::AudioDiscontinuity { track, length, .. } if track == "id:2" && *length == Time::from_ticks(9600, rate))));
    }
}
