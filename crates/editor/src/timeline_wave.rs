//! Per-track audio waveforms of the OPEN clip (Task 017-T, part C). A streamed min/max envelope of every audio track, filled gradually.
//!
//! Design (bounded on every axis):
//! * ONE pinned `ffmpeg.exe` helper at a time (the verified tools of the editor, a Job Object, `proc-job`) decodes ONE chunk of the film (about 60 s) of ALL
//!   tracks at once: `-ss`/`-t` input seeking, mono 8 kHz s16 into one small file per track, read in 64 KiB blocks and reduced to buckets of
//!   [`BUCKET_MIN_MS`] or more; then the files are deleted. The whole PCM of a film is never stored (a chunk file is about 1 MiB per track).
//! * The envelope is two `i8` per bucket and track; the total is bounded by [`MAX_TOTAL_BUCKETS`] (the bucket gets coarser for very long films
//!   and many tracks). It lives in memory only and is dropped with the service.
//! * The real position of a track: `aresample=async=1:first_pts=0` pads the START of a late track with real silence (the contract of the engine),
//!   so bucket `b` is always the container time `b * bucket`; a track that has not started yet, or has ended, shows a flat line. Nothing is shifted
//!   to a common start.
//! * Chunks near the visible window come first, the rest in time order; a hold (the player is playing, a save runs) cancels the running chunk and
//!   starts none. A chunk that failed is not retried. There is no audible playback here and no player involvement.
//! * The envelope is the RAW source signal: the preview gain, mute and solo of a track are never applied to it.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use proc_job::{HelperEnd, HelperSpec, run_helper};

use crate::exact::{HelperTools, SharedTools};

/// Finest bucket (ms): 100 buckets per second.
pub const BUCKET_MIN_MS: u32 = 10;
/// Sample rate of the analysis (Hz).
pub const SAMPLE_RATE: u32 = 8000;
/// Buckets of one chunk.
pub const CHUNK_BUCKETS: usize = 6000;
/// Most buckets over all tracks (2 bytes each: 16 MiB).
pub const MAX_TOTAL_BUCKETS: usize = 8 * 1024 * 1024;
/// Longest a chunk run may take.
pub const JOB_TIMEOUT: Duration = Duration::from_secs(120);

/// The bucket length (ms) for a clip of `duration_ms` with `tracks` audio tracks.
pub fn bucket_ms_for(duration_ms: u64, tracks: usize) -> u32 {
    let total = duration_ms.saturating_mul(tracks.max(1) as u64);
    let need = total.div_ceil(MAX_TOTAL_BUCKETS as u64);
    u32::try_from(need).unwrap_or(u32::MAX).max(BUCKET_MIN_MS)
}

/// Reduces s16le mono samples from `r` into at most `buckets` min/max pairs of `per_bucket` samples each (read in blocks; never the whole stream).
/// Returns the pairs and the number of buckets that received at least one sample.
pub fn reduce(
    mut r: impl Read,
    per_bucket: usize,
    buckets: usize,
) -> std::io::Result<(Vec<[i8; 2]>, usize)> {
    let per_bucket = per_bucket.max(1);
    let mut out = vec![[0i8; 2]; buckets];
    let (mut b, mut n_in_b) = (0usize, 0usize);
    let (mut mn, mut mx) = (i16::MAX, i16::MIN);
    let mut buf = vec![0u8; 64 * 1024];
    let mut carry: Option<u8> = None;
    let mut touched = 0usize;
    'outer: loop {
        let got = r.read(&mut buf)?;
        if got == 0 {
            break;
        }
        let mut bytes = Vec::with_capacity(got + 1);
        bytes.extend(carry.take());
        bytes.extend_from_slice(&buf[..got]);
        let (pairs, rest) = bytes.as_chunks::<2>();
        for p in pairs {
            let s = i16::from_le_bytes([p[0], p[1]]);
            mn = mn.min(s);
            mx = mx.max(s);
            n_in_b += 1;
            if n_in_b == per_bucket {
                out[b] = [(mn >> 8) as i8, (mx >> 8) as i8];
                touched = b + 1;
                (b, n_in_b, mn, mx) = (b + 1, 0, i16::MAX, i16::MIN);
                if b >= buckets {
                    break 'outer;
                }
            }
        }
        carry = rest.first().copied();
    }
    if n_in_b > 0 && b < buckets {
        out[b] = [(mn >> 8) as i8, (mx >> 8) as i8];
        touched = b + 1;
    }
    Ok((out, touched))
}

/// One pixel column of a waveform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// Not analysed yet (drawn as nothing).
    Pending,
    /// Analysed: lowest and highest sample of the column (`-128..=127`, 8 bits of the 16-bit sample).
    Range(i8, i8),
}

#[derive(Default)]
struct WState {
    env: Vec<Vec<[i8; 2]>>,
    done: Vec<bool>,
    failed: Vec<bool>,
    view: (f64, f64),
    job: Option<usize>,
}

/// What the service has done (all counters only grow).
#[derive(Debug, Default)]
pub struct Stats {
    /// Chunks analysed.
    pub chunks_done: AtomicU64,
    /// Helper runs cancelled (the player started, the service closed).
    pub jobs_cancelled: AtomicU64,
    /// Helper runs that failed.
    pub jobs_failed: AtomicU64,
    /// Helper runs started.
    pub jobs_started: AtomicU64,
    /// Milliseconds spent in helper runs.
    pub helper_ms: AtomicU64,
    /// Last problem.
    pub last_error: Mutex<Option<String>>,
}

struct Shared {
    state: Mutex<WState>,
    cv: Condvar,
    stop: AtomicBool,
    cancel: AtomicBool,
    hold: AtomicBool,
    version: AtomicU64,
    stats: Stats,
    bucket_ms: u32,
    buckets: usize,
    streams: Vec<i32>,
}

/// The waveform service of one open clip. Dropping it cancels the work, ends the thread and removes the working files.
pub struct TimelineWaves {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for TimelineWaves {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineWaves").finish_non_exhaustive()
    }
}

impl TimelineWaves {
    /// Starts the service for `clip`: `streams` are the container stream indexes of the audio tracks (the order of the editor's tracks),
    /// `duration_s` the length of the clip on the container clock counted from its start.
    pub fn start(
        ffmpeg_dir: PathBuf,
        clip: PathBuf,
        work_dir: PathBuf,
        streams: Vec<i32>,
        duration_s: f64,
    ) -> Result<Self, String> {
        Self::start_with_tools(
            ffmpeg_dir,
            clip,
            work_dir,
            streams,
            duration_s,
            SharedTools::default(),
        )
    }

    /// Like [`start`](Self::start), with the verification of the FFmpeg set shared with another service of the same editor session.
    pub fn start_with_tools(
        ffmpeg_dir: PathBuf,
        clip: PathBuf,
        work_dir: PathBuf,
        streams: Vec<i32>,
        duration_s: f64,
        tools: SharedTools,
    ) -> Result<Self, String> {
        if streams.is_empty() {
            return Err("the clip has no audio tracks".into());
        }
        let duration_ms = (duration_s.max(0.0) * 1000.0).ceil() as u64;
        let bucket_ms = bucket_ms_for(duration_ms, streams.len());
        let buckets = (duration_ms.div_ceil(u64::from(bucket_ms)) as usize).max(1);
        let chunks = buckets.div_ceil(CHUNK_BUCKETS);
        let state = WState {
            env: vec![vec![[0i8; 2]; buckets]; streams.len()],
            done: vec![false; chunks],
            failed: vec![false; chunks],
            view: (0.0, duration_s),
            job: None,
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            hold: AtomicBool::new(false),
            version: AtomicU64::new(0),
            stats: Stats::default(),
            bucket_ms,
            buckets,
            streams,
        });
        let sh = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("timeline-waves".into())
            .spawn(move || worker(&sh, &tools, &ffmpeg_dir, &clip, &work_dir))
            .map_err(|e| format!("cannot start the waveform thread: {e}"))?;
        Ok(TimelineWaves {
            shared,
            thread: Some(thread),
        })
    }

    /// Tells the service which window is visible (seconds from the start of the clip): its chunks are analysed first.
    pub fn set_view(&self, start_s: f64, span_s: f64) {
        if let Ok(mut st) = self.shared.state.lock() {
            st.view = (start_s, span_s);
        }
    }

    /// The player has priority: while `hold` is true the running chunk is cancelled and none starts.
    pub fn set_hold(&self, hold: bool) {
        let before = self.shared.hold.swap(hold, Ordering::Relaxed);
        if hold && !before {
            self.shared.cancel.store(true, Ordering::Relaxed);
        }
        if !hold && before {
            self.shared.cv.notify_all();
        }
    }

    /// Grows with every analysed chunk (a cheap "has anything changed" for the window).
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Relaxed)
    }

    /// Bucket length (ms).
    pub fn bucket_ms(&self) -> u32 {
        self.shared.bucket_ms
    }

    /// Number of tracks.
    pub fn tracks(&self) -> usize {
        self.shared.streams.len()
    }

    /// Chunks analysed and chunks in all.
    pub fn progress(&self) -> (usize, usize) {
        self.shared.state.lock().map_or((0, 0), |s| {
            (s.done.iter().filter(|d| **d).count(), s.done.len())
        })
    }

    /// Whether work is left (a chunk neither analysed nor failed).
    pub fn busy(&self) -> bool {
        self.shared
            .state
            .lock()
            .is_ok_and(|s| s.done.iter().zip(&s.failed).any(|(d, f)| !*d && !*f))
    }

    /// Bytes of the envelope held.
    pub fn memory_bytes(&self) -> usize {
        self.shared.streams.len() * self.shared.buckets * 2
    }

    /// The counters.
    pub fn stats(&self) -> &Stats {
        &self.shared.stats
    }

    /// `px` columns for `track` over `[from_s, from_s + span_s]` (seconds from the start of the clip).
    pub fn columns(&self, track: usize, from_s: f64, span_s: f64, px: usize) -> Vec<Column> {
        let sh = &self.shared;
        let Ok(st) = sh.state.lock() else {
            return vec![Column::Pending; px];
        };
        let Some(env) = st.env.get(track) else {
            return vec![Column::Pending; px];
        };
        let per_s = 1000.0 / f64::from(sh.bucket_ms);
        (0..px)
            .map(|j| {
                let t0 = from_s + span_s * j as f64 / px.max(1) as f64;
                let t1 = from_s + span_s * (j + 1) as f64 / px.max(1) as f64;
                if t1 <= 0.0 {
                    return Column::Pending;
                }
                let b0 = (t0.max(0.0) * per_s).floor() as usize;
                let b1 = ((t1 * per_s).ceil() as usize).max(b0 + 1).min(sh.buckets);
                let (mut mn, mut mx, mut any) = (i8::MAX, i8::MIN, false);
                let mut b = b0;
                while b < b1 {
                    let c = b / CHUNK_BUCKETS;
                    let chunk_end = ((c + 1) * CHUNK_BUCKETS).min(b1);
                    if st.done.get(c).copied().unwrap_or(false) {
                        for e in &env[b..chunk_end] {
                            mn = mn.min(e[0]);
                            mx = mx.max(e[1]);
                        }
                        any = true;
                    }
                    b = chunk_end;
                }
                if any {
                    Column::Range(mn, mx)
                } else {
                    Column::Pending
                }
            })
            .collect()
    }
}

impl Drop for TimelineWaves {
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

/// The chunk to analyse next: the visible ones first (nearest to the start of the window), then in time order.
fn next_chunk(st: &WState, bucket_ms: u32) -> Option<usize> {
    let chunk_s = CHUNK_BUCKETS as f64 * f64::from(bucket_ms) / 1000.0;
    let (v0, vs) = st.view;
    let first_visible = (v0.max(0.0) / chunk_s).floor() as usize;
    let last_visible = ((v0 + vs).max(0.0) / chunk_s).floor() as usize;
    (0..st.done.len())
        .filter(|c| !st.done[*c] && !st.failed[*c])
        .min_by_key(|c| {
            if (first_visible..=last_visible).contains(c) {
                (0usize, c.abs_diff(first_visible))
            } else {
                (1usize, *c)
            }
        })
}

/// The helper command line for chunk `c`: one output file per track.
pub fn job_args(
    clip: &Path,
    start_ms: u64,
    len_ms: u64,
    streams: &[i32],
    outs: &[PathBuf],
) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    for s in ["-hide_banner", "-nostdin", "-v", "error", "-threads", "1"] {
        a.push(s.into());
    }
    a.push("-ss".into());
    a.push(format!("{}.{:03}", start_ms / 1000, start_ms % 1000).into());
    a.push("-t".into());
    a.push(format!("{}.{:03}", len_ms / 1000, len_ms % 1000).into());
    a.push("-i".into());
    a.push(clip.as_os_str().to_owned());
    for (idx, out) in streams.iter().zip(outs) {
        for s in ["-map".to_string(), format!("0:{idx}")] {
            a.push(s.into());
        }
        for s in [
            "-vn",
            "-sn",
            "-dn",
            "-ac",
            "1",
            "-af",
            &format!("aresample={SAMPLE_RATE}:async=1:first_pts=0"),
            "-f",
            "s16le",
            "-y",
        ] {
            a.push(s.into());
        }
        a.push(out.as_os_str().to_owned());
    }
    a
}

fn worker(sh: &Shared, tools: &SharedTools, ffmpeg_dir: &Path, clip: &Path, work_dir: &Path) {
    let mut seq = 0u64;
    loop {
        let chunk = {
            let Ok(mut st) = sh.state.lock() else { return };
            loop {
                if sh.stop.load(Ordering::Relaxed) {
                    return;
                }
                if !sh.hold.load(Ordering::Relaxed)
                    && let Some(c) = next_chunk(&st, sh.bucket_ms)
                {
                    st.job = Some(c);
                    sh.cancel.store(false, Ordering::Relaxed);
                    break c;
                }
                st = match sh.cv.wait_timeout(st, Duration::from_millis(250)) {
                    Ok((g, _)) => g,
                    Err(_) => return,
                };
            }
        };
        sh.stats.jobs_started.fetch_add(1, Ordering::Relaxed);
        let t0 = std::time::Instant::now();
        seq += 1;
        let result = match tools.get(ffmpeg_dir) {
            Ok(t) => run_chunk(sh, &t, clip, work_dir, seq, chunk),
            Err(e) => Err(format!("the FFmpeg tools are not usable: {e}")),
        };
        sh.stats
            .helper_ms
            .fetch_add(t0.elapsed().as_millis() as u64, Ordering::Relaxed);
        let Ok(mut st) = sh.state.lock() else { return };
        st.job = None;
        match result {
            Ok(per_track) => {
                let base = chunk * CHUNK_BUCKETS;
                for (k, env) in per_track.into_iter().enumerate() {
                    let dst = &mut st.env[k];
                    let n = env.len().min(dst.len().saturating_sub(base));
                    dst[base..base + n].copy_from_slice(&env[..n]);
                }
                st.done[chunk] = true;
                sh.stats.chunks_done.fetch_add(1, Ordering::Relaxed);
                sh.version.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) if e == "cancelled" => {
                sh.stats.jobs_cancelled.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                sh.stats.jobs_failed.fetch_add(1, Ordering::Relaxed);
                set_error(sh, e);
                st.failed[chunk] = true;
            }
        }
    }
}

/// Analyses one chunk; returns the envelope of every track for the buckets of the chunk.
fn run_chunk(
    sh: &Shared,
    tools: &HelperTools,
    clip: &Path,
    work_dir: &Path,
    seq: u64,
    chunk: usize,
) -> Result<Vec<Vec<[i8; 2]>>, String> {
    std::fs::create_dir_all(work_dir).map_err(|e| format!("cannot create the work folder: {e}"))?;
    let base = chunk * CHUNK_BUCKETS;
    let n_buckets = CHUNK_BUCKETS.min(sh.buckets - base);
    let start_ms = base as u64 * u64::from(sh.bucket_ms);
    let len_ms = n_buckets as u64 * u64::from(sh.bucket_ms);
    let outs: Vec<PathBuf> = (0..sh.streams.len())
        .map(|k| work_dir.join(format!("wv-{}-{seq}-{k}.pcm", std::process::id())))
        .collect();
    for o in &outs {
        let _ = std::fs::remove_file(o);
    }
    let mut spec = HelperSpec::new(
        &tools.exe,
        job_args(clip, start_ms, len_ms, &sh.streams, &outs),
    );
    spec.max_stdout_bytes = 64 * 1024;
    spec.timeout = Some(JOB_TIMEOUT);
    let outcome = run_helper(
        &spec,
        &|| sh.stop.load(Ordering::Relaxed) || sh.cancel.load(Ordering::Relaxed),
        &mut |_| {},
    );
    let result = (|| {
        let o = outcome?;
        match o.end {
            HelperEnd::Exited(0) => {}
            HelperEnd::Cancelled => return Err("cancelled".to_string()),
            HelperEnd::TimedOut => return Err("the waveform helper did not finish in time".into()),
            other => {
                return Err(format!(
                    "the waveform helper failed ({other:?}): {}",
                    o.stderr_tail.lines().next().unwrap_or("")
                ));
            }
        }
        let per_bucket = (SAMPLE_RATE as usize * sh.bucket_ms as usize) / 1000;
        outs.iter()
            .map(|p| match std::fs::File::open(p) {
                // no file: the track has no sample in this chunk (it starts later or has ended): a flat line
                Err(_) => Ok(vec![[0i8; 2]; n_buckets]),
                Ok(f) => reduce(f, per_bucket, n_buckets)
                    .map(|(v, _)| v)
                    .map_err(|e| format!("cannot read the analysis file: {e}")),
            })
            .collect::<Result<Vec<_>, String>>()
    })();
    for o in &outs {
        let _ = std::fs::remove_file(o);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[test]
    fn buckets_get_coarser_only_when_the_memory_bound_needs_it() {
        assert_eq!(bucket_ms_for(300_000, 3), 10);
        // 3 h, 6 tracks: 64.8 M ms / 8 M buckets -> still 10 ms (6.5 M buckets)
        assert_eq!(bucket_ms_for(10_800_000, 6), 10);
        // 3 h, 40 tracks: coarser, and the bound holds
        let b = bucket_ms_for(10_800_000, 40);
        assert!(b > 10 && (10_800_000u64 / u64::from(b)) * 40 <= MAX_TOTAL_BUCKETS as u64 + 40);
    }

    #[test]
    fn reduce_gives_min_max_per_bucket_and_handles_partial_buckets_and_odd_blocks() {
        // 4 samples per bucket
        let s: Vec<i16> = vec![0, 256, -512, 100, 3000, 3000, 3000, 3000, -25600, 25600];
        let (e, touched) = reduce(pcm(&s).as_slice(), 4, 10).unwrap();
        assert_eq!(touched, 3);
        assert_eq!(e[0], [-2, 1]); // -512>>8 = -2, 256>>8 = 1
        assert_eq!(e[1], [11, 11]);
        assert_eq!(e[2], [-100, 100], "the partial last bucket counts");
        assert_eq!(e[3], [0, 0], "untouched buckets stay flat");
        // a reader that returns one byte at a time (odd block boundaries) gives the same result
        struct OneByte<'a>(&'a [u8]);
        impl Read for OneByte<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                b[0] = self.0[0];
                self.0 = &self.0[1..];
                Ok(1)
            }
        }
        let (e2, t2) = reduce(OneByte(&pcm(&s)), 4, 10).unwrap();
        assert_eq!((e2, t2), (e, touched));
        // more samples than buckets: stops at the bound, no panic
        let (e3, t3) = reduce(pcm(&[1000i16; 100]).as_slice(), 4, 5).unwrap();
        assert_eq!((e3.len(), t3), (5, 5));
    }

    #[test]
    fn the_next_chunk_is_a_visible_one_then_time_order_and_failed_ones_are_skipped() {
        let mut st = WState {
            done: vec![false; 6],
            failed: vec![false; 6],
            view: (0.0, 10.0),
            ..Default::default()
        };
        assert_eq!(next_chunk(&st, 10), Some(0));
        st.view = (200.0, 30.0); // 60 s chunks: chunk 3
        assert_eq!(next_chunk(&st, 10), Some(3));
        st.done[3] = true;
        assert_eq!(
            next_chunk(&st, 10),
            Some(0),
            "nothing visible left: time order"
        );
        st.failed[0] = true;
        assert_eq!(next_chunk(&st, 10), Some(1));
        st.done = vec![true; 6];
        assert_eq!(next_chunk(&st, 10), None);
    }

    #[test]
    fn the_helper_gets_one_output_per_track_with_the_start_padded_by_the_resampler() {
        let outs = vec![PathBuf::from("a.pcm"), PathBuf::from("b.pcm")];
        let a = job_args(Path::new("c.mp4"), 60_000, 60_000, &[1, 2], &outs);
        let s: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        assert_eq!(s.iter().filter(|x| *x == "-map").count(), 2);
        assert!(s.contains(&"0:1".to_string()) && s.contains(&"0:2".to_string()));
        assert!(s.iter().any(|x| x.contains("async=1:first_pts=0")));
        let at = |k: &str| s.iter().position(|x| x == k).unwrap();
        assert_eq!(s[at("-ss") + 1], "60.000");
        assert_eq!(s[at("-t") + 1], "60.000");
        assert!(at("-ss") < at("-i") && at("-i") < at("-map"));
        assert_eq!(s.last().unwrap(), "b.pcm");
    }
}
