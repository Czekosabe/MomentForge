//! MomentForge player core (Phase 03-A). Safe, backend-independent.
//!
//! Layers (all pure std):
//! * `model` — track identity/labels, time units, snapshot types. **Track roles (Game, Chat, Mic, Music) are never inferred**: a track is shown
//!   with the name written in the container or a neutral label.
//! * `clock` — the presentation clock. With an audio device the master clock is the number of frames the device has really PLAYED
//!   (written minus buffered), not the decode time of a sample.
//! * `mixer` — bounded rings, per-track and master gain/mute with per-block ramps, explicit hard-clip policy (counted, never hidden).
//! * `engine` — decode threads (one per track, bounded rings), one output thread, seek generations (no stale samples after a seek), underrun
//!   accounting, per-read watchdog and a **bounded** shutdown.
//! * `sim` — deterministic test doubles (position-coded tone sources, simulated and silent outputs).
//!
//! Backends live elsewhere: Media Foundation decoding in `player-mf`, WASAPI output in `audio-win`.

#![forbid(unsafe_code)]

pub mod clock;
pub mod engine;
pub mod mixer;
pub mod model;
pub mod seek;
pub mod sim;

pub use engine::{
    AudioBlock, AudioOutput, Engine, EngineCfg, EngineSnapshot, EngineState, Event, ShutdownReport,
    TrackSlot, TrackSnapshot, TrackSource, TrackStatus,
};
pub use model::{BLOCK_FRAMES, Binding, CH, HNS_PER_S, RATE, TrackInfo};
pub use seek::{
    AudioTrackTime, ClipTimeline, SeekMode, SeekOutcome, SeekReport, SeekSelector, Step,
    expected_frame,
};
