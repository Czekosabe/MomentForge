//! Library storage: SQLite connection management, versioned schema with migrations, folder and clip records.
//!
//! * One **writer** (`Library`) and any number of **readers** (`Reader`, see `query.rs`) on separate connections; the database runs in WAL
//!   mode so readers never block the writer (and vice versa). `busy_timeout` handles short contention; a write that still meets `SQLITE_BUSY`
//!   returns `LibraryError::Busy` to the caller instead of waiting indefinitely.
//! * The database must live on a local drive, outside every library folder and not on a `\\server\share` path (`check_db_location`).
//! * Schema changes only through numbered migrations, each in its own transaction together with the `user_version` bump; a database written by
//!   a newer version is refused (`SchemaTooNew`) instead of being "migrated" backwards.

use crate::paths;
use media_core::model::{MediaMetadata, MetaState};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Everything that can go wrong in the library layer.
#[derive(Debug)]
pub enum LibraryError {
    /// SQLite error.
    Sqlite(rusqlite::Error),
    /// File-system error.
    Io(std::io::Error),
    /// The database is locked by another connection for longer than the busy timeout.
    Busy,
    /// The database was written by a newer schema version.
    SchemaTooNew {
        /// Version found in the file.
        found: i64,
        /// Newest version this build knows.
        supported: i64,
    },
    /// Invalid argument or state (message for the user).
    Invalid(String),
    /// The database location is not acceptable.
    UnsafeLocation(String),
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "database error: {e}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Busy => f.write_str("the library database is busy"),
            Self::SchemaTooNew { found, supported } => write!(
                f,
                "the library database has schema version {found}, this build supports up to {supported}"
            ),
            Self::Invalid(s) => f.write_str(s),
            Self::UnsafeLocation(s) => write!(f, "unsuitable database location: {s}"),
        }
    }
}

impl std::error::Error for LibraryError {}

impl From<rusqlite::Error> for LibraryError {
    fn from(e: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(f, _) = &e
            && matches!(
                f.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
        {
            return Self::Busy;
        }
        Self::Sqlite(e)
    }
}

impl From<std::io::Error> for LibraryError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Result alias.
pub type Result<T> = std::result::Result<T, LibraryError>;

// ---------------------------------------------------------------------------------------------------------------------------------------------
// schema and migrations
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// One numbered schema migration.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    /// Version the database has AFTER this migration.
    pub version: i64,
    /// SQL (multiple statements).
    pub sql: &'static str,
}

/// Version 1: folders, clips, folder membership, audio tracks (container identity), user data (separate from scanner-owned data).
pub const SCHEMA_V1: &str = "
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;

CREATE TABLE folders(
  id INTEGER PRIMARY KEY,
  uid TEXT NOT NULL UNIQUE,
  path TEXT NOT NULL,
  path_key TEXT NOT NULL UNIQUE,
  display_name TEXT NOT NULL,
  recursive INTEGER NOT NULL DEFAULT 1,
  default_game TEXT,
  availability INTEGER NOT NULL DEFAULT 0,
  added_ms INTEGER NOT NULL,
  last_scan_started_ms INTEGER,
  last_scan_finished_ms INTEGER,
  last_scan_result TEXT
);

CREATE TABLE clips(
  id INTEGER PRIMARY KEY,
  uid TEXT NOT NULL UNIQUE,
  path TEXT NOT NULL,
  path_key TEXT NOT NULL UNIQUE,
  file_name TEXT NOT NULL,
  name_key TEXT NOT NULL,
  folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  size_bytes INTEGER NOT NULL,
  created_ms INTEGER,
  modified_ms INTEGER,
  recorded_ms INTEGER,
  sort_date_ms INTEGER NOT NULL,
  duration_ms INTEGER,
  container TEXT,
  video_codec TEXT,
  width INTEGER,
  height INTEGER,
  fps_milli INTEGER,
  audio_tracks INTEGER,
  game TEXT,
  game_source TEXT,
  meta_state INTEGER NOT NULL DEFAULT 0,
  meta_error TEXT,
  meta_notes TEXT,
  availability INTEGER NOT NULL DEFAULT 1,
  seen_gen INTEGER NOT NULL DEFAULT 0,
  first_seen_ms INTEGER NOT NULL,
  last_seen_ms INTEGER NOT NULL
);
CREATE INDEX clips_date ON clips(sort_date_ms, id);
CREATE INDEX clips_size ON clips(size_bytes, id);
CREATE INDEX clips_name ON clips(name_key, id);
CREATE INDEX clips_duration ON clips(duration_ms, id);
CREATE INDEX clips_game ON clips(game, id);
CREATE INDEX clips_folder ON clips(folder_id);

CREATE TABLE clip_folders(
  folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
  PRIMARY KEY(folder_id, clip_id)
) WITHOUT ROWID;
CREATE INDEX clip_folders_clip ON clip_folders(clip_id);

CREATE TABLE audio_tracks(
  clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
  ordinal INTEGER NOT NULL,
  container_track_id INTEGER NOT NULL,
  track_uid INTEGER,
  identity TEXT NOT NULL,
  codec TEXT NOT NULL,
  channels INTEGER,
  sample_rate INTEGER,
  language TEXT,
  name TEXT,
  PRIMARY KEY(clip_id, ordinal)
) WITHOUT ROWID;

CREATE TABLE clip_user(
  clip_id INTEGER PRIMARY KEY REFERENCES clips(id) ON DELETE CASCADE,
  favorite INTEGER NOT NULL DEFAULT 0,
  game_override TEXT,
  note TEXT
);
";

/// Version 2 (Task 010): user data no longer hangs on the scanner-owned clip row. It is keyed by the clip IDENTITY (`identity` module), so removing a
/// folder from the index, an unavailable drive or a re-created row never deletes favourites, the user's game or notes. Rows of version 1 get the
/// placeholder identity `legacy-<uid>` (upgraded to a fingerprint by the first scan that can read the file); every `clip_user` row is copied.
pub const SCHEMA_V2: &str = "
ALTER TABLE clips ADD COLUMN identity TEXT;
UPDATE clips SET identity = 'legacy-' || uid;
CREATE INDEX clips_identity ON clips(identity);

CREATE TABLE user_data(
  identity TEXT PRIMARY KEY,
  favorite INTEGER NOT NULL DEFAULT 0,
  game_override TEXT,
  note TEXT,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL,
  last_path TEXT,
  last_seen_ms INTEGER
) WITHOUT ROWID;

INSERT INTO user_data(identity, favorite, game_override, note, created_ms, updated_ms, last_path, last_seen_ms)
  SELECT c.identity, u.favorite, u.game_override, u.note, c.first_seen_ms, c.last_seen_ms, c.path, c.last_seen_ms
  FROM clip_user u JOIN clips c ON c.id = u.clip_id;
DROP TABLE clip_user;
";

/// Version 3 (Task 017): saved library views (name + a versioned text configuration). A view stores a CONFIGURATION (folders by their stable uid, filters,
/// sort, layout), never copies of clips; deleting or renaming a view cannot touch any recording or user data.
pub const SCHEMA_V3: &str = "
CREATE TABLE saved_views(
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL COLLATE NOCASE UNIQUE,
  config TEXT NOT NULL,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
);
";

/// Version 4 (Task 017-U): descriptions of unfinished edits (autosave). One row per SOURCE IDENTITY (the content fingerprint), never per path text, so
/// moving or renaming a recording keeps its unfinished edit. The payload is the small text of `edit_core::project` (ranges, track settings, view), never
/// media. `seq` orders writes (a late writer with a lower `seq` is refused); `state` 2 is a tombstone left by a deliberate discard, so a delayed write
/// cannot bring a discarded edit back. The table is new: no existing table or row is touched.
pub const SCHEMA_V4: &str = "
CREATE TABLE edit_projects(
  identity TEXT PRIMARY KEY,
  last_path TEXT NOT NULL,
  last_path_key TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  payload TEXT NOT NULL,
  seq INTEGER NOT NULL,
  state INTEGER NOT NULL DEFAULT 0,
  range_count INTEGER NOT NULL DEFAULT 0,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
) WITHOUT ROWID;
";

/// Version 5 (Task 023): tags and manual collections. Both hang on the clip IDENTITY (never on a path or a row id), exactly like favourites and notes in
/// `user_data`, so a rename, a move, a re-added folder or a missing drive keeps them. Assignments carry no foreign key to `clips` on purpose: removing a
/// folder from the index must not remove what the user organised. Deleting a tag or a collection removes only its own membership rows (`ON DELETE
/// CASCADE`), never a clip, a note or an edit. `name_key` is the Unicode case-folded, whitespace-normalised name (see `organize::name_key`): SQLite
/// `NOCASE` folds only ASCII. Smart collections are saved views with a rule (no table of their own); notes live in `user_data.note`.
pub const SCHEMA_V5: &str = "
CREATE TABLE tags(
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  name_key TEXT NOT NULL UNIQUE,
  created_ms INTEGER NOT NULL
);
CREATE TABLE clip_tags(
  identity TEXT NOT NULL,
  tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  added_ms INTEGER NOT NULL,
  PRIMARY KEY(identity, tag_id)
) WITHOUT ROWID;
CREATE INDEX clip_tags_tag ON clip_tags(tag_id, identity);

CREATE TABLE collections(
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  name_key TEXT NOT NULL UNIQUE,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
);
CREATE TABLE collection_clips(
  collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
  identity TEXT NOT NULL,
  added_ms INTEGER NOT NULL,
  PRIMARY KEY(collection_id, identity)
) WITHOUT ROWID;
CREATE INDEX collection_clips_identity ON collection_clips(identity, collection_id);
";

/// The migrations of this build, in order.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: SCHEMA_V1,
    },
    Migration {
        version: 2,
        sql: SCHEMA_V2,
    },
    Migration {
        version: 3,
        sql: SCHEMA_V3,
    },
    Migration {
        version: 4,
        sql: SCHEMA_V4,
    },
    Migration {
        version: 5,
        sql: SCHEMA_V5,
    },
];

/// Applies every migration newer than the database's `user_version`, each in its own transaction (the version is bumped inside it, so a
/// failure leaves the previous version and data intact).
///
/// # Errors
/// `SchemaTooNew` when the file is newer than the last migration; SQLite errors.
pub fn migrate(conn: &mut Connection, migrations: &[Migration]) -> Result<i64> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let latest = migrations.last().map_or(0, |m| m.version);
    if current > latest {
        return Err(LibraryError::SchemaTooNew {
            found: current,
            supported: latest,
        });
    }
    for m in migrations.iter().filter(|m| m.version > current) {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(m.sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", m.version))?;
        tx.commit()?;
    }
    Ok(latest)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// location checks
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// Refuses database locations that break WAL or the "never in the recordings folder" rule.
///
/// # Errors
/// `UnsafeLocation` for network (`\\server\share`) paths, in-memory/odd names are not accepted either.
pub fn check_db_location(db: &Path) -> Result<()> {
    if paths::is_unc(db) {
        return Err(LibraryError::UnsafeLocation(
            "a network share (\\\\server\\share) cannot host a WAL database".into(),
        ));
    }
    if db.as_os_str().is_empty() {
        return Err(LibraryError::UnsafeLocation("empty path".into()));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// records
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// Availability of a library folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderState {
    /// Never scanned.
    Unknown,
    /// Reachable at the last scan.
    Available,
    /// Not reachable at the last scan (unplugged drive, deleted, no access). Its clips are kept.
    Unavailable,
}

impl FolderState {
    fn from_i64(v: i64) -> Self {
        match v {
            1 => Self::Available,
            2 => Self::Unavailable,
            _ => Self::Unknown,
        }
    }
    /// Short label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "not scanned",
            Self::Available => "available",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Availability of a clip file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipState {
    /// Seen at the last scan of its folder.
    Available,
    /// The file is not there although its folder is reachable (moved/deleted outside the app). The record is kept.
    Missing,
    /// The file's folder is unreachable (or the file cannot be examined): unknown, NOT deleted.
    Unavailable,
}

impl ClipState {
    /// Database value.
    #[must_use]
    pub fn as_i64(self) -> i64 {
        match self {
            Self::Available => 1,
            Self::Missing => 2,
            Self::Unavailable => 3,
        }
    }
    /// Inverse (unknown values read as `Unavailable`).
    #[must_use]
    pub fn from_i64(v: i64) -> Self {
        match v {
            1 => Self::Available,
            2 => Self::Missing,
            _ => Self::Unavailable,
        }
    }
    /// Short label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Missing => "missing",
            Self::Unavailable => "unavailable",
        }
    }
}

/// A library folder.
#[derive(Debug, Clone)]
pub struct FolderInfo {
    /// Row id.
    pub id: i64,
    /// Stable identifier (survives renames of the display name; never reused).
    pub uid: String,
    /// Canonical path as chosen by the user.
    pub path: String,
    /// Name shown in the UI.
    pub display_name: String,
    /// Scan sub-folders.
    pub recursive: bool,
    /// Game assigned by the user to every clip of the folder that has no game of its own.
    pub default_game: Option<String>,
    /// Availability at the last scan.
    pub state: FolderState,
    /// Clips that belong to the folder.
    pub clip_count: i64,
    /// End of the last scan (Unix ms).
    pub last_scan_finished_ms: Option<i64>,
    /// Outcome text of the last scan.
    pub last_scan_result: Option<String>,
}

static UID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// A new 128-bit random identifier as 32 hex digits (per-process random hasher keys + time + counter; an id, not a secret).
#[must_use]
pub fn new_uid() -> String {
    let h = |salt: u64| {
        let mut x = RandomState::new().build_hasher();
        x.write_u64(salt);
        x.write_i64(paths::now_ms());
        x.write_u64(UID_COUNTER.fetch_add(1, Ordering::Relaxed));
        x.finish()
    };
    format!("{:016x}{:016x}", h(1), h(2))
}

/// Normalised game name: trimmed, empty → `None`.
#[must_use]
pub fn clean_game(g: Option<&str>) -> Option<String> {
    g.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// the writer
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// The library (writer connection).
#[derive(Debug)]
pub struct Library {
    pub(crate) conn: Connection,
    db_path: PathBuf,
}

/// Pragmas shared by all connections.
fn base_pragmas(conn: &Connection) -> Result<()> {
    conn.busy_timeout(Duration::from_millis(5000))?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA wal_autocheckpoint = 1000;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -8192;",
    )?;
    Ok(())
}

/// Name of the snapshot taken before migrating a database that has schema version `from`.
fn backup_path_for(db: &Path, from: i64) -> PathBuf {
    let mut name = db.file_name().map_or_else(
        || std::ffi::OsString::from("library.db"),
        std::ffi::OsStr::to_os_string,
    );
    name.push(format!(".bak-v{from}-{}", paths::now_ms()));
    db.with_file_name(name)
}

impl Library {
    /// Writes a consistent snapshot of the database (including committed transactions still in the WAL) to `dest`, which must not exist.
    ///
    /// # Errors
    /// `Invalid` when `dest` exists; SQLite errors.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if dest.exists() {
            return Err(LibraryError::Invalid(
                "the backup file already exists; refusing to overwrite it".into(),
            ));
        }
        self.conn
            .execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()])?;
        Ok(())
    }

    /// Opens (creating if needed) the database at `db_path` and migrates it to the newest schema.
    ///
    /// # Errors
    /// Location, I/O, SQLite and schema-version errors.
    pub fn open(db_path: &Path) -> Result<Self> {
        Self::open_with(db_path, MIGRATIONS)
    }

    /// Like `open` with an explicit migration list (tests).
    ///
    /// # Errors
    /// See `open`.
    pub fn open_with(db_path: &Path, migrations: &[Migration]) -> Result<Self> {
        check_db_location(db_path)?;
        if let Some(dir) = db_path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let mut conn = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        base_pragmas(&conn)?;
        // an existing database about to be migrated is first saved as a consistent snapshot (VACUUM INTO reads through the WAL, so
        // unwritten transactions are included; copying the .db file alone would not)
        let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let latest = migrations.last().map_or(0, |m| m.version);
        if current > 0 && current < latest {
            let backup = backup_path_for(db_path, current);
            conn.execute("VACUUM INTO ?1", [backup.to_string_lossy().as_ref()])?;
        }
        migrate(&mut conn, migrations)?;
        Ok(Self {
            conn,
            db_path: db_path.to_path_buf(),
        })
    }

    /// Path of the database file.
    #[must_use]
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Schema version of the open database.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    /// Runs SQLite's integrity checks; returns `Ok(())` when everything is consistent, otherwise the first problem as text.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn integrity_check(&self) -> Result<std::result::Result<(), String>> {
        let ic: String = self
            .conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if ic != "ok" {
            return Ok(Err(format!("integrity_check: {ic}")));
        }
        let fk: Option<String> = self
            .conn
            .query_row("PRAGMA foreign_key_check", [], |r| r.get::<_, String>(0))
            .optional()?;
        if let Some(t) = fk {
            return Ok(Err(format!("foreign_key_check: violation in table {t}")));
        }
        Ok(Ok(()))
    }

    /// Checkpoints the WAL (`TRUNCATE` when `full`, otherwise `PASSIVE`, which never waits for readers).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn checkpoint(&self, full: bool) -> Result<()> {
        let mode = if full { "TRUNCATE" } else { "PASSIVE" };
        self.conn
            .query_row(&format!("PRAGMA wal_checkpoint({mode})"), [], |_| Ok(()))?;
        Ok(())
    }

    /// Closes the database, truncating the WAL.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn close(self) -> Result<()> {
        let _ = self.checkpoint(true);
        self.conn.close().map_err(|(_, e)| LibraryError::from(e))
    }

    pub(crate) fn immediate_tx(&mut self) -> Result<Transaction<'_>> {
        Ok(self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    // ---- folders ---------------------------------------------------------------------------------------------------------------------------

    /// Adds a folder chosen by the user. Nothing is scanned yet; the folder is not read except for the existence check.
    ///
    /// # Errors
    /// `Invalid` when the path is not a directory, already registered (also through a different spelling) or contains the database.
    pub fn add_folder(
        &mut self,
        path: &Path,
        recursive: bool,
        display_name: Option<&str>,
    ) -> Result<FolderInfo> {
        let canon = paths::canonical_folder(path).map_err(|e| {
            LibraryError::Invalid(format!("cannot use the folder '{}': {e}", path.display()))
        })?;
        if !std::fs::metadata(&canon)?.is_dir() {
            return Err(LibraryError::Invalid(format!(
                "'{}' is not a folder",
                canon.display()
            )));
        }
        let text = canon.to_string_lossy().to_string();
        if canon.to_str().is_none() {
            return Err(LibraryError::Invalid(
                "the folder path is not valid Unicode".into(),
            ));
        }
        let key = paths::path_key(&text);
        // the database (and its thumbnails) must never live inside a library folder
        if let Ok(dbc) = paths::canonical_folder(&self.db_path)
            && paths::is_under(&paths::path_key(&dbc.to_string_lossy()), &key)
        {
            return Err(LibraryError::Invalid(
                "the library database lies inside this folder; choose a different folder".into(),
            ));
        }
        let name = display_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| canon.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| text.clone());
        let exists: Option<i64> = self
            .conn
            .query_row("SELECT id FROM folders WHERE path_key = ?1", [&key], |r| {
                r.get(0)
            })
            .optional()?;
        if exists.is_some() {
            return Err(LibraryError::Invalid(
                "this folder is already in the library".into(),
            ));
        }
        self.conn.execute(
            "INSERT INTO folders(uid, path, path_key, display_name, recursive, availability, added_ms) VALUES(?1,?2,?3,?4,?5,1,?6)",
            params![new_uid(), text, key, name, i64::from(recursive), paths::now_ms()],
        )?;
        let id = self.conn.last_insert_rowid();
        self.folder(id)?
            .ok_or_else(|| LibraryError::Invalid("folder vanished after insert".into()))
    }

    /// Removes a folder **from the library** (its files are never touched). Clips that belong to no other folder lose their index record;
    /// clips shared with an overlapping folder stay and are re-attached to it.
    ///
    /// # Errors
    /// SQLite errors; `Invalid` for an unknown id.
    pub fn remove_folder(&mut self, id: i64) -> Result<u64> {
        let tx = self.immediate_tx()?;
        let known: Option<i64> = tx
            .query_row("SELECT id FROM folders WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        if known.is_none() {
            return Err(LibraryError::Invalid("unknown folder".into()));
        }
        // re-attach clips whose primary folder is the removed one but that also belong to another folder
        tx.execute(
            "UPDATE clips SET folder_id = (SELECT MIN(m.folder_id) FROM clip_folders m WHERE m.clip_id = clips.id AND m.folder_id <> ?1)
             WHERE folder_id = ?1 AND EXISTS (SELECT 1 FROM clip_folders m WHERE m.clip_id = clips.id AND m.folder_id <> ?1)",
            [id],
        )?;
        let removed = tx.execute(
            "DELETE FROM clips WHERE folder_id = ?1 AND NOT EXISTS (SELECT 1 FROM clip_folders m WHERE m.clip_id = clips.id AND m.folder_id <> ?1)",
            [id],
        )? as u64;
        tx.execute("DELETE FROM clip_folders WHERE folder_id = ?1", [id])?;
        tx.execute("DELETE FROM folders WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(removed)
    }

    /// One folder.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn folder(&self, id: i64) -> Result<Option<FolderInfo>> {
        Ok(self.list_folders()?.into_iter().find(|f| f.id == id))
    }

    /// All folders with their clip counts.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn list_folders(&self) -> Result<Vec<FolderInfo>> {
        list_folders(&self.conn)
    }

    /// Sets the display name.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn rename_folder(&mut self, id: i64, name: &str) -> Result<()> {
        let n = name.trim();
        if n.is_empty() {
            return Err(LibraryError::Invalid("the name cannot be empty".into()));
        }
        self.conn.execute(
            "UPDATE folders SET display_name = ?2 WHERE id = ?1",
            params![id, n],
        )?;
        Ok(())
    }

    /// Changes whether sub-folders are scanned (applied at the next scan).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn set_folder_recursive(&mut self, id: i64, recursive: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE folders SET recursive = ?2 WHERE id = ?1",
            params![id, i64::from(recursive)],
        )?;
        Ok(())
    }

    /// Sets (or clears) the game of the folder. Applies to its clips that have no game assigned by the user.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn set_folder_default_game(&mut self, id: i64, game: Option<&str>) -> Result<u64> {
        let g = clean_game(game);
        let tx = self.immediate_tx()?;
        tx.execute(
            "UPDATE folders SET default_game = ?2 WHERE id = ?1",
            params![id, g],
        )?;
        let n = tx.execute(
            "UPDATE clips SET game = ?2, game_source = CASE WHEN ?2 IS NULL THEN NULL ELSE 'folder' END
             WHERE folder_id = ?1 AND (game_source IS NULL OR game_source = 'folder')",
            params![id, g],
        )? as u64;
        tx.commit()?;
        Ok(n)
    }

    // ---- clips: user-owned data ------------------------------------------------------------------------------------------------------------

    /// Assigns (or clears) the game of clips by the user. Clearing falls back to the folder's game, if any.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn set_clip_game(&mut self, clip_ids: &[i64], game: Option<&str>) -> Result<()> {
        let g = clean_game(game);
        let tx = self.immediate_tx()?;
        for id in clip_ids {
            tx.execute(
                "INSERT INTO user_data(identity, game_override, created_ms, updated_ms, last_path, last_seen_ms)
                 SELECT identity, ?2, ?3, ?3, path, last_seen_ms FROM clips WHERE id = ?1 AND identity IS NOT NULL
                 ON CONFLICT(identity) DO UPDATE SET game_override = excluded.game_override, updated_ms = excluded.updated_ms",
                params![id, g, paths::now_ms()],
            )?;
            tx.execute(
                "DELETE FROM user_data WHERE favorite = 0 AND game_override IS NULL AND note IS NULL
                   AND identity = (SELECT identity FROM clips WHERE id = ?1)",
                [id],
            )?;
            if g.is_some() {
                tx.execute(
                    "UPDATE clips SET game = ?2, game_source = 'user' WHERE id = ?1",
                    params![id, g],
                )?;
            } else {
                tx.execute(
                    "UPDATE clips SET game = (SELECT default_game FROM folders WHERE id = clips.folder_id),
                       game_source = CASE WHEN (SELECT default_game FROM folders WHERE id = clips.folder_id) IS NULL THEN NULL ELSE 'folder' END
                     WHERE id = ?1",
                    [id],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Marks or unmarks a favourite.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn set_favorite(&mut self, clip_id: i64, favorite: bool) -> Result<()> {
        let tx = self.immediate_tx()?;
        tx.execute(
            "INSERT INTO user_data(identity, favorite, created_ms, updated_ms, last_path, last_seen_ms)
             SELECT identity, ?2, ?3, ?3, path, last_seen_ms FROM clips WHERE id = ?1 AND identity IS NOT NULL
             ON CONFLICT(identity) DO UPDATE SET favorite = excluded.favorite, updated_ms = excluded.updated_ms",
            params![clip_id, i64::from(favorite), paths::now_ms()],
        )?;
        tx.execute(
            "DELETE FROM user_data WHERE favorite = 0 AND game_override IS NULL AND note IS NULL
               AND identity = (SELECT identity FROM clips WHERE id = ?1)",
            [clip_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Number of user-data records (favourites, game, notes) that no clip row currently carries: the folder was removed from the index, the
    /// drive is missing or the file is gone. They are kept; only `purge_orphaned_user_data` ever deletes them.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn orphaned_user_data_count(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM user_data u WHERE NOT EXISTS (SELECT 1 FROM clips c WHERE c.identity = u.identity)",
            [],
            |r| r.get(0),
        )?)
    }

    /// Permanently deletes the orphaned user-data records. An explicit, separate operation: nothing calls it automatically.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn purge_orphaned_user_data(&mut self) -> Result<u64> {
        Ok(self.conn.execute(
            "DELETE FROM user_data WHERE NOT EXISTS (SELECT 1 FROM clips c WHERE c.identity = user_data.identity)",
            [],
        )? as u64)
    }

    /// Total number of clips.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn clip_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM clips", [], |r| r.get(0))?)
    }
}

pub(crate) fn list_folders(conn: &Connection) -> Result<Vec<FolderInfo>> {
    let mut st = conn.prepare(
        "SELECT f.id, f.uid, f.path, f.display_name, f.recursive, f.default_game, f.availability,
                (SELECT COUNT(*) FROM clip_folders m WHERE m.folder_id = f.id), f.last_scan_finished_ms, f.last_scan_result
         FROM folders f ORDER BY f.display_name COLLATE NOCASE, f.id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(FolderInfo {
            id: r.get(0)?,
            uid: r.get(1)?,
            path: r.get(2)?,
            display_name: r.get(3)?,
            recursive: r.get::<_, i64>(4)? != 0,
            default_game: r.get(5)?,
            state: FolderState::from_i64(r.get(6)?),
            clip_count: r.get(7)?,
            last_scan_finished_ms: r.get(8)?,
            last_scan_result: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// Fields of one clip row written by the scanner.
#[derive(Debug, Clone)]
pub struct ClipWrite<'a> {
    /// Path as text.
    pub path: &'a str,
    /// Identity key of the path.
    pub key: &'a str,
    /// File name.
    pub file_name: &'a str,
    /// Size in bytes.
    pub size: i64,
    /// File-system creation date.
    pub created_ms: Option<i64>,
    /// File-system modification date.
    pub modified_ms: Option<i64>,
    /// Metadata from the probe, if it succeeded.
    pub meta: Option<&'a MediaMetadata>,
    /// State to record.
    pub state: MetaState,
    /// Error / note text.
    pub error: Option<&'a str>,
    /// Scan generation.
    pub gen_no: i64,
    /// Folder being scanned.
    pub folder_id: i64,
    /// Game from the folder default, if any.
    pub folder_game: Option<&'a str>,
    /// Clip identity (see the `identity` module).
    pub identity: &'a str,
    /// The Task 010 fingerprint (`fp1-...`) of the same file, to recognise rows and user data written before the fingerprint was extended.
    pub prior_identity: Option<&'a str>,
    /// The scanner established that the file is the same one the record described (size and date unchanged since the record was written).
    /// Only then may user data of a placeholder identity (`legacy-…`) move to the fingerprint.
    pub same_file: bool,
}

/// Statements used while writing clips, prepared once per transaction (the `cache` feature of rusqlite is not enabled: it would add a crate).
pub(crate) struct ClipStmts<'t> {
    upsert: rusqlite::Statement<'t>,
    del_audio: rusqlite::Statement<'t>,
    ins_audio: rusqlite::Statement<'t>,
    touch: rusqlite::Statement<'t>,
    member: rusqlite::Statement<'t>,
    primary: rusqlite::Statement<'t>,
    prev_identity: rusqlite::Statement<'t>,
    reset_game: rusqlite::Statement<'t>,
    apply_user: rusqlite::Statement<'t>,
    touch_user: rusqlite::Statement<'t>,
    rekey_user: rusqlite::Statement<'t>,
    rekey_user_at_path: rusqlite::Statement<'t>,
    /// Task 023: tags and collection memberships follow the clip to its fingerprint exactly when its user data does (same proof of "same file";
    /// tags are new in schema 5, so the pre-Task-011 `fp1` re-add-at-path case has nothing to move).
    rekey_tags: rusqlite::Statement<'t>,
    rekey_collections: rusqlite::Statement<'t>,
    // L-166(a): what could not move because the target identity already holds the same tag / membership is a DUPLICATE of it (the old identity is provably
    // the same file here): the earlier `added_ms` is kept on the target, then the duplicate is removed, all inside the scan transaction
    merge_tags_ms: rusqlite::Statement<'t>,
    merge_tags_del: rusqlite::Statement<'t>,
    merge_colls_ms: rusqlite::Statement<'t>,
    merge_colls_del: rusqlite::Statement<'t>,
}

impl<'t> ClipStmts<'t> {
    pub(crate) fn new(tx: &'t Transaction<'t>) -> Result<Self> {
        Ok(Self {
            upsert: tx.prepare(
                "INSERT INTO clips(uid, path, path_key, file_name, name_key, folder_id, size_bytes, created_ms, modified_ms, recorded_ms, sort_date_ms,
                   duration_ms, container, video_codec, width, height, fps_milli, audio_tracks, game, game_source, meta_state, meta_error, meta_notes,
                   availability, seen_gen, first_seen_ms, last_seen_ms, identity)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,1,?24,?25,?25,?26)
                 ON CONFLICT(path_key) DO UPDATE SET path = excluded.path, file_name = excluded.file_name, name_key = excluded.name_key,
                   size_bytes = excluded.size_bytes, created_ms = excluded.created_ms, modified_ms = excluded.modified_ms,
                   recorded_ms = excluded.recorded_ms, sort_date_ms = excluded.sort_date_ms, duration_ms = excluded.duration_ms,
                   container = excluded.container, video_codec = excluded.video_codec, width = excluded.width, height = excluded.height,
                   fps_milli = excluded.fps_milli, audio_tracks = excluded.audio_tracks, meta_state = excluded.meta_state,
                   meta_error = excluded.meta_error, meta_notes = excluded.meta_notes, availability = 1, seen_gen = excluded.seen_gen,
                   last_seen_ms = excluded.last_seen_ms, identity = excluded.identity
                 RETURNING id",
            )?,
            del_audio: tx.prepare("DELETE FROM audio_tracks WHERE clip_id = ?1")?,
            ins_audio: tx.prepare(
                "INSERT INTO audio_tracks(clip_id, ordinal, container_track_id, track_uid, identity, codec, channels, sample_rate, language, name)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            )?,
            touch: tx.prepare("UPDATE clips SET seen_gen = ?2, last_seen_ms = ?3, availability = 1 WHERE id = ?1")?,
            member: tx.prepare("INSERT OR IGNORE INTO clip_folders(folder_id, clip_id) VALUES(?1, ?2)")?,
            primary: tx.prepare("SELECT folder_id, game_source FROM clips WHERE id = ?1")?,
            prev_identity: tx.prepare("SELECT identity FROM clips WHERE path_key = ?1")?,
            // the file under this path is a different clip now: the previous user's game must not follow it
            reset_game: tx.prepare(
                "UPDATE clips SET game = (SELECT default_game FROM folders WHERE id = clips.folder_id),
                   game_source = CASE WHEN (SELECT default_game FROM folders WHERE id = clips.folder_id) IS NULL THEN NULL ELSE 'folder' END
                 WHERE id = ?1",
            )?,
            apply_user: tx.prepare(
                "UPDATE clips SET game = (SELECT game_override FROM user_data u WHERE u.identity = clips.identity), game_source = 'user'
                 WHERE id = ?1 AND (SELECT game_override FROM user_data u WHERE u.identity = clips.identity) IS NOT NULL",
            )?,
            touch_user: tx.prepare(
                "UPDATE user_data SET last_path = ?2, last_seen_ms = ?3 WHERE identity = ?1",
            )?,
            // OR IGNORE: when the fingerprint already owns user data (another copy of the file) nothing is merged or overwritten
            rekey_user: tx.prepare("UPDATE OR IGNORE user_data SET identity = ?2 WHERE identity = ?1")?,
            // user data of an old fingerprint whose clip row is gone: only when it was last seen at exactly this path
            rekey_user_at_path: tx.prepare(
                "UPDATE OR IGNORE user_data SET identity = ?2 WHERE identity = ?1 AND last_path = ?3",
            )?,
            rekey_tags: tx.prepare("UPDATE OR IGNORE clip_tags SET identity = ?2 WHERE identity = ?1")?,
            rekey_collections: tx
                .prepare("UPDATE OR IGNORE collection_clips SET identity = ?2 WHERE identity = ?1")?,
            merge_tags_ms: tx.prepare(
                "UPDATE clip_tags SET added_ms = MIN(added_ms, (SELECT o.added_ms FROM clip_tags o WHERE o.identity = ?1 AND o.tag_id = clip_tags.tag_id))
                 WHERE identity = ?2 AND tag_id IN (SELECT tag_id FROM clip_tags WHERE identity = ?1)",
            )?,
            merge_tags_del: tx.prepare(
                "DELETE FROM clip_tags WHERE identity = ?1 AND tag_id IN (SELECT tag_id FROM clip_tags WHERE identity = ?2)",
            )?,
            merge_colls_ms: tx.prepare(
                "UPDATE collection_clips SET added_ms = MIN(added_ms, (SELECT o.added_ms FROM collection_clips o WHERE o.identity = ?1 AND o.collection_id = collection_clips.collection_id))
                 WHERE identity = ?2 AND collection_id IN (SELECT collection_id FROM collection_clips WHERE identity = ?1)",
            )?,
            merge_colls_del: tx.prepare(
                "DELETE FROM collection_clips WHERE identity = ?1 AND collection_id IN (SELECT collection_id FROM collection_clips WHERE identity = ?2)",
            )?,
        })
    }

    /// Marks an unchanged clip as seen.
    pub(crate) fn touch(&mut self, id: i64, gen_no: i64) -> Result<()> {
        self.touch.execute(params![id, gen_no, paths::now_ms()])?;
        Ok(())
    }

    /// Adds the membership; returns the clip's current primary folder and the source of its game.
    pub(crate) fn membership(
        &mut self,
        folder_id: i64,
        clip_id: i64,
    ) -> Result<(i64, Option<String>)> {
        self.member.execute(params![folder_id, clip_id])?;
        Ok(self
            .primary
            .query_row([clip_id], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// Inserts or updates one clip and its audio tracks (scanner-owned columns only; user data and the user's game stay untouched).
    /// Returns the clip id.
    pub(crate) fn upsert(&mut self, w: &ClipWrite<'_>) -> Result<i64> {
        let now = paths::now_ms();
        let m = w.meta;
        let recorded = m.and_then(|m| m.recorded_ms);
        let sort_date = recorded.or(w.modified_ms).or(w.created_ms).unwrap_or(0);
        let v = m.and_then(|m| m.video.as_ref());
        let notes = m.map(|m| m.notes.join("; ")).filter(|s| !s.is_empty());
        let previous: Option<Option<String>> = self
            .prev_identity
            .query_row([w.key], |r| r.get(0))
            .optional()?;
        let id: i64 = self.upsert.query_row(
            params![
                new_uid(),
                w.path,
                w.key,
                w.file_name,
                w.file_name.to_lowercase(),
                w.folder_id,
                w.size,
                w.created_ms,
                w.modified_ms,
                recorded,
                sort_date,
                m.and_then(|m| m.duration_ms)
                    .and_then(|d| i64::try_from(d).ok()),
                m.map(|m| m.container.as_str()),
                v.map(|v| v.codec.as_str()),
                v.and_then(|v| v.width),
                v.and_then(|v| v.height),
                v.and_then(|v| v.fps_nominal_milli),
                m.map(|m| i64::try_from(m.audio.len()).unwrap_or(i64::MAX)),
                w.folder_game,
                w.folder_game.map(|_| "folder"),
                w.state.as_i64(),
                w.error,
                notes,
                w.gen_no,
                now,
                w.identity
            ],
            |r| r.get(0),
        )?;
        // user data of a placeholder identity follows the clip to its fingerprint, but only when it is provably the same file: a legacy row whose
        // size and date did not change, a file that was still being written at this very path, or a weak identity that describes exactly this state
        if let Some(Some(prev)) = &previous
            && prev != w.identity
            && !crate::identity::needs_upgrade(w.identity)
            && ((prev.starts_with("legacy-") && w.same_file)
                || (w.same_file && w.prior_identity == Some(prev.as_str()))
                || *prev == crate::identity::wip(w.key)
                || *prev == crate::identity::weak(w.key, w.size, w.modified_ms))
        {
            self.rekey_tags.execute(params![prev, w.identity])?;
            self.rekey_collections.execute(params![prev, w.identity])?;
            // what stayed under the old identity is an exact duplicate of what the new identity already has: merge it (earlier `added_ms` wins),
            // never leave an invisible orphan (L-166a); `user_data` (note, game) is NOT merged: two different values are never decided here
            self.merge_tags_ms.execute(params![prev, w.identity])?;
            self.merge_tags_del.execute(params![prev, w.identity])?;
            self.merge_colls_ms.execute(params![prev, w.identity])?;
            self.merge_colls_del.execute(params![prev, w.identity])?;
            self.rekey_user.execute(params![prev, w.identity])?;
        }
        // a file that is new to the library (folder re-added) but whose pre-Task-011 fingerprint still owns user data at this very path
        if previous.is_none()
            && !crate::identity::needs_upgrade(w.identity)
            && let Some(old) = w.prior_identity
        {
            self.rekey_user_at_path
                .execute(params![old, w.identity, w.path])?;
        }
        // a different film under a known path loses the previous owner's game; user data of the NEW identity (re-added folder, moved file)
        // is applied to the row
        if let Some(prev) = &previous
            && prev.as_deref().is_some_and(|p| p != w.identity)
        {
            self.reset_game.execute([id])?;
        }
        self.apply_user.execute([id])?;
        self.touch_user.execute(params![w.identity, w.path, now])?;
        self.del_audio.execute([id])?;
        if let Some(m) = m {
            for a in &m.audio {
                self.ins_audio.execute(params![
                    id,
                    a.ordinal,
                    i64::try_from(a.container_track_id).unwrap_or(0),
                    a.track_uid.and_then(|u| i64::try_from(u).ok()),
                    a.identity.as_str(),
                    a.codec,
                    a.channels,
                    a.sample_rate,
                    a.language,
                    a.name
                ])?;
            }
        }
        Ok(id)
    }
}
