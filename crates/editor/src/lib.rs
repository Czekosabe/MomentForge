//! MomentForge editor glue (Phase 04-A, Task 013).
//!
//! * [`facts`] — turns a packet scan of a recording into the packet indexes the edit core plans on.
//! * [`job`] — turns a fast-save plan into FFmpeg stream-copy jobs (one per output file) and estimates their size.
//! * [`exact`] — exact (re-encoding) save: filter graph, helper process, planned format, bounded size estimate.
//! * [`verify_exact`] — read-back check of an exact-save file before it is published.
//! * [`jobs`] — owner identity and the look at what interrupted saves left behind (recovery registry).
//! * [`verify`] — re-reads a written file and checks it against the plan (counts, key frame, exact timestamps).
//! * [`disk`] — free space of the target volume (the only `unsafe` of this crate, see `docs/UNSAFE_INVENTORY.md`).
//! * [`save`] — the whole "cut and save" flow on top of `edit_core::savesafe`.
//! * [`describe`] — plain-language text of a plan: the real boundaries and their difference from the selection.

#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod describe;
pub mod disk;
pub mod exact;
pub mod export;
pub mod facts;
pub mod helperguard;
pub mod helperproto;
pub mod isolated;
pub mod job;
pub mod jobs;
pub mod save;
pub mod timeline_thumbs;
pub mod timeline_wave;
pub mod verify;
pub mod verify_exact;
