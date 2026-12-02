//! Read side: sorting, filtering, searching and paging of clips. Uses its own connection (`Reader`), so it never waits for the scanner (WAL).
//!
//! The UI never gets "all clips": it asks for a count and for pages of at most a few hundred rows. Ordering is total and stable — every sort key
//! is followed by the row id in the same direction, so equal values keep a deterministic order and paging never repeats or skips a row.

use crate::db::{ClipState, FolderInfo, LibraryError, Result, check_db_location, list_folders};
use media_core::model::MetaState;
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, params_from_iter};
use std::path::Path;
use std::time::Duration;

/// Sort key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// Recording date when the file states one, otherwise the file's modification date.
    Date,
    /// File size.
    Size,
    /// File name (case-insensitive).
    Name,
    /// Duration (unknown durations sort as the smallest values).
    Duration,
}

impl SortKey {
    fn column(self) -> &'static str {
        match self {
            Self::Date => "c.sort_date_ms",
            Self::Size => "c.size_bytes",
            Self::Name => "c.name_key",
            Self::Duration => "c.duration_ms",
        }
    }
    /// Label for the UI.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Date => "Date",
            Self::Size => "Size",
            Self::Name => "Name",
            Self::Duration => "Length",
        }
    }
}

/// Game filter.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GameFilter {
    /// Every clip.
    #[default]
    Any,
    /// Clips without any game information (its own category).
    NoGame,
    /// Clips of one game.
    Named(String),
}

/// A complete description of what the list shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipQuery {
    /// Sort key.
    pub sort: SortKey,
    /// Descending order.
    pub descending: bool,
    /// Only clips that belong to this folder (including through overlapping folders).
    pub folder_id: Option<i64>,
    /// Game filter.
    pub game: GameFilter,
    /// Minimum size in bytes.
    pub min_size: Option<i64>,
    /// Maximum size in bytes.
    pub max_size: Option<i64>,
    /// Earliest date (Unix ms, inclusive).
    pub date_from_ms: Option<i64>,
    /// Latest date (Unix ms, inclusive).
    pub date_to_ms: Option<i64>,
    /// Substring of the file name (case-insensitive).
    pub search: String,
    /// Hide clips that are missing or unavailable.
    pub only_available: bool,
}

impl Default for ClipQuery {
    fn default() -> Self {
        Self {
            sort: SortKey::Date,
            descending: true,
            folder_id: None,
            game: GameFilter::Any,
            min_size: None,
            max_size: None,
            date_from_ms: None,
            date_to_ms: None,
            search: String::new(),
            only_available: false,
        }
    }
}

fn like_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            o.push('\\');
        }
        o.push(ch);
    }
    o
}

impl ClipQuery {
    fn where_clause(&self) -> (String, Vec<Value>) {
        let mut w: Vec<String> = Vec::new();
        let mut p: Vec<Value> = Vec::new();
        if let Some(f) = self.folder_id {
            w.push("c.id IN (SELECT clip_id FROM clip_folders WHERE folder_id = ?)".into());
            p.push(Value::Integer(f));
        }
        match &self.game {
            GameFilter::Any => {}
            GameFilter::NoGame => w.push("c.game IS NULL".into()),
            GameFilter::Named(g) => {
                w.push("c.game = ?".into());
                p.push(Value::Text(g.clone()));
            }
        }
        if let Some(v) = self.min_size {
            w.push("c.size_bytes >= ?".into());
            p.push(Value::Integer(v));
        }
        if let Some(v) = self.max_size {
            w.push("c.size_bytes <= ?".into());
            p.push(Value::Integer(v));
        }
        if let Some(v) = self.date_from_ms {
            w.push("c.sort_date_ms >= ?".into());
            p.push(Value::Integer(v));
        }
        if let Some(v) = self.date_to_ms {
            w.push("c.sort_date_ms <= ?".into());
            p.push(Value::Integer(v));
        }
        let s = self.search.trim();
        if !s.is_empty() {
            w.push("c.name_key LIKE ? ESCAPE '\\'".into());
            p.push(Value::Text(format!("%{}%", like_escape(&s.to_lowercase()))));
        }
        if self.only_available {
            w.push("c.availability = 1".into());
        }
        if w.is_empty() {
            (String::new(), p)
        } else {
            (format!(" WHERE {}", w.join(" AND ")), p)
        }
    }

    fn order_clause(&self) -> String {
        let dir = if self.descending { "DESC" } else { "ASC" };
        format!(" ORDER BY {} {dir}, c.id {dir}", self.sort.column())
    }
}

/// One row as the UI needs it.
#[derive(Debug, Clone)]
pub struct ClipRow {
    /// Row id.
    pub id: i64,
    /// Stable identifier (thumbnail cache key part).
    pub uid: String,
    /// Full path.
    pub path: String,
    /// File name.
    pub file_name: String,
    /// Primary folder id.
    pub folder_id: i64,
    /// Size in bytes.
    pub size_bytes: i64,
    /// File-system creation date.
    pub created_ms: Option<i64>,
    /// File-system modification date.
    pub modified_ms: Option<i64>,
    /// Recording date written by the recorder.
    pub recorded_ms: Option<i64>,
    /// Date used for sorting.
    pub sort_date_ms: i64,
    /// Duration.
    pub duration_ms: Option<i64>,
    /// Container (`mp4`, `matroska`, `webm`).
    pub container: Option<String>,
    /// Video codec (normalised).
    pub video_codec: Option<String>,
    /// Width.
    pub width: Option<i64>,
    /// Height.
    pub height: Option<i64>,
    /// Nominal frame rate × 1000.
    pub fps_milli: Option<i64>,
    /// Number of audio tracks.
    pub audio_tracks: Option<i64>,
    /// Game, if known.
    pub game: Option<String>,
    /// Completeness of the metadata.
    pub meta_state: MetaState,
    /// Error text of the last probe.
    pub meta_error: Option<String>,
    /// Availability.
    pub state: ClipState,
    /// Favourite.
    pub favorite: bool,
}

const ROW_COLUMNS: &str = "c.id, c.uid, c.path, c.file_name, c.folder_id, c.size_bytes, c.created_ms, c.modified_ms, c.recorded_ms, c.sort_date_ms,
    c.duration_ms, c.container, c.video_codec, c.width, c.height, c.fps_milli, c.audio_tracks, c.game, c.meta_state, c.meta_error,
    c.availability, COALESCE(u.favorite, 0)";

fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ClipRow> {
    Ok(ClipRow {
        id: r.get(0)?,
        uid: r.get(1)?,
        path: r.get(2)?,
        file_name: r.get(3)?,
        folder_id: r.get(4)?,
        size_bytes: r.get(5)?,
        created_ms: r.get(6)?,
        modified_ms: r.get(7)?,
        recorded_ms: r.get(8)?,
        sort_date_ms: r.get(9)?,
        duration_ms: r.get(10)?,
        container: r.get(11)?,
        video_codec: r.get(12)?,
        width: r.get(13)?,
        height: r.get(14)?,
        fps_milli: r.get(15)?,
        audio_tracks: r.get(16)?,
        game: r.get(17)?,
        meta_state: MetaState::from_i64(r.get(18)?),
        meta_error: r.get(19)?,
        state: ClipState::from_i64(r.get(20)?),
        favorite: r.get::<_, i64>(21)? != 0,
    })
}

/// Distinct games with their clip counts (`None` = clips without game information).
pub type GameCounts = Vec<(Option<String>, i64)>;

/// A read-only connection to the library.
#[derive(Debug)]
pub struct Reader {
    conn: Connection,
}

impl Reader {
    /// Opens a reader on an existing database.
    ///
    /// # Errors
    /// Location and SQLite errors (including a missing file).
    pub fn open(db_path: &Path) -> Result<Self> {
        check_db_location(db_path)?;
        let conn = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(Duration::from_millis(5000))?;
        conn.execute_batch("PRAGMA query_only = ON; PRAGMA foreign_keys = ON; PRAGMA cache_size = -8192; PRAGMA temp_store = MEMORY;")?;
        Ok(Self { conn })
    }

    /// Number of clips matching the query.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn count(&self, q: &ClipQuery) -> Result<i64> {
        let (w, p) = q.where_clause();
        let sql = format!("SELECT COUNT(*) FROM clips c{w}");
        Ok(self
            .conn
            .prepare(&sql)?
            .query_row(params_from_iter(p.iter()), |r| r.get(0))?)
    }

    /// A page of at most `limit` rows starting at `offset` (limit is capped at 1000).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn page(&self, q: &ClipQuery, offset: i64, limit: i64) -> Result<Vec<ClipRow>> {
        let (w, mut p) = q.where_clause();
        let sql = format!(
            "SELECT {ROW_COLUMNS} FROM clips c LEFT JOIN user_data u ON u.identity = c.identity{w}{} LIMIT ? OFFSET ?",
            q.order_clause()
        );
        p.push(Value::Integer(limit.clamp(0, 1000)));
        p.push(Value::Integer(offset.max(0)));
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(p.iter()), map_row)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// One clip by id.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn clip(&self, id: i64) -> Result<Option<ClipRow>> {
        let sql = format!(
            "SELECT {ROW_COLUMNS} FROM clips c LEFT JOIN user_data u ON u.identity = c.identity WHERE c.id = ?1"
        );
        let mut st = self.conn.prepare(&sql)?;
        let mut rows = st.query_map([id], map_row)?;
        rows.next().transpose().map_err(LibraryError::from)
    }

    /// Games present in the library with counts; the entry for `None` is the "no game information" category.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn games(&self) -> Result<GameCounts> {
        let mut st = self
            .conn
            .prepare("SELECT game, COUNT(*) FROM clips GROUP BY game ORDER BY game IS NULL, game COLLATE NOCASE")?;
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Library folders.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn folders(&self) -> Result<Vec<FolderInfo>> {
        list_folders(&self.conn)
    }

    /// Audio tracks of a clip as stored: `(ordinal, container track id, identity, codec, channels, language, name)`.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn audio_tracks(&self, clip_id: i64) -> Result<Vec<StoredAudio>> {
        let mut st = self.conn.prepare(
            "SELECT ordinal, container_track_id, track_uid, identity, codec, channels, sample_rate, language, name
             FROM audio_tracks WHERE clip_id = ?1 ORDER BY ordinal",
        )?;
        let rows = st.query_map([clip_id], |r| {
            Ok(StoredAudio {
                ordinal: r.get(0)?,
                container_track_id: r.get(1)?,
                track_uid: r.get(2)?,
                identity: r.get(3)?,
                codec: r.get(4)?,
                channels: r.get(5)?,
                sample_rate: r.get(6)?,
                language: r.get(7)?,
                name: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }
}

/// An audio track as stored in the database.
#[derive(Debug, Clone)]
pub struct StoredAudio {
    /// Order among the audio tracks of the file (informational).
    pub ordinal: i64,
    /// Container track id.
    pub container_track_id: i64,
    /// Matroska `TrackUID`.
    pub track_uid: Option<i64>,
    /// `uid`, `id` or `ambiguous`.
    pub identity: String,
    /// Codec.
    pub codec: String,
    /// Channels.
    pub channels: Option<i64>,
    /// Sample rate.
    pub sample_rate: Option<i64>,
    /// Language.
    pub language: Option<String>,
    /// Title.
    pub name: Option<String>,
}
