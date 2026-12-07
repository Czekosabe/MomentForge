//! `mf-gopproof` — runs the access-point proof of `playback_poc::gop` on files and prints one JSON object per file (Task 021, GOP-PROOF-01). EXPERIMENTAL.
//!
//! Usage: `mf-gopproof FILE...`. Reads container metadata and a few bytes per sync sample; never decodes, never writes, prints no file names or hashes
//! (the label is the argument index, so output can be kept as anonymised evidence).

#![deny(unsafe_code)]

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use edit_core::gop::{AccessProof, prove_access_points};

fn main() {
    let cancel = AtomicBool::new(false);
    let files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() {
        eprintln!("mf-gopproof: no files");
        std::process::exit(2);
    }
    for (i, f) in files.iter().enumerate() {
        let t = Instant::now();
        let r = prove_access_points(Path::new(f), &cancel);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        match r {
            AccessProof::ClosedIdr { samples, sync } => println!(
                "{{\"i\":{i},\"proven\":true,\"samples\":{samples},\"sync\":{sync},\"ms\":{ms:.2}}}"
            ),
            AccessProof::NotProven(why) => println!(
                "{{\"i\":{i},\"proven\":false,\"why\":\"{}\",\"ms\":{ms:.2}}}",
                format!("{why:?}").replace('"', "'")
            ),
        }
    }
}
