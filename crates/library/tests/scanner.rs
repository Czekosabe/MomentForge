//! Scanner behaviour on real files in a real directory tree (LIB-03 … LIB-07, LIB-15).

mod common;

use common::{
    TestDir, fingerprint, good_mkv, good_mp4, good_webm, make_junction, remove_junction, set_age,
    write_aged,
};
use library::query::{ClipQuery, Reader};
use library::scanner::{ScanOptions, ScanOutcome};
use library::{ClipState, FolderState, Library};
use media_core::budget::CancelToken;
use media_core::model::MetaState;

fn open(t: &TestDir) -> (Library, std::path::PathBuf) {
    let db = t.join("db").join("library.db");
    (Library::open(&db).expect("open library"), db)
}

fn scan(lib: &mut Library, id: i64) -> library::ScanReport {
    lib.scan_folder(
        id,
        &ScanOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .expect("scan")
}

fn all(db: &std::path::Path) -> Vec<library::ClipRow> {
    Reader::open(db)
        .expect("reader")
        .page(&ClipQuery::default(), 0, 1000)
        .expect("page")
}

fn make_tree(root: &std::path::Path) {
    write_aged(&root.join("a.mp4"), &good_mp4(600), 3600);
    write_aged(&root.join("b.mkv"), &good_mkv(), 3600);
    write_aged(&root.join("c.webm"), &good_webm(), 3600);
    write_aged(&root.join("sub").join("d.mp4"), &good_mp4(120), 3600);
    write_aged(
        &root.join("sub").join("deep").join("e.MP4"),
        &good_mp4(60),
        3600,
    );
    write_aged(&root.join("zażółć_試合 😀.mp4"), &good_mp4(300), 3600);
    let full = good_mp4(600);
    write_aged(&root.join("damaged.mp4"), &full[..full.len() / 2], 3600); // cut inside moov
    write_aged(&root.join("empty.mp4"), b"", 3600);
    write_aged(&root.join("garbage.mkv"), &[0xAB; 5000], 3600);
    write_aged(&root.join("not_media.txt"), b"hello", 3600);
    write_aged(&root.join("movie.avi"), b"RIFF....AVI ", 3600);
}

#[test]
fn indexes_real_files_with_correct_metadata_and_explicit_states() {
    let t = TestDir::new("scan-basic");
    let root = t.join("media");
    make_tree(&root);
    let before = fingerprint(&root);
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    let r = scan(&mut lib, f.id);
    assert_eq!(r.outcome, ScanOutcome::Completed);
    let p = &r.progress;
    assert_eq!(p.files_seen, 9, "{p:?}");
    assert_eq!(p.skipped_other_ext, 2, "the .txt and the .avi are ignored");
    assert_eq!(p.new, 9);
    assert_eq!(p.unsupported, 1, "garbage.mkv");
    assert_eq!(p.damaged, 2, "damaged.mp4 and empty.mp4");

    let rows = all(&db);
    assert_eq!(rows.len(), 9);
    let by = |n: &str| {
        rows.iter()
            .find(|r| r.file_name == n)
            .unwrap_or_else(|| panic!("no row {n}"))
    };
    let a = by("a.mp4");
    assert_eq!(a.meta_state, MetaState::Complete);
    assert_eq!((a.width, a.height), (Some(1920), Some(1080)));
    assert_eq!(a.video_codec.as_deref(), Some("h264"));
    assert_eq!(a.container.as_deref(), Some("mp4"));
    assert_eq!(a.fps_milli, Some(60_000));
    assert_eq!(a.duration_ms, Some(10_000));
    assert_eq!(a.audio_tracks, Some(1));
    assert!(
        a.recorded_ms.is_some(),
        "the recording date comes from the container"
    );
    assert_eq!(
        a.sort_date_ms,
        a.recorded_ms.expect("recorded"),
        "date sort prefers the recording date"
    );
    assert_ne!(
        a.recorded_ms, a.modified_ms,
        "recording date and modification date are different facts"
    );
    assert_eq!(by("b.mkv").container.as_deref(), Some("matroska"));
    assert_eq!(by("c.webm").container.as_deref(), Some("webm"));
    assert_eq!(by("c.webm").video_codec.as_deref(), Some("vp9"));
    assert_eq!(
        by("e.MP4").meta_state,
        MetaState::Complete,
        "upper-case extension and a deep sub-folder"
    );
    assert_eq!(
        by("zażółć_試合 😀.mp4").meta_state,
        MetaState::Complete,
        "Unicode name"
    );
    assert_eq!(by("garbage.mkv").meta_state, MetaState::Unsupported);
    assert_eq!(by("damaged.mp4").meta_state, MetaState::Damaged);
    assert_eq!(by("empty.mp4").meta_state, MetaState::Damaged);
    assert!(
        by("damaged.mp4")
            .meta_error
            .as_deref()
            .is_some_and(|e| e.contains("damaged"))
    );
    // files that failed are still listed (indexed with whatever the file system says), nothing is invented
    assert!(by("damaged.mp4").duration_ms.is_none() && by("damaged.mp4").width.is_none());
    assert!(rows.iter().all(|r| r.state == ClipState::Available));

    let audio = Reader::open(&db)
        .expect("reader")
        .audio_tracks(a.id)
        .expect("audio");
    assert_eq!(audio.len(), 1);
    assert_eq!(
        (
            audio[0].identity.as_str(),
            audio[0].container_track_id,
            audio[0].codec.as_str()
        ),
        ("id", 2, "aac")
    );
    let bm = Reader::open(&db)
        .expect("reader")
        .audio_tracks(by("b.mkv").id)
        .expect("audio");
    assert_eq!(
        bm[0].identity, "uid",
        "Matroska tracks are identified by TrackUID"
    );

    // LIB-15: the user's files are untouched
    assert_eq!(fingerprint(&root), before);
    assert_eq!(lib.integrity_check().expect("check"), Ok(()));
}

#[test]
fn rescan_is_incremental_and_follows_changes_deletions_and_returns() {
    let t = TestDir::new("scan-incr");
    let root = t.join("media");
    make_tree(&root);
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);

    let r2 = scan(&mut lib, f.id);
    let p = &r2.progress;
    assert_eq!(
        (p.new, p.changed, p.unchanged),
        (0, 0, 9),
        "nothing changed → nothing probed again: {p:?}"
    );

    // a changed file is probed again and its metadata replaced
    write_aged(&root.join("a.mp4"), &good_mp4(1200), 3000);
    // a new file appears, a file disappears
    write_aged(&root.join("new.mp4"), &good_mp4(60), 3600);
    std::fs::remove_file(root.join("b.mkv")).expect("remove b");
    let r3 = scan(&mut lib, f.id);
    let p = &r3.progress;
    assert_eq!(
        (p.new, p.changed, p.unchanged, p.marked_missing),
        (1, 1, 7, 1),
        "{p:?}"
    );
    let rows = all(&db);
    assert_eq!(rows.len(), 10, "a missing file keeps its record");
    let by = |n: &str| rows.iter().find(|r| r.file_name == n).expect("row");
    assert_eq!(by("a.mp4").duration_ms, Some(20_000));
    assert_eq!(by("b.mkv").state, ClipState::Missing);
    assert_eq!(
        by("b.mkv").meta_state,
        MetaState::Complete,
        "its metadata is not lost"
    );

    // it comes back
    write_aged(&root.join("b.mkv"), &good_mkv(), 3600);
    let r4 = scan(&mut lib, f.id);
    assert_eq!(r4.progress.marked_missing, 0);
    assert_eq!(by_state(&db, "b.mkv"), ClipState::Available);
    assert_eq!(all(&db).len(), 10);
}

fn by_state(db: &std::path::Path, name: &str) -> ClipState {
    all(db)
        .into_iter()
        .find(|r| r.file_name == name)
        .expect("row")
        .state
}

#[test]
fn an_unreachable_folder_marks_clips_unavailable_and_deletes_nothing() {
    let t = TestDir::new("scan-unavail");
    let root = t.join("media");
    make_tree(&root);
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let moved = t.join("media-moved");
    std::fs::rename(&root, &moved).expect("simulate an unplugged drive");
    let r = scan(&mut lib, f.id);
    assert!(
        matches!(r.outcome, ScanOutcome::FolderUnavailable(_)),
        "{:?}",
        r.outcome
    );
    let rows = all(&db);
    assert_eq!(rows.len(), 9, "records are kept");
    assert!(
        rows.iter().all(|r| r.state == ClipState::Unavailable),
        "unavailable, not missing and not deleted"
    );
    assert_eq!(
        lib.folder(f.id).expect("folder").expect("some").state,
        FolderState::Unavailable
    );
    // user data survives
    lib.set_favorite(rows[0].id, true).expect("fav");
    std::fs::rename(&moved, &root).expect("plug it back");
    let r = scan(&mut lib, f.id);
    assert_eq!(r.outcome, ScanOutcome::Completed);
    assert_eq!(
        r.progress.unchanged, 9,
        "the files were not changed, nothing is probed again"
    );
    let rows = all(&db);
    assert!(rows.iter().all(|r| r.state == ClipState::Available));
    assert!(rows.iter().any(|r| r.favorite));
}

#[test]
fn cancel_stops_early_saves_progress_and_a_later_scan_finishes() {
    let t = TestDir::new("scan-cancel");
    let root = t.join("media");
    for i in 0..300 {
        write_aged(
            &root.join(format!("clip{i:03}.mp4")),
            &good_mp4(60 + i),
            3600,
        );
    }
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    let tok = CancelToken::new();
    let opts = ScanOptions {
        batch: 32,
        progress_interval_ms: 0,
        ..ScanOptions::default()
    };
    let t2 = tok.clone();
    let r = lib
        .scan_folder(f.id, &opts, &tok, &mut |_| t2.cancel())
        .expect("scan");
    assert_eq!(r.outcome, ScanOutcome::Cancelled);
    let n = all(&db).len();
    assert!(n > 0 && n < 300, "cancelled mid-way: {n} of 300 saved");
    assert_eq!(
        r.progress.marked_missing, 0,
        "a cancelled scan must not mark anything missing"
    );
    let r = scan(&mut lib, f.id);
    assert_eq!(r.outcome, ScanOutcome::Completed);
    assert_eq!(all(&db).len(), 300);
    assert_eq!(
        r.progress.new as usize,
        300 - n,
        "the second scan only does the remaining work"
    );
}

#[test]
fn overlapping_folders_index_each_file_once() {
    let t = TestDir::new("scan-overlap");
    let root = t.join("media");
    make_tree(&root);
    let (mut lib, db) = open(&t);
    let outer = lib.add_folder(&root, true, None).expect("outer");
    let inner = lib
        .add_folder(&root.join("sub"), true, None)
        .expect("inner");
    // the same folder spelled differently is refused
    let spelled = root.join("sub").join("..").join("sub");
    assert!(
        lib.add_folder(&spelled, true, None).is_err(),
        "duplicate through a different spelling"
    );
    scan(&mut lib, outer.id);
    let r = scan(&mut lib, inner.id);
    assert_eq!(
        r.progress.new, 0,
        "files already indexed through the outer folder are not indexed again"
    );
    assert_eq!(all(&db).len(), 9);
    let q = Reader::open(&db).expect("reader");
    let in_inner = q
        .count(&ClipQuery {
            scope: library::query::FolderScope::single(inner.id),
            ..ClipQuery::default()
        })
        .expect("count");
    let in_outer = q
        .count(&ClipQuery {
            scope: library::query::FolderScope::single(outer.id),
            ..ClipQuery::default()
        })
        .expect("count");
    assert_eq!(
        (in_inner, in_outer),
        (2, 9),
        "the sub-folder view is a subset of the outer view"
    );
    let d = all(&db)
        .into_iter()
        .find(|r| r.file_name == "d.mp4")
        .expect("d");
    assert_eq!(
        d.folder_id, inner.id,
        "the most specific folder is the primary source"
    );
    // removing the inner folder keeps the clips (still in the outer one)
    assert_eq!(lib.remove_folder(inner.id).expect("remove"), 0);
    assert_eq!(all(&db).len(), 9);
    assert!(all(&db).iter().all(|r| r.folder_id == outer.id));
    // removing the outer folder drops the index records and leaves the files alone
    let before = fingerprint(&root);
    assert_eq!(lib.remove_folder(outer.id).expect("remove"), 9);
    assert_eq!(all(&db).len(), 0);
    assert_eq!(fingerprint(&root), before, "files untouched by removal");
    assert_eq!(lib.integrity_check().expect("check"), Ok(()));
}

#[test]
fn junctions_are_not_followed_by_default() {
    let t = TestDir::new("scan-junction");
    let root = t.join("media");
    let outside = t.join("outside");
    write_aged(&root.join("in.mp4"), &good_mp4(60), 3600);
    write_aged(&outside.join("out1.mp4"), &good_mp4(60), 3600);
    write_aged(&outside.join("out2.mp4"), &good_mp4(60), 3600);
    let link = root.join("link");
    if !make_junction(&link, &outside) {
        eprintln!("BLOCKED: cannot create a junction here; test not executed");
        return;
    }
    let loop_link = root.join("loop");
    assert!(make_junction(&loop_link, &root));
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    let r = scan(&mut lib, f.id);
    assert_eq!(
        r.progress.files_seen, 1,
        "only the file inside the folder: {:?}",
        r.progress
    );
    assert_eq!(r.progress.skipped_reparse, 2);
    assert_eq!(all(&db).len(), 1);
    // following links is opt-in and still terminates (depth-bounded) even with a loop
    let opts = ScanOptions {
        follow_reparse: true,
        max_depth: 4,
        ..ScanOptions::default()
    };
    let r = lib
        .scan_folder(f.id, &opts, &CancelToken::new(), &mut |_| {})
        .expect("scan");
    assert_eq!(r.outcome, ScanOutcome::Completed);
    assert!(
        r.progress.files_seen >= 3 && r.progress.files_seen < 200,
        "bounded: {:?}",
        r.progress
    );
    remove_junction(&loop_link);
    remove_junction(&link);
}

#[test]
fn long_paths_work() {
    let t = TestDir::new("scan-long");
    let mut dir = t.join("media");
    for i in 0..9 {
        dir = dir.join(format!(
            "a-rather-long-directory-name-number-{i:02}-xxxxxxxxxxxxxxxxx"
        ));
    }
    assert!(dir.to_string_lossy().len() > 400);
    write_aged(&dir.join("clip.mp4"), &good_mp4(60), 3600);
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&t.join("media"), true, None).expect("add");
    let r = scan(&mut lib, f.id);
    assert_eq!(r.progress.files_seen, 1, "{:?}", r.progress);
    let rows = all(&db);
    assert_eq!(rows[0].meta_state, MetaState::Complete);
    assert!(rows[0].path.len() > 400);
}

/// Task 038 (L-271): the settle rule is decided by `paths::is_unsettled` (pure function, boundaries tested in its unit tests). This is the REAL scan with the
/// real state transition. The age of the file is set EXPLICITLY after the folder is added and the window is configured through the existing public
/// `ScanOptions::settle_ms` (production default 2000 ms unchanged), so the result no longer depends on how fast SQLite opens or the folder is added:
/// 10 s old inside a 600 s window = still being written (about 590 s of margin); later 3600 s old = settled.
fn scan_with_settle(lib: &mut Library, id: i64, settle_ms: i64) -> library::ScanReport {
    let opts = ScanOptions {
        settle_ms,
        ..ScanOptions::default()
    };
    lib.scan_folder(id, &opts, &CancelToken::new(), &mut |_| {})
        .expect("scan")
}

#[test]
fn files_modified_moments_ago_are_recorded_but_probed_later() {
    const WINDOW_MS: i64 = 600_000;
    let t = TestDir::new("scan-unsettled");
    let root = t.join("media");
    std::fs::create_dir_all(&root).expect("mkdir");
    let file = root.join("fresh.mp4");
    std::fs::write(&file, good_mp4(60)).expect("write");
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    // the age is set AFTER the setup: modified 10 s ago, as if still being recorded
    set_age(&file, 10);
    let r = scan_with_settle(&mut lib, f.id, WINDOW_MS);
    assert_eq!(
        (r.progress.unsettled, r.progress.new),
        (1, 1),
        "{:?}",
        r.progress
    );
    assert_eq!(all(&db)[0].meta_state, MetaState::Pending);
    // still inside the window: recorded again, not probed
    let r = scan_with_settle(&mut lib, f.id, WINDOW_MS);
    assert_eq!(r.progress.unsettled, 1, "{:?}", r.progress);
    assert_eq!(all(&db)[0].meta_state, MetaState::Pending);
    // 3600 s old: settled in the same window, probed now
    set_age(&file, 3600);
    let r = scan_with_settle(&mut lib, f.id, WINDOW_MS);
    assert_eq!(r.progress.changed, 1, "{:?}", r.progress);
    assert_eq!(all(&db)[0].meta_state, MetaState::Complete);
}

#[test]
fn a_file_aged_beyond_the_default_window_is_probed_by_the_default_scan() {
    // the production default the tests above replace by an explicit window
    assert_eq!(ScanOptions::default().settle_ms, 2000);
    // production defaults (settle 2000 ms): a file written long ago is never held back
    let t = TestDir::new("scan-settled-default");
    let root = t.join("media");
    write_aged(&root.join("old.mp4"), &good_mp4(60), 3600);
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    let r = scan(&mut lib, f.id);
    assert_eq!(
        (r.progress.unsettled, r.progress.new),
        (0, 1),
        "{:?}",
        r.progress
    );
    assert_eq!(all(&db)[0].meta_state, MetaState::Complete);
}

#[test]
fn non_recursive_folder_ignores_sub_folders_and_detaches_old_records() {
    let t = TestDir::new("scan-nonrec");
    let root = t.join("media");
    make_tree(&root);
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    assert_eq!(all(&db).len(), 9);
    lib.set_folder_recursive(f.id, false).expect("set");
    let r = scan(&mut lib, f.id);
    assert_eq!(
        r.progress.detached, 2,
        "d.mp4 and e.MP4 are no longer part of the folder; their files still exist"
    );
    assert_eq!(all(&db).len(), 7);
    assert!(root.join("sub").join("d.mp4").exists());
}

#[test]
fn access_denied_directory_does_not_mark_its_files_missing() {
    let t = TestDir::new("scan-denied");
    let root = t.join("media");
    write_aged(&root.join("ok.mp4"), &good_mp4(60), 3600);
    write_aged(&root.join("locked").join("hidden.mp4"), &good_mp4(60), 3600);
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    assert_eq!(all(&db).len(), 2);
    let locked = root.join("locked");
    let user = std::env::var("USERNAME").unwrap_or_default();
    let denied = std::process::Command::new("icacls")
        .arg(&locked)
        .args(["/deny", &format!("{user}:(RD,X)")])
        .output()
        .is_ok_and(|o| o.status.success());
    if !denied || std::fs::read_dir(&locked).is_ok() {
        let _ = std::process::Command::new("icacls")
            .arg(&locked)
            .arg("/reset")
            .output();
        eprintln!("BLOCKED: cannot deny access to a directory here; test not executed");
        return;
    }
    let r = scan(&mut lib, f.id);
    let _ = std::process::Command::new("icacls")
        .arg(&locked)
        .arg("/reset")
        .output();
    assert_eq!(r.outcome, ScanOutcome::Completed);
    assert_eq!(r.progress.dir_errors, 1, "{:?}", r.progress);
    assert_eq!(
        r.progress.marked_missing, 0,
        "an unreadable directory says nothing about its files"
    );
    assert!(all(&db).iter().all(|r| r.state == ClipState::Available));
}

/// L-324 (Task 049): a folder that holds the private buffer of Instant Replay is never indexed, even when it was added to the library as a root or lies
/// under one. `init.mp4` and the fragments are media names; only the marker keeps them out.
#[test]
fn an_instant_replay_buffer_folder_is_never_indexed_under_or_as_a_root() {
    let t = TestDir::new("scan-replay-buffer");
    let root = t.join("media");
    write_aged(&root.join("keep.mp4"), &good_mp4(600), 3600);
    let buf = root.join("hidden-buffer");
    write_aged(&buf.join("init.mp4"), &good_mp4(60), 3600);
    write_aged(&buf.join("seg_00000001.mp4"), &good_mp4(60), 3600);
    std::fs::write(
        buf.join(library::paths::REPLAY_BUFFER_MARKER),
        b"mf-replay-buffer 1\n",
    )
    .expect("marker");
    let (mut lib, db) = open(&t);
    let f = lib.add_folder(&root, true, None).expect("add");
    let r = scan(&mut lib, f.id);
    assert_eq!(r.progress.files_seen, 1, "{:?}", r.progress);
    assert_eq!(r.progress.skipped_own_buffer, 1);
    assert_eq!(all(&db).len(), 1);
    // the buffer folder as a root of its own: nothing is indexed either
    let g = lib
        .add_folder(&buf, true, None)
        .expect("add the buffer folder");
    let r2 = scan(&mut lib, g.id);
    assert_eq!(r2.progress.files_seen, 0, "{:?}", r2.progress);
    assert_eq!(all(&db).len(), 1);
}
