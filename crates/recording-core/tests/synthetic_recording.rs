//! End-to-end tests of the recording core on CONTROLLED SYNTHETIC sources (no screen, microphone or application is captured).
//! They start the pinned FFmpeg helper from `tools/ffmpeg-lgpl`; when it is not installed every test prints `NOT RUN` (never a silent pass).
//! Results are verified by decoding the finished files again and reading back the frame indices and audio clicks the sources put in.

use recording_core::encode::VideoEncoderKind;
use recording_core::pipeline::{SyntheticConfig, SyntheticReport, recover_segment, run_synthetic};
use recording_core::recovery::{self, Action, FileClass};
use recording_core::segments::{LedgerLimits, Phase, SegmentLedger};
use recording_core::session::State;
use recording_core::size::{StreamPlan, projected_bytes};
use recording_core::time::Fps;
use recording_core::verify::{
    VideoFacts, audio_clicks, find_pinned_ffmpeg, video_facts, video_facts_local,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const SR: u32 = 48_000;

fn tools() -> Option<(PathBuf, PathBuf)> {
    find_pinned_ffmpeg(Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// Far below one frame period (33.3 ms at 30 fps): an audio track assigned one frame off must fail. Measured skew in development: 0.000 ms.
const MAX_AV_SKEW_MS: f64 = 12.0;

fn has_nvidia() -> bool {
    Command::new("nvidia-smi")
        .arg("-L")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("mf-rec-it-{name}-{}", std::process::id()));
        if d.exists() && d.starts_with(std::env::temp_dir()) {
            let _ = std::fs::remove_dir_all(&d); // a leftover of an earlier run of THIS test with the same pid
        }
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // only the folder this test created under the temp directory, and not when the test failed (kept for diagnosis)
        if !std::thread::panicking() && self.0.starts_with(std::env::temp_dir()) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn cfg(
    ffmpeg: &Path,
    dir: &Path,
    kind: VideoEncoderKind,
    frames: u64,
    tracks: u32,
) -> SyntheticConfig {
    SyntheticConfig {
        ffmpeg: ffmpeg.to_path_buf(),
        out_dir: dir.to_path_buf(),
        session: "it".into(),
        width: 640,
        height: 360,
        fps: Fps::new(30, 1).unwrap_or_else(|_| unreachable!()),
        total_frames: frames,
        video_kbps: 3000,
        encoder: kind,
        audio_tracks: tracks,
        sample_rate: SR,
        paced: false,
        queue_capacity: 4,
        skip_frames: vec![],
        outage: None,
        lost_grace_ms: 1000,
        crash_after_frames: None,
        helper_dies_after_frames: None,
        encoder_stall_ms: 0,
        encoder_ready_ms: 0,
        audio_write_limit_bytes: None,
        hold_writer_until_source_done: false,
        audio_drift_correction: true,
        audio_placement_smoothing: true,
    }
}

/// Signed offsets (ms) between every audio click and the picture at the matching whole-second POSITION of the output (frame `k * fps`), per track.
/// Every click must have such a picture, otherwise the check would pass vacuously. (Position, not index: during an outage the picture is held.)
fn av_offsets_ms(v: &VideoFacts, clicks: &[Vec<f64>], fps: u64) -> Vec<Vec<f64>> {
    assert_eq!(
        v.pts.len(),
        v.indices.len(),
        "every decoded picture has a presentation time"
    );
    clicks
        .iter()
        .map(|track| {
            track
                .iter()
                .enumerate()
                .map(|(k, t)| {
                    let pos = k * fps as usize;
                    let pts = v
                        .pts
                        .get(pos)
                        .unwrap_or_else(|| panic!("no picture at output position {pos}"));
                    (t - pts) * 1000.0
                })
                .collect()
        })
        .collect()
}

fn max_abs(o: &[Vec<f64>]) -> Vec<f64> {
    o.iter()
        .map(|t| t.iter().fold(0.0, |m: f64, x| m.max(x.abs())))
        .collect()
}
fn assert_clean(r: &SyntheticReport) {
    assert!(r.fault.is_none(), "fault: {:?} | {}", r.fault, r.log_tail);
    assert!(r.finalized, "not finalised: {r:?}");
    assert_eq!(r.final_state, State::Finished);
    assert_eq!(r.encoder_exit, Some(0));
    assert_eq!(r.mux_exit, Some(0));
    assert!(!r.encoder_terminated);
}

fn assert_exact_sequence(v: &VideoFacts, frames: u64) {
    assert_eq!(v.codec, "h264");
    assert_eq!((v.width, v.height), (640, 360));
    let want: Vec<Option<u32>> = (0..frames as u32).map(Some).collect();
    assert_eq!(
        v.indices, want,
        "decoded frame indices differ from the plan"
    );
    assert_eq!(v.pts.len(), frames as usize);
    for w in v.pts.windows(2) {
        let d = w[1] - w[0];
        assert!((d - 1.0 / 30.0).abs() < 0.002, "frame spacing {d}");
    }
}

fn run_clean(kind: VideoEncoderKind, name: &str) {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|{name}|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new(name);
    let c = cfg(&ffmpeg, &s.0, kind, 90, 2);
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(
        (r.frames_written, r.frames_duplicated, r.frames_skipped),
        (90, 0, 0)
    );
    assert_eq!(
        r.frames_written - r.frames_duplicated,
        r.frames_offered - r.frames_dropped_in_queue
    );
    assert_eq!(r.audio_samples_per_track, 90 * u64::from(SR) / 30);

    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_exact_sequence(&v, 90);
    let clicks =
        audio_clicks(&ffmpeg, &ffprobe, &c.final_path(), SR).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(clicks.len(), 2, "two audio tracks");
    for (i, t) in clicks.iter().enumerate() {
        assert_eq!(t.len(), 3, "track {i} clicks {t:?}");
    }
    let offsets = av_offsets_ms(&v, &clicks, 30);
    println!("SYNTH|{name}|A/V offsets per track (ms, audio minus picture): {offsets:.3?}");
    let skew = max_abs(&offsets);
    for (i, s) in skew.iter().enumerate() {
        assert!(*s <= MAX_AV_SKEW_MS, "track {i}: A/V skew {s} ms");
    }

    // manifest and folder after finalising: one closed segment, no intermediates
    let (ledger, session) = SegmentLedger::load_manifest(
        &c.manifest_path(),
        LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(session, "it");
    let segs: Vec<_> = ledger.segments().collect();
    assert_eq!(segs.len(), 1);
    assert!(segs[0].closed && segs[0].bytes == r.final_bytes && segs[0].duration_ms == 3000);
    assert!(!c.part_path().exists());
    assert!(c.pcm_paths().iter().all(|p| !p.exists()));
    let items = recovery::scan(&s.0, Some(&ledger)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(items.len(), 1);
    assert_eq!(
        (items[0].class, recovery::action(&items[0])),
        (FileClass::Finalized, Action::None)
    );

    // size estimate (a sanity bound only; the accuracy is a measurement of a later step)
    let plan = StreamPlan {
        video_kbps: 3000,
        audio_kbps_per_track: 128,
        audio_tracks: 2,
    };
    let projected = projected_bytes(&plan, 3);
    println!(
        "SYNTH|{name}|size actual {} B vs projected {} B (ratio {:.2}); wall {} ms",
        r.final_bytes,
        projected,
        r.final_bytes as f64 / projected as f64,
        r.wall_ms
    );
    assert!(r.final_bytes > projected / 4 && r.final_bytes < projected * 3);
}

#[test]
fn clean_recording_with_the_software_encoder_matches_the_plan_exactly() {
    run_clean(VideoEncoderKind::OpenH264, "clean-openh264");
}

#[test]
fn clean_recording_with_the_hardware_encoder_matches_the_plan_exactly() {
    if !has_nvidia() {
        println!("SYNTH|clean-nvenc|BLOCKED|no NVIDIA device on this machine");
        return;
    }
    run_clean(VideoEncoderKind::Nvenc, "clean-nvenc");
}

#[test]
fn a_stalled_source_is_filled_with_repeats_and_audio_stays_in_sync() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|gaps|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("gaps");
    let mut c = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 90, 1);
    c.skip_frames = vec![10, 11, 12, 40, 88, 89]; // a gap of three, a single frame, and the tail
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(
        (r.frames_written, r.frames_duplicated, r.frames_skipped),
        (90, 6, 6)
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices.len(), 90, "the output keeps its fixed frame rate");
    // the repeated pictures carry the index of the last real frame before the gap
    let expect = |i: usize| -> u32 {
        match i {
            10..=12 => 9,
            40 => 39,
            88 | 89 => 87,
            n => n as u32,
        }
    };
    let want: Vec<Option<u32>> = (0..90).map(|i| Some(expect(i))).collect();
    assert_eq!(v.indices, want);
    let clicks =
        audio_clicks(&ffmpeg, &ffprobe, &c.final_path(), SR).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(clicks.len(), 1, "one audio track");
    assert_eq!(clicks[0].len(), 3, "3 s of audio: clicks at 0, 1 and 2 s");
    let offsets = av_offsets_ms(&v, &clicks, 30);
    println!("SYNTH|gaps|A/V offsets per track (ms, audio minus picture): {offsets:.3?}");
    let skew = max_abs(&offsets);
    assert!(skew.iter().all(|s| *s <= MAX_AV_SKEW_MS), "{skew:?}");
}

#[test]
fn many_audio_tracks_are_all_kept_and_distinct() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|tracks|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("tracks");
    let c = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 60, 6);
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    let clicks =
        audio_clicks(&ffmpeg, &ffprobe, &c.final_path(), SR).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        clicks.len(),
        6,
        "no artificial limit on the number of tracks: six in, six out"
    );
    for t in &clicks {
        assert_eq!(t.len(), 2, "{t:?}");
    }
}

#[test]
fn a_crash_leaves_a_part_file_that_can_be_rebuilt_into_a_playable_mp4() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|crash|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("crash");
    let mut c = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 150, 1);
    c.crash_after_frames = Some(100);
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert!(r.crashed && !r.finalized);
    assert!(c.part_path().exists() && !c.final_path().exists());

    // what the next start of the application sees
    let (ledger, _) = SegmentLedger::load_manifest(
        &c.manifest_path(),
        LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let before = recovery::scan(&s.0, Some(&ledger)).unwrap_or_else(|e| panic!("{e}"));
    let part = before
        .iter()
        .find(|i| i.file == "seg-000000.mp4.part")
        .unwrap_or_else(|| panic!("{before:?}"));
    assert_eq!(
        (part.class, recovery::action(part)),
        (FileClass::Unfinished, Action::RemuxPart)
    );
    assert!(before.iter().any(|i| i.class == FileClass::Sidecar));

    let (out, exit) = recover_segment(&c, &s.0).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(exit, Some(0));
    assert!(
        c.part_path().exists(),
        "recovery must not remove the unfinished file"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &out).unwrap_or_else(|e| panic!("{e}"));
    let n = v.indices.len();
    println!("SYNTH|crash|recovered {n} of 100 written frames");
    assert!((30..=100).contains(&n), "recovered {n} frames");
    let want: Vec<Option<u32>> = (0..n as u32).map(Some).collect();
    assert_eq!(
        v.indices, want,
        "the recovered video is a clean prefix of the recording"
    );
    let clicks = audio_clicks(&ffmpeg, &ffprobe, &out, SR).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(clicks.len(), 1);
    assert!(!clicks[0].is_empty());
    // recovering twice must refuse to overwrite
    assert!(recover_segment(&c, &s.0).is_err());
}

#[test]
fn a_dying_helper_is_reported_and_the_data_is_kept() {
    let Some((ffmpeg, _)) = tools() else {
        println!("SYNTH|helper-death|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("death");
    let mut c = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 300, 1);
    c.helper_dies_after_frames = Some(50);
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert!(r.fault.is_some(), "a dead helper must be reported");
    // L-212: the CAUSE is stated (the helper ended), not just "some fault"
    let cause = format!("{:?}", r.fault).to_lowercase();
    assert!(
        cause.contains("helper") || cause.contains("encoder") || cause.contains("pipe"),
        "the fault must name the helper or its pipe: {:?}",
        r.fault
    );
    assert!(
        !r.finalized && !c.final_path().exists(),
        "no final file may be published"
    );
    assert_eq!(r.final_state, State::Failed);
    assert!(
        r.frames_written < 300,
        "the recorder stopped instead of pretending: {}",
        r.frames_written
    );
    assert!(c.part_path().exists(), "what was recorded stays on disk");
    assert!(c.pcm_paths().iter().all(|p| p.exists()));
}

#[test]
fn a_missing_helper_is_an_error_and_creates_no_final_file() {
    let s = Scratch::new("nohelper");
    let c = cfg(
        &std::env::temp_dir().join("mf-no-such-ffmpeg.exe"),
        &s.0,
        VideoEncoderKind::OpenH264,
        10,
        1,
    );
    assert!(run_synthetic(&c).is_err());
    assert!(!c.final_path().exists());
}

#[test]
fn an_existing_recording_folder_is_never_reused() {
    let Some((ffmpeg, _)) = tools() else {
        println!("SYNTH|reuse|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("reuse");
    let c = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 30, 0);
    let first = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&first);
    let bytes = std::fs::read(c.final_path()).unwrap_or_default();
    assert!(run_synthetic(&c).is_err());
    assert_eq!(
        std::fs::read(c.final_path()).unwrap_or_default(),
        bytes,
        "the finished file must stay untouched"
    );
}

#[test]
fn a_real_time_paced_recording_keeps_the_clock_and_accounts_for_every_frame() {
    if !has_nvidia() {
        println!("SYNTH|paced|BLOCKED|no NVIDIA device on this machine");
        return;
    }
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|paced|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("paced");
    let mut c = cfg(&ffmpeg, &s.0, VideoEncoderKind::Nvenc, 150, 2);
    c.paced = true;
    c.queue_capacity = 8;
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    println!(
        "SYNTH|paced|wall {} ms, offered {}, dropped in queue {}, duplicated {}, queue high water {}",
        r.wall_ms,
        r.frames_offered,
        r.frames_dropped_in_queue,
        r.frames_duplicated,
        r.queue.high_water
    );
    assert!(
        r.wall_ms >= 4_900,
        "5 s of real time cannot take {} ms",
        r.wall_ms
    );
    assert_eq!(r.frames_written, 150);
    // every frame is accounted for: written = delivered + repeats, delivered = offered - dropped
    assert_eq!(
        r.frames_written - r.frames_duplicated,
        r.frames_offered - r.frames_dropped_in_queue
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices.len(), 150);
    // indices never go backwards and never skip a real frame silently
    let mut prev = 0u32;
    for i in v.indices.iter().flatten() {
        assert!(
            *i >= prev
                && *i <= prev + 1 + r.frames_duplicated as u32 + r.frames_dropped_in_queue as u32
        );
        prev = *i;
    }
}

// ------------------------------------------------------------------ loss of the source (REQ-CAP-05)

use recording_core::pipeline::{Outage, ReturnKind};
use recording_core::session::StopReason;

fn outage_cfg(ffmpeg: &Path, dir: &Path, frames: u64, o: Outage, grace_ms: u64) -> SyntheticConfig {
    let mut c = cfg(ffmpeg, dir, VideoEncoderKind::OpenH264, frames, 1);
    c.outage = Some(o);
    c.lost_grace_ms = grace_ms;
    c
}

#[test]
fn a_lost_source_that_comes_back_is_resumed_and_the_gap_is_filled() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|outage-same|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("outage-same");
    let o = Outage {
        start_frame: 30,
        frames: 30,
        returns: Some(ReturnKind::SameSource),
    };
    let c = outage_cfg(&ffmpeg, &s.0, 120, o, 3000);
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(
        (r.frames_written, r.frames_duplicated, r.frames_skipped),
        (120, 30, 30)
    );
    assert_eq!(
        (
            r.source_stats.losses,
            r.source_stats.resumes,
            r.source_stats.rejected_rebinds
        ),
        (1, 1, 0)
    );
    assert_eq!(r.stop_reason, Some(StopReason::UserRequest));
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let want: Vec<Option<u32>> = (0..120u32)
        .map(|i| Some(if (30..60).contains(&i) { 29 } else { i }))
        .collect();
    assert_eq!(
        v.indices, want,
        "the picture of the last good frame is held during the outage"
    );
    let clicks =
        audio_clicks(&ffmpeg, &ffprobe, &c.final_path(), SR).unwrap_or_else(|e| panic!("{e}"));
    let offsets = av_offsets_ms(&v, &clicks, 30);
    println!("SYNTH|outage-same|A/V offsets (ms): {offsets:.3?}");
    assert_eq!(offsets[0].len(), 4);
    assert!(max_abs(&offsets)[0] <= MAX_AV_SKEW_MS);
}

#[test]
fn a_source_that_never_returns_ends_the_recording_safely_with_what_exists() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|outage-gone|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("outage-gone");
    let o = Outage {
        start_frame: 45,
        frames: 60,
        returns: None,
    };
    let c = outage_cfg(&ffmpeg, &s.0, 150, o, 1000);
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(r.stop_reason, Some(StopReason::SourceGone));
    assert_eq!(
        (r.frames_written, r.frames_duplicated),
        (45, 0),
        "nothing is invented for a source that is gone"
    );
    assert_eq!(r.source_stats.losses, 1);
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices, (0..45u32).map(Some).collect::<Vec<_>>());
    let clicks =
        audio_clicks(&ffmpeg, &ffprobe, &c.final_path(), SR).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(clicks[0].len(), 2, "1.5 s of audio: clicks at 0 s and 1 s");
    assert!(max_abs(&av_offsets_ms(&v, &clicks, 30))[0] <= MAX_AV_SKEW_MS);
}

#[test]
fn a_different_window_is_never_adopted_as_the_source() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|outage-other|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("outage-other");
    let o = Outage {
        start_frame: 45,
        frames: 30,
        returns: Some(ReturnKind::OtherSource),
    };
    let c = outage_cfg(&ffmpeg, &s.0, 210, o, 3000);
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(
        r.source_stats.rejected_rebinds, 1,
        "the other window was refused"
    );
    assert_eq!(
        (r.source_stats.resumes, r.stop_reason),
        (0, Some(StopReason::SourceGone))
    );
    assert_eq!(
        r.frames_written, 45,
        "only pictures of the original source were recorded"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices, (0..45u32).map(Some).collect::<Vec<_>>());
}

// ------------------------------------------------------------------ the recorder itself is killed (power loss, crash)

#[cfg(windows)]
#[test]
fn killing_the_recorder_leaves_no_helper_behind_and_the_recording_can_be_recovered() {
    use std::os::windows::fs::OpenOptionsExt;
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|hard-kill|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("hardkill");
    let part = s.0.join("seg-000000.mp4.part");
    let mut child = Command::new(env!("CARGO_BIN_EXE_mf-rec-synth"))
        .args(["record", "--ffmpeg"])
        .arg(&ffmpeg)
        .arg("--out")
        .arg(&s.0)
        .args([
            "--seconds",
            "60",
            "--width",
            "640",
            "--height",
            "360",
            "--fps",
            "30",
            "--kbps",
            "2000",
            "--encoder",
            "openh264",
            "--tracks",
            "1",
            "--paced",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("{e}"));
    // wait until about three seconds of video exist on disk
    let t0 = std::time::Instant::now();
    while std::fs::metadata(&part).map_or(0, |m| m.len()) < 150_000 {
        assert!(t0.elapsed().as_secs() < 30, "the recording did not start");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(1500));
    child.kill().unwrap_or_else(|e| panic!("{e}"));
    let _ = child.wait();

    // the helper must die with the recorder (Job Object): an exclusive open of the .part file succeeds only when nobody else holds it
    let t1 = std::time::Instant::now();
    loop {
        if std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&part)
            .is_ok()
        {
            break;
        }
        assert!(
            t1.elapsed().as_secs() < 10,
            "the encoder helper still holds the file 10 s after the recorder was killed"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    println!(
        "SYNTH|hard-kill|the helper released the file {} ms after the kill",
        t1.elapsed().as_millis()
    );

    let (ledger, _) = SegmentLedger::load_manifest(
        &s.0.join("manifest.txt"),
        LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let items = recovery::scan(&s.0, Some(&ledger)).unwrap_or_else(|e| panic!("{e}"));
    let p = items
        .iter()
        .find(|i| i.file.ends_with(".part"))
        .unwrap_or_else(|| panic!("{items:?}"));
    assert_eq!(
        (p.class, recovery::action(p)),
        (FileClass::Unfinished, Action::RemuxPart)
    );

    let (out, exit) = recording_core::pipeline::recover_dir(&ffmpeg, &s.0, 1, SR)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(exit, Some(0));
    let v = video_facts(&ffmpeg, &ffprobe, &out).unwrap_or_else(|e| panic!("{e}"));
    let n = v.indices.len();
    println!("SYNTH|hard-kill|recovered {n} frames");
    assert!(n >= 30, "recovered {n} frames");
    assert_eq!(
        v.indices,
        (0..n as u32).map(Some).collect::<Vec<_>>(),
        "a clean prefix of the recording"
    );
}

#[test]
fn a_source_returning_after_the_grace_period_does_not_extend_the_recording() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|outage-late|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    // 2 s outage, 1 s grace, the SAME source comes back at 4 s: too late. The unpaced producer would happily keep pushing frames
    // (queue refilled faster than the encoder drains it); none of them may end up in the file.
    for run in 0..3 {
        let s = Scratch::new(&format!("outage-late-{run}"));
        let o = Outage {
            start_frame: 30,
            frames: 60,
            returns: Some(ReturnKind::SameSource),
        };
        let c = outage_cfg(&ffmpeg, &s.0, 150, o, 1000);
        let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
        assert_clean(&r);
        assert_eq!(r.stop_reason, Some(StopReason::SourceGone), "run {run}");
        assert_eq!(
            (r.frames_written, r.frames_duplicated),
            (30, 0),
            "run {run}: only what was recorded before the loss"
        );
        assert_eq!(r.source_stats.resumes, 0);
        let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(v.indices, (0..30u32).map(Some).collect::<Vec<_>>());
    }
}

#[test]
fn a_helper_that_stays_alive_but_stops_reading_cannot_hang_the_recorder() {
    // the test double never reads its input and sleeps: the pipe fills up and the very next write would block forever
    let fake = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("stalled-helper");
    let mut c = cfg(&fake, &s.0, VideoEncoderKind::OpenH264, 60, 1);
    c.encoder_stall_ms = 400;
    let started = std::time::Instant::now();
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(20), "took {took:?}");
    assert!(!r.finalized);
    let fault = r.fault.clone().unwrap_or_default();
    assert!(fault.contains("stopped consuming frames"), "{fault}");
    assert_eq!(r.final_state, State::Failed);
    assert!(
        !c.final_path().exists(),
        "no final file for a failed recording"
    );
    // what exists stays: the audio written so far and the manifest with the open segment
    assert!(c.manifest_path().exists());
}

#[test]
fn unsafe_configurations_are_refused_before_anything_is_created() {
    let s = Scratch::new("bad-config");
    let ffmpeg = PathBuf::from("ffmpeg.exe");
    let mut huge = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 30, 1);
    huge.queue_capacity = usize::MAX;
    assert!(run_synthetic(&huge).is_err());
    let mut wide = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 30, 1);
    wide.width = 1 << 20;
    assert!(run_synthetic(&wide).is_err());
    let mut outage = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 30, 1);
    outage.outage = Some(Outage {
        start_frame: 5,
        frames: u64::MAX,
        returns: None,
    });
    assert!(run_synthetic(&outage).is_err());
    let mut zero = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 30, 1);
    zero.helper_dies_after_frames = Some(0);
    assert!(run_synthetic(&zero).is_err());
    assert!(!s.0.exists(), "nothing was created: {:?}", s.0);
}

#[test]
fn existing_audio_or_manifest_files_are_never_truncated_or_replaced() {
    let s = Scratch::new("reuse-guard");
    std::fs::create_dir_all(&s.0).unwrap_or_else(|e| panic!("{e}"));
    let ffmpeg = PathBuf::from("ffmpeg.exe");
    for name in ["a0.pcm", "manifest.txt"] {
        let file = s.0.join(name);
        std::fs::write(&file, b"precious").unwrap_or_else(|e| panic!("{e}"));
        let c = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 30, 1);
        assert!(run_synthetic(&c).is_err(), "{name}");
        assert_eq!(
            std::fs::read(&file).unwrap_or_default(),
            b"precious",
            "{name} was modified"
        );
        std::fs::remove_file(&file).unwrap_or_else(|e| panic!("{e}")); // the test's own file in its own temp folder
    }
}

#[test]
fn recovery_refuses_to_renumber_audio_tracks_when_one_is_missing() {
    let s = Scratch::new("missing-track");
    std::fs::create_dir_all(&s.0).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(s.0.join("a0.pcm"), [0u8; 16]).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(s.0.join("a2.pcm"), [0u8; 16]).unwrap_or_else(|e| panic!("{e}"));
    let r = recording_core::pipeline::recover_dir(Path::new("ffmpeg.exe"), &s.0, 3, SR);
    assert!(r.is_err(), "a1.pcm is missing");
    assert!(!s.0.join("recovered.mp4").exists());
}

// ------------------------------------------------------------------ errors of writing and a full volume (simulated; the real disk is never filled)

#[test]
fn a_full_volume_during_recording_stops_in_a_controlled_way_and_keeps_a_clean_prefix() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|disk-full|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("disk-full");
    std::fs::create_dir_all(&s.0).unwrap_or_else(|e| panic!("{e}"));
    // material saved earlier, next to the new recording: it must stay byte for byte
    let earlier = s.0.join("earlier.mp4");
    std::fs::write(&earlier, b"an earlier recording").unwrap_or_else(|e| panic!("{e}"));
    let mut c = cfg(
        &ffmpeg,
        &s.0.join("rec"),
        VideoEncoderKind::OpenH264,
        150,
        2,
    );
    // 150 000 bytes per track = 1.56 s of 48 kHz mono audio: the "volume" is full after about 47 of the 150 frames
    c.audio_write_limit_bytes = Some(150_000);
    let began = std::time::Instant::now();
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    let took = began.elapsed();
    println!(
        "SYNTH|disk-full|written {} of 150 frames, stop {:?}, fault {:?}, {:?}",
        r.frames_written, r.stop_reason, r.fault, took
    );
    // a controlled stop, with the right reason and an honest message: never a clean success
    assert_eq!(
        r.stop_reason,
        Some(recording_core::session::StopReason::DiskExhausted)
    );
    let fault = r.fault.clone().unwrap_or_default();
    assert!(fault.starts_with("disk full:"), "{fault}");
    assert!(fault.contains("audio track"), "{fault}");
    // no endless retrying: it stopped near the limit instead of running to the end, and in bounded time
    assert!(
        (30..=60).contains(&r.frames_written),
        "stopped at {} frames",
        r.frames_written
    );
    assert!(took < Duration::from_secs(30), "took {took:?}");
    // bounded memory: the queue never held more than its capacity; the source thread has ended
    assert!(r.queue.high_water <= c.queue_capacity);
    // what was recorded before the error is finished and correct: a clean prefix of the recording
    assert!(r.finalized, "{r:?}");
    assert_eq!(r.final_state, State::Finished);
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        v.indices,
        (0..r.frames_written as u32).map(Some).collect::<Vec<_>>(),
        "a clean prefix"
    );
    let clicks =
        audio_clicks(&ffmpeg, &ffprobe, &c.final_path(), SR).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(clicks.len(), 2);
    assert!(
        clicks.iter().all(|t| t.len() == 2),
        "clicks at 0 s and 1 s on each track"
    );
    // resources are released (the intermediates could be removed, so no handle is open) and earlier material is untouched
    assert!(!c.part_path().exists());
    assert!(c.pcm_paths().iter().all(|p| !p.exists()));
    assert_eq!(
        std::fs::read(&earlier).unwrap_or_default(),
        b"an earlier recording"
    );
}

#[test]
fn a_helper_that_cannot_write_because_the_volume_is_full_is_reported_as_such() {
    // the test double reports what FFmpeg prints on a full volume and exits with an error; the folder name selects that behaviour
    let fake = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-nospace");
    let c = cfg(&fake, &s.0, VideoEncoderKind::OpenH264, 60, 1);
    let began = std::time::Instant::now();
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
    assert!(began.elapsed() < Duration::from_secs(20));
    assert_eq!(
        r.stop_reason,
        Some(recording_core::session::StopReason::DiskExhausted)
    );
    let fault = r.fault.clone().unwrap_or_default();
    assert!(fault.starts_with("disk full:"), "{fault}");
    assert!(!r.finalized);
    assert_eq!(r.final_state, State::Failed);
    assert!(!c.final_path().exists(), "no final file, no false success");
    assert!(
        c.manifest_path().exists(),
        "the manifest with the open segment stays"
    );
    assert!(r.frames_written <= 60 && r.queue.high_water <= c.queue_capacity);
}

#[test]
fn a_finalisation_that_cannot_write_keeps_everything_and_the_recording_can_be_recovered() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|final-fail|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("final-fail");
    // the remux writes to `<final>.tmp`; a DIRECTORY with that name makes producing the output impossible. This exercises the "remux could not run" arm only (the arms for a non-zero remux exit and for a manifest that cannot be closed are not injectable here: L-203)
    std::fs::create_dir_all(s.0.join("seg-000000.mp4.tmp")).unwrap_or_else(|e| panic!("{e}"));
    let c = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 60, 1);
    let r = run_synthetic(&c).unwrap_or_else(|e| panic!("the report must survive: {e}"));
    println!("SYNTH|final-fail|fault {:?}", r.fault);
    assert!(
        !r.finalized,
        "a recording whose finalisation failed is not finished"
    );
    assert!(r.fault.is_some());
    assert_eq!(r.final_state, State::Failed);
    assert!(!c.final_path().exists());
    // nothing was deleted: the part file, the audio and the manifest are all still there
    assert!(c.part_path().exists());
    assert!(c.pcm_paths().iter().all(|p| p.exists()));
    assert!(c.manifest_path().exists());
    // and the recording can be rebuilt (a clean, complete prefix)
    let (out, exit) = recover_segment(&c, &s.0).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(exit, Some(0));
    let v = video_facts(&ffmpeg, &ffprobe, &out).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices, (0..60u32).map(Some).collect::<Vec<_>>());
}

#[test]
fn pictures_offered_after_the_loss_never_reach_the_file_even_when_they_are_already_queued() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|late-queued|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    // a queue as large as the recording: the source has delivered the pictures from AFTER the outage before the writer has seen the loss
    for run in 0..3 {
        let s = Scratch::new(&format!("late-queued-{run}"));
        let o = Outage {
            start_frame: 30,
            frames: 60,
            returns: Some(ReturnKind::SameSource),
        };
        let mut c = outage_cfg(&ffmpeg, &s.0, 120, o, 1000);
        c.queue_capacity = 120;
        c.hold_writer_until_source_done = true;
        let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
        assert_clean(&r);
        assert!(
            r.frames_offered > 30,
            "run {run}: the later pictures must really have been offered, or this test proves nothing ({} offered)",
            r.frames_offered
        );
        assert_eq!(
            r.stop_reason,
            Some(recording_core::session::StopReason::SourceGone)
        );
        assert_eq!(
            (r.frames_written, r.frames_duplicated),
            (30, 0),
            "run {run}"
        );
        let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(v.indices, (0..30u32).map(Some).collect::<Vec<_>>());
    }
}

/// The CFR contract of the recorder, applied to the sequence of source pictures found in a RECOVERED file (L-204: the earlier, exact `0..n` check was
/// too strict under machine load, and its first replacement too weak). Under load the source may skip pictures and the writer then repeats the previous
/// picture once per missing slot, so a valid sequence is: starts at picture 0; never goes backwards; never exceeds what the source could produce; every
/// missing picture number is matched by a repeat OF THE PICTURE BEFORE THE GAP, in that very place (the writer repeats the previous picture once per missing
/// slot, so a gap of g missing numbers after picture p needs p to be shown at least g + 1 times in a row; an aggregate count would let an unrelated repeat
/// elsewhere hide a gap); and there are no more repeats than
/// the recorder reported (`repeats <= duplicated`: nothing is repeated that the recorder did not count). Returns the problems found (empty = valid).
fn sequence_problems(seq: &[u32], source_frames: u32, duplicated: u64) -> Vec<String> {
    let mut p = Vec::new();
    if seq.first() != Some(&0) {
        p.push(format!("does not start at picture 0: {:?}", seq.first()));
    }
    if seq.iter().any(|&i| i >= source_frames) {
        p.push("a picture the source never produced".into());
    }
    let mut repeats = 0u64;
    let mut run = 1u64; // how many times in a row the current picture has been shown
    for w in seq.windows(2) {
        match w[1].cmp(&w[0]) {
            std::cmp::Ordering::Less => {
                p.push(format!("out of order: {} after {}", w[1], w[0]));
                run = 1;
            }
            std::cmp::Ordering::Equal => {
                repeats += 1;
                run += 1;
            }
            std::cmp::Ordering::Greater => {
                let gap = u64::from(w[1] - w[0] - 1);
                if gap > 0 && run < gap + 1 {
                    p.push(format!(
                        "{gap} pictures vanished after {} but it is shown only {run} time(s)",
                        w[0]
                    ));
                }
                run = 1;
            }
        }
    }
    if repeats > duplicated {
        p.push(format!(
            "{repeats} repeated pictures, the recorder counted {duplicated}"
        ));
    }
    p
}

#[test]
fn the_recovery_sequence_check_accepts_load_and_rejects_loss_reordering_and_uncounted_repeats() {
    // valid: a clean prefix, and what machine load produces (skipped pictures, each slot repeated once)
    assert!(sequence_problems(&[0, 1, 2, 3, 4], 150, 0).is_empty());
    assert!(sequence_problems(&[0, 1, 2, 2, 2, 5, 6], 150, 2).is_empty());
    assert!(
        sequence_problems(&[0, 1, 2, 2], 150, 1).is_empty(),
        "a cut in the middle of a fill"
    );
    // a gap without repeats = material vanished (the case the weak check missed)
    assert!(!sequence_problems(&[0, 1, 5, 6], 150, 0).is_empty());
    assert!(
        !sequence_problems(&[0, 1, 5, 5, 6], 150, 3).is_empty(),
        "3 missing, 1 repeat"
    );
    // reordering, a wrong start, a picture from nowhere, repeats the recorder never counted
    assert!(
        sequence_problems(&[0, 0, 2, 2, 2, 5], 150, 3).is_empty(),
        "two gaps, each filled by its own picture"
    );
    assert!(
        !sequence_problems(&[0, 0, 2, 4], 150, 9).is_empty(),
        "a second gap is not filled by the repeats of the first"
    );
    assert!(!sequence_problems(&[0, 2, 1, 3], 150, 9).is_empty());
    assert!(!sequence_problems(&[3, 4, 5], 150, 0).is_empty());
    assert!(!sequence_problems(&[0, 1, 200], 150, 9).is_empty());
    assert!(!sequence_problems(&[0, 1, 1, 2], 150, 0).is_empty());
    assert!(!sequence_problems(&[], 150, 0).is_empty());
    // each rule alone (no other rule may be the one that rejects the sequence)
    assert!(
        !sequence_problems(&[0, 1, 2, 1, 2], 150, 9).is_empty(),
        "reordering without any gap"
    );
    assert!(
        !sequence_problems(&[0, 1, 2], 2, 0).is_empty(),
        "a picture beyond the source without any gap"
    );
    assert!(
        !sequence_problems(&[0, 1, 3], 150, 9).is_empty(),
        "exactly one more missing picture than repeats"
    );
    assert!(
        sequence_problems(&[0, 1, 1, 3], 150, 1).is_empty(),
        "one missing picture, the picture before it repeated once"
    );
    assert!(
        !sequence_problems(&[0, 1, 3, 3], 150, 1).is_empty(),
        "a repeat AFTER the gap does not fill it"
    );
    assert!(
        !sequence_problems(&[0, 1, 3, 4, 4], 150, 1).is_empty(),
        "an unrelated repeat elsewhere must not hide a gap"
    );
}
#[test]
fn recovery_after_a_crash_loses_only_the_unfinished_tail_and_never_invents_material() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|crash-tail|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    // the crash is simulated at different positions: the helper is killed and nothing is finalised (a process kill, NOT a power failure)
    let (mut worst_lost, mut unrecoverable) = (0u64, 0u32);
    for (i, crash_at) in [31u64, 45, 75, 100].into_iter().enumerate() {
        let s = Scratch::new(&format!("crash-tail-{i}"));
        let mut c = cfg(&ffmpeg, &s.0, VideoEncoderKind::OpenH264, 150, 1);
        c.crash_after_frames = Some(crash_at);
        c.paced = true; // real time: the encoder keeps up, so what is lost is the unfinished tail (not a backlog of the pipe)
        let r = run_synthetic(&c).unwrap_or_else(|e| panic!("{e}"));
        assert!(r.crashed && r.frames_written >= crash_at);
        let written = r.frames_written;
        let (out, exit) = recover_segment(&c, &s.0).unwrap_or_else(|e| panic!("{e}"));
        if exit != Some(0) {
            // nothing usable on disk yet (less than one finished fragment): an honest failure, and no broken file is left under the final name
            println!(
                "SYNTH|crash-tail|written {written} frames, NOT recoverable (remux exit {exit:?})"
            );
            assert!(!out.exists(), "a failed recovery must not leave a file");
            assert!(
                written < 60,
                "a recording of {written} frames must be recoverable"
            );
            unrecoverable += 1;
            continue;
        }
        let v = video_facts(&ffmpeg, &ffprobe, &out).unwrap_or_else(|e| panic!("{e}"));
        let n = v.indices.len() as u64;
        println!(
            "SYNTH|crash-tail|written {written} frames, recovered {n}, lost {} ({:.2} s)",
            written - n,
            (written - n) as f64 / 30.0
        );
        // never more than was written; nothing invented, nothing reordered, no gap without its counted repeat (see `sequence_problems`)
        assert!(n <= written, "recovered {n} of {written}");
        assert!(
            v.indices.iter().all(Option::is_some),
            "crash at {crash_at}: an unrecognised picture: {:?}",
            v.indices
        );
        let seq: Vec<u32> = v.indices.iter().flatten().copied().collect();
        let problems = sequence_problems(&seq, 150, r.frames_duplicated);
        assert!(
            problems.is_empty(),
            "crash at {crash_at}: {problems:?} in {seq:?}"
        );
        worst_lost = worst_lost.max(written - n);
    }
    // the tail that can be lost: at most the last unfinished 1 s fragment of the video plus what the encoder still held (measured, not promised for other cases)
    println!(
        "SYNTH|crash-tail|worst loss over the recoverable cases: {worst_lost} frames; unrecoverable cases: {unrecoverable}"
    );
    assert!(worst_lost <= 60, "lost {worst_lost} frames");
}

// ------------------------------------------------------------------ Task 027: a live source through the same recorder (the FrameFeed seam)

mod live_feed {
    use super::*;
    use recording_core::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
    use recording_core::pipeline::run_live;
    use recording_core::session::SourceBinding;
    use recording_core::startup::StartupPhase;
    use recording_core::synthetic::fill_bgra;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    pub enum Script {
        Lost,
        Returned(SourceBinding),
        End,
    }

    /// What a test source observed on its own clock (Task 028, L-226), shared with the test after the source was handed to the recorder.
    #[derive(Debug, Default, Clone)]
    pub struct FeedClock {
        /// when `Recording` was announced (after `begin`)
        pub recording_after_begin: Option<Duration>,
        /// a script that waits for `Recording` gave up
        pub never_announced: bool,
        /// when (after `begin`) the source first saw the encoder's output file non-empty - the same readiness signal the writer uses to start the clock
        pub ready_after_begin: Option<Duration>,
        /// when (after `begin`) the source reported its end
        pub end_after_begin: Option<Duration>,
        /// the number of the newest picture the source delivered
        pub last_picture: Option<u32>,
        /// Task 028, L-225: every interval longer than [`STALL_US`] in which the recorder's thread did not look at the source after readiness (the thread
        /// was not running, or its own work took that long), in microseconds; bounded to [`MAX_STALLS`] entries, `stalls_total` counts all of them
        pub stalls_us: Vec<u64>,
        pub stalls_total: u64,
        /// the largest such interval, also below the threshold
        pub max_gap_us: u64,
        /// the time the SOURCE spent drawing its pictures on the recorder's thread (a test-only cost: a real capture copies on its own thread)
        pub render_count: u64,
        pub render_us_total: u64,
        pub render_us_max: u64,
    }

    impl FeedClock {
        fn note_render(&mut self, took: Duration) {
            let us = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
            self.render_count += 1;
            self.render_us_total = self.render_us_total.saturating_add(us);
            self.render_us_max = self.render_us_max.max(us);
        }
    }

    /// An interval without a look at the source that counts as a stall of the recorder's thread: half a slot at 30 fps. The recorder looks at least every
    /// 5 ms (its read timeout) and the test sources poll every 0.3-0.5 ms.
    pub const STALL_US: u64 = 16_667;
    pub const MAX_STALLS: usize = 256;

    /// The poll bookkeeping of [`FeedClock`]: called at every look at the source; gaps are measured only after readiness was seen (before it the recorder
    /// does not read by design: it waits for the encoder).
    fn note_poll(clock: &Mutex<FeedClock>, last: &mut Option<Instant>, ready: bool) {
        let now = Instant::now();
        if ready && let Some(l) = *last {
            let gap = u64::try_from((now - l).as_micros()).unwrap_or(u64::MAX);
            if let Ok(mut c) = clock.lock() {
                c.max_gap_us = c.max_gap_us.max(gap);
                if gap > STALL_US {
                    c.stalls_total += 1;
                    if c.stalls_us.len() < MAX_STALLS {
                        c.stalls_us.push(gap);
                    }
                }
            }
        }
        *last = Some(now);
    }

    /// Whether the encoder's output file exists and is non-empty: the readiness signal of the writer (`run_live`).
    fn output_ready(part: Option<&PathBuf>) -> bool {
        part.is_some_and(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 0))
    }

    /// The safety limit of a script that waits for `Recording`: past it (after `begin`) the source ends and [`FeedClock::never_announced`] fails the test.
    pub const NEVER_ANNOUNCED: Duration = Duration::from_secs(15);

    /// A picture source that behaves like an animating window: at `hz` it produces a picture carrying the number of its own clock tick.
    pub struct TestFeed {
        pub binding: SourceBinding,
        pub hz: f64,
        pub script: Vec<(u64, Script)>,
        pub enabled: bool,
        /// Task 028, L-226: when set, the times of `script` are measured from the moment the encoder became ready (its output file is non-empty: the
        /// writer's own readiness signal) instead of from `begin` - a scenario of the ACTIVE recording that does not depend on how long the encoder took to start
        ready_file: Option<PathBuf>,
        ready_at: Option<Duration>,
        /// L-384: when set, the times of `script` are measured from the moment the recorder announced `Recording` (a scenario of the ACTIVE recording that
        /// does not depend on how long the preparation took either). The source ends by itself, and says so, when that never comes ([`NEVER_ANNOUNCED`]).
        from_recording: bool,
        recording_at: Option<Duration>,
        on_recording: Option<Box<dyn FnOnce() + Send>>,
        clock: Arc<Mutex<FeedClock>>,
        pool: Option<Arc<BufferPool>>,
        started: Option<Instant>,
        next_due_s: f64,
        stats: FeedStats,
        step: usize,
    }

    impl TestFeed {
        pub fn new(binding: SourceBinding, hz: f64, script: Vec<(u64, Script)>) -> Self {
            TestFeed {
                binding,
                hz,
                script,
                enabled: true,
                ready_file: None,
                ready_at: None,
                from_recording: false,
                recording_at: None,
                on_recording: None,
                clock: Arc::new(Mutex::new(FeedClock::default())),
                pool: None,
                started: None,
                next_due_s: 0.0,
                stats: FeedStats::default(),
                step: 0,
            }
        }
        /// The script runs from the encoder's readiness (see `ready_file`); `part` is the recording's `.part` file.
        pub fn scripted_from_readiness(mut self, part: PathBuf) -> Self {
            self.ready_file = Some(part);
            self
        }
        /// The script runs from the announcement of `Recording` (see `from_recording`); the pictures come from `begin` on, as always.
        pub fn scripted_from_recording(mut self) -> Self {
            self.from_recording = true;
            self
        }
        /// Runs `f` once, when `Recording` is announced.
        pub fn on_recording(mut self, f: impl FnOnce() + Send + 'static) -> Self {
            self.on_recording = Some(Box::new(f));
            self
        }
        /// What the source observed; readable after the recording.
        pub fn clock(&self) -> Arc<Mutex<FeedClock>> {
            Arc::clone(&self.clock)
        }
    }

    impl FrameFeed for TestFeed {
        fn binding(&self) -> SourceBinding {
            self.binding
        }
        fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), recording_core::RecError> {
            self.pool = Some(pool);
            self.started = Some(Instant::now());
            Ok(())
        }
        fn next(&mut self, timeout: Duration) -> FeedEvent {
            let (Some(started), Some(pool)) = (self.started, self.pool.clone()) else {
                return FeedEvent::End;
            };
            let deadline = Instant::now() + timeout;
            loop {
                let e = started.elapsed();
                if self.ready_at.is_none() && output_ready(self.ready_file.as_ref()) {
                    self.ready_at = Some(e);
                    if let Ok(mut c) = self.clock.lock() {
                        c.ready_after_begin = Some(e);
                    }
                }
                // the origin of the script: `begin`, or the encoder's readiness (no scripted event fires before readiness was seen)
                let origin = if self.from_recording {
                    if self.recording_at.is_none() && e >= NEVER_ANNOUNCED {
                        if let Ok(mut c) = self.clock.lock() {
                            c.never_announced = true;
                        }
                        return FeedEvent::End;
                    }
                    self.recording_at
                } else if self.ready_file.is_some() {
                    self.ready_at
                } else {
                    Some(Duration::ZERO)
                };
                if let (Some(origin), Some((at_ms, _))) = (origin, self.script.get(self.step))
                    && e >= origin + Duration::from_millis(*at_ms)
                {
                    let ev = match &self.script[self.step].1 {
                        Script::Lost => {
                            self.enabled = false;
                            FeedEvent::Lost
                        }
                        Script::Returned(b) => {
                            self.enabled = true;
                            FeedEvent::Returned(*b)
                        }
                        Script::End => {
                            if let Ok(mut c) = self.clock.lock() {
                                c.end_after_begin = Some(e);
                            }
                            FeedEvent::End
                        }
                    };
                    self.step += 1;
                    return ev;
                }
                let es = e.as_secs_f64();
                if self.enabled && es >= self.next_due_s {
                    let n = (es * self.hz).floor() as u32;
                    self.next_due_s = f64::from(n + 1) / self.hz;
                    let mut buf = pool.take();
                    fill_bgra(&mut buf, 640, 360, n);
                    self.stats.delivered += 1;
                    self.stats.copies += 1;
                    if let Ok(mut c) = self.clock.lock() {
                        c.last_picture = Some(n);
                    }
                    return FeedEvent::Picture {
                        data: buf,
                        at: None,
                    };
                }
                if Instant::now() >= deadline {
                    return FeedEvent::Idle;
                }
                std::thread::sleep(Duration::from_micros(500));
            }
        }
        fn stats(&self) -> FeedStats {
            self.stats
        }
        fn phase(&mut self, phase: recording_core::startup::StartupPhase, _since_start_us: u64) {
            if phase == recording_core::startup::StartupPhase::Recording {
                self.recording_at = self.started.map(|s| s.elapsed());
                if let Ok(mut c) = self.clock.lock() {
                    c.recording_after_begin = self.recording_at;
                }
                if let Some(f) = self.on_recording.take() {
                    f();
                }
            }
        }
    }

    pub fn binding() -> SourceBinding {
        SourceBinding {
            pid: 4242,
            created: 1_000_000,
            hwnd: 77,
        }
    }

    pub fn live_cfg(ffmpeg: &Path, dir: &Path, frames: u64) -> SyntheticConfig {
        let mut c = cfg(ffmpeg, dir, VideoEncoderKind::OpenH264, frames, 0);
        c.paced = true;
        c.queue_capacity = 4;
        c
    }

    pub fn run(c: &SyntheticConfig, feed: TestFeed) -> SyntheticReport {
        run_live(c, Box::new(feed)).unwrap_or_else(|e| panic!("{e}"))
    }

    /// A source with a scripted delivery schedule and REAL capture stamps (Task 028, L-212): picture `n` is produced at `n * period` and delivered after a
    /// deterministic lag; every picture is delivered again `repeats` times (a compositor repeats an unchanged picture). The stamp of a delivery is the
    /// moment it was delivered, like the stamps of the window capture.
    pub struct StampedFeed {
        binding: SourceBinding,
        deliveries: Vec<(u64, u32)>, // (delivery time in microseconds after begin, picture number), sorted by time
        step: usize,
        end_at_us: Option<u64>,
        /// draw the LOCAL pattern (the number only in small cells between the rows of the sparse fingerprint) instead of the numbered picture
        local: bool,
        /// Task 028, L-225: the recording's `.part` file; when set, stalls of the recorder's thread after readiness are measured into `clock`
        ready_file: Option<PathBuf>,
        ready_seen: bool,
        last_poll: Option<Instant>,
        clock: Arc<Mutex<FeedClock>>,
        /// Task 028, L-225: the source draws on the RECORDER'S thread (it is called from it), so drawing must cost what a capture's hand-over costs, not a
        /// full debug-build software rendering per delivery (measured: ~7 ms per 640x360 picture, two thirds of that thread's time at 30 fps with the
        /// repeats drawn again - the cause of the thinning under load). Each picture is drawn ONCE (a repeat is a byte copy of it, exactly what a compositor
        /// repeat is); a numbered picture is the picture 0 drawn once in `begin` with only its index rows redrawn.
        base: Vec<u8>,
        drawn: Option<(u32, Vec<u8>)>,
        pool: Option<Arc<BufferPool>>,
        started: Option<Instant>,
        stats: FeedStats,
        /// L-371: the recorder's thread is stopped once, for this long, right after the recording was announced (this source runs on that thread)
        stall_at_start: Option<Duration>,
    }

    /// The index rows of a numbered picture (the rows `fill_bgra` writes the number into; the rest of the picture does not depend on the number here).
    const INDEX_ROWS_BYTES: usize = 640 * recording_core::synthetic::BLOCK * 2 * 4;

    impl StampedFeed {
        /// `lags_us` is cycled for the lag of picture n; `dup_gaps_us` are the delays of the repeated deliveries after the first one.
        pub fn new(
            hz: f64,
            pictures: u32,
            first_at_us: u64,
            lags_us: &[u64],
            dup_gaps_us: &[u64],
        ) -> Self {
            let period_us = (1_000_000.0 / hz) as u64;
            let mut d = Vec::new();
            // deliveries of a capture API come IN ORDER: a picture is never delivered after a newer one (the next picture waits for the last repeat)
            let mut last_end = 0u64;
            for n in 0..pictures {
                let nominal =
                    first_at_us + u64::from(n) * period_us + lags_us[n as usize % lags_us.len()];
                let at = nominal.max(last_end + 500);
                d.push((at, n));
                last_end = at;
                for g in dup_gaps_us {
                    d.push((at + g, n));
                    last_end = last_end.max(at + g);
                }
            }
            d.sort_by_key(|x| x.0);
            StampedFeed {
                binding: binding(),
                deliveries: d,
                step: 0,
                end_at_us: None,
                local: false,
                ready_file: None,
                ready_seen: false,
                last_poll: None,
                clock: Arc::new(Mutex::new(FeedClock::default())),
                base: Vec::new(),
                drawn: None,
                pool: None,
                started: None,
                stats: FeedStats::default(),
                stall_at_start: None,
            }
        }
        /// Stops the recorder's thread once for `ms` milliseconds right after the common time axis was published (a starved thread, L-371).
        pub fn stalling_at_start_ms(mut self, ms: u64) -> Self {
            self.stall_at_start = Some(Duration::from_millis(ms));
            self
        }
        /// Draws picture `n` into `buf` (see `base`).
        fn draw(&mut self, buf: &mut [u8], n: u32) {
            if let Some((m, d)) = &self.drawn
                && *m == n
            {
                buf.copy_from_slice(d);
                return;
            }
            if self.local {
                assert!(recording_core::synthetic::fill_local_bgra(buf, 640, 360, n));
            } else {
                buf.copy_from_slice(&self.base);
                fill_bgra(
                    &mut buf[..INDEX_ROWS_BYTES],
                    640,
                    2 * recording_core::synthetic::BLOCK,
                    n,
                );
            }
            match &mut self.drawn {
                Some((m, d)) => {
                    *m = n;
                    d.copy_from_slice(buf);
                }
                None => self.drawn = Some((n, buf.to_vec())),
            }
        }
        pub fn ending_at_ms(mut self, ms: u64) -> Self {
            self.end_at_us = Some(ms * 1000);
            self
        }
        /// Measure the stalls of the recorder's thread after the encoder became ready (`part` = the recording's `.part` file).
        pub fn measuring_stalls(mut self, part: PathBuf) -> Self {
            self.ready_file = Some(part);
            self
        }
        pub fn clock(&self) -> Arc<Mutex<FeedClock>> {
            Arc::clone(&self.clock)
        }
        /// Pictures that differ only where the sparse fingerprint does not look (Task 028 round 3, L-220).
        pub fn local_pattern(mut self) -> Self {
            self.local = true;
            self
        }
    }

    impl FrameFeed for StampedFeed {
        fn binding(&self) -> SourceBinding {
            self.binding
        }
        fn phase(&mut self, phase: StartupPhase, _since_start_us: u64) {
            if phase == StartupPhase::Recording
                && let Some(d) = self.stall_at_start.take()
            {
                std::thread::sleep(d);
            }
        }
        fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), recording_core::RecError> {
            if !self.local {
                self.base = vec![0u8; 640 * 360 * 4];
                fill_bgra(&mut self.base, 640, 360, 0);
            }
            self.pool = Some(pool);
            self.started = Some(Instant::now());
            Ok(())
        }
        fn next(&mut self, timeout: Duration) -> FeedEvent {
            let (Some(started), Some(pool)) = (self.started, self.pool.clone()) else {
                return FeedEvent::End;
            };
            let give_up = Instant::now() + timeout;
            loop {
                if self.ready_file.is_some() {
                    if !self.ready_seen && output_ready(self.ready_file.as_ref()) {
                        self.ready_seen = true;
                        // the recorder does not read while the encoder starts (by design): that wait is not a stall
                        self.last_poll = None;
                        if let Ok(mut c) = self.clock.lock() {
                            c.ready_after_begin = Some(started.elapsed());
                        }
                    }
                    note_poll(&self.clock, &mut self.last_poll, self.ready_seen);
                }
                let e = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                if self.end_at_us.is_some_and(|x| e >= x) {
                    return FeedEvent::End;
                }
                if let Some(&(at_us, n)) = self.deliveries.get(self.step)
                    && e >= at_us
                {
                    self.step += 1;
                    let drawing = Instant::now();
                    let mut buf = pool.take();
                    self.draw(&mut buf, n);
                    if let Ok(mut c) = self.clock.lock() {
                        c.note_render(drawing.elapsed());
                    }
                    self.stats.delivered += 1;
                    self.stats.copies += 1;
                    return FeedEvent::Picture {
                        data: buf,
                        at: Some(started + Duration::from_micros(at_us)),
                    };
                }
                if Instant::now() >= give_up {
                    return FeedEvent::Idle;
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        }
        fn stats(&self) -> FeedStats {
            self.stats
        }
    }

    /// A source whose own stages still hold a BACKLOG of stale pictures when the recorder arms its clock (a capture with a copy thread while the encoder opened):
    /// the first picture (number 0) at once, then `stale` pictures (numbers 1..=stale) stamped with the moment of `begin` that come out 12 ms apart (slower
    /// than the drain's empty-read wait), then fresh pictures (numbers 100..) at 30 Hz stamped with their delivery time.
    pub struct BacklogFeed {
        binding: SourceBinding,
        stale: u32,
        /// false: after the backlog the window stands still (nothing more is delivered) - Task 028 round 4, L-223
        fresh: bool,
        step: u32,
        next_due: Option<Instant>,
        pool: Option<Arc<BufferPool>>,
        started: Option<Instant>,
        stats: FeedStats,
    }

    impl BacklogFeed {
        pub fn new(stale: u32) -> Self {
            BacklogFeed {
                binding: binding(),
                stale,
                fresh: true,
                step: 0,
                next_due: None,
                pool: None,
                started: None,
                stats: FeedStats::default(),
            }
        }
        /// After the backlog nothing more comes (a window that stands still after a slow start).
        pub fn then_still(mut self) -> Self {
            self.fresh = false;
            self
        }
    }

    impl FrameFeed for BacklogFeed {
        fn binding(&self) -> SourceBinding {
            self.binding
        }
        fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), recording_core::RecError> {
            self.pool = Some(pool);
            self.started = Some(Instant::now());
            Ok(())
        }
        fn next(&mut self, timeout: Duration) -> FeedEvent {
            let (Some(started), Some(pool)) = (self.started, self.pool.clone()) else {
                return FeedEvent::End;
            };
            if !self.fresh && self.step > self.stale {
                std::thread::sleep(timeout);
                return FeedEvent::Idle;
            }
            // the picture to give out now: (number, stamp, due time)
            let due = *self.next_due.get_or_insert_with(Instant::now);
            if Instant::now() < due {
                let wait = due - Instant::now();
                if wait > timeout {
                    std::thread::sleep(timeout);
                    return FeedEvent::Idle;
                }
                std::thread::sleep(wait);
            }
            let (n, at, gap) = if self.step == 0 {
                (0, Instant::now(), Duration::ZERO)
            } else if self.step <= self.stale {
                (self.step, started, Duration::from_millis(12))
            } else {
                (
                    100 + self.step - self.stale,
                    Instant::now(),
                    Duration::from_micros(33_333),
                )
            };
            self.step += 1;
            // the first picture is followed at once by the backlog, which becomes available only when the drain asks for it (12 ms per picture)
            self.next_due = Some(Instant::now() + gap);
            let mut buf = pool.take();
            fill_bgra(&mut buf, 640, 360, n);
            self.stats.delivered += 1;
            self.stats.copies += 1;
            FeedEvent::Picture {
                data: buf,
                at: Some(at),
            }
        }
        fn stats(&self) -> FeedStats {
            self.stats
        }
    }

    pub fn run_stamped(c: &SyntheticConfig, feed: StampedFeed) -> SyntheticReport {
        run_live(c, Box::new(feed)).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Task 028 round 4 (L-223): a window that changes only while the encoder opens and is still otherwise (a capture delivers on change only). Picture 0 at
    /// once (slot 0); the pictures `during` are produced 1, 2, ... ms after it - while the encoder opens, so they are warm-up by their stamps - and come out
    /// one per read when the recorder reads again; optionally ONE later change `after` = (milliseconds after the time axis was published, picture number),
    /// stamped when it is delivered. The base is the `Recording` phase the recorder reports, NOT the moment the warm-up picture came out: since Task 041
    /// (ADR 0071) the recorder polls the source while the encoder opens, so that moment is the START of the wait and a slow (cold) encoder start would
    /// put the "later" change into the warm-up, where it is - correctly - carried as the newest warm-up picture. Nothing else is ever delivered. A number equal to 0 in `during` is a compositor repeat of slot 0.
    pub struct ArmingFeed {
        binding: SourceBinding,
        during: Vec<u32>,
        after: Option<(u64, u32)>,
        /// draw the local pattern (the number only between the rows of the sparse fingerprint, L-220)
        local: bool,
        /// the source ends (`FeedEvent::End`) right after the pictures `during`
        end_after_during: bool,
        step: usize,
        first_at: Option<Instant>,
        /// the moment the recorder reported the `Recording` phase (the common time axis is published)
        recording_at: Option<Instant>,
        pool: Option<Arc<BufferPool>>,
        stats: FeedStats,
    }

    impl ArmingFeed {
        pub fn new(during: &[u32], after: Option<(u64, u32)>) -> Self {
            ArmingFeed {
                binding: binding(),
                during: during.to_vec(),
                after,
                local: false,
                end_after_during: false,
                step: 0,
                first_at: None,
                recording_at: None,
                pool: None,
                stats: FeedStats::default(),
            }
        }
        pub fn local_pattern(mut self) -> Self {
            self.local = true;
            self
        }
        pub fn ending_after_warm_up(mut self) -> Self {
            self.end_after_during = true;
            self
        }
        pub fn is_local(&self) -> bool {
            self.local
        }
    }

    impl FrameFeed for ArmingFeed {
        fn binding(&self) -> SourceBinding {
            self.binding
        }
        fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), recording_core::RecError> {
            self.pool = Some(pool);
            Ok(())
        }
        fn next(&mut self, timeout: Duration) -> FeedEvent {
            let Some(pool) = self.pool.clone() else {
                return FeedEvent::End;
            };
            let now = Instant::now();
            let first = *self.first_at.get_or_insert(now);
            if self.end_after_during && self.step > self.during.len() {
                return FeedEvent::End;
            }
            let (n, at) = if self.step == 0 {
                (0, now)
            } else if self.step <= self.during.len() {
                (
                    self.during[self.step - 1],
                    first + Duration::from_millis(self.step as u64),
                )
            } else if let Some((ms, n)) = self.after
                && self.step == self.during.len() + 1
            {
                // nothing later is delivered before the time axis exists: a deterministic base, whatever the speed of the encoder's start
                let Some(axis) = self.recording_at else {
                    std::thread::sleep(timeout.min(Duration::from_millis(5)));
                    return FeedEvent::Idle;
                };
                let due = axis + Duration::from_millis(ms);
                if now < due {
                    std::thread::sleep((due - now).min(timeout));
                    if Instant::now() < due {
                        return FeedEvent::Idle;
                    }
                }
                (n, Instant::now())
            } else {
                std::thread::sleep(timeout);
                return FeedEvent::Idle;
            };
            self.step += 1;
            let mut buf = pool.take();
            if self.local {
                assert!(recording_core::synthetic::fill_local_bgra(
                    &mut buf, 640, 360, n
                ));
            } else {
                fill_bgra(&mut buf, 640, 360, n);
            }
            self.stats.delivered += 1;
            self.stats.copies += 1;
            FeedEvent::Picture {
                data: buf,
                at: Some(at),
            }
        }
        fn stats(&self) -> FeedStats {
            self.stats
        }
        fn phase(&mut self, phase: StartupPhase, _since_start_us: u64) {
            if phase == StartupPhase::Recording {
                self.recording_at = Some(Instant::now());
            }
        }
    }
}

/// Task 028 / L-212: a source that runs at the output rate, with a delivery lag that jumps around by 24 ms (nearly a whole 33 ms slot) and with two
/// repeated deliveries of every picture (as a compositor does), loses NO picture and repeats nothing: the recording holds every picture once, in order.
#[test]
fn a_stamped_source_at_the_output_rate_loses_no_picture_in_spite_of_jitter_and_repeated_deliveries()
{
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-stamped|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-stamped");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 90);
    // arrival lags (us): a wandering delay of 0..22 ms (two thirds of a slot, as measured on the real window path), at most 6 ms between neighbours
    let lags = [
        0, 6_000, 12_000, 18_000, 22_000, 16_000, 10_000, 4_000, 9_000, 15_000, 20_000, 13_000,
        7_000, 2_000,
    ];
    let feed = live_feed::StampedFeed::new(30.0, 160, 30_000, &lags, &[7_000, 14_000])
        .measuring_stalls(c.part_path());
    let clock = feed.clock();
    let r = live_feed::run_stamped(&c, feed);
    let k = clock.lock().map(|k| k.clone()).unwrap_or_default();
    // Task 028, L-225 (diagnostics, no assertion is relaxed by it): thinning is the designed, counted answer to a stall of the recorder's thread; the
    // deterministic replay of exactly this schedule in `pipeline::tests` proves 0 thinned pictures without a stall. The stalls (intervals in which the
    // recorder's thread did not look at the source) and the source's own drawing time are printed so that a failure here can be attributed.
    println!(
        "SYNTH|live-stamped|superseded {}|duplicated {}|merged {}|warm {}|stalls {}|max gap {} us|render {} x, total {} us, max {} us|compare max {} us|{:?}",
        r.frames_superseded,
        r.frames_duplicated,
        r.frames_identical_merged,
        r.warmup_discarded,
        k.stalls_total,
        k.max_gap_us,
        k.render_count,
        k.render_us_total,
        k.render_us_max,
        r.dedup.compare_ns_max / 1000,
        k.stalls_us
    );
    assert!(
        k.ready_after_begin.is_some(),
        "the stall measurement never started: {k:?}"
    );
    assert!(
        k.stalls_us.len() as u64 == k.stalls_total,
        "more stalls than the bounded list holds: {k:?}"
    );
    assert_clean(&r);
    assert_eq!(r.frames_written, 90);
    assert_eq!(r.frames_refused, 0, "{r:?}");
    assert!(r.frames_identical_merged > 0, "repeats were merged: {r:?}");
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "every delivery is accounted for: {r:?}"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &s.0.join("final.mp4")).unwrap_or_else(|e| {
        let _ = &e;
        video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e2| panic!("{e2}"))
    });
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    assert!(
        seq.windows(2).all(|w| w[1] >= w[0]),
        "pictures out of order: {seq:?}"
    );
    // consecutive pictures differ by at most one number (no picture skipped), apart from the very start where the clock was not running yet
    let jumps: Vec<(u32, u32)> = seq
        .windows(2)
        .skip(1) // slot 0 is the first picture; what arrived while the encoder opened is warm-up (counted), so 0 -> k is expected
        .filter(|w| w[1] > w[0] + 1)
        .map(|w| (w[0], w[1]))
        .collect();
    // NO UNEXPLAINED LOSS: every picture missing from the file was thinned by the slot stage and is counted. (On an idle machine this test sees 0; when the
    // recorder thread is starved by the other tests a few pictures can be thinned - counted, never silent.)
    let missing: u32 = jumps.iter().map(|(a, b)| b - a - 1).sum();
    // (up to two more can be thinned while the clock is armed: that gap lies before slot 1 and is part of the counted warm-up)
    assert!(
        u64::from(missing) <= r.frames_superseded && r.frames_superseded <= u64::from(missing) + 2,
        "pictures missing from the file must be the counted ones: {jumps:?} {r:?}"
    );
    assert!(
        r.frames_superseded <= 6,
        "stalls of the recorder's thread {:?} (source drawing max {} us) {r:?}",
        k.stalls_us,
        k.render_us_max
    );
    assert!(
        r.frames_duplicated <= r.frames_superseded + 2,
        "a repeat is the other side of a thinned picture, or an edge effect: {r:?}"
    );
}

/// A source faster than the output (60 Hz into 30 fps): the surplus is thinned and COUNTED; the file stays ordered; the delivery identity holds.
#[test]
fn a_faster_source_is_thinned_in_order_and_every_thinned_picture_is_counted() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-fast|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-fast");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 60);
    let feed = live_feed::StampedFeed::new(60.0, 260, 30_000, &[0, 2_000, 5_000], &[]);
    let r = live_feed::run_stamped(&c, feed);
    assert_clean(&r);
    assert_eq!(r.frames_written, 60);
    assert!(r.frames_superseded >= 40, "the surplus was counted: {r:?}");
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "{r:?}"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    assert!(seq.windows(2).all(|w| w[1] >= w[0]), "{seq:?}");
}

/// L-212: the end of the source while the clock is being aligned (or while the encoder is still opening) is a defined, accounted result - never a panic, never
/// a silent success with a wrong number of frames, never lost pictures.
#[test]
fn a_stop_during_arming_or_alignment_gives_a_defined_and_accounted_result() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-early-stop|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    for end_ms in [0u64, 40, 120, 400, 900] {
        let s = Scratch::new(&format!("live-early-{end_ms}"));
        let c = live_feed::live_cfg(&ffmpeg, &s.0, 300);
        let feed = live_feed::StampedFeed::new(30.0, 400, 10_000, &[0, 5_000], &[7_000])
            .ending_at_ms(end_ms);
        let r = recording_core::pipeline::run_live(&c, Box::new(feed));
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                // refusing to start is a defined result as well
                println!("SYNTH|live-early-stop|end {end_ms} ms|error: {e}");
                continue;
            }
        };
        println!(
            "SYNTH|live-early-stop|end {end_ms} ms|written {} planned {} fault {:?} complete {} delivered {} offered {} warm {} pending {} refused {} merged {} superseded {}",
            r.frames_written,
            r.frames_planned,
            r.fault,
            r.complete(),
            r.feed.delivered,
            r.frames_offered,
            r.warmup_discarded,
            r.frames_pending_at_end,
            r.frames_refused,
            r.frames_identical_merged,
            r.frames_superseded
        );
        // accounting: every delivered picture is somewhere
        assert_eq!(
            r.feed.delivered,
            r.frames_offered
                + r.frames_superseded
                + r.frames_identical_merged
                + r.warmup_discarded
                + r.frames_pending_at_end
                + r.frames_refused,
            "end at {end_ms} ms: {r:?}"
        );
        if r.complete() {
            // a recording that claims to be complete has exactly the frames it planned, and they are in the file
            assert_eq!(r.frames_written, r.frames_planned, "end at {end_ms} ms");
            if r.frames_written > 0 {
                let v = video_facts(&ffmpeg, &ffprobe, &c.final_path())
                    .unwrap_or_else(|e| panic!("end at {end_ms} ms: {e}"));
                assert_eq!(v.indices.len() as u64, r.frames_written);
            }
        } else if !r.startup.reached_recording() && r.fault.is_none() {
            // Task 041 (L-291): ended before the time axis - nothing is published under the name of a recording
            assert!(
                !c.final_path().exists() && !c.part_path().exists(),
                "end at {end_ms} ms: warm-up material was published or left: {r:?}"
            );
        } else {
            assert!(r.fault.is_some() || r.frames_written == 0, "{r:?}");
        }
    }
}

#[test]
fn a_live_source_is_recorded_by_the_same_recorder_and_every_stage_is_accounted_for() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-feed|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-clean");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 90);
    let r = live_feed::run(
        &c,
        live_feed::TestFeed::new(live_feed::binding(), 30.0, vec![]),
    );
    assert_clean(&r);
    assert_eq!(r.stop_reason, Some(StopReason::UserRequest));
    assert_eq!(r.frames_written, 90, "the recording has its planned length");
    // every output slot is either a picture of the source or a counted repeat
    assert_eq!(
        r.frames_written,
        r.frames_offered - r.queue.dropped + r.frames_duplicated,
        "slots = accepted pictures + repeats: {r:?}"
    );
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "every picture the source delivered is accounted for: {r:?}"
    );
    assert!(r.arm_ms < 15_000);
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices.len(), 90);
    let seq: Vec<u32> = v
        .indices
        .iter()
        .map(|i| i.expect("a picture without an index"))
        .collect();
    assert!(
        seq.windows(2).all(|w| w[0] <= w[1]),
        "pictures out of order: {seq:?}"
    );
    assert_eq!(seq[0], 0);
    let distinct = {
        let mut d = seq.clone();
        d.dedup();
        d.len() as u64
    };
    assert_eq!(
        distinct,
        r.frames_written - r.frames_duplicated,
        "the number of different pictures in the FILE equals the recorder's own count"
    );
}

/// Task 041, L-291: a live session that ended before the time axis existed recorded NOTHING: no file of the session is left under the name of a recording
/// (and none for a recovery to rebuild), the manifest says so, nothing was refused or lost, and every delivery is accounted for.
fn assert_never_recorded(r: &SyntheticReport, c: &SyntheticConfig) {
    assert!(r.fault.is_none(), "fault: {:?} | {}", r.fault, r.log_tail);
    assert_eq!(r.stop_reason, Some(StopReason::UserRequest), "{r:?}");
    assert!(!r.startup.reached_recording(), "{r:?}");
    assert!(!r.finalized && !r.complete(), "not a recording: {r:?}");
    assert_eq!(r.frames_refused, 0, "{r:?}");
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "every delivery is accounted for: {r:?}"
    );
    assert!(
        !c.final_path().exists(),
        "a file under the name of a recording was published: {r:?}"
    );
    assert!(
        !c.part_path().exists(),
        "the warm-up material was left behind: {r:?}"
    );
    assert!(
        c.pcm_paths().iter().all(|p| !p.exists()),
        "audio files of a session that never recorded were left behind"
    );
    let (l, _) = SegmentLedger::load_manifest(
        &c.manifest_path(),
        LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        },
    )
    .unwrap_or_else(|e| panic!("the manifest of the session is unreadable: {e}"));
    assert_eq!(l.phase(), Phase::NeverRecorded, "the manifest must say it");
    assert!(
        l.segments().all(|g| !g.closed),
        "no segment of a session that never recorded may be closed"
    );
}

/// Task 028, L-226: the checks every early end of a live source shares - a clean, finalised recording whose file holds exactly the planned frames, in order,
/// with every delivery accounted for and nothing of the recording left unfinished. Returns the decoded picture numbers.
fn assert_early_end(
    r: &SyntheticReport,
    c: &SyntheticConfig,
    ffmpeg: &Path,
    ffprobe: &Path,
) -> Vec<u32> {
    assert_clean(r);
    assert_eq!(r.stop_reason, Some(StopReason::UserRequest), "{r:?}");
    assert_eq!(r.frames_planned, r.frames_written, "{r:?}");
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "every delivery is accounted for: {r:?}"
    );
    assert_eq!(r.frames_refused, 0, "{r:?}");
    // the recording is finished and nothing of it is left half-done
    assert!(c.final_path().exists(), "no final file: {r:?}");
    // Task 041 (L-291): the finished segment is closed in a manifest that says "recording" (a finished recording is never marked as warm-up)
    assert_eq!(manifest_phase(c), Phase::Recording, "{r:?}");
    assert!(
        !c.part_path().exists(),
        "the unfinished segment was not finalised away: {r:?}"
    );
    let v = video_facts(ffmpeg, ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices.len() as u64, r.frames_written, "{r:?}");
    let seq: Vec<u32> = v
        .indices
        .iter()
        .map(|i| i.expect("a picture without an index"))
        .collect();
    assert_eq!(seq[0], 0, "slot 0 is the first picture: {seq:?}");
    assert!(
        seq.windows(2).all(|w| w[0] <= w[1]),
        "pictures out of order: {seq:?}"
    );
    let distinct = {
        let mut d = seq.clone();
        d.dedup();
        d.len() as u64
    };
    assert_eq!(
        distinct,
        r.frames_written - r.frames_duplicated,
        "the different pictures in the FILE are the recorder's own count: {r:?}"
    );
    seq
}

/// The ACTIVE recording ends because the source ends (Task 028, L-226: the end is scripted 1.5 s after the encoder became ready - the writer's own readiness
/// signal, its output file is non-empty - so the scenario no longer depends on how long the encoder took to start; the start-up cases are separate tests below).
#[test]
fn a_live_source_can_end_the_recording_early_and_the_file_has_exactly_that_length() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-end|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-end");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 600);
    let feed = live_feed::TestFeed::new(
        live_feed::binding(),
        30.0,
        vec![(1500, live_feed::Script::End)],
    )
    .scripted_from_readiness(c.part_path())
    .scripted_from_recording();
    let clock = feed.clock();
    let r = live_feed::run(&c, feed);
    let k = clock.lock().map(|k| k.clone()).unwrap_or_default();
    println!(
        "SYNTH|live-end|arm {} ms|Recording {:?}|end {:?}|written {}|superseded {}|duplicated {}",
        r.arm_ms,
        k.recording_after_begin,
        k.end_after_begin,
        r.frames_written,
        r.frames_superseded,
        r.frames_duplicated
    );
    let seq = assert_early_end(&r, &c, &ffmpeg, &ffprobe);
    // the source saw the output file only after the recorder's clock was armed; the scenario really started at the announcement and ended 1.5 s after it (L-384)
    assert!(!k.never_announced, "{k:?}");
    let ready = k
        .ready_after_begin
        .expect("the source never saw the encoder ready");
    let recording = k
        .recording_after_begin
        .expect("Recording was never announced");
    let end = k.end_after_begin.expect("the source never ended");
    // (`arm_ms` counts from just before `begin`, the source's clock from inside it: a preemption between the two shifts them apart, hence 50 ms of slack;
    // the source cannot see the output file earlier anyway - before arming it is called only until slot 0 exists, before the encoder has any input)
    assert!(
        ready.as_millis() + 50 >= u128::from(r.arm_ms),
        "readiness seen before the clock was armed: {k:?} {r:?}"
    );
    assert!(recording >= ready, "{k:?}");
    assert!(end >= recording + Duration::from_millis(1500), "{k:?}");
    assert!(
        (20..=75).contains(&r.frames_written),
        "about 1.5 s of active recording: {}",
        r.frames_written
    );
    // nothing after the end is in the file
    let last = k.last_picture.expect("no picture was delivered");
    assert!(seq.iter().all(|n| *n <= last), "{seq:?} last {last}");
}

/// Task 028, L-226: the source ends while the encoder is still starting (a controlled slow start of 1.2 s; the source ends 0.3 s after `begin`): the recording
/// is the one picture it had (slot 0), finished cleanly - never a frozen picture stretched over a timeline the source did not live through.
#[test]
fn a_live_source_that_ends_before_the_encoder_is_ready_gives_no_recording_and_no_file() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!(
            "SYNTH|live-end-before-ready|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl"
        );
        return;
    };
    let slow = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-slowstart-end-before-ready");
    let c = live_feed::live_cfg(&slow, &s.0, 600);
    let feed = live_feed::TestFeed::new(
        live_feed::binding(),
        30.0,
        vec![(300, live_feed::Script::End)],
    );
    let clock = feed.clock();
    let r = live_feed::run(&c, feed);
    let k = clock.lock().map(|k| k.clone()).unwrap_or_default();
    println!(
        "SYNTH|live-end-before-ready|arm {} ms|end {:?}|written {}|warm {}|pending {}",
        r.arm_ms, k.end_after_begin, r.frames_written, r.warmup_discarded, r.frames_pending_at_end
    );
    // the slow start really happened (the finalisation had to wait for the slow helper: the double's 1.2 s wait starts with the helper process, so
    // 1.1 s is the safe lower bound of the wall time) and the source had ended (on its own clock) before the encoder was ready
    assert!(
        r.wall_ms >= 1100,
        "the controlled slow start did not happen: {r:?}"
    );
    // Task 041 (ADR 0071): the end of the source during the encoder's start-up is SEEN AT ONCE (the wait polls the source; before, it was noticed only
    // when the encoder was ready, up to the 20 s limit): the wait ended near the 300 ms of the script, long before the 1.2 s slow start was over,
    // the session never published a time axis and never said "recording"
    assert!(
        r.arm_ms < 1000,
        "the end of the source was not noticed during the start-up: {r:?}"
    );
    assert!(
        !r.startup.reached_recording()
            && r.startup.recording_after_ready()
            && r.startup.is_ordered(),
        "a session that ended in the preparation must never have been 'recording': {:?}",
        r.startup
    );
    // ... and must never have published the time axis (the origin of the audio tracks): the helper was not ready (independent review of Task 041, M1)
    assert!(
        r.origin.is_none(),
        "a time axis was published for a session that never became ready: {r:?}"
    );
    // Task 041 (L-291): the one picture it had is the encoder's priming picture: not a recording, not published, not left on disk
    let _ = (&ffmpeg, &ffprobe);
    assert_never_recorded(&r, &c);
    assert_eq!(r.frames_written, 1, "only slot 0 existed: {r:?}");
    assert_eq!(r.frames_pending_at_end, 0, "{r:?}");
}

/// Task 028, L-226: the source ends while the recorder arms its clock (60 ms after readiness: the warm-up drain and the phase alignment take longer than that
/// at 30 Hz - eight pictures). Defined result: slot 0 only, finished; the pictures seen while arming are accounted for (warm-up or waiting), none is recorded.
#[test]
fn a_live_source_that_ends_while_the_clock_is_armed_gives_no_recording_and_no_file() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-end-arming|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-end-arming");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 600);
    let feed = live_feed::TestFeed::new(
        live_feed::binding(),
        30.0,
        vec![(60, live_feed::Script::End)],
    )
    .scripted_from_readiness(c.part_path());
    let clock = feed.clock();
    let r = live_feed::run(&c, feed);
    let k = clock.lock().map(|k| k.clone()).unwrap_or_default();
    println!(
        "SYNTH|live-end-arming|arm {} ms|ready seen {:?}|end {:?}|written {}|warm {}|pending {}|delivered {}",
        r.arm_ms,
        k.ready_after_begin,
        k.end_after_begin,
        r.frames_written,
        r.warmup_discarded,
        r.frames_pending_at_end,
        r.feed.delivered
    );
    let _ = (&ffmpeg, &ffprobe);
    assert_never_recorded(&r, &c);
    assert_eq!(r.frames_written, 1, "the clock never ran: {r:?}");
    assert!(
        r.feed.delivered >= 2 && r.warmup_discarded + r.frames_pending_at_end >= 1,
        "pictures were delivered while arming and are accounted for: {r:?}"
    );
}

/// Task 028, L-226: a controlled slow start (1.2 s) followed by an active recording of 1.5 s (from the announcement): the slow start costs nothing of the
/// active part. (The check that nothing from the start-up follows slot 0 is a guard, not the proof of the warm-up rules: this source is not read while the
/// encoder starts and then jumps to its current tick, so it cannot offer start-up pictures; stale start-up pictures are covered by the `BacklogFeed` and
/// `ArmingFeed` tests.)
#[test]
fn after_a_slow_encoder_start_the_active_recording_is_complete_and_holds_nothing_from_the_start_up()
{
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-slow-start|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let slow = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-slowstart-active");
    let c = live_feed::live_cfg(&slow, &s.0, 600);
    let feed = live_feed::TestFeed::new(
        live_feed::binding(),
        30.0,
        vec![(1500, live_feed::Script::End)],
    )
    .scripted_from_recording();
    let clock = feed.clock();
    let r = live_feed::run(&c, feed);
    let k = clock.lock().map(|k| k.clone()).unwrap_or_default();
    println!(
        "SYNTH|live-slow-start|arm {} ms|Recording {:?}|end {:?}|written {}|warm {}|carried {}",
        r.arm_ms,
        k.recording_after_begin,
        k.end_after_begin,
        r.frames_written,
        r.warmup_discarded,
        r.warmup_carried
    );
    // (the double's 1.2 s wait starts with the helper process, slightly before the recorder's `begun`: 1.1 s is the safe lower bound)
    assert!(
        r.arm_ms >= 1100,
        "the controlled slow start did not happen: {r:?}"
    );
    assert!(!k.never_announced, "{k:?}");
    let seq = assert_early_end(&r, &c, &ffmpeg, &ffprobe);
    assert!(
        (20..=75).contains(&r.frames_written),
        "about 1.5 s of active recording after the slow start: {r:?}"
    );
    // every picture after slot 0 was produced after the encoder became ready (>= 1.1 s = picture 33 of the source's clock)
    assert!(
        seq[1..].iter().all(|n| *n >= 33),
        "a picture from the start-up was recorded: {seq:?}"
    );
    let last = k.last_picture.expect("no picture was delivered");
    assert!(seq.iter().all(|n| *n <= last), "{seq:?} last {last}");
}

#[test]
fn a_live_source_that_is_lost_and_returns_is_resumed_and_one_that_is_replaced_is_refused() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-loss|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    // the same window comes back inside the grace period: resumed, the gap is a counted repeat
    let s = Scratch::new("live-return");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 150);
    let r = live_feed::run(
        &c,
        live_feed::TestFeed::new(
            live_feed::binding(),
            30.0,
            vec![
                (1800, live_feed::Script::Lost),
                (2300, live_feed::Script::Returned(live_feed::binding())),
            ],
        ),
    );
    assert_clean(&r);
    assert_eq!(r.source_stats.losses, 1);
    assert_eq!(r.source_stats.resumes, 1, "{r:?}");
    assert!(r.frames_duplicated >= 8, "the gap must be filled: {r:?}");
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices.len() as u64, r.frames_written);

    // another window (same pid, other handle) shows up: refused, the recording ends with what existed
    let s = Scratch::new("live-other");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 300);
    let other = recording_core::session::SourceBinding {
        hwnd: 78,
        ..live_feed::binding()
    };
    let r = live_feed::run(
        &c,
        live_feed::TestFeed::new(
            live_feed::binding(),
            30.0,
            vec![
                (1800, live_feed::Script::Lost),
                (2200, live_feed::Script::Returned(other)),
            ],
        ),
    );
    assert_eq!(r.stop_reason, Some(StopReason::SourceGone), "{r:?}");
    assert_eq!(r.source_stats.rejected_rebinds, 1);
    assert_eq!(r.source_stats.resumes, 0);
    assert!(r.finalized);
}

#[test]
fn a_source_lost_while_the_encoder_opens_is_not_recorded_as_a_frozen_picture() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-early-loss|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    // The source reports the loss 5 ms after it started: the recorder is still waiting for its encoder then (it does not read the source meanwhile).
    // The report must not be swallowed: the grace period runs out, the recording ends with SourceGone and holds only what existed.
    let s = Scratch::new("live-early-loss");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 300);
    let r = live_feed::run(
        &c,
        live_feed::TestFeed::new(
            live_feed::binding(),
            30.0,
            vec![(5, live_feed::Script::Lost)],
        ),
    );
    assert_eq!(r.stop_reason, Some(StopReason::SourceGone), "{r:?}");
    assert_eq!(r.source_stats.losses, 1, "{r:?}");
    assert!(r.finalized, "{r:?}");
    assert!(
        r.frames_written < 300,
        "a frozen picture must not fill the whole recording: {r:?}"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices.len() as u64, r.frames_written);
}

#[test]
fn a_live_source_must_be_paced_and_cannot_use_the_simulated_faults_of_the_synthetic_source() {
    let Some((ffmpeg, _)) = tools() else {
        println!("SYNTH|live-config|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-config");
    let mut c = live_feed::live_cfg(&ffmpeg, &s.0, 30);
    c.paced = false;
    let feed = live_feed::TestFeed::new(live_feed::binding(), 30.0, vec![]);
    assert!(recording_core::pipeline::run_live(&c, Box::new(feed)).is_err());
    let mut c = live_feed::live_cfg(&ffmpeg, &s.0, 30);
    c.skip_frames = vec![3];
    let feed = live_feed::TestFeed::new(live_feed::binding(), 30.0, vec![]);
    assert!(recording_core::pipeline::run_live(&c, Box::new(feed)).is_err());
    assert!(
        !s.0.join("seg-000000.mp4.part").exists(),
        "nothing is created for a refused configuration"
    );
}

/// Task 028 round 2 (L-214 fix, review): pictures that are still in the source's own stages when the clock is armed are warm-up, however slowly they come out:
/// they are counted, they never anchor the phase search and they never reach the recording.
#[test]
fn a_backlog_of_stale_pictures_at_the_start_is_counted_warm_up_and_never_recorded() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-backlog|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-backlog");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 60);
    let r = recording_core::pipeline::run_live(&c, Box::new(live_feed::BacklogFeed::new(5)))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(r.frames_written, 60, "{r:?}");
    assert!(r.warmup_discarded >= 5, "the backlog is counted: {r:?}");
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "every delivery is accounted for: {r:?}"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    // slot 0 is the first picture (number 0); everything after it is fresh (>= 100), in order - no stale picture (1..=5) was recorded
    assert!(
        seq.iter().skip(1).all(|n| *n >= 100),
        "a stale picture reached the recording: {seq:?}"
    );
    assert!(seq.windows(2).all(|w| w[1] >= w[0]), "{seq:?}");
}

// ---- Task 028 round 4, L-223: what the window shows when the clock starts ----

fn assert_every_delivery_accounted(r: &SyntheticReport) {
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "every delivery is accounted for: {r:?}"
    );
}

fn run_arming(
    name: &str,
    frames: u64,
    feed: live_feed::ArmingFeed,
) -> Option<(SyntheticReport, Vec<u32>)> {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|{name}|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return None;
    };
    let s = Scratch::new(name);
    let c = live_feed::live_cfg(&ffmpeg, &s.0, frames);
    let local = feed.is_local();
    let r =
        recording_core::pipeline::run_live(&c, Box::new(feed)).unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(r.frames_written, frames, "{r:?}");
    assert_every_delivery_accounted(&r);
    let v = if local {
        video_facts_local(&ffmpeg, &ffprobe, &c.final_path())
    } else {
        video_facts(&ffmpeg, &ffprobe, &c.final_path())
    }
    .unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    assert_eq!(seq.len() as u64, frames, "{seq:?}");
    assert_eq!(seq[0], 0, "slot 0 is the first picture: {seq:?}");
    Some((r, seq))
}

/// L-223: a window that changed while the encoder opened and then stands still (the capture delivers nothing more) is recorded with its NEW picture from
/// slot 1 on. Before the fix the newest warm-up picture was discarded and the file showed the older slot-0 picture for the whole recording.
#[test]
fn a_window_that_changed_while_the_encoder_opened_and_then_stands_still_shows_its_new_picture() {
    let Some((r, seq)) = run_arming(
        "live-arm-change",
        60,
        live_feed::ArmingFeed::new(&[1], None),
    ) else {
        return;
    };
    assert_eq!(r.warmup_carried, 1, "{r:?}");
    assert_eq!(
        (r.frames_offered, r.warmup_discarded, r.frames_superseded),
        (2, 0, 0),
        "{r:?}"
    );
    assert!(seq[1..].iter().all(|n| *n == 1), "{seq:?}");
}

/// L-223 with a change the sparse fingerprint cannot see (L-220): the newest warm-up picture differs from slot 0 only between the fingerprint rows; the exact
/// comparison decides, so it is still recorded.
#[test]
fn a_change_while_the_encoder_opened_that_the_sparse_fingerprint_misses_is_still_recorded() {
    let Some((r, seq)) = run_arming(
        "live-arm-local",
        60,
        live_feed::ArmingFeed::new(&[1], None).local_pattern(),
    ) else {
        return;
    };
    assert_eq!(r.warmup_carried, 1, "{r:?}");
    assert!(
        r.dedup.fingerprint_collisions >= 1,
        "the exact comparison told them apart: {r:?}"
    );
    assert!(seq[1..].iter().all(|n| *n == 1), "{seq:?}");
}

/// L-223, the other side: a still window (only compositor repeats of slot 0 while the encoder opened) gets nothing extra - no picture is offered twice,
/// the repeats are counted warm-up and every slot after slot 0 is the writer's counted repeat.
#[test]
fn a_still_window_records_one_picture_and_counts_its_warm_up_repeats() {
    let Some((r, seq)) = run_arming(
        "live-arm-still",
        60,
        live_feed::ArmingFeed::new(&[0, 0], None),
    ) else {
        return;
    };
    assert_eq!(r.warmup_carried, 0, "{r:?}");
    assert_eq!(
        (r.frames_offered, r.warmup_discarded, r.frames_duplicated),
        (1, 2, 59),
        "{r:?}"
    );
    assert!(seq.iter().all(|n| *n == 0), "{seq:?}");
}

/// L-223 (review, round 4): the source ends while a warm-up picture is held (before slot 1 closes): the held picture is returned and counted exactly once,
/// never recorded, and the result is defined (a short complete recording or an explicit fault), never a panic.
#[test]
fn a_source_that_ends_while_a_warm_up_picture_is_held_counts_it_once() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-arm-end|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-arm-end");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 60);
    let feed = live_feed::ArmingFeed::new(&[1, 2], None).ending_after_warm_up();
    let Ok(r) = recording_core::pipeline::run_live(&c, Box::new(feed)) else {
        // refusing to start is a defined result as well
        return;
    };
    assert_every_delivery_accounted(&r);
    assert_eq!(
        (r.warmup_carried, r.warmup_discarded, r.frames_offered),
        (0, 2, 1),
        "{r:?}"
    );
    if r.complete() && r.frames_written > 0 {
        assert_eq!(r.frames_written, r.frames_planned, "{r:?}");
        let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
        let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
        assert!(seq.iter().all(|n| *n == 0), "{seq:?}");
    } else {
        assert!(r.fault.is_some() || r.frames_written <= 1, "{r:?}");
    }
}

/// L-223: a change while the encoder opened and a later change (1 s after the time axis was published, whatever the speed of the encoder's start) are both
/// recorded, in order: slot 0, then the warm-up picture until the later change, then the later picture. Only the newest warm-up picture is used, and only
/// once. (Task 041, session 8: the later change used to be timed from the recorder's re-read, which since ADR 0071 happens at the START of the encoder wait;
/// a cold start longer than 1 s then made the later picture a warm-up picture, carried as the newest one - correct behaviour, wrong fixture.)
#[test]
fn a_change_while_arming_and_a_later_change_are_both_recorded_in_order() {
    let Some((r, seq)) = run_arming(
        "live-arm-later",
        90,
        live_feed::ArmingFeed::new(&[1], Some((1_000, 2))),
    ) else {
        return;
    };
    assert_eq!((r.warmup_carried, r.frames_offered), (1, 3), "{r:?}");
    assert_eq!(seq[1], 1, "{seq:?}");
    assert!(seq.windows(2).all(|w| w[1] >= w[0]), "{seq:?}");
    assert!(seq.iter().all(|n| *n <= 2), "{seq:?}");
    assert!(
        seq.iter().filter(|n| **n == 1).count() >= 15,
        "the warm-up picture stands until the change ~1 s later: {seq:?}"
    );
    assert_eq!(seq.last(), Some(&2), "{seq:?}");
}

/// D-171 kept with the L-223 change: a source at exactly the output rate (no jitter; the stamps come from its schedule, so the result does not depend on
/// how fast this machine is) always has a fresh picture ready for slot 1 - the warm-up picture is then never used (it would put an older picture in front
/// of the fresh one and leave a one-slot carry), and the pictures follow without a gap that is not counted.
#[test]
fn a_source_at_the_output_rate_never_gets_a_warm_up_picture_in_slot_1() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-arm-fresh|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-arm-fresh");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 90);
    let feed = live_feed::StampedFeed::new(30.0, 400, 30_000, &[0], &[]);
    let r = live_feed::run_stamped(&c, feed);
    assert_clean(&r);
    assert_eq!(r.frames_written, 90, "{r:?}");
    assert_every_delivery_accounted(&r);
    assert!(
        r.warmup_discarded > 0,
        "pictures came while the encoder opened: {r:?}"
    );
    assert_eq!(
        r.warmup_carried, 0,
        "a fresh picture was ready for slot 1: {r:?}"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    assert_eq!(seq[0], 0, "{seq:?}");
    assert!(seq.windows(2).all(|w| w[1] >= w[0]), "{seq:?}");
    let missing: u32 = seq
        .windows(2)
        .skip(1)
        .filter(|w| w[1] > w[0] + 1)
        .map(|w| w[1] - w[0] - 1)
        .sum();
    assert!(
        u64::from(missing) <= r.frames_superseded,
        "pictures missing from the file must be counted ones: {missing} {seq:?} {r:?}"
    );
}

/// Slot 1 of a source at the output rate, with and without a stall of the recorder's thread right after the start (L-371): the file holds 90 pictures,
/// slot 1 shows the first picture produced after the clock started (pictures 1..=`warmup_discarded` are all warm-up, so that one is the next number), no
/// warm-up picture is carried and every delivery is accounted for. With `MF_TEST_TRACE` set, the per-picture trace is written there.
fn fresh_slot_1(name: &str, stall_ms: u64) {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|{name}|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let trace = std::env::var_os("MF_TEST_TRACE").map(PathBuf::from);
    if trace.is_some() {
        recording_core::trace::enable(0, 100_000);
    }
    let s = Scratch::new(name);
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 90);
    let mut feed = live_feed::StampedFeed::new(30.0, 400, 30_000, &[0], &[]);
    if stall_ms > 0 {
        feed = feed.stalling_at_start_ms(stall_ms);
    }
    let r = live_feed::run_stamped(&c, feed);
    if let Some(p) = trace {
        recording_core::trace::write_csv(&p).unwrap_or_else(|e| panic!("{e}"));
    }
    assert_clean(&r);
    assert_eq!(r.frames_written, 90, "{r:?}");
    assert_every_delivery_accounted(&r);
    assert_eq!(r.warmup_carried, 0, "a fresh picture was ready: {r:?}");
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    println!(
        "SYNTH|{name}|warmup_discarded={} carried={} superseded={} duplicated={} skipped={} offered={} written={}|first={:?}",
        r.warmup_discarded,
        r.warmup_carried,
        r.frames_superseded,
        r.frames_duplicated,
        r.frames_skipped,
        r.frames_offered,
        r.frames_written,
        seq.get(..8)
    );
    assert_eq!(seq[0], 0, "{seq:?}");
    assert_eq!(u64::from(seq[1]), r.warmup_discarded + 1, "{seq:?} {r:?}");
    assert!(seq.windows(2).all(|w| w[1] >= w[0]), "{seq:?}");
    let missing: u32 = seq
        .windows(2)
        .skip(1)
        .filter(|w| w[1] > w[0] + 1)
        .map(|w| w[1] - w[0] - 1)
        .sum();
    assert!(
        u64::from(missing) <= r.frames_superseded,
        "{missing} {seq:?} {r:?}"
    );
}

#[test]
fn slot_1_of_an_undisturbed_start_shows_the_first_picture_after_the_clock_started() {
    fresh_slot_1("l371-no-stall", 0);
}

#[test]
fn a_stall_right_after_the_start_still_records_a_fresh_picture_in_slot_1() {
    fresh_slot_1("l371-stall-175", 175);
}

/// L-223 after a slow start: a backlog of stale pictures (1..=5, all from before arming) is warm-up; when the window then stands still its NEWEST picture
/// (5) is what it shows, so that one is recorded once as slot 1 - the older ones never.
#[test]
fn a_backlog_followed_by_a_still_window_records_only_its_newest_picture() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-backlog-still|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-backlog-still");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 60);
    let r = recording_core::pipeline::run_live(
        &c,
        Box::new(live_feed::BacklogFeed::new(5).then_still()),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(r.frames_written, 60, "{r:?}");
    assert_every_delivery_accounted(&r);
    assert_eq!(
        (r.warmup_carried, r.warmup_discarded, r.frames_offered),
        (1, 4, 2),
        "{r:?}"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    assert_eq!(seq[0], 0, "{seq:?}");
    assert!(seq[1..].iter().all(|n| *n == 5), "{seq:?}");
}

/// D-171 kept with the L-223 change (slow encoder start): a backlog LONGER than the drain's time bound (40 stale pictures 12 ms apart = 480 ms; the drain
/// stops at 250 ms, the rest reaches the phase search) followed by a window animating at the output rate: no stale picture reaches the file and the fresh
/// pictures follow one another without a gap that is not counted (no carry from the warm-up).
#[test]
fn a_long_backlog_after_a_slow_start_is_warm_up_and_the_fresh_pictures_follow_without_loss() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-backlog-long|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-backlog-long");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 90);
    let r = recording_core::pipeline::run_live(&c, Box::new(live_feed::BacklogFeed::new(40)))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_clean(&r);
    assert_eq!(r.frames_written, 90, "{r:?}");
    assert_every_delivery_accounted(&r);
    assert!(
        r.warmup_discarded >= 40,
        "the whole backlog is counted warm-up: {r:?}"
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    assert!(
        seq.iter().skip(1).all(|n| *n >= 100),
        "a stale picture reached the recording: {seq:?}"
    );
    assert!(seq.windows(2).all(|w| w[1] >= w[0]), "{seq:?}");
    let missing: u32 = seq
        .windows(2)
        .skip(1)
        .filter(|w| w[1] > w[0] + 1)
        .map(|w| w[1] - w[0] - 1)
        .sum();
    assert!(
        u64::from(missing) <= r.frames_superseded,
        "fresh pictures missing from the file must be counted ones: {missing} {seq:?} {r:?}"
    );
}

// ---- Task 028 round 3, L-220: pictures that differ only where the sparse fingerprint does not look ----

/// A counter that changes only in small cells between the rows the sparse fingerprint reads, delivered three times per picture with the jitter of a
/// compositor (the same schedule as the numbered-picture test above). Before the fix every delivery after the first looked like a repeat and the file showed
/// ONE picture for the whole recording (many counted repeats, no thinning); now the file is as complete as the numbered test's.
#[test]
fn pictures_that_differ_only_between_the_fingerprint_rows_are_all_recorded_and_decode_correctly() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-local|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-local");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 90);
    let lags = [
        0, 6_000, 12_000, 18_000, 22_000, 16_000, 10_000, 4_000, 9_000, 15_000, 20_000, 13_000,
        7_000, 2_000,
    ];
    let feed =
        live_feed::StampedFeed::new(30.0, 160, 30_000, &lags, &[7_000, 14_000]).local_pattern();
    let r = live_feed::run_stamped(&c, feed);
    assert_clean(&r);
    assert_eq!(r.frames_written, 90);
    assert_eq!(r.frames_refused, 0, "{r:?}");
    assert!(
        r.dedup.fingerprint_collisions > 0,
        "the exact comparison saw pictures the sparse fingerprint cannot tell apart: {r:?}"
    );
    assert!(
        r.frames_identical_merged > 0,
        "true repeats are still merged: {r:?}"
    );
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "every delivery is accounted for: {r:?}"
    );
    let v = video_facts_local(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v
        .indices
        .iter()
        .map(|i| i.expect("every decoded frame carries a readable local index"))
        .collect();
    assert!(
        seq.windows(2).all(|w| w[1] >= w[0]),
        "out of order: {seq:?}"
    );
    let missing: u32 = seq
        .windows(2)
        .skip(1)
        .filter(|w| w[1] > w[0] + 1)
        .map(|w| w[1] - w[0] - 1)
        .sum();
    // the same accounting as the numbered-picture test: what is missing from the file is thinning the slot stage counted
    assert!(
        u64::from(missing) <= r.frames_superseded + 2,
        "pictures missing from the file must be the counted ones: {missing} {r:?}"
    );
    // the old behaviour: one picture repeated for the whole file (dozens of repeats, nothing thinned)
    assert!(
        r.frames_duplicated <= r.frames_superseded + 6,
        "a repeat is the other side of a thinned picture, or an edge effect: {r:?}"
    );
    let distinct: std::collections::BTreeSet<u32> = seq.iter().copied().collect();
    assert!(
        distinct.len() as u64 + r.frames_duplicated + 2 >= r.frames_written,
        "repeats in the file are the counted ones: {} distinct, {r:?}",
        distinct.len()
    );
}

/// The same pictures with a delivery stall (the pictures of ~150 ms arrive late, in order) and a source that ends (`FeedEvent::End`, not a stop request:
/// a stop during an exact comparison is covered by inspection, the comparison being bounded) while the recorder runs: the file is valid, in order, every
/// delivery is accounted for and no picture is mistaken for a repeat.
#[test]
fn a_local_pattern_recording_survives_a_stall_and_the_end_of_the_source_with_every_picture_accounted()
 {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-local-stall|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-local-stall");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 400);
    // the stall sits late (picture 120, about 4 s) so that a slow start of the encoder under load cannot swallow it
    let mut lags = vec![0u64; 200];
    for (i, lag) in [150_000u64, 120_000, 90_000, 60_000, 30_000]
        .into_iter()
        .enumerate()
    {
        lags[120 + i] = lag;
    }
    let feed = live_feed::StampedFeed::new(30.0, 200, 30_000, &lags, &[7_000])
        .local_pattern()
        .ending_at_ms(6_500);
    let r = live_feed::run_stamped(&c, feed);
    assert_clean(&r);
    assert!(r.frames_written > 20, "{r:?}");
    assert!(r.dedup.fingerprint_collisions > 0, "{r:?}");
    assert_eq!(
        r.feed.delivered,
        r.frames_offered
            + r.frames_superseded
            + r.frames_identical_merged
            + r.warmup_discarded
            + r.frames_pending_at_end
            + r.frames_refused,
        "every delivery is accounted for: {r:?}"
    );
    let v = video_facts_local(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("local index")).collect();
    assert!(
        seq.windows(2).all(|w| w[1] >= w[0]),
        "out of order: {seq:?}"
    );
    // the stall explains a handful of repeats, not a recording that stands still (the old behaviour repeated one picture for the whole file)
    assert!(
        r.frames_duplicated <= r.frames_superseded + 14,
        "repeats beyond what the stall explains: {r:?}"
    );
    let distinct: std::collections::BTreeSet<u32> = seq.iter().copied().collect();
    assert!(
        distinct.len() as u64 + r.frames_duplicated + 2 >= r.frames_written,
        "repeats in the file are the counted ones: {} distinct, {r:?}",
        distinct.len()
    );
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------
// Task 041 (ADR 0071): recording start-up and readiness. "Recording" means the common time axis is published AFTER the encoder proved itself ready;
// stop, loss and failure in every phase of the preparation end cleanly. The controlled slow start (`helper-slowstart`, 1.2 s) makes the encoder's
// start-up long enough to tell "first picture", "encoder ready" and "recording" apart on the clock.
// ---------------------------------------------------------------------------------------------------------------------------------------------------
mod startup_contract {
    use super::*;
    use recording_core::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
    use recording_core::pipeline::run_live;
    use recording_core::session::SourceBinding;
    use recording_core::startup::StartupPhase;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    /// What the supervisor would see: the phases told to the source, with the time since `begin`, and the time of the first picture.
    #[derive(Default, Clone, Debug)]
    pub struct PhaseLog {
        pub first_picture: Option<Duration>,
        pub phases: Vec<(StartupPhase, Duration)>,
    }

    /// Wraps a test source and records the phases the recorder reports (the role of the worker's `LiveReport`).
    pub struct PhaseFeed {
        inner: live_feed::TestFeed,
        log: Arc<Mutex<PhaseLog>>,
        began: Option<Instant>,
        /// Set when the feed is dropped: the real feeds (WGC) release the captured source on `Drop`, so this is the moment the source is let go.
        released: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Drop for PhaseFeed {
        fn drop(&mut self) {
            self.released
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl PhaseFeed {
        pub fn new(inner: live_feed::TestFeed) -> (Self, Arc<Mutex<PhaseLog>>) {
            let log = Arc::new(Mutex::new(PhaseLog::default()));
            (
                PhaseFeed {
                    inner,
                    log: Arc::clone(&log),
                    began: None,
                    released: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                },
                log,
            )
        }
        /// The flag that tells, after the recording, whether the source was released.
        pub fn released_flag(&self) -> Arc<std::sync::atomic::AtomicBool> {
            Arc::clone(&self.released)
        }
    }

    impl FrameFeed for PhaseFeed {
        fn binding(&self) -> SourceBinding {
            self.inner.binding()
        }
        fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), recording_core::RecError> {
            self.began = Some(Instant::now());
            self.inner.begin(pool)
        }
        fn next(&mut self, timeout: Duration) -> FeedEvent {
            let ev = self.inner.next(timeout);
            if matches!(ev, FeedEvent::Picture { .. })
                && let (Some(b), Ok(mut l)) = (self.began, self.log.lock())
                && l.first_picture.is_none()
            {
                l.first_picture = Some(b.elapsed());
            }
            ev
        }
        fn stats(&self) -> FeedStats {
            self.inner.stats()
        }
        fn phase(&mut self, phase: StartupPhase, since_start_us: u64) {
            if let (Some(b), Ok(mut l)) = (self.began, self.log.lock()) {
                l.phases.push((phase, b.elapsed()));
            }
            self.inner.phase(phase, since_start_us);
        }
    }

    pub fn run(c: &SyntheticConfig, feed: PhaseFeed) -> SyntheticReport {
        run_live(c, Box::new(feed)).unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn words(l: &PhaseLog) -> Vec<StartupPhase> {
        l.phases.iter().map(|(p, _)| *p).collect()
    }
}

use recording_core::startup::StartupPhase;

/// K1/K4, M1/M2: with a start-up that takes 1.2 s, "recording" is announced only after the helper wrote its header and the time axis was published - not at
/// the first picture, not at the start of the process, not at the accepted pipe write. Also proves there is no circular wait (the priming picture goes to the
/// encoder BEFORE the wait: the real encoder cannot open without it) and that the start-up is stamped and ordered.
#[test]
fn recording_is_announced_only_after_the_encoder_is_ready_and_the_time_axis_exists() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|startup-order|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let slow = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-slowstart-startup-order");
    let c = live_feed::live_cfg(&slow, &s.0, 600);
    let inner = live_feed::TestFeed::new(
        live_feed::binding(),
        30.0,
        vec![(1500, live_feed::Script::End)],
    )
    .scripted_from_recording();
    let clock = inner.clock();
    let (feed, log) = startup_contract::PhaseFeed::new(inner);
    let r = startup_contract::run(&c, feed);
    let l = log.lock().map(|l| l.clone()).unwrap_or_default();
    let st = r.startup;
    println!(
        "SYNTH|startup-order|first picture {:?}|phases {:?}|startup {:?}|arm {} ms|wall {} ms|written {}",
        l.first_picture, l.phases, st, r.arm_ms, r.wall_ms, r.frames_written
    );
    // L-384: the source ends 1.5 s after the announcement itself, however long the preparation took; without one, the safety limit fails the test
    let k = clock.lock().map(|k| k.clone()).unwrap_or_default();
    assert!(!k.never_announced, "Recording was never announced: {k:?}");
    assert_clean(&r);
    // the order of the contract, each phase exactly once
    assert_eq!(
        startup_contract::words(&l),
        vec![
            StartupPhase::EncoderInitializing,
            StartupPhase::EncoderReady,
            StartupPhase::Recording
        ],
        "{l:?}"
    );
    let at = |p: StartupPhase| {
        l.phases
            .iter()
            .find(|(q, _)| *q == p)
            .map(|(_, t)| *t)
            .expect("phase missing")
    };
    let first = l.first_picture.expect("the source delivered no picture");
    let (init, ready, rec) = (
        at(StartupPhase::EncoderInitializing),
        at(StartupPhase::EncoderReady),
        at(StartupPhase::Recording),
    );
    assert!(first <= init && init <= ready && ready <= rec, "{l:?}");
    // M1: "recording" is NOT the first picture: the controlled slow start (1.2 s from the process start) separates them by (almost) all of it
    assert!(
        rec >= first + Duration::from_millis(1000),
        "'recording' was announced before the slow encoder could have been ready: first {first:?}, recording {rec:?}"
    );
    // M2: readiness is the helper's header, not the start of the process or the first accepted write: the stamp lies after the 1.2 s of the slow start
    let ready_us = st.helper_ready_us.expect("readiness never stamped");
    assert!(ready_us >= 1_100_000, "readiness stamped too early: {st:?}");
    assert!(
        st.init_us().is_some_and(|u| u >= 900_000),
        "the encoder start-up (priming picture to header) was not measured: {st:?}"
    );
    // the report: every step stamped, ordered, recording after readiness, time axis published (and the first picture after the priming one written)
    assert!(
        st.is_ordered() && st.recording_after_ready() && st.reached_recording(),
        "{st:?}"
    );
    for (name, v) in [
        ("spawn", st.spawn_us),
        ("begin", st.begin_us),
        ("first_picture", st.first_picture_us),
        ("first_write_done", st.first_write_done_us),
        ("helper_ready", st.helper_ready_us),
        ("t0_published", st.t0_published_us),
        ("first_slot_written", st.first_slot_written_us),
    ] {
        assert!(v.is_some(), "step {name} was not stamped: {st:?}");
    }
    assert!(
        st.t0_published_us >= st.helper_ready_us,
        "the axis is published after readiness: {st:?}"
    );
    // no circular wait: the whole recording took about the slow start plus the 1.5 s of the script, nowhere near the start-up limit
    assert!(r.wall_ms < 10_000, "{r:?}");
    // the file: slot 0 is the declared priming picture (far older than slot 1: the preparation is NOT presented as recorded material); from slot 1 on the
    // pictures follow each other without a gap (nothing after the axis was discarded because the encoder had been slow)
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v
        .indices
        .iter()
        .map(|i| i.expect("a picture without an index"))
        .collect();
    assert!(seq.len() >= 20, "{seq:?}");
    assert!(
        seq[1] >= seq[0] + 25,
        "slot 0 must be the old priming picture, slot 1 content after the preparation: {:?}",
        &seq[..4]
    );
    // the test source numbers its pictures from the wall clock, so a scheduler stall of the loaded machine skips a number in the SOURCE (never counted by the
    // recorder): a few are tolerated, a start-up that threw content away after the axis (mutant M3: 5 consecutive pictures) is not
    let missing: u32 = seq[1..]
        .windows(2)
        .map(|w| w[1].saturating_sub(w[0] + 1))
        .sum();
    assert!(
        missing <= 3,
        "{missing} pictures were missing after the time axis (the start-up must not lose content after it): {seq:?}"
    );
}

/// K6: the source ends (the user stops) while the encoder starts: seen at once, the phases never reach "recording", the file is the one priming picture,
/// finished cleanly (the existing contract), and the helper is gone.
#[test]
fn a_stop_during_the_encoder_start_up_never_reaches_recording() {
    let Some((_ffmpeg, _ffprobe)) = tools() else {
        println!("SYNTH|startup-stop|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let slow = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-slowstart-startup-stop");
    let c = live_feed::live_cfg(&slow, &s.0, 600);
    let inner = live_feed::TestFeed::new(
        live_feed::binding(),
        30.0,
        vec![(300, live_feed::Script::End)],
    );
    let (feed, log) = startup_contract::PhaseFeed::new(inner);
    let r = startup_contract::run(&c, feed);
    let l = log.lock().map(|l| l.clone()).unwrap_or_default();
    println!(
        "SYNTH|startup-stop|phases {:?}|startup {:?}|arm {} ms|wall {} ms|written {}",
        l.phases, r.startup, r.arm_ms, r.wall_ms, r.frames_written
    );
    assert_eq!(
        startup_contract::words(&l),
        vec![StartupPhase::EncoderInitializing],
        "a stop during the start-up must not announce readiness or recording: {l:?}"
    );
    assert!(
        !r.startup.reached_recording() && r.startup.is_ordered(),
        "{:?}",
        r.startup
    );
    assert_eq!(
        r.frames_written, 1,
        "only the priming picture exists: {r:?}"
    );
    assert!(
        r.is_degenerate(),
        "a one-picture file is flagged, never a recording: {r:?}"
    );
    // seen at once: the wait ended near the 300 ms of the script, not when the slow start (1.2 s) was over
    assert!(r.arm_ms < 1000, "{r:?}");
    // the helper was waited for (no orphan): it exited or was terminated, never left running
    assert!(
        r.encoder_exit.is_some() || r.encoder_terminated,
        "the encoder helper was not reaped: {r:?}"
    );
}

/// K6: a helper that never opens its output (it reads its input, writes nothing): the start-up fails with a clear fault after the start-up limit,
/// "recording" is never announced, nothing waits for ever.
#[test]
fn an_encoder_that_never_becomes_ready_is_a_clear_fault_and_never_recording() {
    let slow = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-noheader-startup-timeout");
    let mut c = live_feed::live_cfg(&slow, &s.0, 600);
    c.encoder_ready_ms = 1500; // the start-up limit in this test
    let inner = live_feed::TestFeed::new(live_feed::binding(), 30.0, vec![]);
    let (feed, log) = startup_contract::PhaseFeed::new(inner);
    let t = std::time::Instant::now();
    let r = startup_contract::run(&c, feed);
    let l = log.lock().map(|l| l.clone()).unwrap_or_default();
    println!(
        "SYNTH|startup-timeout|phases {:?}|fault {:?}|wall {} ms",
        l.phases, r.fault, r.wall_ms
    );
    let why = r
        .fault
        .clone()
        .expect("a start-up that never finishes must be a fault");
    assert!(
        why.contains("valid file header"),
        "the fault must say what failed: {why}"
    );
    assert_eq!(
        startup_contract::words(&l),
        vec![StartupPhase::EncoderInitializing],
        "no readiness and no recording without a header: {l:?}"
    );
    assert!(
        !r.startup.reached_recording() && r.startup.helper_ready_us.is_none(),
        "{:?}",
        r.startup
    );
    assert!(
        !r.complete(),
        "a failed start-up is never a finished recording: {r:?}"
    );
    assert!(
        t.elapsed() < Duration::from_secs(20),
        "the start-up limit did not bound the wait: {:?}",
        t.elapsed()
    );
    assert!(r.encoder_exit.is_some() || r.encoder_terminated, "{r:?}");
}

/// K6: the encoder dies in its start-up (cannot write: the double reports a full volume and exits): a fault, never "recording", never a finished recording.
#[test]
fn an_encoder_that_dies_in_its_start_up_is_a_fault_and_never_recording() {
    let slow = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-nospace-startup-death");
    let c = live_feed::live_cfg(&slow, &s.0, 600);
    let inner = live_feed::TestFeed::new(live_feed::binding(), 30.0, vec![]);
    let (feed, log) = startup_contract::PhaseFeed::new(inner);
    let r = startup_contract::run(&c, feed);
    let l = log.lock().map(|l| l.clone()).unwrap_or_default();
    println!(
        "SYNTH|startup-death|phases {:?}|fault {:?}",
        l.phases, r.fault
    );
    assert!(r.fault.is_some(), "{r:?}");
    assert!(!r.startup.reached_recording(), "{:?}", r.startup);
    assert!(
        !l.phases.iter().any(|(p, _)| *p == StartupPhase::Recording),
        "recording must never be announced for an encoder that died: {l:?}"
    );
    assert!(!r.complete(), "{r:?}");
}

/// K6: the source is lost during the preparation: the existing rule holds (the loss is forwarded once the axis exists and the grace period ends the
/// recording; nothing is invented), and the start-up report stays ordered. Also repeated Start/Stop cycles leave nothing behind.
#[test]
fn repeated_start_stop_cycles_and_a_loss_in_the_preparation_leave_nothing_behind() {
    let Some((ffmpeg, _ffprobe)) = tools() else {
        println!("SYNTH|startup-cycles|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    for cycle in 0..5u32 {
        let s = Scratch::new(&format!("startup-cycle-{cycle}"));
        let c = live_feed::live_cfg(&ffmpeg, &s.0, 600);
        // cycles 0-1: stop right after the first picture(s); 2-3: stop 400 ms after readiness; 4: the source is lost during the preparation and never returns
        let script = match cycle {
            0 | 1 => vec![(5 + u64::from(cycle) * 20, live_feed::Script::End)],
            2 | 3 => vec![(400, live_feed::Script::End)],
            _ => vec![(10, live_feed::Script::Lost)],
        };
        let mut inner = live_feed::TestFeed::new(live_feed::binding(), 30.0, script);
        if matches!(cycle, 2 | 3) {
            inner = inner.scripted_from_readiness(c.part_path());
        }
        let (feed, log) = startup_contract::PhaseFeed::new(inner);
        let r = startup_contract::run(&c, feed);
        let l = log.lock().map(|l| l.clone()).unwrap_or_default();
        println!(
            "SYNTH|startup-cycle-{cycle}|phases {:?}|written {}|fault {:?}|stop {:?}|exit {:?}",
            l.phases, r.frames_written, r.fault, r.stop_reason, r.encoder_exit
        );
        if cycle == 4 {
            // a source lost in the preparation and never back: the axis exists (the existing loss rule: the loss is forwarded at once, the grace period runs),
            // the session ends as "source gone" with the one priming picture, flagged degenerate (the file is finalised, the UI reports the loss, not a recording)
            assert_eq!(r.stop_reason, Some(StopReason::SourceGone), "{r:?}");
            assert!(r.is_degenerate() && r.startup.reached_recording(), "{r:?}");
        }
        // never a "recording" announcement before the readiness announcement, in any cycle
        let w = startup_contract::words(&l);
        if let Some(i) = w.iter().position(|p| *p == StartupPhase::Recording) {
            assert!(
                w[..i].contains(&StartupPhase::EncoderReady),
                "cycle {cycle}: {w:?}"
            );
        }
        assert!(
            r.startup.is_ordered() && r.startup.recording_after_ready(),
            "cycle {cycle}: {:?}",
            r.startup
        );
        // the helper was reaped and every cycle ended (no hang: the loss in the preparation ends after the grace period)
        assert!(
            r.encoder_exit.is_some() || r.encoder_terminated,
            "cycle {cycle}: {r:?}"
        );
        assert!(r.wall_ms < 20_000, "cycle {cycle}: {r:?}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------
// Task 041, session 2 (L-285): "no leftover process" proved by looking at the REAL processes (id + creation time, captured while they were alive),
// never by the recorder's own statement that it reaped them. `helper-tree` is a helper with a child process of its own that never opens its output and
// does not end with its input: only the Job Object can end it. A control proves that the detector sees a process that is left behind.
// ---------------------------------------------------------------------------------------------------------------------------------------------------
mod process_watch {
    use super::*;
    use proc_job::ProcessIdentity;

    /// Polls `helper.pids` (written by the double) and captures the identity of every listed process while it is alive; returns when `want` identities
    /// were captured or `within` passed.
    pub fn capture(
        dir: PathBuf,
        want: usize,
        within: Duration,
    ) -> std::thread::JoinHandle<Vec<ProcessIdentity>> {
        std::thread::spawn(move || {
            let until = std::time::Instant::now() + within;
            let mut got: Vec<ProcessIdentity> = Vec::new();
            while std::time::Instant::now() < until && got.len() < want {
                if let Ok(t) = std::fs::read_to_string(dir.join("helper.pids")) {
                    for pid in t.lines().filter_map(|l| l.trim().parse::<u32>().ok()) {
                        if got.iter().all(|g| g.pid != pid)
                            && let Some(id) = ProcessIdentity::of(pid)
                        {
                            got.push(id);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            got
        })
    }

    /// The processes among `ids` that are still alive with the SAME creation time (a reused process id is another process and does not count).
    pub fn alive(ids: &[ProcessIdentity]) -> Vec<ProcessIdentity> {
        ids.iter().copied().filter(|i| i.is_alive()).collect()
    }

    /// Ends processes by identity (only when the id still has the captured creation time): cleanup of the control and of a failed run, never by name.
    pub fn end(ids: &[ProcessIdentity]) {
        for i in alive(ids) {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &i.pid.to_string()])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

/// Runs a recording whose helper is the `helper-tree` double and returns what the test needs: the report, the phases, the released flag, the identities of the
/// helper and of its child captured while alive, the leftovers after the recorder returned and the time the recorder needed after the source ended.
struct TreeRun {
    report: SyntheticReport,
    phases: Vec<StartupPhase>,
    released: bool,
    captured: Vec<proc_job::ProcessIdentity>,
    left: Vec<proc_job::ProcessIdentity>,
    after_end: Duration,
    final_exists: bool,
    part_exists: bool,
}

fn run_tree_helper(
    name: &str,
    script_end_ms: Option<u64>,
    encoder_ready_ms: u64,
) -> Option<TreeRun> {
    let tree = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new(name);
    let mut c = live_feed::live_cfg(&tree, &s.0, 600);
    c.encoder_ready_ms = encoder_ready_ms;
    let script = script_end_ms
        .map(|ms| vec![(ms, live_feed::Script::End)])
        .unwrap_or_default();
    let inner = live_feed::TestFeed::new(live_feed::binding(), 30.0, script);
    let (feed, log) = startup_contract::PhaseFeed::new(inner);
    let released = feed.released_flag();
    let watched = if name.contains("nonreader") { 1 } else { 2 };
    let watcher = process_watch::capture(s.0.clone(), watched, Duration::from_secs(30));
    let began = std::time::Instant::now();
    let report = startup_contract::run(&c, feed);
    let returned = began.elapsed();
    let captured = watcher.join().unwrap_or_default();
    // a process the recorder left behind must not be mistaken for a late exit: look at once, then poll for a short grace (3 s) to name a slow exit. The
    // end of a process tree by the Job object is asynchronous: in one of six full-suite runs of session 5 the child was still listed at the first look under
    // load (test run t-final5); `left` is what STILL lives after the grace - a real leak stays - and the time to the end is printed (`gone_after`).
    let left_at_once = process_watch::alive(&captured);
    let grace_began = std::time::Instant::now();
    let mut left = left_at_once.clone();
    while !left.is_empty() && grace_began.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(50));
        left = process_watch::alive(&captured);
    }
    let gone_after = if left_at_once.is_empty() {
        Duration::ZERO
    } else {
        grace_began.elapsed()
    };
    println!(
        "SYNTH|tree-leftovers|{name}|at_once {}|after_grace {}|gone_after {:?}",
        left_at_once.len(),
        left.len(),
        gone_after
    );
    let l = log.lock().map(|l| l.clone()).unwrap_or_default();
    let run = TreeRun {
        report,
        phases: startup_contract::words(&l),
        released: released.load(std::sync::atomic::Ordering::SeqCst),
        captured,
        left,
        after_end: returned.saturating_sub(Duration::from_millis(script_end_ms.unwrap_or(0))),
        final_exists: c.final_path().exists(),
        part_exists: c.part_path().exists(),
    };
    process_watch::end(&run.captured); // a failed run must not leave the double behind (by identity only)
    Some(run)
}

/// K6 / L-285: a Stop during the encoder's start-up (a helper with a child that never becomes ready) is seen, ends the preparation in bounded time, lets the
/// source go, ends the helper AND its child (the real processes are gone, not "reaped" on paper), never announces readiness or recording and never offers
/// a file as a successful recording.
#[test]
fn a_stop_during_the_encoder_start_up_ends_the_helper_and_its_child_and_releases_the_source() {
    let r = run_tree_helper("helper-tree-stop-in-startup", Some(600), 0).expect("run");
    println!(
        "SYNTH|startup-stop-tree|phases {:?}|captured {:?}|left {:?}|released {}|after_end {:?}|fault {:?}|written {}|final {}|part {}",
        r.phases,
        r.captured,
        r.left,
        r.released,
        r.after_end,
        r.report.fault,
        r.report.frames_written,
        r.final_exists,
        r.part_exists
    );
    // the test saw the real processes while they were alive (otherwise "nothing left" would be vacuous): the helper and its child
    assert_eq!(
        r.captured.len(),
        2,
        "the helper and its child were not both seen alive: {:?}",
        r.captured
    );
    assert!(
        r.left.is_empty(),
        "processes of the recording survived it: {:?}",
        r.left
    );
    assert!(
        r.released,
        "the source was not released when the preparation ended"
    );
    // the preparation was cancelled, never completed
    assert_eq!(
        r.phases,
        vec![StartupPhase::EncoderInitializing],
        "a stop in the start-up must not announce readiness or recording"
    );
    assert!(
        !r.report.startup.reached_recording() && r.report.startup.helper_ready_us.is_none(),
        "{:?}",
        r.report.startup
    );
    // not a successful recording: no finished file, and no empty file presented as a result
    assert!(
        !r.report.complete(),
        "an aborted start-up is not a finished recording: {:?}",
        r.report
    );
    assert!(
        !r.final_exists,
        "an empty or partial file was presented as the recording"
    );
    // ended in bounded time AFTER the stop, not merely noticed at once: the cleanup (close input, wait, Job Object) is part of the bound
    assert!(
        r.after_end < Duration::from_secs(8),
        "the preparation did not end promptly after the stop: {:?}",
        r.after_end
    );
}

/// L-289 / L2 (Task 041, session 5): a Stop (the source's end) during the start-up of a helper that NEVER READS its input. The recorder's write of the priming
/// picture blocks; the end must still be bounded by the developer limit of 8 s from the stop to the end of the clean-up (not by the stall limit of 15 s plus the
/// finish of 5 s), the helper is gone (identity), the source released, no file offered as a recording.
#[test]
fn a_stop_during_the_start_up_of_a_helper_that_never_reads_its_input_ends_in_bounded_time() {
    let r = run_tree_helper("helper-nonreader-stop-in-startup", Some(600), 0).expect("run");
    println!(
        "SYNTH|startup-stop-nonreader|phases {:?}|captured {:?}|left {:?}|released {}|after_end {:?}|fault {:?}|written {}|final {}",
        r.phases,
        r.captured,
        r.left,
        r.released,
        r.after_end,
        r.report.fault,
        r.report.frames_written,
        r.final_exists
    );
    assert_eq!(
        r.captured.len(),
        1,
        "the helper was not seen alive: {:?}",
        r.captured
    );
    assert!(
        r.left.is_empty(),
        "the helper was left behind: {:?}",
        r.left
    );
    assert!(r.released, "the source was not released");
    assert!(
        !r.report.startup.reached_recording(),
        "{:?}",
        r.report.startup
    );
    assert!(!r.final_exists, "a file was offered as a recording");
    assert!(
        r.after_end < Duration::from_secs(8),
        "the stop took too long to end the start-up of a helper that does not read: {:?}",
        r.after_end
    );
}

/// K6 / L-285: the start-up that never finishes (the limit) ends the helper and its child, too, with a clear fault.
#[test]
fn an_encoder_start_up_that_times_out_ends_the_helper_and_its_child() {
    let r = run_tree_helper("helper-tree-timeout-in-startup", None, 1500).expect("run");
    println!(
        "SYNTH|startup-timeout-tree|phases {:?}|captured {:?}|left {:?}|released {}|fault {:?}|final {}",
        r.phases, r.captured, r.left, r.released, r.report.fault, r.final_exists
    );
    assert_eq!(r.captured.len(), 2, "{:?}", r.captured);
    assert!(
        r.left.is_empty(),
        "processes of the recording survived it: {:?}",
        r.left
    );
    assert!(r.released);
    assert!(
        r.report
            .fault
            .as_deref()
            .is_some_and(|f| f.contains("valid file header")),
        "{:?}",
        r.report.fault
    );
    assert_eq!(r.phases, vec![StartupPhase::EncoderInitializing]);
    assert!(!r.report.complete() && !r.final_exists);
}

/// Negative control (K9 / L-285): the detector does see a process of the own tree that is left behind. The helper-with-child double is started WITHOUT a Job
/// Object; its parent is ended and the child (an orphan, exactly the class of leak the recorder must never produce) is found alive by identity, and
/// only after it was ended by identity does the detector report nothing.
#[test]
fn the_leftover_detector_finds_an_orphaned_child_process() {
    let tree = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-tree-control");
    std::fs::create_dir_all(&s.0).expect("scratch");
    let out = s.0.join("out.mp4.part");
    let mut parent = std::process::Command::new(&tree)
        .arg(&out)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("start the double");
    let ids = process_watch::capture(s.0.clone(), 2, Duration::from_secs(30))
        .join()
        .expect("watcher");
    assert_eq!(ids.len(), 2, "both processes must be seen alive: {ids:?}");
    // no Job Object: ending the parent leaves the child behind
    parent.kill().expect("end the parent");
    let _ = parent.wait();
    let left = process_watch::alive(&ids);
    println!("SYNTH|leftover-control|ids {ids:?}|left {left:?}");
    let detected = left.len();
    process_watch::end(&ids);
    std::thread::sleep(Duration::from_millis(300));
    let after = process_watch::alive(&ids);
    assert_eq!(
        detected, 1,
        "the orphaned child was not detected as left behind: {left:?}"
    );
    assert!(
        after.is_empty(),
        "the control could not clean up after itself: {after:?}"
    );
}

// ---- Task 041, L-291: a cancelled start is not a clip --------------------------------------------------------------------------------------------

fn manifest_phase(c: &SyntheticConfig) -> Phase {
    SegmentLedger::load_manifest(
        &c.manifest_path(),
        LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        },
    )
    .unwrap_or_else(|e| panic!("manifest: {e}"))
    .0
    .phase()
}

/// Cancelled before the time axis (slow encoder start, the source ends at 300 ms) in a folder that already holds foreign files: the session removes
/// only what it created itself - the foreign media file, the notes and a file with the name of a recording's segment in ANOTHER folder stay byte for byte.
#[test]
fn a_cancelled_start_removes_only_its_own_files_and_never_a_foreign_one() {
    let Some((_ffmpeg, _ffprobe)) = tools() else {
        println!("SYNTH|l291-foreign|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let slow = PathBuf::from(env!("CARGO_BIN_EXE_mf-fake-encoder"));
    let s = Scratch::new("helper-slowstart-l291-foreign");
    std::fs::create_dir_all(&s.0).unwrap();
    let foreign: Vec<(&str, Vec<u8>)> = vec![
        ("foreign-clip.mp4", b"not ours: an earlier clip".to_vec()),
        ("notes.txt", b"owner notes".to_vec()),
        ("seg-000001.mp4", b"another segment name".to_vec()),
        ("seg-000000.mp4.part.bak", b"a backup of someone".to_vec()),
    ];
    for (n, b) in &foreign {
        std::fs::write(s.0.join(n), b).unwrap();
    }
    let c = live_feed::live_cfg(&slow, &s.0, 600);
    let feed = live_feed::TestFeed::new(
        live_feed::binding(),
        30.0,
        vec![(300, live_feed::Script::End)],
    );
    let r = live_feed::run(&c, feed);
    assert_never_recorded(&r, &c);
    for (n, b) in &foreign {
        assert_eq!(
            &std::fs::read(s.0.join(n)).unwrap_or_default(),
            b,
            "{n} was touched"
        );
    }
    // a second session in a folder that already holds a recording's own file name is refused and touches nothing
    std::fs::write(c.final_path(), b"an earlier recording").unwrap();
    let again = recording_core::pipeline::run_live(
        &c,
        Box::new(live_feed::TestFeed::new(live_feed::binding(), 30.0, vec![])),
    );
    assert!(again.is_err(), "a folder holding a recording was reused");
    assert_eq!(
        std::fs::read(c.final_path()).unwrap(),
        b"an earlier recording"
    );
}

/// The material of a session that DID reach the time axis is never discarded: when the finalisation fails (the name of the finished file is taken by a
/// folder, created while it records), the `.part` stays, the manifest says "recording" (no phase line), the recovery plans a rebuild and the rebuild
/// produces a playable file with the recorded pictures.
#[test]
fn a_failure_after_the_recording_began_keeps_the_material_recoverable() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|l291-recover|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("l291-recover");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 600);
    let feed = live_feed::TestFeed::new(
        live_feed::binding(),
        30.0,
        vec![(1500, live_feed::Script::End)],
    )
    .scripted_from_recording()
    .on_recording({
        let fin = c.final_path();
        move || {
            let _ = std::fs::create_dir(&fin);
        }
    });
    let r = live_feed::run(&c, feed);
    assert!(r.startup.reached_recording(), "{r:?}");
    assert!(
        !r.finalized && r.fault.is_some(),
        "the failure was not seen: {r:?}"
    );
    assert!(
        c.part_path().exists(),
        "the recorded material was removed: {r:?}"
    );
    assert_eq!(manifest_phase(&c), Phase::Recording);
    let (l, _) = SegmentLedger::load_manifest(
        &c.manifest_path(),
        LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        },
    )
    .unwrap();
    let items = recovery::scan(&s.0, Some(&l)).unwrap();
    let part = items
        .iter()
        .find(|i| i.file == "seg-000000.mp4.part")
        .expect("the part file is not listed");
    assert_eq!(part.class, FileClass::Unfinished);
    assert_eq!(recovery::action(part), Action::RemuxPart);
    let (out, exit) = recover_segment(&c, &s.0).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(exit, Some(0));
    let v = video_facts(&ffmpeg, &ffprobe, &out).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        v.indices.len() >= 20,
        "the recorded pictures are not in the rebuilt file"
    );
}

/// A manifest that says "never recorded" or "preparing" makes the leftovers preparation-only: reported, never rebuilt, never a clip; a manifest without
/// a phase line (every older recording) keeps its material recoverable. The recovery refuses to rebuild warm-up material.
#[test]
fn leftovers_of_a_session_that_never_recorded_are_never_rebuilt_into_a_clip() {
    let s = Scratch::new("l291-classify");
    std::fs::create_dir_all(&s.0).unwrap();
    let lim = LedgerLimits {
        max_bytes: u64::MAX,
        max_duration_ms: u64::MAX,
    };
    std::fs::write(s.0.join("seg-000000.mp4.part"), b"warm-up").unwrap();
    for (phase, class, action) in [
        (
            Phase::Preparing,
            FileClass::PreparationOnly,
            Action::ReportOnly,
        ),
        (
            Phase::NeverRecorded,
            FileClass::PreparationOnly,
            Action::ReportOnly,
        ),
        (Phase::Recording, FileClass::Unfinished, Action::RemuxPart),
    ] {
        let mut l = SegmentLedger::new(lim);
        l.set_phase(phase);
        l.open_segment("seg-000000.mp4").unwrap();
        l.save_manifest(&s.0.join("manifest.txt"), "s").unwrap();
        let (back, _) = SegmentLedger::load_manifest(&s.0.join("manifest.txt"), lim).unwrap();
        assert_eq!(
            back.phase(),
            phase,
            "the phase does not survive the manifest"
        );
        let it = recovery::scan(&s.0, Some(&back)).unwrap();
        let p = it.iter().find(|i| i.file.ends_with(".part")).unwrap();
        assert_eq!((p.class, recovery::action(p)), (class, action), "{phase:?}");
        let rec = recover_segment(&live_feed::live_cfg(Path::new("ffmpeg.exe"), &s.0, 1), &s.0);
        if phase == Phase::Recording {
            // the phase check lets it through: whatever stops it here (the tool is missing) is NOT the "never recorded" refusal (review s6: no tautology)
            if let Err(e) = rec {
                assert!(
                    !e.0.contains("never reached the recording state"),
                    "a recording was refused as warm-up material: {e}"
                );
            }
        } else {
            let e = rec.expect_err("warm-up material was rebuilt");
            assert!(e.0.contains("never reached the recording state"), "{e}");
        }
    }
    assert!(!s.0.join("recovered.mp4").exists());
    // an unknown phase word is a damaged manifest, never guessed into "recording"
    assert!(
        SegmentLedger::from_manifest(
            "format=mf-recording-manifest/1\nsession=s\nphase=whatever\n",
            lim
        )
        .is_err()
    );
    assert!(
        SegmentLedger::from_manifest(
            "format=mf-recording-manifest/1\nsession=s\nphase=preparing\nphase=preparing\n",
            lim
        )
        .is_err()
    );
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------
// Task 057M (L-384): the beginning of a recording. The manifest that says "recording" is written, flushed and renamed between the encoder's readiness and
// the announcement; each of these can take seconds on a busy disk. The source below runs on its OWN schedule (it never waits for the recorder), knows every
// moment it produced a picture, and slows the disk - or stops the recorder's thread - at an exact step of the start-up (`FrameFeed::start_step`).
// ---------------------------------------------------------------------------------------------------------------------------------------------------
mod start_of_recording {
    use super::*;
    use recording_core::RecError;
    use recording_core::audio::{AudioEvent, AudioFeed, AudioFeedStats, AudioPacket, CHANNELS};
    use recording_core::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
    use recording_core::session::SourceBinding;
    use recording_core::startup::{StartStep, StartupPhase};
    use recording_core::synthetic::{BLOCK, fill_bgra};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    /// Picture `n` is produced `n * PERIOD_US` after `begin` (30 pictures per second, the output rate of these tests).
    pub const PERIOD_US: u64 = 33_333;
    /// The window capture hands over at most this many finished pictures; while they wait, later ones are dropped (`OUT_CAPACITY` in `capture-win`).
    const HELD: usize = 3;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Ends {
        /// The user stops: seen at the next look at the source, whatever still waits in it.
        Stop,
        /// The source is over: what still waits in it comes first, then the end.
        SourceEnd,
        /// The source is lost and never comes back (the existing rule: grace period, then "source gone").
        Lost,
    }

    /// Everything the source saw, on one monotonic clock; written in memory, read after the recording.
    #[derive(Debug, Default, Clone)]
    pub struct Seen {
        pub began: Option<Instant>,
        /// the step, when the recorder reached it, when its thread was let go on
        pub steps: Vec<(StartStep, Instant, Instant)>,
        pub phases: Vec<(StartupPhase, Instant)>,
        /// when the end was due and when the recorder was told
        pub end_due: Option<Instant>,
        pub end_told: Option<Instant>,
        /// the recorder was stopped a second time, while it waited for the axis
        pub starved_again: bool,
        /// the manifest when the recorder let the source go
        pub manifest_at_release: Option<String>,
        /// the newest picture the source produced
        pub newest: u32,
        /// pictures dropped at the source because its short queue was full
        pub dropped: u64,
        /// the longest time the recorder did not look at the source after `Recording` (attribution of a failure on a loaded machine)
        pub max_gap: Duration,
    }

    impl Seen {
        pub fn step(&self, s: StartStep) -> Option<Instant> {
            self.steps.iter().find(|x| x.0 == s).map(|x| x.1)
        }
        pub fn recording(&self) -> Option<Instant> {
            let mut p = self
                .phases
                .iter()
                .filter(|x| x.0 == StartupPhase::Recording);
            let at = p.next().map(|x| x.1);
            assert!(p.next().is_none(), "Recording was announced twice");
            at
        }
        /// The moment picture `n` was produced.
        pub fn produced(&self, n: u32) -> Instant {
            self.began.expect("the source never began")
                + Duration::from_micros(u64::from(n) * PERIOD_US)
        }
    }

    pub type StepHook = Box<dyn FnMut(StartStep) + Send>;

    pub struct ScheduledFeed {
        /// the disk work of this step takes this much longer
        slow_disk: Option<(StartStep, Duration)>,
        /// the recorder's thread does not run for this long when it reaches this step, and once more for 150 ms when it waits for the axis after it
        starved: Option<(StartStep, Duration)>,
        woke: Option<Instant>,
        starve_again: bool,
        /// the manifest to read when the recorder lets the source go (before the session is closed)
        manifest: Option<PathBuf>,
        /// (how, at which step the time starts, how long after it)
        end: Option<(Ends, StartStep, Duration)>,
        /// the window stands still from this long after this step
        still: Option<(StartStep, Duration)>,
        still_at: Option<Instant>,
        hook: Option<StepHook>,
        seen: Arc<Mutex<Seen>>,
        next: u32,
        waiting: VecDeque<u32>,
        lost_told: bool,
        last_look: Option<Instant>,
        base: Vec<u8>,
        pool: Option<Arc<BufferPool>>,
        stats: FeedStats,
    }

    impl ScheduledFeed {
        pub fn new() -> Self {
            ScheduledFeed {
                slow_disk: None,
                starved: None,
                woke: None,
                starve_again: false,
                manifest: None,
                end: None,
                still: None,
                still_at: None,
                hook: None,
                seen: Arc::new(Mutex::new(Seen::default())),
                next: 0,
                waiting: VecDeque::new(),
                lost_told: false,
                last_look: None,
                base: Vec::new(),
                pool: None,
                stats: FeedStats::default(),
            }
        }
        pub fn slow_disk(mut self, at: StartStep, ms: u64) -> Self {
            self.slow_disk = Some((at, Duration::from_millis(ms)));
            self
        }
        pub fn starved(mut self, at: StartStep, ms: u64) -> Self {
            self.starved = Some((at, Duration::from_millis(ms)));
            self
        }
        pub fn still(mut self, from: StartStep, after_ms: u64) -> Self {
            self.still = Some((from, Duration::from_millis(after_ms)));
            self
        }
        pub fn ending(mut self, how: Ends, from: StartStep, after_ms: u64) -> Self {
            self.end = Some((how, from, Duration::from_millis(after_ms)));
            self
        }
        pub fn reading_at_release(mut self, manifest: PathBuf) -> Self {
            self.manifest = Some(manifest);
            self
        }
        /// Runs `hook` when the recorder reaches a step, before its delay.
        pub fn hooked(mut self, hook: StepHook) -> Self {
            self.hook = Some(hook);
            self
        }
        pub fn seen(&self) -> Arc<Mutex<Seen>> {
            Arc::clone(&self.seen)
        }
        fn with<T>(&self, f: impl FnOnce(&mut Seen) -> T) -> T {
            f(&mut self.seen.lock().unwrap_or_else(|e| e.into_inner()))
        }
    }

    impl Drop for ScheduledFeed {
        fn drop(&mut self) {
            let text = self
                .manifest
                .as_ref()
                .and_then(|p| std::fs::read_to_string(p).ok());
            self.with(|s| s.manifest_at_release = text);
        }
    }

    impl FrameFeed for ScheduledFeed {
        fn binding(&self) -> SourceBinding {
            live_feed::binding()
        }
        fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), RecError> {
            self.base = vec![0u8; 640 * 360 * 4];
            fill_bgra(&mut self.base, 640, 360, 0);
            self.pool = Some(pool);
            self.with(|s| s.began = Some(Instant::now()));
            Ok(())
        }
        fn next(&mut self, timeout: Duration) -> FeedEvent {
            let give_up = Instant::now() + timeout;
            let (began, end_due, recording) = self.with(|s| {
                (
                    s.began,
                    s.end_due,
                    !s.phases.is_empty() && s.recording().is_some(),
                )
            });
            let Some(began) = began else {
                return FeedEvent::End;
            };
            if std::mem::take(&mut self.starve_again) {
                assert!(!recording, "the second stop came too late");
                std::thread::sleep(Duration::from_millis(150));
                self.with(|s| s.starved_again = true);
            }
            if recording && let Some(l) = self.last_look {
                let gap = l.elapsed();
                self.with(|s| s.max_gap = s.max_gap.max(gap));
            }
            loop {
                let now = Instant::now();
                let over = end_due.is_some_and(|d| now >= d);
                // what the source produced since the last look, on its own schedule (nothing after its end)
                loop {
                    let due = began + Duration::from_micros(u64::from(self.next) * PERIOD_US);
                    if due > now
                        || end_due.is_some_and(|d| due >= d)
                        || self.still_at.is_some_and(|d| due >= d)
                    {
                        break;
                    }
                    self.with(|s| s.newest = self.next);
                    if self.waiting.len() < HELD {
                        self.waiting.push_back(self.next);
                    } else {
                        self.with(|s| s.dropped += 1);
                    }
                    self.next += 1;
                }
                let how = self.end.map(|e| e.0);
                if over && (how == Some(Ends::Stop) || self.waiting.is_empty()) {
                    match how {
                        Some(Ends::Lost) if self.lost_told => {}
                        Some(Ends::Lost) => {
                            self.lost_told = true;
                            self.with(|s| s.end_told = Some(Instant::now()));
                            return FeedEvent::Lost;
                        }
                        _ => {
                            self.with(|s| s.end_told = s.end_told.or(Some(Instant::now())));
                            return FeedEvent::End;
                        }
                    }
                }
                if let (Some(n), Some(pool)) = (self.waiting.pop_front(), self.pool.as_ref()) {
                    let mut buf = pool.take();
                    buf.copy_from_slice(&self.base);
                    fill_bgra(&mut buf[..640 * BLOCK * 2 * 4], 640, 2 * BLOCK, n);
                    self.stats.delivered += 1;
                    self.last_look = Some(Instant::now());
                    // with the first fresh picture the source is empty: the axis is chosen, and the next look is the wait for it
                    let produced = began + Duration::from_micros(u64::from(n) * PERIOD_US);
                    if self
                        .woke
                        .is_some_and(|w| produced > w + Duration::from_millis(1))
                    {
                        self.woke = None;
                        self.starve_again = true;
                    }
                    return FeedEvent::Picture {
                        data: buf,
                        at: Some(began + Duration::from_micros(u64::from(n) * PERIOD_US)),
                    };
                }
                if Instant::now() >= give_up {
                    self.last_look = Some(Instant::now());
                    return FeedEvent::Idle;
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        }
        fn stats(&self) -> FeedStats {
            self.stats
        }
        fn phase(&mut self, phase: StartupPhase, _since_start_us: u64) {
            self.with(|s| s.phases.push((phase, Instant::now())));
            self.last_look = None;
        }
        fn start_step(&mut self, step: StartStep) -> Duration {
            let reached = Instant::now();
            if let Some((_, from, after)) = self.end
                && from == step
            {
                self.with(|s| s.end_due = Some(reached + after));
            }
            if let Some((from, after)) = self.still
                && from == step
            {
                self.still_at = Some(reached + after);
            }
            if let Some(h) = self.hook.as_mut() {
                h(step);
            }
            if let Some((at, d)) = self.starved
                && at == step
            {
                std::thread::sleep(d);
                self.woke = Some(Instant::now());
            }
            self.with(|s| s.steps.push((step, reached, Instant::now())));
            match self.slow_disk {
                Some((at, d)) if at == step => d,
                _ => Duration::ZERO,
            }
        }
    }

    /// An audio source with its own thread of the recorder (it is placed against the published origin, not generated from the written pictures): silence with
    /// a 5 ms burst at every whole second after `anchor`, in 10 ms packets stamped with the moment they were recorded.
    pub struct ClickFeed {
        anchor: Instant,
        /// `anchor`, for the test
        began: Arc<Mutex<Option<Instant>>>,
        packet: u64,
        stopped: bool,
        stats: AudioFeedStats,
    }

    impl ClickFeed {
        pub fn new() -> Self {
            ClickFeed {
                anchor: Instant::now(),
                began: Arc::new(Mutex::new(None)),
                packet: 0,
                stopped: false,
                stats: AudioFeedStats::default(),
            }
        }
        /// When the source started (its clicks sound at every whole second after it).
        pub fn began(&self) -> Arc<Mutex<Option<Instant>>> {
            Arc::clone(&self.began)
        }
    }

    impl AudioFeed for ClickFeed {
        fn label(&self) -> String {
            "clicks".into()
        }
        fn begin(&mut self) -> Result<(), RecError> {
            self.anchor = Instant::now();
            *self.began.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.anchor);
            Ok(())
        }
        fn next(&mut self, _timeout: Duration) -> AudioEvent {
            const FRAMES: u64 = 480;
            let at = self.anchor + Duration::from_millis(self.packet * 10);
            if self.stopped {
                return AudioEvent::End;
            }
            if at + Duration::from_millis(10) > Instant::now() {
                return AudioEvent::Idle;
            }
            let burst = self.packet > 0 && self.packet.is_multiple_of(100);
            let channels = usize::try_from(CHANNELS).unwrap_or(2);
            let samples = (0..FRAMES as usize * channels)
                .map(|i| match i / channels {
                    f if burst && f < 240 => {
                        if (f / 4).is_multiple_of(2) {
                            24_000
                        } else {
                            -24_000
                        }
                    }
                    _ => 0,
                })
                .collect();
            let p = AudioPacket {
                frames: FRAMES as u32,
                samples,
                at: Some(at),
                device_position: self.packet * FRAMES,
                ..AudioPacket::default()
            };
            self.packet += 1;
            self.stats.packets += 1;
            self.stats.frames += FRAMES;
            AudioEvent::Packet(p)
        }
        fn stop(&mut self) {
            self.stopped = true;
        }
        fn stats(&self) -> AudioFeedStats {
            self.stats.clone()
        }
    }

    /// What every slot from slot 1 on must show, from the SOURCE's schedule and the published axis only (never from the file or the recorder's counters):
    /// the picture produced during the slot, otherwise (a window that stands still) the newest one before it. Slot `k` ends at `axis + k * 1/30 s`.
    pub fn expected(produced_us: &[(i64, u32)], slots: usize) -> Vec<u32> {
        (1..=slots as i64)
            .map(|k| {
                let (from, to) = ((k - 1) * 1_000_000 / 30, k * 1_000_000 / 30);
                produced_us
                    .iter()
                    .find(|(t, _)| *t >= from && *t < to)
                    .or_else(|| produced_us.iter().rev().find(|(t, _)| *t < from))
                    .expect("no picture before the slot")
                    .1
            })
            .collect()
    }

    /// The most pictures that may be missing (and the most extra repeats) at the beginning: the limit the start-up test has always had.
    pub const MAX_MISSING: usize = 3;

    /// Compares the beginning of a file (`seq`, slot 0 first) with what the source produced for it. Slot 0 is the declared priming picture: only older.
    pub fn problems(seq: &[u32], expected: &[u32]) -> Vec<String> {
        let mut out = Vec::new();
        let n = expected.len();
        if seq.len() <= n {
            return vec![format!("only {} pictures", seq.len())];
        }
        let got = &seq[1..=n];
        if seq[0] > expected[0] {
            out.push(format!("slot 0 shows {} from after the start", seq[0]));
        }
        if got[0] != expected[0] {
            out.push(format!("slot 1 shows {}, not {}", got[0], expected[0]));
        }
        if got.windows(2).any(|w| w[1] < w[0]) {
            out.push("out of order".into());
        }
        let missing = expected
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .iter()
            .filter(|e| !got.contains(e))
            .count();
        if missing > MAX_MISSING {
            out.push(format!("{missing} pictures missing"));
        }
        let repeats = |s: &[u32]| s.windows(2).filter(|w| w[0] == w[1]).count();
        let extra = repeats(got).saturating_sub(repeats(expected));
        if extra > MAX_MISSING {
            out.push(format!("{extra} extra repeats"));
        }
        if got.iter().any(|g| !expected.contains(g)) {
            out.push("a picture that belongs to no slot of the beginning".into());
        }
        out
    }
}

use recording_core::startup::StartStep;
use start_of_recording::{ClickFeed, Ends, ScheduledFeed, Seen};

/// The judge itself: it accepts a true beginning, a natural repeat of a still window and a few thinned pictures, and rejects a lost beginning and an artificial
/// series of repeats - including the two that the three assertions on the sequence alone (length, distance to slot 0, `missing`) let through.
#[test]
fn the_check_of_the_beginning_finds_a_lost_start_and_artificial_repeats() {
    use start_of_recording::{expected, problems};
    // a source at the output rate: picture n at n * 33.333 ms - 1990 ms after the axis, so picture 60 is the first one after it
    let moving: Vec<(i64, u32)> = (0..200i64)
        .map(|n| (n * 33_333 - 1_990_000, n as u32))
        .collect();
    let want = expected(&moving, 15);
    assert_eq!(want, (60..75).collect::<Vec<u32>>());
    let file =
        |tail: &[u32]| -> Vec<u32> { [0u32].into_iter().chain(tail.iter().copied()).collect() };
    let good: Vec<u32> = (60..105).collect();
    assert!(problems(&file(&good), &want).is_empty());
    let old_assertions = |s: &[u32]| {
        let missing: u32 = s[1..]
            .windows(2)
            .map(|w| w[1].saturating_sub(w[0] + 1))
            .sum();
        s.len() >= 20 && s[1] >= s[0] + 25 && missing <= 3
    };
    // the first five pictures after the start are gone, and nothing in the sequence itself shows it
    let lost: Vec<u32> = file(&(65..105).collect::<Vec<u32>>());
    assert!(old_assertions(&lost) && !problems(&lost, &want).is_empty());
    // five artificial repeats at the start
    let frozen: Vec<u32> = file(&[&[60; 5][..], &good].concat());
    assert!(old_assertions(&frozen) && !problems(&frozen, &want).is_empty());
    // five lost in the middle, a stale picture in slot 1, disorder
    let gap: Vec<u32> = file(&[&good[..4], &good[9..]].concat());
    assert!(!problems(&gap, &want).is_empty());
    assert!(!problems(&file(&[&[59][..], &good[1..]].concat()), &want).is_empty());
    assert!(!problems(&file(&[&[60, 62, 61][..], &good[3..]].concat()), &want).is_empty());
    // allowed as before: one picture thinned, the next one late by a repeat
    assert!(problems(&file(&[&[60, 60][..], &good[2..]].concat()), &want).is_empty());
    // a window that stands still and changes once: the repeats are the truth, not a fault
    let still = [(-900_000i64, 7u32), (200_000, 8)];
    let want = expected(&still, 15);
    assert_eq!(want, [&[7; 6][..], &[8; 9]].concat());
    assert!(problems(&file(&want), &want).is_empty());
}

fn read_seen(s: &std::sync::Mutex<Seen>) -> Seen {
    s.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn signed_ms(from: std::time::Instant, to: std::time::Instant) -> f64 {
    if to >= from {
        (to - from).as_secs_f64() * 1e3
    } else {
        -((from - to).as_secs_f64() * 1e3)
    }
}

/// One recording whose start-up is disturbed as `feed` says, for `held_ms` in all; the beginning of the finished file is compared with the source's own schedule. With
/// `sound`, an independent audio source records at the same time and its clicks are compared with the pictures produced at the same moments.
fn beginning_is_kept(name: &str, feed: ScheduledFeed, held_ms: u64, sound: bool) {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|{name}|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new(name);
    let mut c = live_feed::live_cfg(&ffmpeg, &s.0, if sound { 75 } else { 30 });
    let seen = feed.seen();
    let clicks = ClickFeed::new();
    let sound_began = clicks.began();
    let r = if sound {
        c.audio_tracks = 1;
        recording_core::pipeline::run_live_with_audio(&c, Box::new(feed), vec![Box::new(clicks)])
    } else {
        recording_core::pipeline::run_live(&c, Box::new(feed))
    }
    .unwrap_or_else(|e| panic!("{e}"));
    let k = read_seen(&seen);
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    let seq: Vec<u32> = v.indices.iter().map(|i| i.expect("index")).collect();
    let axis = r.origin.expect("no time axis");
    let told = k.recording().expect("Recording was never announced");
    let published = k.step(StartStep::AxisPublished).expect("no axis step");
    // the source's schedule relative to the axis (microseconds)
    let schedule: Vec<(i64, u32)> = (0..=k.newest)
        .map(|n| ((signed_ms(axis, k.produced(n)) * 1000.0) as i64, n))
        .collect();
    let want = start_of_recording::expected(&schedule, 15);
    let found = start_of_recording::problems(&seq, &want);
    println!(
        "SYNTH|{name}|ready->axis {:.1} ms|axis value->published {:.1} ms|published->Recording {:.3} ms|longest gap after it {:?}|dropped at source {}|want {want:?}|got {:?}|{found:?}|{:?}",
        signed_ms(k.phases[1].1, published),
        signed_ms(axis, published),
        signed_ms(published, told),
        k.max_gap,
        k.dropped,
        &seq[..seq.len().min(16)],
        r.startup
    );
    assert_clean(&r);
    assert_eq!(k.starved_again, name == "start-starved", "{k:?}");
    if held_ms > 0 {
        // the controlled delay happened, and it lies in the preparation, never between the axis and the announcement
        assert!(
            signed_ms(k.phases[1].1, told) >= held_ms as f64,
            "no delay: {k:?}"
        );
        assert!(
            told - axis < Duration::from_millis(held_ms / 2),
            "content was running for {:?} before Recording was announced",
            told - axis
        );
    }
    assert!(found.is_empty(), "{found:?}: want {want:?}, file {seq:?}");
    assert_eq!(manifest_phase(&c), Phase::Recording);
    if sound {
        let clicks =
            audio_clicks(&ffmpeg, &ffprobe, &c.final_path(), SR).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(clicks.len(), 1);
        // both sources know the real moments of what they produced: pictures and sound are compared by those
        let sound_began = sound_began
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .expect("the sound source never began");
        assert!(clicks[0].len() >= 2, "too few clicks: {clicks:?}");
        for x in &clicks[0] {
            // which second of the source is it? (the axis only selects the second; the comparison below does not use it)
            let near = signed_ms(sound_began, axis) + x * 1e3;
            let real = sound_began + Duration::from_secs((near / 1e3).round() as u64);
            // the picture on screen when the click sounded: the newest one produced before it
            let n = (0..=k.newest)
                .take_while(|n| k.produced(*n) <= real)
                .last()
                .expect("picture");
            let Some(slot) = seq.iter().position(|q| *q == n) else {
                continue; // thinned (bounded by the check above) or beyond the end
            };
            let picture_age = signed_ms(k.produced(n), real);
            let picture_at = v.pts[slot] * 1e3 + picture_age;
            println!(
                "SYNTH|{name}|click at {:.2} ms, its picture {n} at {picture_at:.2} ms",
                x * 1e3
            );
            // a picture is shown when its slot has closed: 0..1 slot after it was produced (one more when it was carried); sound is exact
            let late = picture_at - x * 1e3;
            assert!(
                (-MAX_AV_SKEW_MS..=2.0 * 33.4 + MAX_AV_SKEW_MS).contains(&late),
                "sound and picture are {late:.1} ms apart"
            );
        }
    }
}

#[test]
fn the_beginning_is_kept_when_the_start_is_undisturbed() {
    beginning_is_kept("start-plain", ScheduledFeed::new(), 0, true);
}

#[test]
fn the_beginning_is_kept_when_writing_the_manifest_is_slow() {
    let feed = ScheduledFeed::new().slow_disk(StartStep::PrepareManifest, 2000);
    beginning_is_kept("start-slow-write", feed, 2000, false);
}

#[test]
fn the_beginning_and_the_sound_are_kept_when_renaming_the_manifest_is_slow() {
    let feed = ScheduledFeed::new().slow_disk(StartStep::CommitManifest, 2000);
    beginning_is_kept("start-slow-rename", feed, 2000, true);
}

/// The recorder's own thread does not run for two seconds right after the rename: the source's queue is full of old pictures and has dropped the newer ones.
#[test]
fn the_beginning_is_kept_when_the_recorder_does_not_run_just_before_the_axis() {
    let feed = ScheduledFeed::new().starved(StartStep::ManifestCommitted, 2000);
    beginning_is_kept("start-starved", feed, 2000, false);
}

/// A window that changes for the last time while the manifest is renamed and then stands still: the file shows that last change, not an older picture.
#[test]
fn the_last_change_of_a_window_that_stands_still_is_kept_when_the_disk_is_slow() {
    let feed = ScheduledFeed::new()
        .slow_disk(StartStep::CommitManifest, 2000)
        .still(StartStep::CommitManifest, 1000);
    beginning_is_kept("start-still", feed, 2000, false);
}

/// Every file of `from` as it is at this moment (what a crash here would leave on the disk).
fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("the crash copy");
    for e in std::fs::read_dir(from).expect("the crash copy").flatten() {
        if e.metadata().is_ok_and(|m| m.is_file()) {
            std::fs::copy(e.path(), to.join(e.file_name())).expect("the crash copy");
        }
    }
}

/// What a recovery would say about the unfinished file in `dir`: the phase of the manifest and the class of the file.
fn after_a_crash(dir: &Path) -> (Phase, FileClass) {
    let lim = LedgerLimits {
        max_bytes: u64::MAX,
        max_duration_ms: u64::MAX,
    };
    let (l, _) = SegmentLedger::load_manifest(&dir.join("manifest.txt"), lim)
        .unwrap_or_else(|e| panic!("{e}"));
    let items = recovery::scan(dir, Some(&l)).expect("the crash copy");
    assert_eq!(
        items.len(),
        1,
        "only the unfinished file is media: {items:?}"
    );
    assert_eq!(items[0].file, "seg-000000.mp4.part");
    (l.phase(), items[0].class)
}

/// The end of a session that comes while the manifest is written: `how`, due `after_ms` after the recorder reached `from`, with a slow disk at `slow`.
fn ends_in_the_start(
    name: &str,
    how: Ends,
    from: StartStep,
    after_ms: u64,
    slow: Option<(StartStep, u64)>,
) -> Option<(SyntheticReport, Seen, SyntheticConfig, Scratch)> {
    let Some((ffmpeg, _)) = tools() else {
        println!("SYNTH|{name}|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return None;
    };
    let s = Scratch::new(name);
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 60);
    let (dir, inside) = (s.0.clone(), s.0.join("crash"));
    let mut feed = ScheduledFeed::new()
        .ending(how, from, after_ms)
        .reading_at_release(c.manifest_path())
        .hooked(Box::new(move |step| match step {
            StartStep::CommitManifest => copy_folder(&dir, &inside.join("before")),
            StartStep::ManifestCommitted => copy_folder(&dir, &inside.join("after")),
            _ => {}
        }));
    if let Some((at, ms)) = slow {
        feed = feed.slow_disk(at, ms);
    }
    let seen = feed.seen();
    let r =
        recording_core::pipeline::run_live(&c, Box::new(feed)).unwrap_or_else(|e| panic!("{e}"));
    let k = read_seen(&seen);
    println!(
        "SYNTH|{name}|{how:?}|due->told {:?} ms|Recording announced {}|axis {}|written {}|stop {:?}|fault {:?}|{:?}",
        k.end_due.zip(k.end_told).map(|(a, b)| signed_ms(a, b)),
        k.recording().is_some(),
        r.origin.is_some(),
        r.frames_written,
        r.stop_reason,
        r.fault,
        r.startup
    );
    Some((r, k, c, s))
}

fn never_started(r: &SyntheticReport, k: &Seen, c: &SyntheticConfig) {
    assert!(
        k.end_told.is_some(),
        "the recorder never saw the end: {k:?}"
    );
    assert!(
        k.recording().is_none(),
        "Recording was announced for a session that was over: {k:?}"
    );
    assert!(
        r.origin.is_none(),
        "a time axis was published for a session that was over: {r:?}"
    );
    assert_never_recorded(r, c);
    assert_every_delivery_accounted(r);
    assert!(
        !c.manifest_path()
            .with_file_name("manifest.txt.writing")
            .exists()
    );
    // the recorder itself put the manifest back before it let the source go, long before the end of the session writes "never recorded"
    let text = k.manifest_at_release.as_deref().expect("no manifest");
    let lim = LedgerLimits {
        max_bytes: u64::MAX,
        max_duration_ms: u64::MAX,
    };
    let (at_release, _) = SegmentLedger::from_manifest(text, lim).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(at_release.phase(), Phase::Preparing, "{text}");
}

/// The race of a stop with the commit of the manifest: whatever was seen before the axis is published wins, the session never recorded and leaves no clip,
/// although the disk already said "recording" for a moment. The copies made just before and just after the rename are what a crash there would leave.
#[test]
fn a_stop_while_the_manifest_is_renamed_never_becomes_a_recording() {
    let Some((r, k, c, s)) = ends_in_the_start(
        "start-stop-rename",
        Ends::Stop,
        StartStep::CommitManifest,
        300,
        Some((StartStep::CommitManifest, 1000)),
    ) else {
        return;
    };
    never_started(&r, &k, &c);
    let crash = s.0.join("crash");
    assert!(crash.join("before/manifest.txt.writing").exists());
    assert_eq!(
        after_a_crash(&crash.join("before")),
        (Phase::Preparing, FileClass::PreparationOnly)
    );
    assert_eq!(
        after_a_crash(&crash.join("after")),
        (Phase::Recording, FileClass::Unfinished)
    );
}

#[test]
fn a_source_that_ends_while_the_manifest_is_written_never_becomes_a_recording() {
    if let Some((r, k, c, _s)) = ends_in_the_start(
        "start-end-write",
        Ends::SourceEnd,
        StartStep::PrepareManifest,
        300,
        Some((StartStep::PrepareManifest, 1000)),
    ) {
        never_started(&r, &k, &c);
        assert!(
            k.step(StartStep::CommitManifest).is_none(),
            "the manifest said recording: {k:?}"
        );
    }
}

/// The last moment: the source is over right after the rename, before the announcement.
#[test]
fn a_source_that_ends_just_before_the_announcement_never_becomes_a_recording() {
    if let Some((r, k, c, _s)) = ends_in_the_start(
        "start-end-last",
        Ends::SourceEnd,
        StartStep::ManifestCommitted,
        0,
        None,
    ) {
        never_started(&r, &k, &c);
    }
}

/// A LOSS in the same moment is not a stop: the rule of the preparation stays (the axis is published, the loss is passed on, the grace period runs out).
#[test]
fn a_source_lost_while_the_manifest_is_renamed_follows_the_rule_of_a_loss() {
    if let Some((r, k, _c, _s)) = ends_in_the_start(
        "start-loss-rename",
        Ends::Lost,
        StartStep::CommitManifest,
        300,
        Some((StartStep::CommitManifest, 1000)),
    ) {
        assert!(k.recording().is_some() && r.origin.is_some(), "{k:?}");
        assert_eq!(r.stop_reason, Some(StopReason::SourceGone), "{r:?}");
        assert_eq!(r.source_stats.losses, 1, "{r:?}");
        assert_every_delivery_accounted(&r);
    }
}

/// The temporary name of the manifest belongs to this session only: a file that is already there (somebody else's, or left by a crash) is never written over.
#[test]
fn a_foreign_file_under_the_temporary_name_of_the_manifest_is_never_overwritten() {
    let s = Scratch::new("start-foreign");
    std::fs::create_dir_all(&s.0).unwrap();
    let foreign = s.0.join("manifest.txt.writing");
    std::fs::write(&foreign, b"not ours").unwrap();
    // (refused before any process is started: the encoder's path does not exist)
    let c = live_feed::live_cfg(Path::new("no-such-encoder.exe"), &s.0, 60);
    let e = recording_core::pipeline::run_live(&c, Box::new(ScheduledFeed::new()))
        .expect_err("the folder is not empty");
    assert!(e.to_string().contains("manifest.txt.writing"), "{e}");
    assert_eq!(std::fs::read(&foreign).unwrap(), b"not ours");
    assert_eq!(std::fs::read_dir(&s.0).unwrap().count(), 1);
}

/// Preparing a manifest changes nothing that a recovery reads; only the commit does.
#[test]
fn a_prepared_manifest_replaces_the_real_one_only_when_it_is_committed() {
    let s = Scratch::new("start-two-steps");
    std::fs::create_dir_all(&s.0).unwrap();
    let lim = LedgerLimits {
        max_bytes: u64::MAX,
        max_duration_ms: u64::MAX,
    };
    let path = s.0.join("manifest.txt");
    let phase = || SegmentLedger::load_manifest(&path, lim).unwrap().0.phase();
    let mut l = SegmentLedger::new(lim);
    l.set_phase(Phase::Preparing);
    l.save_manifest(&path, "s").unwrap();
    l.set_phase(Phase::Recording);
    let ready = l.prepare_manifest(&path, "s").unwrap();
    assert_eq!(phase(), Phase::Preparing);
    ready.commit().unwrap();
    assert_eq!(phase(), Phase::Recording);
    assert_eq!(
        std::fs::read_dir(&s.0).unwrap().count(),
        1,
        "no temporary file is left"
    );
}

/// The manifest cannot be replaced (another program holds it open without sharing its deletion): the start fails with a reason, nothing is announced, and the
/// folder still says "preparing" - nothing in it can be rebuilt into a clip.
#[test]
fn a_manifest_that_cannot_be_replaced_ends_the_start_and_nothing_is_announced() {
    use std::os::windows::fs::OpenOptionsExt;
    let Some((ffmpeg, _)) = tools() else {
        println!("SYNTH|start-blocked|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("start-blocked");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 60);
    let held = std::sync::Arc::new(std::sync::Mutex::new(None));
    let (keep, path) = (std::sync::Arc::clone(&held), c.manifest_path());
    let feed = ScheduledFeed::new().hooked(Box::new(move |step| {
        if step == StartStep::CommitManifest {
            const FILE_SHARE_READ: u32 = 1;
            *keep.lock().unwrap() = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&path)
                .ok();
        }
    }));
    let seen = feed.seen();
    let r =
        recording_core::pipeline::run_live(&c, Box::new(feed)).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        held.lock().unwrap().take().is_some(),
        "the manifest was never held"
    );
    let k = read_seen(&seen);
    println!(
        "SYNTH|start-blocked|fault {:?}|phases {:?}",
        r.fault, k.phases
    );
    assert!(
        r.fault
            .as_deref()
            .is_some_and(|f| f.contains("the manifest could not record the start")),
        "{r:?}"
    );
    assert!(
        k.recording().is_none() && r.origin.is_none() && !r.complete(),
        "{r:?}"
    );
    assert!(!c.final_path().exists());
    assert_eq!(
        after_a_crash(&s.0),
        (Phase::Preparing, FileClass::PreparationOnly)
    );
}
