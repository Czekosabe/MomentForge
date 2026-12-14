//! LIB-VIEW-05 (Task 017): changing the view on a library of 1 000 and 50 000 synthetic records is an index operation.
//!
//! Criteria (registered in docs/phases/LIBRARY_EDITOR_UX.md §7 BEFORE the first measurement; not changed after seeing results):
//!  * every variant (all / one folder / three folders with sub-folders / direct only / favourites / every new sort key / directory filter):
//!    p95 of `count + first page of 100 rows` over 20 repeats <= 150 ms at 1 000 records and <= 400 ms at 50 000 records;
//!  * the number of rows of the overlapping selection equals a brute-force count computed independently from the membership list (no clip twice);
//!  * the clip paths do not exist on disk: the result is produced from the index alone (no scan, no file access).
//!
//! The test measures the query path only (no UI). Results go to the file named by `MF_VIEW_BENCH_OUT` when it is set.

mod common;

use common::TestDir;
use library::Library;
use library::query::{ClipQuery, DirFilter, FolderScope, Reader, SortKey};
use rusqlite::Connection;
use std::collections::HashSet;
use std::time::Instant;

const FOLDERS: i64 = 8;
const REPEATS: usize = 20;

fn build(n: i64) -> (TestDir, std::path::PathBuf, Vec<Vec<i64>>) {
    let t = TestDir::new("views-scale");
    let db = t.join("data").join("library.db");
    let lib = Library::open(&db).expect("open");
    lib.close().expect("close");
    let mut c = Connection::open(&db).expect("raw");
    let tx = c.transaction().expect("tx");
    for f in 1..=FOLDERS {
        let path = format!(r"D:\nonexistent\F{f}");
        tx.execute(
            "INSERT INTO folders(id, uid, path, path_key, display_name, added_ms) VALUES(?1, ?2, ?3, ?4, ?5, 1000)",
            rusqlite::params![f, format!("uid-{f}"), path, library::paths::path_key(&path), format!("F{f}")],
        )
        .expect("folder");
    }
    let mut members = vec![Vec::new(); usize::try_from(n).expect("n") + 1];
    {
        let mut clip = tx
            .prepare(
                "INSERT INTO clips(id, uid, path, path_key, file_name, name_key, folder_id, size_bytes, sort_date_ms, meta_state, first_seen_ms, last_seen_ms, identity, game)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, 1000, 2000, ?10, ?11)",
            )
            .expect("prepare clip");
        let mut mem = tx
            .prepare("INSERT INTO clip_folders(folder_id, clip_id) VALUES(?1, ?2)")
            .expect("prepare membership");
        let mut fav = tx
            .prepare("INSERT INTO user_data(identity, favorite, created_ms, updated_ms) VALUES(?1, 1, 1, 1)")
            .expect("prepare favourite");
        for i in 1..=n {
            let home = (i % FOLDERS) + 1;
            let path = format!(r"D:\nonexistent\F{home}\Sub{}\clip{i}.mp4", i % 5);
            let name = format!("clip{i}.mp4");
            let game = (i % 4 != 0).then(|| format!("Game{}", i % 6));
            clip.execute(rusqlite::params![
                i,
                format!("c{i}"),
                path,
                library::paths::path_key(&path),
                name,
                name.to_lowercase(),
                home,
                1000 + i,
                1_000_000 + (i * 7919) % 100_000,
                format!("ident-{i}"),
                game
            ])
            .expect("clip");
            mem.execute(rusqlite::params![home, i]).expect("membership");
            members[usize::try_from(i).expect("i")].push(home);
            if i % 10 == 0 {
                // an overlapping folder: the same clip is also a member of the next folder
                let other = (home % FOLDERS) + 1;
                mem.execute(rusqlite::params![other, i])
                    .expect("membership");
                members[usize::try_from(i).expect("i")].push(other);
            }
            if i % 7 == 0 {
                fav.execute(rusqlite::params![format!("ident-{i}")])
                    .expect("favourite");
            }
        }
    }
    tx.commit().expect("commit");
    (t, db, members)
}

fn p95(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    v[((v.len() * 95).div_ceil(100))
        .saturating_sub(1)
        .min(v.len() - 1)]
}

fn run_scale(n: i64, limit_ms: f64) {
    let mut tlog = common::TimingLog::new(&format!("views_scale-{n}"));
    let (w0, t0) = (common::TimingLog::wall_ms(), Instant::now());
    let (_t, db, members) = build(n);
    tlog.record("setup: build data", 0, w0, t0.elapsed().as_secs_f64() * 1e3);
    let (w0, t0) = (common::TimingLog::wall_ms(), Instant::now());
    let r = Reader::open(&db).expect("reader");
    tlog.record(
        "setup: open reader",
        0,
        w0,
        t0.elapsed().as_secs_f64() * 1e3,
    );
    tlog.flush();
    let sub1 = library::paths::path_key(r"D:\nonexistent\F1\Sub1");
    let mut variants: Vec<(String, ClipQuery)> = vec![
        ("all".into(), ClipQuery::default()),
        (
            "one folder".into(),
            ClipQuery {
                scope: FolderScope::single(2),
                ..ClipQuery::default()
            },
        ),
        (
            "three folders + subfolders".into(),
            ClipQuery {
                scope: FolderScope::selected([1, 2, 3], true),
                ..ClipQuery::default()
            },
        ),
        (
            "three folders direct only".into(),
            ClipQuery {
                scope: FolderScope::selected([1, 2, 3], false),
                ..ClipQuery::default()
            },
        ),
        (
            "favourites".into(),
            ClipQuery {
                favorites_only: true,
                ..ClipQuery::default()
            },
        ),
        (
            "nothing selected".into(),
            ClipQuery {
                scope: FolderScope::selected([], true),
                ..ClipQuery::default()
            },
        ),
        (
            "directory filter".into(),
            ClipQuery {
                dir: Some(DirFilter {
                    key: sub1,
                    subfolders: true,
                }),
                ..ClipQuery::default()
            },
        ),
    ];
    for k in [
        SortKey::Modified,
        SortKey::Game,
        SortKey::Resolution,
        SortKey::Fps,
        SortKey::Codec,
    ] {
        variants.push((
            format!("sort {k:?}"),
            ClipQuery {
                sort: k,
                ..ClipQuery::default()
            },
        ));
    }
    let mut report = String::new();
    let mut worst = 0.0_f64;
    for (name, q) in &variants {
        let mut ms = Vec::new();
        let mut rows = 0;
        for rep in 0..REPEATS {
            let wall = common::TimingLog::wall_ms();
            let t = Instant::now();
            let total = r.count(q).expect("count");
            let page = r.page(q, 0, 100).expect("page");
            ms.push(t.elapsed().as_secs_f64() * 1e3);
            tlog.record(name, rep, wall, *ms.last().expect("just pushed"));
            rows = total;
            assert!(page.len() <= 100);
        }
        tlog.flush(); // after the repetitions of this variant, before any assertion
        let p = p95(ms);
        worst = worst.max(p);
        report.push_str(&format!(
            "{{\"records\":{n},\"variant\":\"{name}\",\"rows\":{rows},\"p95_ms\":{p:.2}}}\n"
        ));
        assert!(
            p <= limit_ms,
            "{n} records, '{name}': p95 {p:.1} ms > {limit_ms} ms"
        );
    }
    // independent brute-force count of the overlapping selection {1, 2} (members listed per clip), with sub-folders
    let want: HashSet<usize> = members
        .iter()
        .enumerate()
        .filter(|(_, m)| m.iter().any(|f| *f == 1 || *f == 2))
        .map(|(i, _)| i)
        .collect();
    let got = r
        .count(&ClipQuery {
            scope: FolderScope::selected([1, 2], true),
            ..ClipQuery::default()
        })
        .expect("count");
    assert_eq!(
        usize::try_from(got).expect("count"),
        want.len(),
        "no clip twice, none missing"
    );
    report.push_str(&format!(
        "{{\"records\":{n},\"worst_p95_ms\":{worst:.2},\"limit_ms\":{limit_ms}}}\n"
    ));
    if let Ok(out) = std::env::var("MF_VIEW_BENCH_OUT") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(out)
            .expect("out");
        f.write_all(report.as_bytes()).expect("write");
    }
}

// Task 024 (L-169): correctness and timing are separate tests (see org_scale.rs for the measurements): the correctness tests run in every `cargo test`
// without a time limit, the timing tests keep the unchanged limits and are run by the required gate Q-22 (scripts/timing-gate.ps1), sequentially.
const UNTIMED: f64 = f64::MAX;

#[test]
fn view_changes_on_1000_records_are_correct() {
    run_scale(1_000, UNTIMED);
}

#[test]
fn view_changes_on_50000_records_are_correct() {
    run_scale(50_000, UNTIMED);
}

#[test]
#[ignore = "timing: run sequentially by the gate Q-22 (scripts/timing-gate.ps1)"]
fn view_changes_on_1000_records_meet_the_time_limit() {
    run_scale(1_000, 150.0);
}

#[test]
#[ignore = "timing: run sequentially by the gate Q-22 (scripts/timing-gate.ps1)"]
fn view_changes_on_50000_records_meet_the_time_limit() {
    run_scale(50_000, 400.0);
}
