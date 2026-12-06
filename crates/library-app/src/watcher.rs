//! Folder watcher of the library window (Task 017-U, REQ-LIB-02): turns operating-system change notifications of the folders the user added into
//! small, targeted library updates.
//!
//! One coordinator thread owns everything that decides:
//! * one `fswatch::FolderWatch` per root that is not already covered by a recursive watched parent (overlapping folders are not watched twice);
//! * a bounded, merging `PendingSet` (a file written in steps is ONE entry); a path is checked after a quiet time and re-checked with a bounded
//!   back-off, and only a file that passed `check_ready` (stable, not held for writing) is handed to the library writer as a targeted
//!   `Cmd::IngestPaths`; a file the probe finds damaged (still being written, cut off) is re-queued a few times and then left with that status;
//! * lost events (buffer overflow, full set, simulated loss) and the return of an unavailable folder trigger ONE reconciling `Cmd::ScanFolder`
//!   (rate limited), never a scan per event; there is no polling of the files, only a cheap reachability check of folders that went away;
//! * while the user plays or edits (`set_busy`), updates are handed over slowly (a few paths every few seconds);
//! * switching the watcher off stops every OS thread and clears the queue; switching it on reconciles once (changes made meanwhile are found).
//!
//! The watcher never modifies or deletes a recording: it only asks the library writer for the scanner's non-destructive updates.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use library::paths;
use library::scanner::PathResult;
use library::service::{Cmd, CmdSender, IngestReply, Wakeup};
use library::watch::{Change, Check, PendingSet, WatchConfig, WatchStats, check_ready};
use media_core::model::MetaState;

use crate::fswatch::{FolderWatch, RawEvent};

/// Shortest time between two reconciling scans of the same folder caused by lost events.
const RECONCILE_MIN_GAP_MS: i64 = 30_000;
/// How often a folder that went away is checked for coming back.
const ROOT_RETRY_MS: i64 = 10_000;
/// How often each watched root is checked to still be the same folder (a handle follows a renamed folder; a removed drive may not report an error).
const ROOT_HEALTH_MS: i64 = 5_000;
/// Times a path the probe found damaged is probed again before it stays "damaged" until it changes.
const MAX_DAMAGED_RETRIES: u32 = 4;
/// Capacity of the queue from the OS watcher threads to the coordinator (a full queue is announced by a lost-events signal, never blocks a thread).
const OS_QUEUE: usize = 4096;
/// Paths handed to the writer per cycle while the user plays or edits, and the cycle length.
const BUSY_BATCH: usize = 4;
const BUSY_CYCLE_MS: i64 = 5_000;

/// A folder of the library as the watcher needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedFolder {
    /// Library folder id.
    pub id: i64,
    /// Root path.
    pub path: PathBuf,
    /// Includes sub-folders.
    pub recursive: bool,
}

/// What the window shows and the checks read.
#[derive(Debug, Clone, Default)]
pub struct WatcherStatus {
    /// Watcher switched on.
    pub enabled: bool,
    /// OS watches running.
    pub os_watches: usize,
    /// Folders whose root is currently unreachable.
    pub roots_down: usize,
    /// Paths waiting in the queue.
    pub pending: usize,
    /// Counters of the queue.
    pub stats: WatchStats,
    /// Targeted updates handed to the writer.
    pub ingest_batches: u64,
    /// Files the writer reported as indexed.
    pub indexed: u64,
    /// Paths the writer reported as marked missing.
    pub marked_missing: u64,
    /// Reconciling scans requested (watch armed, lost events, folder returned, switched on).
    pub reconciles: u64,
    /// Files left with the status "damaged" after the retries (still unfinished or cut off).
    pub left_damaged: u64,
    /// Short note for the user.
    pub note: String,
}

/// Messages to the coordinator.
#[derive(Debug)]
enum Ctl {
    Folders(Vec<WatchedFolder>),
    Enable(bool),
    Shutdown,
}

/// Options of the watcher (test hooks are off in a normal run).
#[derive(Debug, Clone, Default)]
pub struct WatcherOptions {
    /// Discard the content of every OS notification and report lost events instead (simulated loss for LIB-WATCH-01).
    pub drop_events: bool,
    /// Append a tab-separated event log (time ms, event, path) to this file (timing checks only).
    pub log: Option<PathBuf>,
    /// Quiet time before the first check of a path, in ms (`None`: the default); tests shorten it.
    pub debounce_ms: Option<i64>,
}

impl WatcherOptions {
    /// Reads the test hooks `MF_WATCH_TEST_DROP=1` and `MF_WATCH_LOG=<file>`.
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            drop_events: std::env::var_os("MF_WATCH_TEST_DROP").is_some_and(|v| v == "1"),
            log: std::env::var_os("MF_WATCH_LOG").map(PathBuf::from),
            debounce_ms: None,
        }
    }
}

/// Handle of the coordinator thread.
pub struct Watcher {
    ctl: Sender<Ctl>,
    status: Arc<Mutex<WatcherStatus>>,
    busy: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Watcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watcher").finish_non_exhaustive()
    }
}

impl Watcher {
    /// Starts the coordinator (switched on, no folders yet).
    ///
    /// # Errors
    /// The thread could not be created.
    pub fn start(
        cmds: CmdSender,
        wake: Option<Wakeup>,
        opts: WatcherOptions,
    ) -> std::io::Result<Self> {
        let (ctl, rx) = channel();
        let status = Arc::new(Mutex::new(WatcherStatus {
            enabled: true,
            ..WatcherStatus::default()
        }));
        let busy = Arc::new(AtomicBool::new(false));
        let (s2, b2) = (Arc::clone(&status), Arc::clone(&busy));
        let thread = std::thread::Builder::new()
            .name("mf-watcher".into())
            .spawn(move || Coordinator::new(cmds, wake, s2, b2, opts).run(&rx))?;
        Ok(Self {
            ctl,
            status,
            busy,
            thread: Some(thread),
        })
    }

    /// Replaces the set of watched folders (call when the library's folder list changed; an unchanged list does nothing).
    pub fn set_folders(&self, f: Vec<WatchedFolder>) {
        let _ = self.ctl.send(Ctl::Folders(f));
    }

    /// Switches the watcher on or off.
    pub fn set_enabled(&self, on: bool) {
        let _ = self.ctl.send(Ctl::Enable(on));
    }

    /// Tells the watcher that the user is playing or editing (updates are then handed over slowly).
    pub fn set_busy(&self, busy: bool) {
        self.busy.store(busy, Ordering::Relaxed);
    }

    /// Copy of the status.
    #[must_use]
    pub fn status(&self) -> WatcherStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.ctl.send(Ctl::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Active {
    token: u64,
    watch: FolderWatch,
    root: PathBuf,
    /// Creation time of the root when the watch started: a different value later means the path now names another folder.
    created: Option<std::time::SystemTime>,
}

struct Coordinator {
    cmds: CmdSender,
    wake: Option<Wakeup>,
    status: Arc<Mutex<WatcherStatus>>,
    busy: Arc<AtomicBool>,
    cfg: WatchConfig,
    pending: PendingSet,
    folders: Vec<WatchedFolder>,
    enabled: bool,
    active: HashMap<i64, Active>,
    next_token: u64,
    os_rx: Receiver<(u64, RawEvent)>,
    os_tx: SyncSender<(u64, RawEvent)>,
    reply_rx: Receiver<IngestReply>,
    reply_tx: Sender<IngestReply>,
    outstanding: usize,
    roots_down: HashMap<i64, i64>,
    last_reconcile: HashMap<i64, i64>,
    reconcile_wanted: HashMap<i64, bool>,
    damaged_tries: HashMap<String, u32>,
    last_busy_cycle: i64,
    last_health: i64,
    counters: Counters,
    log: Option<std::fs::File>,
    drop_events: bool,
}

#[derive(Default)]
struct Counters {
    ingest_batches: u64,
    indexed: u64,
    marked_missing: u64,
    reconciles: u64,
    left_damaged: u64,
}

impl Coordinator {
    fn new(
        cmds: CmdSender,
        wake: Option<Wakeup>,
        status: Arc<Mutex<WatcherStatus>>,
        busy: Arc<AtomicBool>,
        opts: WatcherOptions,
    ) -> Self {
        let mut cfg = WatchConfig::default();
        if let Some(d) = opts.debounce_ms {
            cfg.debounce_ms = d;
        }
        let (os_tx, os_rx) = std::sync::mpsc::sync_channel(OS_QUEUE);
        let (reply_tx, reply_rx) = channel();
        // test hook: a tab-separated event log (time, event, path) for the LIB-WATCH-01 timing check; never written in a normal run
        let log = opts.log.and_then(|p| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
        });
        Self {
            cmds,
            wake,
            status,
            busy,
            pending: PendingSet::new(cfg.clone()),
            cfg,
            folders: Vec::new(),
            enabled: true,
            active: HashMap::new(),
            next_token: 1,
            os_rx,
            os_tx,
            reply_rx,
            reply_tx,
            outstanding: 0,
            roots_down: HashMap::new(),
            last_reconcile: HashMap::new(),
            reconcile_wanted: HashMap::new(),
            damaged_tries: HashMap::new(),
            last_busy_cycle: 0,
            last_health: 0,
            counters: Counters::default(),
            log,
            drop_events: opts.drop_events,
        }
    }

    fn note_log(&mut self, what: &str, path: &Path) {
        use std::io::Write;
        if let Some(f) = self.log.as_mut() {
            let _ = writeln!(f, "{}\t{}\t{}", paths::now_ms(), what, path.display());
        }
    }

    fn run(mut self, rx: &Receiver<Ctl>) {
        loop {
            let now = paths::now_ms();
            let mut wait = 1000i64;
            if let Some(w) = self.pending.next_wake() {
                wait = wait.min((w - now).max(5));
            }
            if self.outstanding > 0 {
                wait = wait.min(50);
            }
            if !self.roots_down.is_empty() {
                wait = wait.min(500);
            }
            match rx.recv_timeout(Duration::from_millis(u64::try_from(wait).unwrap_or(1000))) {
                Ok(Ctl::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Ctl::Folders(f)) => self.set_folders(f),
                Ok(Ctl::Enable(on)) => self.set_enabled(on),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.drain_os();
            self.drain_replies();
            if self.enabled {
                self.process_due();
                self.check_roots();
                self.retry_roots();
                self.run_reconciles();
            }
            self.publish();
        }
        self.stop_all();
        self.publish();
    }

    fn publish(&self) {
        if let Ok(mut s) = self.status.lock() {
            let old = (
                s.pending,
                s.indexed,
                s.marked_missing,
                s.reconciles,
                s.os_watches,
            );
            s.enabled = self.enabled;
            s.os_watches = self.active.len();
            s.roots_down = self.roots_down.len();
            s.pending = self.pending.len();
            s.stats = self.pending.stats();
            s.ingest_batches = self.counters.ingest_batches;
            s.indexed = self.counters.indexed;
            s.marked_missing = self.counters.marked_missing;
            s.reconciles = self.counters.reconciles;
            s.left_damaged = self.counters.left_damaged;
            s.note = if !self.enabled {
                "obserwowanie wyłączone".into()
            } else if !self.roots_down.is_empty() {
                format!(
                    "{} folder(y) niedostępne — sprawdzam ponowną dostępność",
                    self.roots_down.len()
                )
            } else {
                String::new()
            };
            let new = (
                s.pending,
                s.indexed,
                s.marked_missing,
                s.reconciles,
                s.os_watches,
            );
            if old != new
                && let Some(w) = &self.wake
            {
                w();
            }
        }
    }

    fn set_enabled(&mut self, on: bool) {
        if on == self.enabled {
            return;
        }
        self.enabled = on;
        if on {
            self.sync_watches();
            // changes made while the watcher was off are found by one reconciling scan per folder
            for f in self.folders.clone() {
                self.request_reconcile(f.id, true);
            }
        } else {
            self.stop_all();
            self.pending = PendingSet::new(self.cfg.clone());
            self.damaged_tries.clear();
            self.reconcile_wanted.clear();
        }
    }

    fn set_folders(&mut self, f: Vec<WatchedFolder>) {
        if f == self.folders {
            return;
        }
        let gone: Vec<WatchedFolder> = self
            .folders
            .iter()
            .filter(|o| !f.iter().any(|n| n.id == o.id))
            .cloned()
            .collect();
        for g in gone {
            self.pending.forget_under(&g.path);
            self.roots_down.remove(&g.id);
            self.last_reconcile.remove(&g.id);
            self.reconcile_wanted.remove(&g.id);
        }
        self.folders = f;
        if self.enabled {
            self.sync_watches();
        }
    }

    /// Starts the watches that are missing, stops the ones no longer needed. Roots covered by a recursive watched parent are not watched twice.
    fn sync_watches(&mut self) {
        let keys: Vec<(i64, String, bool)> = self
            .folders
            .iter()
            .map(|f| {
                (
                    f.id,
                    paths::path_key(&f.path.to_string_lossy()),
                    f.recursive,
                )
            })
            .collect();
        let wanted: Vec<i64> = keys
            .iter()
            .filter(|(id, k, _)| {
                !keys
                    .iter()
                    .any(|(oid, ok, orec)| oid != id && *orec && paths::is_under(k, ok))
            })
            .map(|(id, ..)| *id)
            .collect();
        let stale: Vec<i64> = self
            .active
            .iter()
            .filter(|(id, a)| {
                !wanted.contains(id)
                    || !self
                        .folders
                        .iter()
                        .any(|f| f.id == **id && f.path == a.root)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            if let Some(mut a) = self.active.remove(&id) {
                a.watch.stop();
            }
        }
        for f in self.folders.clone() {
            if !wanted.contains(&f.id)
                || self.active.contains_key(&f.id)
                || self.roots_down.contains_key(&f.id)
            {
                continue;
            }
            self.start_watch(&f);
        }
    }

    fn start_watch(&mut self, f: &WatchedFolder) {
        let token = self.next_token;
        self.next_token += 1;
        match FolderWatch::start(
            &f.path,
            f.recursive,
            token,
            self.os_tx.clone(),
            self.drop_events,
        ) {
            Ok(w) => {
                self.active.insert(
                    f.id,
                    Active {
                        token,
                        watch: w,
                        root: f.path.clone(),
                        created: std::fs::metadata(&f.path).and_then(|m| m.created()).ok(),
                    },
                );
                // The watch is armed (`FolderWatch::start` returned): every later change produces an event, so ONE reconciling scan that starts
                // from here closes the gap between "the folder was scanned" and "the folder is observed" (L-129, WATCH-R01). It also covers the
                // registered folders below this root, which are not watched separately.
                for c in self.covered_by(f.id) {
                    self.request_reconcile(c, true);
                }
            }
            Err(_) => {
                // not reachable now: a scan marks its clips unavailable (never deletes them); we look again later
                self.roots_down.insert(f.id, paths::now_ms());
                self.request_reconcile(f.id, true);
            }
        }
    }

    fn stop_all(&mut self) {
        for (_, mut a) in self.active.drain() {
            a.watch.stop();
        }
        // events already queued from the stopped threads are stale
        while self.os_rx.try_recv().is_ok() {}
    }

    fn drain_os(&mut self) {
        let now = paths::now_ms();
        while let Ok((token, ev)) = self.os_rx.try_recv() {
            let Some((&id, _)) = self.active.iter().find(|(_, a)| a.token == token) else {
                continue; // from a watch that was stopped meanwhile
            };
            match ev {
                RawEvent::Touched(p) => {
                    self.note_log("event-touched", &p);
                    self.pending.push(&p, Change::Touched, now);
                }
                RawEvent::Gone(p) => {
                    self.note_log("event-gone", &p);
                    self.pending.push(&p, Change::Gone, now);
                }
                RawEvent::Lost => {
                    self.pending.note_lost_events();
                    self.request_reconcile(id, false);
                }
                RawEvent::RootLost => self.root_lost(id, now),
            }
        }
        if self.pending.take_overflow() {
            for f in self.folders.clone() {
                self.request_reconcile(f.id, false);
            }
        }
    }

    fn request_reconcile(&mut self, id: i64, force: bool) {
        self.reconcile_wanted.insert(id, force);
    }

    /// The folder `id` and every registered folder inside it: they all depend on the same OS watch (a nested folder is not watched separately).
    fn covered_by(&self, id: i64) -> Vec<i64> {
        let Some(root) = self.folders.iter().find(|f| f.id == id) else {
            return vec![id];
        };
        let rk = paths::path_key(&root.path.to_string_lossy());
        self.folders
            .iter()
            .filter(|f| {
                f.id == id || paths::is_under(&paths::path_key(&f.path.to_string_lossy()), &rk)
            })
            .map(|f| f.id)
            .collect()
    }

    /// A watched root is lost: stop its watch and have it and everything inside it reconciled (marked unavailable, never deleted).
    fn root_lost(&mut self, id: i64, now: i64) {
        if let Some(mut a) = self.active.remove(&id) {
            a.watch.stop();
        }
        self.roots_down.insert(id, now);
        for c in self.covered_by(id) {
            self.request_reconcile(c, true);
        }
    }

    fn run_reconciles(&mut self) {
        let now = paths::now_ms();
        let wanted: Vec<(i64, bool)> = self
            .reconcile_wanted
            .iter()
            .map(|(a, b)| (*a, *b))
            .collect();
        for (id, force) in wanted {
            let last = self
                .last_reconcile
                .get(&id)
                .copied()
                .unwrap_or(i64::MIN / 2);
            if !force && now - last < RECONCILE_MIN_GAP_MS {
                continue; // rate limited: stays wanted, runs when the gap has passed
            }
            self.reconcile_wanted.remove(&id);
            self.last_reconcile.insert(id, now);
            self.counters.reconciles += 1;
            let name = self
                .folders
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.path.clone())
                .unwrap_or_default();
            self.note_log("reconcile", &name);
            self.cmds.send(Cmd::ScanFolder(id));
        }
    }

    /// One stat per watched root: the root must still exist, be a folder and be the same folder (creation time). Otherwise it counts as lost:
    /// the watch is stopped, the folder's clips are marked unavailable by a reconciling scan (nothing is deleted) and its return is awaited.
    fn check_roots(&mut self) {
        let now = paths::now_ms();
        if now - self.last_health < ROOT_HEALTH_MS {
            return;
        }
        self.last_health = now;
        let lost: Vec<i64> = self
            .active
            .iter()
            .filter(|(_, a)| match std::fs::metadata(&a.root) {
                Ok(m) => !m.is_dir() || (a.created.is_some() && m.created().ok() != a.created),
                Err(_) => true,
            })
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            self.root_lost(id, now);
        }
    }

    fn retry_roots(&mut self) {
        let now = paths::now_ms();
        let down: Vec<i64> = self
            .roots_down
            .iter()
            .filter(|(_, t)| now - **t >= ROOT_RETRY_MS)
            .map(|(id, _)| *id)
            .collect();
        for id in down {
            let Some(f) = self.folders.iter().find(|f| f.id == id).cloned() else {
                self.roots_down.remove(&id);
                continue;
            };
            if std::fs::read_dir(&f.path).is_ok() {
                self.roots_down.remove(&id);
                self.note_log("root-back", &f.path);
                self.start_watch(&f);
                if self.active.contains_key(&id) {
                    for c in self.covered_by(id) {
                        self.request_reconcile(c, true); // it came back: bring the index up to date once
                    }
                }
            } else {
                self.roots_down.insert(id, now);
            }
        }
    }

    /// Folders whose root contains `path` (a recursive folder anywhere below it, a non-recursive one only for direct children).
    fn covering(&self, path: &Path) -> Vec<i64> {
        let key = paths::path_key(&path.to_string_lossy());
        let parent = path.parent().map(|p| paths::path_key(&p.to_string_lossy()));
        self.folders
            .iter()
            .filter(|f| {
                let rk = paths::path_key(&f.path.to_string_lossy());
                key == rk
                    || (f.recursive && paths::is_under(&key, &rk))
                    || (!f.recursive && parent.as_deref() == Some(rk.as_str()))
            })
            .map(|f| f.id)
            .collect()
    }

    fn process_due(&mut self) {
        let now = paths::now_ms();
        let busy = self.busy.load(Ordering::Relaxed);
        if busy && now - self.last_busy_cycle < BUSY_CYCLE_MS {
            return;
        }
        let mut due = self.pending.due(now);
        if busy {
            due.truncate(BUSY_BATCH);
            self.last_busy_cycle = now;
        }
        let mut per_folder: HashMap<i64, Vec<PathBuf>> = HashMap::new();
        for d in due {
            let verdict = if d.gone {
                Check::Gone
            } else {
                check_ready(&d.path, d.seen, now, self.cfg.settle_ms)
            };
            match verdict {
                Check::Skip(_) => self.pending.done(&d.path),
                Check::Ready | Check::Gone => {
                    self.pending.done(&d.path);
                    let ids = self.covering(&d.path);
                    if ids.is_empty() {
                        continue;
                    }
                    self.note_log(
                        if matches!(verdict, Check::Gone) {
                            "ingest-gone"
                        } else {
                            "ingest-ready"
                        },
                        &d.path,
                    );
                    for id in ids {
                        per_folder.entry(id).or_default().push(d.path.clone());
                    }
                }
                Check::NotYet(why, obs) => {
                    if self.pending.retry(&d.path, Some(obs), now) {
                        // last back-off step used: hand it over anyway, so that it gets a visible status (the probe judges the container)
                        self.note_log(&format!("ingest-gaveup:{why}"), &d.path);
                        for id in self.covering(&d.path) {
                            per_folder.entry(id).or_default().push(d.path.clone());
                        }
                    }
                }
            }
        }
        for (id, paths) in per_folder {
            for chunk in paths.chunks(library::scanner::MAX_TARGETS) {
                self.counters.ingest_batches += 1;
                self.outstanding += 1;
                self.cmds.send(Cmd::IngestPaths {
                    folder_id: id,
                    paths: chunk.to_vec(),
                    reply: Some(self.reply_tx.clone()),
                });
            }
        }
    }

    fn drain_replies(&mut self) {
        let now = paths::now_ms();
        while let Ok(r) = self.reply_rx.try_recv() {
            self.outstanding = self.outstanding.saturating_sub(1);
            if r.truncated || r.error.is_some() {
                self.request_reconcile(r.folder_id, false);
            }
            for (p, res) in r.results {
                match res {
                    PathResult::Indexed { state } => {
                        self.counters.indexed += 1;
                        self.note_log("indexed", &p);
                        let key = paths::path_key(&p.to_string_lossy());
                        if state == MetaState::Damaged.as_i64() {
                            // cut off or still being written: look again a few times, then leave it with that status
                            let n = self.damaged_tries.entry(key).or_insert(0);
                            *n += 1;
                            if *n <= MAX_DAMAGED_RETRIES {
                                self.pending.push(&p, Change::Touched, now);
                            } else {
                                self.counters.left_damaged += 1;
                            }
                        } else {
                            self.damaged_tries.remove(&key);
                        }
                    }
                    PathResult::MarkedMissing(n) => {
                        self.counters.marked_missing += n as u64;
                        self.note_log("marked-missing", &p);
                    }
                    PathResult::MarkedUnavailable(_) | PathResult::Skipped(_) => {}
                }
            }
            if self.damaged_tries.len() > 2048 {
                self.damaged_tries.clear(); // bounded
            }
        }
    }
}
