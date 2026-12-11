//! End-to-end tests of the recording core on CONTROLLED SYNTHETIC sources (no screen, microphone or application is captured).
//! They start the pinned FFmpeg helper from `tools/ffmpeg-lgpl`; when it is not installed every test prints `NOT RUN` (never a silent pass).
//! Results are verified by decoding the finished files again and reading back the frame indices and audio clicks the sources put in.

use recording_core::encode::VideoEncoderKind;
use recording_core::pipeline::{SyntheticConfig, SyntheticReport, recover_segment, run_synthetic};
use recording_core::recovery::{self, Action, FileClass};
use recording_core::segments::{LedgerLimits, SegmentLedger};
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
                let origin = if self.ready_file.is_some() {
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
            }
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
    /// one per read when the recorder reads again; optionally ONE later change `after` = (milliseconds after the last of them came out, picture number),
    /// stamped when it is delivered. Nothing else is ever delivered. A number equal to 0 in `during` is a compositor repeat of slot 0.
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
        read_at: Option<Instant>,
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
                read_at: None,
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
                if self.step == self.during.len() {
                    self.read_at = Some(now);
                }
                (
                    self.during[self.step - 1],
                    first + Duration::from_millis(self.step as u64),
                )
            } else if let Some((ms, n)) = self.after
                && self.step == self.during.len() + 1
            {
                let due = self.read_at.unwrap_or(first) + Duration::from_millis(ms);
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
    .scripted_from_readiness(c.part_path());
    let clock = feed.clock();
    let r = live_feed::run(&c, feed);
    let k = clock.lock().map(|k| k.clone()).unwrap_or_default();
    println!(
        "SYNTH|live-end|arm {} ms|ready seen {:?}|end {:?}|written {}|superseded {}|duplicated {}",
        r.arm_ms,
        k.ready_after_begin,
        k.end_after_begin,
        r.frames_written,
        r.frames_superseded,
        r.frames_duplicated
    );
    let seq = assert_early_end(&r, &c, &ffmpeg, &ffprobe);
    // the scenario really started at readiness: the source saw the output file only after the recorder's clock was armed, and ended 1.5 s after that
    let ready = k
        .ready_after_begin
        .expect("the source never saw the encoder ready");
    let end = k.end_after_begin.expect("the source never ended");
    // (`arm_ms` counts from just before `begin`, the source's clock from inside it: a preemption between the two shifts them apart, hence 50 ms of slack;
    // the source cannot see the output file earlier anyway - before arming it is called only until slot 0 exists, before the encoder has any input)
    assert!(
        ready.as_millis() + 50 >= u128::from(r.arm_ms),
        "readiness seen before the clock was armed: {k:?} {r:?}"
    );
    assert!(end >= ready + Duration::from_millis(1500), "{k:?}");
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
fn a_live_source_that_ends_before_the_encoder_is_ready_gives_a_finished_one_frame_recording() {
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
    // the slow start really happened and the source had ended (on its own clock) before the encoder was ready
    // (the double's 1.2 s wait starts with the helper process, slightly before the recorder's `begun`: 1.1 s is the safe lower bound)
    assert!(
        r.arm_ms >= 1100,
        "the controlled slow start did not happen: {r:?}"
    );
    let seq = assert_early_end(&r, &c, &ffmpeg, &ffprobe);
    assert_eq!(r.frames_written, 1, "only slot 0 existed: {r:?}");
    assert_eq!(seq, vec![0]);
    assert_eq!(r.frames_pending_at_end, 0, "{r:?}");
}

/// Task 028, L-226: the source ends while the recorder arms its clock (60 ms after readiness: the warm-up drain and the phase alignment take longer than that
/// at 30 Hz - eight pictures). Defined result: slot 0 only, finished; the pictures seen while arming are accounted for (warm-up or waiting), none is recorded.
#[test]
fn a_live_source_that_ends_while_the_clock_is_armed_gives_a_finished_one_frame_recording() {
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
    let seq = assert_early_end(&r, &c, &ffmpeg, &ffprobe);
    assert_eq!(r.frames_written, 1, "the clock never ran: {r:?}");
    assert_eq!(seq, vec![0]);
    assert!(
        r.feed.delivered >= 2 && r.warmup_discarded + r.frames_pending_at_end >= 1,
        "pictures were delivered while arming and are accounted for: {r:?}"
    );
}

/// Task 028, L-226: a controlled slow start (1.2 s) followed by an active recording that ends 1.5 s after readiness: the slow start costs nothing of the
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
    .scripted_from_readiness(c.part_path());
    let clock = feed.clock();
    let r = live_feed::run(&c, feed);
    let k = clock.lock().map(|k| k.clone()).unwrap_or_default();
    println!(
        "SYNTH|live-slow-start|arm {} ms|ready seen {:?}|end {:?}|written {}|warm {}|carried {}",
        r.arm_ms,
        k.ready_after_begin,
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

/// L-223: a change while the encoder opened and a later change (1 s after the recorder read again) are both recorded, in order: slot 0, then the warm-up
/// picture until the later change, then the later picture. Only the newest warm-up picture is used, and only once.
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
