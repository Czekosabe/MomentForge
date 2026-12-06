//! Clip identity safety (LIB-ID-R, Task 011): the fingerprint covers more than head and tail, an old `fp1` identity is upgraded only with proof,
//! ambiguous cases never merge user data, copies / hard links / overlapping folders / re-added folders behave as documented.
//!
//! Every database and media file is created by the tests below the cargo tmp dir; nothing here touches a real user library.

mod common;

use common::{TestDir, good_mp4, write_aged};
use library::identity::{self, MID_BLOCK, MID_BLOCKS, SAMPLE, fingerprints, mid_offsets};
use library::query::{ClipQuery, ClipRow, Reader};
use library::scanner::ScanOptions;
use library::thumbs::thumb_key;
use library::{ClipState, Library};
use media_core::budget::CancelToken;
use std::path::Path;

fn scan(lib: &mut Library, id: i64) -> library::ScanReport {
    lib.scan_folder(
        id,
        &ScanOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .expect("scan")
}

fn rows(db: &Path) -> Vec<ClipRow> {
    Reader::open(db)
        .expect("reader")
        .page(&ClipQuery::default(), 0, 1000)
        .expect("page")
}

fn row_named(db: &Path, name: &str) -> ClipRow {
    rows(db)
        .into_iter()
        .find(|r| r.file_name == name && r.state == ClipState::Available)
        .unwrap_or_else(|| panic!("no available clip named {name}"))
}

fn raw(db: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(db).expect("raw")
}

fn identity_of(db: &Path, name: &str) -> String {
    raw(db)
        .query_row(
            "SELECT identity FROM clips WHERE file_name = ?1",
            [name],
            |r| r.get(0),
        )
        .expect("identity")
}

/// Deterministic bytes that are not an MP4 (the clip is recorded as damaged, which is enough: identity does not depend on the probe).
fn blob(n: usize, seed: u8) -> Vec<u8> {
    (0..n)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

// ---- the row the UI works with carries the CONTENT identity (Task 017-U: a stored edit was keyed by the random uid) ------------------------------

#[test]
fn a_clip_row_carries_the_content_identity_not_the_random_uid() {
    let t = TestDir::new("idr-row");
    let root = t.join("rec");
    std::fs::create_dir_all(&root).expect("dir");
    write_aged(&root.join("a.mp4"), &good_mp4(120), 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let r = row_named(&db, "a.mp4");
    assert_eq!(r.identity, identity_of(&db, "a.mp4"));
    assert!(
        r.identity.starts_with("fp2-"),
        "a fingerprinted clip: {}",
        r.identity
    );
    assert_ne!(
        r.identity, r.uid,
        "the uid is a random row key, never the identity"
    );
}

// ---- the fingerprint itself ----------------------------------------------------------------------------------------------------------------

#[test]
fn same_size_and_identical_head_and_tail_but_a_different_middle_gets_another_identity() {
    let t = TestDir::new("idr-mid");
    let p = t.join("clip.mp4");
    let old = blob(1_000_000, 1);
    std::fs::write(&p, &old).expect("write");
    let before = fingerprints(&p, old.len() as u64).expect("fp");
    let offsets = mid_offsets(old.len() as u64);
    assert_eq!(
        offsets.len() as u64,
        MID_BLOCKS,
        "a large file is sampled in every middle block"
    );
    // an edit inside each sampled block must be noticed (the Task 010 head+tail fingerprint was blind to all of them)
    for off in &offsets {
        let mut new = old.clone();
        new[(*off + MID_BLOCK / 2) as usize] ^= 0xff;
        std::fs::write(&p, &new).expect("write");
        let after = fingerprints(&p, new.len() as u64).expect("fp");
        assert_eq!(
            before.v1, after.v1,
            "the old fingerprint cannot see an edit in the middle (offset {off})"
        );
        assert_ne!(
            before.v2, after.v2,
            "the new fingerprint must (offset {off})"
        );
    }
    // the documented residual limit: an edit in a gap between the samples is still invisible
    let gap_pos = (offsets[0] + MID_BLOCK + 100) as usize;
    assert!(
        offsets
            .iter()
            .all(|o| (gap_pos as u64) < *o || (gap_pos as u64) >= *o + MID_BLOCK),
        "the position really lies between two sampled blocks"
    );
    let mut gap = old.clone();
    gap[gap_pos] ^= 0xff;
    std::fs::write(&p, &gap).expect("write");
    assert_eq!(
        before.v2,
        fingerprints(&p, gap.len() as u64).expect("fp").v2,
        "residual risk, documented in identity.rs and KNOWN_ISSUES"
    );
}

#[test]
fn the_read_cost_per_file_is_bounded_and_small_files_are_covered_completely() {
    // 2 x 64 KiB + 16 x 4 KiB = 192 KiB at most, whatever the size
    let max = 2 * SAMPLE + MID_BLOCKS * MID_BLOCK;
    assert_eq!(max, 192 * 1024);
    assert!(mid_offsets(u64::MAX / 2).len() as u64 <= MID_BLOCKS);
    // blocks never overlap head, tail or each other
    for size in [
        2 * SAMPLE + 2 * MID_BLOCK,
        300_000,
        5_000_000,
        40_000_000_000,
    ] {
        let o = mid_offsets(size);
        for w in o.windows(2) {
            assert!(w[1] >= w[0] + MID_BLOCK, "blocks overlap at size {size}");
        }
        if let (Some(f), Some(l)) = (o.first(), o.last()) {
            assert!(
                *f >= SAMPLE && *l + MID_BLOCK <= size - SAMPLE,
                "block outside the middle at size {size}"
            );
        }
    }
    // up to 128 KiB the head and the tail cover everything: any single-byte change is noticed
    let t = TestDir::new("idr-small");
    let p = t.join("s.mp4");
    let base = blob(2 * SAMPLE as usize, 9);
    std::fs::write(&p, &base).expect("write");
    let f0 = fingerprints(&p, base.len() as u64).expect("fp");
    for at in [0usize, 70_000, base.len() - 1] {
        let mut b = base.clone();
        b[at] ^= 1;
        std::fs::write(&p, &b).expect("write");
        assert_ne!(
            f0.v2,
            fingerprints(&p, b.len() as u64).expect("fp").v2,
            "byte {at}"
        );
    }
}

#[test]
fn the_new_fingerprint_is_prefixed_distinct_from_the_old_one_and_stable() {
    let t = TestDir::new("idr-prefix");
    let p = t.join("a.mp4");
    let b = blob(500_000, 4);
    std::fs::write(&p, &b).expect("write");
    let f = fingerprints(&p, b.len() as u64).expect("fp");
    assert!(f.v2.starts_with("fp2-") && f.v1.starts_with("fp1-"));
    assert_eq!(f.v2, identity::fingerprint(&p, b.len() as u64).expect("fp"));
    assert_eq!(
        f,
        fingerprints(&p, b.len() as u64).expect("again"),
        "deterministic"
    );
    assert!(!identity::needs_upgrade(&f.v2));
    assert!(
        identity::needs_upgrade(&f.v1),
        "a row that still carries the old fingerprint is upgraded"
    );
}

// ---- the index -----------------------------------------------------------------------------------------------------------------------------

#[test]
fn a_replacement_with_equal_size_and_equal_head_and_tail_does_not_inherit_user_data() {
    let t = TestDir::new("idr-replace");
    let root = t.join("media");
    let old = blob(1_000_000, 2);
    write_aged(&root.join("take.mp4"), &old, 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "take.mp4").id, true)
        .expect("fav");
    let id_before = identity_of(&db, "take.mp4");
    // another take: same name, same size, identical first and last 64 KiB, different content in a sampled middle block
    let mid = mid_offsets(old.len() as u64)[3] as usize + 10;
    let mut other = old.clone();
    other[mid..mid + 64].iter_mut().for_each(|b| *b ^= 0x5a);
    write_aged(&root.join("take.mp4"), &other, 1800);
    scan(&mut lib, f.id);
    assert_ne!(identity_of(&db, "take.mp4"), id_before);
    assert!(
        !row_named(&db, "take.mp4").favorite,
        "user data must stay with the old content"
    );
    assert_eq!(
        lib.orphaned_user_data_count().expect("orphans"),
        1,
        "kept, not deleted, not merged"
    );
}

#[test]
fn an_old_fingerprint_is_upgraded_without_losing_user_data_when_the_file_is_unchanged() {
    let t = TestDir::new("idr-upgrade");
    let root = t.join("media");
    write_aged(&root.join("a.mp4"), &good_mp4(120), 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav");
    lib.set_clip_game(&[row_named(&db, "a.mp4").id], Some("Mine"))
        .expect("game");
    // turn the library into one written by Task 010: the row and its user data carry the old fingerprint
    let size = std::fs::metadata(root.join("a.mp4")).expect("meta").len();
    let fp = fingerprints(&root.join("a.mp4"), size).expect("fp");
    {
        let c = raw(&db);
        c.execute("UPDATE clips SET identity = ?1", [&fp.v1])
            .expect("rewrite clip");
        c.execute("UPDATE user_data SET identity = ?1", [&fp.v1])
            .expect("rewrite user data");
    }
    drop(lib);
    let mut lib = Library::open(&db).expect("reopen");
    let r = scan(&mut lib, f.id);
    assert_eq!(identity_of(&db, "a.mp4"), fp.v2);
    assert!(r.progress.identity_resolved >= 1, "the upgrade is reported");
    let a = row_named(&db, "a.mp4");
    assert!(a.favorite);
    assert_eq!(a.game.as_deref(), Some("Mine"));
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 0);
    let n: i64 = raw(&db)
        .query_row("SELECT COUNT(*) FROM user_data", [], |r| r.get(0))
        .expect("count");
    assert_eq!(n, 1);
}

#[test]
fn an_old_fingerprint_does_not_move_user_data_to_a_file_that_changed_since() {
    let t = TestDir::new("idr-upgrade-changed");
    let root = t.join("media");
    write_aged(&root.join("a.mp4"), &good_mp4(120), 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav");
    let size = std::fs::metadata(root.join("a.mp4")).expect("meta").len();
    let fp = fingerprints(&root.join("a.mp4"), size).expect("fp");
    {
        let c = raw(&db);
        c.execute("UPDATE clips SET identity = ?1", [&fp.v1])
            .expect("rewrite clip");
        c.execute("UPDATE user_data SET identity = ?1", [&fp.v1])
            .expect("rewrite user data");
    }
    // the file was touched after the "old" scan (new date): not provably the same instance, so nothing moves
    common::set_age(&root.join("a.mp4"), 1800);
    scan(&mut lib, f.id);
    assert_eq!(identity_of(&db, "a.mp4"), fp.v2);
    assert!(
        !row_named(&db, "a.mp4").favorite,
        "ambiguous: user data stays where it was, it is not merged"
    );
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 1);
}

#[test]
fn old_user_data_of_a_removed_folder_returns_only_to_the_same_path() {
    let t = TestDir::new("idr-readd");
    let root = t.join("media");
    let other = t.join("elsewhere");
    write_aged(&root.join("a.mp4"), &good_mp4(120), 3600);
    write_aged(&root.join("b.mp4"), &good_mp4(180), 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav a");
    lib.set_favorite(row_named(&db, "b.mp4").id, true)
        .expect("fav b");
    let fp_of = |p: &Path| {
        let size = std::fs::metadata(p).expect("meta").len();
        fingerprints(p, size).expect("fp").v1
    };
    let (fa, fb) = (fp_of(&root.join("a.mp4")), fp_of(&root.join("b.mp4")));
    lib.remove_folder(f.id).expect("remove");
    {
        // the user data was written under the Task 010 fingerprints
        let c = raw(&db);
        let a_path: String = c
            .query_row(
                "SELECT last_path FROM user_data ORDER BY last_path LIMIT 1",
                [],
                |r| r.get(0),
            )
            .expect("path");
        assert!(a_path.contains("a.mp4"));
        for (name, fp) in [("a.mp4", &fa), ("b.mp4", &fb)] {
            c.execute(
                "UPDATE user_data SET identity = ?1 WHERE last_path LIKE ?2",
                rusqlite::params![fp, format!("%{name}")],
            )
            .expect("rewrite");
        }
    }
    // b.mp4 is moved to another folder while the library does not know the old one; a.mp4 stays
    write_aged(&other.join("b.mp4"), &good_mp4(180), 3600);
    std::fs::remove_file(root.join("b.mp4")).expect("rm b");
    let f1 = lib.add_folder(&root, true, None).expect("re-add root");
    scan(&mut lib, f1.id);
    let f2 = lib.add_folder(&other, true, None).expect("add other");
    scan(&mut lib, f2.id);
    assert!(
        row_named(&db, "a.mp4").favorite,
        "same path, same sampled content: the user data comes back"
    );
    assert!(
        !row_named(&db, "b.mp4").favorite,
        "found elsewhere under an old fingerprint: not provable, so it is not merged"
    );
    assert_eq!(
        lib.orphaned_user_data_count().expect("orphans"),
        1,
        "b's flag is kept, waiting"
    );
}

#[test]
fn hard_links_and_copies_are_two_rows_with_one_shared_content_identity() {
    let t = TestDir::new("idr-links");
    let root = t.join("media");
    write_aged(&root.join("a.mp4"), &good_mp4(120), 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav");
    if std::fs::hard_link(root.join("a.mp4"), root.join("link.mp4")).is_err() {
        eprintln!("hard links unavailable on this volume: that part of the test is N/A");
        return;
    }
    std::fs::copy(root.join("a.mp4"), root.join("copy.mp4")).expect("copy");
    common::set_age(&root.join("copy.mp4"), 3600);
    scan(&mut lib, f.id);
    let ids = [
        identity_of(&db, "a.mp4"),
        identity_of(&db, "link.mp4"),
        identity_of(&db, "copy.mp4"),
    ];
    assert!(
        ids[0] == ids[1] && ids[1] == ids[2],
        "same content, same identity"
    );
    assert_eq!(
        rows(&db)
            .iter()
            .filter(|r| r.state == ClipState::Available)
            .count(),
        3
    );
    assert!(row_named(&db, "link.mp4").favorite && row_named(&db, "copy.mp4").favorite);
    let n: i64 = raw(&db)
        .query_row("SELECT COUNT(*) FROM user_data", [], |r| r.get(0))
        .expect("count");
    assert_eq!(n, 1, "one record of user data, not one per path");
}

#[test]
fn a_file_reachable_through_two_overlapping_folders_is_one_clip() {
    let t = TestDir::new("idr-overlap");
    let root = t.join("media");
    write_aged(&root.join("sub").join("a.mp4"), &good_mp4(120), 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let outer = lib.add_folder(&root, true, None).expect("outer");
    let inner = lib
        .add_folder(&root.join("sub"), true, None)
        .expect("inner");
    scan(&mut lib, outer.id);
    scan(&mut lib, inner.id);
    assert_eq!(
        rows(&db).len(),
        1,
        "one file, one clip, however many folders contain it"
    );
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav");
    lib.remove_folder(outer.id).expect("remove outer");
    assert!(
        row_named(&db, "a.mp4").favorite,
        "still indexed through the inner folder, user data intact"
    );
}

#[test]
fn a_re_added_clip_never_gets_another_films_thumbnail() {
    let t = TestDir::new("idr-thumb");
    let root = t.join("media");
    write_aged(&root.join("a.mp4"), &good_mp4(120), 3600);
    write_aged(&root.join("b.mp4"), &good_mp4(300), 3600);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let key = |r: &ClipRow| thumb_key(&r.uid, r.size_bytes, r.modified_ms);
    let (a1, b1) = (row_named(&db, "a.mp4"), row_named(&db, "b.mp4"));
    assert_ne!(key(&a1), key(&b1));
    lib.remove_folder(f.id).expect("remove");
    // a.mp4 is replaced by a different film while the folder is not indexed, then the folder is added again
    write_aged(&root.join("a.mp4"), &good_mp4(600), 1800);
    let f2 = lib.add_folder(&root, true, None).expect("re-add");
    scan(&mut lib, f2.id);
    let (a2, b2) = (row_named(&db, "a.mp4"), row_named(&db, "b.mp4"));
    // the cache key is bound to the clip record (uid), size and date: a thumbnail made before the removal is simply not found again
    // (it is made anew), and in no case can it be picked for a different film
    let old_keys = [key(&a1), key(&b1)];
    for r in [&a2, &b2] {
        assert!(
            !old_keys.contains(&key(r)),
            "{} must not reuse a key of the earlier records",
            r.file_name
        );
    }
}
