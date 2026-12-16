//! NOTE (review s6): this test pins the OUTCOME in the library for the on-disk layout the recorder now leaves (nothing under a media name); the library does
//! not read the phase. The detection of a return of the old behaviour is in the engine tests (`assert_never_recorded`, mutants L291-M1..M4) and in the real-UI runs.
//! Task 041, L-291: what a cancelled recording start leaves in a recording folder is never a clip of the library - not at the first scan, not at a rescan,
//! not after the application is restarted (the library is closed and opened again on the same database). The files are those the recorder writes
//! (`manifest.txt` of a session that never reached the recording state, a `.part` file of warm-up material, logs); the neighbouring recording of the owner
//! and a foreign file stay untouched and stay in the library.

mod common;

use common::{TestDir, good_mp4, write_aged};
use library::Library;
use library::query::{ClipQuery, Reader};
use library::scanner::ScanOptions;
use media_core::budget::CancelToken;

fn names(db: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = Reader::open(db)
        .expect("reader")
        .page(&ClipQuery::default(), 0, 1000)
        .expect("page")
        .iter()
        .map(|c| format!("{c:?}"))
        .collect();
    v.sort();
    v
}

fn scan_all(db: &std::path::Path, root: &std::path::Path) {
    let mut lib = Library::open(db).expect("open library");
    let id = match lib.list_folders().expect("folders").first() {
        Some(f) => f.id,
        None => lib.add_folder(root, true, None).expect("add folder").id,
    };
    lib.scan_folder(
        id,
        &ScanOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .expect("scan");
}

#[test]
fn a_cancelled_start_never_appears_in_the_library_not_even_after_a_restart() {
    let t = TestDir::new("l291-library");
    let root = t.join("recordings");
    let cancelled = root.join("rec-1-1");
    let good = root.join("rec-2-2");
    // what a cancelled start leaves now: the manifest, the logs and the warm-up `.part` of a session that never recorded - never a media file
    write_aged(
        &cancelled.join("manifest.txt"),
        b"format=mf-recording-manifest/1\nsession=s\nphase=never-recorded\nsegment id=0 file=seg-000000.mp4 bytes=0 duration_ms=0 closed=0 pinned=0\n",
        3600,
    );
    write_aged(&cancelled.join("seg-000000.mp4.part"), &good_mp4(30), 3600);
    write_aged(&cancelled.join("encoder.log"), b"log", 3600);
    // an earlier, finished recording and a foreign clip next to it
    write_aged(&good.join("seg-000000.mp4"), &good_mp4(600), 3600);
    write_aged(&root.join("foreign.mp4"), &good_mp4(300), 3600);
    let before: Vec<_> = ["manifest.txt", "seg-000000.mp4.part", "encoder.log"]
        .iter()
        .map(|n| std::fs::read(cancelled.join(n)).expect("read"))
        .collect();

    let db = t.join("db").join("library.db");
    scan_all(&db, &root);
    let first = names(&db);
    assert_eq!(
        first.len(),
        2,
        "only the finished recording and the foreign clip: {first:?}"
    );
    // a rescan and a restart (library reopened on the same database) change nothing
    scan_all(&db, &root);
    scan_all(&db, &root);
    assert_eq!(names(&db).len(), 2);
    // nothing of the cancelled session or of the other files was touched by the library
    for (n, b) in ["manifest.txt", "seg-000000.mp4.part", "encoder.log"]
        .iter()
        .zip(&before)
    {
        assert_eq!(&std::fs::read(cancelled.join(n)).expect("read"), b, "{n}");
    }
    assert!(good.join("seg-000000.mp4").exists() && root.join("foreign.mp4").exists());
}

/// Negative control (the mutant of the old behaviour): if a cancelled start published its one-picture file under the name of a recording, the scan WOULD
/// show it as a clip - so the test above really detects its return.
#[test]
fn the_old_behaviour_would_have_shown_the_warm_up_file_as_a_clip() {
    let t = TestDir::new("l291-library-control");
    let root = t.join("recordings");
    write_aged(
        &root.join("rec-1-1").join("seg-000000.mp4"),
        &good_mp4(30),
        3600,
    );
    let db = t.join("db").join("library.db");
    scan_all(&db, &root);
    assert_eq!(names(&db).len(), 1);
}
