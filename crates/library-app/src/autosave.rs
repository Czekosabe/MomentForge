//! Autosave of unfinished edits (Task 017-U, REQ-EDT-06): a small background writer between the editor window and the library database.
//!
//! The window offers the current edit description (a few hundred bytes of text, see `edit_core::project`) whenever it changed; this module
//! * keeps at most ONE job (the newest offer replaces the older one): the queue is bounded by construction and a burst of changes - a mouse drag
//!   produces one per frame - is merged into a single write;
//! * waits for a quiet moment ([`DEBOUNCE`]) but never longer than [`MAX_UNSAVED`] since the first unsaved change: that is the longest period of
//!   edits an interrupted process can lose (plus the time of one small SQLite write; SQLite WAL gives atomic commits, which is NOT a claim of
//!   resistance to power loss: `synchronous` is the library default);
//! * writes on its own thread, never on the UI thread and never in the render path; a busy database delays the write, it never blocks the window;
//! * orders writes with a sequence number taken when the change was OFFERED: a delayed write cannot overwrite a newer edit, and a deliberate
//!   discard (taken at its own moment, written at once, replacing any waiting write) cannot be undone by a write that was already in flight;
//! * counts what it does (writes, refused stale writes, errors, the longest time a change waited) for the diagnostics.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use library::projects::{ProjectStore, WriteOutcome, next_seq};

/// Quiet time after the last change before the write.
pub const DEBOUNCE: Duration = Duration::from_millis(700);
/// Longest time a change may wait for its write while changes keep coming.
pub const MAX_UNSAVED: Duration = Duration::from_millis(3000);

#[derive(Debug, Clone)]
enum Kind {
    Write { payload: String, ranges: u32 },
    Discard,
}

#[derive(Debug, Clone)]
struct Job {
    identity: String,
    path: PathBuf,
    size: u64,
    seq: i64,
    kind: Kind,
}

#[derive(Debug, Default)]
struct Slot {
    job: Option<Job>,
    first_offer: Option<Instant>,
    last_offer: Option<Instant>,
    in_flight: bool,
    shutdown: bool,
}

/// What the writer did so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AutosaveStats {
    /// Offers received.
    pub offers: u64,
    /// Writes stored.
    pub writes: u64,
    /// Discards stored.
    pub discards: u64,
    /// Writes refused because a newer one (or a discard) was stored.
    pub stale: u64,
    /// Failed writes (the job is dropped; the next offer retries with the newest state).
    pub errors: u64,
    /// The longest time from an offer to its write (ms).
    pub max_wait_ms: u64,
}

struct Shared {
    slot: Mutex<Slot>,
    cv: Condvar,
    stats: Mutex<AutosaveStats>,
    /// Test only (L-351): per write, how long the writer waited from the first offer until it took the job and when the write ended.
    #[cfg(test)]
    log: Mutex<Vec<(Duration, Instant)>>,
}

/// When a waiting job is due: after a quiet moment of [`DEBOUNCE`] since the last offer, but never later than [`MAX_UNSAVED`] after the first one.
/// One function for the writer and for the deterministic test of the rule (no clock involved in the test).
fn due_at(first: Instant, last: Instant) -> Instant {
    (last + DEBOUNCE).min(first + MAX_UNSAVED)
}

/// Handle of the writer thread.
pub struct Autosave {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Autosave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Autosave").finish_non_exhaustive()
    }
}

impl Autosave {
    /// Starts the writer for the library database at `db_path` (already migrated).
    ///
    /// # Errors
    /// The thread could not be created.
    pub fn start(db_path: &Path) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot::default()),
            cv: Condvar::new(),
            stats: Mutex::new(AutosaveStats::default()),
            #[cfg(test)]
            log: Mutex::new(Vec::new()),
        });
        let s2 = Arc::clone(&shared);
        let db = db_path.to_path_buf();
        let thread = std::thread::Builder::new()
            .name("mf-autosave".into())
            .spawn(move || worker(&s2, &db))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Offers the current edit of `identity`. Cheap (a lock and a string move); the newest offer replaces a waiting older one.
    pub fn offer(&self, identity: &str, path: &Path, size: u64, payload: String, ranges: u32) {
        let seq = next_seq();
        let now = Instant::now();
        if let Ok(mut s) = self.shared.slot.lock() {
            // a waiting discard of the same source is not replaced by an older write (the discard is newer than anything offered before it)
            s.job = Some(Job {
                identity: identity.to_string(),
                path: path.to_path_buf(),
                size,
                seq,
                kind: Kind::Write { payload, ranges },
            });
            s.first_offer.get_or_insert(now);
            s.last_offer = Some(now);
        }
        if let Ok(mut st) = self.shared.stats.lock() {
            st.offers += 1;
        }
        self.shared.cv.notify_all();
    }

    /// Deliberate discard of the stored edit of `identity`: written at once, replaces any waiting write, and refuses every write issued earlier.
    pub fn discard(&self, identity: &str, path: &Path) {
        let seq = next_seq();
        if let Ok(mut s) = self.shared.slot.lock() {
            s.job = Some(Job {
                identity: identity.to_string(),
                path: path.to_path_buf(),
                size: 0,
                seq,
                kind: Kind::Discard,
            });
            let now = Instant::now();
            s.first_offer = Some(now - MAX_UNSAVED); // due immediately
            s.last_offer = Some(now - DEBOUNCE);
        }
        self.shared.cv.notify_all();
    }

    /// Waits (at most `timeout`) until nothing waits and nothing is being written. Returns whether it got there.
    pub fn flush(&self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        // make the waiting job due now
        if let Ok(mut s) = self.shared.slot.lock()
            && s.job.is_some()
        {
            let now = Instant::now();
            s.first_offer = Some(now - MAX_UNSAVED);
            s.last_offer = Some(now - DEBOUNCE);
        }
        self.shared.cv.notify_all();
        loop {
            if let Ok(s) = self.shared.slot.lock()
                && s.job.is_none()
                && !s.in_flight
            {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Counters.
    #[must_use]
    pub fn stats(&self) -> AutosaveStats {
        self.shared.stats.lock().map(|s| *s).unwrap_or_default()
    }
}

impl Drop for Autosave {
    fn drop(&mut self) {
        let _ = self.flush(Duration::from_millis(1500));
        if let Ok(mut s) = self.shared.slot.lock() {
            s.shutdown = true;
        }
        self.shared.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn worker(shared: &Shared, db: &Path) {
    let mut store: Option<ProjectStore> = None;
    loop {
        // wait for a job that is due
        let (job, waited) = {
            let Ok(mut s) = shared.slot.lock() else {
                return;
            };
            loop {
                if s.shutdown && s.job.is_none() {
                    return;
                }
                if let (Some(_), Some(first), Some(last)) = (&s.job, s.first_offer, s.last_offer) {
                    let due = due_at(first, last);
                    let now = Instant::now();
                    if now >= due || s.shutdown {
                        let job = s.job.take();
                        let waited = now.saturating_duration_since(first);
                        s.first_offer = None;
                        s.last_offer = None;
                        s.in_flight = true;
                        break (job, waited);
                    }
                    let timeout = due - now;
                    s = match shared.cv.wait_timeout(s, timeout) {
                        Ok((g, _)) => g,
                        Err(_) => return,
                    };
                } else {
                    s = match shared.cv.wait(s) {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                }
            }
        };
        let Some(job) = job else { continue };
        if store.is_none() {
            store = ProjectStore::open(db).ok();
        }
        let outcome = match (&store, &job.kind) {
            (Some(st), Kind::Write { payload, ranges }) => st
                .write(
                    &job.identity,
                    &job.path,
                    job.size,
                    payload,
                    *ranges,
                    job.seq,
                )
                .map(|o| (o, false)),
            (Some(st), Kind::Discard) => st
                .discard(&job.identity, &job.path, job.seq)
                .map(|o| (o, true)),
            (None, _) => Err(library::LibraryError::Invalid(
                "baza projektów niedostępna".into(),
            )),
        };
        #[cfg(test)]
        if let Ok(mut l) = shared.log.lock() {
            l.push((waited, Instant::now()));
        }
        if let Ok(mut st) = shared.stats.lock() {
            match outcome {
                Ok((WriteOutcome::Written, false)) => st.writes += 1,
                Ok((WriteOutcome::Written, true)) => st.discards += 1,
                Ok((WriteOutcome::Stale, _)) => st.stale += 1,
                Err(_) => {
                    st.errors += 1;
                    store = None; // reopen at the next job
                }
            }
            st.max_wait_ms = st
                .max_wait_ms
                .max(u64::try_from(waited.as_millis()).unwrap_or(u64::MAX));
        }
        if let Ok(mut s) = shared.slot.lock() {
            s.in_flight = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use library::Library;

    fn db(name: &str) -> (PathBuf, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("mf-autosave-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("lib.db");
        Library::open(&p).unwrap().close().unwrap();
        (dir, p)
    }

    #[test]
    fn a_burst_of_offers_becomes_one_write_with_the_newest_content() {
        let (dir, p) = db("burst");
        let a = Autosave::start(&p).unwrap();
        for i in 0..200 {
            a.offer("fp2-1", Path::new("C:/a.mp4"), 1, format!("v{i}"), 1);
        }
        assert!(a.flush(Duration::from_secs(5)));
        let st = a.stats();
        assert_eq!((st.offers, st.writes), (200, 1), "{st:?}");
        let s = ProjectStore::open(&p).unwrap();
        assert_eq!(s.load("fp2-1").unwrap().unwrap().payload, "v199");
        drop(a);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The rule behind the maximum period, without any clock: whatever the pattern of offers, a job is never due later than `MAX_UNSAVED` after
    /// the first offer, and with quiet it is due `DEBOUNCE` after the last one.
    #[test]
    fn the_due_time_never_passes_the_maximum_period_whatever_the_offers() {
        let base = Instant::now();
        // an offer every 100 ms for 30 s: never quiet, so the maximum period decides
        for k in 0..300u32 {
            let last = base + Duration::from_millis(100 * u64::from(k));
            assert_eq!(
                due_at(base, last),
                (last + DEBOUNCE).min(base + MAX_UNSAVED)
            );
            assert!(due_at(base, last) <= base + MAX_UNSAVED);
        }
        assert_eq!(
            due_at(base, base + Duration::from_secs(10)),
            base + MAX_UNSAVED
        );
        // a single offer, and a pause: the debounce decides
        assert_eq!(due_at(base, base), base + DEBOUNCE);
        assert_eq!(
            due_at(base, base + Duration::from_millis(1000)),
            base + Duration::from_millis(1700)
        );
        // the debounce is never longer than the maximum period (otherwise the maximum could never matter)
        assert!(DEBOUNCE < MAX_UNSAVED);
    }

    #[test]
    fn continuous_changes_are_still_written_within_the_maximum_period() {
        let (dir, p) = db("max");
        let a = Autosave::start(&p).unwrap();
        let t0 = Instant::now();
        let mut first_seen = None;
        let s = ProjectStore::open(&p).unwrap();
        while t0.elapsed() < Duration::from_secs(6) {
            a.offer(
                "fp2-1",
                Path::new("C:/a.mp4"),
                1,
                format!("v{}", t0.elapsed().as_millis()),
                1,
            ); // never quiet for 700 ms
            std::thread::sleep(Duration::from_millis(100));
            if first_seen.is_none() && s.load("fp2-1").unwrap().is_some() {
                first_seen = Some(t0.elapsed());
            }
        }
        let seen = first_seen.expect("written while changes kept coming");
        // L-351: the three phases that the single number "seen" mixes, recorded separately (the assertion below is unchanged)
        let log = a.shared.log.lock().unwrap().clone();
        if let Some((waited, ended)) = log.first() {
            let write_end = ended.duration_since(t0);
            let line = format!(
                "offer_to_decision_ms={}|offer_to_write_end_ms={}|offer_to_read_ms={}|write_end_to_read_gap_ms={}|limit_ms={}",
                waited.as_millis(),
                write_end.as_millis(),
                seen.as_millis(),
                seen.saturating_sub(write_end).as_millis(),
                (MAX_UNSAVED + Duration::from_millis(600)).as_millis()
            );
            eprintln!("autosave-phases {line}");
            if let Some(dir) = std::env::var_os("MF_PHASE_LOG") {
                use std::io::Write as _;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir)
                {
                    let _ = writeln!(f, "{line}");
                }
            }
        }
        assert!(
            seen <= MAX_UNSAVED + Duration::from_millis(600),
            "first write after {seen:?}"
        );
        drop(a);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn discard_wins_over_waiting_and_in_flight_writes() {
        let (dir, p) = db("discard");
        let a = Autosave::start(&p).unwrap();
        a.offer("fp2-1", Path::new("C:/a.mp4"), 1, "keep".into(), 1);
        assert!(a.flush(Duration::from_secs(5)));
        a.offer("fp2-1", Path::new("C:/a.mp4"), 1, "late".into(), 1);
        a.discard("fp2-1", Path::new("C:/a.mp4")); // replaces the waiting write
        assert!(a.flush(Duration::from_secs(5)));
        let s = ProjectStore::open(&p).unwrap();
        assert!(s.load("fp2-1").unwrap().is_none());
        // a write offered AFTER the discard is a new edit and is accepted
        a.offer("fp2-1", Path::new("C:/a.mp4"), 1, "again".into(), 1);
        assert!(a.flush(Duration::from_secs(5)));
        assert_eq!(s.load("fp2-1").unwrap().unwrap().payload, "again");
        drop(a);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unavailable_database_counts_errors_and_does_not_hang() {
        let a = Autosave::start(Path::new("C:/definitely/not/there/lib.db")).unwrap();
        a.offer("fp2-1", Path::new("C:/a.mp4"), 1, "x".into(), 1);
        assert!(a.flush(Duration::from_secs(5)));
        assert_eq!(a.stats().errors, 1);
    }
}
