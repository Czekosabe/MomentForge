//! Task 051: the whole path of Instant Replay on OUR OWN WGC test window (`mf-capwin`, frame number in every picture), separate from the synthetic trial.
//!
//! Source: Windows.Graphics.Capture of one verified own test window through the existing recording seam (`start_own_test_window`: select, authorise, start).
//! Nothing else is captured: no monitor, desktop, other window, microphone or system sound. The three audio tracks are SYNTHETIC (generated, not captured):
//! there is no authorised audio input. The engine is the real one (FFmpeg/NVENC, exact save). Every clip is checked picture by picture against the frame
//! number the window actually showed in each slot (read back from the very picture handed to the engine), independently of the engine's own counters.
//! `#[ignore]`: the window is visible for about 100 s; run it through `scripts/test-replay-engine.ps1 -Target wgc`.
use capture_win::identity::TargetSpec;
use capture_win::source_window::start_own_test_window;
use proc_job::ProcessIdentity;
use recording_core::feed::{BufferPool, FeedEvent, FrameFeed};
use recording_core::synthetic::read_index;
use replay_buffer::SourceKey;
use replay_engine::session::Engine;
use replay_engine::synth::SynthProvider;
use replay_engine::types::{EncoderKind, EngineConfig, ExportStrategy, MediaProvider, SlotResult};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const W: u32 = 640;
const H: u32 = 360;
const FPS: u32 = 60;

struct Fixture(Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ffmpeg_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tools")
        .join("ffmpeg-lgpl")
        .join("n8.1")
        .join("ffmpeg-n8.1-latest-win64-lgpl-shared-8.1")
        .join("bin")
}

/// Our own test window, started by this test and ended by it (hard cap of the fixture: `--seconds`).
fn start_window(seconds: u64) -> (Fixture, TargetSpec) {
    let nonce = format!(
        "{:012x}{:012x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() & 0xFFFF_FFFF_FFFF)
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_mf-capwin"))
        .args(["--nonce", &nonce])
        .args(["--w", &W.to_string(), "--h", &H.to_string()])
        .args(["--hz", &FPS.to_string(), "--seconds", &seconds.to_string()])
        .args(["--script", ""])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .expect("mf-capwin");
    let out = child.stdout.take().expect("stdout");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let ready = loop {
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(l) if l.starts_with("READY") => break l,
            Ok(_) => {}
            Err(e) => panic!("the test window did not become ready: {e}"),
        }
    };
    let get = |k: &str| {
        ready
            .split_whitespace()
            .find_map(|t| t.strip_prefix(&format!("{k}=")).map(str::to_string))
    };
    let pid: u32 = get("pid").and_then(|v| v.parse().ok()).expect("pid");
    let hwnd: u64 = get("hwnd").and_then(|v| v.parse().ok()).expect("hwnd");
    let created = ProcessIdentity::of(pid).map_or(0, |p| p.start);
    assert_ne!(created, 0, "the creation time of our own process");
    // keep draining the fixture's output so that it never blocks on a full pipe
    std::thread::spawn(move || while rx.recv().is_ok() {});
    (
        Fixture(child),
        TargetSpec {
            pid,
            hwnd,
            created,
            nonce,
        },
    )
}

/// The window pictures on the engine's slot clock: the synthetic provider paces the slots and brings the (synthetic) audio; the picture of every slot is the
/// newest one the window delivered (a slot without a new picture repeats the previous one - counted). The number read from the picture is logged per slot.
struct WindowSlots {
    inner: SynthProvider,
    feed: Box<dyn FrameFeed>,
    pool: Arc<BufferPool>,
    begun: bool,
    latest: Option<Vec<u8>>,
    ids: Arc<Mutex<Vec<Option<u32>>>>,
    fresh: Arc<AtomicU64>,
    stale: Arc<AtomicU64>,
}

impl MediaProvider for WindowSlots {
    fn origin(&self) -> Instant {
        self.inner.origin()
    }
    fn source(&self) -> SourceKey {
        self.inner.source()
    }
    fn next_slot(&mut self) -> SlotResult {
        if !self.begun {
            self.feed.begin(self.pool.clone()).expect("begin");
            self.begun = true;
        }
        let mut slot = match self.inner.next_slot() {
            SlotResult::Slot(s) => s,
            other => return other,
        };
        let mut got_new = false;
        loop {
            match self.feed.next(Duration::ZERO) {
                FeedEvent::Picture { data, .. } => {
                    got_new = true;
                    if let Some(old) = self.latest.replace(data) {
                        self.pool.put(old);
                    }
                }
                FeedEvent::Idle | FeedEvent::Returned(_) => break,
                FeedEvent::Lost => return SlotResult::Lost("window-lost"),
                FeedEvent::End => return SlotResult::Lost("window-feed-ended"),
            }
        }
        let id = match &self.latest {
            Some(pic) => {
                let w = W as usize;
                slot.video.clone_from(pic);
                read_index(|x, y| pic[(y * w + x) * 4])
            }
            None => None,
        };
        if got_new {
            self.fresh.fetch_add(1, Ordering::Relaxed);
        } else {
            self.stale.fetch_add(1, Ordering::Relaxed);
        }
        self.ids.lock().expect("ids").push(id);
        SlotResult::Slot(slot)
    }
}

fn config(work: &Path, library: &Path, call_log: &Path) -> EngineConfig {
    EngineConfig {
        ffmpeg: ffmpeg_dir().join("ffmpeg.exe"),
        ffprobe: ffmpeg_dir().join("ffprobe.exe"),
        root: work.join("buffer"),
        library_roots: vec![library.to_path_buf()],
        width: W,
        height: H,
        fps: FPS,
        tracks: vec!["game".into(), "messenger".into(), "microphone".into()],
        video_kbps: 4000,
        encoder: EncoderKind::Nvenc,
        fragment_seconds: 1,
        history: Duration::from_secs(60),
        max_bytes: 400 * 1024 * 1024,
        max_segments: 200,
        max_saves: 4,
        tail_wait: Duration::from_secs(6),
        export_budget_bytes: 2 * 1024 * 1024 * 1024,
        call_log: Some(call_log.to_path_buf()),
        keep_buffer: false,
        verify_encoder: true,
        strategy: ExportStrategy::Exact,
    }
}

#[test]
#[ignore = "own WGC test window (visible ~100 s) + real FFmpeg/NVENC; scripts/test-replay-engine.ps1 -Target wgc"]
fn two_clips_of_our_own_window_are_exact_picture_by_picture() {
    // a fresh folder in the CURRENT task's area, created atomically and never reused or deleted (Task 053; at commit 46: `task051/it/wgc-<pid>` + `remove_dir_all`)
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("perf-results")
        .join("task053")
        .join("it");
    std::fs::create_dir_all(&base).expect("evidence base");
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let work = (0..10_000u32)
        .find_map(|n| {
            let d = base.join(format!("wgc-{}-{ms}-{n}", std::process::id()));
            std::fs::create_dir(&d).ok().map(|()| d)
        })
        .expect("a free evidence folder name");
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let work = std::fs::canonicalize(&work).expect("canonical");
    let library = std::fs::canonicalize(&library).expect("canonical");
    let clips = std::fs::canonicalize(&clips).expect("canonical");
    let call_log = work.join("calls.log");

    let (_window, spec) = start_window(150);
    let stop = Arc::new(AtomicBool::new(false));
    let (_slot, feed) = start_own_test_window(&spec, stop.clone())
        .expect("the own window starts through the whole source model");
    assert_eq!(
        feed.picture_size(),
        Some((W, H)),
        "the window has the recorded size"
    );
    let (synth, _c) = SynthProvider::new(
        W as usize,
        H as usize,
        FPS,
        3,
        Some(110 * 60),
        Duration::from_millis(1500),
        33,
    );
    let ids = Arc::new(Mutex::new(Vec::new()));
    let (fresh, stale) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let provider = WindowSlots {
        inner: synth,
        feed,
        pool: BufferPool::new(8, (W * H * 4) as usize),
        begun: false,
        latest: None,
        ids: ids.clone(),
        fresh: fresh.clone(),
        stale: stale.clone(),
    };
    let cfg = config(&work, &library, &call_log);
    let (ffmpeg, ffprobe) = (cfg.ffmpeg.clone(), cfg.ffprobe.clone());
    let engine = Engine::start(cfg, Box::new(provider)).expect("start");

    // the first save: 30 s, accepted 52.37 s after the session origin (in the middle of a one second fragment)
    let at = engine.origin() + Duration::from_millis(52_370);
    while Instant::now() < at {
        std::thread::sleep(Duration::from_millis(10));
    }
    let h1 = engine
        .request_save(Instant::now(), Duration::from_secs(30), &clips)
        .expect("first save accepted");
    // the second one 10 s later; capture goes on meanwhile
    let at2 = Instant::now() + Duration::from_secs(10);
    while Instant::now() < at2 {
        std::thread::sleep(Duration::from_millis(10));
    }
    let h2 = engine
        .request_save(Instant::now(), Duration::from_secs(30), &clips)
        .expect("second save accepted");
    let r1 = h1.wait(Duration::from_secs(120)).expect("report 1");
    let r2 = h2.wait(Duration::from_secs(120)).expect("report 2");
    let st = engine.stats();
    println!("WGC reports: {r1:?}\nWGC reports: {r2:?}\nWGC stats: {st:?}");
    let stop_report = engine.stop(Duration::from_secs(20));
    stop.store(true, Ordering::SeqCst);
    println!(
        "WGC window slots: fresh {} stale {}",
        fresh.load(Ordering::Relaxed),
        stale.load(Ordering::Relaxed)
    );
    let ids = ids.lock().expect("ids").clone();

    for (k, r) in [(1, &r1), (2, &r2)] {
        assert!(r.failure.is_none() && r.complete, "clip {k}: {r:?}");
        let path = r.path.clone().expect("clip");
        let (first, last) = (
            r.first_slot.expect("first") as usize,
            r.last_slot.expect("last") as usize,
        );
        let facts =
            recording_core::verify::video_facts(&ffmpeg, &ffprobe, &path).expect("decode the clip");
        let decoded = facts.indices;
        let expected = &ids[first..=last];
        let phase_ms = (r.t_us % 1_000_000) / 1000;
        println!(
            "WGC clip {k}: T {} us (phase in fragment {phase_ms} ms), slots {first}..{last} = {} pictures, decoded {}, window ids {:?}..{:?}, ready {} ms",
            r.t_us,
            expected.len(),
            decoded.len(),
            expected.first(),
            expected.last(),
            r.ready_ms
        );
        assert_eq!(decoded.len(), 1800, "30 s at 60 fps");
        assert_eq!(
            decoded.as_slice(),
            expected,
            "clip {k}: every picture is the one the window showed in that slot"
        );
        // the window's own numbering inside the clip: repeats (a slot without a new window picture) and skipped numbers (a window picture no slot took)
        let ids_in: Vec<u32> = decoded.iter().flatten().copied().collect();
        assert_eq!(
            ids_in.len(),
            1800,
            "every picture carries a readable number"
        );
        let (mut repeats, mut skipped, mut backwards) = (0u64, 0u64, 0u64);
        for w in ids_in.windows(2) {
            match w[1].cmp(&w[0]) {
                std::cmp::Ordering::Equal => repeats += 1,
                std::cmp::Ordering::Less => backwards += 1,
                std::cmp::Ordering::Greater => skipped += u64::from(w[1] - w[0] - 1),
            }
        }
        println!(
            "WGC clip {k}: window numbers repeat {repeats}, skipped {skipped}, backwards {backwards}"
        );
        assert_eq!(backwards, 0);
        assert!(
            repeats + skipped <= 18,
            "at most 1 % of the pictures show a timing jitter of the window: repeats {repeats} skipped {skipped}"
        );
    }
    // the second clip starts 10 s after the first (600 slots +-1), and the window numbering keeps going (no restart of capture)
    let (f1, f2) = (r1.first_slot.expect("first"), r2.first_slot.expect("first"));
    assert!(
        (f2 as i64 - f1 as i64 - 600).abs() <= 2,
        "clip starts {f1} and {f2}"
    );
    assert_eq!(st.encoder_starts, 1);
    assert_eq!(
        (st.fragments_rejected, st.pinned_segments),
        (0, 0),
        "{st:?}"
    );
    assert_eq!(stop_report.leftover_files, 0);
    let names: Vec<_> = std::fs::read_dir(&clips)
        .expect("clips")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert!(
        names.len() == 2
            && names
                .iter()
                .all(|n| n.ends_with(".mp4") && !n.starts_with('.')),
        "{names:?}"
    );
}
