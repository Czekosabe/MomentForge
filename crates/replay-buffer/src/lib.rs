//! The Instant Replay buffer model (Task 046, ADR 0074; REQ-REP-07..16).
//!
//! * a bounded ring of ENCODED segments on one monotonic timeline (microseconds since the session began), never raw frames;
//! * sessions: one source identity per session; a clip never spans two sessions (a source change never mixes history);
//! * the Save Clip contract: the clip covers `[T - X, T)` where `T` is the moment the command was accepted; later material never enters the clip, the export
//!   time never moves the range, an incomplete buffer gives an explicitly shorter clip, a gap gives only the contiguous run nearest `T`;
//! * saves never stop capturing and may overlap; every segment a save needs is protected until the save is released (pins and a protection horizon);
//! * limits are enforced and violations are REJECTED explicitly (`BufferError::ResourceLimit`), never silently dropped;
//! * the model never touches the disk: eviction and recovery return what the caller must delete; saved user clips are not part of this model and are never
//!   deleted to free space (there is no API for it).
//!
//! Not part of this crate: the encoder, the muxer, the files (Task 047), the user interface (Task 048).
#![forbid(unsafe_code)]

pub mod buffer;
pub mod model;
pub mod sim;

pub use buffer::{Buffer, BufferStats, Evicted, SaveOutcome, SaveTicket, SegmentInfo, Slice};
pub use model::{
    BufferError, Limits, SaveId, SegmentNo, SegmentState, SessionId, SourceKey, SourceKind, Us,
};
