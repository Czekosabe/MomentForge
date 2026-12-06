//! Timeline thumbnails of the OPEN clip (Task 017-T, part B). Small pictures along the timeline that help to find a place in the film.
//!
//! Design (bounded on every axis):
//! * ONE pinned `ffmpeg.exe` helper runs at a time (the verified tools of the editor, in a Job Object, `proc-job`), decoding **key frames only**
//!   (`-skip_frame nokey`, one decoder thread) for a run of at most [`MAX_JOB_TILES`] neighbouring tiles. No decoder per thumbnail, no decoder inside the
//!   player, no GPU surfaces; the player keeps its priority: while it plays ([`TimelineThumbs::set_hold`]) the running job is cancelled and none starts.
//! * The tiles lie on a fixed grid of the container time (`index * step`), so scrolling re-uses them; the step follows the zoom ([`step_ms_for`]).
//!   A zoom change makes the previous step's tiles unused; they age out of the byte-bounded LRU cache ([`TileCache`], [`CACHE_BUDGET_BYTES`]).
//! * The wish list is replaced as a whole on every change ([`TimelineThumbs::want`]); a job that no longer matches it is cancelled, tiles it had
//!   already produced are kept. A tile that failed is remembered (bounded) and not requested again.
//! * A thumbnail is the last key frame at or before the tile's time (the first tile of a run: the first key frame after it): an APPROXIMATE picture of that place, never the frame of a cut. The editing
//!   time always comes from the pointer, the ruler and the frame index, not from a thumbnail.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use proc_job::{HelperEnd, HelperSpec, run_helper};

use crate::exact::{HelperTools, SharedTools};

/// Width of a tile picture (pixels).
pub const TILE_W: u32 = 96;
/// Height of a tile picture (pixels).
pub const TILE_H: u32 = 54;
/// Bytes of one RGB tile.
pub const TILE_BYTES: usize = (TILE_W * TILE_H * 3) as usize;
/// The CPU cache of tiles never holds more than this many bytes (about 780 tiles).
pub const CACHE_BUDGET_BYTES: usize = 12 * 1024 * 1024;
/// Most tiles one helper run produces.
pub const MAX_JOB_TILES: usize = 16;
/// Most failed tiles remembered.
pub const MAX_FAILED: usize = 2048;
/// Longest a helper run may take.
pub const JOB_TIMEOUT: Duration = Duration::from_secs(60);
/// Most tiles one wish list may hold (a view of a very wide window at the finest step).
pub const MAX_WANT: usize = 256;

/// Grid steps (ms) between tiles. Neighbouring steps differ by at most a factor 1.5, so the tile width on screen stays close to the picture width.
const STEPS_MS: [u32; 23] = [
    250, 500, 1000, 1500, 2000, 3000, 5000, 7500, 10_000, 15_000, 20_000, 30_000, 45_000, 60_000,
    90_000, 120_000, 180_000, 300_000, 450_000, 600_000, 900_000, 1_800_000, 3_600_000,
];

/// The smallest grid step whose tiles are at least `tile_px` wide on screen at `px_per_s` pixels per second (the coarsest step when none is).
pub fn step_ms_for(px_per_s: f64, tile_px: f64) -> u32 {
    let px_per_s = px_per_s.max(1e-6);
    STEPS_MS
        .into_iter()
        .find(|s| f64::from(*s) / 1000.0 * px_per_s >= tile_px)
        .unwrap_or(STEPS_MS[STEPS_MS.len() - 1])
}

/// Indices of the tiles that touch the window `[view_start, view_start + view_span]` (seconds) inside the clip `[clip_lo, clip_hi]`; the tile that starts
/// before the window but reaches into it is included. At most [`MAX_WANT`] indices.
pub fn visible_indices(
    view_start: f64,
    view_span: f64,
    step_ms: u32,
    clip_lo: f64,
    clip_hi: f64,
) -> Vec<i64> {
    let step = f64::from(step_ms.max(1)) / 1000.0;
    let a = view_start.max(clip_lo);
    let b = (view_start + view_span).min(clip_hi);
    if !(a.is_finite() && b.is_finite()) || b <= a {
        return Vec::new();
    }
    let first = (a / step).floor() as i64;
    let last = (b / step).ceil() as i64; // exclusive
    (first..last.max(first + 1))
        .filter(|i| (*i as f64) * step < clip_hi)
        .take(MAX_WANT)
        .collect()
}

/// A tile on the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    /// Grid step (ms).
    pub step_ms: u32,
    /// Index: the tile shows the place `index * step`.
    pub index: i64,
}

impl TileKey {
    /// The place the tile shows (seconds on the container clock).
    pub fn time_s(&self) -> f64 {
        self.index as f64 * f64::from(self.step_ms) / 1000.0
    }
}

#[derive(Debug)]
struct Entry {
    rgb: Vec<u8>,
    used: u64,
}

/// A byte-bounded cache of tiles with least-recently-used eviction.
#[derive(Debug)]
pub struct TileCache {
    map: HashMap<TileKey, Entry>,
    bytes: usize,
    max_bytes: usize,
    tick: u64,
}

impl TileCache {
    /// A cache that never holds more than `max_bytes`.
    pub fn new(max_bytes: usize) -> Self {
        TileCache {
            map: HashMap::new(),
            bytes: 0,
            max_bytes,
            tick: 0,
        }
    }

    /// Inserts a tile (a wrong-sized picture is refused); returns the keys evicted to stay inside the budget.
    pub fn insert(&mut self, key: TileKey, rgb: Vec<u8>) -> Vec<TileKey> {
        if rgb.len() != TILE_BYTES {
            return Vec::new();
        }
        self.tick += 1;
        if let Some(old) = self.map.insert(
            key,
            Entry {
                rgb,
                used: self.tick,
            },
        ) {
            self.bytes -= old.rgb.len();
        }
        self.bytes += TILE_BYTES;
        let mut evicted = Vec::new();
        while self.bytes > self.max_bytes {
            let Some(victim) = self
                .map
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some(e) = self.map.remove(&victim) {
                self.bytes -= e.rgb.len();
            }
            evicted.push(victim);
        }
        evicted
    }

    /// The tile, marked as used.
    pub fn get(&mut self, key: &TileKey) -> Option<&[u8]> {
        self.tick += 1;
        let t = self.tick;
        self.map.get_mut(key).map(|e| {
            e.used = t;
            e.rgb.as_slice()
        })
    }

    /// Whether the tile is there (does not count as a use).
    pub fn contains(&self, key: &TileKey) -> bool {
        self.map.contains_key(key)
    }

    /// Number of tiles.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Bytes held.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Drops everything.
    pub fn clear(&mut self) {
        self.map.clear();
        self.bytes = 0;
    }
}

/// The helper command line for a run of `n` tiles starting at tile `first` of the grid `step_ms`, written as raw RGB to `out`.
pub fn job_args(path: &Path, first: i64, step_ms: u32, n: usize, out: &Path) -> Vec<OsString> {
    let start_ms = first.max(0) * i64::from(step_ms);
    let vf = format!(
        "fps=fps=1000/{step_ms}:start_time=0:round=up,scale={TILE_W}:{TILE_H}:force_original_aspect_ratio=decrease,pad={TILE_W}:{TILE_H}:(ow-iw)/2:(oh-ih)/2:color=0x121212,format=rgb24"
    );
    let mut a: Vec<OsString> = Vec::new();
    for s in [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-threads",
        "1",
        "-skip_frame",
        "nokey",
        "-ss",
    ] {
        a.push(s.into());
    }
    a.push(format!("{}.{:03}", start_ms / 1000, start_ms % 1000).into());
    a.push("-i".into());
    a.push(path.as_os_str().to_owned());
    for s in ["-an", "-sn", "-dn", "-vf"] {
        a.push(s.into());
    }
    a.push(vf.into());
    a.push("-frames:v".into());
    a.push(n.to_string().into());
    for s in [
        "-f",
        "rawvideo",
        "-y",
        "-progress",
        "pipe:1",
        "-stats_period",
        "0.2",
    ] {
        a.push(s.into());
    }
    // the output file is the last argument
    a.push(out.as_os_str().to_owned());
    a
}

/// What the service has done (all counters only grow).
#[derive(Debug, Default)]
pub struct Stats {
    /// Helper runs started.
    pub jobs_started: AtomicU64,
    /// Helper runs cancelled (superseded or the player started).
    pub jobs_cancelled: AtomicU64,
    /// Helper runs that failed.
    pub jobs_failed: AtomicU64,
    /// Tiles delivered.
    pub tiles_done: AtomicU64,
    /// Milliseconds spent in helper runs.
    pub helper_ms: AtomicU64,
    /// Last problem.
    pub last_error: Mutex<Option<String>>,
}

#[derive(Default)]
struct WantState {
    step_ms: u32,
    indices: Vec<i64>,
    /// The run in progress: (step, first index, tile count).
    job: Option<(u32, i64, usize)>,
    done: Vec<(TileKey, Vec<u8>)>,
    failed: HashSet<TileKey>,
}

impl WantState {
    /// Replaces the wish list; returns true when the run in progress no longer matches it (it must be cancelled).
    fn set(&mut self, step_ms: u32, indices: &[i64]) -> bool {
        self.step_ms = step_ms;
        self.indices = indices
            .iter()
            .copied()
            .filter(|i| !self.failed.contains(&TileKey { step_ms, index: *i }))
            .take(MAX_WANT)
            .collect();
        self.indices.sort_unstable();
        match self.job {
            Some((s, first, n)) => {
                s != step_ms
                    || !self
                        .indices
                        .iter()
                        .any(|i| *i >= first && *i < first + n as i64)
            }
            None => false,
        }
    }

    /// The next run: the first wished tile and its neighbours (at most [`MAX_JOB_TILES`]).
    fn next_run(&self) -> Option<(u32, i64, usize)> {
        let first = *self.indices.first()?;
        let mut n = 1usize;
        while n < MAX_JOB_TILES && self.indices.contains(&(first + n as i64)) {
            n += 1;
        }
        Some((self.step_ms, first, n))
    }

    fn mark_failed(&mut self, step_ms: u32, first: i64, n: usize) {
        for i in first..first + n as i64 {
            if self.failed.len() >= MAX_FAILED {
                self.failed.clear();
            }
            self.failed.insert(TileKey { step_ms, index: i });
        }
        self.forget(step_ms, first, n);
    }

    /// Removes the tiles `first..first + n` of the grid `step_ms` from the wish list. A wish list of ANOTHER step (the zoom changed while the
    /// run finished) is not touched: indices of different steps are different tiles.
    fn forget(&mut self, step_ms: u32, first: i64, n: usize) {
        if self.step_ms == step_ms {
            self.indices
                .retain(|i| *i < first || *i >= first + n as i64);
        }
    }
}

struct Shared {
    state: Mutex<WantState>,
    cv: Condvar,
    stop: AtomicBool,
    cancel: AtomicBool,
    hold: AtomicBool,
    stats: Stats,
}

/// The timeline thumbnail service of one open clip. Dropping it cancels the work, ends the thread and removes the working file.
pub struct TimelineThumbs {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TimelineThumbs {
    /// Starts the (idle) service for `clip`; `work_dir` receives one temporary raw file at a time.
    pub fn start(ffmpeg_dir: PathBuf, clip: PathBuf, work_dir: PathBuf) -> Result<Self, String> {
        Self::start_with_tools(ffmpeg_dir, clip, work_dir, SharedTools::default())
    }

    /// Like [`start`](Self::start), with the verification of the FFmpeg set shared with another service of the same editor session.
    pub fn start_with_tools(
        ffmpeg_dir: PathBuf,
        clip: PathBuf,
        work_dir: PathBuf,
        tools: SharedTools,
    ) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            state: Mutex::new(WantState::default()),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            hold: AtomicBool::new(false),
            stats: Stats::default(),
        });
        let sh = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("timeline-thumbs".into())
            .spawn(move || worker(&sh, &tools, &ffmpeg_dir, &clip, &work_dir))
            .map_err(|e| format!("cannot start the thumbnail thread: {e}"))?;
        Ok(TimelineThumbs {
            shared,
            thread: Some(thread),
        })
    }

    /// Replaces the wish list (tiles missing from the caller's cache, on the grid `step_ms`).
    pub fn want(&self, step_ms: u32, indices: &[i64]) {
        let Ok(mut st) = self.shared.state.lock() else {
            return;
        };
        if st.step_ms == step_ms && st.indices == indices {
            return;
        }
        if st.set(step_ms, indices) {
            self.shared.cancel.store(true, Ordering::Relaxed);
        }
        self.shared.cv.notify_all();
    }

    /// The player has priority: while `hold` is true the running job is cancelled and none starts.
    pub fn set_hold(&self, hold: bool) {
        let before = self.shared.hold.swap(hold, Ordering::Relaxed);
        if hold && !before {
            self.shared.cancel.store(true, Ordering::Relaxed);
        }
        if !hold && before {
            self.shared.cv.notify_all();
        }
    }

    /// Finished tiles since the last call.
    pub fn take_done(&self) -> Vec<(TileKey, Vec<u8>)> {
        self.shared
            .state
            .lock()
            .map(|mut s| std::mem::take(&mut s.done))
            .unwrap_or_default()
    }

    /// Whether a tile failed (it is not requested again).
    pub fn is_failed(&self, key: &TileKey) -> bool {
        self.shared
            .state
            .lock()
            .is_ok_and(|s| s.failed.contains(key))
    }

    /// Whether work is queued or running.
    pub fn busy(&self) -> bool {
        self.shared
            .state
            .lock()
            .is_ok_and(|s| s.job.is_some() || !s.indices.is_empty())
    }

    /// The counters.
    pub fn stats(&self) -> &Stats {
        &self.shared.stats
    }
}

impl std::fmt::Debug for TimelineThumbs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineThumbs").finish_non_exhaustive()
    }
}

impl Drop for TimelineThumbs {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.cancel.store(true, Ordering::Relaxed);
        self.shared.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn set_error(sh: &Shared, e: String) {
    if let Ok(mut l) = sh.stats.last_error.lock() {
        *l = Some(e);
    }
}

fn worker(sh: &Shared, tools: &SharedTools, ffmpeg_dir: &Path, clip: &Path, work_dir: &Path) {
    let mut seq = 0u64;
    loop {
        // wait for a run
        let run = {
            let Ok(mut st) = sh.state.lock() else { return };
            loop {
                if sh.stop.load(Ordering::Relaxed) {
                    return;
                }
                if !sh.hold.load(Ordering::Relaxed)
                    && let Some(r) = st.next_run()
                {
                    st.job = Some(r);
                    sh.cancel.store(false, Ordering::Relaxed);
                    break r;
                }
                st = match sh.cv.wait_timeout(st, Duration::from_millis(250)) {
                    Ok((g, _)) => g,
                    Err(_) => return,
                };
            }
        };
        let (step_ms, first, n) = run;
        sh.stats.jobs_started.fetch_add(1, Ordering::Relaxed);
        let t0 = std::time::Instant::now();
        let result = match tools.get(ffmpeg_dir) {
            Ok(t) => {
                seq += 1;
                run_job(sh, &t, clip, work_dir, seq, step_ms, first, n)
            }
            Err(e) => Err(format!("the FFmpeg tools are not usable: {e}")),
        };
        sh.stats
            .helper_ms
            .fetch_add(t0.elapsed().as_millis() as u64, Ordering::Relaxed);
        let cancelled = sh.cancel.load(Ordering::Relaxed);
        let Ok(mut st) = sh.state.lock() else { return };
        st.job = None;
        match result {
            Ok(delivered) => {
                if cancelled || sh.stop.load(Ordering::Relaxed) {
                    // superseded or the player started: the tiles that were not made are simply wished again later (they did not fail)
                    if delivered < n {
                        sh.stats.jobs_cancelled.fetch_add(1, Ordering::Relaxed);
                    }
                } else if delivered < n {
                    // the run ended cleanly without these tiles (past the end of the clip): not asked for again
                    st.mark_failed(step_ms, first + delivered as i64, n - delivered);
                }
                st.forget(step_ms, first, delivered);
            }
            Err(e) if e == "cancelled" => {
                sh.stats.jobs_cancelled.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                sh.stats.jobs_failed.fetch_add(1, Ordering::Relaxed);
                set_error(sh, e);
                st.mark_failed(step_ms, first, n);
            }
        }
    }
}

/// Runs one helper and delivers its tiles as they appear; returns the number of tiles delivered.
#[allow(clippy::too_many_arguments)] // one flat description of one run
fn run_job(
    sh: &Shared,
    tools: &HelperTools,
    clip: &Path,
    work_dir: &Path,
    seq: u64,
    step_ms: u32,
    first: i64,
    n: usize,
) -> Result<usize, String> {
    std::fs::create_dir_all(work_dir).map_err(|e| format!("cannot create the work folder: {e}"))?;
    let out = work_dir.join(format!("tl-{}-{seq}.rgb", std::process::id()));
    let _ = std::fs::remove_file(&out);
    let mut spec = HelperSpec::new(&tools.exe, job_args(clip, first, step_ms, n, &out));
    spec.max_stdout_bytes = 1024 * 1024;
    spec.timeout = Some(JOB_TIMEOUT);
    let mut delivered = 0usize;
    let deliver = |upto: usize, delivered: &mut usize| {
        while *delivered < upto.min(n) {
            let Some(rgb) = read_tile(&out, *delivered) else {
                break;
            };
            let key = TileKey {
                step_ms,
                index: first + *delivered as i64,
            };
            if let Ok(mut st) = sh.state.lock() {
                st.done.push((key, rgb));
            }
            sh.stats.tiles_done.fetch_add(1, Ordering::Relaxed);
            *delivered += 1;
        }
    };
    let outcome = run_helper(
        &spec,
        &|| sh.stop.load(Ordering::Relaxed) || sh.cancel.load(Ordering::Relaxed),
        &mut |l| {
            if let Some(v) = l.strip_prefix("frame=")
                && let Ok(f) = v.trim().parse::<usize>()
            {
                deliver(f, &mut delivered);
            }
        },
    );
    // whatever was written before the end (also after a cancel) is complete tiles: take them
    let on_disk = std::fs::metadata(&out).map_or(0, |m| (m.len() as usize) / TILE_BYTES);
    deliver(on_disk, &mut delivered);
    let _ = std::fs::remove_file(&out);
    let o = outcome?;
    match o.end {
        HelperEnd::Exited(0) => Ok(delivered),
        HelperEnd::Cancelled if delivered > 0 => Ok(delivered),
        HelperEnd::Cancelled => Err("cancelled".into()),
        HelperEnd::TimedOut => Err("the thumbnail helper did not finish in time".into()),
        other => Err(format!(
            "the thumbnail helper failed ({other:?}): {}",
            o.stderr_tail.lines().next().unwrap_or("")
        )),
    }
}

fn read_tile(file: &Path, k: usize) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(file).ok()?;
    f.seek(SeekFrom::Start((k * TILE_BYTES) as u64)).ok()?;
    let mut buf = vec![0u8; TILE_BYTES];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(v: u8) -> Vec<u8> {
        vec![v; TILE_BYTES]
    }

    #[test]
    fn the_step_follows_the_zoom_and_keeps_tiles_wide_enough() {
        // 60 s over 1200 px = 20 px/s: 96 px tiles need 4.8 s -> the 5 s step
        assert_eq!(step_ms_for(20.0, 96.0), 5000);
        // zoomed in to 400 px/s: 0.25 s is already wide enough
        assert_eq!(step_ms_for(400.0, 96.0), 250);
        // a 3 h film in 1200 px: the coarsest step
        assert_eq!(step_ms_for(0.05, 96.0), 3_600_000);
        for px in [0.5, 2.0, 7.0, 20.0, 90.0, 300.0] {
            let s = step_ms_for(px, 96.0);
            assert!(f64::from(s) / 1000.0 * px >= 96.0 || s == 3_600_000);
        }
    }

    #[test]
    fn visible_tiles_cover_the_window_inside_the_clip_and_are_bounded() {
        // window 12..22 s at the 5 s grid: tiles 2 (10 s, reaches into the window), 3, 4
        assert_eq!(visible_indices(12.0, 10.0, 5000, 0.0, 300.0), vec![2, 3, 4]);
        // the window lies partly before the clip start: the clip bounds win
        assert_eq!(visible_indices(-5.0, 12.0, 5000, 0.0, 300.0), vec![0, 1]);
        // an empty or reversed window gives nothing
        assert!(visible_indices(10.0, 0.0, 5000, 0.0, 300.0).is_empty());
        assert!(visible_indices(400.0, 10.0, 5000, 0.0, 300.0).is_empty());
        // a huge window at the finest step is capped
        assert_eq!(
            visible_indices(0.0, 100_000.0, 250, 0.0, 100_000.0).len(),
            MAX_WANT
        );
    }

    #[test]
    fn the_cache_never_exceeds_its_budget_and_evicts_the_least_recently_used() {
        let mut c = TileCache::new(3 * TILE_BYTES);
        let k = |i| TileKey {
            step_ms: 1000,
            index: i,
        };
        for i in 0..3 {
            assert!(c.insert(k(i), tile(i as u8)).is_empty());
        }
        assert_eq!(c.bytes(), 3 * TILE_BYTES);
        assert!(c.get(&k(0)).is_some()); // 0 is now the most recently used
        let ev = c.insert(k(3), tile(3));
        assert_eq!(ev, vec![k(1)], "tile 1 was the least recently used");
        assert!(c.contains(&k(0)) && c.contains(&k(2)) && c.contains(&k(3)));
        assert!(c.bytes() <= 3 * TILE_BYTES);
        // a long run of inserts stays inside the budget
        for i in 10..500 {
            c.insert(k(i), tile(1));
            assert!(c.bytes() <= 3 * TILE_BYTES && c.len() <= 3);
        }
        // a picture of the wrong size is refused
        assert!(c.insert(k(9999), vec![0; 10]).is_empty() && !c.contains(&k(9999)));
        c.clear();
        assert!(c.is_empty() && c.bytes() == 0);
    }

    #[test]
    fn a_new_wish_list_cancels_only_a_run_that_no_longer_matches() {
        let mut s = WantState::default();
        assert!(!s.set(1000, &[5, 6, 7, 20]));
        assert_eq!(s.next_run(), Some((1000, 5, 3)), "neighbours only: 5, 6, 7");
        s.job = Some((1000, 5, 3));
        assert!(!s.set(1000, &[6, 7, 8]), "still overlaps the run");
        assert!(s.set(1000, &[30, 31]), "no overlap: cancel");
        assert!(s.set(2000, &[6, 7]), "another step: cancel");
        s.job = None;
        assert!(!s.set(2000, &[]));
        assert!(s.next_run().is_none());
    }

    #[test]
    fn a_finished_run_never_removes_wishes_of_another_zoom_step() {
        // regression found by EDT-THUMB-02a: the run of step 30 s finished after the wish list of step 10 s had replaced it
        let mut s = WantState::default();
        s.set(30_000, &[0, 1, 2]);
        s.job = Some((30_000, 0, 3));
        assert!(s.set(10_000, &[0, 1, 2, 3, 4]), "another step: cancel");
        s.forget(30_000, 0, 3);
        s.mark_failed(30_000, 0, 3);
        assert_eq!(s.indices, vec![0, 1, 2, 3, 4], "the new wishes are intact");
        s.forget(10_000, 0, 2);
        assert_eq!(s.indices, vec![2, 3, 4]);
    }

    #[test]
    fn a_run_is_bounded_and_failed_tiles_are_not_asked_for_again() {
        let mut s = WantState::default();
        let many: Vec<i64> = (0..100).collect();
        s.set(500, &many);
        assert_eq!(s.next_run(), Some((500, 0, MAX_JOB_TILES)));
        s.mark_failed(500, 0, 4);
        assert_eq!(s.indices.first(), Some(&4));
        s.set(500, &many);
        assert_eq!(s.indices.first(), Some(&4), "failed 0..4 are filtered out");
        // the memory of failures is bounded
        for i in 0..(MAX_FAILED as i64 * 3) {
            s.mark_failed(500, 1000 + i, 1);
            assert!(s.failed.len() <= MAX_FAILED);
        }
    }

    #[test]
    fn the_helper_decodes_key_frames_only_with_one_thread_and_writes_a_bounded_run() {
        let a = job_args(
            Path::new("C:/clips/a.mp4"),
            3,
            5000,
            16,
            Path::new("C:/work/t.rgb"),
        );
        let s: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        let at = |k: &str| s.iter().position(|x| x == k).unwrap();
        assert_eq!(s[at("-skip_frame") + 1], "nokey");
        assert_eq!(s[at("-threads") + 1], "1");
        assert_eq!(s[at("-ss") + 1], "15.000");
        assert_eq!(s[at("-frames:v") + 1], "16");
        assert!(
            at("-skip_frame") < at("-i") && at("-ss") < at("-i"),
            "input options"
        );
        let vf = &s[at("-vf") + 1];
        assert!(vf.contains("fps=fps=1000/5000") && vf.contains("scale=96:54"));
        assert_eq!(s.last().unwrap(), "C:/work/t.rgb");
        assert!(s.iter().any(|x| x == "-an"));
    }
}
