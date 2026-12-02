//! Thumbnails: a byte-bounded disk cache and a request service with a bounded queue, bounded concurrency, visible-first priority and
//! cancellation of work that is no longer wanted.
//!
//! The service is generator-agnostic (`ThumbGenerator`): the decoder lives in the application (Media Foundation today), so a different backend
//! changes nothing here and nothing in the stored data. A thumbnail is a small RGB24 image (160×90 = 43 200 bytes); the on-disk file carries
//! a header, is written to a temporary name and renamed (a crash never leaves a half-written thumbnail), and is keyed by clip id + file size +
//! modification time, so a changed file can never show a stale picture.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Default thumbnail size.
pub const THUMB_W: u32 = 160;
/// Default thumbnail height.
pub const THUMB_H: u32 = 90;

/// A decoded thumbnail (RGB, 3 bytes per pixel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// `w * h * 3` bytes.
    pub rgb: Vec<u8>,
}

impl Thumb {
    /// Size of the pixel data.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.rgb.len()
    }
}

const MAGIC: &[u8; 4] = b"MFTH";
const VERSION: u32 = 1;
const HEADER: usize = 20;
const MAX_DIM: u32 = 512;

fn encode(t: &Thumb) -> Vec<u8> {
    let mut v = Vec::with_capacity(HEADER + t.rgb.len());
    v.extend_from_slice(MAGIC);
    v.extend_from_slice(&VERSION.to_le_bytes());
    v.extend_from_slice(&t.w.to_le_bytes());
    v.extend_from_slice(&t.h.to_le_bytes());
    v.extend_from_slice(&u32::try_from(t.rgb.len()).unwrap_or(0).to_le_bytes());
    v.extend_from_slice(&t.rgb);
    v
}

fn decode(b: &[u8]) -> Option<Thumb> {
    if b.len() < HEADER || &b[..4] != MAGIC {
        return None;
    }
    let u = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let (ver, w, h, len) = (u(4), u(8), u(12), u(16));
    if ver != VERSION || w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM {
        return None;
    }
    let want = (w as usize) * (h as usize) * 3;
    (len as usize == want && b.len() == HEADER + want).then(|| Thumb {
        w,
        h,
        rgb: b[HEADER..].to_vec(),
    })
}

/// Cache key of a clip's thumbnail: changes whenever the file changes.
#[must_use]
pub fn thumb_key(uid: &str, size: i64, modified_ms: Option<i64>) -> String {
    format!("{uid}-{size:x}-{:x}.mft", modified_ms.unwrap_or(0))
}

#[derive(Debug, Default)]
struct DiskIndex {
    files: HashMap<String, (u64, u64)>, // name -> (bytes, last-use stamp)
    total: u64,
    stamp: u64,
}

/// Byte-bounded thumbnail cache on disk (least recently used entries are removed first).
#[derive(Debug)]
pub struct ThumbCache {
    dir: PathBuf,
    max_bytes: u64,
    idx: Mutex<DiskIndex>,
    tmp_counter: AtomicU64,
    /// Entries removed because the limit was exceeded.
    pub evicted: AtomicU64,
    /// Corrupt files removed on read.
    pub corrupt: AtomicU64,
    /// Names of the entries that were on disk when the cache was opened (bounded by the disk limit); used to tell a re-decode of a
    /// thumbnail that was already stored from the first decode of a clip that was never visited before.
    present_at_open: std::collections::HashSet<String>,
}

impl ThumbCache {
    /// Opens the cache directory (created if needed), removes leftovers of interrupted writes and indexes the existing files.
    ///
    /// # Errors
    /// I/O errors creating or reading the directory.
    pub fn open(dir: &Path, max_bytes: u64) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let mut idx = DiskIndex::default();
        let mut entries: Vec<(String, u64, std::time::SystemTime)> = Vec::new();
        for e in std::fs::read_dir(dir)? {
            let Ok(e) = e else { continue };
            let Ok(md) = e.metadata() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if !md.is_file() {
                continue;
            }
            if name.ends_with(".tmp") {
                let _ = std::fs::remove_file(e.path());
                continue;
            }
            if name.ends_with(".mft") {
                entries.push((
                    name,
                    md.len(),
                    md.modified().unwrap_or(std::time::UNIX_EPOCH),
                ));
            }
        }
        entries.sort_by_key(|e| e.2); // oldest first = smallest stamp
        for (name, len, _) in entries {
            idx.stamp += 1;
            idx.total += len;
            idx.files.insert(name, (len, idx.stamp));
        }
        let mut c = Self {
            dir: dir.to_path_buf(),
            max_bytes,
            idx: Mutex::new(idx),
            tmp_counter: AtomicU64::new(0),
            evicted: AtomicU64::new(0),
            corrupt: AtomicU64::new(0),
            present_at_open: std::collections::HashSet::new(),
        };
        c.evict();
        c.present_at_open = c
            .idx
            .lock()
            .map(|i| i.files.keys().cloned().collect())
            .unwrap_or_default();
        Ok(c)
    }

    /// True when an entry with this key was on disk at the moment the cache was opened.
    #[must_use]
    pub fn was_present_at_open(&self, key: &str) -> bool {
        self.present_at_open.contains(key)
    }

    /// Bytes currently stored.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.idx.lock().map_or(0, |i| i.total)
    }

    /// Number of files stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.idx.lock().map_or(0, |i| i.files.len())
    }

    /// True when empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The byte limit.
    #[must_use]
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// Reads a thumbnail; a corrupt or truncated file is deleted and reported as a miss.
    pub fn get(&self, key: &str) -> Option<Thumb> {
        {
            let mut i = self.idx.lock().ok()?;
            if !i.files.contains_key(key) {
                return None;
            }
            i.stamp += 1;
            let s = i.stamp;
            if let Some(e) = i.files.get_mut(key) {
                e.1 = s;
            }
        }
        let bytes = std::fs::read(self.dir.join(key)).ok();
        match bytes.as_deref().and_then(decode) {
            Some(t) => Some(t),
            None => {
                self.remove(key);
                self.corrupt.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Stores a thumbnail atomically (temporary file + rename) and evicts old entries when the limit is exceeded.
    ///
    /// # Errors
    /// I/O errors (the cache is an optimisation: callers may ignore them).
    pub fn put(&self, key: &str, t: &Thumb) -> std::io::Result<()> {
        let data = encode(t);
        let n = self.tmp_counter.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .dir
            .join(format!("{key}.{}.{n}.tmp", std::process::id()));
        std::fs::write(&tmp, &data)?;
        if let Err(e) = std::fs::rename(&tmp, self.dir.join(key)) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        if let Ok(mut i) = self.idx.lock() {
            i.stamp += 1;
            let s = i.stamp;
            let len = data.len() as u64;
            if let Some(old) = i.files.insert(key.to_string(), (len, s)) {
                i.total = i.total.saturating_sub(old.0);
            }
            i.total += len;
        }
        self.evict();
        Ok(())
    }

    /// Removes one entry.
    pub fn remove(&self, key: &str) {
        let _ = std::fs::remove_file(self.dir.join(key));
        if let Ok(mut i) = self.idx.lock()
            && let Some(old) = i.files.remove(key)
        {
            i.total = i.total.saturating_sub(old.0);
        }
    }

    /// Deletes every cached thumbnail (and leftovers of interrupted writes) and returns `(files, bytes)` removed. Only files that this cache
    /// creates (`*.mft`, `*.tmp`) are touched; the cache is disposable, nothing else in the directory and no user data is affected. Entries that
    /// are needed again are simply decoded again.
    pub fn clear(&self) -> (usize, u64) {
        let (mut files, mut bytes) = (0usize, 0u64);
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !(name.ends_with(".mft") || name.ends_with(".tmp")) {
                    continue;
                }
                let Ok(md) = e.metadata() else { continue };
                if md.is_file() && std::fs::remove_file(e.path()).is_ok() {
                    files += 1;
                    bytes += md.len();
                }
            }
        }
        if let Ok(mut i) = self.idx.lock() {
            i.files.clear();
            i.total = 0;
        }
        (files, bytes)
    }

    /// Removes every entry of a clip that does not match the current key (a changed file leaves nothing stale on disk).
    pub fn remove_stale(&self, uid: &str, current_key: &str) -> usize {
        let prefix = format!("{uid}-");
        let stale: Vec<String> = self
            .idx
            .lock()
            .map(|i| {
                i.files
                    .keys()
                    .filter(|k| k.starts_with(&prefix) && *k != current_key)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for k in &stale {
            self.remove(k);
        }
        stale.len()
    }

    fn evict(&self) {
        let Ok(mut i) = self.idx.lock() else { return };
        if i.total <= self.max_bytes {
            return;
        }
        // evict down to 90 % of the limit in one pass, least recently used first
        let target = self.max_bytes / 10 * 9;
        let mut order: Vec<(u64, String)> = i.files.iter().map(|(k, v)| (v.1, k.clone())).collect();
        order.sort_unstable();
        for (_, k) in order {
            if i.total <= target {
                break;
            }
            if let Some(old) = i.files.remove(&k) {
                i.total = i.total.saturating_sub(old.0);
                let _ = std::fs::remove_file(self.dir.join(&k));
                self.evicted.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// Produces a thumbnail for a media file (implemented by the application's media backend).
pub trait ThumbGenerator: Send + Sync {
    /// Decodes a representative frame scaled to at most `max` (width, height).
    ///
    /// # Errors
    /// A message for the user/log; the clip then shows a placeholder.
    fn generate(&self, path: &Path, max: (u32, u32)) -> std::result::Result<Thumb, String>;

    /// Called on the worker thread after it has been idle for `ThumbConfig::idle_release` (no request waiting). The backend should release
    /// everything it keeps for the next request (devices, decoder pools): measured cost of keeping them is hundreds of MiB per worker.
    fn idle(&self) {}
}

/// One thumbnail the UI wants.
#[derive(Debug, Clone)]
pub struct ThumbWant {
    /// Clip id (echoed in the result).
    pub id: i64,
    /// Cache key (`thumb_key`).
    pub key: String,
    /// File to decode when the cache misses.
    pub path: PathBuf,
}

/// A finished request.
#[derive(Debug)]
pub struct ThumbResult {
    /// Clip id.
    pub id: i64,
    /// Cache key.
    pub key: String,
    /// The thumbnail or the failure reason.
    pub result: std::result::Result<Thumb, String>,
    /// Came from the disk cache (no decoding).
    pub from_cache: bool,
}

/// Counters of the service.
#[derive(Debug, Default)]
pub struct ThumbStats {
    /// Thumbnails decoded by the generator.
    pub generated: AtomicU64,
    /// Requests served from the disk cache.
    pub cache_hits: AtomicU64,
    /// Generator failures.
    pub failed: AtomicU64,
    /// Queued requests dropped because the UI no longer wanted them.
    pub cancelled_in_queue: AtomicU64,
    /// Finished results dropped because the UI no longer wanted them.
    pub stale_results: AtomicU64,
    /// Requests dropped because the queue was full.
    pub overflow: AtomicU64,
    /// Most requests ever in flight at the same time.
    pub max_in_flight: AtomicU64,
    /// Decodes of a thumbnail that was already on disk when the cache was opened (it was evicted, corrupt or had to be refreshed).
    pub redecoded_present_at_open: AtomicU64,
}

/// Limits of the service.
#[derive(Debug, Clone)]
pub struct ThumbConfig {
    /// Worker threads (decoding concurrency). Every worker that decodes video owns a graphics device and a hardware decoder (about +230 MiB
    /// private memory each at 1080p, more for larger frames; Task 010, docs/PERFORMANCE.md), so the default is 1; 2 is about 1.5x faster at roughly
    /// twice the memory.
    pub workers: usize,
    /// Longest request queue.
    pub queue_max: usize,
    /// Finished results waiting for the UI (workers pause when it is full).
    pub result_max: usize,
    /// Thumbnail size.
    pub size: (u32, u32),
    /// Failed keys remembered so that a broken file is not decoded again on every scroll.
    pub failed_memory: usize,
    /// A worker that found nothing to do for this long calls `ThumbGenerator::idle` once (`None` = never).
    pub idle_release: Option<Duration>,
}

impl Default for ThumbConfig {
    fn default() -> Self {
        Self {
            workers: 1,
            queue_max: 256,
            result_max: 64,
            size: (THUMB_W, THUMB_H),
            failed_memory: 4096,
            idle_release: Some(Duration::from_secs(3)),
        }
    }
}

#[derive(Default)]
struct Shared {
    queue: VecDeque<ThumbWant>,
    wanted: HashSet<String>,
    in_flight: HashSet<String>,
    results: VecDeque<ThumbResult>,
    failed: HashSet<String>,
}

struct Inner {
    st: Mutex<Shared>,
    cv: Condvar,
    cfg: ThumbConfig,
    cache: Arc<ThumbCache>,
    generator: Arc<dyn ThumbGenerator>,
    stats: ThumbStats,
    stop: AtomicBool,
}

/// The thumbnail service.
pub struct ThumbService {
    inner: Arc<Inner>,
    threads: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for ThumbService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbService")
            .field("workers", &self.threads.len())
            .finish_non_exhaustive()
    }
}

impl ThumbService {
    /// Starts the workers.
    #[must_use]
    pub fn start(
        cfg: ThumbConfig,
        cache: Arc<ThumbCache>,
        generator: Arc<dyn ThumbGenerator>,
    ) -> Self {
        let inner = Arc::new(Inner {
            st: Mutex::new(Shared::default()),
            cv: Condvar::new(),
            cfg: cfg.clone(),
            cache,
            generator,
            stats: ThumbStats::default(),
            stop: AtomicBool::new(false),
        });
        let threads = (0..cfg.workers.clamp(1, 8))
            .filter_map(|k| {
                let i = Arc::clone(&inner);
                std::thread::Builder::new()
                    .name(format!("mf-thumb-{k}"))
                    .spawn(move || worker(&i))
                    .ok()
            })
            .collect();
        Self { inner, threads }
    }

    /// Replaces the set of wanted thumbnails (most important first: the visible cards). Anything queued that is no longer in the list is
    /// cancelled; keys already in flight or already failed are not queued again. Never blocks.
    pub fn want(&self, list: &[ThumbWant]) {
        let Ok(mut s) = self.inner.st.lock() else {
            return;
        };
        let max = self.inner.cfg.queue_max;
        let new_wanted: HashSet<String> = list.iter().map(|w| w.key.clone()).collect();
        let before = s.queue.len();
        s.queue.retain(|w| new_wanted.contains(&w.key));
        self.inner
            .stats
            .cancelled_in_queue
            .fetch_add((before - s.queue.len()) as u64, Ordering::Relaxed);
        // queue order follows the caller's priority
        let mut ordered: VecDeque<ThumbWant> = VecDeque::with_capacity(list.len().min(max));
        for w in list {
            if s.in_flight.contains(&w.key)
                || s.failed.contains(&w.key)
                || s.results.iter().any(|r| r.key == w.key)
            {
                continue;
            }
            if ordered.len() >= max {
                self.inner.stats.overflow.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            ordered.push_back(w.clone());
        }
        s.queue = ordered;
        s.wanted = new_wanted;
        drop(s);
        self.inner.cv.notify_all();
    }

    /// Takes finished results (at most `limit`).
    pub fn poll(&self, limit: usize) -> Vec<ThumbResult> {
        let Ok(mut s) = self.inner.st.lock() else {
            return Vec::new();
        };
        let n = limit.min(s.results.len());
        let out: Vec<ThumbResult> = s.results.drain(..n).collect();
        drop(s);
        if !out.is_empty() {
            self.inner.cv.notify_all();
        }
        out
    }

    /// Requests waiting / being decoded / waiting for the UI.
    #[must_use]
    pub fn load(&self) -> (usize, usize, usize) {
        self.inner.st.lock().map_or((0, 0, 0), |s| {
            (s.queue.len(), s.in_flight.len(), s.results.len())
        })
    }

    /// Counters.
    #[must_use]
    pub fn stats(&self) -> &ThumbStats {
        &self.inner.stats
    }

    /// The disk cache.
    #[must_use]
    pub fn cache(&self) -> &Arc<ThumbCache> {
        &self.inner.cache
    }
}

impl Drop for ThumbService {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
        self.inner.cv.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn worker(inner: &Inner) {
    // true while this worker has decoded something since it last released its backend resources
    let mut dirty = false;
    loop {
        // take the next wanted request (waits when the queue is empty or the result queue is full)
        let want = {
            let Ok(mut s) = inner.st.lock() else { return };
            loop {
                if inner.stop.load(Ordering::Relaxed) {
                    return;
                }
                // room is reserved for work in flight too, so the result queue can never exceed `result_max`
                if s.results.len() + s.in_flight.len() < inner.cfg.result_max
                    && let Some(w) = s.queue.pop_front()
                {
                    s.in_flight.insert(w.key.clone());
                    let n = s.in_flight.len() as u64;
                    inner.stats.max_in_flight.fetch_max(n, Ordering::Relaxed);
                    break w;
                }
                match (dirty, inner.cfg.idle_release) {
                    (true, Some(after)) => {
                        let (g, timeout) = match inner.cv.wait_timeout(s, after) {
                            Ok(r) => r,
                            Err(_) => return,
                        };
                        s = g;
                        if timeout.timed_out() && s.queue.is_empty() {
                            // nothing arrived for `after`: let the backend give its memory back (outside the lock)
                            drop(s);
                            inner.generator.idle();
                            dirty = false;
                            s = match inner.st.lock() {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                    }
                    _ => {
                        s = match inner.cv.wait(s) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                    }
                }
            }
        };
        dirty = true;
        let (result, from_cache) = if let Some(t) = inner.cache.get(&want.key) {
            inner.stats.cache_hits.fetch_add(1, Ordering::Relaxed);
            (Ok(t), true)
        } else {
            if inner.cache.was_present_at_open(&want.key) {
                inner
                    .stats
                    .redecoded_present_at_open
                    .fetch_add(1, Ordering::Relaxed);
            }
            match inner.generator.generate(&want.path, inner.cfg.size) {
                Ok(t) => {
                    inner.stats.generated.fetch_add(1, Ordering::Relaxed);
                    let _ = inner.cache.put(&want.key, &t);
                    (Ok(t), false)
                }
                Err(e) => {
                    inner.stats.failed.fetch_add(1, Ordering::Relaxed);
                    (Err(e), false)
                }
            }
        };
        let Ok(mut s) = inner.st.lock() else { return };
        s.in_flight.remove(&want.key);
        if result.is_err() {
            if s.failed.len() >= inner.cfg.failed_memory {
                s.failed.clear();
            }
            s.failed.insert(want.key.clone());
        }
        if s.wanted.contains(&want.key) || result.is_err() {
            s.results.push_back(ThumbResult {
                id: want.id,
                key: want.key,
                result,
                from_cache,
            });
        } else {
            // scrolled away while it was being decoded: the picture is on disk for later, the UI is not bothered
            inner.stats.stale_results.fetch_add(1, Ordering::Relaxed);
        }
    }
}
