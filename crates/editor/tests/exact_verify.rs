//! EDIT-23b (Task 014): a file that the helper "successfully" wrote but that is malformed must not be published — the read-back check refuses
//! truncated, wrong-length and wrong-codec files, and accepts the intact one. Also: the exact save of a real range through the library API.
//!
//! Ignored by default: needs the local LGPL FFmpeg build and the synthetic corpus (scripts/make-task013-media.ps1). Everything lives in a folder this
//! test creates under the system temp directory and removes afterwards.

use std::path::{Path, PathBuf};

use edit_core::edl::{Document, SourceRef};
use edit_core::exact::plan_exact_save;
use edit_core::savesafe::CancelToken;
use edit_core::time::Time;
use editor::exact::{ExactSettings, HelperTools, exact_save};
use editor::save::open_for_edit;
use editor::verify_exact::verify_exact_output;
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
                .is_some_and(|n| n.to_string_lossy().starts_with("mf-t014-exverify-"))
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
#[ignore = "needs the local LGPL FFmpeg build and the Task 013 synthetic corpus"]
fn malformed_helper_output_is_refused_and_the_intact_file_is_accepted() {
    let dir = std::env::temp_dir().join(format!("mf-t014-exverify-{}", std::process::id()));
    let _guard = Tmp(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let ffdir = find_local_ffmpeg(&repo()).expect("local FFmpeg build");
    let ff = Ffmpeg::load(&FfmpegOptions {
        dir: ffdir.clone(),
        hw: HwMode::Software,
    })
    .expect("load FFmpeg");
    let tools = HelperTools::verify(&ffdir).expect("verify the helper set");
    assert_eq!(tools.held_files(), 8);
    let src = repo().join("perf-results/task013/media/film_faststart.mp4");
    let opened = open_for_edit(&ff, &src, &|| false).expect("open");
    let prep = &opened.prepared;
    let mut doc = Document::new(
        SourceRef {
            identity: "fp2-test".into(),
            size: std::fs::metadata(&src).unwrap().len(),
            start: prep.facts.video.first_pts(),
            end: prep.facts.video.end_time(),
        },
        prep.track_ids(),
    );
    doc.add(Time::from_millis(2_010), Time::from_millis(6_000))
        .unwrap();
    let plan = plan_exact_save(&doc, &prep.facts.video, &prep.track_ids()).unwrap();
    let out_dir = dir.join("out");
    std::fs::create_dir_all(&out_dir).unwrap();
    let rep = exact_save(
        &ff,
        &tools,
        &opened,
        &plan,
        &out_dir,
        &["good.mp4".to_string()],
        &ExactSettings::default(),
        &CancelToken::new(),
        None,
        &mut |_| {},
    )
    .expect("exact save");
    assert_eq!(rep.outcome.error, None);
    assert_eq!(rep.files.len(), 1);
    let good = rep.files[0].path.clone();
    let none = || false;
    // the intact file passes the read-back check
    let ok = verify_exact_output(&ff, &tools, &good, prep, &plan, &plan.files[0], &none)
        .expect("intact file");
    assert_eq!(ok.video_frames, plan.files[0].segments[0].frames);
    assert!(ok.decode_clean);
    // truncated: half of the bytes
    let bytes = std::fs::read(&good).unwrap();
    let half = dir.join("half.mp4");
    std::fs::write(&half, &bytes[..bytes.len() / 2]).unwrap();
    assert!(
        verify_exact_output(&ff, &tools, &half, prep, &plan, &plan.files[0], &none).is_err(),
        "a truncated file must be refused"
    );
    // empty
    let empty = dir.join("empty.mp4");
    std::fs::write(&empty, b"").unwrap();
    assert!(
        verify_exact_output(&ff, &tools, &empty, prep, &plan, &plan.files[0], &none).is_err(),
        "an empty file must be refused"
    );
    // garbage
    let junk = dir.join("junk.mp4");
    std::fs::write(&junk, vec![0x5Au8; 100_000]).unwrap();
    assert!(
        verify_exact_output(&ff, &tools, &junk, prep, &plan, &plan.files[0], &none).is_err(),
        "garbage must be refused"
    );
    // a different, valid file (the source: wrong length, wrong codec set) must not pass as the planned result
    assert!(
        verify_exact_output(&ff, &tools, &src, prep, &plan, &plan.files[0], &none).is_err(),
        "another valid file is not the planned result"
    );
    // a plan for a longer selection does not accept this (shorter) file
    let mut doc2 = Document::new(doc.source().clone(), prep.track_ids());
    doc2.add(Time::from_millis(2_010), Time::from_millis(12_000))
        .unwrap();
    let plan2 = plan_exact_save(&doc2, &prep.facts.video, &prep.track_ids()).unwrap();
    assert!(
        verify_exact_output(&ff, &tools, &good, prep, &plan2, &plan2.files[0], &none).is_err(),
        "a file of the wrong length is refused"
    );
}
