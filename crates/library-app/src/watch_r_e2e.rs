//! WATCH-R01…R06 (Task 017-V, L-129): regression scenarios of the folder watcher on synthetic libraries. Real library writer, real watcher, real
//! operating-system notifications, isolated databases in temporary folders; no window, no private recordings. `#[ignore]`d (needs a small
//! synthetic sample and a few minutes): `MF_TEST_MEDIA=<small mp4> cargo test -p library-app -- --ignored watch_r --nocapture --test-threads=1`.
//!
//! **Criteria (written before the first run; not changed after seeing results):**
//! * Every scenario ends by comparing the FINAL index (rows that are available and probed) with an INDEPENDENT listing of the directory made with
//!   `std::fs` (no library code): the two sets must be equal. No manual scan is ever sent by a scenario (no `ScanFolder`/`ScanAll` after the
//!   watcher started, except where a scenario states that it prepares its starting state); no scenario needs one event per operation (the system
//!   and the queue may merge them).
//! * No sleeps between file operations as a way of making a scenario pass: ordering is made by observable barriers (`os_watches`, thread
//!   barriers) or the workload is deliberately raced against the start of the watcher.
//! * R01 boundary of start and initial scan (4 variants); R02 fast series between reads (copy, rename, delete, create-and-delete); R03 loss of
//!   information (test hook discards every notification): reconciling scans stay between 1 and 4 and do not grow while idle; R04 unreachable
//!   folder and return, with changes made while it was away and during the return; R05 disabling and dropping with a pending call (time bounds,
//!   process handle count back to the baseline +12, restart on the same database converges); R06 user data, overlapping folders and the integrity
//!   of the sources (no stray files, hashes unchanged).
//!
//! Each scenario prints `LIBWATCH|<id>|PASS|FAIL|NOT RUN|<detail>` (the shared reporter of `watch_e2e`); all run even when one fails, then the test fails if any failed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use library::Library;
use library::scanner::ScanOptions;
use library::service::{Cmd, LibraryService};

use crate::watch_e2e::{Report, find, fnv, folders, rows, wait};
use crate::watcher::{Watcher, WatcherOptions};

fn key(p: &Path) -> String {
    library::paths::path_key(&p.to_string_lossy())
}

/// Independent state of the directory: every `.mp4` below `root` (no library code, no junction following).
fn dir_state(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file()
                && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mp4"))
                && !p.to_string_lossy().contains("mf-tmp")
            {
                out.insert(key(&p));
            }
        }
    }
    out
}

/// Every file of any kind below `root` (for the "no stray files" check).
fn all_files(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(ft) if ft.is_dir() => stack.push(p),
                Ok(_) => {
                    out.insert(key(&p));
                }
                Err(_) => {}
            }
        }
    }
    out
}

/// What the library believes is there: available rows with a good probe below `root`.
fn index_state(db: &Path, root: &Path) -> BTreeSet<String> {
    let rk = key(root);
    rows(db)
        .into_iter()
        .filter(|c| c.availability == 1 && c.meta_state == 1)
        .map(|c| library::paths::path_key(&c.path))
        .filter(|k| library::paths::is_under(k, &rk))
        .collect()
}

/// Waits (up to `timeout`) until the index equals the directory; returns the time taken or the difference.
fn converge(db: &Path, root: &Path, timeout: Duration) -> Result<Duration, String> {
    let t = Instant::now();
    loop {
        let d = dir_state(root);
        let i = index_state(db, root);
        if d == i {
            return Ok(t.elapsed());
        }
        if t.elapsed() >= timeout {
            let miss: Vec<_> = d.difference(&i).take(3).cloned().collect();
            let extra: Vec<_> = i.difference(&d).take(3).cloned().collect();
            return Err(format!(
                "after {} ms: directory {} files, index {}; missing in index {miss:?}; extra in index {extra:?}",
                t.elapsed().as_millis(),
                d.len(),
                i.len()
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn opts(drop_events: bool) -> WatcherOptions {
    WatcherOptions {
        drop_events,
        log: None,
        debounce_ms: Some(300),
    }
}

fn handle_count() -> u32 {
    crate::fswatch::process_handle_count().expect("handle count of the test process")
}

struct Env {
    base: PathBuf,
    root: PathBuf,
    sub: PathBuf,
    db: PathBuf,
    svc: LibraryService,
}

impl Env {
    /// Isolated database and folder; `with_child` also registers `root/sub` as a second (nested) library folder.
    fn new(tag: &str, with_child: bool) -> Self {
        let base = std::env::temp_dir().join(format!("mf-watchr-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("rec");
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let db = base.join("lib.db");
        let mut lib = Library::open(&db).unwrap();
        lib.add_folder(&root, true, None).unwrap();
        if with_child {
            lib.add_folder(&sub, true, None).unwrap();
        }
        let svc = LibraryService::start(lib, ScanOptions::default(), None).unwrap();
        Self {
            base,
            root,
            sub,
            db,
            svc,
        }
    }

    fn start_watcher(&self, drop_events: bool) -> Watcher {
        let w = Watcher::start(self.svc.cmd_sender(), None, opts(drop_events)).unwrap();
        w.set_folders(folders(&self.db));
        w
    }

    fn finish(self) {
        drop(self.svc);
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn armed(w: &Watcher) -> bool {
    wait(Duration::from_secs(10), || w.status().os_watches >= 1).is_some()
}

fn copy(sample: &Path, to: &Path) {
    std::fs::copy(sample, to).unwrap();
}

// ---- R00: negative control of the comparison -----------------------------------------------------------------------------------------------

/// Without a watcher and without a scan the index must NOT equal the directory after the directory changed: proves that the comparison used by
/// R01…R06 can fail (both a missing and an extra entry are reported).
fn r00_control(rep: &mut Report, sample: &Path) {
    let e = Env::new("r00", false);
    for i in 0..3 {
        copy(sample, &e.root.join(format!("k{i}.mp4")));
    }
    e.svc.send(Cmd::ScanAll);
    let start_ok = converge(&e.db, &e.root, Duration::from_secs(60)).is_ok();
    copy(sample, &e.root.join("unseen-new.mp4"));
    std::fs::remove_file(e.root.join("k0.mp4")).unwrap();
    let r = converge(&e.db, &e.root, Duration::from_secs(5));
    let detected = r
        .as_ref()
        .err()
        .is_some_and(|m| m.contains("unseen-new") && m.contains("k0"));
    rep.add(
        "WATCH-R00-control-comparison-can-fail",
        start_ok && detected,
        format!(
            "start state equal = {start_ok}; without watcher the difference is reported = {detected} ({})",
            r.err().unwrap_or_default()
        ),
    );
    e.finish();
}

// ---- R01 -----------------------------------------------------------------------------------------------------------------------------------

fn r01(rep: &mut Report, sample: &Path) {
    let mut lines = Vec::new();
    let mut ok_all = true;
    for variant in 0..4 {
        let e = Env::new(&format!("r01-{variant}"), false);
        // five files that exist before anybody observes or scans the folder
        for i in 0..5 {
            copy(sample, &e.root.join(format!("pre{i}.mp4")));
        }
        let w = Watcher::start(e.svc.cmd_sender(), None, opts(false)).unwrap();
        let mut writer = None;
        match variant {
            // 0: files appear right after the folder list was handed over, no barrier
            0 => {
                w.set_folders(folders(&e.db));
                for i in 0..10 {
                    copy(sample, &e.root.join(format!("v0-{i}.mp4")));
                }
            }
            // 1: files appear right after the observable "armed" state
            1 => {
                w.set_folders(folders(&e.db));
                assert!(armed(&w), "watch did not arm");
                for i in 0..10 {
                    copy(sample, &e.root.join(format!("v1-{i}.mp4")));
                }
            }
            // 2: a writer is already running full speed while the folder list is handed over
            2 => {
                let (s, r) = (sample.to_path_buf(), e.root.clone());
                writer = Some(std::thread::spawn(move || {
                    for i in 0..60 {
                        copy(&s, &r.join(format!("v2-{i:02}.mp4")));
                    }
                }));
                w.set_folders(folders(&e.db));
            }
            // 3: writer and hand-over released by the same barrier (the closest we can get to the boundary)
            _ => {
                let b = Arc::new(Barrier::new(2));
                let (s, r, b2) = (sample.to_path_buf(), e.root.clone(), Arc::clone(&b));
                writer = Some(std::thread::spawn(move || {
                    b2.wait();
                    for i in 0..60 {
                        copy(&s, &r.join(format!("v3-{i:02}.mp4")));
                    }
                }));
                b.wait();
                w.set_folders(folders(&e.db));
            }
        }
        if let Some(t) = writer {
            t.join().unwrap();
        }
        let res = converge(&e.db, &e.root, Duration::from_secs(60));
        let st = w.status();
        match &res {
            Ok(d) => lines.push(format!(
                "v{variant}: equal after {} ms (reconciles {}, targeted updates {})",
                d.as_millis(),
                st.reconciles,
                st.ingest_batches
            )),
            Err(why) => {
                ok_all = false;
                lines.push(format!("v{variant}: {why}"));
            }
        }
        drop(w);
        e.finish();
    }
    rep.add("WATCH-R01-start-boundary", ok_all, lines.join(" | "));
}

// ---- R02 -----------------------------------------------------------------------------------------------------------------------------------

fn r02(rep: &mut Report, sample: &Path) {
    let e = Env::new("r02", false);
    let w = e.start_watcher(false);
    assert!(armed(&w), "watch did not arm");
    let before = w.status();
    for i in 0..120 {
        copy(sample, &e.root.join(format!("b{i:03}.mp4")));
    }
    for i in (0..120).step_by(3) {
        std::fs::rename(
            e.root.join(format!("b{i:03}.mp4")),
            e.root.join(format!("r{i:03}.mp4")),
        )
        .unwrap();
    }
    for i in (1..120).step_by(3) {
        std::fs::remove_file(e.root.join(format!("b{i:03}.mp4"))).unwrap();
    }
    for i in 0..20 {
        let t = e.root.join(format!("t{i:02}.mp4"));
        copy(sample, &t);
        std::fs::remove_file(&t).unwrap(); // created and gone before anybody can read it
    }
    let res = converge(&e.db, &e.root, Duration::from_secs(90));
    let quiet = wait(Duration::from_secs(10), || w.status().pending == 0).is_some();
    let after = w.status();
    let batches = after.ingest_batches - before.ingest_batches;
    let merged = after.stats.merged - before.stats.merged;
    rep.add(
        "WATCH-R02-fast-series",
        res.is_ok() && quiet && merged > 0 && batches < 100,
        format!(
            "{} ; queue empty = {quiet}; {merged} events merged; {batches} update batches for 340 operations",
            res.map_or_else(|e| e, |d| format!("equal after {} ms", d.as_millis()))
        ),
    );
    drop(w);
    e.finish();
}

// ---- R03 -----------------------------------------------------------------------------------------------------------------------------------

fn r03(rep: &mut Report, sample: &Path) {
    let e = Env::new("r03", false);
    for i in 0..6 {
        copy(sample, &e.root.join(format!("old{i}.mp4")));
    }
    e.svc.send(Cmd::ScanAll); // the starting state of this scenario (before any change under test)
    let start_ok = converge(&e.db, &e.root, Duration::from_secs(60)).is_ok();
    let w = e.start_watcher(true); // every notification is discarded and reported as lost
    assert!(armed(&w), "watch did not arm");
    for i in 0..15 {
        copy(sample, &e.root.join(format!("new{i:02}.mp4")));
    }
    for i in 0..3 {
        std::fs::remove_file(e.root.join(format!("old{i}.mp4"))).unwrap();
    }
    for i in 3..6 {
        std::fs::rename(
            e.root.join(format!("old{i}.mp4")),
            e.root.join(format!("renamed{i}.mp4")),
        )
        .unwrap();
    }
    let res = converge(&e.db, &e.root, Duration::from_secs(90));
    let rc = w.status().reconciles;
    std::thread::sleep(Duration::from_secs(12)); // quiet period: reconciling scans must not keep coming
    let rc2 = w.status().reconciles;
    rep.add(
        "WATCH-R03-lost-information",
        start_ok && res.is_ok() && (1..=4).contains(&rc2) && rc2 == rc,
        format!(
            "start state indexed = {start_ok}; {}; reconciling scans {rc} -> {rc2} after 12 quiet seconds (expected 1..=4, no growth)",
            res.map_or_else(|e| e, |d| format!("equal after {} ms", d.as_millis()))
        ),
    );
    drop(w);
    e.finish();
}

// ---- R04 -----------------------------------------------------------------------------------------------------------------------------------

fn r04(rep: &mut Report, sample: &Path) {
    let e = Env::new("r04", true);
    for i in 0..4 {
        copy(sample, &e.root.join(format!("a{i}.mp4")));
    }
    for i in 0..2 {
        copy(sample, &e.sub.join(format!("s{i}.mp4")));
    }
    e.svc.send(Cmd::ScanAll);
    if converge(&e.db, &e.root, Duration::from_secs(60)).is_err() {
        rep.add(
            "WATCH-R04-unreachable-and-back",
            false,
            "starting state not indexed",
        );
        e.finish();
        return;
    }
    let w = e.start_watcher(false);
    assert!(armed(&w), "watch did not arm");
    let fav_id = find(&rows(&e.db), &e.root.join("a1.mp4")).map(|c| c.id);
    if let Some(id) = fav_id {
        e.svc.send(Cmd::SetFavorite(id, true));
    }
    wait(Duration::from_secs(10), || {
        find(&rows(&e.db), &e.root.join("a1.mp4")).is_some_and(|c| c.favorite)
    });
    let away = e.base.join("rec_away");
    if let Err(err) = std::fs::rename(&e.root, &away) {
        rep.not_run(
            "WATCH-R04-unreachable-and-back",
            &format!("renaming the watched folder was refused: {err}"),
        );
        drop(w);
        e.finish();
        return;
    }
    let down = wait(Duration::from_secs(60), || {
        let r = rows(&e.db);
        !r.is_empty() && r.iter().all(|c| c.availability != 1)
    });
    // changes made to the folder while the watched path does not exist
    for i in 0..3 {
        copy(sample, &away.join(format!("away{i}.mp4")));
    }
    std::fs::remove_file(away.join("a0.mp4")).unwrap();
    // and changes made DURING the return (barrier: the writer starts the moment the folder is back)
    let b = Arc::new(Barrier::new(2));
    let (s, r, b2) = (sample.to_path_buf(), e.root.clone(), Arc::clone(&b));
    let writer = std::thread::spawn(move || {
        b2.wait();
        for i in 0..5 {
            copy(&s, &r.join(format!("back{i}.mp4")));
        }
    });
    std::fs::rename(&away, &e.root).unwrap();
    b.wait();
    writer.join().unwrap();
    let res = converge(&e.db, &e.root, Duration::from_secs(120));
    let favs = rows(&e.db).iter().filter(|c| c.favorite).count();
    let rewatched = wait(Duration::from_secs(10), || w.status().os_watches >= 1).is_some();
    rep.add(
        "WATCH-R04-unreachable-and-back",
        down.is_some() && res.is_ok() && favs >= 1 && rewatched,
        format!(
            "marked unavailable while away = {}; {}; favourites kept {favs}; observed again = {rewatched}; reconciling scans {}",
            down.is_some(),
            res.map_or_else(|e| e, |d| format!("equal after {} ms", d.as_millis())),
            w.status().reconciles
        ),
    );
    drop(w);
    e.finish();
}

// ---- R05 -----------------------------------------------------------------------------------------------------------------------------------

fn r05(rep: &mut Report, sample: &Path) {
    let e = Env::new("r05", false);
    let w = e.start_watcher(false);
    assert!(armed(&w), "watch did not arm");
    for _ in 0..2 {
        w.set_enabled(false);
        wait(Duration::from_secs(5), || w.status().os_watches == 0);
        w.set_enabled(true);
        wait(Duration::from_secs(5), || w.status().os_watches == 1);
    }
    let h0 = handle_count();
    let mut max_stop = Duration::ZERO;
    let mut cycles_ok = true;
    for _ in 0..40 {
        let t = Instant::now();
        w.set_enabled(false);
        cycles_ok &= wait(Duration::from_secs(3), || {
            w.status().os_watches == 0 && !w.status().enabled
        })
        .is_some();
        max_stop = max_stop.max(t.elapsed());
        w.set_enabled(true);
        cycles_ok &= wait(Duration::from_secs(3), || w.status().os_watches == 1).is_some();
    }
    let h1 = handle_count();
    // dropping the watcher while a writer is busy and a call is pending
    let b = Arc::new(Barrier::new(2));
    let (s, r, b2) = (sample.to_path_buf(), e.root.clone(), Arc::clone(&b));
    let writer = std::thread::spawn(move || {
        b2.wait();
        for i in 0..80 {
            copy(&s, &r.join(format!("load{i:02}.mp4")));
        }
    });
    b.wait();
    let t = Instant::now();
    drop(w);
    let drop_time = t.elapsed();
    writer.join().unwrap();
    let h2 = handle_count();
    // restart on the same database: what was written meanwhile is found
    let w2 = e.start_watcher(false);
    let res = converge(&e.db, &e.root, Duration::from_secs(90));
    drop(w2);
    let h3 = handle_count();
    rep.add(
        "WATCH-R05-disable-with-pending-io",
        cycles_ok
            && max_stop < Duration::from_secs(3)
            && h1 <= h0 + 12
            && drop_time < Duration::from_secs(5)
            && h2 <= h0 + 12
            && h3 <= h0 + 12
            && res.is_ok(),
        format!(
            "40 off/on cycles ok = {cycles_ok}, slowest stop {} ms; process handles {h0} -> {h1} after cycles, {h2} after drop under load, {h3} after restart and drop; drop took {} ms; restart: {}",
            max_stop.as_millis(),
            drop_time.as_millis(),
            res.map_or_else(|e| e, |d| format!("equal after {} ms", d.as_millis()))
        ),
    );
    e.finish();
}

// ---- R06 -----------------------------------------------------------------------------------------------------------------------------------

fn r06(rep: &mut Report, sample: &Path) {
    let e = Env::new("r06", true);
    for i in 0..3 {
        copy(sample, &e.root.join(format!("u{i}.mp4")));
    }
    for i in 0..2 {
        copy(sample, &e.sub.join(format!("c{i}.mp4")));
    }
    let sample_hash = fnv(sample);
    let files_before = all_files(&e.root);
    e.svc.send(Cmd::ScanAll);
    let start_ok = converge(&e.db, &e.root, Duration::from_secs(60)).is_ok();
    let w = e.start_watcher(false);
    assert!(armed(&w), "watch did not arm");
    let c0 = e.sub.join("c0.mp4");
    if let Some(id) = find(&rows(&e.db), &c0).map(|c| c.id) {
        e.svc.send(Cmd::SetFavorite(id, true));
    }
    wait(Duration::from_secs(10), || {
        find(&rows(&e.db), &c0).is_some_and(|c| c.favorite)
    });
    let overlap = find(&rows(&e.db), &c0).map_or(0, |c| c.memberships);
    let one_row = rows(&e.db)
        .iter()
        .filter(|c| library::paths::path_key(&c.path) == key(&c0))
        .count();
    // the nested folder is removed from the library while the parent stays watched
    let child = folders(&e.db)
        .into_iter()
        .find(|f| key(&f.path) == key(&e.sub));
    if let Some(c) = &child {
        e.svc.send(Cmd::RemoveFolder(c.id));
    }
    wait(Duration::from_secs(20), || folders(&e.db).len() == 1);
    w.set_folders(folders(&e.db));
    let c2 = e.sub.join("c2.mp4");
    copy(sample, &c2);
    let c2_seen = wait(Duration::from_secs(40), || {
        find(&rows(&e.db), &c2).is_some_and(|c| c.availability == 1 && c.meta_state == 1)
    })
    .is_some();
    let fav_kept = find(&rows(&e.db), &c0).is_some_and(|c| c.favorite && c.availability == 1);
    // delete a file the user has marked: the row and the mark stay, the file is marked missing
    std::fs::remove_file(&c0).unwrap();
    let missing = wait(Duration::from_secs(40), || {
        find(&rows(&e.db), &c0).is_some_and(|c| c.availability == 2 && c.favorite)
    })
    .is_some();
    let res = converge(&e.db, &e.root, Duration::from_secs(60));
    drop(w);
    // sources untouched: exactly the files this scenario created/deleted, all with the original content, nothing added by the application
    let mut expected = files_before.clone();
    expected.insert(key(&c2));
    expected.remove(&key(&c0));
    let files_after = all_files(&e.root);
    let stray: Vec<_> = files_after
        .symmetric_difference(&expected)
        .cloned()
        .collect();
    let changed = files_after
        .iter()
        .filter(|k| {
            let p = PathBuf::from(k.as_str()); // keys are absolute, case-insensitive paths
            p.exists() && fnv(&p) != sample_hash
        })
        .count();
    rep.add(
        "WATCH-R06-user-data-overlap-integrity",
        start_ok && overlap == 2 && one_row == 1 && c2_seen && fav_kept && missing && res.is_ok() && stray.is_empty() && changed == 0,
        format!(
            "start indexed = {start_ok}; overlapping file: {one_row} row, {overlap} memberships; new file under the remaining parent indexed = {c2_seen}; favourite kept after removing the nested folder = {fav_kept}; deleted marked file: row and favourite kept, marked missing = {missing}; {}; stray or missing files {}: {stray:?}; files with changed content {changed}",
            res.map_or_else(|e| e, |d| format!("equal after {} ms", d.as_millis())),
            stray.len()
        ),
    );
    e.finish();
}

#[test]
#[ignore = "needs MF_TEST_MEDIA and a few minutes"]
fn watch_r() {
    let Some(sample) = std::env::var_os("MF_TEST_MEDIA").map(PathBuf::from) else {
        println!("WATCHR|ALL|NOT RUN|MF_TEST_MEDIA is not set");
        return;
    };
    let only = std::env::var("MF_WATCHR_ONLY").unwrap_or_default();
    let want = |id: &str| only.is_empty() || only.contains(id);
    let mut rep = Report(Vec::new());
    if want("R00") {
        r00_control(&mut rep, &sample);
    }
    if want("R01") {
        r01(&mut rep, &sample);
    }
    if want("R02") {
        r02(&mut rep, &sample);
    }
    if want("R03") {
        r03(&mut rep, &sample);
    }
    if want("R04") {
        r04(&mut rep, &sample);
    }
    if want("R05") {
        r05(&mut rep, &sample);
    }
    if want("R06") {
        r06(&mut rep, &sample);
    }
    let failed: Vec<&str> = rep
        .0
        .iter()
        .filter(|r| r.1 == "FAIL")
        .map(|r| r.0.as_str())
        .collect();
    assert!(failed.is_empty(), "failed scenarios: {failed:?}");
}
