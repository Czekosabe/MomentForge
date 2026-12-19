//! Plain data of the buffer model.

/// Microseconds on the session's monotonic timeline.
pub type Us = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SegmentNo(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SaveId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Window,
    Monitor,
    Game,
    Synthetic,
}

/// The identity of a source: its kind and an opaque token (the application derives it from the verified source identity; this crate only compares it).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceKey {
    pub kind: SourceKind,
    pub token: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentState {
    /// Being written (at most one per session).
    Open,
    /// Complete and decodable on its own.
    Sealed,
    /// Written but found unreadable: its range is a gap, it is never part of a clip.
    Damaged,
    /// The file is gone: its range is a gap.
    Missing,
}

/// Limits of the buffer (REQ-REP-15). All are enforced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The history to keep (`X` of the longest clip): segments older than this are rotated out.
    pub history: Us,
    /// Hard cap on the bytes of all segments held (open, sealed, pinned, stale).
    pub max_bytes: u64,
    pub max_segments: usize,
    /// How many saves may be pending or running at once.
    pub max_saves: usize,
}

impl Limits {
    /// The shortest and longest history the model accepts (15 s .. 24 h); the UI offers fewer values (Task 048).
    pub const MIN_HISTORY: Us = 15_000_000;
    pub const MAX_HISTORY: Us = 24 * 3_600 * 1_000_000;

    pub fn validate(&self) -> Result<(), BufferError> {
        if !(Self::MIN_HISTORY..=Self::MAX_HISTORY).contains(&self.history) {
            return Err(BufferError::InvalidLength);
        }
        if self.max_bytes == 0 || self.max_segments == 0 || self.max_saves == 0 {
            return Err(BufferError::InvalidLength);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferError {
    /// An operation needs a session and none is active.
    NoSession,
    /// A time or a length that goes backwards, overlaps or is outside the accepted range.
    NonMonotonic,
    InvalidLength,
    UnknownSegment,
    SegmentNotOpen,
    OpenSegmentExists,
    /// A limit would be exceeded and nothing can be rotated out: the operation is refused (the caller decides what to drop).
    ResourceLimit(&'static str),
    UnknownSave,
    AlreadyReleased,
    /// The data up to `T` has not arrived yet (see `Buffer::resolve_save`).
    NotYet,
    /// There is nothing to save (no usable material in the range): never an empty clip.
    NothingToSave,
}
