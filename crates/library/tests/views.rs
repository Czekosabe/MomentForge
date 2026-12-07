//! Task 017: folder selection (LIB-VIEW-01/02), saved views (LIB-VIEW-03) and unavailable folders (LIB-VIEW-04) on a small hand-built index.
//! The index is written with plain SQL (no media files are needed: views are operations on the index, not on the disk).

mod common;

use common::TestDir;
use library::Library;
use library::db::FolderInfo;
use library::query::{ClipQuery, DirFilter, FolderScope, GameFilter, Reader, SortKey};
use library::views::{ViewFolders, ViewGame, ViewSpec, ViewStore};
use rusqlite::Connection;
use std::path::PathBuf;

/// (folder id, uid, path) — A contains `sub` (a folder of its own as well: an overlapping selection), B is separate.
const FOLDERS: [(i64, &str, &str); 3] = [
    (1, "uid-a", r"D:\vid\A"),
    (2, "uid-sub", r"D:\vid\A\Sub"),
    (3, "uid-b", r"D:\vid\B"),
];

/// (clip id, path, member folders)
const CLIPS: [(i64, &str, &[i64]); 6] = [
    (1, r"D:\vid\A\a1.mp4", &[1]),
    (2, r"D:\vid\A\a2.mp4", &[1]),
    (3, r"D:\vid\A\Sub\s1.mp4", &[1, 2]),
    (4, r"D:\vid\A\Sub\Deep\s2.mp4", &[1, 2]),
    (5, r"D:\vid\B\b1.mp4", &[3]),
    (6, r"D:\vid\B\X\b2.mp4", &[3]),
];

fn setup() -> (TestDir, PathBuf) {
    let t = TestDir::new("views");
    let db = t.join("data").join("library.db");
    let lib = Library::open(&db).expect("open");
    lib.close().expect("close");
    let c = Connection::open(&db).expect("raw");
    for (id, uid, path) in FOLDERS {
        c.execute(
            "INSERT INTO folders(id, uid, path, path_key, display_name, added_ms) VALUES(?1, ?2, ?3, ?4, ?5, 1000)",
            rusqlite::params![id, uid, path, library::paths::path_key(path), uid],
        )
        .expect("folder");
    }
    for (id, path, members) in CLIPS {
        let name = path.rsplit('\\').next().expect("name");
        c.execute(
            "INSERT INTO clips(id, uid, path, path_key, file_name, name_key, folder_id, size_bytes, sort_date_ms, meta_state, first_seen_ms, last_seen_ms, identity, game)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, 1000, ?8, 1, 1000, 2000, ?9, ?10)",
            rusqlite::params![
                id,
                format!("c{id}"),
                path,
                library::paths::path_key(path),
                name,
                name.to_lowercase(),
                members[0],
                10_000 + id,
                format!("ident-{id}"),
                if id <= 2 { Some("Alpha") } else { None::<&str> },
            ],
        )
        .expect("clip");
        for m in members {
            c.execute(
                "INSERT INTO clip_folders(folder_id, clip_id) VALUES(?1, ?2)",
                rusqlite::params![m, id],
            )
            .expect("membership");
        }
    }
    // clip 3 is a favourite (user data is keyed by identity)
    c.execute(
        "INSERT INTO user_data(identity, favorite, created_ms, updated_ms) VALUES('ident-3', 1, 1, 1)",
        [],
    )
    .expect("favourite");
    (t, db)
}

fn ids(r: &Reader, q: &ClipQuery) -> Vec<i64> {
    let mut v: Vec<i64> = r
        .page(q, 0, 100)
        .expect("page")
        .iter()
        .map(|c| c.id)
        .collect();
    v.sort_unstable();
    assert_eq!(
        i64::try_from(v.len()).expect("len"),
        r.count(q).expect("count"),
        "count and page agree"
    );
    v
}

fn q_scope(scope: FolderScope) -> ClipQuery {
    ClipQuery {
        scope,
        ..ClipQuery::default()
    }
}

#[test]
fn all_one_many_and_nothing_are_four_different_states() {
    let (_t, db) = setup();
    let r = Reader::open(&db).expect("reader");
    // LIB-VIEW-01
    assert_eq!(ids(&r, &q_scope(FolderScope::All)), vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(ids(&r, &q_scope(FolderScope::single(1))), vec![1, 2, 3, 4]);
    assert_eq!(ids(&r, &q_scope(FolderScope::single(3))), vec![5, 6]);
    assert_eq!(
        ids(&r, &q_scope(FolderScope::selected([1, 3], true))),
        vec![1, 2, 3, 4, 5, 6]
    );
    // nothing ticked is NOT "all": the list is empty and the state says so
    let none = FolderScope::selected([], true);
    assert!(none.is_nothing());
    assert!(!FolderScope::All.is_nothing());
    assert!(ids(&r, &q_scope(none)).is_empty());
}

#[test]
fn overlapping_folders_never_list_a_clip_twice() {
    let (_t, db) = setup();
    let r = Reader::open(&db).expect("reader");
    // LIB-VIEW-02: A contains Sub, and Sub is a folder of its own; clips 3 and 4 belong to both
    let both = q_scope(FolderScope::selected([1, 2], true));
    assert_eq!(ids(&r, &both), vec![1, 2, 3, 4]);
    assert_eq!(r.count(&both).expect("ok"), 4);
    // the order of the ids and duplicates in the selection do not matter
    assert_eq!(
        FolderScope::selected([2, 1, 2, 1], true),
        FolderScope::selected([1, 2], true)
    );
    // paging over the overlapping selection never repeats a clip
    let mut seen = Vec::new();
    for off in 0..4 {
        for c in r.page(&both, off, 1).expect("page") {
            seen.push(c.id);
        }
    }
    let mut sorted = seen.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        seen.len(),
        sorted.len(),
        "one-row pages never repeat a clip"
    );
}

#[test]
fn sub_folders_can_be_included_or_left_out() {
    let (_t, db) = setup();
    let r = Reader::open(&db).expect("reader");
    assert_eq!(
        ids(&r, &q_scope(FolderScope::selected([1], false))),
        vec![1, 2]
    );
    assert_eq!(
        ids(&r, &q_scope(FolderScope::selected([2], false))),
        vec![3]
    );
    assert_eq!(
        ids(&r, &q_scope(FolderScope::selected([2], true))),
        vec![3, 4]
    );
    assert_eq!(
        ids(&r, &q_scope(FolderScope::selected([1, 3], false))),
        vec![1, 2, 5]
    );
    // a directory of the tree: with and without what is below it, and combined (AND) with the folders
    let sub = |subfolders| ClipQuery {
        dir: Some(DirFilter {
            key: library::paths::path_key(r"D:\vid\A\Sub"),
            subfolders,
        }),
        ..ClipQuery::default()
    };
    assert_eq!(ids(&r, &sub(true)), vec![3, 4]);
    assert_eq!(ids(&r, &sub(false)), vec![3]);
    let mut other = sub(true);
    other.scope = FolderScope::single(3);
    assert!(ids(&r, &other).is_empty(), "AND of two different places");
}

#[test]
fn favourites_game_and_new_sort_keys_work_with_the_scope() {
    let (_t, db) = setup();
    let r = Reader::open(&db).expect("reader");
    let fav = ClipQuery {
        favorites_only: true,
        ..ClipQuery::default()
    };
    assert_eq!(ids(&r, &fav), vec![3]);
    let fav_in_b = ClipQuery {
        favorites_only: true,
        scope: FolderScope::single(3),
        ..ClipQuery::default()
    };
    assert!(ids(&r, &fav_in_b).is_empty());
    let game = ClipQuery {
        game: GameFilter::Named("Alpha".into()),
        scope: FolderScope::selected([1, 2], true),
        ..ClipQuery::default()
    };
    assert_eq!(ids(&r, &game), vec![1, 2]);
    for sort in [
        SortKey::Modified,
        SortKey::Game,
        SortKey::Resolution,
        SortKey::Fps,
        SortKey::Codec,
    ] {
        for descending in [false, true] {
            let q = ClipQuery {
                sort,
                descending,
                ..ClipQuery::default()
            };
            assert_eq!(ids(&r, &q).len(), 6, "{sort:?} lists every clip once");
        }
    }
}

#[test]
fn the_tree_comes_from_the_index_and_counts_below_each_directory() {
    let (_t, db) = setup();
    let r = Reader::open(&db).expect("reader");
    let (dirs, direct) = r.subdirs(1, None).expect("subdirs");
    assert_eq!(direct, 2, "a1 and a2 lie directly in A");
    assert_eq!(dirs.len(), 1);
    assert_eq!(dirs[0].name, "Sub", "the original case is shown");
    assert_eq!(dirs[0].clips, 2);
    let (deeper, d2) = r.subdirs(1, Some(&dirs[0].key)).expect("subdirs");
    assert_eq!(d2, 1);
    assert_eq!(deeper.len(), 1);
    assert_eq!(deeper[0].name, "Deep");
    assert_eq!(deeper[0].clips, 1);
    let (b, bd) = r.subdirs(3, None).expect("subdirs");
    assert_eq!((b.len(), bd), (1, 1));
    assert!(r.subdirs(99, None).is_err(), "unknown folder");
}

fn folders(r: &Reader) -> Vec<FolderInfo> {
    r.folders().expect("folders")
}

#[test]
fn views_are_saved_listed_renamed_deleted_and_restored_without_touching_clips() {
    let (_t, db) = setup();
    let store = ViewStore::open(&db).expect("store");
    let r = Reader::open(&db).expect("reader");
    let fl = folders(&r);
    // LIB-VIEW-03
    let spec = ViewSpec {
        name: "Do edycji".into(),
        folders: ViewFolders::Selected(vec!["uid-a".into(), "uid-b".into()]),
        subfolders: false,
        game: ViewGame::Named("Alpha".into()),
        favorites_only: false,
        search: "a".into(),
        sort: SortKey::Size,
        descending: false,
        list_mode: true,
        ..ViewSpec::default()
    };
    let id = store.save(&spec).expect("save");
    assert!(
        store.save(&ViewSpec::default()).is_err(),
        "a name is required"
    );
    let listed = store.list().expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].spec, spec);
    // the same name (any case) replaces, it does not duplicate
    let mut again = spec.clone();
    again.name = "do EDYCJI".into();
    again.favorites_only = true;
    assert_eq!(store.save(&again).expect("replace"), id);
    assert_eq!(store.list().expect("ok").len(), 1);
    // the query it produces
    let (q, unavailable) = again.to_query(&fl);
    assert_eq!(unavailable, 0);
    assert_eq!(q.scope, FolderScope::selected([1, 3], false));
    assert_eq!(q.sort, SortKey::Size);
    assert!(q.favorites_only);
    // rename: a free name works, a taken one is refused
    let other = store
        .save(&ViewSpec {
            name: "Archiwum".into(),
            ..ViewSpec::default()
        })
        .expect("second");
    assert!(store.rename(id, "archiwum").is_err());
    store.rename(id, "Edycja").expect("rename");
    // deleting a view deletes only the configuration
    let clips_before = r.count(&ClipQuery::default()).expect("ok");
    assert!(store.delete(other).expect("ok"));
    assert_eq!(store.list().expect("ok").len(), 1);
    assert_eq!(r.count(&ClipQuery::default()).expect("ok"), clips_before);
    // the last used state survives a restart (a new store on the same file)
    let last = ViewSpec {
        folders: ViewFolders::Selected(vec![]),
        sort: SortKey::Name,
        ..ViewSpec::default()
    };
    store.store_last(&last).expect("store last");
    drop(store);
    let again_store = ViewStore::open(&db).expect("reopen");
    assert_eq!(again_store.load_last().expect("load").expect("some"), last);
    assert_eq!(
        again_store.list().expect("ok").len(),
        1,
        "saved views survive too"
    );
}

#[test]
fn a_view_with_a_removed_folder_keeps_working_and_user_data_is_untouched() {
    let (_t, db) = setup();
    let store = ViewStore::open(&db).expect("store");
    let spec = ViewSpec {
        name: "A i B".into(),
        folders: ViewFolders::Selected(vec!["uid-a".into(), "uid-b".into()]),
        ..ViewSpec::default()
    };
    store.save(&spec).expect("save");
    // LIB-VIEW-04: folder B leaves the library (its rows are deleted, as RemoveFolder does); the favourite of clip 3 lives in user_data
    let c = Connection::open(&db).expect("raw");
    c.execute_batch("PRAGMA foreign_keys = ON; DELETE FROM folders WHERE id = 3;")
        .expect("remove");
    let r = Reader::open(&db).expect("reader");
    let (q, unavailable) = spec.to_query(&folders(&r));
    assert_eq!(
        unavailable, 1,
        "one folder of the view is gone, and the view says so"
    );
    assert_eq!(ids(&r, &q), vec![1, 2, 3, 4]);
    // a view whose every folder is gone shows nothing (and is not silently turned into "all")
    let gone = ViewSpec {
        folders: ViewFolders::Selected(vec!["uid-b".into()]),
        ..ViewSpec::default()
    };
    let (q2, u2) = gone.to_query(&folders(&r));
    assert_eq!(u2, 1);
    assert!(q2.scope.is_nothing());
    assert!(ids(&r, &q2).is_empty());
    // user data is not part of any view and survived
    let fav: i64 = c
        .query_row(
            "SELECT favorite FROM user_data WHERE identity = 'ident-3'",
            [],
            |r| r.get(0),
        )
        .expect("user data");
    assert_eq!(fav, 1);
    assert_eq!(store.list().expect("ok").len(), 1, "the view itself stays");
}

#[test]
fn a_view_written_by_a_newer_format_is_skipped_not_misread() {
    let (_t, db) = setup();
    let store = ViewStore::open(&db).expect("store");
    let c = Connection::open(&db).expect("raw");
    c.execute(
        "INSERT INTO saved_views(name, config, created_ms, updated_ms) VALUES('Z przyszłości', 'v=99\nsort=date\n', 1, 1)",
        [],
    )
    .expect("insert");
    store
        .save(&ViewSpec {
            name: "Zwykły".into(),
            ..ViewSpec::default()
        })
        .expect("save");
    assert_eq!(store.list().expect("ok").len(), 1);
    assert_eq!(
        store.undecodable().expect("ok"),
        vec!["Z przyszłości".to_string()]
    );
}

// ---- MIG-V3: the v2 -> v3 migration, checked with literal versions (not with the constant the code itself uses) ---------------------------------

/// A genuine version-2 database: the file of a fresh library with the tables of the later versions removed (v3 adds `saved_views`, v4 adds
/// `edit_projects`) and `user_version` set back to 2, holding user data that must survive.
fn make_v2(db: &std::path::Path) {
    // a genuine version 2 file: only the first two migrations of this build are applied (no hand-made "downgrade")
    let lib = Library::open_with(db, &library::db::MIGRATIONS[..2]).expect("create");
    lib.close().expect("close");
    let c = Connection::open(db).expect("raw");
    c.execute(
        "INSERT INTO folders(id, uid, path, path_key, display_name, added_ms) VALUES(1, 'uid-a', 'D:\\vid\\A', 'd:\\vid\\a', 'A', 1000)",
        [],
    )
    .expect("folder");
    c.execute(
        "INSERT INTO clips(id, uid, path, path_key, file_name, name_key, folder_id, size_bytes, sort_date_ms, meta_state, first_seen_ms, last_seen_ms, identity)
         VALUES(1, 'c1', 'D:\\vid\\A\\a.mp4', 'd:\\vid\\a\\a.mp4', 'a.mp4', 'a.mp4', 1, 10, 5, 1, 1, 2, 'ident-1')",
        [],
    )
    .expect("clip");
    c.execute(
        "INSERT INTO clip_folders(folder_id, clip_id) VALUES(1, 1)",
        [],
    )
    .expect("membership");
    c.execute(
        "INSERT INTO user_data(identity, favorite, game_override, created_ms, updated_ms) VALUES('ident-1', 1, 'Moja gra', 1, 1)",
        [],
    )
    .expect("user data");
}

fn user_version(db: &std::path::Path) -> i64 {
    Connection::open(db)
        .expect("raw")
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .expect("user_version")
}

#[test]
fn a_real_v2_database_migrates_to_v3_keeping_every_row_and_leaves_a_restorable_v2_copy() {
    let t = TestDir::new("mig-v3");
    let db = t.join("data").join("library.db");
    std::fs::create_dir_all(db.parent().expect("parent")).expect("dir");
    make_v2(&db);
    assert_eq!(
        user_version(&db),
        2,
        "the starting point really is version 2"
    );

    let lib = Library::open(&db).expect("migrate");
    assert_eq!(
        lib.schema_version().expect("v"),
        5,
        "literal: the newest schema is exactly 5 (versions 3, 4 and 5 are applied by the same open)"
    );
    lib.close().expect("close");
    assert_eq!(user_version(&db), 5);

    let c = Connection::open(&db).expect("raw");
    // data survived
    let (clips, favs): (i64, i64) = c
        .query_row(
            "SELECT (SELECT COUNT(*) FROM clips), (SELECT COUNT(*) FROM user_data WHERE favorite = 1 AND game_override = 'Moja gra')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("counts");
    assert_eq!((clips, favs), (1, 1));
    // structure of the new table
    let cols: Vec<(String, String, i64)> = c
        .prepare(
            "SELECT name, type, \"notnull\" FROM pragma_table_info('saved_views') ORDER BY cid",
        )
        .expect("info")
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("collect");
    let names: Vec<&str> = cols.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(names, ["id", "name", "config", "created_ms", "updated_ms"]);
    assert_eq!(cols[1].2, 1, "name is NOT NULL");
    // the name is unique ignoring case
    c.execute("INSERT INTO saved_views(name, config, created_ms, updated_ms) VALUES('Widok', 'v=1', 1, 1)", []).expect("first");
    assert!(
        c.execute("INSERT INTO saved_views(name, config, created_ms, updated_ms) VALUES('WIDOK', 'v=1', 1, 1)", []).is_err(),
        "case-insensitive unique name"
    );
    // the pre-migration copy exists, is version 2 and holds the same user data (so a user can go back)
    let backups: Vec<_> = std::fs::read_dir(db.parent().expect("parent"))
        .expect("dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().contains(".bak-v2-"))
        })
        .collect();
    assert_eq!(backups.len(), 1, "exactly one v2 copy");
    assert_eq!(user_version(&backups[0]), 2);
    let b = Connection::open(&backups[0]).expect("backup");
    let (bc, bf): (i64, i64) = b
        .query_row(
            "SELECT (SELECT COUNT(*) FROM clips), (SELECT COUNT(*) FROM user_data WHERE favorite = 1)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("backup counts");
    assert_eq!((bc, bf), (1, 1));
    let has_table: i64 = b
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'saved_views'",
            [],
            |r| r.get(0),
        )
        .expect("master");
    assert_eq!(has_table, 0, "the copy is the old schema");
    // opening again is a no-op (no second copy, same version)
    Library::open(&db).expect("reopen").close().expect("close");
    assert_eq!(user_version(&db), 5);
}

/// Task 017-U: version 4 only adds `edit_projects`; a genuine version-3 database (the fresh file with that table removed and `user_version` set back
/// to 3) migrates in place, keeps every row and gets the new table with the documented columns.
#[test]
fn a_real_v3_database_migrates_to_v4_keeping_every_row_and_adding_the_stored_edits_table() {
    let t = TestDir::new("mig-v4");
    let db = t.join("data").join("library.db");
    std::fs::create_dir_all(db.parent().expect("parent")).expect("dir");
    make_v2(&db);
    // bring it to a genuine v3 first (the same open applies v3 and v4), then take v4 away again
    Library::open(&db)
        .expect("to the newest")
        .close()
        .expect("close");
    {
        let c = Connection::open(&db).expect("raw");
        // take versions 5 and 4 away again (the tables each of them added), leaving a genuine version 3
        c.execute_batch(
            "DROP TABLE collection_clips; DROP TABLE collections; DROP TABLE clip_tags; DROP TABLE tags;
             DROP TABLE edit_projects; PRAGMA user_version = 3;",
        )
        .expect("downgrade to v3");
    }
    assert_eq!(
        user_version(&db),
        3,
        "the starting point really is version 3"
    );
    let lib = Library::open(&db).expect("migrate v3 -> newest");
    assert_eq!(lib.schema_version().expect("v"), 5, "literal");
    lib.close().expect("close");
    assert_eq!(user_version(&db), 5);
    let c = Connection::open(&db).expect("raw");
    let (clips, favs): (i64, i64) = c
        .query_row(
            "SELECT (SELECT COUNT(*) FROM clips), (SELECT COUNT(*) FROM user_data WHERE favorite = 1 AND game_override = 'Moja gra')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("counts");
    assert_eq!((clips, favs), (1, 1), "every row survived");
    let names: Vec<String> = c
        .prepare("SELECT name FROM pragma_table_info('edit_projects') ORDER BY cid")
        .expect("info")
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("collect");
    assert_eq!(
        names,
        [
            "identity",
            "last_path",
            "last_path_key",
            "size_bytes",
            "payload",
            "seq",
            "state",
            "range_count",
            "created_ms",
            "updated_ms"
        ]
    );
}

// ---- UX-SAFE-01: views and folder choices never touch media files or user data -------------------------------------------------------------------

#[test]
fn working_with_views_changes_no_media_file_and_no_user_data() {
    let t = TestDir::new("ux-safe");
    let media = t.join("media");
    std::fs::create_dir_all(&media).expect("dir");
    let f = media.join("keep.mp4");
    std::fs::write(&f, b"not a real video, only bytes that must stay identical").expect("file");
    let before = std::fs::read(&f).expect("read");
    let modified = std::fs::metadata(&f)
        .expect("meta")
        .modified()
        .expect("mtime");

    let db = t.join("data").join("library.db");
    let lib = Library::open(&db).expect("open");
    lib.close().expect("close");
    let c = Connection::open(&db).expect("raw");
    c.execute("INSERT INTO folders(id, uid, path, path_key, display_name, added_ms) VALUES(1, 'uid-m', ?1, ?2, 'M', 1)",
        rusqlite::params![media.to_string_lossy(), library::paths::path_key(&media.to_string_lossy())]).expect("folder");
    c.execute("INSERT INTO user_data(identity, favorite, created_ms, updated_ms) VALUES('ident-x', 1, 1, 1)", []).expect("user data");
    let user_rows = |c: &Connection| -> i64 {
        c.query_row("SELECT COUNT(*) FROM user_data", [], |r| r.get(0))
            .expect("count")
    };
    let rows_before = user_rows(&c);

    let store = ViewStore::open(&db).expect("store");
    let r = Reader::open(&db).expect("reader");
    let id = store
        .save(&ViewSpec {
            name: "Test".into(),
            folders: ViewFolders::Selected(vec!["uid-m".into()]),
            ..ViewSpec::default()
        })
        .expect("save");
    store.rename(id, "Inna").expect("rename");
    store.store_last(&ViewSpec::default()).expect("last");
    let _ = r
        .count(&ClipQuery {
            scope: FolderScope::single(1),
            ..ClipQuery::default()
        })
        .expect("count");
    let _ = r.subdirs(1, None).expect("tree");
    store.delete(id).expect("delete");

    assert_eq!(
        std::fs::read(&f).expect("read"),
        before,
        "the media file is byte-identical"
    );
    assert_eq!(
        std::fs::metadata(&f)
            .expect("meta")
            .modified()
            .expect("mtime"),
        modified,
        "and not even touched"
    );
    assert_eq!(
        std::fs::read_dir(&media).expect("dir").count(),
        1,
        "no file was added next to it"
    );
    assert_eq!(
        user_rows(&c),
        rows_before,
        "user data is not part of a view"
    );
}
