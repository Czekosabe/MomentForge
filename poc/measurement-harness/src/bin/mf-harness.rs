//! `mf-harness` binary (EXPERIMENTAL, P01-0). See `mf-harness help`.

#![forbid(unsafe_code)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(mf_harness::cli::main_harness(&args));
}
