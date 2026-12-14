//! ORG-SCALE-01 (Task 023): tags, collections, notes, smart rules and grouping on 1 000 and 50 000 synthetic records are index operations.
//!
//! Criteria (registered in docs/phases/ADVANCED_LIBRARY_ORGANIZATION.md §3 BEFORE the first measurement; not changed after seeing results):
//!  * every variant: p95 of `count + first page of 100 rows` (grouped variants: + the group counts) over 20 repeats <= 150 ms at 1 000 records and
//!    <= 400 ms at 50 000 records (the LIB-VIEW-05 thresholds, unchanged); the side lists and the tags of 100 visible clips use the same thresholds;
//!  * every count equals an independent count computed from the generator's own rule (not from the database);
//!  * a bulk operation on 5 000 clips is one transaction and takes <= 5 s;
//!  * the plans of the tag and collection filters SEARCH an index and never SCAN an organisation table.
//!
//! The clip paths do not exist on disk. Results go to the file named by `MF_ORG_BENCH_OUT` when it is set (one JSON object per line).

mod common;

use common::TestDir;
use library::Library;
use library::query::{ClipQuery, GroupBy, Reader, RuleFilter};
use library::rules::{CmpOp, Cond, NumProp, Rule, RuleEnv, TagMode, TextOp, TextProp};
use rusqlite::Connection;
use std::time::Instant;

const FOLDERS: i64 = 8;
const TAGS: i64 = 8;
const COLLECTIONS: i64 = 6;
const REPEATS: usize = 20;
const ENV: RuleEnv = RuleEnv {
    now_ms: 1_900_000_000_000,
    utc_offset_min: 60,
};

// ---- the generator's own rules (the independent source of every expected count) -------------------------------------------------------------

fn has_tag(i: i64, t: i64) -> bool {
    (i * 7 + t) % 11 < 2
}
fn in_collection(i: i64, c: i64) -> bool {
    i % (c + 9) == 0
}
fn favourite(i: i64) -> bool {
    i % 7 == 0
}
fn has_note(i: i64) -> bool {
    i % 20 == 0
}
fn game(i: i64) -> Option<String> {
    (i % 4 != 0).then(|| format!("Game{}", i % 6))
}
fn size(i: i64) -> i64 {
    i * 1000
}
fn unfinished(i: i64) -> bool {
    i % 250 == 0
}

fn build(n: i64) -> (TestDir, std::path::PathBuf) {
    let t = TestDir::new("org-scale");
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
    for k in 1..=TAGS {
        tx.execute(
            "INSERT INTO tags(id, name, name_key, created_ms) VALUES(?1, ?2, ?3, 1)",
            rusqlite::params![k, format!("Tag {k}"), format!("tag {k}")],
        )
        .expect("tag");
    }
    for k in 1..=COLLECTIONS {
        tx.execute(
            "INSERT INTO collections(id, name, name_key, created_ms, updated_ms) VALUES(?1, ?2, ?3, 1, 1)",
            rusqlite::params![k, format!("Collection {k}"), format!("collection {k}")],
        )
        .expect("collection");
    }
    {
        let mut clip = tx
            .prepare(
                "INSERT INTO clips(id, uid, path, path_key, file_name, name_key, folder_id, size_bytes, sort_date_ms, recorded_ms, meta_state, first_seen_ms, last_seen_ms, identity, game)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, 1, ?10, 2000, ?11, ?12)",
            )
            .expect("prepare clip");
        let mut mem = tx
            .prepare("INSERT INTO clip_folders(folder_id, clip_id) VALUES(?1, ?2)")
            .expect("membership");
        let mut user = tx
            .prepare("INSERT INTO user_data(identity, favorite, note, created_ms, updated_ms) VALUES(?1, ?2, ?3, 1, 1)")
            .expect("user");
        let mut ct = tx
            .prepare("INSERT INTO clip_tags(identity, tag_id, added_ms) VALUES(?1, ?2, 1)")
            .expect("clip_tags");
        let mut cc = tx
            .prepare(
                "INSERT INTO collection_clips(collection_id, identity, added_ms) VALUES(?1, ?2, 1)",
            )
            .expect("collection_clips");
        let mut ep = tx
            .prepare(
                "INSERT INTO edit_projects(identity, last_path, last_path_key, size_bytes, payload, seq, state, range_count, created_ms, updated_ms)
                 VALUES(?1, 'x', 'x', 1, 'p', 1, 0, 1, 1, 1)",
            )
            .expect("edit_projects");
        for i in 1..=n {
            let home = (i % FOLDERS) + 1;
            let path = format!(r"D:\nonexistent\F{home}\Sub{}\clip{i}.mp4", i % 5);
            let name = format!("clip{i}.mp4");
            let ident = format!("fp2-ident-{i}");
            clip.execute(rusqlite::params![
                i,
                format!("c{i}"),
                path,
                library::paths::path_key(&path),
                name,
                name.to_lowercase(),
                home,
                size(i),
                // 2.5 years of dates so that the month groups are many
                1_700_000_000_000 + (i * 7_919_000) % 80_000_000_000,
                1000 + i,
                ident,
                game(i)
            ])
            .expect("clip");
            mem.execute(rusqlite::params![home, i]).expect("member");
            if favourite(i) || has_note(i) {
                let note = has_note(i).then(|| format!("note about clip{i}: boss fight"));
                user.execute(rusqlite::params![ident, i64::from(favourite(i)), note])
                    .expect("user data");
            }
            for t in 1..=TAGS {
                if has_tag(i, t) {
                    ct.execute(rusqlite::params![ident, t]).expect("tag row");
                }
            }
            for c in 1..=COLLECTIONS {
                if in_collection(i, c) {
                    cc.execute(rusqlite::params![c, ident]).expect("member row");
                }
            }
            if unfinished(i) {
                ep.execute(rusqlite::params![ident]).expect("project");
            }
        }
    }
    tx.commit().expect("commit");
    (t, db)
}

fn p95(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    v[((v.len() * 95).div_ceil(100))
        .saturating_sub(1)
        .min(v.len() - 1)]
}

fn rule_q(r: &Rule) -> ClipQuery {
    ClipQuery {
        rule: RuleFilter::Active(r.compile(&ENV).expect("compile")),
        ..ClipQuery::default()
    }
}

fn run_scale(n: i64, limit_ms: f64) {
    let mut tlog = common::TimingLog::new(&format!("org_scale-{n}"));
    let (w0, t0) = (common::TimingLog::wall_ms(), Instant::now());
    let (_t, db) = build(n);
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
    let count = |f: &dyn Fn(i64) -> bool| (1..=n).filter(|i| f(*i)).count() as i64;
    let ids = |t: i64| Rule::Cond(Cond::Tags(TagMode::Any, vec![t]));
    let threshold = size(n / 2);

    // (name, query, expected rows, grouped)
    let mut variants: Vec<(String, ClipQuery, i64)> = vec![
        (
            "tag".into(),
            ClipQuery {
                tag: Some(3),
                ..ClipQuery::default()
            },
            count(&|i| has_tag(i, 3)),
        ),
        (
            "manual collection".into(),
            ClipQuery {
                collection: Some(2),
                ..ClipQuery::default()
            },
            count(&|i| in_collection(i, 2)),
        ),
        (
            "rule: favourite AND size".into(),
            rule_q(&Rule::All(vec![
                Rule::Cond(Cond::Favorite(true)),
                Rule::Cond(Cond::Num(NumProp::Size, CmpOp::Ge, threshold)),
            ])),
            count(&|i| favourite(i) && size(i) >= threshold),
        ),
        (
            "rule: (tag 1 OR tag 2) AND NOT favourite".into(),
            rule_q(&Rule::All(vec![
                Rule::Any(vec![ids(1), ids(2)]),
                Rule::Not(Box::new(Rule::Cond(Cond::Favorite(true)))),
            ])),
            count(&|i| (has_tag(i, 1) || has_tag(i, 2)) && !favourite(i)),
        ),
        (
            "rule: tags all of 1 and 2".into(),
            rule_q(&Rule::Cond(Cond::Tags(TagMode::All, vec![1, 2]))),
            count(&|i| has_tag(i, 1) && has_tag(i, 2)),
        ),
        (
            "rule: no tag at all".into(),
            rule_q(&Rule::Cond(Cond::Tags(TagMode::None, vec![]))),
            count(&|i| (1..=TAGS).all(|t| !has_tag(i, t))),
        ),
        (
            "rule: game contains (folded text)".into(),
            rule_q(&Rule::Cond(Cond::Text(
                TextProp::Game,
                TextOp::Has,
                "AME1".into(),
            ))),
            count(&|i| game(i).is_some_and(|g| g.to_lowercase().contains("ame1"))),
        ),
        (
            "rule: unfinished edits".into(),
            rule_q(&Rule::Cond(Cond::HasProject(true))),
            count(&unfinished),
        ),
        (
            "search in notes".into(),
            ClipQuery {
                search: "boss".into(),
                search_notes: true,
                ..ClipQuery::default()
            },
            count(&has_note),
        ),
        (
            "search names only (notes not searched)".into(),
            ClipQuery {
                search: "boss".into(),
                ..ClipQuery::default()
            },
            0,
        ),
    ];
    for (name, by) in [
        ("grouped by game", GroupBy::Game),
        ("grouped by month", GroupBy::Month),
        ("grouped by folder", GroupBy::Folder),
    ] {
        variants.push((
            name.into(),
            ClipQuery {
                group_by: Some(by),
                utc_offset_min: 60,
                ..ClipQuery::default()
            },
            n,
        ));
    }

    let mut report = String::new();
    let mut worst = 0.0_f64;
    for (name, q, expected) in &variants {
        let mut ms = Vec::new();
        let mut rows = 0;
        let mut group_sum = 0;
        for rep in 0..REPEATS {
            let wall = common::TimingLog::wall_ms();
            let t = Instant::now();
            let total = r.count(q).expect("count");
            let page = r.page(q, 0, 100).expect("page");
            let groups = r.group_counts(q).expect("groups");
            ms.push(t.elapsed().as_secs_f64() * 1e3);
            tlog.record(name, rep, wall, *ms.last().expect("just pushed"));
            rows = total;
            group_sum = groups.iter().map(|g| g.clips).sum::<i64>();
            assert!(page.len() <= 100);
        }
        tlog.flush(); // after the repetitions of this variant, before any assertion
        assert_eq!(rows, *expected, "{n} records, '{name}': count");
        if q.group_by.is_some() {
            assert_eq!(
                group_sum, rows,
                "{n} records, '{name}': groups sum to count"
            );
        }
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

    // the side lists and the details of the visible page
    let mut lists = Vec::new();
    let page = r.page(&ClipQuery::default(), 0, 100).expect("page");
    let identities: Vec<&str> = page.iter().map(|c| c.identity.as_str()).collect();
    for _ in 0..REPEATS {
        let t = Instant::now();
        let tags = r.tags().expect("tags");
        let cols = r.collections().expect("collections");
        let of = r.tags_of(&identities).expect("tags_of");
        let note = r.note(identities[0]).expect("note");
        lists.push(t.elapsed().as_secs_f64() * 1e3);
        assert_eq!(tags.len() as i64, TAGS);
        assert_eq!(cols.len() as i64, COLLECTIONS);
        assert!(of.len() <= 100);
        let _ = note;
    }
    // tag counts of the list equal the generator
    for tg in r.tags().expect("tags") {
        assert_eq!(
            tg.clips,
            count(&|i| has_tag(i, tg.id)),
            "tag {} count",
            tg.id
        );
    }
    let p = p95(lists);
    worst = worst.max(p);
    report.push_str(&format!(
        "{{\"records\":{n},\"variant\":\"side lists + tags of 100 clips + note\",\"p95_ms\":{p:.2}}}\n"
    ));
    assert!(p <= limit_ms, "{n} records, side lists: p95 {p:.1} ms");

    // plans: an index is searched, no organisation table is scanned
    for (label, q) in [
        (
            "tag",
            ClipQuery {
                tag: Some(3),
                ..ClipQuery::default()
            },
        ),
        (
            "collection",
            ClipQuery {
                collection: Some(2),
                ..ClipQuery::default()
            },
        ),
    ] {
        let plan = r.explain(&q).expect("plan").join(" | ");
        assert!(
            !plan.contains("SCAN clip_tags") && !plan.contains("SCAN collection_clips"),
            "{label}: {plan}"
        );
        assert!(plan.contains("SEARCH"), "{label}: {plan}");
        report.push_str(&format!(
            "{{\"records\":{n},\"plan\":\"{label}\",\"text\":\"{}\"}}\n",
            plan.replace('"', "'")
        ));
    }

    // a bulk operation on 5 000 clips: one transaction, bounded time
    drop(r);
    let mut lib = Library::open(&db).expect("writer");
    let take = 5000.min(n);
    let clip_ids: Vec<i64> = (1..=take).collect();
    let tag = lib.get_or_create_tag("Bulk").expect("tag");
    let t = Instant::now();
    let changed = lib.assign_tag(&clip_ids, tag.id, true).expect("bulk");
    let bulk_ms = t.elapsed().as_secs_f64() * 1e3;
    assert_eq!(changed, take as u64, "every selected clip changed once");
    assert!(
        lib.assign_tag(&clip_ids, tag.id, true).expect("again") == 0,
        "idempotent"
    );
    assert!(
        limit_ms == UNTIMED || bulk_ms <= 5000.0,
        "bulk {bulk_ms:.0} ms"
    );
    report.push_str(&format!(
        "{{\"records\":{n},\"bulk_assign_clips\":{take},\"ms\":{bulk_ms:.1}}}\n"
    ));
    lib.close().expect("close");
    let r = Reader::open(&db).expect("reader");
    let with_bulk = r
        .count(&ClipQuery {
            tag: Some(tag.id),
            ..ClipQuery::default()
        })
        .expect("count");
    assert_eq!(with_bulk, take, "exactly the selected clips carry the tag");

    report.push_str(&format!(
        "{{\"records\":{n},\"worst_p95_ms\":{worst:.2},\"limit_ms\":{limit_ms}}}\n"
    ));
    if let Ok(out) = std::env::var("MF_ORG_BENCH_OUT") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(out)
            .expect("out");
        f.write_all(report.as_bytes()).expect("write");
    }
}

// Task 024 (L-169): CORRECTNESS and TIMING are separate tests. The correctness tests below run in every `cargo test` (parallel, debug and release) and check
// every count, page, plan and bulk result with NO time limit (`UNTIMED`). The timing tests keep the unchanged limits (150 ms / 400 ms p95) but are
// `#[ignore]`d for the parallel run and are run by the REQUIRED gate Q-22 (scripts/timing-gate.ps1): sequentially (`--test-threads 1`), in debug and in
// release, with the machine load measured; a miss on a busy machine is BLOCKED (inconclusive), on a quiet machine FAIL. Measured in Task 024: unloaded
// debug p95 107-116 ms at 50 000 records (default threads and one thread alike), release 66 ms, 12 CPU burners on 12 cores up to 2 003 ms.
const UNTIMED: f64 = f64::MAX;

#[test]
fn organisation_queries_on_1000_records_are_correct() {
    run_scale(1_000, UNTIMED);
}

#[test]
fn organisation_queries_on_50000_records_are_correct() {
    run_scale(50_000, UNTIMED);
}

#[test]
#[ignore = "timing: run sequentially by the gate Q-22 (scripts/timing-gate.ps1)"]
fn organisation_queries_on_1000_records_meet_the_time_limit() {
    run_scale(1_000, 150.0);
}

#[test]
#[ignore = "timing: run sequentially by the gate Q-22 (scripts/timing-gate.ps1)"]
fn organisation_queries_on_50000_records_meet_the_time_limit() {
    run_scale(50_000, 400.0);
}
