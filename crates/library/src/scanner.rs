//! Folder scanner: incremental, cancellable, read-only with respect to the user's files.
//!
//! Rules (each is covered by a test in `tests/scanner.rs`):
//! * only the folders the user registered are read; reparse points (symlinks, junctions) are NOT followed unless asked, which also prevents loops;
//! * a file is re-probed only when it is new or its size / modification time changed (or its metadata never completed);
//! * a file modified in the last `settle_ms` is recorded but not probed (another application may still be writing it);
//! * probing is bounded: at most `probe_workers` files at a time, one batch in memory, every probe under a deadline and the cancel token;
//! * a folder that cannot be reached marks its clips *unavailable* — nothing is deleted; a file that is gone from a reachable folder is marked
//!   *missing* — its record (and the user's data) is kept; files are never touched.

use crate::db::{ClipStmts, ClipWrite, FolderInfo, Library, LibraryError, Result, clean_game};
use crate::identity;
use crate::paths;
use media_core::budget::CancelToken;
use media_core::model::{MediaMetadata, MetaState};
use media_core::probe::{ProbeError, ProbeLimits, probe_file};
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Scanner configuration.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Parallel probe workers (bounded; 1–8).
    pub probe_workers: usize,
    /// Files handled per database transaction and per probe round.
    pub batch: usize,
    /// A file modified more recently than this is not probed yet.
    pub settle_ms: i64,
    /// Follow symlinks/junctions (default off).
    pub follow_reparse: bool,
    /// Deepest directory level scanned below the folder root.
    pub max_depth: usize,
    /// Probe limits.
    pub probe: ProbeLimits,
    /// Minimum interval between progress callbacks.
    pub progress_interval_ms: u128,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            probe_workers: 2,
            batch: 128,
            settle_ms: 2000,
            follow_reparse: false,
            max_depth: 64,
            probe: ProbeLimits::default(),
            progress_interval_ms: 100,
        }
    }
}

/// Counters of a scan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanProgress {
    /// Directories read.
    pub dirs: u64,
    /// Candidate media files seen.
    pub files_seen: u64,
    /// New clips.
    pub new: u64,
    /// Clips whose file changed and was probed again.
    pub changed: u64,
    /// Clips found unchanged (not probed).
    pub unchanged: u64,
    /// Probes that ended in `Damaged`.
    pub damaged: u64,
    /// Probes that ended in `Unsupported`.
    pub unsupported: u64,
    /// Probes that failed transiently (retried next scan).
    pub probe_errors: u64,
    /// Files skipped because they were modified moments ago.
    pub unsettled: u64,
    /// Reparse points skipped.
    pub skipped_reparse: u64,
    /// Folders skipped because they are the private buffer of Instant Replay (marker file; Task 049).
    pub skipped_own_buffer: u64,
    /// Files with unsupported extensions ignored.
    pub skipped_other_ext: u64,
    /// Files whose path is not valid Unicode (not representable in the database; skipped and counted).
    pub skipped_non_unicode: u64,
    /// Directories or entries that could not be read.
    pub dir_errors: u64,
    /// Clips marked missing at the end.
    pub marked_missing: u64,
    /// Clips marked unavailable at the end.
    pub marked_unavailable: u64,
    /// Index records dropped because the file is no longer part of the folder (still exists on disk).
    pub detached: u64,
    /// Clips whose placeholder identity (schema v1 migration, or a file that could not be read before) became a content fingerprint.
    pub identity_resolved: u64,
    /// Files that were probed but whose content fingerprint could not be read (the weak identity stays until a later scan).
    pub identity_unresolved: u64,
}

/// How a scan ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanOutcome {
    /// The whole folder was read.
    Completed,
    /// Cancelled; what was processed is saved, nothing was marked missing.
    Cancelled,
    /// The folder is not reachable; its clips were marked unavailable, nothing was deleted.
    FolderUnavailable(String),
}

/// Result of a scan.
#[derive(Debug, Clone)]
pub struct ScanReport {
    /// Final counters.
    pub progress: ScanProgress,
    /// How it ended.
    pub outcome: ScanOutcome,
    /// Wall time.
    pub elapsed_ms: u128,
}

/// What the index already knows about a path: (id, size, modified date, meta state, identity).
type KnownRow = (i64, i64, Option<i64>, i64, Option<String>);

struct Candidate {
    path: String,
    key: String,
    name: String,
    size: i64,
    modified_ms: Option<i64>,
    created_ms: Option<i64>,
}

enum Decision {
    Unchanged(i64),
    /// `upgrade`: the file itself did not change, only its placeholder identity is replaced by a fingerprint.
    Probe {
        existing: Option<i64>,
        upgrade: bool,
    },
    Unsettled {
        existing: Option<i64>,
    },
}

struct ProbeOutcome {
    result: std::result::Result<MediaMetadata, ProbeError>,
    /// Content fingerprints (see `identity`), `None` when they could not be read.
    fingerprint: Option<identity::Fingerprints>,
}

impl Library {
    /// Scans one folder. `progress` is called at most every `progress_interval_ms` and once at the end.
    ///
    /// # Errors
    /// Database errors. Problems with the folder or its files are not errors: they are counted in the report.
    pub fn scan_folder(
        &mut self,
        folder_id: i64,
        opts: &ScanOptions,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(&ScanProgress),
    ) -> Result<ScanReport> {
        let t0 = Instant::now();
        let folder = self
            .folder(folder_id)?
            .ok_or_else(|| LibraryError::Invalid("unknown folder".into()))?;
        let mut prog = ScanProgress::default();
        // 1. is the folder reachable?
        let root = PathBuf::from(&folder.path);
        if let Err(reason) = check_root(&root) {
            return self.finish_unavailable(&folder, reason, prog, t0, progress);
        }
        let started = paths::now_ms();
        self.conn.execute(
            "UPDATE folders SET availability = 1, last_scan_started_ms = ?2 WHERE id = ?1",
            params![folder_id, started],
        )?;
        let gen_no = self.next_generation()?;
        let folder_keys: HashMap<i64, String> = self
            .list_folders()?
            .into_iter()
            .map(|f| (f.id, paths::path_key(&f.path)))
            .collect();
        let game = clean_game(folder.default_game.as_deref());

        // 2. walk + process in batches
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.clone(), 0)];
        let mut batch: Vec<Candidate> = Vec::with_capacity(opts.batch);
        let mut failed_dirs: Vec<String> = Vec::new();
        let mut last_report = Instant::now();
        let mut cancelled = false;
        'walk: while let Some((dir, depth)) = stack.pop() {
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            let rd = match std::fs::read_dir(&dir) {
                Ok(r) => r,
                Err(_) => {
                    prog.dir_errors += 1;
                    failed_dirs.push(paths::path_key(&dir.to_string_lossy()));
                    continue;
                }
            };
            if paths::is_replay_buffer_dir(&dir) {
                prog.skipped_own_buffer += 1;
                continue;
            }
            prog.dirs += 1;
            for entry in rd {
                if cancel.is_cancelled() {
                    cancelled = true;
                    break 'walk;
                }
                let Ok(entry) = entry else {
                    prog.dir_errors += 1;
                    failed_dirs.push(paths::path_key(&dir.to_string_lossy()));
                    continue;
                };
                let Ok(md) = entry.metadata() else {
                    prog.dir_errors += 1;
                    continue;
                };
                if paths::is_reparse_point(&md) && !opts.follow_reparse {
                    prog.skipped_reparse += 1;
                    continue;
                }
                // with follow enabled the real target decides what the entry is
                let md = if paths::is_reparse_point(&md) {
                    match std::fs::metadata(entry.path()) {
                        Ok(m) => m,
                        Err(_) => {
                            prog.dir_errors += 1;
                            continue;
                        }
                    }
                } else {
                    md
                };
                if md.is_dir() {
                    if folder.recursive && depth < opts.max_depth {
                        stack.push((entry.path(), depth + 1));
                    }
                    continue;
                }
                if !md.is_file() {
                    continue;
                }
                let name_os = entry.file_name();
                let Some(name) = name_os.to_str() else {
                    prog.skipped_non_unicode += 1;
                    continue;
                };
                if !paths::is_supported_name(name) {
                    prog.skipped_other_ext += 1;
                    continue;
                }
                let full = entry.path();
                let Some(path) = full.to_str() else {
                    prog.skipped_non_unicode += 1;
                    continue;
                };
                prog.files_seen += 1;
                batch.push(Candidate {
                    key: paths::path_key(path),
                    path: path.to_string(),
                    name: name.to_string(),
                    size: i64::try_from(md.len()).unwrap_or(i64::MAX),
                    modified_ms: paths::unix_ms(md.modified()),
                    created_ms: paths::unix_ms(md.created()),
                });
                if batch.len() >= opts.batch {
                    self.process_batch(
                        &mut batch,
                        folder_id,
                        &folder_keys,
                        game.as_deref(),
                        gen_no,
                        opts,
                        cancel,
                        &mut prog,
                    )?;
                    if last_report.elapsed().as_millis() >= opts.progress_interval_ms {
                        progress(&prog);
                        last_report = Instant::now();
                    }
                    if cancel.is_cancelled() {
                        cancelled = true;
                        break 'walk;
                    }
                }
            }
        }
        if !cancelled && !batch.is_empty() {
            self.process_batch(
                &mut batch,
                folder_id,
                &folder_keys,
                game.as_deref(),
                gen_no,
                opts,
                cancel,
                &mut prog,
            )?;
        }
        if cancel.is_cancelled() {
            cancelled = true;
        }

        // 3. reconcile only after a complete walk
        let mut outcome = ScanOutcome::Completed;
        if cancelled {
            outcome = ScanOutcome::Cancelled;
        } else if let Err(reason) = check_root(&root) {
            // the folder went away during the scan: say so, mark nothing missing
            return self.finish_unavailable(&folder, reason, prog, t0, progress);
        } else {
            self.reconcile(&folder, gen_no, &failed_dirs, &mut prog)?;
        }
        let text = match &outcome {
            ScanOutcome::Cancelled => "cancelled".to_string(),
            _ => format!(
                "ok: {} files ({} new, {} changed, {} unchanged), {} damaged, {} unsupported, {} dir errors",
                prog.files_seen,
                prog.new,
                prog.changed,
                prog.unchanged,
                prog.damaged,
                prog.unsupported,
                prog.dir_errors
            ),
        };
        self.conn.execute(
            "UPDATE folders SET last_scan_finished_ms = ?2, last_scan_result = ?3 WHERE id = ?1",
            params![folder_id, paths::now_ms(), text],
        )?;
        let _ = self.checkpoint(false);
        progress(&prog);
        Ok(ScanReport {
            progress: prog,
            outcome,
            elapsed_ms: t0.elapsed().as_millis(),
        })
    }

    fn next_generation(&mut self) -> Result<i64> {
        let tx = self.immediate_tx()?;
        let cur: Option<String> = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'scan_generation'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let next = cur.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0) + 1;
        tx.execute(
            "INSERT INTO meta(key, value) VALUES('scan_generation', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [next.to_string()],
        )?;
        tx.commit()?;
        Ok(next)
    }

    fn finish_unavailable(
        &mut self,
        folder: &FolderInfo,
        reason: String,
        mut prog: ScanProgress,
        t0: Instant,
        progress: &mut dyn FnMut(&ScanProgress),
    ) -> Result<ScanReport> {
        let tx = self.immediate_tx()?;
        tx.execute(
            "UPDATE folders SET availability = 2, last_scan_finished_ms = ?2, last_scan_result = ?3 WHERE id = ?1",
            params![folder.id, paths::now_ms(), format!("unavailable: {reason}")],
        )?;
        // clips that exist only through this folder (or whose other folders are unavailable too) become "unavailable" — never deleted
        prog.marked_unavailable = tx.execute(
            "UPDATE clips SET availability = 3 WHERE availability = 1
               AND id IN (SELECT clip_id FROM clip_folders WHERE folder_id = ?1)
               AND NOT EXISTS (SELECT 1 FROM clip_folders m2 JOIN folders f2 ON f2.id = m2.folder_id
                               WHERE m2.clip_id = clips.id AND m2.folder_id <> ?1 AND f2.availability = 1)",
            [folder.id],
        )? as u64;
        tx.commit()?;
        progress(&prog);
        Ok(ScanReport {
            progress: prog,
            outcome: ScanOutcome::FolderUnavailable(reason),
            elapsed_ms: t0.elapsed().as_millis(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn process_batch(
        &mut self,
        batch: &mut Vec<Candidate>,
        folder_id: i64,
        folder_keys: &HashMap<i64, String>,
        game: Option<&str>,
        gen_no: i64,
        opts: &ScanOptions,
        cancel: &CancelToken,
        prog: &mut ScanProgress,
    ) -> Result<()> {
        let cands: Vec<Candidate> = std::mem::take(batch);
        let now = paths::now_ms();
        // decide what each file needs (reads only)
        let mut decisions: Vec<Decision> = Vec::with_capacity(cands.len());
        {
            let mut st = self.conn.prepare(
                "SELECT id, size_bytes, modified_ms, meta_state, identity FROM clips WHERE path_key = ?1",
            )?;
            for c in &cands {
                let row: Option<KnownRow> = st
                    .query_row([&c.key], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                    })
                    .optional()?;
                let unsettled = c
                    .modified_ms
                    .is_some_and(|m| paths::is_unsettled(now, m, opts.settle_ms));
                decisions.push(match row {
                    Some((id, size, mtime, state, ident))
                        if size == c.size
                            && mtime == c.modified_ms
                            && state != MetaState::Pending.as_i64()
                            && ident
                                .as_deref()
                                .is_some_and(|i| !identity::needs_upgrade(i)) =>
                    {
                        Decision::Unchanged(id)
                    }
                    Some((id, ..)) if unsettled => Decision::Unsettled { existing: Some(id) },
                    None if unsettled => Decision::Unsettled { existing: None },
                    Some((id, size, mtime, state, _)) => Decision::Probe {
                        existing: Some(id),
                        // same file, only the identity is a placeholder: not a change of the clip
                        upgrade: size == c.size
                            && mtime == c.modified_ms
                            && state != MetaState::Pending.as_i64(),
                    },
                    None => Decision::Probe {
                        existing: None,
                        upgrade: false,
                    },
                });
            }
        }
        // probe what needs it, in parallel, bounded
        let todo: Vec<usize> = decisions
            .iter()
            .enumerate()
            .filter(|(_, d)| matches!(d, Decision::Probe { .. }))
            .map(|(i, _)| i)
            .collect();
        let outcomes: Vec<Mutex<Option<ProbeOutcome>>> =
            todo.iter().map(|_| Mutex::new(None)).collect();
        if !todo.is_empty() {
            let next = AtomicUsize::new(0);
            let workers = opts.probe_workers.clamp(1, 8).min(todo.len());
            std::thread::scope(|s| {
                for _ in 0..workers {
                    s.spawn(|| {
                        loop {
                            let k = next.fetch_add(1, Ordering::Relaxed);
                            if k >= todo.len() || cancel.is_cancelled() {
                                break;
                            }
                            let c = &cands[todo[k]];
                            let mut result = probe_file(
                                std::path::Path::new(&c.path),
                                &opts.probe,
                                Some(cancel),
                            );
                            // a file that changed while it was being read gave a result of unknown quality
                            if result.is_ok()
                                && let Ok(md) = std::fs::metadata(&c.path)
                                && (i64::try_from(md.len()).unwrap_or(-1) != c.size
                                    || paths::unix_ms(md.modified()) != c.modified_ms)
                            {
                                result = Err(ProbeError::Io(
                                    "file changed while it was being probed".into(),
                                ));
                            }
                            // identity: bounded read of head and tail, on this worker (never the UI thread)
                            let fingerprint = if cancel.is_cancelled() {
                                None
                            } else {
                                u64::try_from(c.size).ok().and_then(|sz| {
                                    identity::fingerprints(std::path::Path::new(&c.path), sz).ok()
                                })
                            };
                            if let Ok(mut slot) = outcomes[k].lock() {
                                *slot = Some(ProbeOutcome {
                                    result,
                                    fingerprint,
                                });
                            }
                        }
                    });
                }
            });
        }
        // write the batch in one transaction
        let tx = self.immediate_tx()?;
        let mut stmts = ClipStmts::new(&tx)?;
        let mut ti = 0usize;
        for (i, c) in cands.iter().enumerate() {
            match &decisions[i] {
                Decision::Unchanged(id) => {
                    stmts.touch(*id, gen_no)?;
                    attach(&tx, &mut stmts, folder_id, *id, folder_keys, &c.key)?;
                    prog.unchanged += 1;
                }
                Decision::Unsettled { existing } => {
                    let ident = identity::wip(&c.key);
                    let w = ClipWrite {
                        path: &c.path,
                        key: &c.key,
                        file_name: &c.name,
                        size: c.size,
                        created_ms: c.created_ms,
                        modified_ms: c.modified_ms,
                        meta: None,
                        state: MetaState::Pending,
                        error: Some("modified moments ago; probed at the next scan"),
                        gen_no,
                        folder_id,
                        folder_game: game,
                        identity: &ident,
                        prior_identity: None,
                        same_file: false,
                    };
                    let id = stmts.upsert(&w)?;
                    attach(&tx, &mut stmts, folder_id, id, folder_keys, &c.key)?;
                    prog.unsettled += 1;
                    if existing.is_none() {
                        prog.new += 1;
                    }
                }
                Decision::Probe { existing, upgrade } => {
                    let slot = ti;
                    ti += 1;
                    let outcome = outcomes[slot].lock().ok().and_then(|mut o| o.take());
                    let Some(outcome) = outcome else {
                        continue; // cancelled before this file was probed: left as it was, retried at the next scan
                    };
                    let (meta, state, error) = match &outcome.result {
                        Ok(m) => (Some(m), m.state(), None),
                        Err(e) => {
                            let st = if e.is_transient() {
                                MetaState::Pending
                            } else {
                                e.meta_state()
                            };
                            match e {
                                ProbeError::Damaged(_) => prog.damaged += 1,
                                ProbeError::NotSupported(_) => prog.unsupported += 1,
                                _ => prog.probe_errors += 1,
                            }
                            (None, st, Some(e.to_string()))
                        }
                    };
                    if matches!(&outcome.result, Err(ProbeError::Cancelled)) {
                        continue; // not a statement about the file
                    }
                    let ident = outcome.fingerprint.as_ref().map_or_else(
                        || identity::weak(&c.key, c.size, c.modified_ms),
                        |f| f.v2.clone(),
                    );
                    if outcome.fingerprint.is_none() {
                        prog.identity_unresolved += 1;
                    }
                    let w = ClipWrite {
                        path: &c.path,
                        key: &c.key,
                        file_name: &c.name,
                        size: c.size,
                        created_ms: c.created_ms,
                        modified_ms: c.modified_ms,
                        meta,
                        state,
                        error: error.as_deref(),
                        gen_no,
                        folder_id,
                        folder_game: game,
                        identity: &ident,
                        prior_identity: outcome.fingerprint.as_ref().map(|f| f.v1.as_str()),
                        same_file: *upgrade,
                    };
                    let id = stmts.upsert(&w)?;
                    attach(&tx, &mut stmts, folder_id, id, folder_keys, &c.key)?;
                    if existing.is_none() {
                        prog.new += 1;
                    } else if *upgrade {
                        if outcome.fingerprint.is_some() {
                            prog.identity_resolved += 1;
                        }
                    } else {
                        prog.changed += 1;
                    }
                }
            }
        }
        drop(stmts);
        tx.commit()?;
        Ok(())
    }

    /// Handles records of this folder that the complete walk did not see.
    fn reconcile(
        &mut self,
        folder: &FolderInfo,
        gen_no: i64,
        failed_dirs: &[String],
        prog: &mut ScanProgress,
    ) -> Result<()> {
        let unseen: Vec<(i64, String, String, i64)> = {
            let mut st = self.conn.prepare(
                "SELECT c.id, c.path, c.path_key, c.availability FROM clip_folders m JOIN clips c ON c.id = m.clip_id
                 WHERE m.folder_id = ?1 AND c.seen_gen < ?2",
            )?;
            let rows = st.query_map(params![folder.id, gen_no], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };
        if unseen.is_empty() {
            return Ok(());
        }
        let tx = self.immediate_tx()?;
        for (id, path, key, avail) in unseen {
            // a directory that could not be read says nothing about the files below it
            if failed_dirs.iter().any(|d| paths::is_under(&key, d)) {
                continue;
            }
            match std::fs::symlink_metadata(&path) {
                Ok(_) => {
                    // still on disk, but no longer part of this folder (non-recursive now, reparse point, different extension…)
                    tx.execute(
                        "DELETE FROM clip_folders WHERE folder_id = ?1 AND clip_id = ?2",
                        params![folder.id, id],
                    )?;
                    let other: Option<i64> = tx
                        .query_row(
                            "SELECT MIN(folder_id) FROM clip_folders WHERE clip_id = ?1",
                            [id],
                            |r| r.get(0),
                        )
                        .optional()?
                        .flatten();
                    match other {
                        None => {
                            tx.execute("DELETE FROM clips WHERE id = ?1", [id])?;
                            prog.detached += 1;
                        }
                        Some(f) => {
                            tx.execute(
                                "UPDATE clips SET folder_id = ?2 WHERE id = ?1 AND folder_id = ?3",
                                params![id, f, folder.id],
                            )?;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if avail != 2 {
                        tx.execute("UPDATE clips SET availability = 2 WHERE id = ?1", [id])?;
                    }
                    prog.marked_missing += 1;
                }
                Err(_) => {
                    if avail != 3 {
                        tx.execute("UPDATE clips SET availability = 3 WHERE id = ?1", [id])?;
                    }
                    prog.marked_unavailable += 1;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// Adds the membership of a clip in the scanned folder; the most specific (deepest) registered folder becomes the clip's primary one.
fn attach(
    tx: &rusqlite::Transaction<'_>,
    stmts: &mut ClipStmts<'_>,
    folder_id: i64,
    clip_id: i64,
    folder_keys: &HashMap<i64, String>,
    clip_key: &str,
) -> Result<()> {
    let (cur, game_source) = stmts.membership(folder_id, clip_id)?;
    if cur != folder_id {
        let deeper = match (folder_keys.get(&folder_id), folder_keys.get(&cur)) {
            (Some(new), Some(old)) => new.len() > old.len() && paths::is_under(clip_key, new),
            (Some(_), None) => true,
            _ => false,
        };
        if deeper {
            tx.execute(
                "UPDATE clips SET folder_id = ?2 WHERE id = ?1",
                params![clip_id, folder_id],
            )?;
            // the folder's game follows the primary folder unless the user assigned one
            if game_source.as_deref() != Some("user") {
                tx.execute(
                    "UPDATE clips SET game = (SELECT default_game FROM folders WHERE id = ?2),
                       game_source = CASE WHEN (SELECT default_game FROM folders WHERE id = ?2) IS NULL THEN NULL ELSE 'folder' END
                     WHERE id = ?1",
                    params![clip_id, folder_id],
                )?;
            }
        }
    }
    Ok(())
}

fn check_root(root: &std::path::Path) -> std::result::Result<(), String> {
    match std::fs::metadata(root) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err("the path is no longer a folder".into()),
        Err(e) => return Err(e.to_string()),
    }
    std::fs::read_dir(root)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// targeted update of explicit paths (Task 017-U, REQ-LIB-02: the watcher)
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// Most explicit paths one targeted update handles; more than this is the caller's cue to run a full (reconciling) scan instead.
pub const MAX_TARGETS: usize = 512;
/// Most files one targeted update collects from directories named among the paths.
pub const MAX_TARGET_FILES: usize = 4096;

/// What a targeted update found out about one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathResult {
    /// The file is in the index; `state` is its `MetaState` (as stored) and `changed` tells whether this update touched the row.
    Indexed {
        /// Stored metadata state.
        state: i64,
    },
    /// The path no longer exists: the clips under it were marked missing (never deleted).
    MarkedMissing(usize),
    /// The path cannot be read now (access, sharing): the clips under it were marked unavailable.
    MarkedUnavailable(usize),
    /// Not handled, with the reason (outside the folder, not a media extension, reparse point, ...).
    Skipped(&'static str),
}

/// Result of [`Library::scan_paths`].
#[derive(Debug, Clone, Default)]
pub struct PathsReport {
    /// Counters (same meaning as in a full scan).
    pub progress: ScanProgress,
    /// One entry per explicit path.
    pub results: Vec<(PathBuf, PathResult)>,
    /// More files than [`MAX_TARGET_FILES`] were found below directories: the rest was not looked at, run a full scan.
    pub truncated: bool,
}

impl Library {
    /// Updates the index for explicit paths only (no walk of the whole folder, no reconcile): a file that exists and is a supported media file is
    /// probed when new or changed (the same decision as a full scan, so an unchanged file costs one lookup); a path that is gone marks the clips under
    /// it MISSING; a directory path is walked (bounded). Nothing is ever deleted, no file is touched.
    ///
    /// The caller decides readiness (a file still being written must not be passed here yet); `opts.settle_ms` still applies as a second guard.
    ///
    /// # Errors
    /// Database errors; an unknown folder.
    pub fn scan_paths(
        &mut self,
        folder_id: i64,
        targets: &[PathBuf],
        opts: &ScanOptions,
        cancel: &CancelToken,
    ) -> Result<PathsReport> {
        let folder = self
            .folder(folder_id)?
            .ok_or_else(|| LibraryError::Invalid("unknown folder".into()))?;
        let mut rep = PathsReport::default();
        let root = PathBuf::from(&folder.path);
        let root_key = paths::path_key(&folder.path);
        let reachable = check_root(&root).is_ok();
        let mut cands: Vec<Candidate> = Vec::new();
        let mut files_budget = MAX_TARGET_FILES;
        for target in targets.iter().take(MAX_TARGETS) {
            let Some(tstr) = target.to_str() else {
                rep.results
                    .push((target.clone(), PathResult::Skipped("non-unicode name")));
                continue;
            };
            let key = paths::path_key(tstr);
            if !reachable {
                rep.results
                    .push((target.clone(), PathResult::Skipped("folder unavailable")));
                continue;
            }
            if key != root_key && !paths::is_under(&key, &root_key) {
                rep.results
                    .push((target.clone(), PathResult::Skipped("outside the folder")));
                continue;
            }
            if !folder.recursive
                && key != root_key
                && target
                    .parent()
                    .map(|p| paths::path_key(&p.to_string_lossy()))
                    != Some(root_key.clone())
            {
                rep.results.push((
                    target.clone(),
                    PathResult::Skipped("sub-folder of a non-recursive folder"),
                ));
                continue;
            }
            match std::fs::symlink_metadata(target) {
                Ok(md) if paths::is_reparse_point(&md) && !opts.follow_reparse => {
                    rep.progress.skipped_reparse += 1;
                    rep.results
                        .push((target.clone(), PathResult::Skipped("reparse point")));
                }
                Ok(md) if md.is_dir() => {
                    let mut stack = vec![(target.clone(), 0usize)];
                    while let Some((dir, depth)) = stack.pop() {
                        let Ok(rd) = std::fs::read_dir(&dir) else {
                            rep.progress.dir_errors += 1;
                            continue;
                        };
                        if paths::is_replay_buffer_dir(&dir) {
                            rep.progress.skipped_own_buffer += 1;
                            continue;
                        }
                        for entry in rd.flatten() {
                            let Ok(md) = entry.metadata() else { continue };
                            if paths::is_reparse_point(&md) && !opts.follow_reparse {
                                rep.progress.skipped_reparse += 1;
                                continue;
                            }
                            if md.is_dir() {
                                if folder.recursive && depth < opts.max_depth {
                                    stack.push((entry.path(), depth + 1));
                                }
                            } else if md.is_file() {
                                if files_budget == 0 {
                                    rep.truncated = true;
                                    break;
                                }
                                if let Some(c) = candidate_of(&entry.path(), &md) {
                                    files_budget -= 1;
                                    cands.push(c);
                                }
                            }
                        }
                    }
                    rep.results
                        .push((target.clone(), PathResult::Skipped("directory walked")));
                }
                Ok(md) if md.is_file() => match candidate_of(target, &md) {
                    Some(c) => {
                        rep.progress.files_seen += 1;
                        cands.push(c);
                    }
                    None => rep
                        .results
                        .push((target.clone(), PathResult::Skipped("not a media file"))),
                },
                Ok(_) => rep
                    .results
                    .push((target.clone(), PathResult::Skipped("not a file"))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let n = self.mark_under(folder_id, &key, 2)?;
                    rep.progress.marked_missing += n as u64;
                    rep.results
                        .push((target.clone(), PathResult::MarkedMissing(n)));
                }
                Err(_) => {
                    let n = self.mark_under(folder_id, &key, 3)?;
                    rep.progress.marked_unavailable += n as u64;
                    rep.results
                        .push((target.clone(), PathResult::MarkedUnavailable(n)));
                }
            }
        }
        if !cands.is_empty() && !cancel.is_cancelled() {
            let gen_no = self.next_generation()?;
            let folder_keys: HashMap<i64, String> = self
                .list_folders()?
                .into_iter()
                .map(|f| (f.id, paths::path_key(&f.path)))
                .collect();
            let game = clean_game(folder.default_game.as_deref());
            let keys: Vec<(PathBuf, String)> = cands
                .iter()
                .map(|c| (PathBuf::from(&c.path), c.key.clone()))
                .collect();
            while !cands.is_empty() {
                let n = cands.len().min(opts.batch.max(1));
                let mut batch: Vec<Candidate> = cands.drain(..n).collect();
                self.process_batch(
                    &mut batch,
                    folder_id,
                    &folder_keys,
                    game.as_deref(),
                    gen_no,
                    opts,
                    cancel,
                    &mut rep.progress,
                )?;
            }
            for (path, key) in keys {
                let state: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT meta_state FROM clips WHERE path_key = ?1",
                        [&key],
                        |r| r.get(0),
                    )
                    .optional()?;
                rep.results.push((
                    path,
                    state.map_or(PathResult::Skipped("not indexed (cancelled)"), |state| {
                        PathResult::Indexed { state }
                    }),
                ));
            }
        }
        Ok(rep)
    }

    /// Marks the clips of this folder at `key` (or below it) with `availability` (2 missing, 3 unavailable); returns how many rows changed.
    fn mark_under(&mut self, folder_id: i64, key: &str, availability: i64) -> Result<usize> {
        let prefix = format!("{}{}", key.trim_end_matches('\\'), '\\');
        let tx = self.immediate_tx()?;
        let n = tx.execute(
            "UPDATE clips SET availability = ?3
             WHERE availability != ?3 AND (path_key = ?1 OR substr(path_key, 1, ?4) = ?2)
               AND id IN (SELECT clip_id FROM clip_folders WHERE folder_id = ?5)",
            params![
                key,
                prefix,
                availability,
                i64::try_from(prefix.chars().count()).unwrap_or(0),
                folder_id
            ],
        )?;
        tx.commit()?;
        Ok(n)
    }
}

/// A scan candidate for a file, or `None` when it is not a supported media file (or is one of our own temporary files).
fn candidate_of(path: &std::path::Path, md: &std::fs::Metadata) -> Option<Candidate> {
    let name = path.file_name()?.to_str()?;
    if !paths::is_supported_name(name) || name.contains(".mf-tmp-") {
        return None;
    }
    let full = path.to_str()?;
    Some(Candidate {
        key: paths::path_key(full),
        path: full.to_string(),
        name: name.to_string(),
        size: i64::try_from(md.len()).unwrap_or(i64::MAX),
        modified_ms: paths::unix_ms(md.modified()),
        created_ms: paths::unix_ms(md.created()),
    })
}
