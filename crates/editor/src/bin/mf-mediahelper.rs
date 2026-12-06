//! The media helper process (FFI-ISO-01, ADR 0035). It opens the source file with the FFmpeg libraries so that the editor process does not: a crash or a
//! hang inside a demuxer then ends this process (which the editor started in a Job Object with limits), not the editor.
//!
//!   mf-mediahelper scan  --ffmpeg-dir D --input F --max-packets N       prints the scan as lines (see `editor::helperproto`)
//!   mf-mediahelper remux --ffmpeg-dir D --job FILE                      copies the packets named by the job file; prints PROG / RPT / DONE lines
//!
//! It has no other capability: it reads the files named on its command line and writes the one output the job names. It is not a sandbox.

#![forbid(unsafe_code)]

use std::io::Write as _;
use std::path::PathBuf;

use editor::helperproto::{MAX_JOB_BYTES, hex, job_from_text, report_to_lines, scan_to_lines};
use player_ffmpeg::{Ffmpeg, FfmpegOptions, HwMode};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn fail(msg: &str) -> ! {
    println!("ERR {}", hex(msg));
    let _ = std::io::stdout().flush();
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().cloned() else {
        fail("missing command (scan|remux)");
    };
    let Some(dir) = arg(&args, "--ffmpeg-dir") else {
        fail("--ffmpeg-dir is required");
    };
    let ff = match Ffmpeg::load(&FfmpegOptions {
        dir: PathBuf::from(dir),
        hw: HwMode::Software,
    }) {
        Ok(f) => f,
        Err(e) => fail(&format!("cannot load the media libraries: {e}")),
    };
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::with_capacity(1 << 20, stdout.lock());
    match cmd.as_str() {
        "scan" => {
            let Some(input) = arg(&args, "--input") else {
                fail("--input is required");
            };
            let max: usize = arg(&args, "--max-packets")
                .and_then(|v| v.parse().ok())
                .unwrap_or(editor::facts::MAX_SCAN_PACKETS);
            match ff.scan(&input, &|| false, max) {
                Ok(scan) => {
                    for l in scan_to_lines(&scan) {
                        if writeln!(out, "{l}").is_err() {
                            std::process::exit(1);
                        }
                    }
                    if out.flush().is_err() {
                        std::process::exit(1);
                    }
                }
                Err(e) => {
                    drop(out);
                    fail(&e);
                }
            }
        }
        "remux" => {
            let Some(path) = arg(&args, "--job") else {
                fail("--job is required");
            };
            let text = match std::fs::metadata(&path) {
                Ok(m) if m.len() <= MAX_JOB_BYTES => std::fs::read_to_string(&path),
                Ok(_) => fail("the job file is too large"),
                Err(e) => fail(&format!("cannot read the job file: {e}")),
            };
            let job = match text
                .map_err(|e| e.to_string())
                .and_then(|t| job_from_text(&t))
            {
                Ok(j) => j,
                Err(e) => fail(&format!("bad job file: {e}")),
            };
            let mut last = -1.0f32;
            let res = ff.remux(&job, &|| false, &mut |f| {
                // at most ~100 progress lines
                if f - last >= 0.01 || f >= 1.0 {
                    last = f;
                    let _ = writeln!(out, "PROG {f:.4}");
                    let _ = out.flush();
                }
            });
            match res {
                Ok(r) => {
                    for l in report_to_lines(&r) {
                        let _ = writeln!(out, "{l}");
                    }
                    let _ = out.flush();
                }
                Err(e) => {
                    let _ = out.flush();
                    drop(out);
                    fail(&e);
                }
            }
        }
        other => fail(&format!("unknown command '{other}'")),
    }
}
