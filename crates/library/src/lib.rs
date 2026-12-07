//! MomentForge media library (Phase 02-A): storage, scanner, queries, thumbnails and background services — everything except the window and
//! the media backend. Safe Rust; the only native code is SQLite (bundled amalgamation, through `rusqlite`).
#![forbid(unsafe_code)]

pub mod db;
pub mod identity;
pub mod organize;
pub mod paths;
pub mod projects;
pub mod query;
pub mod rules;
pub mod scanner;
pub mod service;
pub mod synth;
pub mod thumbs;
pub mod views;
pub mod watch;

pub use db::{ClipState, FolderInfo, FolderState, Library, LibraryError, Migration, Result};
pub use query::{ClipQuery, ClipRow, GameFilter, Reader, SortKey};
pub use scanner::{ScanOptions, ScanOutcome, ScanProgress, ScanReport};
