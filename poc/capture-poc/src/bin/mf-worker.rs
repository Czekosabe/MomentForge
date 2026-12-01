//! `mf-worker` — capture worker of the process-isolation model (Task 005, D-022; EXPERIMENTAL).
//!
//! Started only by `mf-supervisor`. Usage: see `capture_poc::worker`. Exit codes: 0 session ended with an explicit reason ·
//! 2 could not run · 64 usage. This variant runs on the system default (integrated) GPU preference; `mf-worker-dgpu` is the
//! same program that requests the discrete GPU (needed for the NVIDIA hardware encoder, see build.rs).

#![deny(unsafe_code)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(capture_poc::worker::main(&args));
}
