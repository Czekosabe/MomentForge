//! Integration test: runs the real compiled binary (debug or release, whichever cargo built for this test run).

use std::process::Command;

fn run(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_toolchain-smoke"))
        .args(args)
        .output()
        .expect("spawn smoke binary");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn binary_runs_and_reports_x64_msvc() {
    let (code, stdout) = run(&[]);
    assert_eq!(code, 0, "stdout: {stdout}");
    assert!(stdout.contains("target_arch=x86_64"), "{stdout}");
    assert!(stdout.contains("target_env_msvc=true"), "{stdout}");
    assert!(stdout.contains("pe_machine=0x8664"), "{stdout}");
    assert!(stdout.contains("smoke_ok=true"), "{stdout}");
}

#[test]
fn exit_codes_are_propagated() {
    assert_eq!(run(&["--exit-code", "0"]).0, 0);
    assert_eq!(run(&["--exit-code", "7"]).0, 7);
    assert_eq!(run(&["--exit-code", "255"]).0, 255);
}

#[test]
fn invalid_arguments_return_usage_error() {
    assert_eq!(run(&["--bogus"]).0, 64);
    assert_eq!(run(&["--exit-code"]).0, 64);
    assert_eq!(run(&["--exit-code", "300"]).0, 64);
}
