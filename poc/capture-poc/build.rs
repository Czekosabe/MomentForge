// Build script of the EXPERIMENTAL capture PoC (Task 006, P01-D).
//
// The `*-dgpu` binaries export the documented NVIDIA Optimus hint `NvOptimusEnablement` (and the AMD equivalent) so that the
// drivers treat THAT process as one that wants the discrete GPU. MEASURED on this hybrid laptop (D02):
//  * WITHOUT the hint a process runs on the integrated AMD GPU: "AMDh264Encoder" activates, but "NVIDIA H.264 Encoder MFT" fails
//    with E_UNEXPECTED (0x8000FFFF) although the native NVENC library works;
//  * WITH the hint the NVIDIA MFT activates and the AMD MFT fails with E_OUTOFMEMORY (0x8007000E).
// So the process GPU preference selects which vendor's Media Foundation encoder can be created. The hint is a per-process
// code-level request: it changes NO Windows setting and NO global GPU preference. Therefore two binaries exist per tool.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for bin in ["mf-encode-dgpu", "mf-worker-dgpu"] {
        println!("cargo:rustc-link-arg-bin={bin}=/EXPORT:NvOptimusEnablement,DATA");
        println!(
            "cargo:rustc-link-arg-bin={bin}=/EXPORT:AmdPowerXpressRequestHighPerformance,DATA"
        );
    }
}
