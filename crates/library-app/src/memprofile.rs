//! Headless cost profile of the thumbnail / player pipeline (Task 010, §6): the process runs the real library code stage by stage and prints the
//! process counters after every stage, so the cost of each component can be attributed. No window, no renderer: the cost of an empty egui/wgpu
//! window is measured separately by the windowed benchmark. One process per mode (a fresh process gives a clean baseline).
//!
//! `mf-library --memprofile MODE --library-dir DIR [--workers N] [--thumbs K] [--cycles C] [--out FILE]` with MODE one of
//! `cold` (empty thumbnail cache: generate K thumbnails with N workers, open/close a clip, settle),
//! `warm` (thumbnail cache already filled by an earlier run: read thumbnails from disk, nothing is decoded),
//! `cycles` (C open/close cycles of one clip, memory after every cycle; LIB-12R).
//!
//! Counters come from `playback_poc::sysinfo` (private bytes, working set, handles) and, once a D3D11 device of this process exists, from
//! DXGI `QueryVideoMemoryInfo` (dedicated / shared video memory of the process). CPU and I/O of every MomentForge process are sampled by the
//! calling script from outside.

use crate::thumbgen::MfThumbGenerator;
use library::query::{ClipQuery, Reader};
use library::thumbs::{ThumbCache, ThumbConfig, ThumbService, ThumbWant, thumb_key};
use playback_poc::media::Gpu;
use playback_poc::player::{Event, VideoPlayer, new_clock};
use playback_poc::sysinfo;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// One memory sample.
#[derive(Debug, Clone)]
struct Sample {
    stage: String,
    t_s: f64,
    private_mib: f64,
    working_set_mib: f64,
    handles: u32,
    vram_dedicated_mib: Option<f64>,
    vram_shared_mib: Option<f64>,
    note: String,
}

struct Profile {
    t0: Instant,
    samples: Vec<Sample>,
}

impl Profile {
    fn new() -> Self {
        Self {
            t0: Instant::now(),
            samples: Vec::new(),
        }
    }

    fn mark(&mut self, stage: &str, note: impl Into<String>) {
        let mib = |b: u64| b as f64 / 1_048_576.0;
        let ded = crate::VRAM_DEDICATED.load(Ordering::Relaxed);
        let sh = crate::VRAM_SHARED.load(Ordering::Relaxed);
        let s = Sample {
            stage: stage.to_string(),
            t_s: self.t0.elapsed().as_secs_f64(),
            private_mib: mib(sysinfo::private_bytes()),
            working_set_mib: mib(sysinfo::working_set()),
            handles: sysinfo::handles(),
            vram_dedicated_mib: (ded + sh > 0).then(|| mib(ded)),
            vram_shared_mib: (ded + sh > 0).then(|| mib(sh)),
            note: note.into(),
        };
        println!(
            "STAGE {:<22} t={:>7.2}s private={:>8.1} MiB ws={:>8.1} MiB handles={:>5} {}",
            s.stage, s.t_s, s.private_mib, s.working_set_mib, s.handles, s.note
        );
        self.samples.push(s);
    }

    fn json(&self, mode: &str, extra: &str) -> String {
        let opt = |v: Option<f64>| v.map_or("null".to_string(), |x| format!("{x:.1}"));
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\n  \"mode\": \"{mode}\",\n  \"pid\": {},\n{extra}  \"samples\": [\n",
            std::process::id()
        );
        for (k, s) in self.samples.iter().enumerate() {
            let _ = writeln!(
                out,
                "    {{\"stage\": \"{}\", \"t_s\": {:.2}, \"private_mib\": {:.1}, \"working_set_mib\": {:.1}, \"handles\": {}, \"vram_dedicated_mib\": {}, \"vram_shared_mib\": {}, \"note\": \"{}\"}}{}\n",
                s.stage,
                s.t_s,
                s.private_mib,
                s.working_set_mib,
                s.handles,
                opt(s.vram_dedicated_mib),
                opt(s.vram_shared_mib),
                s.note.replace('"', "'"),
                if k + 1 < self.samples.len() { "," } else { "" }
            );
        }
        out.push_str("  ]\n}\n");
        out
    }
}

fn arg(name: &str) -> Option<String> {
    let v: Vec<String> = std::env::args().collect();
    v.iter()
        .position(|a| a == name)
        .and_then(|i| v.get(i + 1))
        .cloned()
}

fn num(name: &str, default: usize) -> usize {
    arg(name).and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Opens `path` the way the library's player does (hardware decode, scaled output), decodes and presents frames for at least `play`
/// and closes it again. A cycle that presented no frame is an error: the scenario must really decode what it claims to exercise.
fn open_play_close(gpu: &Gpu, path: &str, play: Duration) -> Result<u32, String> {
    let clock = new_clock(0);
    let mut player =
        VideoPlayer::open_scaled(path, gpu, true, false, clock, Some((960, 540)), true)?;
    player.seek(0, true);
    let start = Instant::now();
    let give_up = start + Duration::from_secs(5);
    let mut shown = 0u32;
    while Instant::now() < give_up && (shown == 0 || start.elapsed() < play) {
        match player.step(Duration::from_millis(20), false)? {
            Event::Presented { .. } => shown += 1,
            Event::EndOfStream => break,
            _ => {}
        }
    }
    drop(player);
    gpu.flush();
    if shown == 0 {
        return Err("no frame was presented in this cycle".into());
    }
    Ok(shown)
}

/// Entry point; returns the process exit code.
pub fn run(mode: &str) -> i32 {
    let Some(dir) = arg("--library-dir") else {
        eprintln!("--library-dir DIR required");
        return 2;
    };
    let dir = std::path::PathBuf::from(dir);
    let workers = num("--workers", 2);
    let want_n = num("--thumbs", 200);
    let cycles = num("--cycles", 100);
    let mut p = Profile::new();
    p.mark("process_start", "no media framework, no database");

    if let Err(e) = playback_poc::media::startup() {
        eprintln!("media startup: {e}");
        return 1;
    }
    p.mark("media_framework_init", "COM + Media Foundation started");

    let db = dir.join("library.db");
    let reader = match Reader::open(&db) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("cannot open {}: {e}", db.display());
            return 1;
        }
    };
    p.mark("sqlite_open", "read connection open");
    let rows_all = reader
        .page(&ClipQuery::default(), 0, 1000)
        .unwrap_or_default();
    p.mark("placeholders", format!("{} rows in memory", rows_all.len()));
    // only clips the real pipeline can decode (complete H.264 metadata, file present), as the windowed benchmark selects them
    let rows: Vec<_> = rows_all
        .iter()
        .filter(|r| {
            r.video_codec.as_deref() == Some("h264")
                && r.meta_state == media_core::model::MetaState::Complete
                && Path::new(&r.path).is_file()
        })
        .cloned()
        .collect();

    let cache_dir = dir.join("thumbs");
    let cache = match ThumbCache::open(&cache_dir, 256 * 1_048_576) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("cache: {e}");
            return 1;
        }
    };
    let on_disk = cache.len();
    let mut extra = String::new();
    let clip_path = rows
        .iter()
        .find(|r| r.video_codec.as_deref() == Some("h264") && Path::new(&r.path).is_file())
        .map(|r| r.path.clone());

    match mode {
        "warm" => {
            let mut hit = 0usize;
            let mut bytes = 0usize;
            for r in rows.iter().take(want_n) {
                let key = thumb_key(&r.uid, r.size_bytes, r.modified_ms);
                if let Some(t) = cache.get(&key) {
                    hit += 1;
                    bytes += t.bytes();
                }
            }
            p.mark(
                "disk_read",
                format!(
                    "{hit} thumbnails read from {on_disk} on disk, {bytes} B decoded transiently"
                ),
            );
            let _ = write!(
                extra,
                "  \"disk_entries\": {on_disk},\n  \"disk_hits\": {hit},\n"
            );
        }
        "cold" => {
            let svc = ThumbService::start(
                ThumbConfig {
                    workers,
                    ..ThumbConfig::default()
                },
                Arc::clone(&cache),
                Arc::new(MfThumbGenerator),
            );
            p.mark(
                "thumb_service_started",
                format!("{workers} workers, no GPU device yet"),
            );
            let wants: Vec<ThumbWant> = rows
                .iter()
                .take(want_n)
                .map(|r| ThumbWant {
                    id: r.id,
                    key: thumb_key(&r.uid, r.size_bytes, r.modified_ms),
                    path: r.path.clone().into(),
                })
                .collect();
            let deadline = Instant::now() + Duration::from_secs(240);
            let mut done = 0usize;
            let mut next_mark = 25usize;
            let mut fed = 0usize;
            let mut reasons: std::collections::BTreeMap<String, usize> =
                std::collections::BTreeMap::new();
            let t_gen = Instant::now();
            while done < wants.len() && Instant::now() < deadline {
                // keep the queue topped up with the next window (the queue limit is 256)
                let (q, inflight, ready) = svc.load();
                if fed < wants.len() && q + inflight + ready < 64 {
                    fed = (fed + 64).min(wants.len());
                    svc.want(&wants[done.min(wants.len())..fed]);
                }
                let got = svc.poll(32);
                if got.is_empty() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                for g in &got {
                    if let Err(e) = &g.result {
                        *reasons
                            .entry(e.chars().take(90).collect::<String>())
                            .or_insert(0usize) += 1;
                    }
                }
                done += got.len();
                if done >= next_mark {
                    p.mark("generating", format!("{done}/{} results", wants.len()));
                    next_mark += 25;
                }
            }
            let st = svc.stats();
            let generated = st.generated.load(Ordering::Relaxed);
            let failed = st.failed.load(Ordering::Relaxed);
            p.mark(
                "generation_done",
                format!(
                    "{done} results, {generated} decoded, {} cache hits, {failed} failed, {:.1}s",
                    st.cache_hits.load(Ordering::Relaxed),
                    t_gen.elapsed().as_secs_f64()
                ),
            );
            for (reason, n) in &reasons {
                println!("FAILURE {n:>5} x {reason}");
            }
            let _ = write!(
                extra,
                "  \"workers\": {workers},\n  \"requested\": {},\n  \"results\": {done},\n  \"generated\": {generated},\n  \"failed\": {failed},\n  \"generation_seconds\": {:.2},\n  \"disk_cache_bytes\": {},\n",
                wants.len(),
                t_gen.elapsed().as_secs_f64(),
                cache.total_bytes()
            );
            if let Some(path) = &clip_path {
                match Gpu::new(None) {
                    Ok(gpu) => {
                        crate::sample_vram(&gpu);
                        p.mark("player_gpu_device", "device of the player thread created");
                        match open_play_close(&gpu, path, Duration::from_secs(2)).map(|_| ()) {
                            Ok(()) => {
                                crate::sample_vram(&gpu);
                                p.mark(
                                    "clip_closed",
                                    "opened, played 2 s, closed, context flushed",
                                );
                            }
                            Err(e) => p.mark("clip_error", e),
                        }
                    }
                    Err(e) => p.mark("player_gpu_error", e),
                }
            }
            for secs in [0u64, 5, 10] {
                if secs > 0 {
                    std::thread::sleep(Duration::from_secs(5));
                }
                p.mark(
                    "settle_service_alive",
                    format!("+{secs} s idle, workers still alive"),
                );
            }
            drop(svc);
            p.mark(
                "service_dropped",
                "workers joined, thread-local devices dropped",
            );
            std::thread::sleep(Duration::from_secs(5));
            p.mark("after_drop_5s", "+5 s");
        }
        "cycles" => {
            let Some(path) = clip_path else {
                eprintln!("no playable clip in the library");
                return 1;
            };
            let gpu = match Gpu::new(None) {
                Ok(g) => g,
                Err(e) => {
                    eprintln!("gpu: {e}");
                    return 1;
                }
            };
            crate::sample_vram(&gpu);
            p.mark("player_gpu_device", "device created, no clip yet");
            let warmup = num("--warmup", 10);
            let (mut frames, mut completed) = (0u64, 0usize);
            for c in 1..=cycles + warmup {
                match open_play_close(&gpu, &path, Duration::from_millis(300)) {
                    Ok(n) => {
                        frames += u64::from(n);
                        completed += 1;
                    }
                    Err(e) => {
                        p.mark("cycle_error", format!("cycle {c}: {e}"));
                        break;
                    }
                }
                crate::sample_vram(&gpu);
                if c <= warmup {
                    if c == warmup {
                        p.mark("warmup_end", format!("{warmup} warm-up cycles done"));
                    }
                } else if (c - warmup).is_multiple_of(5) || c == warmup + 1 {
                    p.mark("cycle", format!("cycle {}", c - warmup));
                }
            }
            let _ = write!(
                extra,
                "  \"warmup\": {warmup},
  \"cycles_requested\": {cycles},
  \"cycles_completed_incl_warmup\": {completed},
  \"frames_presented\": {frames},
"
            );
            std::thread::sleep(Duration::from_secs(5));
            p.mark("after_cycles_5s", "+5 s idle");
        }
        other => {
            eprintln!("unknown mode {other} (cold|warm|cycles)");
            return 2;
        }
    }
    if let Some(out) = arg("--out") {
        if let Err(e) = std::fs::write(&out, p.json(mode, &extra)) {
            eprintln!("cannot write {out}: {e}");
            return 1;
        }
        println!("written {out}");
    }
    0
}
