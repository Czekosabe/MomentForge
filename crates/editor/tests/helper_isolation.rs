//! FFI-ISO-01 (Task 015, ADR 0035): the source file is scanned and the stream-copy file is written by the media helper process, with the same results as
//! in-process, and every kind of helper failure ends as an error with no helper left behind.
//!
//! Ignored by default: needs the local LGPL FFmpeg build, the built `mf-mediahelper.exe` and the synthetic corpus (scripts/make-task013-media.ps1).
//! Everything this test writes lives in a folder it creates under the system temp directory and removes afterwards.

use std::path::{Path, PathBuf};
use std::time::Duration;

use edit_core::edl::{Document, SourceRef};
use edit_core::fastcut::SnapPolicy;
use edit_core::plan::plan_fast_save;
use edit_core::savesafe::CancelToken;
use edit_core::time::Time;
use editor::isolated::{Isolation, active_helpers};
use editor::job::remux_job;
use editor::save::{open_for_edit, open_for_edit_isolated};
use player_ffmpeg::mux::CANCELLED;
use player_ffmpeg::{Ffmpeg, FfmpegOptions, HwMode, find_local_ffmpeg};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        if self.0.starts_with(std::env::temp_dir())
            && self
                .0
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("mf-t015-iso-"))
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn helper() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mf-mediahelper"))
}

#[test]
#[ignore = "needs the local LGPL FFmpeg build and the Task 013 synthetic corpus"]
fn the_helper_gives_the_same_scan_and_the_same_file_and_every_failure_is_clean() {
    let dir = std::env::temp_dir().join(format!("mf-t015-iso-{}", std::process::id()));
    let _guard = Tmp(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let ffdir =
        std::fs::canonicalize(find_local_ffmpeg(&repo()).expect("local FFmpeg build")).unwrap();
    let ff = Ffmpeg::load(&FfmpegOptions {
        dir: ffdir.clone(),
        hw: HwMode::Software,
    })
    .expect("load FFmpeg");
    let iso = Isolation::new(helper(), ffdir.clone());
    let src = repo().join("perf-results/task013/media/film_faststart.mp4");

    // 1. the scan from the helper equals the in-process scan, packet for packet
    let a = open_for_edit(&ff, &src, &|| false).expect("in-process open");
    let b = open_for_edit_isolated(&iso, &src, &|| false).expect("isolated open");
    assert_eq!(a.prepared.scan.container, b.prepared.scan.container);
    assert_eq!(a.prepared.scan.streams.len(), b.prepared.scan.streams.len());
    for (x, y) in a.prepared.scan.streams.iter().zip(&b.prepared.scan.streams) {
        assert_eq!(x.packets, y.packets, "stream {}", x.index);
        assert_eq!(x.metadata, y.metadata);
        assert_eq!(
            (x.id, x.time_base, x.start_time, &x.codec),
            (y.id, y.time_base, y.start_time, &y.codec)
        );
    }
    assert_eq!(active_helpers(), 0);

    // 2. the file the helper writes is byte-identical to the in-process one
    let prep = &a.prepared;
    let mut doc = Document::new(
        SourceRef {
            identity: "iso-test".into(),
            size: std::fs::metadata(&src).unwrap().len(),
            start: prep.facts.video.first_pts(),
            end: prep.facts.video.end_time(),
        },
        prep.track_ids(),
    );
    doc.add(Time::from_millis(2_000), Time::from_millis(12_000))
        .unwrap();
    let plan = plan_fast_save(&doc, &prep.facts, SnapPolicy::Cover).expect("plan");
    let out_a = dir.join("a.mp4");
    let out_b = dir.join("b.mp4");
    let input = src.to_string_lossy().into_owned();
    let job_a = remux_job(
        &plan,
        &plan.files[0],
        prep,
        &input,
        &out_a.to_string_lossy(),
    )
    .unwrap();
    let job_b = remux_job(
        &plan,
        &plan.files[0],
        prep,
        &input,
        &out_b.to_string_lossy(),
    )
    .unwrap();
    let ra = ff
        .remux(&job_a, &|| false, &mut |_| {})
        .expect("in-process remux");
    let mut last = 0.0f32;
    let rb = iso
        .remux(&job_b, &|| false, &mut |f| last = f)
        .expect("isolated remux");
    assert_eq!(ra.packets, rb.packets);
    assert_eq!(ra.inexact_timestamps, rb.inexact_timestamps);
    assert_eq!(ra.metadata, rb.metadata);
    assert_eq!(ra.out_time_bases, rb.out_time_bases);
    assert!(last > 0.0, "progress arrived");
    assert_eq!(
        std::fs::read(&out_a).unwrap(),
        std::fs::read(&out_b).unwrap(),
        "same bytes"
    );
    assert_eq!(active_helpers(), 0);

    // 3. garbage and truncated files end as errors, the editor lives
    let garbage = dir.join("garbage.mp4");
    std::fs::write(
        &garbage,
        (0..4096u32)
            .map(|i| (i * 31 % 251) as u8)
            .collect::<Vec<u8>>(),
    )
    .unwrap();
    assert!(iso.scan(&garbage, &|| false, 1000).is_err());
    let full = std::fs::read(&src).unwrap();
    let truncated = dir.join("truncated.mp4");
    std::fs::write(&truncated, &full[..full.len() / 3]).unwrap();
    let t = iso.scan(&truncated, &|| false, 1_000_000);
    // a truncated MP4 (moov at the start) is either refused or scanned to the point where it ends; it never takes the editor down
    let _ = t;
    let missing = dir.join("nope.mp4");
    assert!(iso.scan(&missing, &|| false, 1000).is_err());
    assert_eq!(active_helpers(), 0);

    // 4. cancel: the helper is terminated, the error is the cancel marker
    let e = iso.scan(&src, &|| true, 1_000_000).unwrap_err();
    assert_eq!(e, CANCELLED);
    let cancel = CancelToken::new();
    cancel.cancel();
    let e = iso
        .remux(&job_b, &|| cancel.is_cancelled(), &mut |_| {})
        .unwrap_err();
    assert_eq!(e, CANCELLED);
    assert_eq!(active_helpers(), 0);

    // 5. a time limit that is too short stops the helper
    let mut short = iso.clone();
    short.scan_timeout = Duration::from_millis(1);
    let e = short.scan(&src, &|| false, 1_000_000);
    assert!(
        e.is_err(),
        "1 ms is not enough to start the helper and read the file"
    );

    // 6. a wrong FFmpeg folder is the helper's own message, a program that is not the helper is an error, neither is a fall-back
    let bad_dir = Isolation::new(helper(), dir.clone());
    let e = bad_dir.scan(&src, &|| false, 1000).unwrap_err();
    assert!(e.contains("cannot load"), "{e}");
    let foreign = Isolation::new(PathBuf::from(r"C:\Windows\System32\ipconfig.exe"), ffdir);
    assert!(foreign.scan(&src, &|| false, 1000).is_err());
    assert_eq!(active_helpers(), 0);
}

fn sha256_of(p: &Path) -> String {
    player_ffmpeg::sha256::sha256_file(p)
        .expect("hash")
        .to_ascii_uppercase()
}

/// FFI-R02 (Task 016, L-95): the program launches the helper only as part of a verified artifact set, holds it while it runs, and refuses a swapped,
/// foreign or unlisted one BEFORE anything is started. Needs only the built helper (no FFmpeg): the launched helper itself reports that the FFmpeg folder
/// it was given does not exist, which proves it really ran.
#[test]
fn a_verified_helper_launches_and_a_swapped_or_unlisted_one_never_does() {
    let dir = std::env::temp_dir().join(format!("mf-t015-iso-r02-{}", std::process::id()));
    let _guard = Tmp(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("mf-mediahelper.exe");
    std::fs::copy(helper(), &copy).unwrap();
    let manifest = dir.join("mf-artifacts.txt");
    std::fs::write(
        &manifest,
        format!("set: r02-test\n{}  mf-mediahelper.exe\n", sha256_of(&copy)),
    )
    .unwrap();
    {
        let iso = Isolation::new_verified(&copy, PathBuf::from(r"C:\mf-no-such-ffmpeg-folder"))
            .expect("verified");
        assert_eq!(iso.identity().map(|(s, _)| s), Some("r02-test"));
        // the helper runs (from its own folder) and refuses the bad FFmpeg folder itself
        let e = iso
            .scan(Path::new(r"C:\x\f.mp4"), &|| false, 10)
            .unwrap_err();
        assert!(!e.contains("cannot start"), "{e}");
        // while the setup lives the file cannot be replaced
        assert!(std::fs::write(&copy, b"swapped").is_err());
    }
    // after it is released: a swapped file no longer matches its set
    std::fs::write(&copy, b"not the helper").unwrap();
    let e = Isolation::new_verified(&copy, PathBuf::from(r"C:\x")).unwrap_err();
    assert!(e.contains("r02-test"), "{e}");
    // a manifest that does not list the helper
    std::fs::copy(helper(), &copy).unwrap();
    std::fs::write(
        &manifest,
        format!("set: other\n{}  other.exe\n", sha256_of(&copy)),
    )
    .unwrap();
    assert!(
        Isolation::new_verified(&copy, PathBuf::from(r"C:\x"))
            .unwrap_err()
            .contains("does not list")
    );
    // no manifest at all
    std::fs::remove_file(&manifest).unwrap();
    assert!(
        Isolation::new_verified(&copy, PathBuf::from(r"C:\x"))
            .unwrap_err()
            .contains("mf-artifacts.txt")
    );
    assert_eq!(active_helpers(), 0);
}
