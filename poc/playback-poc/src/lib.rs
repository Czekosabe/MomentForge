//! EXPERIMENTAL (P01-G, Task 007): playback and multitrack-audio proof of concept.
//!
//! Backend of this PoC: the Windows **Media Foundation Source Reader** (no new native library, no new licence; see
//! `docs/adr/0010-playback-backend-poc.md`). Layers, deliberately separated: demux+decode (`media`), playback clock (`clock`), audio mixer
//! (`mixer`), "renderer" (`sink`: GPU colour conversion to an off-screen target, no window) and control (`player`).
//!
//! Safe modules: `clock`, `mixer`, `container`, `live`. Modules with COM/FFI: `media`, `sink`, `sysinfo`.

#![deny(unsafe_code)]

pub mod clock;
pub mod container;
pub mod live;
pub mod media;
pub mod mfprobe;
pub mod mixer;
pub mod player;
pub mod sink;
pub mod sysinfo;
