//! EXPERIMENTAL measurement harness (P01-0). It measures *test processes*; it is not part of MomentForge and its
//! results must never be attributed to the future application.
//!
//! * [`win`] and [`gpu`] contain all `unsafe` (listed in docs/UNSAFE_INVENTORY.md);
//! * everything else is safe code (`deny(unsafe_code)` at the crate level).

#![deny(unsafe_code)]

pub mod analysis;
pub mod cli;
pub mod csvio;
#[allow(unsafe_code)]
pub mod gpu;
pub mod json;
pub mod sampler;
pub mod scenarios;
pub mod stats;
#[allow(unsafe_code)]
pub mod win;
