//! Task 023: tags, manual collections, notes, smart-collection rules, grouping and the schema 4 → 5 migration (ORG-MIG-01, ORG-ID-01, ORG-SAFE-01,
//! TAG-01, TAG-BATCH-01, NOTE-01, COL-MANUAL-01, COL-SMART-01, FILTER-LOGIC-01, FILTER-NEG-01, GROUP-01).
//!
//! Databases and media are created below the cargo tmp dir; nothing here touches a real library.

mod common;

use common::{TestDir, good_mp4, write_aged};
use library::db::{MIGRATIONS, Migration};
use library::organize::{MAX_BULK, clean_name};
use library::query::{ClipQuery, ClipRow, GroupBy, Reader, RuleFilter};
use library::rules::{
    CmpOp, Cond, DateProp, DateSpec, NumProp, PresentProp, Rule, RuleEnv, TagMode, TextOp, TextProp,
};
use library::scanner::ScanOptions;
use library::views::{ViewSpec, ViewStore};
use library::{ClipState, Library, LibraryError};
use media_core::budget::CancelToken;
use rusqlite::{Connection, params};
use std::path::Path;

const ENV: RuleEnv = RuleEnv {
    now_ms: 1_800_000_000_000,
    utc_offset_min: 60,
};

fn scan(lib: &mut Library, id: i64) -> library::ScanReport {
    lib.scan_folder(
        id,
        &ScanOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .expect("scan")
}

fn all(db: &Path, q: &ClipQuery) -> Vec<ClipRow> {
    Reader::open(db)
        .expect("reader")
        .page(q, 0, 1000)
        .expect("page")
}

fn names(db: &Path, q: &ClipQuery) -> Vec<String> {
    let mut v: Vec<String> = all(db, q).into_iter().map(|r| r.file_name).collect();
    v.sort();
    v
}

fn query_with(rule: &Rule) -> ClipQuery {
    ClipQuery {
        rule: RuleFilter::Active(rule.compile(&ENV).expect("compile")),
        ..ClipQuery::default()
    }
}

fn row_named(db: &Path, name: &str) -> ClipRow {
    all(db, &ClipQuery::default())
        .into_iter()
        .find(|r| r.file_name == name && r.state == ClipState::Available)
        .unwrap_or_else(|| panic!("no clip {name}"))
}

fn media(root: &Path, names: &[(&str, u32)]) {
    for (n, frames) in names {
        write_aged(&root.join(n), &good_mp4(*frames), 3600);
    }
}

/// A library of hand-written rows (no media files) whose properties are known exactly.
struct Fixture {
    _t: TestDir,
    db: std::path::PathBuf,
    lib: Library,
    ids: Vec<(String, i64)>,
}

#[allow(clippy::type_complexity)]
const CLIPS: &[(&str, i64, Option<i64>, Option<&str>, Option<i64>, i64)] = &[
    // name, size bytes, duration ms, game, recorded ms, modified ms
    (
        "a.mp4",
        50_000_000,
        Some(30_000),
        Some("Delta Force"),
        Some(1_799_900_000_000),
        1_799_900_000_000,
    ),
    (
        "b.mp4",
        150_000_000,
        Some(60_000),
        Some("Delta Force"),
        None,
        1_799_000_000_000,
    ),
    (
        "c.mp4",
        90_000_000,
        Some(0),
        Some("ŁÓDŹ Arena"),
        Some(1_700_000_000_000),
        1_700_000_000_000,
    ),
    ("d.mp4", 10_000_000, None, None, None, 1_600_000_000_000),
    (
        "e.mp4",
        100_000_000,
        Some(10_000),
        Some("delta force"),
        Some(1_799_990_000_000),
        1_799_990_000_000,
    ),
];

impl Fixture {
    fn new(name: &str) -> Self {
        let t = TestDir::new(name);
        let db = t.join("data").join("library.db");
        let mut lib = Library::open(&db).expect("open");
        let root = t.join("media");
        std::fs::create_dir_all(&root).expect("mkdir");
        let f = lib.add_folder(&root, true, None).expect("add");
        let conn = Connection::open(&db).expect("raw");
        let mut ids = Vec::new();
        for (i, (n, size, dur, game, rec, modified)) in CLIPS.iter().enumerate() {
            let path = format!("{}\\{n}", root.display());
            conn.execute(
                "INSERT INTO clips(uid, path, path_key, file_name, name_key, folder_id, size_bytes, modified_ms, recorded_ms, sort_date_ms, duration_ms,
                   width, height, fps_milli, container, video_codec, game, availability, first_seen_ms, last_seen_ms, identity)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,'mp4','h264',?15,1,?16,?16,?17)",
                params![
                    format!("u{i}"),
                    path,
                    path.to_lowercase(),
                    n,
                    n.to_lowercase(),
                    f.id,
                    size,
                    modified,
                    rec,
                    rec.unwrap_or(*modified),
                    dur,
                    dur.map(|_| 1920),
                    dur.map(|_| 1080),
                    dur.map(|_| 60_000),
                    game,
                    modified,
                    format!("fp2-{i}-test")
                ],
            )
            .expect("insert clip");
            let id = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO clip_folders(folder_id, clip_id) VALUES(?1, ?2)",
                params![f.id, id],
            )
            .expect("member");
            ids.push(((*n).to_string(), id));
        }
        Self {
            _t: t,
            db,
            lib,
            ids,
        }
    }
    fn id(&self, n: &str) -> i64 {
        self.ids.iter().find(|(x, _)| x == n).expect("clip").1
    }
    fn found(&self, rule: &Rule) -> Vec<String> {
        names(&self.db, &query_with(rule))
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_string()).collect()
}

fn game_is(g: &str) -> Rule {
    Rule::Cond(Cond::Text(TextProp::Game, TextOp::Is, g.into()))
}

// ---- ORG-MIG-01 -----------------------------------------------------------------------------------------------------------------------------

#[test]
fn a_real_version_4_database_migrates_to_5_without_losing_anything() {
    let t = TestDir::new("org-mig4");
    let db = t.join("data").join("library.db");
    // a database exactly as the previous build wrote it: the first four migrations only
    let v4: &[Migration] = &MIGRATIONS[..4];
    assert_eq!(v4.last().map(|m| m.version), Some(4));
    {
        let mut lib = Library::open_with(&db, v4).expect("v4 open");
        assert_eq!(lib.schema_version().expect("v"), 4);
        // the previous build's tables only: rows are written directly (the CURRENT scanner already prepares statements on the v5 tables)
        let root = t.join("media");
        std::fs::create_dir_all(&root).expect("mkdir");
        let f = lib.add_folder(&root, true, None).expect("add");
        let c = Connection::open(&db).expect("raw");
        for (i, n) in ["a.mp4", "b.mp4"].iter().enumerate() {
            let path = format!("{}/{n}", root.display());
            c.execute(
                "INSERT INTO clips(uid, path, path_key, file_name, name_key, folder_id, size_bytes, sort_date_ms, availability, first_seen_ms, last_seen_ms, identity)
                 VALUES(?1,?2,?3,?4,?4,?5,1000,1,1,1,1,?6)",
                params![format!("u{i}"), path, path.to_lowercase(), n, f.id, format!("fp2-{i}-v4")],
            )
            .expect("clip");
            c.execute(
                "INSERT INTO clip_folders(folder_id, clip_id) VALUES(?1, last_insert_rowid())",
                [f.id],
            )
            .expect("member");
        }
        drop(c);
        let a = row_named(&db, "a.mp4");
        lib.set_favorite(a.id, true).expect("fav");
        lib.set_clip_game(&[a.id], Some("Skyforge")).expect("game");
        let c = Connection::open(&db).expect("raw");
        c.execute(
            "UPDATE user_data SET note = 'legacy note' WHERE identity = ?1",
            [&a.identity],
        )
        .expect("note");
        c.execute(
            "INSERT INTO edit_projects(identity, last_path, last_path_key, size_bytes, payload, seq, state, range_count, created_ms, updated_ms)
             VALUES(?1, 'p', 'p', 1, 'payload', 1, 0, 2, 1, 1)",
            [&a.identity],
        )
        .expect("edit project");
        c.execute(
            "INSERT INTO saved_views(name, config, created_ms, updated_ms) VALUES('Old view', 'v=1\nfolders=all\nfavorites=1\nsort=date\ndesc=1\nlist=0\n', 1, 1)",
            [],
        )
        .expect("view");
        let tables: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('tags','clip_tags','collections','collection_clips')",
                [],
                |r| r.get(0),
            )
            .expect("q");
        assert_eq!(tables, 0, "the v4 database has none of the new tables");
    }
    let lib = Library::open(&db).expect("migrate to 5");
    assert_eq!(lib.schema_version().expect("v"), 5);
    assert!(lib.integrity_check().expect("check").is_ok());
    // a consistent snapshot of the v4 file was taken first
    let snap = std::fs::read_dir(t.join("data"))
        .expect("dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().contains(".bak-v4-"))
        })
        .expect("pre-migration snapshot");
    let sc = Connection::open(&snap).expect("snapshot opens");
    let v: i64 = sc
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .expect("v");
    assert_eq!(v, 4);
    // everything the user had is still there
    let a = row_named(&db, "a.mp4");
    assert!(a.favorite);
    assert_eq!(a.game.as_deref(), Some("Skyforge"));
    assert!(a.has_note);
    let r = Reader::open(&db).expect("reader");
    assert_eq!(
        r.note(&a.identity).expect("note").as_deref(),
        Some("legacy note")
    );
    let c = Connection::open(&db).expect("raw");
    let (p, v): (i64, i64) = c
        .query_row(
            "SELECT (SELECT COUNT(*) FROM edit_projects), (SELECT COUNT(*) FROM saved_views)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("q");
    assert_eq!((p, v), (1, 1));
    // the old view is still a version 1 view that an old build can read, and now also decodes here
    let store = ViewStore::open(&db).expect("views");
    let views = store.list().expect("list");
    assert_eq!(views.len(), 1);
    assert!(views[0].spec.favorites_only);
    assert!(!views[0].spec.smart && views[0].spec.rule.is_none());
    assert!(
        views[0].spec.encode().starts_with("v=1\n"),
        "an unchanged view stays format 1"
    );
}

#[test]
fn a_database_from_a_newer_build_is_refused_untouched() {
    let t = TestDir::new("org-newer");
    let db = t.join("data").join("library.db");
    drop(Library::open(&db).expect("open"));
    let c = Connection::open(&db).expect("raw");
    c.execute_batch("PRAGMA user_version = 99").expect("bump");
    drop(c);
    match Library::open(&db) {
        Err(LibraryError::SchemaTooNew {
            found: 99,
            supported: 5,
        }) => {}
        other => panic!("expected SchemaTooNew, got {other:?}"),
    }
    let c = Connection::open(&db).expect("raw");
    let v: i64 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .expect("v");
    assert_eq!(v, 99, "the file was not touched");
}

#[test]
fn an_interrupted_version_5_migration_changes_nothing_and_the_next_open_completes_it() {
    let t = TestDir::new("org-crash5");
    let db = t.join("data").join("library.db");
    drop(Library::open_with(&db, &MIGRATIONS[..4]).expect("v4"));
    {
        let c = Connection::open(&db).expect("raw");
        // a process killed after executing the v5 statements and before COMMIT
        c.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE tags(id INTEGER PRIMARY KEY, name TEXT NOT NULL, name_key TEXT NOT NULL UNIQUE, created_ms INTEGER NOT NULL);
             CREATE TABLE clip_tags(identity TEXT NOT NULL, tag_id INTEGER NOT NULL, added_ms INTEGER NOT NULL);",
        )
        .expect("partial");
    }
    let c = Connection::open(&db).expect("raw");
    let n: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'tags'",
            [],
            |r| r.get(0),
        )
        .expect("q");
    assert_eq!(n, 0, "the uncommitted statements were rolled back");
    drop(c);
    let lib = Library::open(&db).expect("completes");
    assert_eq!(lib.schema_version().expect("v"), 5);
    assert!(lib.integrity_check().expect("check").is_ok());
}

// ---- TAG-01 / names -------------------------------------------------------------------------------------------------------------------------

#[test]
fn tag_names_follow_the_documented_semantics() {
    let mut f = Fixture::new("org-tagnames");
    let clutch = f.lib.get_or_create_tag("  Clutch  ").expect("create");
    assert_eq!(clutch.name, "Clutch");
    // same tag by case, spaces and Unicode folding
    assert_eq!(
        f.lib.get_or_create_tag("clutch").expect("again").id,
        clutch.id
    );
    let lodz = f.lib.get_or_create_tag("Łódź  akcje").expect("unicode");
    assert_eq!(
        f.lib.get_or_create_tag("łÓDŹ AKCJE").expect("fold").id,
        lodz.id
    );
    assert!(f.lib.get_or_create_tag("🔥 Najlepsze").is_ok());
    assert!(f.lib.get_or_create_tag("   ").is_err());
    assert!(f.lib.get_or_create_tag(&"x".repeat(61)).is_err());
    // renaming: case-only change is fine, a clash is refused, an unknown id is refused
    f.lib.rename_tag(clutch.id, "CLUTCH").expect("case only");
    let funny = f.lib.get_or_create_tag("Funny").expect("funny");
    assert!(matches!(
        f.lib.rename_tag(funny.id, "clutch"),
        Err(LibraryError::Invalid(_))
    ));
    assert!(f.lib.rename_tag(9999, "x").is_err());
    let tags = Reader::open(&f.db).expect("r").tags().expect("tags");
    assert!(tags.iter().any(|t| t.name == "CLUTCH"));
    assert!(clean_name("a\u{0}b").is_err());
}

#[test]
fn tags_attach_to_exactly_the_clips_given_and_detach_again() {
    let mut f = Fixture::new("org-tagbatch");
    let t = f.lib.get_or_create_tag("Highlight").expect("tag");
    let (a, b) = (f.id("a.mp4"), f.id("b.mp4"));
    assert_eq!(
        f.lib
            .assign_tag(&[a, b, 424_242], t.id, true)
            .expect("assign"),
        2
    );
    assert_eq!(
        f.lib.assign_tag(&[a], t.id, true).expect("again"),
        0,
        "already assigned"
    );
    let q = ClipQuery {
        tag: Some(t.id),
        ..ClipQuery::default()
    };
    assert_eq!(names(&f.db, &q), s(&["a.mp4", "b.mp4"]));
    // the 3 other clips are untouched, even though they match the same "all clips" view
    assert_eq!(all(&f.db, &ClipQuery::default()).len(), 5);
    assert_eq!(f.lib.assign_tag(&[b], t.id, false).expect("detach"), 1);
    assert_eq!(names(&f.db, &q), s(&["a.mp4"]));
    let r = Reader::open(&f.db).expect("r");
    let ident = row_named_fixture(&f, "a.mp4").identity;
    let of = r
        .tags_of(&[ident.as_str(), "no-such-identity"])
        .expect("tags_of");
    assert_eq!(of.get(&ident).map(Vec::len), Some(1));
    assert!(!of.contains_key("no-such-identity"));
    assert_eq!(r.tags().expect("tags")[0].clips, 1);
    // an unknown tag and an oversized batch are refused, nothing is half-applied
    assert!(f.lib.assign_tag(&[a], 777, true).is_err());
    let too_many: Vec<i64> = (0..=i64::try_from(MAX_BULK).expect("n")).collect();
    assert!(f.lib.assign_tag(&too_many, t.id, true).is_err());
}

fn row_named_fixture(f: &Fixture, n: &str) -> ClipRow {
    row_named(&f.db, n)
}

#[test]
fn deleting_a_tag_removes_only_its_assignments() {
    let mut f = Fixture::new("org-tagdel");
    let t = f.lib.get_or_create_tag("Ace").expect("tag");
    let a = f.id("a.mp4");
    f.lib.assign_tag(&[a], t.id, true).expect("assign");
    f.lib.set_favorite(a, true).expect("fav");
    f.lib.set_note(a, "keep me").expect("note");
    assert_eq!(f.lib.delete_tag(t.id).expect("delete"), 1);
    let r = Reader::open(&f.db).expect("r");
    assert!(r.tags().expect("tags").is_empty());
    let row = row_named(&f.db, "a.mp4");
    assert!(row.favorite && row.has_note, "favourite and note survive");
    assert_eq!(
        all(&f.db, &ClipQuery::default()).len(),
        5,
        "no clip was removed"
    );
    let c = Connection::open(&f.db).expect("raw");
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM clip_tags", [], |r| r.get(0))
        .expect("q");
    assert_eq!(n, 0);
}

// ---- COL-MANUAL-01 / ORG-SAFE-01 ------------------------------------------------------------------------------------------------------------

#[test]
fn manual_collections_hold_references_and_deleting_one_removes_no_recording() {
    let mut f = Fixture::new("org-col");
    let c1 = f.lib.create_collection("Best of").expect("c1");
    let c2 = f.lib.create_collection("Do montażu").expect("c2");
    assert!(matches!(
        f.lib.create_collection("BEST OF"),
        Err(LibraryError::Invalid(_))
    ));
    let (a, b, d) = (f.id("a.mp4"), f.id("b.mp4"), f.id("d.mp4"));
    assert_eq!(
        f.lib.collection_members(c1.id, &[a, b], true).expect("add"),
        2
    );
    assert_eq!(
        f.lib.collection_members(c2.id, &[b, d], true).expect("add"),
        2
    );
    // one clip, several collections
    let r = Reader::open(&f.db).expect("r");
    let ident_b = row_named(&f.db, "b.mp4").identity;
    assert_eq!(r.collections_of(&ident_b).expect("of").len(), 2);
    let q1 = ClipQuery {
        collection: Some(c1.id),
        ..ClipQuery::default()
    };
    assert_eq!(names(&f.db, &q1), s(&["a.mp4", "b.mp4"]));
    // removing a clip from a collection changes only the membership
    assert_eq!(
        f.lib
            .collection_members(c1.id, &[a], false)
            .expect("remove"),
        1
    );
    assert_eq!(names(&f.db, &q1), s(&["b.mp4"]));
    assert_eq!(all(&f.db, &ClipQuery::default()).len(), 5);
    // tag, favourite and note of a member survive the deletion of the collection
    let tag = f.lib.get_or_create_tag("Funny").expect("tag");
    f.lib.assign_tag(&[b], tag.id, true).expect("assign");
    f.lib.set_note(b, "note of b").expect("note");
    assert_eq!(f.lib.delete_collection(c1.id).expect("delete"), 1);
    let q = ClipQuery {
        tag: Some(tag.id),
        ..ClipQuery::default()
    };
    assert_eq!(names(&f.db, &q), s(&["b.mp4"]));
    assert!(row_named(&f.db, "b.mp4").has_note);
    assert_eq!(all(&f.db, &ClipQuery::default()).len(), 5);
    assert_eq!(
        Reader::open(&f.db)
            .expect("r")
            .collections()
            .expect("c")
            .len(),
        1
    );
    // the collection that is left still has its two members
    let q2 = ClipQuery {
        collection: Some(c2.id),
        ..ClipQuery::default()
    };
    assert_eq!(names(&f.db, &q2), s(&["b.mp4", "d.mp4"]));
    f.lib.rename_collection(c2.id, "Montaż").expect("rename");
    assert!(f.lib.rename_collection(c2.id, "   ").is_err());
}

// ---- NOTE-01 --------------------------------------------------------------------------------------------------------------------------------

#[test]
fn notes_persist_clear_and_are_searched_only_when_asked() {
    let mut f = Fixture::new("org-note");
    let a = f.id("a.mp4");
    f.lib
        .set_note(a, "  Świetny clutch na B\r\nkoniec ")
        .expect("note");
    drop(f.lib);
    // restart: a new connection sees the same note
    let lib = Library::open(&f.db).expect("reopen");
    let ident = row_named(&f.db, "a.mp4").identity;
    assert_eq!(
        Reader::open(&f.db)
            .expect("r")
            .note(&ident)
            .expect("n")
            .as_deref(),
        Some("Świetny clutch na B\nkoniec")
    );
    // file-name search does not look at notes by default; the notes scope is explicit; matching ignores case in any language
    let by_name = ClipQuery {
        search: "ŚWIETNY".into(),
        ..ClipQuery::default()
    };
    assert!(names(&f.db, &by_name).is_empty());
    let with_notes = ClipQuery {
        search: "ŚWIETNY".into(),
        search_notes: true,
        ..ClipQuery::default()
    };
    assert_eq!(names(&f.db, &with_notes), s(&["a.mp4"]));
    // the file name still matches when the notes scope is on
    let both = ClipQuery {
        search: "a.mp4".into(),
        search_notes: true,
        ..ClipQuery::default()
    };
    assert_eq!(names(&f.db, &both), s(&["a.mp4"]));
    let mut lib = lib;
    lib.set_note(a, "   ").expect("clear");
    assert!(!row_named(&f.db, "a.mp4").has_note);
    assert!(names(&f.db, &with_notes).is_empty());
    assert!(lib.set_note(a, &"x".repeat(4001)).is_err());
}

#[test]
fn bulk_favourites_apply_to_exactly_the_given_clips() {
    let mut f = Fixture::new("org-fav");
    let (a, c) = (f.id("a.mp4"), f.id("c.mp4"));
    f.lib.set_favorites(&[a, c], true).expect("fav");
    let q = ClipQuery {
        favorites_only: true,
        ..ClipQuery::default()
    };
    assert_eq!(names(&f.db, &q), s(&["a.mp4", "c.mp4"]));
    f.lib.set_favorites(&[a], false).expect("unfav");
    assert_eq!(names(&f.db, &q), s(&["c.mp4"]));
}

#[test]
fn bulk_favourites_report_the_rows_that_really_changed() {
    let mut f = Fixture::new("org-fav-count");
    let (a, b) = (f.id("a.mp4"), f.id("b.mp4"));
    // one unknown id, one clip changed, one repeated id (already changed by then)
    assert_eq!(f.lib.set_favorites(&[a, 999_999, a], true).expect("fav"), 1);
    assert_eq!(f.lib.set_favorites(&[a, b], true).expect("fav"), 1);
    assert_eq!(f.lib.set_favorites(&[a, b], true).expect("fav"), 0);
    assert_eq!(
        f.lib.set_favorites(&[a, b, 999_999], false).expect("fav"),
        2
    );
}

// ---- ORG-ID-01 ------------------------------------------------------------------------------------------------------------------------------

#[test]
fn organisation_follows_the_identity_through_rename_removed_folder_and_offline() {
    let t = TestDir::new("org-identity");
    let root = t.join("media");
    media(&root, &[("a.mp4", 60), ("b.mp4", 90), ("c.mp4", 120)]);
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    let f = lib.add_folder(&root, true, None).expect("add");
    scan(&mut lib, f.id);
    let a = row_named(&db, "a.mp4");
    let tag = lib.get_or_create_tag("Clutch").expect("tag");
    let col = lib.create_collection("Best").expect("col");
    lib.assign_tag(&[a.id], tag.id, true).expect("assign");
    lib.collection_members(col.id, &[a.id], true)
        .expect("member");
    lib.set_note(a.id, "kept").expect("note");

    // the recording is renamed on disk: same content, other path
    std::fs::rename(root.join("a.mp4"), root.join("renamed.mp4")).expect("rename");
    scan(&mut lib, f.id);
    let moved = row_named(&db, "renamed.mp4");
    assert_eq!(moved.identity, a.identity);
    // (the old path stays in the index as a missing row until the folder is rescanned away; only available clips are listed here)
    let q = ClipQuery {
        tag: Some(tag.id),
        only_available: true,
        ..ClipQuery::default()
    };
    assert_eq!(names(&db, &q), s(&["renamed.mp4"]));
    assert!(moved.has_note);

    // the folder leaves the library: rows go, organisation stays (orphans are only counted, never deleted)
    let before = std::fs::metadata(root.join("renamed.mp4"))
        .expect("md")
        .len();
    lib.remove_folder(f.id).expect("remove");
    assert_eq!(lib.clip_count().expect("n"), 0);
    assert_eq!(lib.orphaned_organization_count().expect("o"), (1, 1));
    let r = Reader::open(&db).expect("r");
    assert_eq!(r.tags().expect("t")[0].name, "Clutch");
    assert_eq!(
        r.tags().expect("t")[0].clips,
        0,
        "no clip in the index carries it right now"
    );
    // the same folder is added again: the tag, the membership and the note find their clip
    let f2 = lib.add_folder(&root, true, None).expect("re-add");
    scan(&mut lib, f2.id);
    assert_eq!(names(&db, &q), s(&["renamed.mp4"]));
    let qc = ClipQuery {
        collection: Some(col.id),
        only_available: true,
        ..ClipQuery::default()
    };
    assert_eq!(names(&db, &qc), s(&["renamed.mp4"]));
    assert!(row_named(&db, "renamed.mp4").has_note);
    assert_eq!(lib.orphaned_organization_count().expect("o"), (0, 0));
    assert_eq!(
        std::fs::metadata(root.join("renamed.mp4"))
            .expect("md")
            .len(),
        before,
        "the recording itself was never touched"
    );
    // a DIFFERENT file with the same name does not inherit anything
    write_aged(&root.join("other.mp4"), &good_mp4(200), 3600);
    scan(&mut lib, f2.id);
    let o = row_named(&db, "other.mp4");
    assert_ne!(o.identity, a.identity);
    assert!(!o.has_note);
    assert_eq!(names(&db, &q), s(&["renamed.mp4"]));
}

#[test]
fn tags_follow_a_legacy_identity_to_its_fingerprint_like_other_user_data() {
    let t = TestDir::new("org-rekey");
    let root = t.join("media");
    media(&root, &[("clip0.mp4", 60), ("clip1.mp4", 90)]);
    let db = t.join("data").join("library.db");
    common::seed_v1_database(&db, &root, 2, &[], &[]);
    let mut lib = Library::open(&db).expect("migrate");
    let c0 = row_named(&db, "clip0.mp4");
    assert!(c0.identity.starts_with("legacy-"), "{}", c0.identity);
    let tag = lib.get_or_create_tag("Early").expect("tag");
    let col = lib.create_collection("Early col").expect("col");
    lib.assign_tag(&[c0.id], tag.id, true).expect("assign");
    lib.collection_members(col.id, &[c0.id], true)
        .expect("member");
    let f = lib.list_folders().expect("folders").remove(0);
    scan(&mut lib, f.id);
    let after = row_named(&db, "clip0.mp4");
    assert!(after.identity.starts_with("fp2-"));
    let q = ClipQuery {
        tag: Some(tag.id),
        ..ClipQuery::default()
    };
    assert_eq!(names(&db, &q), s(&["clip0.mp4"]));
    assert_eq!(lib.orphaned_organization_count().expect("o"), (0, 0));
}

// ---- ORG-ID-R (Task 024, L-166a) -----------------------------------------------------------------------------------------------------------

#[test]
fn promoting_to_an_identity_that_already_has_the_same_tag_and_membership_merges_and_leaves_no_orphan()
 {
    let t = TestDir::new("org-merge");
    let root = t.join("media");
    media(&root, &[("clip0.mp4", 60)]);
    let db = t.join("data").join("library.db");
    common::seed_v1_database(&db, &root, 1, &[], &[]);
    let mut lib = Library::open(&db).expect("migrate");
    let c0 = row_named(&db, "clip0.mp4");
    assert!(c0.identity.starts_with("legacy-"), "{}", c0.identity);
    let path = root.join("clip0.mp4");
    let size = std::fs::metadata(&path).expect("size").len();
    let target = library::identity::fingerprint(&path, size).expect("fingerprint");
    let shared = lib.get_or_create_tag("Shared").expect("tag");
    let only_old = lib.get_or_create_tag("OnlyOld").expect("tag");
    let only_new = lib.get_or_create_tag("OnlyNew").expect("tag");
    let col = lib.create_collection("Shared col").expect("col");
    // the legacy identity: Shared + OnlyOld + the collection
    lib.assign_tag(&[c0.id], shared.id, true).expect("assign");
    lib.assign_tag(&[c0.id], only_old.id, true).expect("assign");
    lib.collection_members(col.id, &[c0.id], true)
        .expect("member");
    // the target identity (another copy of the same file): Shared (added LATER than on the legacy side), OnlyNew and the same collection
    let conn = Connection::open(&db).expect("raw");
    let old_added: i64 = conn
        .query_row(
            "SELECT added_ms FROM clip_tags WHERE identity = ?1 AND tag_id = ?2",
            params![c0.identity, shared.id],
            |r| r.get(0),
        )
        .expect("old added");
    let old_col_added: i64 = conn
        .query_row(
            "SELECT added_ms FROM collection_clips WHERE identity = ?1 AND collection_id = ?2",
            params![c0.identity, col.id],
            |r| r.get(0),
        )
        .expect("old membership");
    for (tag, added) in [
        (shared.id, old_added + 5_000_000),
        (only_new.id, old_added + 1),
    ] {
        conn.execute(
            "INSERT INTO clip_tags(identity, tag_id, added_ms) VALUES(?1, ?2, ?3)",
            params![target, tag, added],
        )
        .expect("target tag");
    }
    conn.execute(
        "INSERT INTO collection_clips(collection_id, identity, added_ms) VALUES(?1, ?2, ?3)",
        params![col.id, target, old_col_added + 7_000_000],
    )
    .expect("target member");
    drop(conn);
    let f = lib.list_folders().expect("folders").remove(0);
    scan(&mut lib, f.id);
    let after = row_named(&db, "clip0.mp4");
    assert_eq!(
        after.identity, target,
        "the scan promoted the clip to the fingerprint the test computed"
    );
    // nothing stays under the old identity, nothing is lost, nothing is duplicated
    assert_eq!(lib.orphaned_organization_count().expect("orphans"), (0, 0));
    let conn = Connection::open(&db).expect("raw");
    let old_rows: i64 = conn.query_row("SELECT (SELECT COUNT(*) FROM clip_tags WHERE identity = ?1) + (SELECT COUNT(*) FROM collection_clips WHERE identity = ?1)", [&c0.identity], |r| r.get(0)).expect("count");
    assert_eq!(old_rows, 0, "no row left under the old identity");
    let mut tags: Vec<i64> = conn
        .prepare("SELECT tag_id FROM clip_tags WHERE identity = ?1 ORDER BY tag_id")
        .expect("p")
        .query_map([&target], |r| r.get(0))
        .expect("q")
        .map(|r| r.expect("row"))
        .collect();
    tags.sort_unstable();
    let mut want = vec![shared.id, only_old.id, only_new.id];
    want.sort_unstable();
    assert_eq!(tags, want, "the union of both tag sets, each once");
    let merged_added: i64 = conn
        .query_row(
            "SELECT added_ms FROM clip_tags WHERE identity = ?1 AND tag_id = ?2",
            params![target, shared.id],
            |r| r.get(0),
        )
        .expect("merged");
    assert_eq!(merged_added, old_added, "the earlier assignment time wins");
    let col_added: i64 = conn
        .query_row(
            "SELECT added_ms FROM collection_clips WHERE identity = ?1 AND collection_id = ?2",
            params![target, col.id],
            |r| r.get(0),
        )
        .expect("col");
    assert_eq!(
        col_added, old_col_added,
        "the collection membership keeps the earlier time too"
    );
    // and the clip is still found through each of its tags
    for tg in [shared.id, only_old.id, only_new.id] {
        let q = ClipQuery {
            tag: Some(tg),
            ..ClipQuery::default()
        };
        assert_eq!(names(&db, &q), s(&["clip0.mp4"]));
    }
}

// ---- FILTER-LOGIC-01 ------------------------------------------------------------------------------------------------------------------------

#[test]
fn and_or_not_and_nesting_give_the_expected_sets() {
    let mut f = Fixture::new("org-logic");
    let fav = f.lib.get_or_create_tag("Highlight").expect("tag");
    f.lib.set_favorites(&[f.id("b.mp4")], true).expect("fav");
    f.lib
        .assign_tag(&[f.id("e.mp4")], fav.id, true)
        .expect("tag e");
    // Game = Delta Force AND size <= 100 MB AND (favourite OR tag = Highlight)   (the example of the task)
    let rule = Rule::All(vec![
        game_is("delta force"),
        Rule::Cond(Cond::Num(NumProp::Size, CmpOp::Le, 100_000_000)),
        Rule::Any(vec![
            Rule::Cond(Cond::Favorite(true)),
            Rule::Cond(Cond::Tags(TagMode::Any, vec![fav.id])),
        ]),
    ]);
    // a.mp4: game ok, 50 MB, neither favourite nor tagged -> out; b.mp4: favourite but 150 MB -> out; e.mp4: lower-case game, 100 MB, tagged -> in
    assert_eq!(f.found(&rule), s(&["e.mp4"]));
    // OR of two games
    let or = Rule::Any(vec![game_is("Delta Force"), game_is("łódź arena")]);
    assert_eq!(f.found(&or), s(&["a.mp4", "b.mp4", "c.mp4", "e.mp4"]));
    // NOT over a group
    let not = Rule::Not(Box::new(or));
    assert_eq!(f.found(&not), s(&["d.mp4"]));
    // all-of tags versus any-of tags
    let second = f.lib.get_or_create_tag("Funny").expect("tag2");
    f.lib
        .assign_tag(&[f.id("e.mp4"), f.id("a.mp4")], second.id, true)
        .expect("a");
    let all_of = Rule::Cond(Cond::Tags(TagMode::All, vec![fav.id, second.id]));
    let any_of = Rule::Cond(Cond::Tags(TagMode::Any, vec![fav.id, second.id]));
    assert_eq!(f.found(&all_of), s(&["e.mp4"]));
    assert_eq!(f.found(&any_of), s(&["a.mp4", "e.mp4"]));
    assert_eq!(
        f.found(&Rule::Cond(Cond::Tags(TagMode::None, vec![]))),
        s(&["b.mp4", "c.mp4", "d.mp4"])
    );
    assert_eq!(
        f.found(&Rule::Cond(Cond::Tags(TagMode::Some, vec![]))),
        s(&["a.mp4", "e.mp4"])
    );
    // empty groups: AND of nothing is everything, OR of nothing is nothing
    assert_eq!(f.found(&Rule::All(vec![])).len(), 5);
    assert!(f.found(&Rule::Any(vec![])).is_empty());
    // stable order with equal values: same ordering twice, ties broken by the row id
    let q = query_with(&Rule::All(vec![]));
    let one: Vec<i64> = all(&f.db, &q).iter().map(|r| r.id).collect();
    let two: Vec<i64> = all(&f.db, &q).iter().map(|r| r.id).collect();
    assert_eq!(one, two);
}

#[test]
fn missing_values_zero_and_negation_follow_the_documented_semantics() {
    let f = Fixture::new("org-null");
    // d.mp4 has no duration (NULL), c.mp4 has duration 0 (a real value)
    let lt = Rule::Cond(Cond::Num(NumProp::Duration, CmpOp::Lt, 15_000));
    assert_eq!(
        f.found(&lt),
        s(&["c.mp4", "e.mp4"]),
        "zero is a value, NULL is not < 15000"
    );
    // the negation of a comparison on an unknown property is TRUE for the clip without the property
    assert_eq!(
        f.found(&Rule::Not(Box::new(lt))),
        s(&["a.mp4", "b.mp4", "d.mp4"])
    );
    // the explicit presence checks
    let has = Rule::Cond(Cond::Present(PresentProp::Duration, true));
    let none = Rule::Cond(Cond::Present(PresentProp::Duration, false));
    assert_eq!(f.found(&has), s(&["a.mp4", "b.mp4", "c.mp4", "e.mp4"]));
    assert_eq!(f.found(&none), s(&["d.mp4"]));
    assert_eq!(
        f.found(&Rule::Cond(Cond::Present(PresentProp::Game, false))),
        s(&["d.mp4"])
    );
    assert_eq!(
        f.found(&Rule::Cond(Cond::Present(PresentProp::RecordedDate, false))),
        s(&["b.mp4", "d.mp4"]),
        "only the file date is known for these"
    );
    // the recorded date and the file date are different properties
    let rec_before = Rule::Cond(Cond::Date(
        DateProp::Recorded,
        DateSpec::Before(library::rules::Civil::parse("2030-01-01").expect("d")),
    ));
    assert_eq!(f.found(&rec_before), s(&["a.mp4", "c.mp4", "e.mp4"]));
    let file_before = Rule::Cond(Cond::Date(
        DateProp::File,
        DateSpec::Before(library::rules::Civil::parse("2030-01-01").expect("d")),
    ));
    assert_eq!(f.found(&file_before).len(), 5);
    // text: is vs contains, any case, any language
    assert_eq!(f.found(&game_is("ŁÓDŹ arena")), s(&["c.mp4"]));
    let has_text = Rule::Cond(Cond::Text(TextProp::Game, TextOp::Has, "FORCE".into()));
    assert_eq!(f.found(&has_text), s(&["a.mp4", "b.mp4", "e.mp4"]));
    // LIKE wildcards in the value are literal
    let wild = Rule::Cond(Cond::Text(TextProp::Name, TextOp::Has, "%".into()));
    assert!(f.found(&wild).is_empty());
}

#[test]
fn relative_dates_move_with_the_clock_and_absolute_dates_use_local_midnight() {
    let f = Fixture::new("org-dates");
    let last = Rule::Cond(Cond::Date(DateProp::File, DateSpec::LastDays(2)));
    // the evaluation instant decides the result: the same stored rule at two moments
    let at = |now_ms: i64| {
        let env = RuleEnv {
            now_ms,
            utc_offset_min: 0,
        };
        let q = ClipQuery {
            rule: RuleFilter::Active(last.compile(&env).expect("c")),
            ..ClipQuery::default()
        };
        names(&f.db, &q)
    };
    assert_eq!(
        at(1_800_000_000_000),
        s(&["a.mp4", "e.mp4"]),
        "today and yesterday only; b.mp4 is older"
    );
    assert!(
        at(1_800_000_000_000 + 10 * 86_400_000).is_empty(),
        "ten days later none is"
    );
    // a local day: the same civil date is a different instant in another time zone
    let on = |off: i32| {
        let env = RuleEnv {
            now_ms: 1_800_000_000_000,
            utc_offset_min: off,
        };
        let day = library::rules::Civil::from_days(
            (1_799_900_000_000_i64 + i64::from(off) * 60_000).div_euclid(86_400_000),
        );
        let q = ClipQuery {
            rule: RuleFilter::Active(
                Rule::Cond(Cond::Date(DateProp::File, DateSpec::On(day)))
                    .compile(&env)
                    .expect("c"),
            ),
            ..ClipQuery::default()
        };
        names(&f.db, &q)
    };
    assert!(on(0).contains(&"a.mp4".to_string()));
    assert!(on(-720).contains(&"a.mp4".to_string()));
}

// ---- FILTER-NEG-01 / views ------------------------------------------------------------------------------------------------------------------

#[test]
fn invalid_old_and_dangling_rules_show_nothing_and_never_widen() {
    let mut f = Fixture::new("org-neg");
    let tag = f.lib.get_or_create_tag("Temp").expect("tag");
    f.lib
        .assign_tag(&[f.id("a.mp4")], tag.id, true)
        .expect("assign");
    let rule = Rule::Cond(Cond::Tags(TagMode::Any, vec![tag.id]));
    let spec = ViewSpec {
        name: "Temp view".into(),
        smart: true,
        rule: Some(rule.clone()),
        ..ViewSpec::default()
    };
    let store = ViewStore::open(&f.db).expect("views");
    store.save(&spec).expect("save");
    let loaded = store.list().expect("list").remove(0).spec;
    assert_eq!(loaded.rule, Some(rule.clone()));
    assert!(loaded.encode().starts_with("v=2\n"));
    let folders = f.lib.list_folders().expect("f");
    let (q, _) = loaded.to_query_with(&folders, &ENV);
    assert_eq!(names(&f.db, &q), s(&["a.mp4"]));
    // the tag disappears: the rule is dangling -> reported, and the list is NOT widened to everything
    f.lib.delete_tag(tag.id).expect("delete tag");
    let problems = Reader::open(&f.db)
        .expect("r")
        .rule_problems(&rule)
        .expect("p");
    assert_eq!(problems.len(), 1);
    assert!(problems[0].to_string().contains("nieistniejącego"));
    let (q, _) = loaded.to_query_with(&folders, &ENV);
    assert!(
        names(&f.db, &q).is_empty(),
        "no clip carries a deleted tag; the rule keeps its condition"
    );
    // unreadable rule text -> the view is Invalid and shows nothing
    let broken = ViewSpec::decode("x", "v=2\nfolders=all\nrule=all(game:lt:5)\n").expect("decodes");
    assert!(broken.rule_error.is_some());
    let (q, _) = broken.to_query_with(&folders, &ENV);
    assert!(matches!(q.rule, RuleFilter::Invalid(_)));
    assert!(q.rule_problem().is_some());
    assert!(names(&f.db, &q).is_empty());
    // saving and restoring such a view (the "last view" does this) keeps it unreadable: it must never turn into "no rule" (every clip)
    let again = ViewSpec::decode("x", &broken.encode()).expect("round trip");
    assert!(again.rule_error.is_some() && again.rule.is_none());
    let (q, _) = again.to_query_with(&folders, &ENV);
    assert!(matches!(q.rule, RuleFilter::Invalid(_)));
    assert!(names(&f.db, &q).is_empty());
    // a format newer than this build is refused, not half understood
    assert!(ViewSpec::decode("x", "v=3\nfolders=all\n").is_err());
    // a rule that exceeds a limit is invalid, never partially applied
    let deep = (0..6).fold(Rule::Cond(Cond::Favorite(true)), |r, _| Rule::All(vec![r]));
    let bad = ViewSpec {
        rule: Some(deep),
        smart: true,
        ..ViewSpec::default()
    };
    let (q, _) = bad.to_query_with(&folders, &ENV);
    assert!(matches!(q.rule, RuleFilter::Invalid(_)));
    // raw SQL cannot be expressed: every character of a text value is data
    let evil = Rule::Cond(Cond::Text(
        TextProp::Name,
        TextOp::Has,
        "'; DROP TABLE clips; --".into(),
    ));
    assert!(f.found(&evil).is_empty());
    assert_eq!(
        all(&f.db, &ClipQuery::default()).len(),
        5,
        "the table is intact"
    );
}

#[test]
fn saved_views_keep_their_old_settings_and_a_smart_view_adds_to_them() {
    let f = Fixture::new("org-viewcompat");
    let store = ViewStore::open(&f.db).expect("views");
    // an ordinary view (no Task 023 feature) is written exactly as before
    let plain = ViewSpec {
        name: "Plain".into(),
        favorites_only: true,
        search: "x".into(),
        ..ViewSpec::default()
    };
    assert!(plain.encode().starts_with("v=1\n"));
    store.save(&plain).expect("save");
    let rule = game_is("Delta Force");
    let smart = ViewSpec {
        name: "Smart".into(),
        smart: true,
        rule: Some(rule),
        group_by: Some(GroupBy::Month),
        search_notes: true,
        collection: Some(3),
        ..ViewSpec::default()
    };
    store.save(&smart).expect("save smart");
    let back: Vec<_> = store
        .list()
        .expect("list")
        .into_iter()
        .map(|v| v.spec)
        .collect();
    assert_eq!(back.len(), 2);
    let p = back.iter().find(|s| s.name == "Plain").expect("plain");
    assert!(p.favorites_only && p.rule.is_none() && !p.smart);
    let sm = back.iter().find(|s| s.name == "Smart").expect("smart");
    assert_eq!(
        (sm.group_by, sm.search_notes, sm.collection),
        (Some(GroupBy::Month), true, Some(3))
    );
    // the smart view combines its rule with the ordinary filters by AND
    let combined = ViewSpec {
        favorites_only: true,
        rule: Some(game_is("Delta Force")),
        smart: true,
        ..ViewSpec::default()
    };
    let (q, _) = combined.to_query_with(&[], &ENV);
    assert!(q.favorites_only && matches!(q.rule, RuleFilter::Active(_)));
}

// ---- GROUP-01 -------------------------------------------------------------------------------------------------------------------------------

#[test]
fn groups_are_contiguous_counted_once_and_sum_to_the_total() {
    let f = Fixture::new("org-group");
    let r = Reader::open(&f.db).expect("r");
    for by in [GroupBy::Game, GroupBy::Month, GroupBy::Folder] {
        let q = ClipQuery {
            group_by: Some(by),
            utc_offset_min: 60,
            ..ClipQuery::default()
        };
        let groups = r.group_counts(&q).expect("groups");
        let total = r.count(&q).expect("count");
        assert_eq!(
            groups.iter().map(|g| g.clips).sum::<i64>(),
            total,
            "{by:?}: every clip is in exactly one group"
        );
        assert_eq!(total, 5);
        // the rows come out grouped: walking the list, the group of each row follows the order of the groups
        let rows = r.page(&q, 0, 100).expect("page");
        assert_eq!(rows.len(), 5);
        if by == GroupBy::Game {
            let keys: Vec<String> = rows
                .iter()
                .map(|r| r.game.clone().unwrap_or_default())
                .collect();
            let mut expected = keys.clone();
            expected.sort_by(|a, b| {
                (a.is_empty(), a.to_lowercase(), a.clone()).cmp(&(
                    b.is_empty(),
                    b.to_lowercase(),
                    b.clone(),
                ))
            });
            assert_eq!(
                keys, expected,
                "game groups are contiguous, clips without a game last"
            );
            assert_eq!(groups.last().map(|g| g.key.as_str()), Some(""));
        }
    }
    // paging through a grouped list never repeats or skips a clip
    let q = ClipQuery {
        group_by: Some(GroupBy::Game),
        ..ClipQuery::default()
    };
    let mut seen = Vec::new();
    for off in 0..5 {
        seen.extend(r.page(&q, off, 1).expect("p").into_iter().map(|x| x.id));
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 5);
}

// ---- ORG-SCALE (functional part; the timings are taken by the official run) --------------------------------------------------------------------

#[test]
fn query_plans_use_the_new_indexes() {
    let f = Fixture::new("org-plan");
    let c = Connection::open(&f.db).expect("raw");
    let plan = |sql: &str| -> String {
        let mut st = c
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("plan");
        st.query_map([], |r| r.get::<_, String>(3))
            .expect("rows")
            .map(|x| x.expect("row"))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let by_tag = plan(
        "SELECT c.id FROM clips c WHERE EXISTS (SELECT 1 FROM clip_tags t WHERE t.identity = c.identity AND t.tag_id = 1)",
    );
    assert!(by_tag.contains("SEARCH t"), "{by_tag}");
    assert!(
        !by_tag.contains("SCAN t"),
        "no full scan of clip_tags: {by_tag}"
    );
    let tags_of = plan(
        "SELECT ct.identity, t.id FROM clip_tags ct JOIN tags t ON t.id = ct.tag_id WHERE ct.identity IN ('a','b')",
    );
    assert!(tags_of.contains("USING"), "{tags_of}");
    let members = plan("SELECT 1 FROM collection_clips m WHERE m.collection_id = 1");
    assert!(members.contains("SEARCH"), "{members}");
}
