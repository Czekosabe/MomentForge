//! LIB-25 (Task 010): what the library does with files that are cut off, garbage, empty, mislabelled, locked or hostile.
//!
//! The rules under test: the scan always finishes, nothing panics, every file gets an explicit state with a human-readable reason, healthy
//! neighbours are indexed normally, a damaged file is not re-probed on every scan, a transient failure (locked file) IS retried, and the recording
//! on disk is never modified.
//!
//! Note on `probe_errors` (Task 009 reported 0): the counter only counts failures that settle nothing about the file (operating-system I/O errors and
//! safety limits). A damaged or unsupported file is counted in `damaged` / `unsupported`. The Task 009 corpus had no unreadable files, so 0 was right,
//! but the number alone said nothing about damaged files; reports now list all three counters.

mod common;

use common::{TestDir, good_mkv, good_mp4, write_aged};
use library::query::{ClipQuery, ClipRow, Reader};
use library::{ClipState, Library, ScanOptions};
use media_core::budget::CancelToken;
use media_core::model::MetaState;
use std::path::Path;

fn scan(lib: &mut Library, id: i64) -> library::ScanReport {
    lib.scan_folder(
        id,
        &ScanOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .expect("a scan of hostile files must complete")
}

fn rows(db: &Path) -> Vec<ClipRow> {
    Reader::open(db)
        .expect("reader")
        .page(&ClipQuery::default(), 0, 1000)
        .expect("page")
}

fn row(db: &Path, name: &str) -> ClipRow {
    rows(db)
        .into_iter()
        .find(|r| r.file_name == name)
        .unwrap_or_else(|| panic!("{name} is not listed"))
}

/// Deterministic pseudo-random bytes.
fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

#[test]
fn damaged_files_get_explicit_states_and_never_stop_the_scan() {
    let t = TestDir::new("corrupt-states");
    let root = t.join("media");
    let good = good_mp4(120);
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("healthy.mp4", good.clone()),
        ("healthy.mkv", good_mkv()),
        ("empty.mp4", Vec::new()),
        ("one-byte.mp4", vec![0]),
        ("garbage.mp4", noise(300_000, 1)),
        ("garbage.mkv", noise(300_000, 2)),
        ("garbage.webm", noise(50_000, 3)),
        ("truncated-quarter.mp4", good[..good.len() / 4].to_vec()),
        ("truncated-header.mp4", good[..20].to_vec()),
        ("truncated-mid-box.mp4", good[..good.len() - 7].to_vec()),
        ("zeros.mp4", vec![0u8; 1_000_000]),
        // an mkv container under an mp4 name and the other way round: judged by content, not by extension
        ("mkv-named-mp4.mp4", good_mkv()),
        ("mp4-named-mkv.mkv", good.clone()),
        ("text.mp4", b"This is not a video, just text.\n".repeat(100)),
    ];
    for (n, b) in &files {
        write_aged(&root.join(n), b, 3600);
    }
    let before: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|(n, _)| {
            (
                (*n).to_string(),
                std::fs::read(root.join(n)).expect("read back"),
            )
        })
        .collect();
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    let r = scan(&mut lib, f.id);
    assert_eq!(r.progress.files_seen, files.len() as u64);

    // the healthy neighbours are fine
    for ok in ["healthy.mp4", "healthy.mkv"] {
        let c = row(&db, ok);
        assert_eq!(c.state, ClipState::Available, "{ok}");
        assert_eq!(c.meta_state, MetaState::Complete, "{ok}");
    }
    // every other file is listed with a state that is never "complete" for garbage and always has a reason
    for (n, _) in &files {
        let c = row(&db, n);
        assert_eq!(c.state, ClipState::Available, "{n}: the file is there");
        if n.starts_with("healthy") || n.contains("named") {
            continue;
        }
        assert!(
            matches!(
                c.meta_state,
                MetaState::Damaged | MetaState::Unsupported | MetaState::Error
            ),
            "{n} is {:?}",
            c.meta_state
        );
        assert!(
            c.meta_error.as_deref().is_some_and(|e| !e.is_empty()),
            "{n}: a reason is recorded"
        );
    }
    // mislabelled but healthy containers are read as what they are
    assert_eq!(
        row(&db, "mkv-named-mp4.mp4").meta_state,
        MetaState::Complete
    );
    assert_eq!(
        row(&db, "mp4-named-mkv.mkv").meta_state,
        MetaState::Complete
    );
    // all counters add up: nothing vanished
    let p = &r.progress;
    assert!(p.damaged + p.unsupported + p.probe_errors >= 9, "{p:?}");
    assert_eq!(
        r.progress.new,
        files.len() as u64,
        "every file got a record"
    );
    // the recordings were not touched
    for (n, b) in &before {
        assert_eq!(&std::fs::read(root.join(n)).expect("read"), b, "{n}");
    }

    // a second scan does not probe the settled failures again
    let r2 = scan(&mut lib, f.id);
    assert_eq!(r2.progress.files_seen, files.len() as u64);
    assert_eq!(r2.progress.new, 0);
    assert_eq!(r2.progress.changed, 0);
    assert_eq!(
        r2.progress.damaged + r2.progress.unsupported,
        0,
        "damaged and unsupported files are not re-probed while they stay unchanged"
    );
}

#[test]
fn a_file_that_is_repaired_is_probed_again() {
    let t = TestDir::new("corrupt-repair");
    let root = t.join("media");
    let good = good_mp4(120);
    write_aged(&root.join("clip.mp4"), &good[..good.len() / 3], 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    assert_eq!(row(&db, "clip.mp4").meta_state, MetaState::Damaged);
    write_aged(&root.join("clip.mp4"), &good, 1800);
    let r = scan(&mut lib, f.id);
    assert_eq!(r.progress.changed, 1);
    assert_eq!(row(&db, "clip.mp4").meta_state, MetaState::Complete);
}

#[cfg(windows)]
#[test]
fn a_locked_file_is_a_transient_failure_that_is_retried_and_does_not_block_the_scan() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = TestDir::new("corrupt-locked");
    let root = t.join("media");
    write_aged(&root.join("locked.mp4"), &good_mp4(120), 3600);
    write_aged(&root.join("free.mp4"), &good_mp4(90), 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    // another process holds the file exclusively (share mode 0), as a recorder or an antivirus scan may
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(root.join("locked.mp4"))
        .expect("lock");
    let r = scan(&mut lib, f.id);
    assert_eq!(row(&db, "free.mp4").meta_state, MetaState::Complete);
    let locked = row(&db, "locked.mp4");
    assert_ne!(locked.meta_state, MetaState::Complete);
    assert_ne!(
        locked.meta_state,
        MetaState::Damaged,
        "a sharing violation says nothing about the file's content"
    );
    assert!(r.progress.probe_errors >= 1, "{:?}", r.progress);
    drop(lock);
    let r2 = scan(&mut lib, f.id);
    assert_eq!(
        row(&db, "locked.mp4").meta_state,
        MetaState::Complete,
        "retried and indexed once the lock is gone: {:?}",
        r2.progress
    );
}

#[test]
fn a_huge_sparse_looking_file_is_bounded_by_the_probe_limits_not_by_its_size() {
    // a 3 GiB file whose first bytes are not a container: the probe must not read the whole file
    let t = TestDir::new("corrupt-big");
    let root = t.join("media");
    std::fs::create_dir_all(&root).expect("mkdir");
    let path = root.join("huge.mp4");
    {
        let f = std::fs::File::create(&path).expect("create");
        f.set_len(3 * 1024 * 1024 * 1024).expect("sparse length");
    }
    common::set_age(&path, 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    let start = std::time::Instant::now();
    scan(&mut lib, f.id);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        start.elapsed()
    );
    assert_ne!(row(&db, "huge.mp4").meta_state, MetaState::Complete);
    // the fingerprint reads two 64 KiB blocks, not the file
    let _ = std::fs::remove_file(&path);
}
