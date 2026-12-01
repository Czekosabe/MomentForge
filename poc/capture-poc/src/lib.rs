//! EXPERIMENTAL P01-A capture proof of concept (not MomentForge). All COM/WinRT access goes through the `windows` crate;
//! the `unsafe` blocks are the thin FFI calls listed in docs/UNSAFE_INVENTORY.md.

#![deny(unsafe_op_in_unsafe_fn)]
#![deny(unsafe_code)] // modules that need FFI opt in with their own #![allow(unsafe_code)]

pub mod compare;
pub mod criteria;
pub mod dxgi_dup;
pub mod encode_pipeline;
pub mod gpuinfo;
pub mod handles;
pub mod identity;
pub mod ids;
pub mod ipc;
pub mod isolation;
pub mod lifecycle;
pub mod mfenc;
pub mod nv12;
pub mod phases;
pub mod probe;
pub mod scene;
pub mod scheduler;
pub mod source;
pub mod stream_stats;
pub mod supervisor;
pub mod texpool;
pub mod wgc;
pub mod worker;
