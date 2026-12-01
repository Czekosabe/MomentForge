//! `mf-worker-dgpu` — `mf-worker` that requests the discrete GPU through the exported Optimus hints (see build.rs).

#![allow(unsafe_code)] // only the two exported GPU-preference hints below; plain integers, no pointers (SAFETY: nothing is dereferenced)

/// NVIDIA Optimus hint (exported by `build.rs`).
// SAFETY: `no_mangle` only fixes the symbol name so that the driver can find it; the value is a plain integer that nothing dereferences.
#[unsafe(no_mangle)]
pub static NvOptimusEnablement: u32 = 1;
/// AMD equivalent of the hint above.
// SAFETY: as above (symbol name only, plain integer).
#[unsafe(no_mangle)]
pub static AmdPowerXpressRequestHighPerformance: u32 = 1;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(capture_poc::worker::main(&args));
}
