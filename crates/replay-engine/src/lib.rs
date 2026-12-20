//! The Instant Replay engine (Task 049, ADR 0077): real bytes and real files behind the `replay-buffer` model.
//!
//! * [`avi`]: the live stream that carries pictures and independent PCM tracks to ONE supervised FFmpeg process;
//! * [`isobmff`]: the proof that a fragment is complete, and its exact times;
//! * [`guard`]: the buffer folder outside the library, its marker, leftovers;
//! * [`session`]: the process, the writer, the watcher, rotation;
//! * [`export`]: Save Clip.
#![forbid(unsafe_code)]

pub mod avi;
pub mod exact;
pub mod export;
pub mod guard;
pub mod isobmff;
pub mod plan;
pub mod session;
pub mod synth;
pub mod types;
pub mod verify;

pub use export::SaveHandle;
pub use session::{Engine, StopReport, probe_encoder, session_args};
pub use types::*;
