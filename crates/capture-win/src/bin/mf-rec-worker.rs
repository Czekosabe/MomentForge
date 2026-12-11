#![forbid(unsafe_code)]
//! The recording worker (Task 027): verifies ONE target window, captures exactly that window and records it through the recording core.
//!
//! ```text
//! mf-rec-worker --ffmpeg <ffmpeg.exe> --out <new folder> --pid <pid> --hwnd <handle> --created <process creation FILETIME> --nonce <hex>
//!               [--seconds 30] [--fps 30] [--kbps 8000] [--encoder nvenc|amf|openh264] [--queue 8] [--grace-ms 2000] [--session name]
//! ```
//! Control: one line `STOP` on stdin ends the recording in an orderly way (end of stdin does the same). Output on stdout, one line each: `REFUSED <why>` (nothing
//! was created), `STARTED pid=.. size=WxH`, `ENDED <json report>`. Exit code: 0 = finished without any fault, 1 = ended with a fault or with a source
//! that was lost, 2 = bad command line, 3 = target refused. The worker never selects another window: a lost source ends the recording after the grace period.
//! It records no audio (Phase 06-C).

use capture_win::identity::TargetSpec;
use capture_win::wgc::WgcFeed;
use capture_win::{arg_value, report_json};
use recording_core::encode::VideoEncoderKind;
use recording_core::pipeline::{SyntheticConfig, run_live};
use recording_core::session::StopReason;
use recording_core::time::Fps;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn num<T: std::str::FromStr>(args: &[String], key: &str, default: T) -> Result<T, String> {
    match arg_value(args, key) {
        None => Ok(default),
        Some(v) => v
            .parse()
            .map_err(|_| format!("{key}: invalid number {v:?}")),
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let req = |k: &str| arg_value(args, k).ok_or_else(|| format!("{k} is required"));
    let spec = TargetSpec {
        pid: req("--pid")?.parse().map_err(|_| "--pid: invalid number")?,
        hwnd: req("--hwnd")?
            .parse()
            .map_err(|_| "--hwnd: invalid number")?,
        created: req("--created")?
            .parse()
            .map_err(|_| "--created: invalid number")?,
        nonce: req("--nonce")?,
    };
    let ffmpeg = PathBuf::from(req("--ffmpeg")?);
    let out_dir = PathBuf::from(req("--out")?);
    let seconds: u64 = num(args, "--seconds", 30)?;
    let fps_n: u32 = num(args, "--fps", 30)?;
    let fps = Fps::new(fps_n, 1).map_err(|e| e.to_string())?;
    let encoder = match arg_value(args, "--encoder").as_deref().unwrap_or("nvenc") {
        "nvenc" => VideoEncoderKind::Nvenc,
        "amf" => VideoEncoderKind::Amf,
        "openh264" => VideoEncoderKind::OpenH264,
        other => return Err(format!("unknown encoder {other:?}")),
    };
    if seconds == 0 || seconds > 300 {
        return Err("--seconds must be 1..=300 (the authorised longest run)".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines() {
                match line {
                    Ok(l) if l.trim() == "STOP" => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            stop.store(true, Ordering::Relaxed); // STOP or end of input: an orderly stop either way
        });
    }
    // `--trace <file>`: a bounded per-picture trace of the pipeline (a measurement aid, off by default)
    let trace_path = arg_value(args, "--trace").map(PathBuf::from);
    if trace_path.is_some() {
        capture_win::clock::enable_trace();
    }
    // the probe of the encoder helper and of this process (only with the trace; Task 028 round 2)
    let probe_stop = Arc::new(AtomicBool::new(false));
    let probe = capture_win::probe::spawn(Arc::clone(&probe_stop));
    let feed = match WgcFeed::open(&spec, Arc::clone(&stop)) {
        Ok(f) => f,
        Err(e) => {
            println!("REFUSED {e}");
            return Ok(ExitCode::from(3));
        }
    };
    let (w, h) = feed.size();
    let cfg = SyntheticConfig {
        ffmpeg,
        out_dir,
        session: arg_value(args, "--session").unwrap_or_else(|| "capture".into()),
        width: w as usize,
        height: h as usize,
        fps,
        total_frames: seconds * u64::from(fps_n),
        video_kbps: num(args, "--kbps", 8000)?,
        encoder,
        audio_tracks: 0,
        sample_rate: 48_000,
        paced: true,
        queue_capacity: num(args, "--queue", 8)?,
        skip_frames: vec![],
        outage: None,
        lost_grace_ms: num(args, "--grace-ms", 2000)?,
        crash_after_frames: None,
        helper_dies_after_frames: None,
        encoder_stall_ms: 0,
        audio_write_limit_bytes: None,
        hold_writer_until_source_done: false,
        audio_drift_correction: true,
        audio_placement_smoothing: true,
    };
    println!("STARTED pid={} size={w}x{h}", std::process::id());
    let r = run_live(&cfg, Box::new(feed)).map_err(|e| e.to_string());
    probe_stop.store(true, Ordering::Relaxed);
    if let Some(h) = probe {
        let _ = h.join();
    }
    // the per-picture trace (test sources only, Task 028) is written once, after the recording ended - also when it ended with an error
    if let Some(p) = &trace_path
        && let Err(e) = recording_core::trace::write_csv(p)
    {
        eprintln!("the trace could not be written: {e}");
    }
    let r = r?;
    println!("ENDED {}", report_json(&r));
    let ok = r.complete() && r.stop_reason == Some(StopReason::UserRequest);
    Ok(ExitCode::from(u8::from(!ok)))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
