//! MomentForge Media Core (Phase 02-A).
//!
//! * `model` — the persistent, **backend-independent** description of a media file (what the library stores). It does not mention Media
//!   Foundation, FFmpeg or any player; audio tracks are identified by the identity the *container* gives them, never by the order in which a
//!   playback backend happens to enumerate streams.
//! * `container` — a read-only structural reader for MP4/MOV and Matroska/WebM, derived from the Phase 01 reader (`playback-poc`) and hardened
//!   for hostile input (see `docs/phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md` §6): bounded memory, bounded work, bounded time, cancellation, checked
//!   arithmetic. It never decodes samples and never writes.
//! * `probe` — turns the container description into `MediaMetadata` and an explicit `MetaState`.
//!
//! Everything here is safe Rust without external dependencies.
#![forbid(unsafe_code)]

pub mod budget;
pub mod container;
pub mod model;
pub mod probe;
pub mod synth;

pub use budget::{Budget, CancelToken};
pub use model::{
    AudioTrack, ContainerKind, FrameTiming, MediaMetadata, MetaState, TrackIdentity, VideoTrack,
};
pub use probe::{ProbeError, ProbeLimits, probe_file, quick_check_file};
