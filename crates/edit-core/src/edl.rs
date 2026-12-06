//! The non-destructive edit model: which parts of one source file are selected, what happens to each audio track, and how the result is saved.
//! Independent of any UI and of any media backend; every operation is testable without a window.
//!
//! # Rules (decisions D-067)
//!
//! * A range is half-open `[start, end)` with a positive length and lies inside the media (`SourceRef::bounds`).
//! * The ranges of a document are **pairwise disjoint** and kept in **chronological** order. Touching ranges (`[a,b)` and `[b,c)`) are allowed and stay
//!   separate until the user merges them ([`Document::merge`], [`Document::merge_adjacent`]): in "separate clips" mode they are two clips.
//! * An operation that would make two ranges overlap, duplicate a range, leave the media or create an empty range is **refused with an error that says
//!   why** and changes nothing. There is no silent merge, clamp or reorder. For drags, [`Document::limits_for`] tells the UI how far a boundary may go.
//! * The result of "joined" mode is chronological. A manual order is a possible later extension; the model keeps ranges sorted by start.
//! * Track settings distinguish the **preview** (mute, gain: what you hear while editing) from the **output** (`include_in_output`, `bake_gain`): muting
//!   a track for listening never removes it from the saved file, and baking a gain into the file needs re-encoding of that track (it blocks a fast save).

use std::collections::VecDeque;

use crate::range::{RangeError, TimeRange};
use crate::time::Time;

/// At most this many ranges per document (bounded memory, bounded history).
pub const MAX_RANGES: usize = 1000;
/// Undo steps kept.
pub const MAX_HISTORY: usize = 200;
/// Largest preview gain (linear).
pub const MAX_GAIN: f32 = 4.0;

/// Stable identifier of a range within a document (never reused).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RangeId(pub u32);

/// Why an edit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The range has no positive length.
    NotPositive,
    /// The range leaves the media; `limit` is the media span.
    OutOfBounds {
        /// The allowed span.
        limit: TimeRange,
    },
    /// The range overlaps the existing range `0`.
    Overlaps(RangeId),
    /// The same range is already selected as `0`.
    Duplicate(RangeId),
    /// No such range.
    UnknownRange(RangeId),
    /// More than [`MAX_RANGES`].
    TooMany,
    /// No such audio track.
    UnknownTrack(String),
    /// The ranges do not touch.
    NotAdjacent,
    /// A split point must lie strictly inside the range.
    SplitOutside,
    /// A gain outside `0..=MAX_GAIN` or not a number.
    BadGain,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::NotPositive => f.write_str("a range must end after it starts"),
            EditError::OutOfBounds { limit } => write!(
                f,
                "the range must lie inside the recording ({} – {})",
                limit.start(),
                limit.end()
            ),
            EditError::Overlaps(id) => write!(f, "the range overlaps range #{}", id.0),
            EditError::Duplicate(id) => write!(f, "this range is already selected (#{})", id.0),
            EditError::UnknownRange(id) => write!(f, "no range #{}", id.0),
            EditError::TooMany => write!(f, "at most {MAX_RANGES} ranges"),
            EditError::UnknownTrack(t) => write!(f, "no audio track '{t}'"),
            EditError::NotAdjacent => f.write_str("the ranges do not touch"),
            EditError::SplitOutside => f.write_str("the split point must lie inside the range"),
            EditError::BadGain => write!(f, "gain must be a number between 0 and {MAX_GAIN}"),
        }
    }
}

impl std::error::Error for EditError {}

impl From<RangeError> for EditError {
    fn from(_: RangeError) -> Self {
        EditError::NotPositive
    }
}

/// The source file an edit refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRef {
    /// Library identity of the file (content fingerprint, `fp2-…`); the editor refuses to save when the file no longer matches.
    pub identity: String,
    /// Size in bytes when the document was opened.
    pub size: u64,
    /// Start of the media timeline (first video PTS).
    pub start: Time,
    /// End of the media timeline (end of the last video frame).
    pub end: Time,
}

impl SourceRef {
    /// The span ranges must lie in. `None` for a degenerate source (`end <= start`).
    #[must_use]
    pub fn bounds(&self) -> Option<TimeRange> {
        TimeRange::new(self.start, self.end).ok()
    }
}

/// How the selected ranges are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    /// One clip: all ranges one after another in chronological order.
    Joined,
    /// One clip per range.
    Separate,
}

/// Settings of one audio track.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackSetting {
    /// Stable track id (never a role).
    pub id: String,
    /// Muted while previewing (does NOT remove the track from the saved file).
    pub preview_muted: bool,
    /// Linear gain while previewing, `0..=MAX_GAIN`, 1.0 = unchanged.
    pub preview_gain: f32,
    /// The track is part of the saved clip (default: yes, all original tracks are kept).
    pub include_in_output: bool,
    /// Bake `preview_gain` into the saved track. Needs re-encoding of that track: blocks a fast (stream-copy) save.
    pub bake_gain: bool,
}

impl TrackSetting {
    fn new(id: impl Into<String>) -> Self {
        TrackSetting {
            id: id.into(),
            preview_muted: false,
            preview_gain: 1.0,
            include_in_output: true,
            bake_gain: false,
        }
    }
}

/// One selected range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeEntry {
    /// Identifier.
    pub id: RangeId,
    /// The range.
    pub range: TimeRange,
}

/// A segment of the result clip: where it comes from in the source and where it lands in the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputSegment {
    /// The range it comes from.
    pub id: RangeId,
    /// Span in the source.
    pub source: TimeRange,
    /// Start in the joined result (`0` for the first range).
    pub out_start: Time,
}

/// What a preview of the selection must do at a source position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewStep {
    /// The position is inside range `range`: keep playing.
    Continue {
        /// The current range.
        range: RangeId,
    },
    /// The position is not selected and a later range exists: continue there (the rejected part is skipped, never played).
    Jump {
        /// Where to seek (the start of the next range; use "first frame at or after").
        to: Time,
        /// The range being entered.
        to_range: RangeId,
    },
    /// Nothing selected remains after this position.
    Finished,
}

/// The edit document of one source file.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    source: SourceRef,
    ranges: Vec<RangeEntry>,
    next_id: u32,
    tracks: Vec<TrackSetting>,
    mode: SaveMode,
}

impl Document {
    /// A document with no ranges and the given audio tracks (all kept, unmuted).
    #[must_use]
    pub fn new(source: SourceRef, track_ids: impl IntoIterator<Item = String>) -> Self {
        Document {
            source,
            ranges: Vec::new(),
            next_id: 1,
            tracks: track_ids.into_iter().map(TrackSetting::new).collect(),
            mode: SaveMode::Joined,
        }
    }

    /// The source reference.
    #[must_use]
    pub fn source(&self) -> &SourceRef {
        &self.source
    }

    /// Ranges in chronological order.
    #[must_use]
    pub fn ranges(&self) -> &[RangeEntry] {
        &self.ranges
    }

    /// Number of ranges.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    /// True when nothing is selected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// A range by id.
    #[must_use]
    pub fn range(&self, id: RangeId) -> Option<TimeRange> {
        self.ranges.iter().find(|e| e.id == id).map(|e| e.range)
    }

    /// Audio track settings.
    #[must_use]
    pub fn tracks(&self) -> &[TrackSetting] {
        &self.tracks
    }

    /// Save mode.
    #[must_use]
    pub fn mode(&self) -> SaveMode {
        self.mode
    }

    /// Sets the save mode.
    pub fn set_mode(&mut self, mode: SaveMode) {
        self.mode = mode;
    }

    /// Total length of the selection (exact).
    #[must_use]
    pub fn total_duration(&self) -> Time {
        self.ranges.iter().fold(Time::ZERO, |a, e| {
            a.checked_add(e.range.duration()).unwrap_or(a)
        })
    }

    fn index_of(&self, id: RangeId) -> Result<usize, EditError> {
        self.ranges
            .iter()
            .position(|e| e.id == id)
            .ok_or(EditError::UnknownRange(id))
    }

    fn check_bounds(&self, r: TimeRange) -> Result<(), EditError> {
        match self.source.bounds() {
            Some(b) if b.encloses(r) => Ok(()),
            Some(b) => Err(EditError::OutOfBounds { limit: b }),
            None => Err(EditError::NotPositive),
        }
    }

    /// Checks `r` against all ranges except `skip`.
    fn check_free(&self, r: TimeRange, skip: Option<RangeId>) -> Result<(), EditError> {
        for e in &self.ranges {
            if Some(e.id) == skip {
                continue;
            }
            if e.range == r {
                return Err(EditError::Duplicate(e.id));
            }
            if e.range.overlaps(r) {
                return Err(EditError::Overlaps(e.id));
            }
        }
        Ok(())
    }

    /// Adds a range.
    pub fn add_range(&mut self, r: TimeRange) -> Result<RangeId, EditError> {
        if self.ranges.len() >= MAX_RANGES {
            return Err(EditError::TooMany);
        }
        self.check_bounds(r)?;
        self.check_free(r, None)?;
        let id = RangeId(self.next_id);
        self.next_id += 1;
        let at = self.ranges.partition_point(|e| e.range.start() < r.start());
        self.ranges.insert(at, RangeEntry { id, range: r });
        Ok(id)
    }

    /// Adds `[start, end)`.
    pub fn add(&mut self, start: Time, end: Time) -> Result<RangeId, EditError> {
        self.add_range(TimeRange::new(start, end)?)
    }

    /// Removes a range.
    pub fn remove_range(&mut self, id: RangeId) -> Result<TimeRange, EditError> {
        let i = self.index_of(id)?;
        Ok(self.ranges.remove(i).range)
    }

    /// Removes every range.
    pub fn clear_ranges(&mut self) {
        self.ranges.clear();
    }

    /// Replaces a range (both boundaries) atomically.
    pub fn set_range(&mut self, id: RangeId, r: TimeRange) -> Result<(), EditError> {
        let i = self.index_of(id)?;
        self.check_bounds(r)?;
        self.check_free(r, Some(id))?;
        self.ranges[i].range = r;
        Ok(())
    }

    /// Moves the start of a range.
    pub fn set_start(&mut self, id: RangeId, start: Time) -> Result<(), EditError> {
        let r = self.range(id).ok_or(EditError::UnknownRange(id))?;
        self.set_range(id, TimeRange::new(start, r.end())?)
    }

    /// Moves the end of a range.
    pub fn set_end(&mut self, id: RangeId, end: Time) -> Result<(), EditError> {
        let r = self.range(id).ok_or(EditError::UnknownRange(id))?;
        self.set_range(id, TimeRange::new(r.start(), end)?)
    }

    /// Shifts a range by `delta` (negative = earlier), keeping its length.
    pub fn move_range(&mut self, id: RangeId, delta: Time) -> Result<(), EditError> {
        let r = self.range(id).ok_or(EditError::UnknownRange(id))?;
        let s = r.start().checked_add(delta).ok_or(EditError::NotPositive)?;
        let e = r.end().checked_add(delta).ok_or(EditError::NotPositive)?;
        self.set_range(id, TimeRange::new(s, e)?)
    }

    /// Splits a range at `at` (strictly inside). The left part keeps the id; the right part gets a new one.
    pub fn split_range(&mut self, id: RangeId, at: Time) -> Result<(RangeId, RangeId), EditError> {
        if self.ranges.len() >= MAX_RANGES {
            return Err(EditError::TooMany);
        }
        let i = self.index_of(id)?;
        let r = self.ranges[i].range;
        if !(r.start() < at && at < r.end()) {
            return Err(EditError::SplitOutside);
        }
        let right = RangeId(self.next_id);
        self.next_id += 1;
        self.ranges[i].range = TimeRange::new(r.start(), at)?;
        self.ranges.insert(
            i + 1,
            RangeEntry {
                id: right,
                range: TimeRange::new(at, r.end())?,
            },
        );
        Ok((id, right))
    }

    /// Merges two ranges that touch into one (the earlier id survives).
    pub fn merge(&mut self, a: RangeId, b: RangeId) -> Result<RangeId, EditError> {
        let (ia, ib) = (self.index_of(a)?, self.index_of(b)?);
        let (lo, hi) = (ia.min(ib), ia.max(ib));
        if hi != lo + 1 || !self.ranges[lo].range.touches(self.ranges[hi].range) {
            return Err(EditError::NotAdjacent);
        }
        let hull = self.ranges[lo].range.union_hull(self.ranges[hi].range);
        self.ranges[lo].range = hull;
        self.ranges.remove(hi);
        Ok(self.ranges[lo].id)
    }

    /// Merges every pair of touching ranges; returns how many merges were made.
    pub fn merge_adjacent(&mut self) -> usize {
        let mut n = 0;
        let mut i = 0;
        while i + 1 < self.ranges.len() {
            if self.ranges[i].range.touches(self.ranges[i + 1].range) {
                let hull = self.ranges[i].range.union_hull(self.ranges[i + 1].range);
                self.ranges[i].range = hull;
                self.ranges.remove(i + 1);
                n += 1;
            } else {
                i += 1;
            }
        }
        n
    }

    /// How far the boundaries of range `id` may move: from the end of the previous range (or the media start) to the start of the next (or the media end).
    pub fn limits_for(&self, id: RangeId) -> Result<TimeRange, EditError> {
        let i = self.index_of(id)?;
        let b = self.source.bounds().ok_or(EditError::NotPositive)?;
        let lo = if i > 0 {
            self.ranges[i - 1].range.end()
        } else {
            b.start()
        };
        let hi = self.ranges.get(i + 1).map_or(b.end(), |e| e.range.start());
        Ok(TimeRange::new(lo, hi)?)
    }

    /// The unselected gaps (including before the first and after the last range), chronological: where a new range may be added.
    #[must_use]
    pub fn free_gaps(&self) -> Vec<TimeRange> {
        let Some(b) = self.source.bounds() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut at = b.start();
        for e in &self.ranges {
            if let Ok(g) = TimeRange::new(at, e.range.start()) {
                out.push(g);
            }
            at = e.range.end();
        }
        if let Ok(g) = TimeRange::new(at, b.end()) {
            out.push(g);
        }
        out
    }

    fn track_index(&self, id: &str) -> Result<usize, EditError> {
        self.tracks
            .iter()
            .position(|t| t.id == id)
            .ok_or_else(|| EditError::UnknownTrack(id.to_string()))
    }

    /// Mutes or unmutes a track **in the preview only**.
    pub fn set_preview_muted(&mut self, id: &str, muted: bool) -> Result<(), EditError> {
        let i = self.track_index(id)?;
        self.tracks[i].preview_muted = muted;
        Ok(())
    }

    /// Sets the preview gain (linear, `0..=MAX_GAIN`).
    pub fn set_preview_gain(&mut self, id: &str, gain: f32) -> Result<(), EditError> {
        if !(gain.is_finite() && (0.0..=MAX_GAIN).contains(&gain)) {
            return Err(EditError::BadGain);
        }
        let i = self.track_index(id)?;
        self.tracks[i].preview_gain = gain;
        Ok(())
    }

    /// Restores the defaults of a track (unmuted, gain 1, included, not baked).
    pub fn reset_track(&mut self, id: &str) -> Result<(), EditError> {
        let i = self.track_index(id)?;
        self.tracks[i] = TrackSetting::new(id);
        Ok(())
    }

    /// Whether the track is written to the saved clip (permanent exclusion; unrelated to the preview mute).
    pub fn set_include_in_output(&mut self, id: &str, include: bool) -> Result<(), EditError> {
        let i = self.track_index(id)?;
        self.tracks[i].include_in_output = include;
        Ok(())
    }

    /// Whether the preview gain is baked into the saved track (re-encoding of that track).
    pub fn set_bake_gain(&mut self, id: &str, bake: bool) -> Result<(), EditError> {
        let i = self.track_index(id)?;
        self.tracks[i].bake_gain = bake;
        Ok(())
    }

    /// The joined result: segments in chronological order with their positions in the result.
    #[must_use]
    pub fn output_segments(&self) -> Vec<OutputSegment> {
        let mut at = Time::ZERO;
        let mut v = Vec::with_capacity(self.ranges.len());
        for e in &self.ranges {
            v.push(OutputSegment {
                id: e.id,
                source: e.range,
                out_start: at,
            });
            at = at.checked_add(e.range.duration()).unwrap_or(at);
        }
        v
    }

    /// Position in the joined result of a source position; `None` when the source position is not selected.
    #[must_use]
    pub fn source_to_output(&self, t: Time) -> Option<Time> {
        self.output_segments()
            .into_iter()
            .find(|s| s.source.contains(t))
            .and_then(|s| t.checked_sub(s.source.start())?.checked_add(s.out_start))
    }

    /// Source position of a position in the joined result (`None` outside `[0, total)`).
    #[must_use]
    pub fn output_to_source(&self, out: Time) -> Option<(RangeId, Time)> {
        self.output_segments().into_iter().find_map(|s| {
            let end = s.out_start.checked_add(s.source.duration())?;
            (s.out_start <= out && out < end)
                .then(|| {
                    Some((
                        s.id,
                        out.checked_sub(s.out_start)?
                            .checked_add(s.source.start())?,
                    ))
                })
                .flatten()
        })
    }

    /// What a preview of the selection does at source position `pos`: keep playing inside a range, jump over rejected parts, finish after the last range.
    /// The rejected parts are never played.
    #[must_use]
    pub fn preview_step(&self, pos: Time) -> PreviewStep {
        if let Some(e) = self.ranges.iter().find(|e| e.range.contains(pos)) {
            return PreviewStep::Continue { range: e.id };
        }
        match self.ranges.iter().find(|e| e.range.start() > pos) {
            Some(e) => PreviewStep::Jump {
                to: e.range.start(),
                to_range: e.id,
            },
            None => PreviewStep::Finished,
        }
    }

    /// Look-ahead hint for future bounded prefetching: when the current range ends within `within`, the start of the range that follows (so a decoder can
    /// be positioned in advance). Nothing is buffered by the model itself.
    #[must_use]
    pub fn upcoming_jump(&self, pos: Time, within: Time) -> Option<Time> {
        let cur = self.ranges.iter().position(|e| e.range.contains(pos))?;
        let end = self.ranges[cur].range.end();
        let left = end.checked_sub(pos)?;
        if left <= within {
            self.ranges.get(cur + 1).map(|e| e.range.start())
        } else {
            None
        }
    }
}

/// A document with undo/redo (bounded history) and drag gestures that count as ONE undo step.
#[derive(Debug)]
pub struct Editor {
    doc: Document,
    undo: VecDeque<Document>,
    redo: Vec<Document>,
    gesture: Option<Document>,
}

impl Editor {
    /// Wraps a document.
    #[must_use]
    pub fn new(doc: Document) -> Self {
        Editor {
            doc,
            undo: VecDeque::new(),
            redo: Vec::new(),
            gesture: None,
        }
    }

    /// The current document.
    #[must_use]
    pub fn doc(&self) -> &Document {
        &self.doc
    }

    fn push_undo(&mut self, before: Document) {
        if self.undo.len() == MAX_HISTORY {
            self.undo.pop_front();
        }
        self.undo.push_back(before);
        self.redo.clear();
    }

    /// Applies an edit as one undo step. A refused edit changes nothing and leaves the history alone; an edit that changes nothing is not recorded.
    pub fn apply<R>(
        &mut self,
        f: impl FnOnce(&mut Document) -> Result<R, EditError>,
    ) -> Result<R, EditError> {
        if self.gesture.is_some() {
            // inside a drag: no history entry per event
            let mut t = self.doc.clone();
            let r = f(&mut t)?;
            self.doc = t;
            return Ok(r);
        }
        let mut t = self.doc.clone();
        let r = f(&mut t)?;
        if t != self.doc {
            let before = std::mem::replace(&mut self.doc, t);
            self.push_undo(before);
        }
        Ok(r)
    }

    /// Starts a drag: until [`Editor::end_gesture`] every [`Editor::apply`] changes the document without creating history entries.
    pub fn begin_gesture(&mut self) {
        if self.gesture.is_none() {
            self.gesture = Some(self.doc.clone());
        }
    }

    /// Ends a drag. `commit = true` records ONE undo step (when something changed); `false` restores the state before the drag.
    pub fn end_gesture(&mut self, commit: bool) {
        if let Some(before) = self.gesture.take() {
            if commit {
                if before != self.doc {
                    self.push_undo(before);
                }
            } else {
                self.doc = before;
            }
        }
    }

    /// True while a drag is in progress.
    #[must_use]
    pub fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    /// Undo one step. Returns false when there is nothing to undo (or a drag is in progress).
    pub fn undo(&mut self) -> bool {
        if self.gesture.is_some() {
            return false;
        }
        match self.undo.pop_back() {
            Some(prev) => {
                let cur = std::mem::replace(&mut self.doc, prev);
                self.redo.push(cur);
                true
            }
            None => false,
        }
    }

    /// Redo one step.
    pub fn redo(&mut self) -> bool {
        if self.gesture.is_some() {
            return false;
        }
        match self.redo.pop() {
            Some(next) => {
                let cur = std::mem::replace(&mut self.doc, next);
                if self.undo.len() == MAX_HISTORY {
                    self.undo.pop_front();
                }
                self.undo.push_back(cur);
                true
            }
            None => false,
        }
    }

    /// Whether [`Editor::undo`] would do something.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.gesture.is_none() && !self.undo.is_empty()
    }

    /// Whether [`Editor::redo`] would do something.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.gesture.is_none() && !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: i64) -> Time {
        Time::from_millis(v)
    }

    fn doc() -> Document {
        Document::new(
            SourceRef {
                identity: "fp2-test".into(),
                size: 1,
                start: Time::ZERO,
                end: ms(300_000), // 5 minutes
            },
            ["id:2".to_string(), "id:3".to_string(), "id:4".to_string()],
        )
    }

    // ---- EDIT-01 / EDIT-02 -------------------------------------------------------------------------------------------------------------------

    #[test]
    fn adding_and_removing_ranges_keeps_them_chronological_and_counts_the_duration() {
        let mut d = doc();
        let b = d.add(ms(240_000), ms(300_000)).unwrap();
        let a = d.add(ms(0), ms(60_000)).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(
            d.ranges()[0].id,
            a,
            "chronological regardless of insertion order"
        );
        assert_eq!(
            d.total_duration(),
            ms(120_000),
            "0:00-1:00 + 4:00-5:00 = 2:00"
        );
        assert_eq!(d.remove_range(a).unwrap().duration(), ms(60_000));
        assert_eq!(d.len(), 1);
        assert_eq!(d.remove_range(a), Err(EditError::UnknownRange(a)));
        assert_eq!(d.range(b).unwrap().start(), ms(240_000));
        d.clear_ranges();
        assert!(d.is_empty());
        assert!(d.total_duration() == Time::ZERO);
    }

    #[test]
    fn invalid_ranges_are_refused_with_a_reason_and_change_nothing() {
        let mut d = doc();
        assert_eq!(d.add(ms(10), ms(10)), Err(EditError::NotPositive));
        assert_eq!(d.add(ms(20), ms(10)), Err(EditError::NotPositive));
        assert!(matches!(
            d.add(ms(-1), ms(10)),
            Err(EditError::OutOfBounds { .. })
        ));
        assert!(matches!(
            d.add(ms(299_000), ms(300_001)),
            Err(EditError::OutOfBounds { .. })
        ));
        assert!(d.is_empty());
        let a = d.add(ms(1000), ms(2000)).unwrap();
        assert_eq!(d.add(ms(1000), ms(2000)), Err(EditError::Duplicate(a)));
        assert_eq!(d.add(ms(1500), ms(2500)), Err(EditError::Overlaps(a)));
        assert_eq!(d.add(ms(500), ms(1001)), Err(EditError::Overlaps(a)));
        assert_eq!(
            d.add(ms(1200), ms(1300)),
            Err(EditError::Overlaps(a)),
            "inside an existing range"
        );
        assert_eq!(
            d.add(ms(0), ms(5000)),
            Err(EditError::Overlaps(a)),
            "enclosing an existing range"
        );
        assert_eq!(d.len(), 1);
        // touching is allowed and stays separate
        let b = d.add(ms(2000), ms(3000)).unwrap();
        let c = d.add(ms(0), ms(1000)).unwrap();
        assert_eq!(d.len(), 3);
        assert_eq!(
            d.ranges().iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![c, a, b]
        );
    }

    #[test]
    fn resizing_and_moving_are_atomic_and_respect_neighbours() {
        let mut d = doc();
        let a = d.add(ms(1000), ms(2000)).unwrap();
        let b = d.add(ms(5000), ms(6000)).unwrap();
        d.set_end(a, ms(4999)).unwrap();
        assert_eq!(d.set_end(a, ms(5001)), Err(EditError::Overlaps(b)));
        assert_eq!(
            d.range(a).unwrap().end(),
            ms(4999),
            "refused edit changed nothing"
        );
        assert_eq!(d.set_start(a, ms(4999)), Err(EditError::NotPositive));
        assert_eq!(
            d.set_start(a, ms(-5)),
            Err(EditError::OutOfBounds {
                limit: TimeRange::new(Time::ZERO, ms(300_000)).unwrap()
            })
        );
        d.move_range(b, ms(-1)).unwrap();
        assert_eq!(
            d.range(b).unwrap().start(),
            ms(4999),
            "touching the neighbour is allowed"
        );
        assert_eq!(d.move_range(b, ms(-100)), Err(EditError::Overlaps(a)));
        assert_eq!(
            d.move_range(b, ms(1_000_000)),
            Err(EditError::OutOfBounds {
                limit: TimeRange::new(Time::ZERO, ms(300_000)).unwrap()
            })
        );
    }

    #[test]
    fn limits_for_tell_the_ui_how_far_a_boundary_may_move_and_free_gaps_list_the_rest() {
        let mut d = doc();
        let a = d.add(ms(10_000), ms(20_000)).unwrap();
        let b = d.add(ms(30_000), ms(40_000)).unwrap();
        assert_eq!(
            d.limits_for(a).unwrap(),
            TimeRange::new(ms(0), ms(30_000)).unwrap()
        );
        assert_eq!(
            d.limits_for(b).unwrap(),
            TimeRange::new(ms(20_000), ms(300_000)).unwrap()
        );
        let gaps = d.free_gaps();
        assert_eq!(gaps.len(), 3);
        assert_eq!(gaps[1], TimeRange::new(ms(20_000), ms(30_000)).unwrap());
        // a range may be dragged exactly to the limit
        d.set_end(a, ms(30_000)).unwrap();
        d.set_start(b, ms(30_000)).unwrap();
        assert_eq!(d.free_gaps().len(), 2);
    }

    #[test]
    fn split_and_merge_adjacent_are_explicit() {
        let mut d = doc();
        let a = d.add(ms(0), ms(10_000)).unwrap();
        assert_eq!(d.split_range(a, ms(0)), Err(EditError::SplitOutside));
        assert_eq!(d.split_range(a, ms(10_000)), Err(EditError::SplitOutside));
        let (l, r) = d.split_range(a, ms(4000)).unwrap();
        assert_eq!(l, a);
        assert_eq!(
            d.range(r).unwrap(),
            TimeRange::new(ms(4000), ms(10_000)).unwrap()
        );
        assert_eq!(d.len(), 2, "touching ranges stay separate");
        let c = d.add(ms(20_000), ms(30_000)).unwrap();
        assert_eq!(d.merge(a, c), Err(EditError::NotAdjacent));
        assert_eq!(d.merge(r, a).unwrap(), a);
        assert_eq!(d.len(), 2);
        assert_eq!(
            d.range(a).unwrap(),
            TimeRange::new(ms(0), ms(10_000)).unwrap()
        );
        // merge_adjacent over a chain
        let mut e = doc();
        for i in 0..4 {
            e.add(ms(i * 1000), ms((i + 1) * 1000)).unwrap();
        }
        e.add(ms(10_000), ms(11_000)).unwrap();
        assert_eq!(e.merge_adjacent(), 3);
        assert_eq!(e.len(), 2);
        assert_eq!(
            e.ranges()[0].range,
            TimeRange::new(ms(0), ms(4000)).unwrap()
        );
    }

    #[test]
    fn the_number_of_ranges_is_bounded() {
        let mut d = Document::new(
            SourceRef {
                identity: "x".into(),
                size: 1,
                start: Time::ZERO,
                end: Time::from_secs(100_000),
            },
            [],
        );
        for i in 0..MAX_RANGES as i64 {
            d.add(Time::from_secs(2 * i), Time::from_secs(2 * i + 1))
                .unwrap();
        }
        assert_eq!(
            d.add(Time::from_secs(50_000), Time::from_secs(50_001)),
            Err(EditError::TooMany)
        );
    }

    // ---- EDIT-03 undo / redo ----------------------------------------------------------------------------------------------------------------

    #[test]
    fn undo_and_redo_restore_exact_states() {
        let mut e = Editor::new(doc());
        let a = e.apply(|d| d.add(ms(0), ms(60_000))).unwrap();
        e.apply(|d| d.add(ms(240_000), ms(300_000))).unwrap();
        e.apply(|d| d.set_end(a, ms(30_000))).unwrap();
        assert_eq!(e.doc().total_duration(), ms(90_000));
        assert!(e.undo());
        assert_eq!(e.doc().total_duration(), ms(120_000));
        assert!(e.undo() && e.undo());
        assert!(e.doc().is_empty());
        assert!(!e.undo() && !e.can_undo());
        assert!(e.redo() && e.redo() && e.redo());
        assert_eq!(e.doc().total_duration(), ms(90_000));
        assert!(!e.redo());
        // a new edit after an undo drops the redo branch
        e.undo();
        assert!(e.can_redo());
        e.apply(|d| d.add(ms(100_000), ms(110_000))).unwrap();
        assert!(!e.can_redo());
    }

    #[test]
    fn a_refused_edit_and_a_no_op_leave_no_history() {
        let mut e = Editor::new(doc());
        e.apply(|d| d.add(ms(0), ms(1000))).unwrap();
        let before = e.doc().clone();
        assert!(e.apply(|d| d.add(ms(500), ms(1500))).is_err());
        assert_eq!(e.doc(), &before);
        assert_eq!(e.undo.len(), 1);
        // a no-op (same mute value) is not an undo step
        e.apply(|d| d.set_preview_muted("id:2", false)).unwrap();
        assert_eq!(e.undo.len(), 1);
        // a failing multi-step closure rolls back entirely
        let r = e.apply(|d| {
            d.add(ms(5000), ms(6000))?;
            d.add(ms(5500), ms(6500))
        });
        assert!(r.is_err());
        assert_eq!(
            e.doc(),
            &before,
            "the first add of the failed edit is not kept"
        );
    }

    #[test]
    fn a_drag_is_one_undo_step_and_can_be_cancelled() {
        let mut e = Editor::new(doc());
        let a = e.apply(|d| d.add(ms(10_000), ms(20_000))).unwrap();
        e.begin_gesture();
        for end in [21_000, 22_000, 25_000, 24_000] {
            e.apply(|d| d.set_end(a, ms(end))).unwrap();
        }
        assert!(!e.undo(), "undo is not available mid-drag");
        e.end_gesture(true);
        assert_eq!(e.doc().range(a).unwrap().end(), ms(24_000));
        assert_eq!(e.undo.len(), 2, "the whole drag is ONE step");
        assert!(e.undo());
        assert_eq!(e.doc().range(a).unwrap().end(), ms(20_000));
        // cancelled drag restores
        e.begin_gesture();
        e.apply(|d| d.set_end(a, ms(29_000))).unwrap();
        e.end_gesture(false);
        assert_eq!(e.doc().range(a).unwrap().end(), ms(20_000));
        // a drag with no change records nothing
        let n = e.undo.len();
        e.begin_gesture();
        e.end_gesture(true);
        assert_eq!(e.undo.len(), n);
    }

    #[test]
    fn history_is_bounded() {
        let mut e = Editor::new(doc());
        let a = e.apply(|d| d.add(ms(0), ms(1000))).unwrap();
        for i in 0..(MAX_HISTORY as i64 + 50) {
            e.apply(|d| d.set_end(a, ms(1001 + i))).unwrap();
        }
        assert_eq!(e.undo.len(), MAX_HISTORY);
    }

    // ---- EDIT-04 exact boundaries -----------------------------------------------------------------------------------------------------------

    #[test]
    fn boundaries_are_exact_rationals_not_floats() {
        let mut d = doc();
        // 1/15360 s ticks: a boundary that has no finite decimal representation in milliseconds
        let b = TimeBase15360::t(1234);
        let a = d.add(Time::ZERO, b).unwrap();
        d.set_end(a, TimeBase15360::t(1235)).unwrap();
        assert_eq!(d.range(a).unwrap().end(), TimeBase15360::t(1235));
        assert_ne!(
            d.range(a).unwrap().end(),
            Time::from_hns(
                TimeBase15360::t(1235)
                    .to_hns(crate::time::Rounding::Floor)
                    .unwrap()
            )
        );
    }

    struct TimeBase15360;
    impl TimeBase15360 {
        fn t(ticks: i64) -> Time {
            Time::from_ticks(ticks, crate::time::TimeBase::new(1, 15360).unwrap())
        }
    }

    // ---- EDIT-05 preview mapping ------------------------------------------------------------------------------------------------------------

    #[test]
    fn output_and_source_positions_are_distinguished() {
        let mut d = doc();
        let a = d.add(ms(0), ms(60_000)).unwrap();
        let b = d.add(ms(240_000), ms(300_000)).unwrap();
        let segs = d.output_segments();
        assert_eq!(segs[1].out_start, ms(60_000));
        assert_eq!(d.source_to_output(ms(30_000)), Some(ms(30_000)));
        assert_eq!(d.source_to_output(ms(250_000)), Some(ms(70_000)));
        assert_eq!(
            d.source_to_output(ms(100_000)),
            None,
            "a rejected part has no position in the result"
        );
        assert_eq!(d.source_to_output(ms(60_000)), None, "end is exclusive");
        assert_eq!(d.output_to_source(ms(70_000)), Some((b, ms(250_000))));
        assert_eq!(d.output_to_source(ms(59_999)), Some((a, ms(59_999))));
        assert_eq!(d.output_to_source(ms(120_000)), None);
        assert_eq!(d.output_to_source(ms(-1)), None);
    }

    #[test]
    fn the_preview_skips_rejected_parts_and_finishes_after_the_last_range() {
        let mut d = doc();
        let a = d.add(ms(0), ms(60_000)).unwrap();
        let b = d.add(ms(240_000), ms(300_000)).unwrap();
        assert_eq!(d.preview_step(ms(10)), PreviewStep::Continue { range: a });
        assert_eq!(
            d.preview_step(ms(59_999)),
            PreviewStep::Continue { range: a }
        );
        // at the end of the first range the preview jumps to the start of the second: 1:00 -> 4:00, the middle is never played
        assert_eq!(
            d.preview_step(ms(60_000)),
            PreviewStep::Jump {
                to: ms(240_000),
                to_range: b
            }
        );
        assert_eq!(
            d.preview_step(ms(61_234)),
            PreviewStep::Jump {
                to: ms(240_000),
                to_range: b
            }
        );
        assert_eq!(
            d.preview_step(ms(240_000)),
            PreviewStep::Continue { range: b }
        );
        assert_eq!(d.preview_step(ms(300_000)), PreviewStep::Finished);
        assert_eq!(
            Document::new(d.source().clone(), []).preview_step(Time::ZERO),
            PreviewStep::Finished
        );
        // look-ahead hint for a future prefetcher
        assert_eq!(d.upcoming_jump(ms(59_000), ms(2000)), Some(ms(240_000)));
        assert_eq!(d.upcoming_jump(ms(50_000), ms(2000)), None);
        assert_eq!(
            d.upcoming_jump(ms(299_000), ms(2000)),
            None,
            "the last range has no jump"
        );
    }

    // ---- EDIT-06 track settings -------------------------------------------------------------------------------------------------------------

    #[test]
    fn preview_mute_is_not_exclusion_and_defaults_keep_every_track() {
        let mut d = doc();
        assert!(d.tracks().iter().all(|t| t.include_in_output
            && !t.preview_muted
            && t.preview_gain == 1.0
            && !t.bake_gain));
        d.set_preview_muted("id:3", true).unwrap();
        assert!(
            d.tracks()[1].preview_muted && d.tracks()[1].include_in_output,
            "muting for listening keeps the track in the saved file"
        );
        d.set_include_in_output("id:4", false).unwrap();
        assert!(!d.tracks()[2].include_in_output);
        d.set_preview_gain("id:2", 0.5).unwrap();
        assert_eq!(
            d.set_preview_gain("id:2", f32::NAN),
            Err(EditError::BadGain)
        );
        assert_eq!(d.set_preview_gain("id:2", -0.1), Err(EditError::BadGain));
        assert_eq!(
            d.set_preview_gain("id:2", MAX_GAIN + 0.1),
            Err(EditError::BadGain)
        );
        assert_eq!(
            d.set_preview_muted("nope", true),
            Err(EditError::UnknownTrack("nope".into()))
        );
        d.reset_track("id:4").unwrap();
        d.reset_track("id:3").unwrap();
        d.reset_track("id:2").unwrap();
        assert!(
            d.tracks()
                .iter()
                .all(|t| t.include_in_output && !t.preview_muted && t.preview_gain == 1.0)
        );
    }

    #[test]
    fn track_settings_are_part_of_undo() {
        let mut e = Editor::new(doc());
        e.apply(|d| d.set_preview_muted("id:2", true)).unwrap();
        assert!(e.doc().tracks()[0].preview_muted);
        assert!(e.undo());
        assert!(!e.doc().tracks()[0].preview_muted);
    }
}
