//! Saved library views (Task 017, LIB-26/LIB-VIEW-03).
//!
//! A view is a CONFIGURATION: which folders (by their stable `uid`, so a re-created folder row or another database id does not matter), whether
//! sub-folders count, an optional directory below them, game / favourites / search filters, sort and layout. It never holds copies of recordings;
//! renaming or deleting a view cannot touch a clip or any user data (`user_data` is keyed by clip identity and is not referenced here).
//!
//! The configuration is stored as versioned `key=value` lines (no new dependency); unknown keys are ignored so that an older build can still read a
//! view written by a newer one, and a newer FORMAT version is refused with a clear error instead of being half-understood.
//! The last used view is kept in the `meta` table under [`LAST_VIEW_KEY`].

use crate::db::{FolderInfo, LibraryError, Result, check_db_location};
use crate::query::{ClipQuery, DirFilter, FolderScope, GameFilter, GroupBy, RuleFilter, SortKey};
use crate::rules::{Rule, RuleEnv};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::Path;
use std::time::Duration;

/// `meta` key of the last used (possibly unsaved) view.
pub const LAST_VIEW_KEY: &str = "ui.last_view";
/// Newest format version this build understands. Views without Task 023 features are still written as version 1 (an older build keeps reading them);
/// a view that uses a rule, a tag, a collection, a notes search or grouping is written as version 2, which an older build REFUSES instead of showing
/// it without the condition it cannot understand (a result that silently grew would be wrong).
pub const VIEW_FORMAT: u32 = 2;

/// Folder selection of a view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewFolders {
    /// Every folder (explicit "all", not "nothing selected").
    All,
    /// These folders, by uid (may be empty = nothing ticked).
    Selected(Vec<String>),
}

/// Game filter of a view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewGame {
    /// Any game.
    Any,
    /// Clips without game information.
    NoGame,
    /// One game.
    Named(String),
}

/// The configuration of a view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewSpec {
    /// Display name (empty for the unsaved "last used" state).
    pub name: String,
    /// Folders.
    pub folders: ViewFolders,
    /// Sub-folders of the selected folders count.
    pub subfolders: bool,
    /// Optional directory below the folders (path key) and whether its sub-directories count.
    pub dir: Option<(String, bool)>,
    /// Game filter.
    pub game: ViewGame,
    /// Only favourites.
    pub favorites_only: bool,
    /// Search text.
    pub search: String,
    /// Sort key.
    pub sort: SortKey,
    /// Descending order.
    pub descending: bool,
    /// List layout instead of the grid.
    pub list_mode: bool,
    /// Smart collection: a view that is meant to be used as a rule-based collection (it may still have an empty rule = every clip).
    pub smart: bool,
    /// The typed rule of a smart collection (ANDed with the folder, game, favourite and search settings above).
    pub rule: Option<Rule>,
    /// The stored rule could not be read (text of the problem): the view then shows NOTHING and says why, it never ignores the rule.
    pub rule_error: Option<String>,
    /// Only clips with this tag (id).
    pub tag: Option<i64>,
    /// Only members of this manual collection (id).
    pub collection: Option<i64>,
    /// The search text also looks into notes.
    pub search_notes: bool,
    /// Grouping.
    pub group_by: Option<GroupBy>,
}

impl ViewSpec {
    fn uses_v2(&self) -> bool {
        self.smart
            || self.rule.is_some()
            || self.rule_error.is_some()
            || self.tag.is_some()
            || self.collection.is_some()
            || self.search_notes
            || self.group_by.is_some()
    }

    /// Adds the Task 023 parts to a spec made by [`ViewSpec::from_query`].
    #[must_use]
    pub fn with_organization(
        mut self,
        smart: bool,
        rule: Option<Rule>,
        tag: Option<i64>,
        collection: Option<i64>,
        search_notes: bool,
        group_by: Option<GroupBy>,
    ) -> Self {
        self.smart = smart;
        self.rule = rule;
        self.tag = tag;
        self.collection = collection;
        self.search_notes = search_notes;
        self.group_by = group_by;
        self
    }
}

impl ViewSpec {
    /// Carries an unreadable rule along (it is stored as unreadable and shows nothing; it never becomes "no rule").
    #[must_use]
    pub fn with_rule_error(mut self, rule_error: Option<String>) -> Self {
        self.rule_error = rule_error;
        self
    }
}

fn group_id(g: GroupBy) -> &'static str {
    match g {
        GroupBy::Game => "game",
        GroupBy::Month => "month",
        GroupBy::Folder => "folder",
    }
}

fn group_from_id(s: &str) -> Option<GroupBy> {
    Some(match s {
        "game" => GroupBy::Game,
        "month" => GroupBy::Month,
        "folder" => GroupBy::Folder,
        _ => return None,
    })
}

impl Default for ViewSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            folders: ViewFolders::All,
            subfolders: true,
            dir: None,
            game: ViewGame::Any,
            favorites_only: false,
            search: String::new(),
            sort: SortKey::Date,
            descending: true,
            list_mode: false,
            smart: false,
            rule: None,
            rule_error: None,
            tag: None,
            collection: None,
            search_notes: false,
            group_by: None,
        }
    }
}

/// Stable text id of a sort key (never change an existing id: saved views use it).
#[must_use]
pub fn sort_id(k: SortKey) -> &'static str {
    match k {
        SortKey::Date => "date",
        SortKey::Size => "size",
        SortKey::Name => "name",
        SortKey::Duration => "duration",
        SortKey::Modified => "modified",
        SortKey::Game => "game",
        SortKey::Resolution => "resolution",
        SortKey::Fps => "fps",
        SortKey::Codec => "codec",
    }
}

/// Inverse of [`sort_id`].
#[must_use]
pub fn sort_from_id(s: &str) -> Option<SortKey> {
    Some(match s {
        "date" => SortKey::Date,
        "size" => SortKey::Size,
        "name" => SortKey::Name,
        "duration" => SortKey::Duration,
        "modified" => SortKey::Modified,
        "game" => SortKey::Game,
        "resolution" => SortKey::Resolution,
        "fps" => SortKey::Fps,
        "codec" => SortKey::Codec,
        _ => return None,
    })
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '%' => o.push_str("%25"),
            '\n' => o.push_str("%0A"),
            '\r' => o.push_str("%0D"),
            c => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl ViewSpec {
    /// Serialises the configuration.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut o = format!("v={}\n", if self.uses_v2() { 2 } else { 1 });
        match &self.folders {
            ViewFolders::All => o.push_str("folders=all\n"),
            ViewFolders::Selected(uids) => {
                o.push_str("folders=selected\n");
                for u in uids {
                    o.push_str(&format!("f={}\n", esc(u)));
                }
            }
        }
        o.push_str(&format!("subfolders={}\n", u8::from(self.subfolders)));
        if let Some((k, s)) = &self.dir {
            o.push_str(&format!("dir={}\ndir_sub={}\n", esc(k), u8::from(*s)));
        }
        match &self.game {
            ViewGame::Any => {}
            ViewGame::NoGame => o.push_str("game_none=1\n"),
            ViewGame::Named(g) => o.push_str(&format!("game={}\n", esc(g))),
        }
        o.push_str(&format!("favorites={}\n", u8::from(self.favorites_only)));
        if !self.search.is_empty() {
            o.push_str(&format!("search={}\n", esc(&self.search)));
        }
        o.push_str(&format!(
            "sort={}\ndesc={}\nlist={}\n",
            sort_id(self.sort),
            u8::from(self.descending),
            u8::from(self.list_mode)
        ));
        if self.smart {
            o.push_str("smart=1\n");
        }
        if let Some(r) = &self.rule {
            o.push_str(&format!("rule={}\n", esc(&r.encode())));
        } else if self.rule_error.is_some() {
            // an unreadable rule stays unreadable after a restart (it must never turn into "no rule", which shows every clip)
            o.push_str("rule=%21\n");
        }
        if let Some(t) = self.tag {
            o.push_str(&format!("tag={t}\n"));
        }
        if let Some(c) = self.collection {
            o.push_str(&format!("collection={c}\n"));
        }
        if self.search_notes {
            o.push_str("search_notes=1\n");
        }
        if let Some(g) = self.group_by {
            o.push_str(&format!("group={}\n", group_id(g)));
        }
        o
    }

    /// Parses a stored configuration (the name is supplied by the caller).
    ///
    /// # Errors
    /// A format version newer than this build understands, or a missing version line.
    pub fn decode(name: &str, text: &str) -> std::result::Result<Self, String> {
        let mut s = Self {
            name: name.to_string(),
            ..Self::default()
        };
        let mut version = None;
        let mut selected: Option<Vec<String>> = None;
        let mut dir: Option<String> = None;
        let mut dir_sub = true;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "v" => version = v.parse::<u32>().ok(),
                "folders" => {
                    if v == "selected" {
                        selected.get_or_insert_with(Vec::new);
                    }
                }
                "f" => selected.get_or_insert_with(Vec::new).push(unesc(v)),
                "subfolders" => s.subfolders = v == "1",
                "dir" => dir = Some(unesc(v)),
                "dir_sub" => dir_sub = v == "1",
                "game" => s.game = ViewGame::Named(unesc(v)),
                "game_none" => s.game = ViewGame::NoGame,
                "favorites" => s.favorites_only = v == "1",
                "search" => s.search = unesc(v),
                "sort" => {
                    if let Some(k) = sort_from_id(v) {
                        s.sort = k;
                    }
                }
                "desc" => s.descending = v == "1",
                "list" => s.list_mode = v == "1",
                "smart" => s.smart = v == "1",
                "rule" => match Rule::decode(&unesc(v)) {
                    Ok(r) => s.rule = Some(r),
                    Err(e) => s.rule_error = Some(e.to_string()),
                },
                "tag" => match v.parse::<i64>() {
                    Ok(t) if t > 0 => s.tag = Some(t),
                    _ => s.rule_error = Some("niepoprawny identyfikator tagu w widoku".into()),
                },
                "collection" => match v.parse::<i64>() {
                    Ok(t) if t > 0 => s.collection = Some(t),
                    _ => s.rule_error = Some("niepoprawny identyfikator kolekcji w widoku".into()),
                },
                "search_notes" => s.search_notes = v == "1",
                "group" => match group_from_id(v) {
                    Some(g) => s.group_by = Some(g),
                    None => s.rule_error = Some(format!("nieznane grupowanie „{v}”")),
                },
                _ => {} // unknown key of a newer build of the same format: ignored
            }
        }
        match version {
            None => return Err("widok bez numeru wersji formatu".into()),
            Some(v) if v > VIEW_FORMAT => {
                return Err(format!(
                    "widok zapisany nowszą wersją programu (format {v}, ta wersja rozumie {VIEW_FORMAT})"
                ));
            }
            Some(_) => {}
        }
        s.folders = selected.map_or(ViewFolders::All, ViewFolders::Selected);
        s.dir = dir.map(|k| (k, dir_sub));
        Ok(s)
    }

    /// Builds the query for the folders that exist now. `unavailable` is the number of folder uids of the view that are no longer in the library
    /// (the folder was removed): they are simply not part of the selection, the user data of their clips is untouched, and the UI can tell the user.
    #[must_use]
    pub fn to_query(&self, folders: &[FolderInfo]) -> (ClipQuery, usize) {
        self.to_query_with(
            folders,
            &RuleEnv {
                now_ms: crate::paths::now_ms(),
                utc_offset_min: 0,
            },
        )
    }

    /// Like [`ViewSpec::to_query`] with the clock and the local UTC offset used to resolve relative and absolute dates of the rule. The rule is
    /// compiled here, at every evaluation, so "last 7 days" is always relative to NOW.
    #[must_use]
    pub fn to_query_with(&self, folders: &[FolderInfo], env: &RuleEnv) -> (ClipQuery, usize) {
        let mut unavailable = 0;
        let scope = match &self.folders {
            ViewFolders::All => FolderScope::All,
            ViewFolders::Selected(uids) => {
                let mut ids = Vec::new();
                for u in uids {
                    if let Some(f) = folders.iter().find(|f| &f.uid == u) {
                        ids.push(f.id);
                    } else {
                        unavailable += 1;
                    }
                }
                FolderScope::selected(ids, self.subfolders)
            }
        };
        let scope = match scope {
            FolderScope::Selected { ids, .. } => FolderScope::selected(ids, self.subfolders),
            other => other,
        };
        let q = ClipQuery {
            sort: self.sort,
            descending: self.descending,
            scope,
            dir: self
                .dir
                .clone()
                .map(|(key, subfolders)| DirFilter { key, subfolders }),
            favorites_only: self.favorites_only,
            game: match &self.game {
                ViewGame::Any => GameFilter::Any,
                ViewGame::NoGame => GameFilter::NoGame,
                ViewGame::Named(g) => GameFilter::Named(g.clone()),
            },
            search: self.search.clone(),
            tag: self.tag,
            collection: self.collection,
            search_notes: self.search_notes,
            group_by: self.group_by,
            utc_offset_min: env.utc_offset_min,
            rule: match (&self.rule_error, &self.rule) {
                (Some(e), _) => RuleFilter::Invalid(e.clone()),
                (None, None) => RuleFilter::None,
                (None, Some(r)) => match r.compile(env) {
                    Ok(c) => RuleFilter::Active(c),
                    Err(e) => RuleFilter::Invalid(e.to_string()),
                },
            },
            ..ClipQuery::default()
        };
        (q, unavailable)
    }

    /// The view that describes a query (uids of the selected folders are looked up in `folders`; unknown ids are dropped).
    #[must_use]
    pub fn from_query(name: &str, q: &ClipQuery, folders: &[FolderInfo], list_mode: bool) -> Self {
        let (fs, subfolders) = match &q.scope {
            FolderScope::All => (ViewFolders::All, true),
            FolderScope::Selected { ids, subfolders } => (
                ViewFolders::Selected(
                    ids.iter()
                        .filter_map(|i| folders.iter().find(|f| f.id == *i).map(|f| f.uid.clone()))
                        .collect(),
                ),
                *subfolders,
            ),
        };
        Self {
            name: name.to_string(),
            folders: fs,
            subfolders,
            dir: q.dir.clone().map(|d| (d.key, d.subfolders)),
            game: match &q.game {
                GameFilter::Any => ViewGame::Any,
                GameFilter::NoGame => ViewGame::NoGame,
                GameFilter::Named(g) => ViewGame::Named(g.clone()),
            },
            favorites_only: q.favorites_only,
            search: q.search.clone(),
            sort: q.sort,
            descending: q.descending,
            list_mode,
            ..Self::default()
        }
    }
}

/// One stored view.
#[derive(Debug, Clone)]
pub struct StoredView {
    /// Row id.
    pub id: i64,
    /// The configuration (name included).
    pub spec: ViewSpec,
}

/// Access to the saved views. Opens its own short-lived connection: the operations are a few rows, and a short busy timeout keeps the window
/// responsive even if the scanner holds the write lock (the call then fails with a readable message instead of freezing the UI).
#[derive(Debug)]
pub struct ViewStore {
    conn: Connection,
}

impl ViewStore {
    /// Opens the store on an existing, migrated database.
    ///
    /// # Errors
    /// Location and SQLite errors.
    pub fn open(db_path: &Path) -> Result<Self> {
        check_db_location(db_path)?;
        let conn = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(Duration::from_millis(250))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        Ok(Self { conn })
    }

    /// All views, by name.
    ///
    /// # Errors
    /// SQLite errors. A view that cannot be decoded is skipped (listed by [`Self::undecodable`]).
    pub fn list(&self) -> Result<Vec<StoredView>> {
        let mut st = self
            .conn
            .prepare("SELECT id, name, config FROM saved_views ORDER BY name COLLATE NOCASE")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, name, cfg) = r?;
            if let Ok(spec) = ViewSpec::decode(&name, &cfg) {
                out.push(StoredView { id, spec });
            }
        }
        Ok(out)
    }

    /// Names of stored views this build cannot read (written by a newer format).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn undecodable(&self) -> Result<Vec<String>> {
        let mut st = self
            .conn
            .prepare("SELECT name, config FROM saved_views ORDER BY name COLLATE NOCASE")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (n, c) = r?;
            if ViewSpec::decode(&n, &c).is_err() {
                out.push(n);
            }
        }
        Ok(out)
    }

    /// Creates or replaces the view of that name (names are unique, case-insensitively).
    ///
    /// # Errors
    /// An empty name or SQLite errors.
    pub fn save(&self, spec: &ViewSpec) -> Result<i64> {
        let name = spec.name.trim();
        if name.is_empty() {
            return Err(LibraryError::Invalid(
                "nazwa widoku nie może być pusta".into(),
            ));
        }
        let now = crate::paths::now_ms();
        self.conn.execute(
            "INSERT INTO saved_views(name, config, created_ms, updated_ms) VALUES(?1, ?2, ?3, ?3)
             ON CONFLICT(name) DO UPDATE SET config = excluded.config, updated_ms = excluded.updated_ms",
            rusqlite::params![name, spec.encode(), now],
        )?;
        Ok(self
            .conn
            .query_row("SELECT id FROM saved_views WHERE name = ?1", [name], |r| {
                r.get(0)
            })?)
    }

    /// Renames a view; refuses a name that another view already has.
    ///
    /// # Errors
    /// Empty or taken name, unknown id, SQLite errors.
    pub fn rename(&self, id: i64, new_name: &str) -> Result<()> {
        let name = new_name.trim();
        if name.is_empty() {
            return Err(LibraryError::Invalid(
                "nazwa widoku nie może być pusta".into(),
            ));
        }
        let taken: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM saved_views WHERE name = ?1 AND id <> ?2",
                rusqlite::params![name, id],
                |r| r.get(0),
            )
            .optional()?;
        if taken.is_some() {
            return Err(LibraryError::Invalid(format!(
                "widok „{name}” już istnieje"
            )));
        }
        let n = self.conn.execute(
            "UPDATE saved_views SET name = ?1, updated_ms = ?2 WHERE id = ?3",
            rusqlite::params![name, crate::paths::now_ms(), id],
        )?;
        if n == 0 {
            return Err(LibraryError::Invalid("nie ma takiego widoku".into()));
        }
        Ok(())
    }

    /// Deletes a view (only the stored configuration; no clip, folder or user data is touched).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn delete(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM saved_views WHERE id = ?1", [id])?
            > 0)
    }

    /// Stores the last used view state (restored at the next start).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn store_last(&self, spec: &ViewSpec) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![LAST_VIEW_KEY, spec.encode()],
        )?;
        Ok(())
    }

    /// The last used view state, if one was stored and can be read.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn load_last(&self) -> Result<Option<ViewSpec>> {
        let v: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [LAST_VIEW_KEY],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.and_then(|t| ViewSpec::decode("", &t).ok()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_roundtrip_keeps_every_field() {
        let v = ViewSpec {
            name: "Minecraft".into(),
            folders: ViewFolders::Selected(vec!["uid-a".into(), "uid=b%".into()]),
            subfolders: false,
            dir: Some((r"d:\vid\sub".into(), false)),
            game: ViewGame::Named("Game=1\nX".into()),
            favorites_only: true,
            search: "boss 100%".into(),
            sort: SortKey::Resolution,
            descending: false,
            list_mode: true,
            ..ViewSpec::default()
        };
        let d = ViewSpec::decode("Minecraft", &v.encode()).expect("decode");
        assert_eq!(d, v);
        assert!(
            v.encode().starts_with(
                "v=1
"
            ),
            "a view without Task 023 features stays format 1"
        );
    }

    #[test]
    fn organisation_fields_round_trip_in_format_2() {
        let v = ViewSpec {
            name: "Smart".into(),
            smart: true,
            rule: Some(Rule::Any(vec![
                Rule::Cond(crate::rules::Cond::Favorite(true)),
                Rule::Cond(crate::rules::Cond::Tags(
                    crate::rules::TagMode::Any,
                    vec![2, 7],
                )),
            ])),
            tag: Some(4),
            collection: Some(9),
            search_notes: true,
            group_by: Some(GroupBy::Folder),
            ..ViewSpec::default()
        };
        let text = v.encode();
        assert!(text.starts_with(
            "v=2
"
        ));
        assert_eq!(ViewSpec::decode("Smart", &text).expect("decode"), v);
        // the build before this one (format 1) must refuse this text instead of ignoring the rule
        let old_build_limit = 1_u32;
        assert!(VIEW_FORMAT > old_build_limit);
    }

    #[test]
    fn all_and_nothing_selected_stay_distinct() {
        let all = ViewSpec::default();
        let none = ViewSpec {
            folders: ViewFolders::Selected(vec![]),
            ..ViewSpec::default()
        };
        assert_eq!(
            ViewSpec::decode("", &all.encode()).unwrap().folders,
            ViewFolders::All
        );
        assert_eq!(
            ViewSpec::decode("", &none.encode()).unwrap().folders,
            ViewFolders::Selected(vec![])
        );
    }

    #[test]
    fn newer_format_is_refused_and_unknown_keys_are_ignored() {
        assert!(ViewSpec::decode("x", "v=99\nsort=date\n").is_err());
        assert!(ViewSpec::decode("x", "sort=date\n").is_err());
        let ok = ViewSpec::decode("x", "v=1\nfuture_key=5\nsort=size\n")
            .expect("older reader, newer key");
        assert_eq!(ok.sort, SortKey::Size);
    }

    #[test]
    fn sort_ids_are_stable_and_complete() {
        for k in [
            SortKey::Date,
            SortKey::Size,
            SortKey::Name,
            SortKey::Duration,
            SortKey::Modified,
            SortKey::Game,
            SortKey::Resolution,
            SortKey::Fps,
            SortKey::Codec,
        ] {
            assert_eq!(sort_from_id(sort_id(k)), Some(k));
        }
        assert_eq!(sort_id(SortKey::Date), "date");
    }
}
