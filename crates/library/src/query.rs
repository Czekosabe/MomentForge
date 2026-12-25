//! Read side: sorting, filtering, searching and paging of clips. Uses its own connection (`Reader`), so it never waits for the scanner (WAL).
//!
//! The UI never gets "all clips": it asks for a count and for pages of at most a few hundred rows. Ordering is total and stable — every sort key
//! is followed by the row id in the same direction, so equal values keep a deterministic order and paging never repeats or skips a row.

use crate::db::{ClipState, FolderInfo, LibraryError, Result, check_db_location, list_folders};
use crate::rules::{Compiled, fold};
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
    /// File modification date (never a guessed recording date).
    Modified,
    /// Game name (clips without a game sort as the smallest values).
    Game,
    /// Pixel count (width x height); unknown sizes sort as the smallest values.
    Resolution,
    /// Frame rate; unknown rates sort as the smallest values.
    Fps,
    /// Video codec name.
    Codec,
}

impl SortKey {
    fn column(self) -> &'static str {
        match self {
            Self::Date => "c.sort_date_ms",
            Self::Size => "c.size_bytes",
            Self::Name => "c.name_key",
            Self::Duration => "c.duration_ms",
            Self::Modified => "c.modified_ms",
            Self::Game => "c.game COLLATE NOCASE",
            Self::Resolution => "(COALESCE(c.width, 0) * COALESCE(c.height, 0))",
            Self::Fps => "c.fps_milli",
            Self::Codec => "c.video_codec COLLATE NOCASE",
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
            Self::Modified => "Modified",
            Self::Game => "Game",
            Self::Resolution => "Resolution",
            Self::Fps => "FPS",
            Self::Codec => "Codec",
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

/// Which folders of the library the list shows (Task 017, LIB-24/25). The states are distinct on purpose: `All` = every clip of every added folder;
/// `Selected` with ids = those folders only; `Selected` with NO ids = nothing is ticked and the list is EMPTY (the UI must say so; it never silently
/// turns into "all").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FolderScope {
    /// Every folder.
    #[default]
    All,
    /// Only these folders (sorted, without duplicates).
    Selected {
        /// Folder row ids.
        ids: Vec<i64>,
        /// Include the clips of sub-folders (the membership of a recursive folder); `false` = only files directly inside the folder.
        subfolders: bool,
    },
}

impl FolderScope {
    /// A selection of folders; ids are sorted and deduplicated so that equal selections compare equal.
    #[must_use]
    pub fn selected(ids: impl IntoIterator<Item = i64>, subfolders: bool) -> Self {
        let mut v: Vec<i64> = ids.into_iter().collect();
        v.sort_unstable();
        v.dedup();
        Self::Selected { ids: v, subfolders }
    }
    /// One folder, with its sub-folders.
    #[must_use]
    pub fn single(id: i64) -> Self {
        Self::selected([id], true)
    }
    /// Nothing is selected (the list is empty).
    #[must_use]
    pub fn is_nothing(&self) -> bool {
        matches!(self, Self::Selected { ids, .. } if ids.is_empty())
    }
}

/// A directory below an added folder (a node of the folder tree). The key is the lower-case path key (`paths::path_key`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirFilter {
    /// Path key of the directory.
    pub key: String,
    /// Include everything below it; `false` = only files directly inside it.
    pub subfolders: bool,
}

/// How the list is grouped (Task 023, REQ-LIB-05). The groups are contiguous runs of ONE ordering (the group key first, the chosen sort inside), so
/// paging, counting and the virtual list work unchanged; a clip is in exactly one group (the folder group uses the clip's primary folder), so the
/// number of clips is the sum of the group counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    /// By game (clips without game information form their own group, listed last).
    Game,
    /// By calendar month of the sorting date, in local time (`utc_offset_min` of the query).
    Month,
    /// By the clip's primary folder.
    Folder,
}

/// The result of compiling a smart-collection rule for one query.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum RuleFilter {
    /// No rule.
    #[default]
    None,
    /// A valid, compiled rule.
    Active(Compiled),
    /// The rule is invalid or refers to something that no longer exists: the list is EMPTY and the message explains why (never "show everything").
    Invalid(String),
}

/// One group of a grouped list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupCount {
    /// Stable key (`""` = the group of clips without the property).
    pub key: String,
    /// Text to show.
    pub label: String,
    /// Clips in the group.
    pub clips: i64,
}

/// A complete description of what the list shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipQuery {
    /// Sort key.
    pub sort: SortKey,
    /// Descending order.
    pub descending: bool,
    /// Which folders are shown (a clip that belongs to several selected, overlapping folders is listed ONCE).
    pub scope: FolderScope,
    /// Optional directory below the folders (a tree node); combined with `scope` by AND.
    pub dir: Option<DirFilter>,
    /// Only favourites.
    pub favorites_only: bool,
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
    /// Smart-collection rule (combined with everything above by AND).
    pub rule: RuleFilter,
    /// Only clips with this tag (id).
    pub tag: Option<i64>,
    /// Only members of this manual collection (id).
    pub collection: Option<i64>,
    /// The search text also looks into the user's notes (default: file names only).
    pub search_notes: bool,
    /// Grouping (changes the order: group key first).
    pub group_by: Option<GroupBy>,
    /// Local UTC offset in minutes, used by [`GroupBy::Month`].
    pub utc_offset_min: i32,
}

impl Default for ClipQuery {
    fn default() -> Self {
        Self {
            sort: SortKey::Date,
            descending: true,
            scope: FolderScope::All,
            dir: None,
            favorites_only: false,
            game: GameFilter::Any,
            min_size: None,
            max_size: None,
            date_from_ms: None,
            date_to_ms: None,
            search: String::new(),
            only_available: false,
            rule: RuleFilter::None,
            tag: None,
            collection: None,
            search_notes: false,
            group_by: None,
            utc_offset_min: 0,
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
        if let FolderScope::Selected { ids, subfolders } = &self.scope {
            if ids.is_empty() {
                w.push("0".into()); // nothing ticked = nothing shown (distinct from "all folders")
            } else {
                let marks = vec!["?"; ids.len()].join(",");
                if *subfolders {
                    w.push(format!(
                        "c.id IN (SELECT clip_id FROM clip_folders WHERE folder_id IN ({marks}))"
                    ));
                } else {
                    // only files directly inside the folder: the path below the folder key has no further separator
                    w.push(format!(
                        "c.id IN (SELECT cf.clip_id FROM clip_folders cf JOIN folders f ON f.id = cf.folder_id JOIN clips cc ON cc.id = cf.clip_id \
                         WHERE cf.folder_id IN ({marks}) AND instr(substr(cc.path_key, length(rtrim(f.path_key, char(92))) + 2), char(92)) = 0)"
                    ));
                }
                p.extend(ids.iter().map(|i| Value::Integer(*i)));
            }
        }
        if let Some(d) = &self.dir {
            let prefix = format!("{}\\", d.key.trim_end_matches('\\'));
            let n = i64::try_from(prefix.chars().count()).unwrap_or(i64::MAX);
            w.push("substr(c.path_key, 1, ?) = ?".into());
            p.push(Value::Integer(n));
            p.push(Value::Text(prefix));
            if !d.subfolders {
                w.push("instr(substr(c.path_key, ?), char(92)) = 0".into());
                p.push(Value::Integer(n + 1));
            }
        }
        if self.favorites_only {
            w.push("COALESCE(u.favorite, 0) = 1".into());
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
            let pat = Value::Text(format!("%{}%", like_escape(&fold(s))));
            if self.search_notes {
                w.push("(c.name_key LIKE ? ESCAPE '\\' OR COALESCE(mf_fold(u.note) LIKE ? ESCAPE '\\', 0))".into());
                p.push(pat.clone());
            } else {
                w.push("c.name_key LIKE ? ESCAPE '\\'".into());
            }
            p.push(pat);
        }
        if let Some(t) = self.tag {
            w.push(
                "EXISTS (SELECT 1 FROM clip_tags t WHERE t.identity = c.identity AND t.tag_id = ?)"
                    .into(),
            );
            p.push(Value::Integer(t));
        }
        if let Some(k) = self.collection {
            w.push("EXISTS (SELECT 1 FROM collection_clips m WHERE m.identity = c.identity AND m.collection_id = ?)".into());
            p.push(Value::Integer(k));
        }
        match &self.rule {
            RuleFilter::None => {}
            RuleFilter::Active(c) => {
                w.push(c.sql.clone());
                p.extend(c.params.iter().cloned());
            }
            RuleFilter::Invalid(_) => w.push("0".into()),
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

    /// The query needs `user_data` (favourite filter, a rule that reads it, or a search in notes).
    fn needs_user(&self) -> bool {
        self.favorites_only
            || (self.search_notes && !self.search.trim().is_empty())
            || matches!(&self.rule, RuleFilter::Active(c) if c.uses_user)
    }

    fn user_join(&self) -> &'static str {
        if self.needs_user() {
            " LEFT JOIN user_data u ON u.identity = c.identity"
        } else {
            ""
        }
    }

    fn group_joins(&self) -> &'static str {
        if self.group_by == Some(GroupBy::Folder) {
            " LEFT JOIN folders gf ON gf.id = c.folder_id"
        } else {
            ""
        }
    }

    fn month_expr(&self) -> String {
        format!(
            "COALESCE(strftime('%Y-%m', (c.sort_date_ms + {}) / 1000, 'unixepoch'), '')",
            i64::from(self.utc_offset_min) * 60_000
        )
    }

    /// Group part of the ordering (empty without grouping).
    fn group_order(&self) -> String {
        let dir = if self.descending { "DESC" } else { "ASC" };
        match self.group_by {
            None => String::new(),
            Some(GroupBy::Game) => "c.game IS NULL, c.game COLLATE NOCASE, c.game, ".into(),
            Some(GroupBy::Month) => format!("{} {dir}, ", self.month_expr()),
            Some(GroupBy::Folder) => "gf.display_name COLLATE NOCASE, c.folder_id, ".into(),
        }
    }

    fn order_clause(&self) -> String {
        let dir = if self.descending { "DESC" } else { "ASC" };
        format!(
            " ORDER BY {}{} {dir}, c.id {dir}",
            self.group_order(),
            self.sort.column()
        )
    }

    /// Why the list is empty although clips exist, when the cause is the rule itself.
    #[must_use]
    pub fn rule_problem(&self) -> Option<&str> {
        match &self.rule {
            RuleFilter::Invalid(m) => Some(m.as_str()),
            _ => None,
        }
    }
}

/// One row as the UI needs it.
#[derive(Debug, Clone)]
pub struct ClipRow {
    /// Row id.
    pub id: i64,
    /// Stable identifier (thumbnail cache key part). NOT the content identity: see [`ClipRow::identity`].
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
    /// Content identity of the file (`fp2-…`; a placeholder such as `wip-`/`weak-`/`legacy-` until the file could be fingerprinted). This, not
    /// [`ClipRow::uid`], is what user data and stored edits are keyed by. Empty only for a row without an identity.
    pub identity: String,
    /// The user wrote a note for this clip (the text itself is read on demand with `Reader::note`).
    pub has_note: bool,
}

const ROW_COLUMNS: &str = "c.id, c.uid, c.path, c.file_name, c.folder_id, c.size_bytes, c.created_ms, c.modified_ms, c.recorded_ms, c.sort_date_ms,
    c.duration_ms, c.container, c.video_codec, c.width, c.height, c.fps_milli, c.audio_tracks, c.game, c.meta_state, c.meta_error,
    c.availability, COALESCE(u.favorite, 0), COALESCE(c.identity, ''), (u.note IS NOT NULL AND u.note <> '')";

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
        identity: r.get(22)?,
        has_note: r.get::<_, i64>(23)? != 0,
    })
}

/// A directory below an added folder, as derived from the index (a node of the folder tree).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubDir {
    /// Name to show (original case).
    pub name: String,
    /// Path key (lower case) usable in a [`DirFilter`].
    pub key: String,
    /// Clips below it (recursively).
    pub clips: i64,
}

/// Distinct games with their clip counts (`None` = clips without game information).
pub type GameCounts = Vec<(Option<String>, i64)>;

/// A read-only connection to the library.
#[derive(Debug)]
pub struct Reader {
    pub(crate) conn: Connection,
}

/// Registers the scalar functions the rule compiler relies on (`mf_fold`: Unicode case folding; deterministic, so SQLite may cache it).
pub(crate) fn register_functions(conn: &Connection) -> Result<()> {
    use rusqlite::functions::FunctionFlags;
    conn.create_scalar_function(
        "mf_fold",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            Ok(ctx
                .get_raw(0)
                .as_str_or_null()
                .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?
                .map(fold))
        },
    )?;
    Ok(())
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
        register_functions(&conn)?;
        Ok(Self { conn })
    }

    /// Number of clips matching the query.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn count(&self, q: &ClipQuery) -> Result<i64> {
        let (w, p) = q.where_clause();
        let join = q.user_join();
        let sql = format!("SELECT COUNT(*) FROM clips c{join}{w}");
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
            "SELECT {ROW_COLUMNS} FROM clips c LEFT JOIN user_data u ON u.identity = c.identity{}{w}{} LIMIT ? OFFSET ?",
            q.group_joins(),
            q.order_clause()
        );
        p.push(Value::Integer(limit.clamp(0, 1000)));
        p.push(Value::Integer(offset.max(0)));
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(p.iter()), map_row)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// The query plan SQLite chooses for the COUNT of `q` only (diagnostics and the scale tests: filters by tag or collection must SEARCH an index,
    /// never SCAN an organisation table). The plan of the page query is [`Reader::explain_page`] (L-357: this method used to claim both).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn explain(&self, q: &ClipQuery) -> Result<Vec<String>> {
        let (w, p) = q.where_clause();
        let join = q.user_join();
        let sql = format!("EXPLAIN QUERY PLAN SELECT COUNT(*) FROM clips c{join}{w}");
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(p.iter()), |r| r.get::<_, String>(3))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// The query plan SQLite chooses for the PAGE query that [`Reader::page`] runs for the same arguments (same SQL text and parameters; diagnostics, L-357).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn explain_page(&self, q: &ClipQuery, offset: i64, limit: i64) -> Result<Vec<String>> {
        let (w, mut p) = q.where_clause();
        let sql = format!(
            "EXPLAIN QUERY PLAN SELECT {ROW_COLUMNS} FROM clips c LEFT JOIN user_data u ON u.identity = c.identity{}{w}{} LIMIT ? OFFSET ?",
            q.group_joins(),
            q.order_clause()
        );
        p.push(Value::Integer(limit.clamp(0, 1000)));
        p.push(Value::Integer(offset.max(0)));
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(p.iter()), |r| r.get::<_, String>(3))?;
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

    /// The groups of a grouped query, in list order, with their clip counts (their sum is `count(q)`: a clip is in exactly one group). Empty without
    /// grouping.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn group_counts(&self, q: &ClipQuery) -> Result<Vec<GroupCount>> {
        let Some(by) = q.group_by else {
            return Ok(Vec::new());
        };
        let (w, p) = q.where_clause();
        let dir = if q.descending { "DESC" } else { "ASC" };
        let (key, label, group, order) = match by {
            GroupBy::Game => (
                "COALESCE(c.game, '')".to_string(),
                "COALESCE(c.game, '')".to_string(),
                "c.game".to_string(),
                "c.game IS NULL, c.game COLLATE NOCASE, c.game".to_string(),
            ),
            GroupBy::Month => {
                let e = q.month_expr();
                (e.clone(), e.clone(), e.clone(), format!("{e} {dir}"))
            }
            GroupBy::Folder => (
                "CAST(c.folder_id AS TEXT)".to_string(),
                "COALESCE(gf.display_name, '')".to_string(),
                "c.folder_id".to_string(),
                "gf.display_name COLLATE NOCASE, c.folder_id".to_string(),
            ),
        };
        let sql = format!(
            "SELECT {key}, {label}, COUNT(*) FROM clips c{}{}{w} GROUP BY {group} ORDER BY {order}",
            q.user_join(),
            q.group_joins()
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(p.iter()), |r| {
            Ok(GroupCount {
                key: r.get(0)?,
                label: r.get(1)?,
                clips: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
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

    /// Immediate sub-directories of `dir_key` (or of the folder root when `None`), as far as the INDEX knows them: derived from the paths of the
    /// folder's clips, so expanding a tree node never touches the disk. Returns the directories (with the number of clips below each, recursively)
    /// and the number of clips directly inside the directory itself. Directories without any indexed clip do not appear (documented limit).
    ///
    /// # Errors
    /// Unknown folder or SQLite errors.
    pub fn subdirs(&self, folder_id: i64, dir_key: Option<&str>) -> Result<(Vec<SubDir>, i64)> {
        let root_key: String = self.conn.query_row(
            "SELECT path_key FROM folders WHERE id = ?1",
            [folder_id],
            |r| r.get(0),
        )?;
        let base = dir_key
            .unwrap_or(&root_key)
            .trim_end_matches('\\')
            .to_string();
        let prefix = format!("{base}\\");
        let n = i64::try_from(prefix.chars().count()).unwrap_or(i64::MAX);
        // the key part decides the grouping; the same offset in the original-case path gives the name to display
        let mut st = self.conn.prepare(
            "SELECT seg_key, MIN(seg_name), COUNT(*) FROM (
               SELECT CASE WHEN instr(substr(c.path_key, ?1 + 1), char(92)) = 0 THEN NULL
                           ELSE substr(c.path_key, ?1 + 1, instr(substr(c.path_key, ?1 + 1), char(92)) - 1) END AS seg_key,
                      CASE WHEN instr(substr(c.path_key, ?1 + 1), char(92)) = 0 THEN NULL
                           ELSE substr(c.path, ?1 + 1, instr(substr(c.path_key, ?1 + 1), char(92)) - 1) END AS seg_name
               FROM clips c JOIN clip_folders cf ON cf.clip_id = c.id
               WHERE cf.folder_id = ?2 AND substr(c.path_key, 1, ?1) = ?3)
             GROUP BY seg_key ORDER BY seg_key",
        )?;
        let rows = st.query_map(rusqlite::params![n, folder_id, prefix], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut dirs = Vec::new();
        let mut direct = 0;
        for r in rows {
            let (k, name, c) = r?;
            match k {
                None => direct = c,
                Some(k) => dirs.push(SubDir {
                    name: name.unwrap_or_else(|| k.clone()),
                    key: format!("{prefix}{k}"),
                    clips: c,
                }),
            }
        }
        Ok((dirs, direct))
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
