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
use recording_core::verify::{VideoFacts, audio_clicks, find_pinned_ffmpeg, video_facts};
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
    use std::sync::Arc;
    use std::time::Instant;

    pub enum Script {
        Lost,
        Returned(SourceBinding),
        End,
    }

    /// A picture source that behaves like an animating window: at `hz` it produces a picture carrying the number of its own clock tick.
    pub struct TestFeed {
        pub binding: SourceBinding,
        pub hz: f64,
        pub script: Vec<(u64, Script)>,
        pub enabled: bool,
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
                pool: None,
                started: None,
                next_due_s: 0.0,
                stats: FeedStats::default(),
                step: 0,
            }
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
                if let Some((at_ms, _)) = self.script.get(self.step)
                    && e >= Duration::from_millis(*at_ms)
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
                        Script::End => FeedEvent::End,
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
        r.frames_offered + r.frames_superseded + r.warmup_discarded,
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

#[test]
fn a_live_source_can_end_the_recording_early_and_the_file_has_exactly_that_length() {
    let Some((ffmpeg, ffprobe)) = tools() else {
        println!("SYNTH|live-end|NOT RUN|the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return;
    };
    let s = Scratch::new("live-end");
    let c = live_feed::live_cfg(&ffmpeg, &s.0, 600);
    let r = live_feed::run(
        &c,
        live_feed::TestFeed::new(
            live_feed::binding(),
            30.0,
            vec![(1500, live_feed::Script::End)],
        ),
    );
    assert_clean(&r);
    assert_eq!(r.stop_reason, Some(StopReason::UserRequest));
    assert_eq!(r.frames_planned, r.frames_written, "{r:?}");
    assert!(
        (20..=75).contains(&r.frames_written),
        "about 1.5 s minus the start-up: {}",
        r.frames_written
    );
    let v = video_facts(&ffmpeg, &ffprobe, &c.final_path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v.indices.len() as u64, r.frames_written);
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
