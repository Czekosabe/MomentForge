//! `mf-target` — controlled test process for validating the harness (EXPERIMENTAL, P01-0).

#![forbid(unsafe_code)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(mf_harness::scenarios::main_target(&args));
}
