//! The first sample of a working pipeline (Task 049): a live synthetic source -> the real FFmpeg session -> a 15 s clip -> decoded independently.
//! Only synthetic material is generated; nothing is captured.
mod common;

use replay_engine::synth::SynthProvider;
use replay_engine::verify::{check_sequence, read_frames};
use replay_engine::{Engine, EngineState};
use std::time::{Duration, Instant};

#[test]
#[ignore = "starts the real FFmpeg/NVENC for ~30 s; run by scripts/test-replay-engine.ps1 (release)"]
fn a_live_synthetic_source_gives_a_15_second_clip_while_the_encoder_keeps_running() {
    let work = common::work_dir("first");
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let cfg = common::config(&work.join("buffer"), &library, &call_log);
    let ffmpeg = cfg.ffmpeg.clone();
    let (prov, ctl) = SynthProvider::new(
        1920,
        1080,
        60,
        3,
        Some(60 * 34),
        Duration::from_millis(1500),
        7,
    );
    let prov = prov.with_noise_rows(270);
    let engine = Engine::start(cfg, Box::new(prov)).expect("start");
    let pid0 = engine.stats().encoder_pid;
    // run until 24 s of material exist, then the command
    let origin = engine.origin();
    while Instant::now() < origin + Duration::from_secs(24) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let before = engine.stats();
    let accepted = Instant::now();
    let h = engine
        .request_save(accepted, Duration::from_secs(15), &clips)
        .expect("accepted");
    let report = h.wait(Duration::from_secs(60)).expect("a report");
    let after = engine.stats();
    println!("REPORT {report:?}");
    println!("STATS before {before:?}\nSTATS after {after:?}");
    assert!(report.failure.is_none(), "{report:?}");
    let path = report.path.clone().expect("a clip");
    assert!(path.is_file());
    // the encoder was neither restarted nor stopped, and fragments kept arriving during and after the save
    assert_eq!(after.encoder_pid, pid0);
    assert_eq!(after.encoder_starts, 1);
    assert!(
        after.fragments_accepted > before.fragments_accepted,
        "fragments keep arriving"
    );
    assert!(matches!(engine.state(), EngineState::Running));
    // independent decode: contiguous numbers, no repeats, no gaps
    let frames = read_frames(&ffmpeg, &path, Some(&call_log)).expect("decode");
    let seq = check_sequence(&frames);
    println!("SEQ {seq:?} markers {}", ctl.marker_log().len());
    assert_eq!(seq.unreadable, 0);
    assert_eq!((seq.gaps, seq.repeats, seq.out_of_order), (0, 0, 0));
    assert_eq!(frames.len() as u64, report.video_samples);
    assert!(
        frames.len() >= 14 * 60 && frames.len() <= 15 * 60,
        "{}",
        frames.len()
    );
    let stop = engine.stop(Duration::from_secs(20));
    println!("STOP {stop:?}");
    assert_eq!(stop.encoder_exit_code, Some(0));
    assert_eq!(stop.leftover_files, 0);
    assert!(
        path.is_file(),
        "the published clip survives the end of the session"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&clips)
        .expect("clips")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        leftovers.len(),
        1,
        "only the finished clip is in the library folder: {leftovers:?}"
    );
}
