//! The Instant Replay media provider of a SELECTED WINDOW (Task 053): the product adapter between a verified window feed (the `FrameFeed` seam of the
//! recording core: Windows.Graphics.Capture of ONE window whose identity was verified before the feed was created) and the shared replay engine.
//!
//! * Nothing here chooses a source. The caller hands over a feed that is already bound to a verified identity (process id, creation time, window handle);
//!   the source key of the session is derived from exactly that binding, so another window, another process or a reused handle is another source.
//! * The slot clock is the adapter's own: slot `k` begins at `origin + k / fps`. The picture of a slot is the newest picture whose capture moment (`at`, taken
//!   in the capture callback) is NOT after the beginning of the slot. A picture produced after a save command (T) therefore never goes into a slot that
//!   begins before T: the clip `[T - X, T)` holds no material that did not exist at T.
//! * A slot without a new picture repeats the previous one (a window that does not change delivers nothing: that is not a loss); the repeats are counted.
//! * A picture of another size, a lost or ended feed ends the session (`SlotResult::Lost`): the engine never switches to another window and never mixes the
//!   pictures of two sources into one history.
//! * Audio is INJECTED ([`SlotAudio`]): no audio input is authorised, so the product default is silence and the non-distributed integration target injects
//!   three controlled synthetic streams.
//! * No generator, no pattern number and no test window is known here.
//!
//! The adapter is not reachable from the product while `INSTANT_REPLAY_RELEASED` is `false`: the panel is built with the not-released backend and no command
//! line flag, environment variable or setting builds this provider.

#![allow(
    dead_code,
    reason = "built only by the non-distributed integration target and by tests while INSTANT_REPLAY_RELEASED is false"
)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use recording_core::feed::{BufferPool, FeedEvent, FrameFeed};
use recording_core::session::SourceBinding;
use replay_buffer::{SourceKey, SourceKind};
use replay_engine::types::{MediaProvider, Slot, SlotResult};

/// Where the audio of a slot comes from. The slot clock belongs to the adapter; the audio source only fills the slot it is asked for.
pub trait SlotAudio: Send {
    /// One entry per track: `samples` stereo `s16le` samples (4 bytes each) that belong to slot number `slot`.
    fn slot(&mut self, slot: u64, samples: usize) -> Vec<Vec<u8>>;
}

/// Silence on `tracks` tracks: the product default while no audio input is authorised.
#[derive(Debug, Clone, Copy)]
pub struct SilentAudio {
    pub tracks: usize,
}

impl SlotAudio for SilentAudio {
    fn slot(&mut self, _slot: u64, samples: usize) -> Vec<Vec<u8>> {
        vec![vec![0u8; samples * 4]; self.tracks]
    }
}

/// What the adapter counts about its own stage (shared with whoever watches the run).
#[derive(Debug, Default)]
pub struct WindowStats {
    /// Slots that took a picture newer than the previous slot's.
    pub fresh: AtomicU64,
    /// Slots that repeated the previous picture (no newer picture existed at their beginning).
    pub repeated: AtomicU64,
    /// Pictures received from the feed.
    pub received: AtomicU64,
    /// Pictures that were superseded by a newer one before any slot could use them.
    pub superseded: AtomicU64,
    /// Pictures discarded because they did not have the configured size.
    pub wrong_size: AtomicU64,
}

/// A picture waiting for its slot.
struct Pending {
    at: Instant,
    data: Vec<u8>,
}

/// The pictures the adapter holds at most: a bounded queue, never a growing one.
const PENDING_MAX: usize = 4;

/// Which picture the slot beginning at `slot_start` takes. Returns the picture and whether it is newer than `current`; pictures that are older than the chosen
/// one are returned in `spent` (to the pool). Pure: the unit tests drive it with invented moments.
fn pick(
    pending: &mut VecDeque<Pending>,
    current: &mut Option<Vec<u8>>,
    slot_start: Instant,
    spent: &mut Vec<Vec<u8>>,
) -> Option<bool> {
    let mut chosen: Option<Pending> = None;
    while pending.front().is_some_and(|p| p.at <= slot_start) {
        let p = pending.pop_front().expect("front");
        if let Some(older) = chosen.replace(p) {
            spent.push(older.data);
        }
    }
    match chosen {
        Some(p) => {
            if let Some(prev) = current.replace(p.data) {
                spent.push(prev);
            }
            Some(true)
        }
        None => current.as_ref().map(|_| false),
    }
}

struct Live {
    feed: Box<dyn FrameFeed>,
    pending: VecDeque<Pending>,
    current: Option<Vec<u8>>,
    next: u64,
    /// The feed said the source is gone, or a picture had the wrong size: the next slot ends the session.
    ended: Option<&'static str>,
}

pub struct WindowProvider {
    key: SourceKey,
    width: u32,
    height: u32,
    fps: u32,
    pool: Arc<BufferPool>,
    /// Set by the first call of `origin` (the start of the feed and the wait for the first picture happen on the thread that starts the engine, never on the
    /// user interface).
    origin: Arc<OnceLock<Instant>>,
    first_picture_wait: Duration,
    live: Mutex<Live>,
    audio: Mutex<Box<dyn SlotAudio>>,
    stats: Arc<WindowStats>,
    /// Test target only: sees the picture of every slot (slot number, BGRA bytes) just before it goes to the engine. The product never sets it.
    tap: Mutex<Option<SlotTap>>,
}

/// A watcher of the pictures that go to the engine.
pub type SlotTap = Box<dyn FnMut(u64, &[u8]) + Send>;

/// The session key of a verified window: process id, creation time and handle together. A process that reuses the handle value, a process that reuses the id
/// and a window of another process are all different sources.
#[must_use]
pub fn source_key(b: &SourceBinding) -> SourceKey {
    let mut bytes = Vec::with_capacity(20);
    bytes.extend_from_slice(&b.pid.to_le_bytes());
    bytes.extend_from_slice(&b.created.to_le_bytes());
    bytes.extend_from_slice(&b.hwnd.to_le_bytes());
    SourceKey {
        kind: SourceKind::Window,
        token: replay_engine::isobmff::fnv1a(&bytes),
    }
}

impl WindowProvider {
    /// `feed` is already bound to a verified window; its pictures must have `width x height` (the size the feed announced before it began).
    #[must_use]
    pub fn new(
        feed: Box<dyn FrameFeed>,
        width: u32,
        height: u32,
        fps: u32,
        audio: Box<dyn SlotAudio>,
    ) -> (Self, Arc<WindowStats>) {
        let stats = Arc::new(WindowStats::default());
        let key = source_key(&feed.binding());
        let pool = BufferPool::new(PENDING_MAX + 2, (width as usize) * (height as usize) * 4);
        (
            Self {
                key,
                width,
                height,
                fps,
                pool,
                origin: Arc::new(OnceLock::new()),
                first_picture_wait: Duration::from_secs(10),
                live: Mutex::new(Live {
                    feed,
                    pending: VecDeque::new(),
                    current: None,
                    next: 0,
                    ended: None,
                }),
                audio: Mutex::new(audio),
                stats: Arc::clone(&stats),
                tap: Mutex::new(None),
            },
            stats,
        )
    }

    /// The origin of the session timeline, filled by the first call of `MediaProvider::origin` (so that a test target can place a command on the axis).
    #[must_use]
    pub fn origin_handle(&self) -> Arc<OnceLock<Instant>> {
        Arc::clone(&self.origin)
    }

    /// Installs a watcher of the slots' pictures (the non-distributed test target).
    #[must_use]
    pub fn with_tap(self, tap: SlotTap) -> Self {
        *self.tap.lock().unwrap_or_else(|e| e.into_inner()) = Some(tap);
        self
    }

    /// Changes how long the first picture is waited for (tests).
    #[must_use]
    pub fn with_first_picture_wait(mut self, wait: Duration) -> Self {
        self.first_picture_wait = wait;
        self
    }

    fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// Takes everything the feed has ready (no waiting) into the bounded queue.
    fn drain(&self, live: &mut Live) {
        loop {
            match live.feed.next(Duration::ZERO) {
                FeedEvent::Picture { data, at } => {
                    self.stats.received.fetch_add(1, Ordering::Relaxed);
                    if data.len() != self.frame_bytes() {
                        self.stats.wrong_size.fetch_add(1, Ordering::Relaxed);
                        self.pool.put(data);
                        live.ended = Some("window-resized");
                        continue;
                    }
                    // a picture without a capture moment belongs to the moment it is received
                    let at = at.unwrap_or_else(Instant::now);
                    if live.pending.len() == PENDING_MAX
                        && let Some(old) = live.pending.pop_front()
                    {
                        self.stats.superseded.fetch_add(1, Ordering::Relaxed);
                        self.pool.put(old.data);
                    }
                    live.pending.push_back(Pending { at, data });
                }
                FeedEvent::Idle | FeedEvent::Returned(_) => break,
                FeedEvent::Lost => {
                    live.ended = Some("window-lost");
                    break;
                }
                FeedEvent::End => {
                    live.ended = Some("window-feed-ended");
                    break;
                }
            }
        }
    }

    fn prepare(&self) -> Instant {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        if live.feed.begin(Arc::clone(&self.pool)).is_err() {
            live.ended = Some("window-feed-failed");
            return Instant::now();
        }
        let deadline = Instant::now() + self.first_picture_wait;
        while Instant::now() < deadline && live.pending.is_empty() && live.ended.is_none() {
            // wait for the first picture in short steps; the engine start-up runs on its own thread
            match live.feed.next(Duration::from_millis(50)) {
                FeedEvent::Picture { data, at } => {
                    self.stats.received.fetch_add(1, Ordering::Relaxed);
                    if data.len() == self.frame_bytes() {
                        live.pending.push_back(Pending {
                            at: at.unwrap_or_else(Instant::now),
                            data,
                        });
                    } else {
                        self.pool.put(data);
                        live.ended = Some("window-resized");
                    }
                }
                FeedEvent::Lost => live.ended = Some("window-lost"),
                FeedEvent::End => live.ended = Some("window-feed-ended"),
                FeedEvent::Idle | FeedEvent::Returned(_) => {}
            }
        }
        match live.pending.front() {
            // slot 0 begins a little after the first picture so that the picture exists at the beginning of the slot
            Some(p) => p.at + Duration::from_millis(50),
            None => {
                live.ended.get_or_insert("window-no-picture");
                Instant::now()
            }
        }
    }
}

impl MediaProvider for WindowProvider {
    fn origin(&self) -> Instant {
        *self.origin.get_or_init(|| self.prepare())
    }

    fn source(&self) -> SourceKey {
        self.key.clone()
    }

    fn next_slot(&mut self) -> SlotResult {
        let origin = self.origin();
        let (k, slot_start, slot_end, per) = {
            let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
            let k = live.next;
            let dt = |n: u64| Duration::from_secs_f64(n as f64 / f64::from(self.fps));
            (
                k,
                origin + dt(k),
                origin + dt(k + 1),
                (48_000 / self.fps) as usize,
            )
        };
        // the slot is complete only when it has ended: every picture captured before its beginning has been delivered by then
        if let Some(d) = slot_end.checked_duration_since(Instant::now()) {
            std::thread::sleep(d);
        }
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        self.drain(&mut live);
        let live = &mut *live;
        if let Some(why) = live.ended {
            return SlotResult::Lost(why);
        }
        let mut spent = Vec::new();
        let fresh = pick(&mut live.pending, &mut live.current, slot_start, &mut spent);
        for b in spent {
            self.pool.put(b);
        }
        let Some(fresh) = fresh else {
            // no picture exists yet at the beginning of this slot: nothing is invented (only possible right after the start)
            live.ended = Some("window-no-picture");
            return SlotResult::Lost("window-no-picture");
        };
        if fresh {
            self.stats.fresh.fetch_add(1, Ordering::Relaxed);
        } else {
            self.stats.repeated.fetch_add(1, Ordering::Relaxed);
        }
        live.next = k + 1;
        let video = live.current.clone().expect("a current picture");
        if let Some(tap) = self.tap.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            tap(k, &video);
        }
        let audio = self
            .audio
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .slot(k, per);
        SlotResult::Slot(Slot { video, audio })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recording_core::feed::FeedStats;
    use std::sync::mpsc;

    fn pic(tag: u8) -> Vec<u8> {
        vec![tag; 16]
    }

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn a_picture_captured_after_the_beginning_of_a_slot_never_goes_into_it() {
        let base = Instant::now();
        let mut pending: VecDeque<Pending> = VecDeque::new();
        let mut current = None;
        let mut spent = Vec::new();
        pending.push_back(Pending {
            at: at(base, 10),
            data: pic(1),
        });
        pending.push_back(Pending {
            at: at(base, 40),
            data: pic(2),
        });
        // slot beginning at 16 ms: only the picture of 10 ms exists for it
        assert_eq!(
            pick(&mut pending, &mut current, at(base, 16), &mut spent),
            Some(true)
        );
        assert_eq!(current, Some(pic(1)));
        assert_eq!(
            pending.len(),
            1,
            "the picture of 40 ms waits for a later slot"
        );
        // slot beginning at 33 ms: the 40 ms picture is still the future -> the previous picture is repeated
        assert_eq!(
            pick(&mut pending, &mut current, at(base, 33), &mut spent),
            Some(false)
        );
        assert_eq!(current, Some(pic(1)));
        // slot beginning at 50 ms: now it is taken
        assert_eq!(
            pick(&mut pending, &mut current, at(base, 50), &mut spent),
            Some(true)
        );
        assert_eq!(current, Some(pic(2)));
        // a picture produced EXACTLY at a slot's beginning belongs to it; one nanosecond later does not
        pending.push_back(Pending {
            at: at(base, 100),
            data: pic(3),
        });
        pending.push_back(Pending {
            at: at(base, 100) + Duration::from_nanos(1),
            data: pic(4),
        });
        assert_eq!(
            pick(&mut pending, &mut current, at(base, 100), &mut spent),
            Some(true)
        );
        assert_eq!(current, Some(pic(3)));
    }

    #[test]
    fn of_several_ready_pictures_the_newest_wins_and_the_rest_go_back_to_the_pool() {
        let base = Instant::now();
        let mut pending: VecDeque<Pending> = VecDeque::new();
        let mut current = Some(pic(9));
        let mut spent = Vec::new();
        for (ms, tag) in [(1, 1), (5, 2), (9, 3)] {
            pending.push_back(Pending {
                at: at(base, ms),
                data: pic(tag),
            });
        }
        assert_eq!(
            pick(&mut pending, &mut current, at(base, 16), &mut spent),
            Some(true)
        );
        assert_eq!(current, Some(pic(3)));
        assert_eq!(
            spent.len(),
            3,
            "two superseded pictures and the previous current one are given back"
        );
        assert!(pending.is_empty());
    }

    #[test]
    fn without_any_picture_nothing_is_invented() {
        let base = Instant::now();
        let mut pending: VecDeque<Pending> = VecDeque::new();
        let mut current = None;
        let mut spent = Vec::new();
        assert_eq!(
            pick(&mut pending, &mut current, at(base, 16), &mut spent),
            None
        );
    }

    #[test]
    fn the_source_key_is_the_whole_verified_identity() {
        let a = SourceBinding {
            pid: 10,
            created: 1000,
            hwnd: 77,
        };
        let k = source_key(&a);
        assert_eq!(k.kind, SourceKind::Window);
        assert_eq!(k, source_key(&a));
        assert_ne!(
            k,
            source_key(&SourceBinding { hwnd: 78, ..a }),
            "another handle"
        );
        assert_ne!(
            k,
            source_key(&SourceBinding { pid: 11, ..a }),
            "another process"
        );
        assert_ne!(
            k,
            source_key(&SourceBinding { created: 1001, ..a }),
            "the same id reused by a newer process"
        );
    }

    /// A feed driven from a channel; `begin` is recorded.
    struct ScriptedFeed {
        binding: SourceBinding,
        rx: mpsc::Receiver<FeedEvent>,
    }
    impl FrameFeed for ScriptedFeed {
        fn binding(&self) -> SourceBinding {
            self.binding
        }
        fn begin(&mut self, _pool: Arc<BufferPool>) -> Result<(), recording_core::RecError> {
            Ok(())
        }
        fn next(&mut self, timeout: Duration) -> FeedEvent {
            self.rx.recv_timeout(timeout).unwrap_or(FeedEvent::Idle)
        }
        fn stats(&self) -> FeedStats {
            FeedStats::default()
        }
    }

    fn provider(
        tx_events: impl FnOnce(&mpsc::Sender<FeedEvent>),
    ) -> (WindowProvider, Arc<WindowStats>) {
        let (tx, rx) = mpsc::channel();
        tx_events(&tx);
        std::mem::forget(tx); // the feed stays open: a silent source is not a lost one
        let feed = ScriptedFeed {
            binding: SourceBinding {
                pid: 1,
                created: 5,
                hwnd: 9,
            },
            rx,
        };
        let (p, s) = WindowProvider::new(
            Box::new(feed),
            2,
            2,
            60,
            Box::new(SilentAudio { tracks: 3 }),
        );
        (p.with_first_picture_wait(Duration::from_millis(500)), s)
    }

    #[test]
    fn slots_follow_the_adapters_clock_repeat_a_quiet_window_and_carry_silent_tracks() {
        let (mut p, stats) = provider(|tx| {
            tx.send(FeedEvent::Picture {
                data: vec![1; 16],
                at: Some(Instant::now()),
            })
            .expect("send");
        });
        let origin = p.origin();
        assert!(origin > Instant::now() - Duration::from_secs(1));
        let mut slots = Vec::new();
        for _ in 0..4 {
            match p.next_slot() {
                SlotResult::Slot(s) => slots.push(s),
                other => panic!("{other:?}"),
            }
        }
        assert!(
            slots.iter().all(|s| s.video == vec![1; 16]),
            "a window that never changes repeats its picture"
        );
        assert!(slots.iter().all(|s| {
            s.audio.len() == 3
                && s.audio
                    .iter()
                    .all(|a| a.len() == 800 * 4 && a.iter().all(|b| *b == 0))
        }));
        assert_eq!(stats.fresh.load(Ordering::Relaxed), 1);
        assert_eq!(stats.repeated.load(Ordering::Relaxed), 3);
        // the slots were produced in real time, not in a burst
        assert!(Instant::now() >= origin + Duration::from_secs_f64(4.0 / 60.0));
    }

    #[test]
    fn a_lost_window_a_wrong_sized_picture_and_a_missing_first_picture_end_the_session() {
        let (mut p, _) = provider(|tx| {
            tx.send(FeedEvent::Picture {
                data: vec![1; 16],
                at: Some(Instant::now()),
            })
            .expect("send");
            tx.send(FeedEvent::Lost).expect("send");
        });
        let _ = p.origin();
        assert!(matches!(p.next_slot(), SlotResult::Lost("window-lost")));
        let (mut p, stats) = provider(|tx| {
            tx.send(FeedEvent::Picture {
                data: vec![1; 16],
                at: Some(Instant::now()),
            })
            .expect("send");
            tx.send(FeedEvent::Picture {
                data: vec![2; 20],
                at: Some(Instant::now()),
            })
            .expect("send");
        });
        let _ = p.origin();
        assert!(matches!(p.next_slot(), SlotResult::Lost("window-resized")));
        assert_eq!(stats.wrong_size.load(Ordering::Relaxed), 1);
        let (mut p, _) = provider(|_| {});
        let _ = p.origin();
        assert!(matches!(
            p.next_slot(),
            SlotResult::Lost("window-no-picture")
        ));
    }

    #[test]
    fn the_queue_of_waiting_pictures_is_bounded() {
        let (mut p, stats) = provider(|tx| {
            let t = Instant::now();
            for i in 0..12u8 {
                tx.send(FeedEvent::Picture {
                    data: vec![i; 16],
                    at: Some(t),
                })
                .expect("send");
            }
        });
        let _ = p.origin();
        let _ = p.next_slot();
        let live = p.live.lock().expect("live");
        assert!(live.pending.len() <= PENDING_MAX);
        assert!(stats.received.load(Ordering::Relaxed) >= 5);
    }

    // ------------------------------------------------------------------------------------------------------------------------------------------------
    // The non-distributed integration target (Task 053): OUR OWN test window (`mf-capwin`) through the whole source model and this adapter into the real
    // backend and engine. The three audio tracks are injected here (no audio input is authorised). Nothing else is captured.
    // ------------------------------------------------------------------------------------------------------------------------------------------------

    use crate::replay_backend::{EngineBackend, EngineSettings, ProviderFactory};
    use crate::replay_model::{Refusal, ReplayBackend, SaveResult};
    use proc_job::ProcessIdentity;
    use std::io::{BufRead, BufReader};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::AtomicBool;

    struct InjectedAudio {
        tracks: usize,
        fps: u32,
    }

    impl SlotAudio for InjectedAudio {
        fn slot(&mut self, slot: u64, _samples: usize) -> Vec<Vec<u8>> {
            (0..self.tracks)
                .map(|t| replay_engine::synth::audio_slot_bytes(self.fps, t, slot, false))
                .collect()
        }
    }

    struct Fixture(Child);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
    }

    fn capwin_exe() -> PathBuf {
        ["release", "debug"]
            .iter()
            .map(|p| repo().join("target").join(p).join("mf-capwin.exe"))
            .find(|p| p.is_file())
            .expect(
                "build the test window first: cargo build --release -p capture-win --bin mf-capwin",
            )
    }

    fn start_window(w: u32, h: u32, seconds: u64) -> (Fixture, capture_win::identity::TargetSpec) {
        start_window_with(w, h, seconds, &[])
    }

    fn start_window_with(
        w: u32,
        h: u32,
        seconds: u64,
        extra: &[String],
    ) -> (Fixture, capture_win::identity::TargetSpec) {
        let nonce = format!(
            "{:012x}{:012x}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() & 0xFFFF_FFFF_FFFF)
        );
        let mut child = Command::new(capwin_exe())
            .args([
                "--nonce",
                &nonce,
                "--w",
                &w.to_string(),
                "--h",
                &h.to_string(),
            ])
            .args([
                "--hz",
                "60",
                "--seconds",
                &seconds.to_string(),
                "--script",
                "",
            ])
            .args(extra)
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
        assert_ne!(created, 0);
        std::thread::spawn(move || while rx.recv().is_ok() {});
        (
            Fixture(child),
            capture_win::identity::TargetSpec {
                pid,
                hwnd,
                created,
                nonce,
            },
        )
    }

    /// The pictures the window showed in each slot are read back from the very picture handed to the engine (blue channel, the window's own numbering).
    fn index_of(pic: &[u8], width: usize) -> Option<u32> {
        recording_core::synthetic::read_index(|x, y| pic[(y * width + x) * 4])
    }

    /// The frozen rule with integers: pictures `ceil((T-X)*fps) ..= ceil(T*fps) - 1` (the window adapter's slots are numbered from its own origin).
    fn slot_range(t_us: u64, x_us: u64, fps: u64) -> (usize, usize) {
        let first = ((t_us - x_us) as u128 * fps as u128).div_ceil(1_000_000) as usize;
        let after = (t_us as u128 * fps as u128).div_ceil(1_000_000) as usize;
        (first, after - 1)
    }

    #[test]
    #[ignore = "own WGC test window (visible ~150 s) + real FFmpeg/NVENC; scripts/test-replay-engine.ps1 -Target app-wgc (MF_WGC_SIZE=720|1080)"]
    fn two_clips_of_a_selected_window_through_the_backend_are_exact_picture_by_picture() {
        let big = std::env::var("MF_WGC_SIZE").is_ok_and(|v| v == "1080");
        let (w, h, kbps) = if big {
            (1920u32, 1080u32, 20_000u32)
        } else {
            (1280, 720, 8_000)
        };
        let work =
            crate::test_evidence::fresh_dir(if big { "wgc-app-1080" } else { "wgc-app-720" });
        let library = work.join("Library");
        let clips = library.join("Clips");
        std::fs::create_dir_all(&clips).expect("clips");
        let (_window, spec) = start_window(w, h, 170);
        let stop = Arc::new(AtomicBool::new(false));
        let (_slot, feed) =
            capture_win::source_window::start_own_test_window(&spec, Arc::clone(&stop))
                .expect("the own window starts through the whole source model");
        assert_eq!(feed.picture_size(), Some((w, h)));
        let ids: Arc<Mutex<Vec<Option<u32>>>> = Arc::new(Mutex::new(Vec::new()));
        let ids_tap = Arc::clone(&ids);
        let (provider, stats) = WindowProvider::new(
            feed,
            w,
            h,
            60,
            Box::new(InjectedAudio { tracks: 3, fps: 60 }),
        );
        let provider = provider.with_tap(Box::new(move |_slot, pic| {
            ids_tap.lock().expect("ids").push(index_of(pic, w as usize));
        }));
        let origin = provider.origin_handle();
        let cell: Arc<Mutex<Option<Box<dyn MediaProvider>>>> =
            Arc::new(Mutex::new(Some(Box::new(provider))));
        let factory: ProviderFactory =
            Box::new(move || cell.lock().expect("cell").take().ok_or(Refusal::NoSource));
        let ffmpeg_dir = repo()
            .join("tools")
            .join("ffmpeg-lgpl")
            .join("n8.1")
            .join("ffmpeg-n8.1-latest-win64-lgpl-shared-8.1")
            .join("bin");
        let (gate_ffmpeg, gate_ffprobe) =
            crate::test_evidence::gated_bins(&crate::test_evidence::task(), &ffmpeg_dir);
        let settings = EngineSettings {
            ffmpeg: gate_ffmpeg.clone(),
            ffprobe: gate_ffprobe.clone(),
            buffer_root: work.join("buffer"),
            clips_dir: clips.clone(),
            library_roots: vec![library.clone()],
            width: w,
            height: h,
            fps: 60,
            tracks: vec!["game".into(), "messenger".into(), "microphone".into()],
            video_kbps: kbps,
            call_log: Some(work.join("calls.log")),
        };
        let mut b = EngineBackend::new(settings, factory, 60);
        b.enable().expect("enable");
        let until = Instant::now() + Duration::from_secs(90);
        while b.status().available_ms < 34_000 && Instant::now() < until {
            b.tick(Duration::from_millis(100));
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(b.status().available_ms >= 33_000, "{:?}", b.status());
        let origin = *origin
            .get()
            .expect("the origin is known once the engine started");
        // two saves of the last 30 s, 10 s apart
        let a1 = Instant::now();
        b.save_last(30, a1).expect("save 1");
        let (t1, x1) = (a1.duration_since(origin).as_micros() as u64, 30_000_000u64);
        let wait_until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < wait_until {
            b.tick(Duration::from_millis(100));
            std::thread::sleep(Duration::from_millis(100));
        }
        let a2 = Instant::now();
        b.save_last(30, a2).expect("save 2");
        let (t2, x2) = (a2.duration_since(origin).as_micros() as u64, 30_000_000u64);
        let mut finished_at: Vec<(u64, Instant)> = Vec::new();
        let until = Instant::now() + Duration::from_secs(180);
        while finished_at.len() < 2 && Instant::now() < until {
            b.tick(Duration::from_millis(100));
            for e in b.status().recent_saves {
                if !finished_at.iter().any(|(i, _)| *i == e.id) {
                    finished_at.push((e.id, Instant::now()));
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let st = b.status();
        println!("WGC-APP results {:?}", st.recent_saves);
        assert_eq!(st.recent_saves.len(), 2, "{st:?}");
        assert!(
            st.recent_saves
                .iter()
                .all(|e| matches!(e.report.outcome, SaveResult::Completed { complete: true })),
            "{:?}",
            st.recent_saves
        );
        println!(
            "WGC-APP ready: save 1 {} ms, save 2 {} ms after their own command",
            (finished_at[0].1 - a1).as_millis(),
            (finished_at[1].1 - a2).as_millis()
        );
        // capture goes on after the files are ready: the history keeps growing
        let before = b.status().available_ms;
        std::thread::sleep(Duration::from_secs(3));
        b.tick(Duration::from_millis(100));
        assert!(b.status().state.capturing(), "{:?}", b.status().state);
        assert!(
            b.status().available_ms >= before,
            "the history did not shrink"
        );
        let ids = ids.lock().expect("ids").clone();
        let fresh = stats.fresh.load(Ordering::Relaxed);
        let repeated = stats.repeated.load(Ordering::Relaxed);
        println!(
            "WGC-APP slots {} fresh {fresh} repeated {repeated}, pictures received {} superseded {}",
            ids.len(),
            stats.received.load(Ordering::Relaxed),
            stats.superseded.load(Ordering::Relaxed)
        );
        // the files: found by content, matched to the two commands by the independent slot range
        let mut files: Vec<PathBuf> = std::fs::read_dir(&clips)
            .expect("clips")
            .flatten()
            .map(|e| e.path())
            .collect();
        files.sort();
        assert_eq!(
            files.len(),
            2,
            "two finished clips and nothing technical: {files:?}"
        );
        assert!(
            files
                .iter()
                .all(|f| f.extension().is_some_and(|x| x == "mp4"))
        );
        let (ffmpeg, ffprobe) = (gate_ffmpeg, gate_ffprobe);
        let ranges = [slot_range(t1, x1, 60), slot_range(t2, x2, 60)];
        let mut matched = [false, false];
        for f in &files {
            let facts =
                recording_core::verify::video_facts(&ffmpeg, &ffprobe, f).expect("decode the clip");
            let decoded = facts.indices;
            let hit = ranges.iter().position(|(a, b)| {
                decoded.len() == b - a + 1 && decoded.as_slice() == &ids[*a..=*b]
            });
            println!(
                "WGC-APP clip {:?}: {} pictures, first {:?} last {:?}, matches the slots of command {:?}",
                f.file_name(),
                decoded.len(),
                decoded.first(),
                decoded.last(),
                hit.map(|i| i + 1)
            );
            let i = hit.expect("every picture of the clip is the one the window showed in the slot the command asks for");
            assert!(!matched[i], "two files for one command");
            matched[i] = true;
            let ids_in: Vec<u32> = decoded.iter().flatten().copied().collect();
            let (mut repeats, mut skipped, mut backwards) = (0u64, 0u64, 0u64);
            for pair in ids_in.windows(2) {
                match pair[1].cmp(&pair[0]) {
                    std::cmp::Ordering::Equal => repeats += 1,
                    std::cmp::Ordering::Less => backwards += 1,
                    std::cmp::Ordering::Greater => skipped += u64::from(pair[1] - pair[0] - 1),
                }
            }
            println!(
                "WGC-APP clip {}: window numbers repeat {repeats}, skipped {skipped}, backwards {backwards}",
                i + 1
            );
            assert_eq!(backwards, 0);
            // the three injected tracks, in order, at the positions the command asks for
            let (a, _) = ranges[i];
            let pcm = replay_engine::verify::decode_audio(
                &ffmpeg,
                f,
                3,
                f.parent().expect("dir"),
                false,
                Some(&work.join("calls.log")),
            )
            .expect("decode audio");
            assert_eq!(pcm.len(), 3);
            for (t, p) in pcm.iter().enumerate() {
                let r = replay_engine::verify::analyse_track(p, t, (a as u64) * 800, 0);
                println!("WGC-APP clip {} audio track {t}: {r:?}", i + 1);
                assert_eq!((r.missing, r.unidentified), (0, 0), "track {t}: {r:?}");
                assert!(
                    r.offset_min.is_some_and(|o| o.abs() <= 2.0)
                        && r.offset_max.is_some_and(|o| o.abs() <= 2.0),
                    "track {t}: {r:?}"
                );
            }
        }
        assert_eq!(matched, [true, true]);
        b.disable();
        let until = Instant::now() + Duration::from_secs(60);
        while b.status().state != crate::replay_model::ReplayState::Disabled
            && Instant::now() < until
        {
            b.tick(Duration::from_millis(100));
            std::thread::sleep(Duration::from_millis(100));
        }
        stop.store(true, Ordering::SeqCst);
        let leftover = std::fs::read_dir(work.join("buffer")).map_or(0, |d| d.count());
        assert_eq!(leftover, 0, "the private buffer is gone");
    }

    // ------------------------------------------------------------------------------------------------------------------------------------------------
    // Task 055: the cost of buffering seen from the SCENE (our own D3D window), in interleaved phases on one machine: scene alone / buffering / buffering + a save.
    // The frame times of the scene come from its own trace of presents (what the display showed), never from the 60 FPS of a clip.
    // ------------------------------------------------------------------------------------------------------------------------------------------------

    /// What the display showed of the scene in a time window (QPC nanoseconds): the pictures that were displayed and the intervals between them.
    #[derive(Debug, Default, Clone, PartialEq)]
    pub(super) struct SceneMetrics {
        pub pictures: usize,
        pub dropped: usize,
        pub avg_fps: f64,
        pub low1_fps: f64,
        pub p99_ms: f64,
        pub worst_ms: f64,
        pub late_paints: usize,
        pub worst_late_ms: f64,
    }

    /// `trace`: the text of an `mf-capwin --trace` file. Picture records `P,index,due,start,finish,present_count`, display records `S,present_count,..,sync_qpc_ns,poll_ns`.
    pub(super) fn scene_metrics(trace: &str, from_ns: u64, to_ns: u64) -> SceneMetrics {
        let mut shown: std::collections::HashMap<u64, u64> = std::collections::HashMap::new();
        let mut pics: Vec<(u64, u64, u64, u64)> = Vec::new(); // (index, due, finish, present_count)
        for l in trace.lines() {
            let f: Vec<&str> = l.split(',').collect();
            match f.first().copied() {
                Some("S") if f.len() >= 5 => {
                    if let (Ok(c), Ok(t)) = (f[1].parse::<u64>(), f[4].parse::<u64>()) {
                        shown.entry(c).or_insert(t);
                    }
                }
                Some("P") if f.len() >= 6 => {
                    if let (Ok(i), Ok(d), Ok(fin), Ok(c)) =
                        (f[1].parse(), f[2].parse(), f[4].parse(), f[5].parse())
                    {
                        pics.push((i, d, fin, c));
                    }
                }
                _ => {}
            }
        }
        let mut m = SceneMetrics::default();
        let mut times: Vec<u64> = Vec::new();
        for (_, due, fin, c) in &pics {
            if *due < from_ns || *due >= to_ns {
                continue;
            }
            let late = fin.saturating_sub(*due) / 1000; // microseconds from the due time to the end of the paint
            if late > 4_000 {
                m.late_paints += 1;
            }
            m.worst_late_ms = m.worst_late_ms.max(late as f64 / 1000.0);
            match shown.get(c) {
                Some(t) => times.push(*t),
                None => m.dropped += 1,
            }
        }
        times.sort_unstable();
        m.pictures = times.len();
        if times.len() < 3 {
            return m;
        }
        let mut dt: Vec<f64> = times
            .windows(2)
            .map(|w| (w[1] - w[0]) as f64 / 1e6)
            .collect();
        m.avg_fps = (times.len() - 1) as f64 / ((times[times.len() - 1] - times[0]) as f64 / 1e9);
        dt.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
        let n = dt.len();
        m.p99_ms = dt[((n as f64 * 0.99).ceil() as usize).clamp(1, n) - 1];
        m.worst_ms = dt[n - 1];
        let worst: Vec<f64> = dt[n - (n / 100).max(1)..].to_vec();
        m.low1_fps = 1000.0 / (worst.iter().sum::<f64>() / worst.len() as f64);
        m
    }

    #[test]
    fn the_scene_metrics_read_a_trace_and_a_stall_shows_in_the_low_percentile() {
        // 60 pictures one every ~16.7 ms displayed on schedule, then one picture that was never displayed and one 120 ms stall
        let mut t = String::from("#fixture\n");
        let mut shown_at = 1_000_000_000u64;
        for i in 0..200u64 {
            let due = 1_000_000_000 + i * 16_666_667;
            t.push_str(&format!(
                "P,{i},{due},{due},{},{}\n",
                due + 1_000_000,
                i + 1
            ));
            if i == 50 {
                shown_at += 16_666_667;
                continue; // never displayed: the display shows the previous picture one period longer
            }
            if i == 100 {
                shown_at += 120_000_000;
            }
            shown_at += 16_666_667;
            t.push_str(&format!("S,{},0,0,{shown_at},{shown_at}\n", i + 1));
        }
        let m = scene_metrics(&t, 0, u64::MAX);
        assert_eq!(m.dropped, 1);
        assert_eq!(m.pictures, 199);
        assert!(m.worst_ms > 119.0, "{m:?}");
        assert!(
            m.p99_ms >= 33.0,
            "the gap of the dropped picture is in the 99th percentile: {m:?}"
        );
        assert!(m.low1_fps < 20.0, "{m:?}");
        assert!((55.0..60.5).contains(&m.avg_fps), "{m:?}");
        let calm = scene_metrics(&t, 1_000_000_000 + 110 * 16_666_667, u64::MAX);
        assert_eq!(calm.dropped, 0);
        assert!(calm.worst_ms < 17.0, "{calm:?}");
    }

    #[test]
    #[ignore = "own D3D test window + real FFmpeg/NVENC for ~7 min; scripts/measure-scene-cost.ps1"]
    fn the_scene_alone_buffering_and_buffering_with_a_save_run_interleaved_on_one_scene() {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
        let big = env("MF_WGC_SIZE", "1080") != "720";
        let (w, h, kbps) = if big {
            (1920u32, 1080u32, 20_000u32)
        } else {
            (1280, 720, 8_000)
        };
        let load: u32 = env("MF_SC_LOAD", "0").parse().expect("load");
        let phase_s: u64 = env("MF_SC_PHASE_S", "36").parse().expect("phase");
        let rounds: usize = env("MF_SC_ROUNDS", "3").parse().expect("rounds");
        let variants: Vec<String> = env("MF_SC_VARIANTS", "scene,buffer,save")
            .split(',')
            .map(str::to_string)
            .collect();
        let work = crate::test_evidence::fresh_dir(&format!(
            "scene-cost-l{load}-{}",
            if big { 1080 } else { 720 }
        ));
        let library = work.join("Library");
        let clips = library.join("Clips");
        std::fs::create_dir_all(&clips).expect("clips");
        let total = phase_s * (rounds * variants.len()) as u64 + 60;
        assert!(
            total <= 400,
            "the test window ends on its own after 400 s at most (plan {total} s)"
        );
        let out_dir = std::env::var("MF_SC_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| work.clone());
        let trace = out_dir.join("scene.trace");
        let extra: Vec<String> = [
            "--render",
            "d3d",
            "--gpu-load",
            &load.to_string(),
            "--trace",
            &trace.display().to_string(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (window, spec) = start_window_with(w, h, total, &extra);
        let stops: Arc<Mutex<Vec<Arc<AtomicBool>>>> = Arc::new(Mutex::new(Vec::new()));
        let origin_cell: Arc<Mutex<Option<Arc<std::sync::OnceLock<Instant>>>>> =
            Arc::new(Mutex::new(None));
        let (stops_f, origin_f, spec_f) =
            (Arc::clone(&stops), Arc::clone(&origin_cell), spec.clone());
        // the ncode variant feeds the SAME engine (same encoder, buffer and disk) from the synthetic generator instead of the window capture: it separates the
        // cost of the encoder side from the cost of the capture path
        let synth_mode = Arc::new(AtomicBool::new(false));
        let synth_f = Arc::clone(&synth_mode);
        let factory: ProviderFactory = Box::new(move || {
            if synth_f.load(Ordering::SeqCst) {
                let (p, _ctl) = replay_engine::synth::SynthProvider::new(
                    w as usize,
                    h as usize,
                    60,
                    3,
                    Some(60 * (phase_s + 40)),
                    Duration::from_millis(1200),
                    5,
                );
                return Ok(Box::new(p) as Box<dyn MediaProvider>);
            }
            let stop = Arc::new(AtomicBool::new(false));
            let (slot, feed) =
                capture_win::source_window::start_own_test_window(&spec_f, Arc::clone(&stop))
                    .map_err(|_| Refusal::NoSource)?;
            std::mem::forget(slot); // the capture ends with the stop flag; the slot only holds the identity
            stops_f.lock().expect("stops").push(stop);
            let (provider, _stats) = WindowProvider::new(
                feed,
                w,
                h,
                60,
                Box::new(InjectedAudio { tracks: 3, fps: 60 }),
            );
            *origin_f.lock().expect("origin") = Some(provider.origin_handle());
            Ok(Box::new(provider) as Box<dyn MediaProvider>)
        });
        let ffmpeg_dir = repo()
            .join("tools")
            .join("ffmpeg-lgpl")
            .join("n8.1")
            .join("ffmpeg-n8.1-latest-win64-lgpl-shared-8.1")
            .join("bin");
        let (gate_ffmpeg, gate_ffprobe) =
            crate::test_evidence::gated_bins(&crate::test_evidence::task(), &ffmpeg_dir);
        let settings = EngineSettings {
            ffmpeg: gate_ffmpeg,
            ffprobe: gate_ffprobe,
            buffer_root: work.join("buffer"),
            clips_dir: clips.clone(),
            library_roots: vec![library.clone()],
            width: w,
            height: h,
            fps: 60,
            tracks: vec!["game".into(), "messenger".into(), "microphone".into()],
            video_kbps: kbps,
            call_log: Some(work.join("calls.log")),
        };
        let mut b = EngineBackend::new(settings, factory, 60);
        let unix_ms = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64)
        };
        let mut phases = String::from(
            "round,variant,start_unix_ms,end_unix_ms,start_qpc_ns,end_qpc_ns,save_cmd_unix_ms,save_ready_unix_ms\n",
        );
        // the first picture of the scene must be on the display before the first phase
        std::thread::sleep(Duration::from_secs(3));
        for round in 0..rounds {
            for v in &variants {
                let (u0, q0) = (unix_ms(), capture_win::clock::qpc_ns());
                let t0 = Instant::now();
                let (mut save_cmd, mut save_ready) = (0u64, 0u64);
                let mut saved = false;
                let results_before = b.status().recent_saves.len();
                synth_mode.store(v == "encode", Ordering::SeqCst);
                if v != "scene" {
                    b.enable().expect("enable");
                }
                while t0.elapsed() < Duration::from_secs(phase_s) {
                    if v != "scene" {
                        b.tick(Duration::from_millis(100));
                    }
                    if v == "save"
                        && !saved
                        && t0.elapsed() >= Duration::from_secs(24)
                        && b.status().available_ms >= 12_000
                    {
                        saved = true;
                        save_cmd = unix_ms();
                        b.save_last(10, Instant::now()).expect("save");
                    }
                    if saved && save_ready == 0 && b.status().recent_saves.len() > results_before {
                        save_ready = unix_ms();
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let (u1, q1) = (unix_ms(), capture_win::clock::qpc_ns());
                phases.push_str(&format!(
                    "{round},{v},{u0},{u1},{q0},{q1},{save_cmd},{save_ready}\n"
                ));
                std::fs::write(out_dir.join("phases.csv"), &phases).expect("phases");
                if v != "scene" {
                    b.disable();
                    let until = Instant::now() + Duration::from_secs(60);
                    while b.status().state != crate::replay_model::ReplayState::Disabled
                        && Instant::now() < until
                    {
                        b.tick(Duration::from_millis(100));
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    for s in stops.lock().expect("stops").iter() {
                        s.store(true, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                println!(
                    "SCENE-PHASE round {round} {v}: {} s, save command at {save_cmd}, ready at {save_ready}",
                    (u1 - u0) / 1000
                );
            }
        }
        // the window ends on its own and writes its trace once
        let until = Instant::now() + Duration::from_secs(total + 30);
        while !trace.exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(500));
        }
        drop(window);
        let text = std::fs::read_to_string(&trace).unwrap_or_default();
        assert!(!text.is_empty(), "the scene wrote no trace");
        let mut report = String::from(
            "round,variant,pictures,dropped,avg_fps,low1_fps,p99_ms,worst_ms,late_paints,worst_late_ms\n",
        );
        for l in phases.lines().skip(1) {
            let f: Vec<&str> = l.split(',').collect();
            let (q0, q1): (u64, u64) = (f[4].parse().expect("q0"), f[5].parse().expect("q1"));
            // the first 10 s of a buffering phase are the start of the encoder: measured, but kept out of the steady window
            let skip = if f[1] == "scene" {
                2_000_000_000
            } else {
                10_000_000_000
            };
            let m = scene_metrics(&text, q0 + skip, q1);
            report.push_str(&format!(
                "{},{},{},{},{:.2},{:.2},{:.2},{:.2},{},{:.2}\n",
                f[0],
                f[1],
                m.pictures,
                m.dropped,
                m.avg_fps,
                m.low1_fps,
                m.p99_ms,
                m.worst_ms,
                m.late_paints,
                m.worst_late_ms
            ));
        }
        std::fs::write(out_dir.join("scene-metrics.csv"), &report).expect("report");
        println!("SCENE-METRICS\n{report}");
    }
}
