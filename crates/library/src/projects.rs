//! Store of unfinished edit descriptions (Task 017-U, REQ-EDT-06): the persistence behind autosave and recovery.
//!
//! One row per source identity (the content fingerprint). The payload is opaque text here (the format lives in `edit_core::project`); this module
//! only guarantees the storage rules:
//! * a write is one SQL statement (atomic): after a killed process the row holds either the previous or the new complete payload, never a mix;
//! * writes are ordered by `seq`: a write with a `seq` not greater than the stored one is refused ([`WriteOutcome::Stale`]) - a delayed worker can
//!   never overwrite a newer edit;
//! * a deliberate discard leaves a tombstone with its own `seq`: writes issued before the discard are refused, a new edit started afterwards
//!   (higher `seq`) is accepted;
//! * nothing is deleted because a source is unavailable: the store knows nothing about the file system, availability is judged by the caller;
//! * the store opens its own short-lived connection with a short busy timeout, so a long scan never freezes the window.

use crate::db::{LibraryError, Result, check_db_location};
use crate::paths;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Most projects listed (a user with more unfinished edits than this sees the newest ones).
pub const MAX_LISTED: usize = 200;

/// A process-wide strictly increasing write order: wall-clock milliseconds shifted by 10 bits, bumped by one when two calls fall in the same tick.
/// A later write in another process (restart) is greater as well, because the clock only moves forward in practice; the stored `seq` guards the rest.
#[must_use]
pub fn next_seq() -> i64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = u64::try_from(paths::now_ms().max(0)).unwrap_or(0) << 10;
    let mut cur = LAST.load(Ordering::Relaxed);
    loop {
        let next = now.max(cur + 1);
        match LAST.compare_exchange_weak(cur, next, Ordering::SeqCst, Ordering::Relaxed) {
            Ok(_) => return i64::try_from(next).unwrap_or(i64::MAX),
            Err(c) => cur = c,
        }
    }
}

/// What a write did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    /// Stored.
    Written,
    /// Refused: a newer write (or a discard) is already stored.
    Stale,
}

/// What the list shows about one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInfo {
    /// Source identity.
    pub identity: String,
    /// Path of the source when the edit was last saved.
    pub last_path: String,
    /// Size of the source when the edit was last saved.
    pub size_bytes: u64,
    /// Number of ranges in the stored edit.
    pub range_count: u32,
    /// Last write (ms since the Unix epoch).
    pub updated_ms: i64,
    /// Write order of the stored payload.
    pub seq: i64,
}

/// A stored project with its payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProject {
    /// Metadata.
    pub info: ProjectInfo,
    /// The edit description text.
    pub payload: String,
}

/// Access to the stored edit descriptions.
#[derive(Debug)]
pub struct ProjectStore {
    conn: Connection,
}

impl ProjectStore {
    /// Opens the store on an existing, migrated (version >= 4) database.
    ///
    /// # Errors
    /// Location and SQLite errors.
    pub fn open(db_path: &Path) -> Result<Self> {
        check_db_location(db_path)?;
        let conn = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(Duration::from_millis(1000))?;
        Ok(Self { conn })
    }

    /// Stores `payload` for `identity` when `seq` is newer than what is stored.
    ///
    /// # Errors
    /// SQLite errors (including a busy database), or an empty identity/payload.
    pub fn write(
        &self,
        identity: &str,
        path: &Path,
        size_bytes: u64,
        payload: &str,
        range_count: u32,
        seq: i64,
    ) -> Result<WriteOutcome> {
        if identity.is_empty() || payload.is_empty() {
            return Err(LibraryError::Invalid(
                "projekt edycji bez tożsamości lub treści".into(),
            ));
        }
        let p = path.to_string_lossy();
        let now = paths::now_ms();
        let n = self.conn.execute(
            "INSERT INTO edit_projects(identity, last_path, last_path_key, size_bytes, payload, seq, state, range_count, created_ms, updated_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?8)
             ON CONFLICT(identity) DO UPDATE SET last_path = excluded.last_path, last_path_key = excluded.last_path_key,
               size_bytes = excluded.size_bytes, payload = excluded.payload, seq = excluded.seq, state = 0,
               range_count = excluded.range_count, updated_ms = excluded.updated_ms
             WHERE excluded.seq > edit_projects.seq",
            params![
                identity,
                p,
                paths::path_key(&p),
                i64::try_from(size_bytes).unwrap_or(i64::MAX),
                payload,
                seq,
                range_count,
                now
            ],
        )?;
        Ok(if n == 1 {
            WriteOutcome::Written
        } else {
            WriteOutcome::Stale
        })
    }

    /// Deliberate discard: the payload is dropped and a tombstone with `seq` remains, so older writes cannot revive the edit.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn discard(&self, identity: &str, path: &Path, seq: i64) -> Result<WriteOutcome> {
        let p = path.to_string_lossy();
        let now = paths::now_ms();
        let n = self.conn.execute(
            "INSERT INTO edit_projects(identity, last_path, last_path_key, size_bytes, payload, seq, state, range_count, created_ms, updated_ms)
             VALUES(?1, ?2, ?3, 0, '', ?4, 2, 0, ?5, ?5)
             ON CONFLICT(identity) DO UPDATE SET payload = '', state = 2, range_count = 0, seq = excluded.seq, updated_ms = excluded.updated_ms
             WHERE excluded.seq > edit_projects.seq",
            params![identity, p, paths::path_key(&p), seq, now],
        )?;
        Ok(if n == 1 {
            WriteOutcome::Written
        } else {
            WriteOutcome::Stale
        })
    }

    /// Unfinished edits (tombstones excluded), newest first.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn list(&self) -> Result<Vec<ProjectInfo>> {
        let mut st = self.conn.prepare(
            "SELECT identity, last_path, size_bytes, range_count, updated_ms, seq FROM edit_projects
             WHERE state = 0 ORDER BY updated_ms DESC, identity LIMIT ?1",
        )?;
        let rows = st.query_map([i64::try_from(MAX_LISTED).unwrap_or(200)], |r| {
            Ok(ProjectInfo {
                identity: r.get(0)?,
                last_path: r.get(1)?,
                size_bytes: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                range_count: r.get(3)?,
                updated_ms: r.get(4)?,
                seq: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// The stored edit of `identity`, if there is an active one.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn load(&self, identity: &str) -> Result<Option<StoredProject>> {
        Ok(self
            .conn
            .query_row(
                "SELECT identity, last_path, size_bytes, range_count, updated_ms, seq, payload FROM edit_projects
                 WHERE identity = ?1 AND state = 0",
                [identity],
                |r| {
                    Ok(StoredProject {
                        info: ProjectInfo {
                            identity: r.get(0)?,
                            last_path: r.get(1)?,
                            size_bytes: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                            range_count: r.get(3)?,
                            updated_ms: r.get(4)?,
                            seq: r.get(5)?,
                        },
                        payload: r.get(6)?,
                    })
                },
            )
            .optional()?)
    }
}

/// One clip row as the checks see it (read-only listing; the window uses `Reader`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipSnapshot {
    /// Row id.
    pub id: i64,
    /// Path as stored.
    pub path: String,
    /// 1 present, 2 missing, 3 unavailable.
    pub availability: i64,
    /// `MetaState` as stored.
    pub meta_state: i64,
    /// Content identity.
    pub identity: String,
    /// Favourite flag of the identity (user data).
    pub favorite: bool,
    /// Number of folders the clip belongs to.
    pub memberships: i64,
}

/// Read-only listing of every clip row (for tests and checks).
///
/// # Errors
/// SQLite errors.
pub fn snapshot_clips(db_path: &Path) -> Result<Vec<ClipSnapshot>> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_millis(1000))?;
    let mut st = conn.prepare(
        "SELECT c.id, c.path, c.availability, c.meta_state, COALESCE(c.identity, ''), COALESCE(u.favorite, 0),
                (SELECT COUNT(*) FROM clip_folders m WHERE m.clip_id = c.id)
         FROM clips c LEFT JOIN user_data u ON u.identity = c.identity ORDER BY c.id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(ClipSnapshot {
            id: r.get(0)?,
            path: r.get(1)?,
            availability: r.get(2)?,
            meta_state: r.get(3)?,
            identity: r.get(4)?,
            favorite: r.get::<_, i64>(5)? != 0,
            memberships: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// The library's knowledge about a clip (what recovery needs to find the source of a stored edit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipLookup {
    /// Current path of the file.
    pub path: String,
    /// File name.
    pub name: String,
    /// Video codec as indexed.
    pub codec: Option<String>,
    /// Library availability (1 present, 2 missing, 3 unavailable).
    pub availability: i64,
    /// Indexed size in bytes.
    pub size_bytes: u64,
    /// Content identity.
    pub identity: String,
}

/// What a quick look at the old path of the source found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFacts {
    /// The file is there, with this size.
    Present(u64),
    /// The folder is reachable and the file is not there.
    Missing,
    /// The folder or drive cannot be reached now.
    Unreachable,
}

/// Whether the stored edit can be applied to its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceState {
    /// The source is known to the library by identity and present: the edit can be resumed (it is verified again against the opened file).
    Available,
    /// The source is not the same file any more (modified in place or replaced): the stored ranges are NOT applied.
    Changed(&'static str),
    /// The file is gone from where it was (moved, renamed to something unknown, deleted): the edit is kept.
    Missing,
    /// The folder or drive is not reachable right now: the edit is kept and offered again when it is back.
    Unavailable,
    /// The file may still be there but the library does not know this identity (not scanned yet): look again after a refresh.
    UnknownToLibrary,
}

/// Judges the source of a stored edit. `by_identity`: the library clip with the edit's identity; `at_old_path`: the library clip currently at the
/// old path (whatever its identity); `file`: what the file system says about the old path. Pure.
#[must_use]
pub fn judge_source(
    info: &ProjectInfo,
    by_identity: Option<&ClipLookup>,
    at_old_path: Option<&ClipLookup>,
    file: FileFacts,
) -> SourceState {
    if let Some(c) = by_identity {
        return match c.availability {
            1 => SourceState::Available,
            3 => SourceState::Unavailable,
            _ => match file {
                FileFacts::Unreachable => SourceState::Unavailable,
                _ => SourceState::Missing,
            },
        };
    }
    match file {
        FileFacts::Unreachable => SourceState::Unavailable,
        FileFacts::Missing => SourceState::Missing,
        FileFacts::Present(size) => {
            if at_old_path.is_some_and(|c| c.identity != info.identity) {
                SourceState::Changed("zawartość pliku pod starą ścieżką jest inna")
            } else if size != info.size_bytes {
                SourceState::Changed("rozmiar pliku pod starą ścieżką jest inny")
            } else {
                SourceState::UnknownToLibrary
            }
        }
    }
}

impl ProjectStore {
    /// The library clip with this content identity (the most recently seen one when several copies exist).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn clip_by_identity(&self, identity: &str) -> Result<Option<ClipLookup>> {
        self.clip_where("identity = ?1", identity)
    }

    /// The library clip currently at `path`.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn clip_at_path(&self, path: &str) -> Result<Option<ClipLookup>> {
        self.clip_where("path_key = ?1", &paths::path_key(path))
    }

    fn clip_where(&self, cond: &str, arg: &str) -> Result<Option<ClipLookup>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT path, file_name, video_codec, availability, size_bytes, COALESCE(identity, '') FROM clips WHERE {cond}
                     ORDER BY (availability = 1) DESC, last_seen_ms DESC LIMIT 1"
                ),
                [arg],
                |r| {
                    Ok(ClipLookup {
                        path: r.get(0)?,
                        name: r.get(1)?,
                        codec: r.get(2)?,
                        availability: r.get(3)?,
                        size_bytes: u64::try_from(r.get::<_, i64>(4)?).unwrap_or(0),
                        identity: r.get(5)?,
                    })
                },
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Library;

    fn store(name: &str) -> (std::path::PathBuf, ProjectStore) {
        let dir =
            std::env::temp_dir().join(format!("mf-projects-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("lib.db");
        Library::open(&db).unwrap().close().unwrap();
        (dir, ProjectStore::open(&db).unwrap())
    }

    #[test]
    fn seq_is_strictly_increasing() {
        let a = next_seq();
        let b = next_seq();
        let c = next_seq();
        assert!(a < b && b < c);
    }

    #[test]
    fn write_load_and_stale_refusal() {
        let (dir, s) = store("w");
        let p = Path::new("C:/x/a.mp4");
        let (s1, s2) = (next_seq(), next_seq());
        assert_eq!(
            s.write("fp2-1", p, 10, "new", 2, s2).unwrap(),
            WriteOutcome::Written
        );
        // a delayed worker with an older seq must not overwrite the newer edit
        assert_eq!(
            s.write("fp2-1", p, 10, "old", 1, s1).unwrap(),
            WriteOutcome::Stale
        );
        let got = s.load("fp2-1").unwrap().unwrap();
        assert_eq!((got.payload.as_str(), got.info.range_count), ("new", 2));
        assert_eq!(s.list().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn discard_blocks_late_writes_but_not_a_new_edit() {
        let (dir, s) = store("d");
        let p = Path::new("C:/x/a.mp4");
        let w = next_seq();
        s.write("fp2-1", p, 10, "v1", 1, w).unwrap();
        let late = next_seq(); // issued before the discard, delivered after it
        let d = next_seq();
        assert_eq!(s.discard("fp2-1", p, d).unwrap(), WriteOutcome::Written);
        assert!(s.load("fp2-1").unwrap().is_none());
        assert!(s.list().unwrap().is_empty());
        assert_eq!(
            s.write("fp2-1", p, 10, "late", 1, late).unwrap(),
            WriteOutcome::Stale
        );
        assert!(
            s.load("fp2-1").unwrap().is_none(),
            "discarded edit stays discarded"
        );
        let fresh = next_seq();
        assert_eq!(
            s.write("fp2-1", p, 10, "again", 1, fresh).unwrap(),
            WriteOutcome::Written
        );
        assert_eq!(s.load("fp2-1").unwrap().unwrap().payload, "again");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn migration_to_v4_is_additive_and_keeps_user_data() {
        let dir = std::env::temp_dir().join(format!("mf-projects-test-mig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("lib.db");
        // a database that only knows versions 1..=3, with a favourite in it
        {
            let lib = Library::open_with(&db, &crate::db::MIGRATIONS[..3]).unwrap();
            assert_eq!(lib.schema_version().unwrap(), 3);
            lib.close().unwrap();
            let c = Connection::open(&db).unwrap();
            c.execute(
                "INSERT INTO user_data(identity, favorite, created_ms, updated_ms) VALUES('fp2-keep', 1, 1, 1)",
                [],
            )
            .unwrap();
        }
        let lib = Library::open(&db).unwrap();
        // every later migration runs too (4 adds `edit_projects`, 5 adds tags and collections); the version is the newest one this build knows
        assert_eq!(
            lib.schema_version().unwrap(),
            crate::db::MIGRATIONS.last().map_or(0, |m| m.version)
        );
        lib.close().unwrap();
        let c = Connection::open(&db).unwrap();
        let fav: i64 = c
            .query_row(
                "SELECT favorite FROM user_data WHERE identity = 'fp2-keep'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fav, 1);
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM edit_projects", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_empty_identity_or_payload() {
        let (dir, s) = store("e");
        assert!(
            s.write("", Path::new("C:/a.mp4"), 1, "x", 0, next_seq())
                .is_err()
        );
        assert!(
            s.write("fp2-1", Path::new("C:/a.mp4"), 1, "", 0, next_seq())
                .is_err()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn info(size: u64) -> ProjectInfo {
        ProjectInfo {
            identity: "fp2-1".into(),
            last_path: "C:/x/a.mp4".into(),
            size_bytes: size,
            range_count: 1,
            updated_ms: 0,
            seq: 1,
        }
    }

    fn clip(avail: i64, ident: &str) -> ClipLookup {
        ClipLookup {
            path: "C:/x/a.mp4".into(),
            name: "a.mp4".into(),
            codec: Some("h264".into()),
            availability: avail,
            size_bytes: 10,
            identity: ident.into(),
        }
    }

    #[test]
    fn source_judgement_covers_every_case_and_never_calls_a_drive_problem_a_deletion() {
        let i = info(10);
        assert_eq!(
            judge_source(&i, Some(&clip(1, "fp2-1")), None, FileFacts::Present(10)),
            SourceState::Available
        );
        // moved or renamed: found by identity at its new path
        assert_eq!(
            judge_source(&i, Some(&clip(1, "fp2-1")), None, FileFacts::Missing),
            SourceState::Available
        );
        assert_eq!(
            judge_source(&i, Some(&clip(2, "fp2-1")), None, FileFacts::Missing),
            SourceState::Missing
        );
        assert_eq!(
            judge_source(&i, Some(&clip(3, "fp2-1")), None, FileFacts::Unreachable),
            SourceState::Unavailable
        );
        assert_eq!(
            judge_source(&i, Some(&clip(2, "fp2-1")), None, FileFacts::Unreachable),
            SourceState::Unavailable
        );
        // no clip with the identity
        assert_eq!(
            judge_source(&i, None, None, FileFacts::Unreachable),
            SourceState::Unavailable
        );
        assert_eq!(
            judge_source(&i, None, None, FileFacts::Missing),
            SourceState::Missing
        );
        assert!(matches!(
            judge_source(
                &i,
                None,
                Some(&clip(1, "fp2-other")),
                FileFacts::Present(10)
            ),
            SourceState::Changed(_)
        ));
        assert!(matches!(
            judge_source(&i, None, None, FileFacts::Present(11)),
            SourceState::Changed(_)
        ));
        assert_eq!(
            judge_source(&i, None, None, FileFacts::Present(10)),
            SourceState::UnknownToLibrary
        );
    }
}
