//! LIB-WATCH-01 (Task 017-U): end-to-end check of the folder watcher on a synthetic library. Real library writer, real watcher, real operating-system
//! notifications, real files in a temporary folder; no window and no private recordings. The test is `#[ignore]`d (it needs a synthetic sample and
//! about two minutes): run it with `MF_TEST_MEDIA=<small mp4> cargo test -p library-app -- --ignored lib_watch_01 --nocapture`.
//! Every scenario prints one line `LIBWATCH|<id>|PASS|FAIL|NOT RUN|<detail>`; all scenarios run even when one fails, then the test fails if any failed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use library::projects::{ClipSnapshot, snapshot_clips};
use library::scanner::ScanOptions;
use library::service::{Cmd, LibraryService};
use library::{FolderInfo, Library};

use crate::watcher::{WatchedFolder, Watcher, WatcherOptions};

pub(crate) struct Report(pub(crate) Vec<(String, &'static str, String)>);

impl Report {
    pub(crate) fn add(&mut self, id: &str, ok: bool, detail: impl Into<String>) {
        let d = detail.into();
        println!("LIBWATCH|{id}|{}|{d}", if ok { "PASS" } else { "FAIL" });
        self.0
            .push((id.into(), if ok { "PASS" } else { "FAIL" }, d));
    }
    pub(crate) fn not_run(&mut self, id: &str, why: &str) {
        println!("LIBWATCH|{id}|NOT RUN|{why}");
        self.0.push((id.into(), "NOT RUN", why.into()));
    }
}

pub(crate) fn fnv(path: &Path) -> u64 {
    let b = std::fs::read(path).unwrap_or_default();
    b.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, x| {
        (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub(crate) fn rows(db: &Path) -> Vec<ClipSnapshot> {
    snapshot_clips(db).unwrap_or_default()
}

pub(crate) fn find<'a>(r: &'a [ClipSnapshot], path: &Path) -> Option<&'a ClipSnapshot> {
    let k = library::paths::path_key(&path.to_string_lossy());
    r.iter().find(|c| library::paths::path_key(&c.path) == k)
}

/// Waits until `f` holds; returns the time it took.
pub(crate) fn wait(timeout: Duration, mut f: impl FnMut() -> bool) -> Option<Duration> {
    let t = Instant::now();
    while t.elapsed() < timeout {
        if f() {
            return Some(t.elapsed());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    None
}

pub(crate) fn folders(db: &Path) -> Vec<WatchedFolder> {
    let lib = Library::open(db).unwrap();
    let v = lib
        .list_folders()
        .unwrap()
        .into_iter()
        .map(|f: FolderInfo| WatchedFolder {
            id: f.id,
            path: PathBuf::from(&f.path),
            recursive: f.recursive,
        })
        .collect();
    drop(lib);
    v
}

#[test]
#[ignore = "needs MF_TEST_MEDIA and about two minutes"]
fn lib_watch_01() {
    let Some(sample) = std::env::var_os("MF_TEST_MEDIA").map(PathBuf::from) else {
        println!("LIBWATCH|ALL|NOT RUN|MF_TEST_MEDIA is not set");
        return;
    };
    let base = std::env::temp_dir().join(format!("mf-libwatch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("rec");
    let sub = root.join("game");
    std::fs::create_dir_all(&sub).unwrap();
    let db = base.join("lib.db");
    let mut lib = Library::open(&db).unwrap();
    let f0 = lib.add_folder(&root, true, None).unwrap();
    let svc = LibraryService::start(lib, ScanOptions::default(), None).unwrap();
    let opts = |drop: bool| WatcherOptions {
        drop_events: drop,
        log: None,
        debounce_ms: Some(300),
    };
    let mut w = Watcher::start(svc.cmd_sender(), None, opts(false)).unwrap();
    w.set_folders(folders(&db));
    assert!(
        wait(Duration::from_secs(5), || w.status().os_watches == 1).is_some(),
        "watch did not start"
    );
    let sample_hash = fnv(&sample);
    let mut rep = Report(Vec::new());
    let mut tracked: Vec<(PathBuf, u64)> = Vec::new();

    // S1 a complete file appears without a rescan
    let p1 = root.join("clip1.mp4");
    std::fs::copy(&sample, &p1).unwrap();
    let t = Instant::now();
    let d = wait(Duration::from_secs(30), || {
        find(&rows(&db), &p1).is_some_and(|c| c.availability == 1 && c.meta_state == 1)
    });
    rep.add(
        "S1-new-file",
        d.is_some(),
        format!(
            "appeared {} ms after the file was complete",
            d.map_or(-1, |_| t.elapsed().as_millis() as i64)
        ),
    );
    tracked.push((p1.clone(), sample_hash));

    // S2 written in steps: never indexed while the writer holds it, appears after it closes
    let p2 = sub.join("staged.mp4");
    let bytes = std::fs::read(&sample).unwrap();
    let mut indexed_while_writing = false;
    {
        let mut f = std::fs::File::create(&p2).unwrap();
        for chunk in bytes.chunks(bytes.len() / 8 + 1) {
            f.write_all(chunk).unwrap();
            f.flush().unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            if find(&rows(&db), &p2).is_some() {
                indexed_while_writing = true;
            }
        }
    } // closed here
    let t = Instant::now();
    let d = wait(Duration::from_secs(40), || {
        find(&rows(&db), &p2).is_some_and(|c| c.availability == 1 && c.meta_state == 1)
    });
    rep.add(
        "S2-staged-write",
        d.is_some() && !indexed_while_writing,
        format!(
            "indexed_while_writing={indexed_while_writing}; complete after close in {} ms",
            d.map_or(-1, |_| t.elapsed().as_millis() as i64)
        ),
    );
    tracked.push((p2.clone(), sample_hash));

    // S3 rename and S4 move: the favourite follows the content identity, not the name
    let id1 = find(&rows(&db), &p1).map(|c| (c.id, c.identity.clone()));
    if let Some((id, ident)) = id1 {
        svc.send(Cmd::SetFavorite(id, true));
        wait(Duration::from_secs(10), || {
            find(&rows(&db), &p1).is_some_and(|c| c.favorite)
        });
        let p1b = root.join("renamed1.mp4");
        std::fs::rename(&p1, &p1b).unwrap();
        let t = Instant::now();
        let d = wait(Duration::from_secs(30), || {
            let r = rows(&db);
            find(&r, &p1b).is_some_and(|c| c.availability == 1 && c.identity == ident && c.favorite)
                && find(&r, &p1).is_some_and(|c| c.availability == 2)
        });
        rep.add("S3-rename", d.is_some(), format!("new path indexed with the same identity and favourite, old path marked missing, {} ms", d.map_or(-1, |_| t.elapsed().as_millis() as i64)));
        let p1c = sub.join("moved1.mp4");
        std::fs::rename(&p1b, &p1c).unwrap();
        let t = Instant::now();
        let d = wait(Duration::from_secs(30), || {
            find(&rows(&db), &p1c)
                .is_some_and(|c| c.availability == 1 && c.identity == ident && c.favorite)
        });
        rep.add(
            "S4-move",
            d.is_some(),
            format!("{} ms", d.map_or(-1, |_| t.elapsed().as_millis() as i64)),
        );
        tracked.push((p1c.clone(), sample_hash));

        // S5 delete: marked missing, the row and the user data stay
        std::fs::remove_file(&p1c).unwrap();
        tracked.pop();
        let d = wait(Duration::from_secs(30), || {
            find(&rows(&db), &p1c).is_some_and(|c| c.availability == 2 && c.favorite)
        });
        rep.add(
            "S5-delete",
            d.is_some(),
            "row kept and marked missing, favourite kept",
        );
    } else {
        rep.add("S3-rename", false, "clip1 not indexed");
    }

    // S6 fast series of 20 files: all appear, events were merged (far fewer batches than events)
    let before = w.status();
    let mut series: Vec<PathBuf> = Vec::new();
    for i in 0..20 {
        let p = root.join(format!("burst{i:02}.mp4"));
        std::fs::copy(&sample, &p).unwrap();
        series.push(p.clone());
        tracked.push((p, sample_hash));
    }
    let t = Instant::now();
    let d = wait(Duration::from_secs(60), || {
        let r = rows(&db);
        series
            .iter()
            .all(|p| find(&r, p).is_some_and(|c| c.availability == 1 && c.meta_state == 1))
    });
    let after = w.status();
    let batches = after.ingest_batches - before.ingest_batches;
    rep.add(
        "S6-burst",
        d.is_some() && batches < 20,
        format!(
            "20 files indexed in {} ms using {} update batches, {} events merged",
            d.map_or(-1, |_| t.elapsed().as_millis() as i64),
            batches,
            after.stats.merged - before.stats.merged
        ),
    );

    // S7 overlapping folders: the child folder is registered as well; a new file is ONE clip
    svc.send(Cmd::AddFolder {
        path: sub.clone(),
        recursive: true,
    });
    wait(Duration::from_secs(20), || folders(&db).len() == 2);
    w.set_folders(folders(&db));
    wait(Duration::from_secs(5), || w.status().os_watches >= 1);
    let p7 = sub.join("overlap.mp4");
    std::fs::copy(&sample, &p7).unwrap();
    tracked.push((p7.clone(), sample_hash));
    let d = wait(Duration::from_secs(40), || {
        find(&rows(&db), &p7).is_some_and(|c| c.availability == 1 && c.meta_state == 1)
    });
    let n = rows(&db)
        .iter()
        .filter(|c| {
            library::paths::path_key(&c.path) == library::paths::path_key(&p7.to_string_lossy())
        })
        .count();
    let m = find(&rows(&db), &p7).map_or(0, |c| c.memberships);
    rep.add(
        "S7-overlapping-folders",
        d.is_some() && n == 1,
        format!(
            "rows for the path: {n}, folder memberships: {m}, OS watches: {}",
            w.status().os_watches
        ),
    );

    // S8 own temporary files and non-media files are never indexed; a junction is not followed
    let tmp = root.join(".x.mp4.mf-tmp-9-9.part");
    std::fs::copy(&sample, &tmp).unwrap();
    std::fs::write(root.join("notes.txt"), b"x").unwrap();
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let junction_ok = std::process::Command::new("cmd")
        .args([
            "/c",
            "mklink",
            "/J",
            &root.join("jn").to_string_lossy(),
            &outside.to_string_lossy(),
        ])
        .output()
        .is_ok_and(|o| o.status.success());
    std::fs::copy(&sample, outside.join("beyond.mp4")).unwrap();
    std::thread::sleep(Duration::from_secs(8));
    let r = rows(&db);
    let bad = r
        .iter()
        .filter(|c| {
            c.path.contains("mf-tmp") || c.path.ends_with("notes.txt") || c.path.contains("beyond")
        })
        .count();
    rep.add(
        "S8-temp-nonmedia-junction",
        bad == 0,
        format!(
            "rows for temporary/non-media/junction files: {bad}; junction created: {junction_ok}"
        ),
    );

    // S9 the watcher off: nothing happens; on again: one reconciling scan finds what was missed
    w.set_enabled(false);
    let off_ok = wait(Duration::from_secs(5), || {
        w.status().os_watches == 0 && !w.status().enabled
    })
    .is_some();
    let p9 = root.join("while_off.mp4");
    std::fs::copy(&sample, &p9).unwrap();
    tracked.push((p9.clone(), sample_hash));
    std::thread::sleep(Duration::from_secs(6));
    let seen_off = find(&rows(&db), &p9).is_some();
    w.set_enabled(true);
    let t = Instant::now();
    let d = wait(Duration::from_secs(40), || {
        find(&rows(&db), &p9).is_some_and(|c| c.availability == 1)
    });
    rep.add("S9-disable-enable", off_ok && !seen_off && d.is_some(), format!("off: watches 0 = {off_ok}, indexed while off = {seen_off}; after enabling found in {} ms (reconciles {})", d.map_or(-1, |_| t.elapsed().as_millis() as i64), w.status().reconciles));

    // S10 folder unavailable and available again (renamed away and back, a synthetic folder)
    let away = base.join("rec_away");
    match std::fs::rename(&root, &away) {
        Ok(()) => {
            let d1 = wait(Duration::from_secs(40), || {
                let r = rows(&db);
                r.iter()
                    .filter(|c| c.path.starts_with(&*root.to_string_lossy()))
                    .all(|c| c.availability != 1)
                    && !r.is_empty()
            });
            let kept = rows(&db).iter().filter(|c| c.favorite).count();
            std::fs::rename(&away, &root).unwrap();
            let t = Instant::now();
            let d2 = wait(Duration::from_secs(60), || {
                find(&rows(&db), &p9).is_some_and(|c| c.availability == 1)
                    && w.status().os_watches >= 1
            });
            let p10 = root.join("after_return.mp4");
            std::fs::copy(&sample, &p10).unwrap();
            tracked.push((p10.clone(), sample_hash));
            let d3 = wait(Duration::from_secs(40), || {
                find(&rows(&db), &p10).is_some_and(|c| c.availability == 1)
            });
            rep.add(
                "S10-folder-unavailable-and-back",
                d1.is_some() && kept >= 1 && d2.is_some() && d3.is_some(),
                format!("marked unavailable (rows kept, favourites kept: {kept}) = {}; available again in {} ms; new file after return indexed = {}", d1.is_some(), d2.map_or(-1, |_| t.elapsed().as_millis() as i64), d3.is_some()),
            );
        }
        Err(e) => rep.not_run(
            "S10-folder-unavailable-and-back",
            &format!("renaming the watched folder was refused: {e}"),
        ),
    }

    // S11 manual rescan still works while the watcher runs
    let p11 = root.join("manual.mp4");
    std::fs::copy(&sample, &p11).unwrap();
    tracked.push((p11.clone(), sample_hash));
    svc.send(Cmd::ScanFolder(f0.id));
    let d = wait(Duration::from_secs(40), || {
        find(&rows(&db), &p11).is_some_and(|c| c.availability == 1)
    });
    rep.add("S11-manual-rescan", d.is_some(), "indexed");

    // S12 simulated loss of events: the notifications are discarded, one reconciling scan finds the file
    drop(w);
    w = Watcher::start(svc.cmd_sender(), None, opts(true)).unwrap();
    w.set_folders(folders(&db));
    wait(Duration::from_secs(5), || w.status().os_watches >= 1);
    let p12 = root.join("lost_events.mp4");
    std::fs::copy(&sample, &p12).unwrap();
    tracked.push((p12.clone(), sample_hash));
    let t = Instant::now();
    let d = wait(Duration::from_secs(60), || {
        find(&rows(&db), &p12).is_some_and(|c| c.availability == 1 && c.meta_state == 1)
    });
    rep.add(
        "S12-lost-events",
        d.is_some() && w.status().reconciles >= 1,
        format!(
            "found by the reconciling scan in {} ms (reconciles {}, targeted updates {})",
            d.map_or(-1, |_| t.elapsed().as_millis() as i64),
            w.status().reconciles,
            w.status().ingest_batches
        ),
    );

    // S13 stopping releases everything
    let t = Instant::now();
    drop(w);
    rep.add(
        "S13-stop-releases",
        t.elapsed() < Duration::from_secs(5),
        format!("watcher dropped in {} ms", t.elapsed().as_millis()),
    );

    // S14 the originals were never touched
    let changed: Vec<String> = tracked
        .iter()
        .filter(|(p, h)| p.exists() && fnv(p) != *h)
        .map(|(p, _)| p.display().to_string())
        .collect();
    rep.add(
        "S14-originals-untouched",
        changed.is_empty(),
        format!(
            "{} tracked files re-hashed, changed: {}",
            tracked.iter().filter(|(p, _)| p.exists()).count(),
            changed.len()
        ),
    );

    drop(svc);
    let _ = std::fs::remove_dir_all(&base);
    let failed: Vec<&str> = rep
        .0
        .iter()
        .filter(|r| r.1 == "FAIL")
        .map(|r| r.0.as_str())
        .collect();
    assert!(failed.is_empty(), "failed scenarios: {failed:?}");
}
