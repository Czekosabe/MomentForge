//! MomentForge recording core (Task 026, Phase 06-A).
//!
//! Everything here is deterministic and testable without a screen, a microphone or a game: the real capture sources arrive in a later step
//! behind the same interfaces. The crate contains no `unsafe`, no network access and no capture of any kind.
//!
//! * [`time`] exact frame timing and A/V skew;
//! * [`queue`] bounded frame queue with an explicit overflow policy and counters;
//! * [`session`] the recording state machine; a lost source is never replaced by the desktop or by another window;
//! * [`source`] the common capture source model (Task 033): kind, identity, availability, selection, grant, active/lost/ended, refusals;
//! * [`segments`] ledger of segments with byte/duration limits and pinning (the model of the replay buffer) and its manifest file;
//! * [`recovery`] read-only planning of what to do with files left behind by a crash;
//! * [`disk`], [`size`] free-space and file-size policies;
//! * [`synthetic`] controlled picture and tone sources with measurable properties (frame index in the picture, clicks in the audio);
//! * [`encode`] an FFmpeg helper (video through a pipe) started in a Job Object;
//! * [`pipeline`] a complete synthetic recording: source -> bounded queue -> fixed-rate writer -> encoder -> finalised MP4.

#![forbid(unsafe_code)]

pub mod audio;
pub mod audio_sim;
pub mod disk;
pub mod encode;
pub mod feed;
pub mod pipeline;
pub mod queue;
pub mod recovery;
pub mod segments;
pub mod session;
pub mod size;
pub mod source;
pub mod startup;
pub mod synthetic;
pub mod time;
pub mod trace;
pub mod verify;

/// The one error type of the crate (kept small on purpose; messages carry the context).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecError(pub String);

impl std::fmt::Display for RecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RecError {}

impl From<std::io::Error> for RecError {
    fn from(e: std::io::Error) -> Self {
        RecError(format!("I/O error: {e}"))
    }
}
