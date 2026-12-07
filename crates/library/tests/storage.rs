//! Storage: creation and reopening (LIB-01), folders (LIB-02), migrations, WAL concurrency, BUSY handling, user data, location rules.

mod common;

use common::{TestDir, good_mp4, set_age, write_aged};
use library::db::{MIGRATIONS, Migration, SCHEMA_V3, SCHEMA_V4, SCHEMA_V5};
use library::query::{ClipQuery, GameFilter, Reader};
use library::scanner::ScanOptions;
use library::{Library, LibraryError};
use media_core::budget::CancelToken;

fn scan(lib: &mut Library, id: i64) -> library::ScanReport {
    lib.scan_folder(
        id,
        &ScanOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .expect("scan")
}

fn latest_version() -> i64 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

fn sample_media(root: &std::path::Path) {
    for i in 0..5 {
        write_aged(&root.join(format!("c{i}.mp4")), &good_mp4(60 + i), 3600);
    }
}

#[test]
fn creates_reopens_and_keeps_everything() {
    let t = TestDir::new("st-reopen");
    let root = t.join("media");
    sample_media(&root);
    let db = t.join("data").join("library.db");
    let folder_uid;
    {
        let mut lib = Library::open(&db).expect("create");
        assert_eq!(lib.schema_version().expect("v"), latest_version());
        let f = lib.add_folder(&root, true, Some("My clips")).expect("add");
        folder_uid = f.uid.clone();
        scan(&mut lib, f.id);
        lib.close().expect("close");
    }
    assert!(
        !db.with_extension("db-wal").exists()
            || std::fs::metadata(db.with_extension("db-wal"))
                .expect("wal")
                .len()
                == 0,
        "WAL is truncated on close"
    );
    let lib = Library::open(&db).expect("reopen");
    assert_eq!(lib.schema_version().expect("v"), latest_version());
    let fs = lib.list_folders().expect("folders");
    assert_eq!(fs.len(), 1);
    assert_eq!(
        (
            fs[0].uid.as_str(),
            fs[0].display_name.as_str(),
            fs[0].clip_count
        ),
        (folder_uid.as_str(), "My clips", 5),
        "the folder id is stable"
    );
    assert_eq!(lib.clip_count().expect("count"), 5);
    assert_eq!(lib.integrity_check().expect("check"), Ok(()));
}

#[test]
fn folder_rules() {
    let t = TestDir::new("st-folders");
    let root = t.join("media");
    sample_media(&root);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    assert!(
        lib.add_folder(&t.join("nope"), true, None).is_err(),
        "missing folder"
    );
    assert!(
        lib.add_folder(&root.join("c0.mp4"), true, None).is_err(),
        "a file is not a folder"
    );
    let f = lib.add_folder(&root, true, None).expect("add");
    assert!(lib.add_folder(&root, false, None).is_err(), "twice");
    // case-insensitive duplicate (Windows file names)
    let upper = std::path::PathBuf::from(root.to_string_lossy().to_uppercase());
    if upper.exists() {
        assert!(
            lib.add_folder(&upper, true, None).is_err(),
            "same folder, different case"
        );
    }
    // the database must not live inside a library folder
    let inside = Library::open(&root.join("db").join("x.db")).expect("db in media dir");
    drop(inside);
    let mut lib2 = Library::open(&root.join("db").join("x.db")).expect("again");
    assert!(
        lib2.add_folder(&root, true, None).is_err(),
        "the library database lies inside this folder"
    );
    // removing a folder leaves its files
    scan(&mut lib, f.id);
    assert_eq!(lib.remove_folder(f.id).expect("remove"), 5);
    assert_eq!(
        std::fs::read_dir(&root)
            .expect("dir")
            .filter(|e| e
                .as_ref()
                .is_ok_and(|e| e.path().extension().is_some_and(|x| x == "mp4")))
            .count(),
        5
    );
    assert!(lib.remove_folder(f.id).is_err(), "unknown folder");
}

#[test]
fn a_network_path_is_not_an_acceptable_database_location() {
    let r = Library::open(std::path::Path::new(r"\\server\share\library.db"));
    assert!(
        matches!(r, Err(LibraryError::UnsafeLocation(_))),
        "{:?}",
        r.err()
    );
}

#[test]
fn migrations_upgrade_in_place_roll_back_on_failure_and_refuse_newer_files() {
    let t = TestDir::new("st-migr");
    let root = t.join("media");
    sample_media(&root);
    let db = t.join("data").join("library.db");
    // a later migration used only by this test (the real list ends at the newest schema of this build)
    let v3 = Migration {
        version: 90,
        sql: "ALTER TABLE folders ADD COLUMN note TEXT; UPDATE meta SET value = 'x' WHERE key = 'none';",
    };
    let v1_only = [MIGRATIONS[0]];
    common::seed_v1_database(&db, &root, 5, &[], &[]);
    // the real v1 -> v2 upgrade keeps the data and first saves a snapshot of the v1 database
    {
        let lib = Library::open(&db).expect("upgrade");
        assert_eq!(lib.schema_version().expect("v"), latest_version());
        assert_eq!(lib.clip_count().expect("count"), 5);
        lib.close().expect("close");
    }
    let snapshots: Vec<_> = std::fs::read_dir(t.join("data"))
        .expect("dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("library.db.bak-v1-"))
        .collect();
    assert_eq!(
        snapshots.len(),
        1,
        "one snapshot before the v1 -> v2 migration"
    );
    let three = [MIGRATIONS[0], MIGRATIONS[1], MIGRATIONS[2], v3];
    {
        let lib = Library::open_with(&db, &three).expect("upgrade to the made-up version");
        assert_eq!(lib.schema_version().expect("v"), 90);
        assert_eq!(lib.clip_count().expect("count"), 5);
        lib.close().expect("close");
    }
    // a failing migration changes nothing (its transaction rolls back together with the version bump)
    let bad = Migration {
        version: 91,
        sql: "CREATE TABLE half_done(x); INSERT INTO table_that_does_not_exist VALUES(1);",
    };
    let r = Library::open_with(&db, &[MIGRATIONS[0], MIGRATIONS[1], MIGRATIONS[2], v3, bad]);
    assert!(r.is_err());
    {
        let lib = Library::open_with(&db, &three).expect("still the made-up version");
        assert_eq!(lib.schema_version().expect("v"), 90);
        assert_eq!(lib.clip_count().expect("count"), 5);
        let n: i64 = rusqlite::Connection::open(&db)
            .expect("raw")
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'half_done'",
                [],
                |r| r.get(0),
            )
            .expect("q");
        assert_eq!(n, 0, "no half-applied migration");
        lib.close().expect("close");
    }
    // an older build must not touch a newer database
    match Library::open_with(&db, &v1_only) {
        Err(LibraryError::SchemaTooNew {
            found: 90,
            supported: 1,
        }) => {}
        other => panic!("expected SchemaTooNew, got {other:?}"),
    }
    // the production list ends with the newest schema (Task 023: version 5 added tags and collections) and still contains versions 3 and 4
    assert!(MIGRATIONS.last().is_some_and(|m| m.sql == SCHEMA_V5));
    assert!(MIGRATIONS.iter().any(|m| m.sql == SCHEMA_V4));
    assert!(MIGRATIONS.iter().any(|m| m.sql == SCHEMA_V3));
}

#[test]
fn readers_are_not_blocked_by_a_writer_and_see_only_committed_data() {
    let t = TestDir::new("st-wal");
    let root = t.join("media");
    sample_media(&root);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let reader = Reader::open(&db).expect("reader");
    // another connection holds an open write transaction with uncommitted changes
    let mut other = rusqlite::Connection::open(&db).expect("raw");
    let tx = other
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .expect("begin");
    tx.execute("DELETE FROM clips", [])
        .expect("delete (uncommitted)");
    let t0 = std::time::Instant::now();
    assert_eq!(
        reader.count(&ClipQuery::default()).expect("count"),
        5,
        "the reader sees the committed state"
    );
    assert!(
        t0.elapsed().as_millis() < 500,
        "the reader must not wait for the writer"
    );
    drop(tx); // rollback
}

#[test]
fn a_blocked_write_reports_busy_instead_of_hanging() {
    let t = TestDir::new("st-busy");
    let root = t.join("media");
    sample_media(&root);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let id = Reader::open(&db)
        .expect("r")
        .page(&ClipQuery::default(), 0, 1)
        .expect("page")[0]
        .id;
    let mut other = rusqlite::Connection::open(&db).expect("raw");
    let tx = other
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .expect("hold the write lock");
    let t0 = std::time::Instant::now();
    let r = lib.set_favorite(id, true);
    let waited = t0.elapsed();
    assert!(matches!(r, Err(LibraryError::Busy)), "{r:?}");
    assert!(
        waited.as_millis() >= 4000 && waited.as_secs() < 15,
        "bounded wait of the busy timeout: {waited:?}"
    );
    drop(tx);
    lib.set_favorite(id, true)
        .expect("works once the lock is released");
}

#[test]
fn user_data_survives_rescans_and_game_rules_hold() {
    let t = TestDir::new("st-user");
    let root = t.join("media");
    sample_media(&root);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let q = Reader::open(&db).expect("r");
    let rows = q.page(&ClipQuery::default(), 0, 100).expect("page");
    assert!(
        rows.iter().all(|r| r.game.is_none()),
        "no game information unless somebody provides it — nothing is guessed"
    );
    assert_eq!(
        q.count(&ClipQuery {
            game: GameFilter::NoGame,
            ..ClipQuery::default()
        })
        .expect("c"),
        5
    );
    // folder game applies to its clips; a clip's own game wins
    lib.set_folder_default_game(f.id, Some("Brickfall"))
        .expect("folder game");
    lib.set_clip_game(&[rows[0].id], Some("Skyforge"))
        .expect("clip game");
    lib.set_favorite(rows[1].id, true).expect("fav");
    let g = |game: GameFilter| {
        q.count(&ClipQuery {
            game,
            ..ClipQuery::default()
        })
        .expect("count")
    };
    assert_eq!(
        (
            g(GameFilter::Named("Brickfall".into())),
            g(GameFilter::Named("Skyforge".into())),
            g(GameFilter::NoGame)
        ),
        (4, 1, 0)
    );
    // a DIFFERENT film under the same path triggers a re-probe and is a new clip identity: the previous clip's user-assigned game does not
    // follow it (it falls back to the folder's game); the other clips keep their user data. (The old record is kept as orphaned user data.)
    let victim = std::path::PathBuf::from(&rows[0].path);
    write_aged(&victim, &good_mp4(777), 1800);
    let r = scan(&mut lib, f.id);
    assert_eq!(r.progress.changed, 1);
    let after = q.clip(rows[0].id).expect("clip").expect("row");
    assert_eq!(after.game.as_deref(), Some("Brickfall"));
    assert_eq!(lib.orphaned_user_data_count().expect("orphans"), 1);
    assert!(q.clip(rows[1].id).expect("clip").expect("row").favorite);
    // clearing the user's game falls back to the folder's
    lib.set_clip_game(&[rows[0].id], None).expect("clear");
    assert_eq!(
        q.clip(rows[0].id)
            .expect("clip")
            .expect("row")
            .game
            .as_deref(),
        Some("Brickfall")
    );
    // new clips in a folder with a default game inherit it
    write_aged(&root.join("later.mp4"), &good_mp4(90), 3600);
    scan(&mut lib, f.id);
    let later = q
        .page(
            &ClipQuery {
                search: "later".into(),
                ..ClipQuery::default()
            },
            0,
            10,
        )
        .expect("page");
    assert_eq!(later[0].game.as_deref(), Some("Brickfall"));
    set_age(&victim, 7200);
}
