//! Prints what the access-point proof says about MP4 files (Task 024 diagnostics): `cargo run -p edit-core --example gop_probe -- file.mp4 ...`.
//! Read-only: the files are opened for reading and nothing else is touched.
use edit_core::gop::{prove_access_points, scan_access_points};
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn main() {
    let cancel = AtomicBool::new(false);
    for arg in std::env::args().skip(1) {
        let path = Path::new(&arg);
        let proof = prove_access_points(path, &cancel);
        match scan_access_points(path, &cancel) {
            Ok(map) => println!(
                "{arg}: proven={} samples={} sync={} unsafe_sync={} gradual={} first_faults={:?} class={:?}",
                proof.is_proven(),
                map.samples,
                map.sync,
                map.faults.len(),
                map.gradual.len(),
                &map.faults[..map.faults.len().min(3)],
                map.exact_seek_class()
            ),
            Err(e) => println!("{arg}: proven={} not scanned: {e:?}", proof.is_proven()),
        }
    }
}
