//! Clip organisation (Task 023): tags, manual collections, notes and bulk operations.
//!
//! Everything here is **user data keyed by the clip identity** (`identity` module), never by a path or a row id: it survives a rename, a move, a
//! re-added folder, a missing drive and a restart, and it is never written into a recording or next to it. Clips whose identity is only a placeholder
//! (`wip-`, `weak-`, `legacy-`) can be organised too; their assignments follow the clip to its fingerprint under the same proof of "same file" as favourites
//! (`db::ClipStmts::upsert`) and are otherwise left alone (never merged on a guess). Two copies of one recording share their tags (documented, as for
//! favourites).
//!
//! * **Names** ([`clean_name`], [`name_key`]): trimmed, inner whitespace runs collapsed to one space, 1..=[`MAX_NAME`] characters, no control
//!   characters. Uniqueness is decided by the Unicode case-folded form (`str::to_lowercase`, so `Łódź` = `łódź`); canonically equivalent but differently
//!   encoded text (composed vs decomposed accents) counts as different — no normalisation table is shipped (documented limit).
//! * **Deleting** a tag or a collection removes only its membership rows. Deleting a tag that a smart collection still refers to is allowed; the
//!   rule then reports a dangling reference and shows nothing (see `rules`), it is never silently widened.
//! * **Bulk operations** act on exactly the clip ids passed (at most [`MAX_BULK`]); the caller decides which clips those are (the selection), nothing is
//!   applied to "all results" implicitly. One transaction per operation: all of it or none of it.
//! * **Notes** live in `user_data.note` (plain text, at most [`MAX_NOTE`] characters, `\r\n` normalised to `\n`). Clearing a note, a favourite and a game
//!   override together removes the row; tags and collections do not depend on that row.

use crate::db::{Library, LibraryError, Result};
use crate::paths;
use crate::query::Reader;
use crate::rules::{Rule, RuleError, fold};
use rusqlite::{OptionalExtension, params, params_from_iter};
use std::collections::HashMap;

/// Longest tag / collection name in characters.
pub const MAX_NAME: usize = 60;
/// Longest note in characters.
pub const MAX_NOTE: usize = 4000;
/// Most clips in one bulk operation.
pub const MAX_BULK: usize = 5000;
/// Most tags in the library (a guard against runaway scripts, far above any real use).
pub const MAX_TAGS: i64 = 2000;
/// Most collections.
pub const MAX_COLLECTIONS: i64 = 500;

/// A tag with the number of clips (rows of the index) that carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagInfo {
    /// Id.
    pub id: i64,
    /// Name as the user typed it (trimmed).
    pub name: String,
    /// Clips carrying it.
    pub clips: i64,
}

/// A manual collection with its size (clips of the index).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionInfo {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Member clips present in the index.
    pub clips: i64,
}

/// Validates and normalises a tag / collection name.
///
/// # Errors
/// `Invalid` with a message for the user.
pub fn clean_name(raw: &str) -> Result<String> {
    let mut out = String::with_capacity(raw.len());
    for part in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    if out.is_empty() {
        return Err(LibraryError::Invalid("nazwa nie może być pusta".into()));
    }
    if out.chars().count() > MAX_NAME {
        return Err(LibraryError::Invalid(format!(
            "nazwa jest zbyt długa (najwyżej {MAX_NAME} znaków)"
        )));
    }
    if out.chars().any(char::is_control) {
        return Err(LibraryError::Invalid(
            "nazwa nie może zawierać znaków sterujących".into(),
        ));
    }
    Ok(out)
}

/// The uniqueness key of a name (Unicode case folding of the cleaned name).
///
/// # Errors
/// As [`clean_name`].
pub fn name_key(raw: &str) -> Result<String> {
    Ok(fold(&clean_name(raw)?))
}

fn clean_note(raw: &str) -> Result<Option<String>> {
    let t = raw.replace("\r\n", "\n").replace('\r', "\n");
    let t = t.trim();
    if t.trim().is_empty() {
        return Ok(None);
    }
    if t.chars().count() > MAX_NOTE {
        return Err(LibraryError::Invalid(format!(
            "notatka jest zbyt długa (najwyżej {MAX_NOTE} znaków)"
        )));
    }
    if t.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(LibraryError::Invalid(
            "notatka zawiera niedozwolone znaki sterujące".into(),
        ));
    }
    Ok(Some(t.to_string()))
}

fn check_bulk(ids: &[i64]) -> Result<()> {
    if ids.len() > MAX_BULK {
        return Err(LibraryError::Invalid(format!(
            "zbyt wiele klipów w jednej operacji (najwyżej {MAX_BULK})"
        )));
    }
    Ok(())
}

const DROP_EMPTY_USER: &str =
    "DELETE FROM user_data WHERE favorite = 0 AND game_override IS NULL AND note IS NULL
       AND identity = (SELECT identity FROM clips WHERE id = ?1)";

impl Library {
    // ---- tags --------------------------------------------------------------------------------------------------------------------------

    /// Creates a tag, or returns the existing one with the same (case-folded) name.
    ///
    /// # Errors
    /// `Invalid` for a bad name or when the library already holds [`MAX_TAGS`] tags; SQLite errors.
    pub fn get_or_create_tag(&mut self, name: &str) -> Result<TagInfo> {
        let name = clean_name(name)?;
        let key = fold(&name);
        let tx = self.immediate_tx()?;
        let existing: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, name FROM tags WHERE name_key = ?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let info = if let Some((id, name)) = existing {
            TagInfo { id, name, clips: 0 }
        } else {
            let n: i64 = tx.query_row("SELECT COUNT(*) FROM tags", [], |r| r.get(0))?;
            if n >= MAX_TAGS {
                return Err(LibraryError::Invalid(
                    "osiągnięto limit liczby tagów".into(),
                ));
            }
            tx.execute(
                "INSERT INTO tags(name, name_key, created_ms) VALUES(?1, ?2, ?3)",
                params![name, key, paths::now_ms()],
            )?;
            TagInfo {
                id: tx.last_insert_rowid(),
                name,
                clips: 0,
            }
        };
        tx.commit()?;
        Ok(info)
    }

    /// Renames a tag. Changing only the letter case is allowed; a name that another tag already has is refused. Saved rules refer to the id, so they keep
    /// working.
    ///
    /// # Errors
    /// `Invalid` (bad name, duplicate, unknown tag); SQLite errors.
    pub fn rename_tag(&mut self, id: i64, new_name: &str) -> Result<()> {
        let name = clean_name(new_name)?;
        let key = fold(&name);
        let tx = self.immediate_tx()?;
        let clash: Option<i64> = tx
            .query_row(
                "SELECT id FROM tags WHERE name_key = ?1 AND id <> ?2",
                params![key, id],
                |r| r.get(0),
            )
            .optional()?;
        if clash.is_some() {
            return Err(LibraryError::Invalid(
                "tag o takiej nazwie już istnieje".into(),
            ));
        }
        let n = tx.execute(
            "UPDATE tags SET name = ?2, name_key = ?3 WHERE id = ?1",
            params![id, name, key],
        )?;
        if n == 0 {
            return Err(LibraryError::Invalid("nie ma takiego tagu".into()));
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes a tag and its assignments (nothing else). Returns the number of assignments removed.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn delete_tag(&mut self, id: i64) -> Result<u64> {
        let tx = self.immediate_tx()?;
        let n: i64 = tx.query_row(
            "SELECT COUNT(*) FROM clip_tags WHERE tag_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        tx.execute("DELETE FROM tags WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(u64::try_from(n).unwrap_or(0))
    }

    /// Adds (`assign = true`) or removes the tag for exactly these clips (row ids). Returns how many clips changed. Unknown ids and clips without an
    /// identity are skipped.
    ///
    /// # Errors
    /// `Invalid` (unknown tag, too many clips); SQLite errors.
    pub fn assign_tag(&mut self, clip_ids: &[i64], tag_id: i64, assign: bool) -> Result<u64> {
        check_bulk(clip_ids)?;
        let tx = self.immediate_tx()?;
        let known: Option<i64> = tx
            .query_row("SELECT id FROM tags WHERE id = ?1", [tag_id], |r| r.get(0))
            .optional()?;
        if known.is_none() {
            return Err(LibraryError::Invalid("nie ma takiego tagu".into()));
        }
        let now = paths::now_ms();
        let mut changed = 0_u64;
        for id in clip_ids {
            let n = if assign {
                tx.execute(
                    "INSERT OR IGNORE INTO clip_tags(identity, tag_id, added_ms)
                     SELECT identity, ?2, ?3 FROM clips WHERE id = ?1 AND identity IS NOT NULL",
                    params![id, tag_id, now],
                )?
            } else {
                tx.execute(
                    "DELETE FROM clip_tags WHERE tag_id = ?2 AND identity = (SELECT identity FROM clips WHERE id = ?1)",
                    params![id, tag_id],
                )?
            };
            changed += n as u64;
        }
        tx.commit()?;
        Ok(changed)
    }

    // ---- collections -------------------------------------------------------------------------------------------------------------------

    /// Creates a manual collection.
    ///
    /// # Errors
    /// `Invalid` (bad or duplicate name, limit); SQLite errors.
    pub fn create_collection(&mut self, name: &str) -> Result<CollectionInfo> {
        let name = clean_name(name)?;
        let key = fold(&name);
        let tx = self.immediate_tx()?;
        let n: i64 = tx.query_row("SELECT COUNT(*) FROM collections", [], |r| r.get(0))?;
        if n >= MAX_COLLECTIONS {
            return Err(LibraryError::Invalid(
                "osiągnięto limit liczby kolekcji".into(),
            ));
        }
        let now = paths::now_ms();
        let r = tx.execute(
            "INSERT INTO collections(name, name_key, created_ms, updated_ms) VALUES(?1, ?2, ?3, ?3)",
            params![name, key, now],
        );
        if let Err(rusqlite::Error::SqliteFailure(e, _)) = &r
            && e.code == rusqlite::ErrorCode::ConstraintViolation
        {
            return Err(LibraryError::Invalid(
                "kolekcja o takiej nazwie już istnieje".into(),
            ));
        }
        r?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(CollectionInfo { id, name, clips: 0 })
    }

    /// Renames a collection.
    ///
    /// # Errors
    /// `Invalid` (bad or duplicate name, unknown collection); SQLite errors.
    pub fn rename_collection(&mut self, id: i64, new_name: &str) -> Result<()> {
        let name = clean_name(new_name)?;
        let key = fold(&name);
        let tx = self.immediate_tx()?;
        let clash: Option<i64> = tx
            .query_row(
                "SELECT id FROM collections WHERE name_key = ?1 AND id <> ?2",
                params![key, id],
                |r| r.get(0),
            )
            .optional()?;
        if clash.is_some() {
            return Err(LibraryError::Invalid(
                "kolekcja o takiej nazwie już istnieje".into(),
            ));
        }
        let n = tx.execute(
            "UPDATE collections SET name = ?2, name_key = ?3, updated_ms = ?4 WHERE id = ?1",
            params![id, name, key, paths::now_ms()],
        )?;
        if n == 0 {
            return Err(LibraryError::Invalid("nie ma takiej kolekcji".into()));
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes a collection: only the collection and its membership list disappear — never a recording, a tag, a note or an edit. Returns the number of
    /// memberships removed.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn delete_collection(&mut self, id: i64) -> Result<u64> {
        let tx = self.immediate_tx()?;
        let n: i64 = tx.query_row(
            "SELECT COUNT(*) FROM collection_clips WHERE collection_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        tx.execute("DELETE FROM collections WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(u64::try_from(n).unwrap_or(0))
    }

    /// Adds clips to a collection (`add = true`) or removes exactly these memberships. Returns how many memberships changed.
    ///
    /// # Errors
    /// `Invalid` (unknown collection, too many clips); SQLite errors.
    pub fn collection_members(
        &mut self,
        collection_id: i64,
        clip_ids: &[i64],
        add: bool,
    ) -> Result<u64> {
        check_bulk(clip_ids)?;
        let tx = self.immediate_tx()?;
        let known: Option<i64> = tx
            .query_row(
                "SELECT id FROM collections WHERE id = ?1",
                [collection_id],
                |r| r.get(0),
            )
            .optional()?;
        if known.is_none() {
            return Err(LibraryError::Invalid("nie ma takiej kolekcji".into()));
        }
        let now = paths::now_ms();
        let mut changed = 0_u64;
        for id in clip_ids {
            let n = if add {
                tx.execute(
                    "INSERT OR IGNORE INTO collection_clips(collection_id, identity, added_ms)
                     SELECT ?2, identity, ?3 FROM clips WHERE id = ?1 AND identity IS NOT NULL",
                    params![id, collection_id, now],
                )?
            } else {
                tx.execute(
                    "DELETE FROM collection_clips WHERE collection_id = ?2 AND identity = (SELECT identity FROM clips WHERE id = ?1)",
                    params![id, collection_id],
                )?
            };
            changed += n as u64;
        }
        if changed > 0 {
            tx.execute(
                "UPDATE collections SET updated_ms = ?2 WHERE id = ?1",
                params![collection_id, now],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    // ---- notes and favourites ----------------------------------------------------------------------------------------------------------

    /// Sets or clears the note of a clip (plain text; an empty or whitespace-only text clears it).
    ///
    /// # Errors
    /// `Invalid` (too long, control characters); SQLite errors.
    pub fn set_note(&mut self, clip_id: i64, note: &str) -> Result<()> {
        let note = clean_note(note)?;
        let tx = self.immediate_tx()?;
        tx.execute(
            "INSERT INTO user_data(identity, note, created_ms, updated_ms, last_path, last_seen_ms)
             SELECT identity, ?2, ?3, ?3, path, last_seen_ms FROM clips WHERE id = ?1 AND identity IS NOT NULL
             ON CONFLICT(identity) DO UPDATE SET note = excluded.note, updated_ms = excluded.updated_ms",
            params![clip_id, note, paths::now_ms()],
        )?;
        tx.execute(DROP_EMPTY_USER, [clip_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Marks or unmarks exactly these clips as favourites in one transaction.
    ///
    /// # Errors
    /// `Invalid` (too many clips); SQLite errors.
    pub fn set_favorites(&mut self, clip_ids: &[i64], favorite: bool) -> Result<usize> {
        check_bulk(clip_ids)?;
        let tx = self.immediate_tx()?;
        let now = paths::now_ms();
        let mut changed = 0;
        for id in clip_ids {
            // only clips that exist, have an identity and are not already in the requested state count as changed
            let current: Option<i64> = tx
                .query_row(
                    "SELECT COALESCE((SELECT u.favorite FROM user_data u WHERE u.identity = c.identity), 0)
                     FROM clips c WHERE c.id = ?1 AND c.identity IS NOT NULL",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            match current {
                Some(cur) if (cur != 0) != favorite => changed += 1,
                _ => continue,
            }
            tx.execute(
                "INSERT INTO user_data(identity, favorite, created_ms, updated_ms, last_path, last_seen_ms)
                 SELECT identity, ?2, ?3, ?3, path, last_seen_ms FROM clips WHERE id = ?1 AND identity IS NOT NULL
                 ON CONFLICT(identity) DO UPDATE SET favorite = excluded.favorite, updated_ms = excluded.updated_ms",
                params![id, i64::from(favorite), now],
            )?;
            tx.execute(DROP_EMPTY_USER, [id])?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Number of tag assignments and collection memberships whose clip is not in the index right now (folder removed from the library, drive missing). They
    /// are kept; nothing deletes them automatically.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn orphaned_organization_count(&self) -> Result<(i64, i64)> {
        let t = self.conn.query_row(
            "SELECT COUNT(*) FROM clip_tags t WHERE NOT EXISTS (SELECT 1 FROM clips c WHERE c.identity = t.identity)",
            [],
            |r| r.get(0),
        )?;
        let m = self.conn.query_row(
            "SELECT COUNT(*) FROM collection_clips t WHERE NOT EXISTS (SELECT 1 FROM clips c WHERE c.identity = t.identity)",
            [],
            |r| r.get(0),
        )?;
        Ok((t, m))
    }
}

impl Reader {
    /// All tags with the number of clips that carry them, sorted by name.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn tags(&self) -> Result<Vec<TagInfo>> {
        let mut st = self.conn.prepare(
            "SELECT t.id, t.name, (SELECT COUNT(*) FROM clip_tags ct JOIN clips c ON c.identity = ct.identity WHERE ct.tag_id = t.id)
             FROM tags t ORDER BY t.name_key, t.id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(TagInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                clips: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// All manual collections with their sizes, sorted by name.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn collections(&self) -> Result<Vec<CollectionInfo>> {
        let mut st = self.conn.prepare(
            "SELECT k.id, k.name, (SELECT COUNT(*) FROM collection_clips m JOIN clips c ON c.identity = m.identity WHERE m.collection_id = k.id)
             FROM collections k ORDER BY k.name_key, k.id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(CollectionInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                clips: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Tags of several clips in ONE query (no per-clip round trip): identity → tags sorted by name. At most [`MAX_BULK`] identities.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn tags_of(&self, identities: &[&str]) -> Result<HashMap<String, Vec<TagInfo>>> {
        let mut out: HashMap<String, Vec<TagInfo>> = HashMap::new();
        for chunk in identities.chunks(500).take(MAX_BULK / 500) {
            if chunk.is_empty() {
                continue;
            }
            let marks = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT ct.identity, t.id, t.name FROM clip_tags ct JOIN tags t ON t.id = ct.tag_id WHERE ct.identity IN ({marks}) ORDER BY t.name_key, t.id"
            );
            let mut st = self.conn.prepare(&sql)?;
            let rows = st.query_map(params_from_iter(chunk.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    TagInfo {
                        id: r.get(1)?,
                        name: r.get(2)?,
                        clips: 0,
                    },
                ))
            })?;
            for r in rows {
                let (i, t) = r?;
                out.entry(i).or_default().push(t);
            }
        }
        Ok(out)
    }

    /// Ids of the collections one clip belongs to.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn collections_of(&self, identity: &str) -> Result<Vec<i64>> {
        let mut st = self.conn.prepare(
            "SELECT m.collection_id FROM collection_clips m JOIN collections k ON k.id = m.collection_id WHERE m.identity = ?1 ORDER BY k.name_key",
        )?;
        let rows = st.query_map([identity], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// The note of a clip (by identity), if any.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn note(&self, identity: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT note FROM user_data WHERE identity = ?1",
                [identity],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    /// Checks that every tag and collection the rule refers to still exists. Returns one error per missing reference (empty = fine).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn rule_problems(&self, rule: &Rule) -> Result<Vec<RuleError>> {
        let mut out = Vec::new();
        for id in rule.tag_ids() {
            let n: i64 =
                self.conn
                    .query_row("SELECT COUNT(*) FROM tags WHERE id = ?1", [id], |r| {
                        r.get(0)
                    })?;
            if n == 0 {
                out.push(RuleError::Dangling("tag", id));
            }
        }
        for id in rule.collection_ids() {
            let n: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM collections WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?;
            if n == 0 {
                out.push(RuleError::Dangling("kolekcja", id));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned_and_compared_with_unicode_folding() {
        assert_eq!(clean_name("  Do   montażu \t").unwrap(), "Do montażu");
        assert_eq!(name_key("ŁÓDŹ").unwrap(), name_key("łódź").unwrap());
        assert_eq!(name_key("Clutch").unwrap(), name_key("cLUTCH").unwrap());
        assert_ne!(name_key("a b").unwrap(), name_key("ab").unwrap());
        assert!(clean_name("   ").is_err());
        assert!(clean_name("bad\u{7}name").is_err());
        assert!(clean_name(&"x".repeat(MAX_NAME + 1)).is_err());
        assert!(clean_name(&"x".repeat(MAX_NAME)).is_ok());
        // any language, symbols and emoji are allowed
        assert!(clean_name("🔥 Najlepsze akcje — 最高").is_ok());
    }

    #[test]
    fn notes_are_normalised_and_limited() {
        assert_eq!(clean_note("  \n").unwrap(), None);
        assert_eq!(clean_note("a\r\nb  \n").unwrap().unwrap(), "a\nb");
        assert!(clean_note(&"x".repeat(MAX_NOTE + 1)).is_err());
        assert!(clean_note("x\u{0}y").is_err());
        assert_eq!(clean_note("tab\there").unwrap().unwrap(), "tab\there");
    }
}
