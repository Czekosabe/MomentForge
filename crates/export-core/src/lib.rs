//! MomentForge export model (Phase 05-A, Task 015). Pure `std`, `forbid(unsafe_code)`, no media backend: every rule here is testable without a window,
//! a media file or a native library. The execution (encoder helper process, temporary file, verification, publication) stays in the existing save
//! pipeline of `edit-core`/`editor` (ADR 0026/0027/0031/0032); this crate only decides WHAT is written and HOW BIG it may be.
//!
//! * [`units`] — exact byte limits: MB (10^6) and MiB (2^20) are different, a limit is stored as an integer number of bytes and is never rounded up.
//! * [`request`] — the export request (container, codec, resolution, frame rate, quality mode, audio bit rates).
//! * [`caps`] — what the installed components can really do (each entry says whether it was VERIFIED) and the rejection of impossible requests
//!   before any expensive encoding starts.
//! * [`geometry`] — output size and frame rate: aspect ratio kept, never enlarged, even dimensions, no silent constant-frame-rate conversion.
//! * [`budget`] — the byte budget of a size-limited export: limit − audio − container − reserve, over the REAL duration of the planned output file.
//! * [`controller`] — the bounded correction loop (at most three encodes): accept a file only when its measured size is within the limit.
//! * [`plan`] — everything above combined into the plan that is shown to the user before the export starts.

#![forbid(unsafe_code)]

pub mod budget;
pub mod caps;
pub mod controller;
pub mod geometry;
pub mod lang;
pub mod plan;
pub mod queue;
pub mod request;
pub mod units;
