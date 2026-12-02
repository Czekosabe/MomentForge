//! Thumbnail loading and a BYTE-BOUNDED texture cache for the UI performance proof of concept (Task 008, P01-H). EXPERIMENTAL; safe code only.
//!
//! The thumbnails come from a pre-generated atlas file (256 tiles of 160x90 RGBA): a worker reads a tile from DISK (real file I/O on a worker thread,
//! never on the UI thread). Bounds: at most `WORKERS` parallel reads, a request queue of at most `QUEUE_MAX` ids (the oldest request is dropped when
//! it is full), a result channel of 64, a texture cache limited in BYTES (least recently used entries that are not visible are evicted) and a
//! per-frame upload limit. Requests for ids that are no longer wanted (scrolled away, filter changed) are cancelled when a worker picks them up.

use eframe::egui;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, RwLock};

/// Thumbnail width.
pub const TW: usize = 160;
/// Thumbnail height.
pub const TH: usize = 90;
/// Bytes of one RGBA tile.
pub const TILE_BYTES: usize = TW * TH * 4;
/// Tiles in the atlas.
pub const ATLAS_TILES: usize = 256;
/// Parallel loader threads.
pub const WORKERS: usize = 4;
/// Maximum pending requests.
pub const QUEUE_MAX: usize = 512;

/// Creates the atlas file when it is missing or has the wrong size: tile `k` is a diagonal gradient whose hue depends on `k`, with a block pattern
/// that encodes `k` (so that two tiles are never identical).
pub fn ensure_atlas(path: &Path) -> std::io::Result<()> {
    let want = (TILE_BYTES * ATLAS_TILES) as u64;
    if std::fs::metadata(path).is_ok_and(|m| m.len() == want) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::io::BufWriter::new(File::create(path)?);
    let mut tile = vec![0u8; TILE_BYTES];
    for k in 0..ATLAS_TILES {
        for y in 0..TH {
            for x in 0..TW {
                let p = (y * TW + x) * 4;
                let t = (x + y) as f32 / (TW + TH) as f32;
                let hue = (k as f32 * 0.618_034).fract();
                let r = ((hue * std::f32::consts::TAU).sin() * 0.5 + 0.5) * (0.35 + 0.65 * t);
                let g = (((hue + 0.33) * std::f32::consts::TAU).sin() * 0.5 + 0.5)
                    * (0.35 + 0.65 * (1.0 - t));
                let b = (((hue + 0.66) * std::f32::consts::TAU).sin() * 0.5 + 0.5) * 0.8;
                let bit = (k >> (x / 20).min(7)) & 1;
                let mark = y < 8 && bit == 1;
                tile[p] = if mark { 255 } else { (r * 255.0) as u8 };
                tile[p + 1] = if mark { 255 } else { (g * 255.0) as u8 };
                tile[p + 2] = if mark { 255 } else { (b * 255.0) as u8 };
                tile[p + 3] = 255;
            }
        }
        f.write_all(&tile)?;
    }
    f.flush()
}

/// Counters of the loader (all atomics: read by the UI thread without locks).
#[derive(Debug, Default)]
pub struct ThumbStats {
    /// Tiles read from disk.
    pub loaded: AtomicU64,
    /// Requests dropped because the id was no longer wanted when a worker reached it.
    pub cancelled: AtomicU64,
    /// Requests dropped because the queue was full.
    pub queue_overflow: AtomicU64,
    /// Bytes read from disk.
    pub bytes_read: AtomicU64,
    /// Textures evicted from the cache.
    pub evicted: AtomicU64,
}

struct Loaded {
    id: u32,
    rgba: Vec<u8>,
}

struct Entry {
    tex: egui::TextureHandle,
    stamp: u64,
}

/// The cache + loader.
#[derive(Debug)]
pub struct Thumbs {
    cache: HashMap<u32, Entry>,
    bytes: usize,
    limit_bytes: usize,
    stamp: u64,
    queue: Arc<(Mutex<VecDeque<u32>>, Condvar)>,
    wanted: Arc<RwLock<HashSet<u32>>>,
    wanted_local: HashSet<u32>,
    pending: HashSet<u32>,
    rx: Receiver<Loaded>,
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
    /// Loader counters.
    pub stats: Arc<ThumbStats>,
    /// Textures uploaded (cumulative).
    pub uploaded: u64,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Entry(stamp {})", self.stamp)
    }
}

impl Thumbs {
    /// Starts `WORKERS` loader threads reading from `atlas`.
    pub fn new(atlas: PathBuf, limit_bytes: usize, delay_ms: u64) -> std::io::Result<Self> {
        ensure_atlas(&atlas)?;
        let queue: Arc<(Mutex<VecDeque<u32>>, Condvar)> =
            Arc::new((Mutex::new(VecDeque::new()), Condvar::new()));
        let wanted: Arc<RwLock<HashSet<u32>>> = Arc::new(RwLock::new(HashSet::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(ThumbStats::default());
        let (tx, rx) = sync_channel::<Loaded>(64);
        let mut threads = Vec::new();
        for n in 0..WORKERS {
            let (q, w, s, st, tx2, path) = (
                Arc::clone(&queue),
                Arc::clone(&wanted),
                Arc::clone(&stop),
                Arc::clone(&stats),
                tx.clone(),
                atlas.clone(),
            );
            threads.push(
                std::thread::Builder::new()
                    .name(format!("mf-thumb-{n}"))
                    .spawn(move || worker(&q, &w, &s, &st, &tx2, &path, delay_ms))?,
            );
        }
        Ok(Self {
            cache: HashMap::new(),
            bytes: 0,
            limit_bytes,
            stamp: 0,
            queue,
            wanted,
            wanted_local: HashSet::new(),
            pending: HashSet::new(),
            rx,
            stop,
            threads,
            stats,
            uploaded: 0,
        })
    }

    /// Bytes of textures held (RGBA).
    #[must_use]
    pub fn cache_bytes(&self) -> usize {
        self.bytes
    }

    /// Textures held.
    #[must_use]
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Requests queued or in flight.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Empties the cache and forgets pending work (a cold start).
    pub fn clear(&mut self) {
        self.cache.clear();
        self.bytes = 0;
        self.pending.clear();
        if let Ok(mut q) = self.queue.0.lock() {
            q.clear();
        }
        if let Ok(mut w) = self.wanted.write() {
            w.clear();
        }
        self.wanted_local.clear();
    }

    /// The texture of `id`, if loaded (marks it as recently used).
    pub fn get(&mut self, id: u32) -> Option<&egui::TextureHandle> {
        self.stamp += 1;
        let s = self.stamp;
        self.cache.get_mut(&id).map(|e| {
            e.stamp = s;
            &e.tex
        })
    }

    /// Tells the loader which ids are visible NOW (in priority order); everything else becomes cancellable. Missing ids are queued.
    pub fn want(&mut self, ids: &[u32]) {
        let set: HashSet<u32> = ids.iter().copied().collect();
        if set != self.wanted_local {
            if let Ok(mut w) = self.wanted.write() {
                w.clone_from(&set);
            }
            self.pending.retain(|i| set.contains(i));
            self.wanted_local = set;
        }
        let mut added = false;
        let (lock, cv) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            for &id in ids {
                if self.cache.contains_key(&id) || self.pending.contains(&id) {
                    continue;
                }
                if q.len() >= QUEUE_MAX {
                    q.pop_front();
                    self.stats.queue_overflow.fetch_add(1, Ordering::Relaxed);
                }
                q.push_back(id);
                self.pending.insert(id);
                added = true;
            }
        }
        if added {
            cv.notify_all();
        }
    }

    /// Uploads up to `max_uploads` loaded tiles as textures, evicts to the byte limit; returns the number uploaded. Requests a repaint while
    /// work remains.
    pub fn poll(&mut self, ctx: &egui::Context, max_uploads: usize) -> usize {
        let mut n = 0;
        while n < max_uploads {
            let Ok(l) = self.rx.try_recv() else { break };
            self.pending.remove(&l.id);
            if !self.wanted_local.contains(&l.id) || self.cache.contains_key(&l.id) {
                continue;
            }
            let img = egui::ColorImage::from_rgba_unmultiplied([TW, TH], &l.rgba);
            let tex = ctx.load_texture(format!("t{}", l.id), img, egui::TextureOptions::LINEAR);
            self.stamp += 1;
            self.bytes += TILE_BYTES;
            self.cache.insert(
                l.id,
                Entry {
                    tex,
                    stamp: self.stamp,
                },
            );
            self.uploaded += 1;
            n += 1;
        }
        while self.bytes > self.limit_bytes {
            let victim = self
                .cache
                .iter()
                .filter(|(id, _)| !self.wanted_local.contains(id))
                .min_by_key(|(_, e)| e.stamp)
                .map(|(id, _)| *id);
            let Some(v) = victim else { break };
            self.cache.remove(&v);
            self.bytes -= TILE_BYTES;
            self.stats.evicted.fetch_add(1, Ordering::Relaxed);
        }
        if n == max_uploads || !self.pending.is_empty() {
            ctx.request_repaint();
        }
        n
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.queue.1.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn worker(
    queue: &(Mutex<VecDeque<u32>>, Condvar),
    wanted: &RwLock<HashSet<u32>>,
    stop: &AtomicBool,
    stats: &ThumbStats,
    tx: &SyncSender<Loaded>,
    atlas: &Path,
    delay_ms: u64,
) {
    let Ok(mut file) = File::open(atlas) else {
        return;
    };
    loop {
        let id = {
            let (lock, cv) = queue;
            let Ok(mut q) = lock.lock() else { return };
            loop {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(id) = q.pop_back() {
                    // newest request first: what was scrolled into view last is what the user looks at
                    break id;
                }
                q = match cv.wait_timeout(q, std::time::Duration::from_millis(200)) {
                    Ok((g, _)) => g,
                    Err(_) => return,
                };
            }
        };
        if !wanted.read().is_ok_and(|w| w.contains(&id)) {
            stats.cancelled.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        let mut rgba = vec![0u8; TILE_BYTES];
        let off = (id as usize % ATLAS_TILES * TILE_BYTES) as u64;
        if file.seek(SeekFrom::Start(off)).is_err() || file.read_exact(&mut rgba).is_err() {
            continue;
        }
        if delay_ms > 0 {
            // test only (`--thumb-delay-ms`): emulates slow storage so that requests really become stale while they wait
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        }
        stats.loaded.fetch_add(1, Ordering::Relaxed);
        stats
            .bytes_read
            .fetch_add(TILE_BYTES as u64, Ordering::Relaxed);
        // a per-clip tint so that clips sharing a tile still differ (also a little real per-pixel work on the worker)
        let tint = (id.wrapping_mul(2_654_435_761) >> 24) as u8;
        for px in rgba.as_chunks_mut::<4>().0 {
            px[0] = px[0].wrapping_add(tint >> 3);
        }
        if tx.send(Loaded { id, rgba }).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_is_created_once_with_the_expected_size_and_distinct_tiles() {
        let dir = std::env::temp_dir().join(format!("mf-atlas-test-{}", std::process::id()));
        let path = dir.join("atlas.rgba");
        ensure_atlas(&path).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().len() as usize,
            TILE_BYTES * ATLAS_TILES
        );
        let m1 = std::fs::metadata(&path).unwrap().modified().unwrap();
        ensure_atlas(&path).unwrap(); // second call must not rewrite
        assert_eq!(m1, std::fs::metadata(&path).unwrap().modified().unwrap());
        let bytes = std::fs::read(&path).unwrap();
        assert_ne!(&bytes[0..TILE_BYTES], &bytes[TILE_BYTES..2 * TILE_BYTES]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
