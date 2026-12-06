//! Background services: the library writer thread (folder commands and scans) and the query thread (counts, pages, facets).
//!
//! Neither blocks the UI: the UI sends a command / request and polls for the answer. Query requests carry a generation number; a request of a
//! newer generation discards queued older ones, and the UI ignores responses of an older generation — so a result for filters the user has
//! already left is never shown (stale-result handling).

use crate::db::{FolderInfo, Library, LibraryError};
use crate::query::{ClipQuery, ClipRow, GameCounts, Reader};
use crate::scanner::{ScanOptions, ScanProgress, ScanReport};
use media_core::budget::CancelToken;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

/// Wake-up callback (e.g. "request a repaint").
pub type Wakeup = Arc<dyn Fn() + Send + Sync>;

// ---------------------------------------------------------------------------------------------------------------------------------------------
// library (writer) service
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// Commands for the writer thread.
#[derive(Debug)]
pub enum Cmd {
    /// Add a folder and scan it.
    AddFolder {
        /// Folder chosen by the user.
        path: PathBuf,
        /// Include sub-folders.
        recursive: bool,
    },
    /// Remove a folder from the library (files untouched).
    RemoveFolder(i64),
    /// Rescan one folder.
    ScanFolder(i64),
    /// Rescan every folder, one after another.
    ScanAll,
    /// Set the folder's game.
    SetFolderGame(i64, Option<String>),
    /// Set the game of clips.
    SetClipGame(Vec<i64>, Option<String>),
    /// Mark/unmark a favourite.
    SetFavorite(i64, bool),
    /// Targeted update for explicit paths (the folder watcher, Task 017-U): new/changed files are probed, vanished paths are marked missing.
    IngestPaths {
        /// The library folder the paths belong to.
        folder_id: i64,
        /// The paths (at most `scanner::MAX_TARGETS` are used).
        paths: Vec<PathBuf>,
        /// Where to report what happened to each path (the watcher uses it to re-queue files that were not finished yet).
        reply: Option<Sender<IngestReply>>,
    },
    /// Stop the thread.
    Shutdown,
}

/// What a targeted update did.
#[derive(Debug, Clone)]
pub struct IngestReply {
    /// The folder.
    pub folder_id: i64,
    /// One entry per path.
    pub results: Vec<(PathBuf, crate::scanner::PathResult)>,
    /// More files than the bound were found below directories: a full scan is needed for the rest.
    pub truncated: bool,
    /// Why the whole update failed, if it did.
    pub error: Option<String>,
}

/// What the writer is doing now.
#[derive(Debug, Clone, Default)]
pub struct ServiceStatus {
    /// Folder being scanned: `(folder id, display name)`.
    pub scanning: Option<(i64, String)>,
    /// Progress of the running scan.
    pub progress: ScanProgress,
    /// Commands waiting.
    pub pending: usize,
    /// The last finished scan.
    pub last_report: Option<(i64, ScanReport)>,
    /// The last error, for the user.
    pub last_error: Option<String>,
}

/// Sender of commands to the writer thread, usable from another thread.
#[derive(Clone)]
pub struct CmdSender {
    tx: Sender<Cmd>,
    status: Arc<Mutex<ServiceStatus>>,
}

impl CmdSender {
    /// Sends a command (never blocks). `false` when the writer thread is gone.
    pub fn send(&self, c: Cmd) -> bool {
        if let Ok(mut s) = self.status.lock() {
            s.pending += 1;
        }
        self.tx.send(c).is_ok()
    }
}

impl std::fmt::Debug for CmdSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CmdSender").finish_non_exhaustive()
    }
}

/// Handle to the writer thread.
pub struct LibraryService {
    tx: Sender<Cmd>,
    status: Arc<Mutex<ServiceStatus>>,
    data_version: Arc<AtomicU64>,
    cancel: Arc<Mutex<CancelToken>>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for LibraryService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryService").finish_non_exhaustive()
    }
}

impl LibraryService {
    /// Starts the writer thread; it owns `lib`.
    ///
    /// # Errors
    /// The thread could not be created.
    pub fn start(lib: Library, opts: ScanOptions, wake: Option<Wakeup>) -> std::io::Result<Self> {
        let (tx, rx) = channel::<Cmd>();
        let status = Arc::new(Mutex::new(ServiceStatus::default()));
        let data_version = Arc::new(AtomicU64::new(1));
        let cancel = Arc::new(Mutex::new(CancelToken::new()));
        let (s2, d2, c2) = (
            Arc::clone(&status),
            Arc::clone(&data_version),
            Arc::clone(&cancel),
        );
        let thread = std::thread::Builder::new()
            .name("mf-library".into())
            .spawn(move || writer_loop(lib, &opts, &rx, &s2, &d2, &c2, wake.as_ref()))?;
        Ok(Self {
            tx,
            status,
            data_version,
            cancel,
            thread: Some(thread),
        })
    }

    /// Sends a command (never blocks).
    pub fn send(&self, c: Cmd) {
        if let Ok(mut s) = self.status.lock() {
            s.pending += 1;
        }
        let _ = self.tx.send(c);
    }

    /// A cloneable sender for another thread (the folder watcher); it counts pending commands like [`Self::send`].
    #[must_use]
    pub fn cmd_sender(&self) -> CmdSender {
        CmdSender {
            tx: self.tx.clone(),
            status: Arc::clone(&self.status),
        }
    }

    /// Cancels the running scan (and the remaining folders of a "scan all").
    pub fn cancel_scan(&self) {
        if let Ok(c) = self.cancel.lock() {
            c.cancel();
        }
    }

    /// Copy of the status.
    #[must_use]
    pub fn status(&self) -> ServiceStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Increases whenever the stored data may have changed (UI: re-run the query when it differs from the last seen value).
    #[must_use]
    pub fn data_version(&self) -> u64 {
        self.data_version.load(Ordering::Relaxed)
    }
}

impl Drop for LibraryService {
    fn drop(&mut self) {
        self.cancel_scan();
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn set_err(status: &Mutex<ServiceStatus>, e: &LibraryError) {
    if let Ok(mut s) = status.lock() {
        s.last_error = Some(e.to_string());
    }
}

fn scan_one(
    lib: &mut Library,
    id: i64,
    opts: &ScanOptions,
    status: &Mutex<ServiceStatus>,
    version: &AtomicU64,
    cancel: &CancelToken,
    wake: Option<&Wakeup>,
) {
    let name = lib
        .folder(id)
        .ok()
        .flatten()
        .map_or_else(String::new, |f: FolderInfo| f.display_name);
    if let Ok(mut s) = status.lock() {
        s.scanning = Some((id, name));
        s.progress = ScanProgress::default();
    }
    let mut cb = |p: &ScanProgress| {
        if let Ok(mut s) = status.lock() {
            s.progress = p.clone();
        }
        version.fetch_add(1, Ordering::Relaxed);
        if let Some(w) = wake {
            w();
        }
    };
    let r = lib.scan_folder(id, opts, cancel, &mut cb);
    if let Ok(mut s) = status.lock() {
        s.scanning = None;
        match r {
            Ok(rep) => s.last_report = Some((id, rep)),
            Err(e) => s.last_error = Some(e.to_string()),
        }
    }
}

fn writer_loop(
    mut lib: Library,
    opts: &ScanOptions,
    rx: &Receiver<Cmd>,
    status: &Mutex<ServiceStatus>,
    version: &AtomicU64,
    cancel_slot: &Mutex<CancelToken>,
    wake: Option<&Wakeup>,
) {
    while let Ok(cmd) = rx.recv() {
        if let Ok(mut s) = status.lock() {
            s.pending = s.pending.saturating_sub(1);
        }
        // a fresh token for every command: a cancel aimed at the previous scan must not poison the next one
        let token = CancelToken::new();
        if let Ok(mut slot) = cancel_slot.lock() {
            *slot = token.clone();
        }
        match cmd {
            Cmd::Shutdown => break,
            Cmd::AddFolder { path, recursive } => match lib.add_folder(&path, recursive, None) {
                Ok(f) => {
                    version.fetch_add(1, Ordering::Relaxed);
                    scan_one(&mut lib, f.id, opts, status, version, &token, wake);
                }
                Err(e) => set_err(status, &e),
            },
            Cmd::RemoveFolder(id) => {
                if let Err(e) = lib.remove_folder(id) {
                    set_err(status, &e);
                }
            }
            Cmd::ScanFolder(id) => scan_one(&mut lib, id, opts, status, version, &token, wake),
            Cmd::ScanAll => {
                let ids: Vec<i64> = lib
                    .list_folders()
                    .map(|v| v.into_iter().map(|f| f.id).collect())
                    .unwrap_or_default();
                for id in ids {
                    if token.is_cancelled() {
                        break;
                    }
                    scan_one(&mut lib, id, opts, status, version, &token, wake);
                }
            }
            Cmd::SetFolderGame(id, g) => {
                if let Err(e) = lib.set_folder_default_game(id, g.as_deref()) {
                    set_err(status, &e);
                }
            }
            Cmd::SetClipGame(ids, g) => {
                if let Err(e) = lib.set_clip_game(&ids, g.as_deref()) {
                    set_err(status, &e);
                }
            }
            Cmd::SetFavorite(id, f) => {
                if let Err(e) = lib.set_favorite(id, f) {
                    set_err(status, &e);
                }
            }
            Cmd::IngestPaths {
                folder_id,
                paths,
                reply,
            } => {
                let r = lib.scan_paths(folder_id, &paths, opts, &token);
                let msg = match r {
                    Ok(rep) => IngestReply {
                        folder_id,
                        results: rep.results,
                        truncated: rep.truncated,
                        error: None,
                    },
                    Err(e) => {
                        set_err(status, &e);
                        IngestReply {
                            folder_id,
                            results: Vec::new(),
                            truncated: false,
                            error: Some(e.to_string()),
                        }
                    }
                };
                if let Some(tx) = reply {
                    let _ = tx.send(msg);
                }
            }
        }
        version.fetch_add(1, Ordering::Relaxed);
        if let Some(w) = wake {
            w();
        }
    }
    let _ = lib.close();
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// query service
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// A request to the query thread.
#[derive(Debug, Clone)]
pub struct QueryRequest {
    /// Generation of the UI state this request belongs to.
    pub generation: u64,
    /// The query.
    pub query: Arc<ClipQuery>,
    /// Pages wanted: `(offset, limit)`.
    pub pages: Vec<(i64, i64)>,
    /// Also count the matching rows.
    pub want_count: bool,
    /// Also load games and folders (for the filter controls).
    pub want_facets: bool,
}

/// The answer.
#[derive(Debug)]
pub struct QueryResponse {
    /// Generation of the request.
    pub generation: u64,
    /// Matching rows, if requested.
    pub total: Option<i64>,
    /// Pages: `(offset, rows)`.
    pub pages: Vec<(i64, Vec<ClipRow>)>,
    /// Games with counts, if requested.
    pub games: Option<GameCounts>,
    /// Folders, if requested.
    pub folders: Option<Vec<FolderInfo>>,
    /// Time spent in the database for this request.
    pub db_ms: f64,
    /// Error text.
    pub error: Option<String>,
}

#[derive(Default)]
struct QState {
    queue: VecDeque<QueryRequest>,
    out: VecDeque<QueryResponse>,
}

struct QInner {
    st: Mutex<QState>,
    cv: Condvar,
    stop: AtomicBool,
    dropped_stale: AtomicU64,
    executed: AtomicU64,
}

/// Handle to the query thread.
pub struct QueryService {
    inner: Arc<QInner>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for QueryService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryService").finish_non_exhaustive()
    }
}

impl QueryService {
    /// Starts the query thread on its own read connection.
    ///
    /// # Errors
    /// The database could not be opened or the thread not created.
    pub fn start(db_path: &Path, wake: Option<Wakeup>) -> Result<Self, LibraryError> {
        let reader = Reader::open(db_path)?;
        let inner = Arc::new(QInner {
            st: Mutex::new(QState::default()),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            dropped_stale: AtomicU64::new(0),
            executed: AtomicU64::new(0),
        });
        let i2 = Arc::clone(&inner);
        let thread = std::thread::Builder::new()
            .name("mf-query".into())
            .spawn(move || query_loop(&reader, &i2, wake.as_ref()))?;
        Ok(Self {
            inner,
            thread: Some(thread),
        })
    }

    /// Queues a request; queued requests of older generations are discarded. Never blocks.
    pub fn submit(&self, req: QueryRequest) {
        if let Ok(mut s) = self.inner.st.lock() {
            let before = s.queue.len();
            s.queue.retain(|r| r.generation >= req.generation);
            self.inner
                .dropped_stale
                .fetch_add((before - s.queue.len()) as u64, Ordering::Relaxed);
            s.queue.push_back(req);
        }
        self.inner.cv.notify_all();
    }

    /// Takes the finished responses.
    pub fn poll(&self) -> Vec<QueryResponse> {
        self.inner
            .st
            .lock()
            .map(|mut s| s.out.drain(..).collect())
            .unwrap_or_default()
    }

    /// Requests executed and queued requests discarded as stale.
    #[must_use]
    pub fn counters(&self) -> (u64, u64) {
        (
            self.inner.executed.load(Ordering::Relaxed),
            self.inner.dropped_stale.load(Ordering::Relaxed),
        )
    }
}

impl Drop for QueryService {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
        self.inner.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run_request(reader: &Reader, req: &QueryRequest) -> QueryResponse {
    let t0 = Instant::now();
    let mut resp = QueryResponse {
        generation: req.generation,
        total: None,
        pages: Vec::new(),
        games: None,
        folders: None,
        db_ms: 0.0,
        error: None,
    };
    let mut run = || -> Result<(), LibraryError> {
        if req.want_count {
            resp.total = Some(reader.count(&req.query)?);
        }
        for (off, lim) in &req.pages {
            resp.pages
                .push((*off, reader.page(&req.query, *off, *lim)?));
        }
        if req.want_facets {
            resp.games = Some(reader.games()?);
            resp.folders = Some(reader.folders()?);
        }
        Ok(())
    };
    if let Err(e) = run() {
        resp.error = Some(e.to_string());
    }
    resp.db_ms = t0.elapsed().as_secs_f64() * 1e3;
    resp
}

fn query_loop(reader: &Reader, inner: &QInner, wake: Option<&Wakeup>) {
    loop {
        let req = {
            let Ok(mut s) = inner.st.lock() else { return };
            loop {
                if inner.stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(r) = s.queue.pop_front() {
                    break r;
                }
                s = match inner.cv.wait(s) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
        };
        let resp = run_request(reader, &req);
        inner.executed.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut s) = inner.st.lock() {
            // bounded: if the UI does not collect, the oldest answers go
            while s.out.len() >= 64 {
                s.out.pop_front();
            }
            s.out.push_back(resp);
        }
        if let Some(w) = wake {
            w();
        }
    }
}
