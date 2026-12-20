//! Incremental library updates (Task 017-U, REQ-LIB-02): the pure part of the folder watcher.
//!
//! The operating-system event source (`ReadDirectoryChangesW`, the only unsafe part) lives in the application; everything that DECIDES lives here and
//! is testable without a window, a thread or a clock:
//!
//! * [`PendingSet`] merges bursts of events per path (a file written in many steps produces hundreds of "changed" events: one entry, one re-check),
//!   is bounded ([`WatchConfig::max_pending`]; beyond it the set reports an overflow and the caller runs one reconciling scan instead of growing),
//!   and spaces re-checks with a bounded back-off ([`WatchConfig::backoff_ms`]; after the last one the entry is given up, never retried forever);
//! * [`check_ready`] decides whether a file may be handed to the scanner. A stable size is NOT proof that a recording is finished, so readiness needs
//!   all of: not modified for `settle_ms`, the same size and modification time as at the previous check, and the file can be opened while refusing
//!   write sharing (a recorder that still holds the file for writing makes that open fail). The scanner's probe is the last judge: a cut-off container
//!   is stored with the status "damaged" and is looked at again when the file changes;
//! * our own temporary files (`.<name>.mf-tmp-<id>.part`) are never candidates (the extension filter and an explicit name check).
//!
//! The watcher never modifies or deletes a recording; the updates it asks for are the scanner's non-destructive ones (new, changed, marked missing).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::paths;

/// Tuning of the pending set.
#[derive(Debug, Clone)]
pub struct WatchConfig {
    /// Quiet time after the last event of a path before its first check.
    pub debounce_ms: i64,
    /// Waits between the re-checks of a path that is not ready; the number of entries is the number of attempts.
    pub backoff_ms: Vec<i64>,
    /// Most distinct paths held at once.
    pub max_pending: usize,
    /// Most paths handed out per call of [`PendingSet::due`].
    pub batch: usize,
    /// A file modified more recently than this is not ready.
    pub settle_ms: i64,
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self {
            debounce_ms: 1500,
            backoff_ms: vec![2000, 4000, 8000, 16_000, 30_000, 30_000, 30_000, 30_000],
            max_pending: 2048,
            batch: 64,
            settle_ms: 2000,
        }
    }
}

/// What happened to a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Created, modified or renamed TO this path.
    Touched,
    /// Deleted or renamed FROM this path.
    Gone,
}

/// A path whose time has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// The path.
    pub path: PathBuf,
    /// It was deleted (or renamed away): no readiness test needed.
    pub gone: bool,
    /// Checks made so far.
    pub attempts: u32,
    /// What the previous check saw (size, modified ms).
    pub seen: Option<(u64, i64)>,
}

#[derive(Debug, Clone)]
struct Entry {
    path: PathBuf,
    gone: bool,
    attempts: u32,
    next_ms: i64,
    seen: Option<(u64, i64)>,
}

/// Counters for the status line and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchStats {
    /// Events pushed.
    pub events: u64,
    /// Events merged into an existing entry.
    pub merged: u64,
    /// Events dropped because the set was full (each sets the overflow flag).
    pub dropped: u64,
    /// Paths given up after the last back-off.
    pub gave_up: u64,
}

/// Bounded, merging set of paths waiting for a check.
#[derive(Debug)]
pub struct PendingSet {
    cfg: WatchConfig,
    map: HashMap<String, Entry>,
    overflow: bool,
    stats: WatchStats,
}

impl PendingSet {
    /// An empty set.
    #[must_use]
    pub fn new(cfg: WatchConfig) -> Self {
        Self {
            cfg,
            map: HashMap::new(),
            overflow: false,
            stats: WatchStats::default(),
        }
    }

    /// Paths waiting.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// True when nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Counters.
    #[must_use]
    pub fn stats(&self) -> WatchStats {
        self.stats
    }

    /// Registers an event. Events of one path merge: the debounce restarts, the attempts start over (the file changed again), and a later
    /// deletion replaces an earlier "touched" (and the other way round).
    pub fn push(&mut self, path: &Path, change: Change, now_ms: i64) {
        self.stats.events += 1;
        let key = paths::path_key(&path.to_string_lossy());
        if let Some(e) = self.map.get_mut(&key) {
            e.gone = change == Change::Gone;
            e.attempts = 0;
            e.seen = None;
            e.next_ms = now_ms + self.cfg.debounce_ms;
            self.stats.merged += 1;
            return;
        }
        if self.map.len() >= self.cfg.max_pending {
            self.overflow = true;
            self.stats.dropped += 1;
            return;
        }
        self.map.insert(
            key,
            Entry {
                path: path.to_path_buf(),
                gone: change == Change::Gone,
                attempts: 0,
                next_ms: now_ms + self.cfg.debounce_ms,
                seen: None,
            },
        );
    }

    /// Reports (and clears) that events were lost since the last call: the caller must reconcile the folder with a scan.
    pub fn take_overflow(&mut self) -> bool {
        std::mem::take(&mut self.overflow)
    }

    /// Records that the operating system itself lost events (buffer overflow): same effect as a full set.
    pub fn note_lost_events(&mut self) {
        self.overflow = true;
    }

    /// The paths whose time has come, oldest first, at most `batch`. They stay in the set until [`Self::done`] or [`Self::retry`].
    #[must_use]
    pub fn due(&self, now_ms: i64) -> Vec<Due> {
        let mut v: Vec<&Entry> = self.map.values().filter(|e| e.next_ms <= now_ms).collect();
        v.sort_by(|a, b| a.next_ms.cmp(&b.next_ms).then_with(|| a.path.cmp(&b.path)));
        v.into_iter()
            .take(self.cfg.batch)
            .map(|e| Due {
                path: e.path.clone(),
                gone: e.gone,
                attempts: e.attempts,
                seen: e.seen,
            })
            .collect()
    }

    /// When the next entry becomes due (for the thread's wait), `None` when the set is empty.
    #[must_use]
    pub fn next_wake(&self) -> Option<i64> {
        self.map.values().map(|e| e.next_ms).min()
    }

    /// The path is handled: forget it.
    pub fn done(&mut self, path: &Path) {
        self.map.remove(&paths::path_key(&path.to_string_lossy()));
    }

    /// The path was not ready: wait for the next back-off step. Returns `true` when it was the last step (the entry is removed: given up).
    pub fn retry(&mut self, path: &Path, seen: Option<(u64, i64)>, now_ms: i64) -> bool {
        let key = paths::path_key(&path.to_string_lossy());
        let Some(e) = self.map.get_mut(&key) else {
            return false;
        };
        let step = e.attempts as usize;
        if step >= self.cfg.backoff_ms.len() {
            self.map.remove(&key);
            self.stats.gave_up += 1;
            return true;
        }
        e.next_ms = now_ms + self.cfg.backoff_ms[step];
        e.attempts += 1;
        e.seen = seen;
        false
    }

    /// Drops every entry below `dir` (the folder was removed from the library or the watcher was switched off for it).
    pub fn forget_under(&mut self, dir: &Path) {
        let d = paths::path_key(&dir.to_string_lossy());
        self.map.retain(|k, _| k != &d && !paths::is_under(k, &d));
    }
}

/// Verdict of [`check_ready`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// Hand the path to the scanner.
    Ready,
    /// Not yet; the observation to compare with at the next check.
    NotYet(&'static str, (u64, i64)),
    /// The path does not exist.
    Gone,
    /// Not a candidate at all.
    Skip(&'static str),
}

/// True for the names of our own temporary files and other things that must never be indexed.
#[must_use]
pub fn is_own_temporary(name: &str) -> bool {
    name.contains(".mf-tmp-") || name.ends_with(".part")
}

/// Decides whether the file at `path` may be handed to the scanner (see the module description).
#[must_use]
pub fn check_ready(path: &Path, prev: Option<(u64, i64)>, now_ms: i64, settle_ms: i64) -> Check {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return Check::Skip("non-unicode name");
    };
    if is_own_temporary(name) {
        return Check::Skip("own temporary file");
    }
    let md = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Check::Gone,
        Err(_) => return Check::NotYet("unreadable now", (0, 0)),
    };
    if paths::is_reparse_point(&md) {
        return Check::Skip("reparse point");
    }
    if md.is_dir() {
        if paths::is_replay_buffer_dir(path) {
            return Check::Skip("own replay buffer folder");
        }
        return Check::Ready; // a directory is walked by the scanner (bounded)
    }
    if path.parent().is_some_and(paths::is_replay_buffer_dir) {
        return Check::Skip("inside an own replay buffer folder");
    }
    if !paths::is_supported_name(name) {
        return Check::Skip("not a media file");
    }
    let modified = paths::unix_ms(md.modified()).unwrap_or(0);
    let obs = (md.len(), modified);
    if md.len() == 0 {
        return Check::NotYet("empty", obs);
    }
    if paths::is_unsettled(now_ms, modified, settle_ms) {
        return Check::NotYet("modified moments ago", obs);
    }
    if prev != Some(obs) {
        return Check::NotYet("size or time still changing", obs);
    }
    if open_without_write_sharing(path).is_err() {
        return Check::NotYet("open for writing by another process", obs);
    }
    Check::Ready
}

/// Opens the file for reading while refusing write sharing: fails with a sharing violation while another process still has it open for writing.
fn open_without_write_sharing(path: &Path) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        o.share_mode(FILE_SHARE_READ);
    }
    o.open(path).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> WatchConfig {
        WatchConfig {
            debounce_ms: 100,
            backoff_ms: vec![10, 20, 40],
            max_pending: 4,
            batch: 2,
            settle_ms: 50,
        }
    }

    #[test]
    fn burst_of_events_is_one_entry_checked_after_the_debounce() {
        let mut s = PendingSet::new(cfg());
        let p = Path::new("C:/rec/a.mp4");
        for t in 0..50 {
            s.push(p, Change::Touched, t * 5); // 50 events over 250 ms
        }
        assert_eq!(s.len(), 1);
        assert_eq!(s.stats().merged, 49);
        assert!(
            s.due(300).is_empty(),
            "debounce restarts with every event: 245 + 100"
        );
        assert_eq!(s.due(345).len(), 1);
    }

    #[test]
    fn set_is_bounded_and_reports_overflow_once() {
        let mut s = PendingSet::new(cfg());
        for i in 0..10 {
            s.push(Path::new(&format!("C:/rec/{i}.mp4")), Change::Touched, 0);
        }
        assert_eq!(s.len(), 4);
        assert_eq!(s.stats().dropped, 6);
        assert!(s.take_overflow());
        assert!(!s.take_overflow(), "reported once");
        s.note_lost_events();
        assert!(s.take_overflow());
    }

    #[test]
    fn due_is_bounded_and_oldest_first() {
        let mut s = PendingSet::new(cfg());
        for (i, n) in ["c", "a", "b"].iter().enumerate() {
            s.push(
                Path::new(&format!("C:/rec/{n}.mp4")),
                Change::Touched,
                i as i64,
            );
        }
        let d = s.due(1000);
        assert_eq!(d.len(), 2, "batch of 2");
        assert!(d[0].path.ends_with("c.mp4") && d[1].path.ends_with("a.mp4"));
    }

    #[test]
    fn retry_backs_off_then_gives_up_never_forever() {
        let mut s = PendingSet::new(cfg());
        let p = Path::new("C:/rec/a.mp4");
        s.push(p, Change::Touched, 0);
        let mut now = 100;
        let mut waits = Vec::new();
        loop {
            assert_eq!(s.due(now).len(), 1);
            let before = now;
            if s.retry(p, Some((1, 1)), now) {
                break;
            }
            now = s.next_wake().unwrap();
            waits.push(now - before);
        }
        assert_eq!(waits, vec![10, 20, 40]);
        assert!(s.is_empty());
        assert_eq!(s.stats().gave_up, 1);
    }

    #[test]
    fn new_event_restarts_attempts_and_gone_replaces_touched() {
        let mut s = PendingSet::new(cfg());
        let p = Path::new("C:/rec/a.mp4");
        s.push(p, Change::Touched, 0);
        s.retry(p, Some((5, 5)), 100);
        s.push(p, Change::Gone, 200);
        let d = s.due(400);
        assert_eq!((d[0].gone, d[0].attempts, d[0].seen), (true, 0, None));
    }

    #[test]
    fn forget_under_removes_only_that_folder() {
        let mut s = PendingSet::new(cfg());
        s.push(Path::new("C:/rec/x/a.mp4"), Change::Touched, 0);
        s.push(Path::new("C:/rec/xy/b.mp4"), Change::Touched, 0);
        s.forget_under(Path::new("C:/rec/x"));
        assert_eq!(s.len(), 1);
    }

    fn tmpdir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mf-watch-test-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn readiness_needs_stability_and_no_writer() {
        let d = tmpdir("ready");
        let f = d.join("clip.mp4");
        std::fs::write(&f, b"x").unwrap();
        let now = paths::now_ms() + 10_000; // far enough after the write
        let Check::NotYet(_, obs) = check_ready(&f, None, now, 50) else {
            panic!("first observation is never ready")
        };
        assert_eq!(check_ready(&f, Some(obs), now, 50), Check::Ready);
        // a size change since the last observation: not ready
        std::fs::write(&f, b"xy").unwrap();
        assert!(matches!(
            check_ready(&f, Some(obs), now, 50),
            Check::NotYet(_, _)
        ));
        // another process (here: this one) holds it open for writing: not ready although the size is stable
        let w = std::fs::OpenOptions::new().write(true).open(&f).unwrap();
        let Check::NotYet(_, obs2) = check_ready(&f, None, now, 50) else {
            panic!()
        };
        assert_eq!(
            check_ready(&f, Some(obs2), now, 50),
            Check::NotYet("open for writing by another process", obs2)
        );
        drop(w);
        assert_eq!(check_ready(&f, Some(obs2), now, 50), Check::Ready);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_production_settle_window_is_2000_ms() {
        // the edge tests below use explicit windows; this pins the production default they stand for
        assert_eq!(WatchConfig::default().settle_ms, 2000);
    }

    #[test]
    fn modified_moments_ago_is_decided_by_the_shared_rule_at_its_exact_edges() {
        let d = tmpdir("settle-edges");
        let f = d.join("clip.mp4");
        std::fs::write(&f, b"x").unwrap();
        let modified = paths::unix_ms(std::fs::metadata(&f).unwrap().modified()).unwrap();
        let moments_ago = |now: i64, settle: i64| {
            matches!(
                check_ready(&f, None, now, settle),
                Check::NotYet("modified moments ago", _)
            )
        };
        // the clock is injected, so the edges are exact and independent of how long the test took
        assert!(moments_ago(modified + 1999, 2000), "1999 ms old");
        assert!(
            !moments_ago(modified + 2000, 2000),
            "exactly 2000 ms: settled"
        );
        assert!(!moments_ago(modified + 2001, 2000));
        assert!(moments_ago(modified, 2000), "age 0");
        assert!(
            moments_ago(modified - 59_999, 2000),
            "1 ms inside the clock-skew tolerance"
        );
        assert!(
            !moments_ago(modified - 60_000, 2000),
            "exactly the tolerance: settled"
        );
        assert!(moments_ago(modified + 599_999, 600_000));
        assert!(!moments_ago(modified + 600_000, 600_000));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn missing_temporary_and_foreign_files_are_classified() {
        let d = tmpdir("class");
        assert_eq!(check_ready(&d.join("gone.mp4"), None, 0, 0), Check::Gone);
        let t = d.join(".clip.mp4.mf-tmp-1-1.part");
        std::fs::write(&t, b"x").unwrap();
        assert_eq!(
            check_ready(&t, None, 0, 0),
            Check::Skip("own temporary file")
        );
        let txt = d.join("notes.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert_eq!(
            check_ready(&txt, None, 0, 0),
            Check::Skip("not a media file")
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_private_replay_buffer_is_never_a_candidate() {
        let d = tmpdir("replay-buffer");
        let b = d.join("buffer");
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join(paths::REPLAY_BUFFER_MARKER), b"mf-replay-buffer 1").unwrap();
        let init = b.join("init.mp4");
        std::fs::write(&init, b"x").unwrap();
        assert_eq!(
            check_ready(&init, None, 0, 0),
            Check::Skip("inside an own replay buffer folder")
        );
        assert_eq!(
            check_ready(&b, None, 0, 0),
            Check::Skip("own replay buffer folder")
        );
        // the same name in an ordinary folder is a normal candidate
        let other = d.join("clip.mp4");
        std::fs::write(&other, b"x").unwrap();
        assert!(!matches!(check_ready(&other, None, 0, 0), Check::Skip(_)));
        let _ = std::fs::remove_dir_all(d);
    }
}
