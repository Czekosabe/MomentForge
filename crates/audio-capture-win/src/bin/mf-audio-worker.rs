#![forbid(unsafe_code)]
//! The audio recording worker (Task 029): verifies every audio source, captures each one into its own track and records them with a picture source through
//! the recording core.
//!
//! ```text
//! mf-audio-worker --ffmpeg <ffmpeg.exe> --out <new folder> --allow <sha256> [--allow ..]
//!                 (--src-label L --src-pid P --src-created FILETIME --src-exe PATH --src-sha SHA256)+     one group per track, in track order
//!                 [--seconds 10] [--fps 30] [--video synthetic|window] [--w 640 --h 360]
//!                 [--win-pid P --win-hwnd H --win-created FILETIME --win-nonce N] [--encoder nvenc|amf|openh264] [--kbps 4000] [--queue-packets 512]
//!                 [--sim-source SPEC]... [--no-drift-correction] [--no-placement-smoothing]
//! ```
//! Task 030: `--sim-source` adds a track from a fully SIMULATED source with its own clock (`recording_core::audio_sim`; the spec is documented there),
//! after the captured tracks - the controlled stand-in for an independent clock and for faults; its markers run on QPC. `--no-drift-correction` records
//! with placement only (the control measurement of the correction).
//! Task 031: `--no-placement-smoothing` writes placement events as hard cuts (the comparison measurement of L-240; smoothing is on by default).
//! The parent of this worker is the controller: every source must be a child of it (controlled origin). Control: one line `STOP` on stdin ends the
//! recording in an orderly way (end of stdin too). Output: `REFUSED <why>` (nothing recorded), `STARTED pid=..`, `ENDED <json>`. Exit code: 0 = finished
//! without a fault and every track accounted, 1 = ended with a fault, 2 = bad command line, 3 = refused.

use audio_capture_win::identity::{self, Allowlist, AudioTarget};
use audio_capture_win::loopback::{
    DEFAULT_BUFFER_HNS, DEFAULT_QUEUE_PACKETS, LoopbackConfig, ProcessLoopbackFeed,
};
use audio_capture_win::synthetic_video::ClockFeed;
use audio_capture_win::{arg_value, arg_values, json_str, track_json};
use recording_core::audio::AudioFeed;
use recording_core::encode::VideoEncoderKind;
use recording_core::feed::FrameFeed;
use recording_core::pipeline::{SyntheticConfig, run_live_with_audio};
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
    let ffmpeg = PathBuf::from(req("--ffmpeg")?);
    let out_dir = PathBuf::from(req("--out")?);
    let seconds: u64 = num(args, "--seconds", 10)?;
    if seconds == 0 || seconds > 300 {
        return Err("--seconds must be 1..=300 (the authorised longest run)".into());
    }
    let fps_n: u32 = num(args, "--fps", 30)?;
    let fps = Fps::new(fps_n, 1).map_err(|e| e.to_string())?;
    let encoder = match arg_value(args, "--encoder").as_deref().unwrap_or("nvenc") {
        "nvenc" => VideoEncoderKind::Nvenc,
        "amf" => VideoEncoderKind::Amf,
        "openh264" => VideoEncoderKind::OpenH264,
        other => return Err(format!("unknown encoder {other:?}")),
    };
    let hashes = arg_values(args, "--allow");
    // the authorisation of Task 029 covers only MomentForge's own test generator: the worker itself refuses any other hash (independent review - the
    // allow-list must not depend on the caller alone)
    let gen_exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("mf-audiogen.exe")))
        .ok_or("the folder of the worker is unknown")?;
    let gen_sha = player_ffmpeg::sha256::sha256_file(&gen_exe)
        .map_err(|e| format!("hash of {}: {e}", gen_exe.display()))?;
    if hashes.iter().any(|h| !h.eq_ignore_ascii_case(&gen_sha)) {
        return Err(
            "--allow: only the test generator next to the worker (mf-audiogen.exe) is authorised"
                .into(),
        );
    }
    let allow = Allowlist::new(hashes);
    if allow.is_empty() {
        return Err("--allow: at least one authorised executable hash is required".into());
    }
    let (labels, pids, createds, exes, shas) = (
        arg_values(args, "--src-label"),
        arg_values(args, "--src-pid"),
        arg_values(args, "--src-created"),
        arg_values(args, "--src-exe"),
        arg_values(args, "--src-sha"),
    );
    let n = labels.len();
    let sims = arg_values(args, "--sim-source");
    if (n == 0 && sims.is_empty())
        || [pids.len(), createds.len(), exes.len(), shas.len()]
            .iter()
            .any(|l| *l != n)
    {
        return Err(
            "every source needs --src-label, --src-pid, --src-created, --src-exe and --src-sha"
                .into(),
        );
    }
    let Some(controller) = identity::parent_of_current() else {
        println!("REFUSED the controlling process (the parent of this worker) is not known");
        return Ok(ExitCode::from(3));
    };
    let queue_packets: usize = num(args, "--queue-packets", DEFAULT_QUEUE_PACKETS)?;
    let buffer_hns: i64 = num(args, "--buffer-hns", DEFAULT_BUFFER_HNS)?;
    let mut feeds: Vec<Box<dyn AudioFeed>> = Vec::new();
    let mut targets: Vec<AudioTarget> = Vec::new();
    for i in 0..n {
        let target = AudioTarget {
            pid: pids[i].parse().map_err(|_| "--src-pid: invalid number")?,
            created: createds[i]
                .parse()
                .map_err(|_| "--src-created: invalid number")?,
            exe: PathBuf::from(&exes[i]),
            sha256: shas[i].clone(),
        };
        // the same process (tree) twice would record the same audio twice: refused
        if pids[..i].contains(&pids[i]) {
            println!("REFUSED the same source process is named for two tracks");
            return Ok(ExitCode::from(3));
        }
        targets.push(target.clone());
        feeds.push(Box::new(ProcessLoopbackFeed::new(LoopbackConfig {
            label: labels[i].clone(),
            target,
            allow: allow.clone(),
            controller,
            queue_packets,
            buffer_hns,
        })));
    }
    // overlapping trees would record the same audio on two tracks: no source may lie in the tree of another one (the controlled-origin rule already
    // implies it - every source is a child of the controller - and this checks it explicitly before anything is activated)
    let mut cache = identity::HashCache::default();
    for (i, t) in targets.iter().enumerate() {
        match identity::check(t, &allow, controller, &mut cache) {
            Err(e) => {
                println!("REFUSED source {}: {e}", labels[i]);
                return Ok(ExitCode::from(3));
            }
            Ok(tree) => {
                if let Some(other) = targets
                    .iter()
                    .enumerate()
                    .find(|(j, o)| *j != i && tree.members.contains(&o.pid))
                {
                    println!(
                        "REFUSED the tree of source {} contains source {}",
                        labels[i], labels[other.0]
                    );
                    return Ok(ExitCode::from(3));
                }
            }
        }
    }
    // the simulated sources (after the captured ones); their markers run on QPC through one paired reading of both clocks
    let anchor = (
        std::time::Instant::now(),
        i128::from(capture_win::clock::qpc_ns()),
    );
    for spec in &sims {
        let spec = recording_core::audio_sim::SimSpec::parse(spec)?;
        feeds.push(Box::new(recording_core::audio_sim::SimFeed::new(
            spec,
            Some(anchor),
        )));
    }
    let n = feeds.len();
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                match line {
                    Ok(l) if l.trim() == "STOP" => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            stop.store(true, Ordering::Relaxed);
        });
    }
    let (video, w, h): (Box<dyn FrameFeed>, usize, usize) =
        match arg_value(args, "--video").as_deref().unwrap_or("synthetic") {
            "synthetic" => {
                let (w, h): (usize, usize) = (num(args, "--w", 640)?, num(args, "--h", 360)?);
                (
                    Box::new(StopFeed {
                        inner: ClockFeed::new(w, h, fps_n),
                        stop: Arc::clone(&stop),
                    }),
                    w,
                    h,
                )
            }
            "window" => {
                let spec = capture_win::identity::TargetSpec {
                    pid: req("--win-pid")?
                        .parse()
                        .map_err(|_| "--win-pid: invalid number")?,
                    hwnd: req("--win-hwnd")?
                        .parse()
                        .map_err(|_| "--win-hwnd: invalid number")?,
                    created: req("--win-created")?
                        .parse()
                        .map_err(|_| "--win-created: invalid number")?,
                    nonce: req("--win-nonce")?,
                };
                // Task 033: the picture of the test window is opened through the common source model (selection, grant, start)
                match capture_win::source_window::start_own_test_window(&spec, Arc::clone(&stop)) {
                    Ok((_slot, f)) => {
                        let Some((w, h)) = f.picture_size() else {
                            println!("REFUSED start: the backend did not report the picture size");
                            return Ok(ExitCode::from(3));
                        };
                        (f, w as usize, h as usize)
                    }
                    Err(e) => {
                        println!("REFUSED {e}");
                        return Ok(ExitCode::from(3));
                    }
                }
            }
            other => return Err(format!("unknown --video {other:?}")),
        };
    let cfg = SyntheticConfig {
        ffmpeg,
        out_dir,
        session: arg_value(args, "--session").unwrap_or_else(|| "audio".into()),
        width: w,
        height: h,
        fps,
        total_frames: seconds * u64::from(fps_n),
        video_kbps: num(args, "--kbps", 4000)?,
        encoder,
        audio_tracks: n as u32,
        sample_rate: recording_core::audio::RATE,
        paced: true,
        queue_capacity: num(args, "--queue", 8)?,
        skip_frames: vec![],
        outage: None,
        lost_grace_ms: 2000,
        crash_after_frames: None,
        helper_dies_after_frames: None,
        encoder_stall_ms: 0,
        encoder_ready_ms: 0,
        audio_write_limit_bytes: arg_value(args, "--audio-write-limit")
            .map(|v| v.parse())
            .transpose()
            .map_err(|_| "--audio-write-limit: invalid number")?,
        hold_writer_until_source_done: false,
        audio_drift_correction: !args.iter().any(|a| a == "--no-drift-correction"),
        // Task 031 (L-240): placement smoothing is on unless the comparison measurement of plain placement asks for it to be off
        audio_placement_smoothing: !args.iter().any(|a| a == "--no-placement-smoothing"),
    };
    println!("STARTED pid={} tracks={n} size={w}x{h}", std::process::id());
    let r = match run_live_with_audio(&cfg, video, feeds) {
        Ok(r) => r,
        Err(e) => {
            println!("REFUSED {e}");
            return Ok(ExitCode::from(3));
        }
    };
    let tracks: Vec<String> = r.audio_tracks.iter().map(track_json).collect();
    // the origin of the file's timeline on the QPC clock (ns): one paired reading of both clocks
    let origin_qpc_ns = r.origin.map(|o| {
        let (now, q) = (std::time::Instant::now(), capture_win::clock::qpc_ns());
        i128::from(q) - i128::try_from(now.saturating_duration_since(o).as_nanos()).unwrap_or(0)
    });
    println!(
        "ENDED {{\"report\":{},\"origin_qpc_ns\":{},\"video_ns\":{},\"audio_accounted\":{},\"detached\":{},\"tracks\":[{}],\"fault\":{}}}",
        capture_win::report_json(&r),
        origin_qpc_ns.map_or("null".into(), |v| v.to_string()),
        r.video_ns,
        r.audio_accounted(),
        audio_capture_win::loopback::detached(),
        tracks.join(","),
        r.fault.as_deref().map_or("null".into(), json_str)
    );
    let ok = r.complete() && r.audio_accounted() && r.stop_reason == Some(StopReason::UserRequest);
    Ok(ExitCode::from(u8::from(!ok)))
}

/// The synthetic picture source ends when STOP arrives (the window feed watches the same flag itself).
struct StopFeed {
    inner: ClockFeed,
    stop: Arc<AtomicBool>,
}

impl FrameFeed for StopFeed {
    fn binding(&self) -> recording_core::session::SourceBinding {
        self.inner.binding()
    }
    fn begin(
        &mut self,
        pool: Arc<recording_core::feed::BufferPool>,
    ) -> Result<(), recording_core::RecError> {
        self.inner.begin(pool)
    }
    fn next(&mut self, timeout: std::time::Duration) -> recording_core::feed::FeedEvent {
        if self.stop.load(Ordering::Relaxed) {
            return recording_core::feed::FeedEvent::End;
        }
        self.inner.next(timeout)
    }
    fn stats(&self) -> recording_core::feed::FeedStats {
        self.inner.stats()
    }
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
