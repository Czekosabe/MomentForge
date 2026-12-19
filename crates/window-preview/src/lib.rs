//! Window preview of the picker (Task 044, REQ-PRV-01..04, ADR 0073): ONE native DWM thumbnail of the window the user selected.
//!
//! * [`model`] - the pure part: aspect-preserving fit, the states shown to the user, the rules of the controller. No `unsafe`.
//! * [`controller`] - the state machine that owns the single registration, driven once per UI frame; generic over a [`controller::ThumbnailBackend`], so every
//!   rule (at most one thumbnail, release on close, stale source, minimized, protected, no fallback) is tested on a fake backend.
//! * [`sys`] - the thin Win32 layer (`DwmRegisterThumbnail` and friends). The only `unsafe` of the crate; each block carries a SAFETY comment and is listed in
//!   `docs/UNSAFE_INVENTORY.md`.
//!
//! What this crate never does: capture, read or save a picture (DWM composes the thumbnail, the application receives no pixels), record audio, touch the
//! recording source selection, choose another window or fall back to the desktop. A window that is closed, minimized, protected from capture or not
//! registrable is reported as unavailable - nothing else is shown in its place.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod controller;
pub mod identity;
pub mod model;
pub mod sys;

pub use controller::{BackendError, PreviewController, PreviewTarget, ThumbnailBackend};
pub use identity::{Identity, LiveFacts, facts_token, judge};
pub use model::{PanelRect, PreviewState, Reason, fit_rect, panel_from_points};
pub use sys::FactsProvider;
