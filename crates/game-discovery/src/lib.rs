//! MomentForge Game Discovery (Task 025).
//!
//! Read-only detection of running games and local discovery of installed games. **Nothing here captures, injects, elevates, hooks a game
//! or talks to the network.** The only inputs are: the process list, the top-level window list and the foreground window (all through ordinary
//! user-level Win32 queries), and a few local launcher manifest files that the user's account can already read.
//!
//! Layers (each testable without a game and, except [`win`], without Windows):
//! * [`model`] — plain data: process identity (PID **and** creation time), processes, windows, snapshots.
//! * [`paths`] — case/separator-insensitive path comparison with directory-boundary semantics.
//! * [`rules`] — user rules and profiles (policies, an absolute block list that wins over everything), versioned text persistence.
//! * [`builtin`] — closed tables: launchers, helpers, system/browser/media tools, library path conventions, Minecraft evidence.
//! * [`classify`] — snapshot + rules + installed games → candidates with evidence, policy and explicit notes for unsupported cases.
//! * [`tracker`] — sessions over time (stability, PID reuse, restarts, hysteresis) and the deterministic active-source selection.
//! * [`installed`] — Steam and Epic adapters over an injectable file system (formats verified on a real installation; others reported as unsupported).
//! * [`win`] — the only module with `unsafe`: the Windows snapshot source (see `docs/UNSAFE_INVENTORY.md`).
#![deny(unsafe_code)]

pub mod builtin;
pub mod classify;
pub mod installed;
pub mod json;
pub mod model;
pub mod paths;
pub mod rules;
pub mod tracker;
#[allow(unsafe_code)]
pub mod win;

pub use classify::{Candidate, Classification, Classifier, Evidence, Kind, Note};
pub use model::{ProcessIdentity, ProcessInfo, Rect, Snapshot, WindowInfo};
pub use rules::{Policy, Rule, RuleSet};
pub use tracker::{Event, Selection, Tracker, TrackerConfig};
