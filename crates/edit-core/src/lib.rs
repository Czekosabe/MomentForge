//! MomentForge edit core (Phase 04-A, Task 013): the non-destructive, UI-independent model of "select parts of a recording and save them".
//! Pure `std`, `forbid(unsafe_code)`, no media backend: everything here is testable without a window and without a media file.
//!
//! * [`time`] — exact rational time, time bases, explicit rounding (resolves L-71; floats are never authoritative).
//! * [`index`] — packet indexes of the video and audio streams: frame in effect / first frame at-or-after / decode start / clean start, audio placement.
//! * [`range`] — half-open ranges `[start, end)`.
//! * [`edl`] — the edit document (ranges, track settings, save mode), undo/redo, the preview mapping of the selection.
//! * [`exact`] — planning an exact (re-encoding) save to the frame: whole frames, the same frame semantics, differences shown.
//! * [`fastcut`] — planning a stream-copy cut: where it can start and end, and the exact difference from the selection.
//! * [`plan`] — from a document and the source facts to a save plan (joined or separate), with explicit blockers.
//! * [`project`] — description of an unfinished edit (autosave / recovery of an edit; Task 017-U).
//! * [`smart`] — planning and qualification of the EXPERIMENTAL smart save (copy whole closed GOPs, re-encode only the edges; Task 021, D-120).
//! * [`gop`] — proof that every random-access point of an MP4 video track is a safe independent start (Task 021, L-146).
//! * [`recovery`] — registry of unfinished saves: what is left after a crash, what may be removed, what is only reported.
//! * [`savesafe`] — the file-safety protocol of saving: never overwrite, temporary file, verify, publish, clean up only own files.
//! * [`testkit`] — synthetic packet lists (CFR, B-frames, GOP shapes) for tests.

#![forbid(unsafe_code)]

pub mod edl;
pub mod exact;
pub mod fastcut;
pub mod gop;
pub mod index;
pub mod plan;
pub mod project;
pub mod range;
pub mod recovery;
pub mod savesafe;
pub mod smart;
pub mod testkit;
pub mod time;
