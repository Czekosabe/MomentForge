//! EDIT-13: a saved clip is indexed by a limited update of the library (the unchanged source is not probed again), gets its own identity and does
//! NOT inherit the user data (favourite, game) of the recording it was cut from.
//!
//! Ignored by default: needs the local LGPL FFmpeg build and the synthetic corpus (scripts/make-task013-media.ps1). Every database and file lives in
//! a folder this test creates under the system temp directory and removes afterwards; the owner's library is never touched.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use edit_core::edl::{Document, SourceRef};
use edit_core::fastcut::SnapPolicy;
use edit_core::plan::plan_fast_save;
use edit_core::savesafe::CancelToken as SaveCancel;
use edit_core::time::Time;
use editor::save::{fast_save, open_for_edit};
use library::query::{ClipQuery, Reader};
use library::scanner::ScanOptions;
use library::{ClipState, Library};
use media_core::budget::CancelToken;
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
                .is_some_and(|n| n.to_string_lossy().starts_with("mf-t013-libidx-"))
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn age(p: &Path) {
    let f = std::fs::OpenOptions::new()
        .write(true)
        .open(p)
        .expect("open for set_modified");
    f.set_modified(SystemTime::now() - Duration::from_secs(120))
        .expect("set_modified");
}

#[test]
#[ignore = "needs the local LGPL FFmpeg build and the Task 013 synthetic corpus"]
fn saved_clip_gets_its_own_identity_and_no_user_data_by_a_limited_update() {
    let dir = std::env::temp_dir().join(format!("mf-t013-libidx-{}", std::process::id()));
    let _guard = Tmp(dir.clone());
    let lib_dir = dir.join("clips");
    std::fs::create_dir_all(&lib_dir).unwrap();
    let src = lib_dir.join("round.mp4");
    std::fs::copy(
        repo().join("perf-results/task013/media/film_faststart.mp4"),
        &src,
    )
    .unwrap();
    age(&src);
    let db = dir.join("db").join("library.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let mut lib = Library::open(&db).unwrap();
    let folder = lib.add_folder(&lib_dir, false, None).unwrap();
    let scan = |lib: &mut Library| {
        lib.scan_folder(
            folder.id,
            &ScanOptions {
                settle_ms: 0,
                ..ScanOptions::default()
            },
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap()
    };
    let r1 = scan(&mut lib);
    assert_eq!((r1.progress.new, r1.progress.unchanged), (1, 0));
    let rows = |db: &Path| {
        Reader::open(db)
            .unwrap()
            .page(&ClipQuery::default(), 0, 100)
            .unwrap()
    };
    let source_row = rows(&db)
        .into_iter()
        .find(|r| r.file_name == "round.mp4")
        .unwrap();
    // the user's data on the recording
    lib.set_favorite(source_row.id, true).unwrap();
    lib.set_clip_game(&[source_row.id], Some("Synthetic Game"))
        .unwrap();

    // cut and save into the same library folder
    let ff = Ffmpeg::load(&FfmpegOptions {
        dir: find_local_ffmpeg(&repo()).unwrap(),
        hw: HwMode::Software,
    })
    .unwrap();
    let opened = open_for_edit(&ff, &src, &|| false).unwrap();
    let p = &opened.prepared;
    let mut doc = Document::new(
        SourceRef {
            identity: "x".into(),
            size: 1,
            start: p.facts.video.first_pts(),
            end: p.facts.video.end_time(),
        },
        p.track_ids(),
    );
    doc.add(Time::from_millis(2000), Time::from_millis(7000))
        .unwrap();
    let plan = plan_fast_save(&doc, &p.facts, SnapPolicy::Cover).unwrap();
    assert!(plan.exact);
    let rep = fast_save(
        &ff,
        &opened,
        &plan,
        &lib_dir,
        &["round (cut).mp4".to_string()],
        &SaveCancel::new(),
        None,
        &mut |_| {},
    );
    assert_eq!(rep.outcome.error, None);
    age(&rep.files[0].path);

    // limited update: one folder, only changes are analysed
    let r2 = scan(&mut lib);
    assert_eq!(
        (r2.progress.new, r2.progress.changed, r2.progress.unchanged),
        (1, 0, 1),
        "the source is not probed again: {:?}",
        r2.progress
    );
    let all = rows(&db);
    assert_eq!(
        all.iter()
            .filter(|r| r.state == ClipState::Available)
            .count(),
        2
    );
    let new = all
        .iter()
        .find(|r| r.file_name == "round (cut).mp4")
        .expect("saved clip indexed");
    let old = all.iter().find(|r| r.file_name == "round.mp4").unwrap();
    assert_ne!(new.uid, old.uid, "new identity");
    assert!(
        old.favorite && old.game.as_deref() == Some("Synthetic Game"),
        "the source keeps its user data"
    );
    assert!(
        !new.favorite && new.game.is_none(),
        "user data is NOT transferred to the cut: favourite={} game={:?}",
        new.favorite,
        new.game
    );
    assert_eq!(new.container.as_deref(), Some("mp4"));
    assert_eq!(new.video_codec.as_deref(), old.video_codec.as_deref());
    assert_eq!(new.audio_tracks, old.audio_tracks);
    assert_eq!(
        new.size_bytes,
        i64::try_from(std::fs::metadata(&rep.files[0].path).unwrap().len()).unwrap()
    );
    let d = new.duration_ms.expect("duration");
    assert!((4900..=5300).contains(&d), "duration {d} ms");
    // the identity (content fingerprint) differs in the database as well
    let conn = rusqlite::Connection::open(&db).unwrap();
    let ids: Vec<String> = conn
        .prepare("SELECT identity FROM clips ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
}
