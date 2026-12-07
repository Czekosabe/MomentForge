//! Sorting, filtering, paging and stale-result handling on a synthetic library written to SQLite (LIB-08, LIB-09).

mod common;

use common::TestDir;
use library::Library;
use library::query::{ClipQuery, ClipRow, GameFilter, Reader, SortKey};
use library::service::{QueryRequest, QueryService};
use library::synth::{SynthSpec, fill_synthetic};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn setup(n: usize) -> (TestDir, std::path::PathBuf) {
    let t = TestDir::new("q");
    let db = t.join("data").join("library.db");
    let mut lib = Library::open(&db).expect("open");
    fill_synthetic(
        &mut lib,
        &SynthSpec {
            clips: n,
            folders: 5,
            games: 10,
            no_game_pct: 20,
            seed: 42,
        },
        r"C:\synthetic-root",
    )
    .expect("fill");
    lib.close().expect("close");
    (t, db)
}

fn all_rows(r: &Reader, q: &ClipQuery) -> Vec<ClipRow> {
    let mut out = Vec::new();
    let mut off = 0;
    loop {
        let p = r.page(q, off, 137).expect("page"); // an awkward page size on purpose
        if p.is_empty() {
            break;
        }
        off += p.len() as i64;
        out.extend(p);
    }
    out
}

#[test]
fn every_sort_is_total_stable_and_pages_tile_exactly() {
    let (_t, db) = setup(3000);
    let r = Reader::open(&db).expect("reader");
    for sort in [
        SortKey::Date,
        SortKey::Size,
        SortKey::Name,
        SortKey::Duration,
    ] {
        for descending in [false, true] {
            let q = ClipQuery {
                sort,
                descending,
                ..ClipQuery::default()
            };
            let total = r.count(&q).expect("count");
            let rows = all_rows(&r, &q);
            assert_eq!(
                rows.len() as i64,
                total,
                "{sort:?} {descending}: pages tile the result with no gap and no duplicate"
            );
            let mut ids: Vec<i64> = rows.iter().map(|x| x.id).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len() as i64, total, "no row twice");
            let key = |x: &ClipRow| -> (Option<i64>, String, i64) {
                match sort {
                    SortKey::Date => (Some(x.sort_date_ms), String::new(), x.id),
                    SortKey::Size => (Some(x.size_bytes), String::new(), x.id),
                    SortKey::Duration => (x.duration_ms, String::new(), x.id),
                    SortKey::Name => (None, x.file_name.to_lowercase(), x.id),
                    // the keys added in Task 017 are checked for tiling above and in tests/views.rs; their value order is SQL's
                    _ => (None, String::new(), x.id),
                }
            };
            for w in rows.windows(2) {
                let (a, b) = (key(&w[0]), key(&w[1]));
                assert!(
                    if descending { a >= b } else { a <= b },
                    "{sort:?} desc={descending}: {a:?} then {b:?}"
                );
            }
        }
    }
}

#[test]
fn filters_combine_and_agree_with_a_brute_force_check() {
    let (_t, db) = setup(3000);
    let r = Reader::open(&db).expect("reader");
    let everything = all_rows(&r, &ClipQuery::default());
    assert_eq!(everything.len(), 3000);
    let folders = r.folders().expect("folders");
    let games = r.games().expect("games");
    assert_eq!(
        games.iter().map(|g| g.1).sum::<i64>(),
        3000,
        "every clip is in exactly one game category"
    );
    assert!(
        games.last().is_some_and(|g| g.0.is_none()),
        "'no game' is its own, last category"
    );
    let named = games.iter().find_map(|g| g.0.clone()).expect("a game");
    let mid_date = everything[1500].sort_date_ms;
    let q = ClipQuery {
        scope: library::query::FolderScope::single(folders[2].id),
        game: GameFilter::Named(named.clone()),
        min_size: Some(500_000_000),
        max_size: Some(1_500_000_000),
        date_to_ms: Some(mid_date),
        ..ClipQuery::default()
    };
    let got = all_rows(&r, &q);
    let want: Vec<i64> = everything
        .iter()
        .filter(|x| {
            x.folder_id == folders[2].id
                && x.game.as_deref() == Some(named.as_str())
                && (500_000_000..=1_500_000_000).contains(&x.size_bytes)
                && x.sort_date_ms <= mid_date
        })
        .map(|x| x.id)
        .collect();
    assert_eq!(
        got.iter().map(|x| x.id).collect::<Vec<_>>(),
        want,
        "same rows, same (date desc) order"
    );
    assert!(!want.is_empty());
    // the "no game" category
    let none = ClipQuery {
        game: GameFilter::NoGame,
        ..ClipQuery::default()
    };
    assert_eq!(
        r.count(&none).expect("c"),
        everything.iter().filter(|x| x.game.is_none()).count() as i64
    );
    // search: case-insensitive substring; LIKE wildcards are literal
    let s = ClipQuery {
        search: "ZAŻÓŁĆ".into(),
        ..ClipQuery::default()
    };
    let found = all_rows(&r, &s);
    assert!(
        !found.is_empty()
            && found
                .iter()
                .all(|x| x.file_name.to_lowercase().contains("zażółć"))
    );
    assert_eq!(
        r.count(&ClipQuery {
            search: "%".into(),
            ..ClipQuery::default()
        })
        .expect("c"),
        0,
        "% is not a wildcard"
    );
    assert_eq!(
        r.count(&ClipQuery {
            search: "_".into(),
            ..ClipQuery::default()
        })
        .expect("c"),
        3000,
        "every synthetic name contains an underscore, literally"
    );
    // availability
    let only = r
        .count(&ClipQuery {
            only_available: true,
            ..ClipQuery::default()
        })
        .expect("c");
    assert_eq!(
        only,
        everything
            .iter()
            .filter(|x| x.state == library::ClipState::Available)
            .count() as i64
    );
    assert!(only < 3000, "the synthetic data contains missing clips");
}

#[test]
fn query_service_discards_stale_requests_and_answers_the_latest() {
    let (_t, db) = setup(2000);
    let svc = QueryService::start(&db, None).expect("start");
    let mk = |generation: u64, sort: SortKey| QueryRequest {
        generation,
        query: Arc::new(ClipQuery {
            sort,
            ..ClipQuery::default()
        }),
        pages: vec![(0, 50)],
        want_count: true,
        want_facets: generation == 1,
        ..QueryRequest::default()
    };
    // many requests in a burst: only newer generations survive in the queue
    for g in 1..=40 {
        svc.submit(mk(
            g,
            if g % 2 == 0 {
                SortKey::Size
            } else {
                SortKey::Name
            },
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        seen.extend(svc.poll());
        if seen.iter().any(|r| r.generation == 40) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let last = seen
        .iter()
        .find(|r| r.generation == 40)
        .expect("the newest request is answered");
    assert_eq!(last.total, Some(2000));
    assert_eq!(last.pages[0].1.len(), 50);
    assert!(last.error.is_none());
    let (executed, dropped) = svc.counters();
    assert!(executed <= 40, "never more work than requests");
    assert_eq!(
        executed + dropped,
        40,
        "every request was either executed or discarded as stale: {executed} + {dropped}"
    );
    // responses arrive in generation order, so the UI can simply ignore anything older than what it asked last
    assert!(seen.windows(2).all(|w| w[0].generation <= w[1].generation));
}
