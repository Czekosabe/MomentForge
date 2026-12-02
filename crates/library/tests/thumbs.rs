//! Thumbnail cache and service (LIB-11): byte limit, safe writes, corruption, invalidation, bounded queue and concurrency, priority, cancellation.

mod common;

use common::TestDir;
use library::thumbs::{
    Thumb, ThumbCache, ThumbConfig, ThumbGenerator, ThumbService, ThumbWant, thumb_key,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn thumb(seed: u8) -> Thumb {
    Thumb {
        w: 160,
        h: 90,
        rgb: vec![seed; 160 * 90 * 3],
    }
}

#[derive(Default)]
struct Fake {
    calls: AtomicU64,
    running: AtomicUsize,
    max_running: AtomicUsize,
    delay_ms: u64,
    fail_names: Vec<String>,
    order: std::sync::Mutex<Vec<String>>,
}

impl ThumbGenerator for Fake {
    fn generate(&self, path: &Path, _max: (u32, u32)) -> Result<Thumb, String> {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_running.fetch_max(now, Ordering::SeqCst);
        self.calls.fetch_add(1, Ordering::SeqCst);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if let Ok(mut o) = self.order.lock() {
            o.push(name.clone());
        }
        std::thread::sleep(Duration::from_millis(self.delay_ms));
        self.running.fetch_sub(1, Ordering::SeqCst);
        if self.fail_names.contains(&name) {
            return Err("cannot decode".into());
        }
        Ok(thumb(name.bytes().next().unwrap_or(0)))
    }
}

fn wants(prefix: &str, n: usize) -> Vec<ThumbWant> {
    (0..n)
        .map(|i| ThumbWant {
            id: i as i64,
            key: format!("{prefix}{i}-1-1.mft"),
            path: PathBuf::from(format!("{prefix}{i}.mp4")),
        })
        .collect()
}

fn wait_until(mut cond: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn disk_cache_round_trip_corruption_and_leftovers() {
    let t = TestDir::new("th-cache");
    let dir = t.join("thumbs");
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("abc.1.1.tmp"), b"half written").expect("tmp");
    let c = ThumbCache::open(&dir, 10_000_000).expect("open");
    assert!(
        !dir.join("abc.1.1.tmp").exists(),
        "leftovers of an interrupted write are removed at start"
    );
    let k = thumb_key("uid1", 1234, Some(99));
    assert!(c.get(&k).is_none());
    c.put(&k, &thumb(7)).expect("put");
    assert_eq!(c.get(&k), Some(thumb(7)));
    assert_eq!(c.total_bytes(), 20 + 43_200);
    // truncated file → miss, removed, counted
    let f = dir.join(&k);
    let bytes = std::fs::read(&f).expect("read");
    std::fs::write(&f, &bytes[..bytes.len() - 5]).expect("truncate");
    assert!(c.get(&k).is_none());
    assert!(!f.exists());
    assert_eq!(c.corrupt.load(Ordering::Relaxed), 1);
    assert_eq!(c.total_bytes(), 0);
    // garbage with the right size is rejected by the header check
    c.put(&k, &thumb(7)).expect("put");
    let mut g = std::fs::read(&f).expect("read");
    g[0] = b'X';
    std::fs::write(&f, g).expect("garble");
    assert!(c.get(&k).is_none());
    // a new key for the same clip (file changed) leaves nothing stale behind
    let k2 = thumb_key("uid1", 1234, Some(100));
    c.put(&thumb_key("uid1", 1234, Some(99)), &thumb(1))
        .expect("old");
    c.put(&k2, &thumb(2)).expect("new");
    assert_eq!(c.remove_stale("uid1", &k2), 1);
    assert!(c.get(&thumb_key("uid1", 1234, Some(99))).is_none());
    assert_eq!(c.get(&k2), Some(thumb(2)));
    // reopening indexes what is on disk
    drop(c);
    let c = ThumbCache::open(&dir, 10_000_000).expect("reopen");
    assert_eq!(c.len(), 1);
    assert_eq!(c.get(&k2), Some(thumb(2)));
}

#[test]
fn disk_cache_stays_under_its_byte_limit_and_evicts_least_recently_used() {
    let t = TestDir::new("th-limit");
    let limit = 20 * 43_220u64; // 20 thumbnails
    let c = ThumbCache::open(&t.join("thumbs"), limit).expect("open");
    for i in 0..60u8 {
        c.put(&format!("k{i}.mft"), &thumb(i)).expect("put");
        assert!(
            c.total_bytes() <= limit,
            "never above the limit (after put {i}: {})",
            c.total_bytes()
        );
        if i >= 5 {
            let _ = c.get("k0.mft"); // k0 stays in use
        }
    }
    assert!(c.evicted.load(Ordering::Relaxed) >= 40);
    assert!(
        c.get("k0.mft").is_some(),
        "the entry that is read regularly survives"
    );
    assert!(
        c.get("k1.mft").is_none(),
        "an old entry that is never read is gone"
    );
    let on_disk: u64 = std::fs::read_dir(t.join("thumbs"))
        .expect("dir")
        .flatten()
        .map(|e| e.metadata().map_or(0, |m| m.len()))
        .sum();
    assert!(
        on_disk <= limit,
        "the directory really is within the limit: {on_disk}"
    );
}

#[test]
fn service_bounds_concurrency_queue_and_results() {
    let t = TestDir::new("th-bounds");
    let cache = Arc::new(ThumbCache::open(&t.join("thumbs"), 50_000_000).expect("cache"));
    let gen_ = Arc::new(Fake {
        delay_ms: 30,
        ..Fake::default()
    });
    let cfg = ThumbConfig {
        workers: 2,
        queue_max: 10,
        result_max: 4,
        ..ThumbConfig::default()
    };
    let svc = ThumbService::start(cfg, cache, gen_.clone());
    svc.want(&wants("a", 100));
    // nobody polls: the workers must stop once the result queue is full
    std::thread::sleep(Duration::from_millis(600));
    let (queued, in_flight, ready) = svc.load();
    assert!(queued <= 10, "queue bounded: {queued}");
    assert!(ready <= 4, "results bounded: {ready}");
    assert!(
        gen_.calls.load(Ordering::SeqCst) <= 4 + 2,
        "decoding paused while the UI is not collecting: {}",
        gen_.calls.load(Ordering::SeqCst)
    );
    assert!(in_flight <= 2);
    assert!(
        gen_.max_running.load(Ordering::SeqCst) <= 2,
        "concurrency bound"
    );
    assert_eq!(
        svc.stats().overflow.load(Ordering::Relaxed),
        90,
        "requests beyond the queue limit are dropped, not buffered"
    );
    // collecting lets the work continue
    let got = svc.poll(100);
    assert!(!got.is_empty());
}

#[test]
fn service_decodes_visible_first_and_cancels_what_scrolled_away() {
    let t = TestDir::new("th-prio");
    let cache = Arc::new(ThumbCache::open(&t.join("thumbs"), 50_000_000).expect("cache"));
    let gen_ = Arc::new(Fake {
        delay_ms: 40,
        ..Fake::default()
    });
    let svc = ThumbService::start(
        ThumbConfig {
            workers: 1,
            ..ThumbConfig::default()
        },
        cache,
        gen_.clone(),
    );
    svc.want(&wants("old", 50));
    std::thread::sleep(Duration::from_millis(60)); // the first one is in flight
    // the user scrolled: a different set of cards is visible now, in priority order
    let fresh = wants("new", 6);
    svc.want(&fresh);
    let mut got: Vec<String> = Vec::new();
    assert!(wait_until(|| {
        got.extend(svc.poll(100).into_iter().map(|r| r.key));
        got.iter().filter(|k| k.starts_with("new")).count() == 6
    }));
    let st = svc.stats();
    assert!(
        st.cancelled_in_queue.load(Ordering::Relaxed) >= 40,
        "queued work for cards that are gone was cancelled: {}",
        st.cancelled_in_queue.load(Ordering::Relaxed)
    );
    assert!(
        gen_.calls.load(Ordering::SeqCst) <= 1 + 6 + 1,
        "only the in-flight old card plus the new ones were decoded: {}",
        gen_.calls.load(Ordering::SeqCst)
    );
    let order = gen_.order.lock().expect("order").clone();
    let new_order: Vec<&String> = order.iter().filter(|n| n.starts_with("new")).collect();
    assert_eq!(
        new_order.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        [
            "new0.mp4", "new1.mp4", "new2.mp4", "new3.mp4", "new4.mp4", "new5.mp4"
        ],
        "priority order is the caller's order"
    );
    // the stale in-flight result is not delivered to the UI
    assert!(
        !got.iter()
            .any(|k| k.starts_with("old1") || k.starts_with("old2"))
    );
}

#[test]
fn service_uses_the_disk_cache_and_does_not_retry_failures() {
    let t = TestDir::new("th-disk");
    let cache = Arc::new(ThumbCache::open(&t.join("thumbs"), 50_000_000).expect("cache"));
    let gen1 = Arc::new(Fake {
        fail_names: vec!["a2.mp4".into()],
        ..Fake::default()
    });
    let list = wants("a", 5);
    {
        let svc = ThumbService::start(ThumbConfig::default(), cache.clone(), gen1.clone());
        svc.want(&list);
        let mut n = 0;
        assert!(wait_until(|| {
            n += svc.poll(100).len();
            n == 5
        }));
        assert_eq!(gen1.calls.load(Ordering::SeqCst), 5);
        // asking again while the failure is remembered does not decode a2 again
        svc.want(&list);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            gen1.calls.load(Ordering::SeqCst),
            5 + 4 - 4,
            "the four good ones are served from the disk cache, the broken one is not retried"
        );
        assert_eq!(svc.stats().failed.load(Ordering::Relaxed), 1);
    }
    // a new service (new session) finds the four good thumbnails on disk: no decoding at all for them
    let gen2 = Arc::new(Fake::default());
    let svc = ThumbService::start(ThumbConfig::default(), cache.clone(), gen2.clone());
    svc.want(&[
        list[0].clone(),
        list[1].clone(),
        list[3].clone(),
        list[4].clone(),
    ]);
    let mut got = Vec::new();
    assert!(wait_until(|| {
        got.extend(svc.poll(100));
        got.len() == 4
    }));
    assert!(got.iter().all(|r| r.from_cache && r.result.is_ok()));
    assert_eq!(gen2.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn cache_remembers_which_entries_were_on_disk_at_open() {
    let t = TestDir::new("th-present");
    let dir = t.join("thumbs");
    let k_old = thumb_key("uid-old", 10, Some(1));
    let k_new = thumb_key("uid-new", 20, Some(2));
    {
        let c = ThumbCache::open(&dir, 10_000_000).expect("open");
        assert!(!c.was_present_at_open(&k_old));
        c.put(&k_old, &thumb(1)).expect("put");
        assert!(
            !c.was_present_at_open(&k_old),
            "written after open: not part of the start snapshot"
        );
    }
    let c = ThumbCache::open(&dir, 10_000_000).expect("reopen");
    assert!(c.was_present_at_open(&k_old));
    c.put(&k_new, &thumb(2)).expect("put");
    assert!(!c.was_present_at_open(&k_new));
}

#[derive(Default)]
struct IdleFake {
    calls: AtomicU64,
    idles: AtomicU64,
}

impl ThumbGenerator for IdleFake {
    fn generate(&self, _path: &Path, _max: (u32, u32)) -> Result<Thumb, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
        Ok(thumb(1))
    }
    fn idle(&self) {
        self.idles.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn idle_hook_runs_after_work_once_per_worker_and_never_while_busy() {
    let t = TestDir::new("th-idle");
    let cache = Arc::new(ThumbCache::open(&t.join("thumbs"), 10_000_000).expect("open"));
    let g = Arc::new(IdleFake::default());
    let svc = ThumbService::start(
        ThumbConfig {
            workers: 2,
            idle_release: Some(Duration::from_millis(150)),
            ..ThumbConfig::default()
        },
        cache,
        g.clone(),
    );
    // workers that never decoded anything have nothing to release
    std::thread::sleep(Duration::from_millis(450));
    assert_eq!(g.idles.load(Ordering::SeqCst), 0, "hook without prior work");
    svc.want(&wants("w", 8));
    assert!(wait_until(|| g.calls.load(Ordering::SeqCst) == 8));
    assert_eq!(
        g.idles.load(Ordering::SeqCst),
        0,
        "hook while requests were still flowing"
    );
    assert!(wait_until(|| g.idles.load(Ordering::SeqCst) >= 1));
    std::thread::sleep(Duration::from_millis(500));
    let n = g.idles.load(Ordering::SeqCst);
    assert!(
        (1..=2).contains(&n),
        "at most once per worker that worked, got {n}"
    );
    // more work wakes the workers again and arms the hook again
    svc.want(&wants("x", 4));
    assert!(wait_until(|| g.calls.load(Ordering::SeqCst) == 12));
    assert!(wait_until(|| g.idles.load(Ordering::SeqCst) > n));
}

#[test]
fn idle_release_can_be_disabled() {
    let t = TestDir::new("th-idle-off");
    let cache = Arc::new(ThumbCache::open(&t.join("thumbs"), 10_000_000).expect("open"));
    let g = Arc::new(IdleFake::default());
    let svc = ThumbService::start(
        ThumbConfig {
            workers: 1,
            idle_release: None,
            ..ThumbConfig::default()
        },
        cache,
        g.clone(),
    );
    svc.want(&wants("w", 3));
    assert!(wait_until(|| g.calls.load(Ordering::SeqCst) == 3));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(g.idles.load(Ordering::SeqCst), 0);
}

// ---- LIB-22 / LIB-23 (Task 010) -------------------------------------------------------------------------------------------------------------

#[test]
fn clearing_the_cache_removes_only_thumbnails_and_never_touches_user_data() {
    let t = TestDir::new("th-clear");
    // the data root as the application lays it out: database next to the (disposable) cache
    let db = t.join("db").join("library.db");
    let media = t.join("media");
    std::fs::create_dir_all(&media).expect("mkdir");
    std::fs::write(media.join("a.mp4"), common::good_mp4(60)).expect("clip");
    common::set_age(&media.join("a.mp4"), 3600);
    let mut lib = library::Library::open(&db).expect("open");
    let f = lib.add_folder(&media, true, None).expect("add");
    lib.scan_folder(
        f.id,
        &library::ScanOptions::default(),
        &media_core::budget::CancelToken::new(),
        &mut |_| {},
    )
    .expect("scan");
    let id = library::query::Reader::open(&db)
        .expect("reader")
        .page(&library::query::ClipQuery::default(), 0, 10)
        .expect("page")[0]
        .id;
    lib.set_favorite(id, true).expect("fav");

    let dir = t.join("thumbs");
    let c = ThumbCache::open(&dir, 10_000_000).expect("cache");
    for i in 0..5u8 {
        c.put(&format!("k{i}.mft"), &thumb(i)).expect("put");
    }
    std::fs::write(dir.join("zzz.1.1.tmp"), b"half").expect("leftover");
    std::fs::write(dir.join("README.txt"), b"not ours").expect("foreign file");
    let (files, bytes) = c.clear();
    assert_eq!((files, bytes), (6, 5 * 43_220 + 4));
    assert!(c.is_empty());
    assert_eq!(c.total_bytes(), 0);
    assert!(c.get("k0.mft").is_none());
    assert!(
        dir.join("README.txt").exists(),
        "foreign files are left alone"
    );
    // the cache keeps working after the clear, and the database and the favourite are untouched
    c.put("k9.mft", &thumb(9)).expect("put after clear");
    assert_eq!(c.get("k9.mft"), Some(thumb(9)));
    assert!(db.exists());
    let after = library::query::Reader::open(&db)
        .expect("reader")
        .page(&library::query::ClipQuery::default(), 0, 10)
        .expect("page");
    assert!(after[0].favorite);
    assert!(media.join("a.mp4").exists());
}

#[test]
fn a_failed_write_is_reported_and_leaves_the_cache_consistent() {
    let t = TestDir::new("th-nospace");
    let dir = t.join("thumbs");
    let c = ThumbCache::open(&dir, 10_000_000).expect("cache");
    c.put("good.mft", &thumb(1)).expect("put");
    let total = c.total_bytes();
    // a directory occupies the target name: the final rename fails like a write that cannot complete (full disk, locked file)
    std::fs::create_dir_all(dir.join("blocked.mft").join("sub")).expect("blocker");
    assert!(c.put("blocked.mft", &thumb(2)).is_err());
    assert_eq!(c.total_bytes(), total, "a failed write is not counted");
    assert_eq!(c.len(), 1);
    assert!(
        std::fs::read_dir(&dir)
            .expect("dir")
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")),
        "no temporary file is left behind"
    );
    assert_eq!(c.get("good.mft"), Some(thumb(1)), "other entries are fine");
    // a cache directory that cannot be created is an error at open, never a panic
    let file = t.join("not-a-dir");
    std::fs::write(&file, b"x").expect("file");
    assert!(ThumbCache::open(&file.join("thumbs"), 1000).is_err());
}

#[test]
fn a_cache_already_over_a_smaller_limit_shrinks_at_open() {
    let t = TestDir::new("th-shrink");
    let dir = t.join("thumbs");
    {
        let c = ThumbCache::open(&dir, 100 * 43_220).expect("big");
        for i in 0..30u8 {
            c.put(&format!("k{i}.mft"), &thumb(i)).expect("put");
        }
    }
    let small = 10 * 43_220;
    let c = ThumbCache::open(&dir, small).expect("small");
    assert!(c.total_bytes() <= small);
    assert!(c.len() <= 10);
}
