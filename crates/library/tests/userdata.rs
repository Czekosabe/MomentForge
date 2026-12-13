//! User-data safety (LIB-19), SQLite migration and backups (LIB-20), clip identity in the index (LIB-21).
//!
//! All databases and media files are created by the tests below the cargo tmp dir; nothing here touches a real user library.

mod common;

use common::{TestDir, good_mp4, write_aged};
use library::query::{ClipQuery, ClipRow, Reader};
use library::scanner::ScanOptions;
use library::{ClipState, Library};
use media_core::budget::CancelToken;
use media_core::model::MetaState;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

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

fn media(root: &Path, names: &[(&str, u32)]) {
    for (n, frames) in names {
        write_aged(&root.join(n), &good_mp4(*frames), 3600);
    }
}

fn user_data_rows(db: &Path) -> i64 {
    rusqlite::Connection::open(db)
        .expect("raw")
        .query_row("SELECT COUNT(*) FROM user_data", [], |r| r.get(0))
        .expect("count")
}

// ---- LIB-19 ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn removing_a_folder_keeps_user_data_and_re_adding_it_restores_it() {
    let t = TestDir::new("ud-remove");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60), ("b.mp4", 90), ("c.mp4", 120)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let (a, b) = (row_named(&db, "a.mp4"), row_named(&db, "b.mp4"));
    lib.set_favorite(a.id, true).expect("fav");
    lib.set_clip_game(&[b.id], Some("Skyforge")).expect("game");
    assert!(a.uid != b.uid);

    // the folder leaves the index: rows go, user data stays, the recordings are untouched
    let before: Vec<_> = ["a.mp4", "b.mp4", "c.mp4"]
        .iter()
        .map(|n| std::fs::metadata(root.join(n)).expect("md").len())
        .collect();
    let removed = lib.remove_folder(f.id).expect("remove");
    assert_eq!(removed, 3);
    assert_eq!(lib.clip_count().expect("count"), 0);
    assert_eq!(user_data_rows(&db), 2, "favourite and game are kept");
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 2);
    let after: Vec<_> = ["a.mp4", "b.mp4", "c.mp4"]
        .iter()
        .map(|n| std::fs::metadata(root.join(n)).expect("md").len())
        .collect();
    assert_eq!(before, after, "physical recordings are never touched");

    // adding the folder again recovers the user data on the freshly created rows
    let f2 = lib.add_folder(&root, true, None).expect("re-add");
    scan(&mut lib, f2.id);
    assert!(row_named(&db, "a.mp4").favorite);
    assert_eq!(row_named(&db, "b.mp4").game.as_deref(), Some("Skyforge"));
    assert!(!row_named(&db, "c.mp4").favorite);
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 0);
    assert_eq!(user_data_rows(&db), 2, "nothing was duplicated");
}

#[test]
fn a_temporarily_missing_folder_keeps_rows_and_user_data() {
    let t = TestDir::new("ud-away");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60), ("b.mp4", 90)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav");
    // the drive disappears
    let away = t.join("media-away");
    std::fs::rename(&root, &away).expect("rename away");
    scan(&mut lib, f.id);
    assert_eq!(lib.clip_count().expect("count"), 2, "rows are kept");
    assert_eq!(user_data_rows(&db), 1);
    assert!(rows(&db).iter().all(|r| r.state == ClipState::Unavailable));
    // it comes back
    std::fs::rename(&away, &root).expect("rename back");
    scan(&mut lib, f.id);
    assert!(row_named(&db, "a.mp4").favorite);
    assert_eq!(lib.clip_count().expect("count"), 2);
    assert_eq!(user_data_rows(&db), 1);
}

#[test]
fn overlapping_folders_share_user_data_without_duplicating_or_deleting_it() {
    let t = TestDir::new("ud-overlap");
    let parent = t.join("games");
    media(&parent, &[("top.mp4", 60)]);
    media(&parent.join("inner"), &[("deep.mp4", 90)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let outer = lib.add_folder(&parent, true, None).expect("outer");
    scan(&mut lib, outer.id);
    let inner = lib
        .add_folder(&parent.join("inner"), true, None)
        .expect("inner");
    scan(&mut lib, inner.id);
    assert_eq!(
        lib.clip_count().expect("count"),
        2,
        "no duplicate clip rows"
    );
    let deep = row_named(&db, "deep.mp4");
    lib.set_favorite(deep.id, true).expect("fav");
    // removing the inner folder must not remove the clip (it is still in the outer one) nor its user data
    lib.remove_folder(inner.id).expect("remove inner");
    assert_eq!(lib.clip_count().expect("count"), 2);
    assert!(row_named(&db, "deep.mp4").favorite);
    assert_eq!(user_data_rows(&db), 1);
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 0);
    // removing the outer one orphans it (kept), it is not deleted
    lib.remove_folder(outer.id).expect("remove outer");
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 1);
    assert_eq!(user_data_rows(&db), 1);
}

#[test]
fn purging_orphaned_user_data_is_a_separate_explicit_operation() {
    let t = TestDir::new("ud-purge");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60), ("b.mp4", 90)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav a");
    lib.set_favorite(row_named(&db, "b.mp4").id, true)
        .expect("fav b");
    lib.remove_folder(f.id).expect("remove");
    // reopening the database, scanning other folders, closing: nothing removes orphaned data by itself
    lib.close().expect("close");
    let mut lib = Library::open(&db).expect("reopen");
    let other = t.join("other");
    media(&other, &[("z.mp4", 150)]);
    let g = lib.add_folder(&other, true, None).expect("add other");
    scan(&mut lib, g.id);
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 2);
    assert_eq!(lib.purge_orphaned_user_data().expect("purge"), 2);
    assert_eq!(user_data_rows(&db), 0);
    assert_eq!(lib.clip_count().expect("count"), 1, "clips are not touched");
}

#[test]
fn clearing_the_last_user_setting_leaves_no_empty_record() {
    let t = TestDir::new("ud-empty");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let a = row_named(&db, "a.mp4");
    lib.set_favorite(a.id, true).expect("on");
    assert_eq!(user_data_rows(&db), 1);
    lib.set_favorite(a.id, false).expect("off");
    assert_eq!(user_data_rows(&db), 0);
    lib.set_clip_game(&[a.id], Some("G")).expect("game");
    lib.set_clip_game(&[a.id], None).expect("clear");
    assert_eq!(user_data_rows(&db), 0);
}

// ---- LIB-21 ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn renaming_a_file_keeps_its_user_data_but_replacing_it_with_another_film_does_not() {
    let t = TestDir::new("ud-identity");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60), ("b.mp4", 90)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav a");
    lib.set_clip_game(&[row_named(&db, "b.mp4").id], Some("Mine"))
        .expect("game b");

    // a.mp4 is renamed (same content, new path): the user data follows the content
    std::fs::rename(root.join("a.mp4"), root.join("renamed a.mp4")).expect("rename");
    // b.mp4 is replaced by a different film under the same name: the user data stays with the old content
    write_aged(&root.join("b.mp4"), &good_mp4(300), 1800);
    scan(&mut lib, f.id);
    assert!(
        row_named(&db, "renamed a.mp4").favorite,
        "a renamed file keeps its favourite flag"
    );
    let b = row_named(&db, "b.mp4");
    assert_eq!(
        b.game, None,
        "another film under the same path does not inherit the game of the previous one"
    );
    assert!(!b.favorite);
    assert_eq!(
        lib.orphaned_user_data_count().expect("orphans"),
        1,
        "the previous film's game is kept as orphaned user data"
    );
}

#[test]
fn a_copy_is_the_same_content_and_shows_the_same_user_data() {
    let t = TestDir::new("ud-copy");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav");
    std::fs::copy(root.join("a.mp4"), root.join("copy of a.mp4")).expect("copy");
    common::set_age(&root.join("copy of a.mp4"), 3600);
    scan(&mut lib, f.id);
    assert!(row_named(&db, "copy of a.mp4").favorite);
    assert!(row_named(&db, "a.mp4").favorite);
    assert_eq!(user_data_rows(&db), 1, "one record, not one per copy");
}

// ---- settle window with explicit modification times (L-271) -----------------------------------------------------------------
//
// The scanner treats a file as still being written when `now - mtime < settle_ms` (default 2000 ms) and `now - mtime > -60 s`
// (clock-skew guard), with `now` read from the system clock during the scan; the scanner has no injectable clock. "Written
// just now" therefore made a test depend on how fast the database was opened and the folder added (L-271: > 2 s in a loaded
// gate run). These tests set every modification time EXPLICITLY, after the database is open and the folder added, and use the
// existing public time control `ScanOptions::settle_ms` where a positive age inside the window is needed (the production
// default is not changed; its own edge is tested with the default options). Each remaining timing assumption is a stated
// margin of seconds to minutes, reported in the assertion message with the measured time.

/// Configured settle window for positive ages inside the window (existing public option; production default untouched).
const WIDE_SETTLE_MS: i64 = 600_000;
/// Age of a file "still being written" in the configured window: positive, ten minutes before the window ends.
const INSIDE_AGE_S: u64 = 10;
/// Future offset inside the default window through its clock-skew zone (negative age, guard at -60 s).
const AHEAD_S: u64 = 50;
/// Future offset outside the 60 s clock-skew guard.
const FAR_AHEAD_S: u64 = 3600;

fn scan_with_settle(lib: &mut Library, id: i64, settle_ms: i64) -> library::ScanReport {
    let opts = ScanOptions {
        settle_ms,
        ..ScanOptions::default()
    };
    lib.scan_folder(id, &opts, &CancelToken::new(), &mut |_| {})
        .expect("scan")
}

/// Sets the modification time `secs` into the future.
fn set_ahead(path: &Path, secs: u64) {
    let f = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open for mtime");
    f.set_modified(SystemTime::now() + Duration::from_secs(secs))
        .expect("set mtime");
}

/// The measured time from setting the modification times to the end of the scan, for every assertion message.
fn timing_note(set_at: Instant) -> String {
    format!(
        "the scan ended {:?} after the modification times were set",
        set_at.elapsed()
    )
}

fn meta_named(db: &Path, name: &str) -> MetaState {
    row_named(db, name).meta_state
}

#[test]
fn a_file_that_is_still_being_written_gets_a_provisional_identity_that_becomes_a_fingerprint() {
    let t = TestDir::new("ud-weak");
    let root = t.join("media");
    std::fs::create_dir_all(&root).expect("mkdir");
    std::fs::write(root.join("fresh.mp4"), good_mp4(60)).expect("write");
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    // still being written: last modified 10 s ago, inside a 10-minute settle window (explicit age, set after the database
    // was opened and the folder added, so neither step can move it out of the window)
    common::set_age(&root.join("fresh.mp4"), INSIDE_AGE_S);
    let set_at = Instant::now();
    let r = scan_with_settle(&mut lib, f.id, WIDE_SETTLE_MS);
    assert_eq!(r.progress.unsettled, 1, "{}", timing_note(set_at));
    assert_eq!(meta_named(&db, "fresh.mp4"), MetaState::Pending);
    let fresh = row_named(&db, "fresh.mp4");
    lib.set_favorite(fresh.id, true).expect("fav");
    let ident = |db: &Path| -> String {
        rusqlite::Connection::open(db)
            .expect("raw")
            .query_row(
                "SELECT identity FROM clips WHERE file_name = 'fresh.mp4'",
                [],
                |r| r.get(0),
            )
            .expect("identity")
    };
    assert!(ident(&db).starts_with("wip-"));
    // the file settles, the next scan resolves the identity and the user data comes along (same file, same state)
    common::set_age(&root.join("fresh.mp4"), 3600);
    let r2 = scan(&mut lib, f.id);
    assert!(ident(&db).starts_with("fp2-"), "now {}", ident(&db));
    assert!(r2.progress.new + r2.progress.changed + r2.progress.identity_resolved >= 1);
    assert!(row_named(&db, "fresh.mp4").favorite);
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 0);
    assert_eq!(meta_named(&db, "fresh.mp4"), MetaState::Complete);
}

/// Before, at and after the edge of a configured window (positive ages): 10 s old is inside a 600 s window; exactly 600 s
/// old is settled (`now - mtime < settle_ms` is strict and any delay only adds age); 601 s old is settled. Only the first file
/// stays unprobed with a provisional identity.
#[test]
fn the_settle_rule_holds_before_at_and_after_the_edge_of_a_configured_window() {
    let t = TestDir::new("ud-settle-wide");
    let root = t.join("media");
    for n in ["inside.mp4", "at_edge.mp4", "after.mp4"] {
        write_aged(&root.join(n), &good_mp4(60), 0);
    }
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    let edge_s = u64::try_from(WIDE_SETTLE_MS / 1000).expect("seconds");
    common::set_age(&root.join("after.mp4"), edge_s + 1);
    common::set_age(&root.join("at_edge.mp4"), edge_s);
    common::set_age(&root.join("inside.mp4"), INSIDE_AGE_S);
    let set_at = Instant::now();
    let r = scan_with_settle(&mut lib, f.id, WIDE_SETTLE_MS);
    let note = timing_note(set_at);
    assert_eq!(
        (r.progress.unsettled, r.progress.new),
        (1, 3),
        "{:?}; {note}",
        r.progress
    );
    assert_eq!(meta_named(&db, "inside.mp4"), MetaState::Pending, "{note}");
    assert!(row_named(&db, "inside.mp4").identity.starts_with("wip-"));
    for n in ["at_edge.mp4", "after.mp4"] {
        assert_eq!(meta_named(&db, n), MetaState::Complete, "{n}");
        assert!(row_named(&db, n).identity.starts_with("fp2-"), "{n}");
    }
}

/// The production default window (2000 ms) with explicit times: exactly 2 s old is settled (the edge; strict comparison,
/// a delay only adds age), 10 s and 1 h old are settled, 50 s ahead is inside the window through its clock-skew zone,
/// 1 h ahead is outside the 60 s clock-skew guard and probed normally.
#[test]
fn the_default_settle_window_holds_at_its_edge_and_on_both_sides_of_the_clock_skew_guard() {
    let t = TestDir::new("ud-settle-default");
    let root = t.join("media");
    let names = [
        "at_edge.mp4",
        "past.mp4",
        "old.mp4",
        "skew.mp4",
        "far_ahead.mp4",
    ];
    for n in names {
        write_aged(&root.join(n), &good_mp4(60), 0);
    }
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    common::set_age(&root.join("old.mp4"), 3600);
    common::set_age(&root.join("past.mp4"), 10);
    set_ahead(&root.join("far_ahead.mp4"), FAR_AHEAD_S);
    set_ahead(&root.join("skew.mp4"), AHEAD_S);
    common::set_age(&root.join("at_edge.mp4"), 2);
    let set_at = Instant::now();
    let r = scan(&mut lib, f.id);
    let note = timing_note(set_at);
    assert_eq!(
        (r.progress.unsettled, r.progress.new),
        (1, 5),
        "{:?}; {note} (skew.mp4 stays inside only while that is under {AHEAD_S} s + 2 s)",
        r.progress
    );
    assert_eq!(meta_named(&db, "skew.mp4"), MetaState::Pending, "{note}");
    for n in ["at_edge.mp4", "past.mp4", "old.mp4", "far_ahead.mp4"] {
        assert_eq!(meta_named(&db, n), MetaState::Complete, "{n}");
        assert!(row_named(&db, n).identity.starts_with("fp2-"), "{n}");
    }
}

/// The delay that made the old test fail (L-271), now AFTER the modification time is fixed: a slow database open, folder
/// add and 2.5 s pause (more than the default window) all add to the file's age before the scan sees it, and the outcome
/// is the same as long as the age stays inside the configured window - the margin is explicit, not the 2 s default.
#[test]
fn a_slow_start_before_the_scan_does_not_change_the_outcome() {
    let t = TestDir::new("ud-slow-start");
    let root = t.join("media");
    std::fs::create_dir_all(&root).expect("mkdir");
    std::fs::write(root.join("fresh.mp4"), good_mp4(60)).expect("write");
    common::set_age(&root.join("fresh.mp4"), INSIDE_AGE_S);
    let set_at = Instant::now();
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    std::thread::sleep(Duration::from_millis(2500)); // a slow database open / folder add, as in the loaded gate run
    let r = scan_with_settle(&mut lib, f.id, WIDE_SETTLE_MS);
    assert!(
        set_at.elapsed() > Duration::from_millis(2500),
        "the delay happened after the time was set"
    );
    assert_eq!(r.progress.unsettled, 1, "{}", timing_note(set_at));
    assert!(row_named(&db, "fresh.mp4").identity.starts_with("wip-"));
}

// ---- LIB-20 ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn a_version_1_database_migrates_keeping_user_data_and_upgrades_identities_at_the_first_scan() {
    let t = TestDir::new("mig-v1");
    let root = t.join("media");
    media(
        &root,
        &[("clip0.mp4", 60), ("clip1.mp4", 90), ("clip2.mp4", 120)],
    );
    let db = t.join("data").join("library.db");
    common::seed_v1_database(&db, &root, 3, &[0], &[(1, "Skyforge")]);

    let mut lib = Library::open(&db).expect("migrate");
    assert_eq!(
        lib.schema_version().expect("v"),
        library::db::MIGRATIONS.last().map_or(0, |m| m.version)
    );
    // right after the migration: placeholder identities, user data copied, nothing orphaned
    assert_eq!(user_data_rows(&db), 2);
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 0);
    assert!(row_named(&db, "clip0.mp4").favorite);
    assert_eq!(
        row_named(&db, "clip1.mp4").game.as_deref(),
        Some("Skyforge")
    );
    // the snapshot of the v1 database exists and is a valid database
    let snap = std::fs::read_dir(t.join("data"))
        .expect("dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().contains(".bak-v1-"))
        })
        .expect("pre-migration snapshot");
    let sc = rusqlite::Connection::open(&snap).expect("snapshot opens");
    let n: i64 = sc
        .query_row("SELECT COUNT(*) FROM clip_user", [], |r| r.get(0))
        .expect("v1 table");
    assert_eq!(n, 2, "the snapshot still has the v1 user data");

    // the first scan finds the same files unchanged and replaces the legacy identities by fingerprints; the user data moves along
    let f = lib.list_folders().expect("folders").remove(0);
    let r = scan(&mut lib, f.id);
    assert_eq!(r.progress.identity_resolved, 3);
    assert_eq!(r.progress.changed, 0);
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 0);
    assert!(row_named(&db, "clip0.mp4").favorite);
    assert_eq!(
        row_named(&db, "clip1.mp4").game.as_deref(),
        Some("Skyforge")
    );
    let legacy_left: i64 = rusqlite::Connection::open(&db)
        .expect("raw")
        .query_row(
            "SELECT (SELECT COUNT(*) FROM clips WHERE identity LIKE 'legacy-%') + (SELECT COUNT(*) FROM user_data WHERE identity LIKE 'legacy-%')",
            [],
            |r| r.get(0),
        )
        .expect("q");
    assert_eq!(legacy_left, 0);
    // and a second scan changes nothing
    let r2 = scan(&mut lib, f.id);
    assert_eq!(
        (r2.progress.unchanged, r2.progress.identity_resolved),
        (3, 0)
    );
}

#[test]
fn legacy_user_data_is_not_moved_to_a_file_that_changed_since_the_old_scan() {
    let t = TestDir::new("mig-v1-changed");
    let root = t.join("media");
    media(&root, &[("clip0.mp4", 60)]);
    let db = t.join("data").join("library.db");
    common::seed_v1_database(&db, &root, 1, &[0], &[]);
    // the file was replaced after the v1 scan recorded it
    write_aged(&root.join("clip0.mp4"), &good_mp4(333), 1800);
    let mut lib = Library::open(&db).expect("migrate");
    let f = lib.list_folders().expect("folders").remove(0);
    scan(&mut lib, f.id);
    assert!(
        !row_named(&db, "clip0.mp4").favorite,
        "cannot prove that this is the clip the favourite was set on"
    );
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 1);
}

#[test]
fn an_interrupted_migration_leaves_the_old_database_intact_and_the_next_open_completes_it() {
    let t = TestDir::new("mig-crash");
    let root = t.join("media");
    let db = t.join("data").join("library.db");
    common::seed_v1_database(&db, &root, 4, &[0, 2], &[(1, "G")]);
    {
        // what a process that dies in the middle of the v2 migration leaves behind: statements executed, never committed
        let c = rusqlite::Connection::open(&db).expect("raw");
        c.execute_batch(
            "BEGIN IMMEDIATE;
             ALTER TABLE clips ADD COLUMN identity TEXT;
             UPDATE clips SET identity = 'legacy-' || uid;
             CREATE TABLE user_data(identity TEXT PRIMARY KEY, favorite INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
             DROP TABLE clip_user;",
        )
        .expect("partial migration");
        // dropped without COMMIT: the transaction is rolled back
    }
    let raw = rusqlite::Connection::open(&db).expect("raw");
    let version: i64 = raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .expect("v");
    assert_eq!(version, 1);
    let still: i64 = raw
        .query_row("SELECT COUNT(*) FROM clip_user", [], |r| r.get(0))
        .expect("clip_user is still there");
    assert_eq!(still, 3);
    drop(raw);
    let lib = Library::open(&db).expect("migration completes on the next open");
    assert_eq!(
        lib.schema_version().expect("v"),
        library::db::MIGRATIONS.last().map_or(0, |m| m.version)
    );
    assert_eq!(user_data_rows(&db), 3);
    assert_eq!(lib.clip_count().expect("count"), 4);
    assert!(lib.integrity_check().expect("check").is_ok());
}

#[test]
fn a_backup_is_consistent_with_committed_data_still_in_the_wal() {
    let t = TestDir::new("backup");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60), ("b.mp4", 90)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    lib.set_favorite(row_named(&db, "a.mp4").id, true)
        .expect("fav");
    // the writer is still open: recent transactions live in the -wal file
    let wal = db.with_file_name("library.db-wal");
    assert!(
        wal.exists() && std::fs::metadata(&wal).expect("wal").len() > 0,
        "the test needs data that is only in the WAL"
    );
    let dest = t.join("backups").join("copy.db");
    std::fs::create_dir_all(dest.parent().expect("parent")).expect("mkdir");
    lib.backup_to(&dest).expect("backup");
    let b = Library::open(&dest).expect("backup opens as a library");
    assert_eq!(b.clip_count().expect("count"), 2);
    assert!(row_named(&dest, "a.mp4").favorite);
    assert!(b.integrity_check().expect("check").is_ok());
    // refuses to overwrite
    assert!(lib.backup_to(&dest).is_err());
}

#[test]
fn reopening_after_an_abrupt_end_keeps_everything_that_was_committed() {
    let t = TestDir::new("reopen");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60)]);
    let db = t.join("data").join("library.db");
    {
        let mut lib = Library::open(&db).expect("open");
        let f = lib.add_folder(&root, true, None).expect("add");
        scan(&mut lib, f.id);
        lib.set_favorite(row_named(&db, "a.mp4").id, true)
            .expect("fav");
        // no close(): the connection is leaked, as if the process had ended here
        std::mem::forget(lib);
    }
    let lib = Library::open(&db).expect("reopen");
    assert_eq!(lib.clip_count().expect("count"), 1);
    assert!(row_named(&db, "a.mp4").favorite);
    assert!(lib.integrity_check().expect("check").is_ok());
}
