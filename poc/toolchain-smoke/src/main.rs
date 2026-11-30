//! `toolchain-smoke` — EXPERIMENTAL probe of the build chain (P01-0). Not the first version of MomentForge.
//!
//! Usage: `toolchain-smoke [--exit-code N]`
//! Prints `key=value` facts; exit code 0 when all required facts hold (or the requested code with `--exit-code`).

#![forbid(unsafe_code)]

use std::process::ExitCode;

use toolchain_smoke::{collect_facts, facts_ok};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut forced: Option<u8> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--exit-code" => match args.next().and_then(|v| v.parse::<u8>().ok()) {
                Some(code) => forced = Some(code),
                None => {
                    eprintln!("--exit-code needs a value 0..=255");
                    return ExitCode::from(64);
                }
            },
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::from(64);
            }
        }
    }
    let facts = collect_facts();
    for f in &facts {
        println!("{}={}", f.key, f.value);
    }
    let ok = facts_ok(&facts);
    println!("smoke_ok={ok}");
    if let Some(code) = forced {
        return ExitCode::from(code);
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
