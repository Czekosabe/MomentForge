//! L-357 (Task 056B): the ORDER of `Reader::page`, checked against an order computed independently in the test.
//!
//! The scale test (`views_scale.rs`) builds records without `width`/`height`, so the key `Resolution` is 0 for every row and the order there comes from the
//! id alone: it cannot tell a correct resolution sort from a sort by id. This test uses a small library (more than two pages) with different sizes, missing
//! values and ties of the pixel count, ids that do NOT follow the pixel count, and compares every page, the page borders and both directions with the order the
//! test computes by itself (pixel count = width x height, a missing width or height counts as 0, ties by id in the direction of the sort).

mod common;

use common::TestDir;
use library::Library;
use library::query::{ClipQuery, Reader, SortKey};
use rusqlite::Connection;

/// (width, height) in insertion order; the row id is the position + 1. The ids are deliberately NOT in the order of the pixel count.
const DIMS: &[(Option<i64>, Option<i64>)] = &[
    (Some(3840), Some(2160)), // 1
    (None, None),             // 2: nothing known
    (Some(1920), Some(1080)), // 3: ties with 1080x1920 (id 6)
    (Some(640), Some(480)),   // 4: ties with 480x640 (id 9)
    (None, Some(720)),        // 5: no width
    (Some(1080), Some(1920)), // 6
    (Some(1280), Some(720)),  // 7
    (Some(1280), None),       // 8: no height
    (Some(480), Some(640)),   // 9
    (None, None),             // 10: nothing known (tie with 2 and 5 and 8 at 0)
    (Some(3840), Some(2160)), // 11: tie with 1
    (Some(1920), Some(1080)), // 12: tie with 3 and 6
];

fn build() -> (TestDir, std::path::PathBuf) {
    let t = TestDir::new("page-order");
    let db = t.join("data").join("library.db");
    let lib = Library::open(&db).expect("open");
    lib.close().expect("close");
    let mut c = Connection::open(&db).expect("raw");
    let tx = c.transaction().expect("tx");
    let path = r"D:\nonexistent\F1";
    tx.execute(
        "INSERT INTO folders(id, uid, path, path_key, display_name, added_ms) VALUES(1, 'uid-1', ?1, ?2, 'F1', 1000)",
        rusqlite::params![path, library::paths::path_key(path)],
    )
    .expect("folder");
    {
        let mut clip = tx
            .prepare(
                "INSERT INTO clips(id, uid, path, path_key, file_name, name_key, folder_id, size_bytes, sort_date_ms, meta_state, first_seen_ms, last_seen_ms, identity, width, height)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8, 1, 1000, 2000, ?9, ?10, ?11)",
            )
            .expect("prepare clip");
        let mut mem = tx
            .prepare("INSERT INTO clip_folders(folder_id, clip_id) VALUES(1, ?1)")
            .expect("prepare membership");
        for (i, (w, h)) in DIMS.iter().enumerate() {
            let id = i64::try_from(i).expect("i") + 1;
            let file = format!(r"D:\nonexistent\F1\clip{id}.mp4");
            let name = format!("clip{id}.mp4");
            clip.execute(rusqlite::params![
                id,
                format!("c{id}"),
                file,
                library::paths::path_key(&file),
                name,
                name.to_lowercase(),
                1000 + id,
                1_000_000 + id,
                format!("ident-{id}"),
                w,
                h
            ])
            .expect("clip");
            mem.execute([id]).expect("membership");
        }
    }
    tx.commit().expect("commit");
    (t, db)
}

/// The expected ids, computed here and nowhere else: pixel count (a missing side counts as 0), ties by id, in the direction asked.
fn expected(descending: bool) -> Vec<i64> {
    let mut rows: Vec<(i64, i64)> = DIMS
        .iter()
        .enumerate()
        .map(|(i, (w, h))| {
            (
                w.unwrap_or(0) * h.unwrap_or(0),
                i64::try_from(i).expect("i") + 1,
            )
        })
        .collect();
    rows.sort_by(|a, b| {
        let o = a.0.cmp(&b.0).then(a.1.cmp(&b.1));
        if descending { o.reverse() } else { o }
    });
    rows.into_iter().map(|(_, id)| id).collect()
}

fn pages_of(r: &Reader, q: &ClipQuery, size: i64) -> Vec<Vec<i64>> {
    let total = r.count(q).expect("count");
    let mut out = Vec::new();
    let mut offset = 0;
    while offset < total {
        out.push(
            r.page(q, offset, size)
                .expect("page")
                .into_iter()
                .map(|c| c.id)
                .collect(),
        );
        offset += size;
    }
    out
}

fn check(descending: bool) {
    let (_t, db) = build();
    let r = Reader::open(&db).expect("reader");
    let q = ClipQuery {
        sort: SortKey::Resolution,
        descending,
        ..ClipQuery::default()
    };
    let want = expected(descending);
    assert_eq!(want.len(), DIMS.len());
    // the data must really separate "by resolution" from "by id", otherwise the test could not tell them apart
    let mut by_id: Vec<i64> = want.clone();
    by_id.sort_unstable();
    if descending {
        by_id.reverse();
    }
    assert_ne!(want, by_id, "the data does not separate the two orders");
    // more than two pages, uneven last page
    let pages = pages_of(&r, &q, 5);
    assert!(pages.len() >= 3, "need at least three pages: {pages:?}");
    let flat: Vec<i64> = pages.iter().flatten().copied().collect();
    assert_eq!(
        flat, want,
        "descending={descending}: the concatenated pages differ from the independently computed order"
    );
    // the border of the first two pages: the first item of page 2 follows the last of page 1 in the computed order
    assert_eq!(pages[0], want[0..5]);
    assert_eq!(pages[1], want[5..10]);
    assert_eq!(pages[2], want[10..]);
    // a page that does not start on a multiple of its size sees the same sequence (no row twice, none lost)
    let odd = r
        .page(&q, 3, 4)
        .expect("page")
        .into_iter()
        .map(|c| c.id)
        .collect::<Vec<_>>();
    assert_eq!(odd, want[3..7]);
}

#[test]
fn resolution_order_ascending_is_the_computed_order_on_every_page() {
    check(false);
}

#[test]
fn resolution_order_descending_is_the_computed_order_on_every_page() {
    check(true);
}
