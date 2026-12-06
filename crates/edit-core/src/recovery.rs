//! Registry of unfinished saves and their recovery (Task 014, L-81).
//!
//! Before a temporary file is created, the job writes a small entry into the registry folder: job id, the owner process (id and creation time), the
//! state, the path of its temporary file and the planned final name. The entry is removed when the temporary file is gone for certain (published or
//! removed). When the program is killed, the entry stays, and the next start can tell what is left over.
//!
//! Rules (they are what the tests check):
//! * a file of a process that is still running is never touched (the owner is identified by id AND creation time, ids are reused);
//! * a file is only removed when the entry says it is ours: the entry parses, the owner is gone, the path is the registered one in the registered
//!   output folder, it has the temporary-file name of that very job, and it is a plain file (no link, no folder). Never by extension alone;
//! * anything else is KEPT and reported with a reason (unreadable entry, unproven owner, odd name, link ...): the user decides;
//! * a leftover is never completed, verified or published: an interrupted encode is not resumed;
//! * the registry holds paths of the user's files, so it lives in the application's data folder and its contents are never written to a public log.
//!
//! Pure `std`. The process-liveness test is injected (`is_alive`), so the module stays free of OS calls.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// File extension of a registry entry.
const ENTRY_EXT: &str = "mfjob";
/// First line of an entry.
const MAGIC: &str = "mf-job v1";
/// Largest entry read (an entry is a few hundred bytes; the bound stops a corrupt or hostile file from being read whole).
const MAX_ENTRY_BYTES: u64 = 16 * 1024;
/// Most entries one scan reads.
const MAX_ENTRIES: usize = 4096;

/// Where a job was when its entry was last written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    /// The temporary file is about to be created (it may not exist).
    Intent,
    /// The encoder/muxer is writing.
    Writing,
    /// The written file is being checked.
    Verifying,
    /// The checked file is being given its final name.
    Publishing,
}

impl JobState {
    fn text(self) -> &'static str {
        match self {
            JobState::Intent => "intent",
            JobState::Writing => "writing",
            JobState::Verifying => "verifying",
            JobState::Publishing => "publishing",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "intent" => JobState::Intent,
            "writing" => JobState::Writing,
            "verifying" => JobState::Verifying,
            "publishing" => JobState::Publishing,
            _ => return None,
        })
    }
}

/// The owner process of a job (id and creation time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    /// Process id.
    pub pid: u32,
    /// Creation time of the process (opaque number; 0 = unknown).
    pub start: u64,
}

/// One registry entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobEntry {
    /// Unique id of the job file (also part of the temporary file's name).
    pub id: String,
    /// Process that runs it.
    pub owner: Owner,
    /// State.
    pub state: JobState,
    /// 0-based index of the output file and the number of files of the save.
    pub file: (usize, usize),
    /// Temporary file.
    pub temp: PathBuf,
    /// Planned final path.
    pub target: PathBuf,
    /// Creation time (Unix seconds).
    pub created: u64,
}

fn no_newline(p: &Path) -> bool {
    !p.to_string_lossy().contains(['\n', '\r'])
}

impl JobEntry {
    fn render(&self) -> String {
        format!(
            "{MAGIC}\nid={}\npid={}\nstart={}\nstate={}\nfile={}/{}\ncreated={}\ntemp={}\ntarget={}\n",
            self.id,
            self.owner.pid,
            self.owner.start,
            self.state.text(),
            self.file.0,
            self.file.1,
            self.created,
            self.temp.display(),
            self.target.display()
        )
    }

    fn parse(text: &str) -> Result<JobEntry, String> {
        let mut lines = text.lines();
        if lines.next() != Some(MAGIC) {
            return Err("not a job entry of this version".into());
        }
        let mut id = None;
        let (mut pid, mut start, mut state, mut file, mut created) = (None, None, None, None, None);
        let (mut temp, mut target) = (None, None);
        for l in lines {
            let Some((k, v)) = l.split_once('=') else {
                return Err(format!(
                    "bad line '{}'",
                    l.chars().take(20).collect::<String>()
                ));
            };
            match k {
                "id" => id = Some(v.to_string()),
                "pid" => pid = v.parse::<u32>().ok(),
                "start" => start = v.parse::<u64>().ok(),
                "state" => state = JobState::parse(v),
                "file" => {
                    file = v.split_once('/').and_then(|(a, b)| {
                        Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?))
                    });
                }
                "created" => created = v.parse::<u64>().ok(),
                "temp" => temp = Some(PathBuf::from(v)),
                "target" => target = Some(PathBuf::from(v)),
                _ => {}
            }
        }
        let id = id.filter(|i| valid_id(i)).ok_or("missing or bad id")?;
        Ok(JobEntry {
            id,
            owner: Owner {
                pid: pid.ok_or("missing pid")?,
                start: start.ok_or("missing start")?,
            },
            state: state.ok_or("missing state")?,
            file: file.ok_or("missing file index")?,
            temp: temp.ok_or("missing temp path")?,
            target: target.ok_or("missing target path")?,
            created: created.ok_or("missing time")?,
        })
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A registry folder.
#[derive(Debug, Clone)]
pub struct Registry {
    dir: PathBuf,
}

/// The entry of one running job; the entry is removed by [`JobGuard::forget`] (call it only when the temporary file is gone for certain).
#[derive(Debug)]
pub struct JobGuard {
    path: PathBuf,
    entry: JobEntry,
}

impl JobGuard {
    /// The entry as last written.
    #[must_use]
    pub fn entry(&self) -> &JobEntry {
        &self.entry
    }

    /// Records a new state.
    pub fn set_state(&mut self, state: JobState) -> io::Result<()> {
        self.entry.state = state;
        write_atomic(&self.path, &self.entry.render())
    }

    /// Removes the entry: the temporary file was published or removed.
    pub fn forget(self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

impl Registry {
    /// Opens (creating it when needed) the registry folder `dir`.
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Registry {
            dir: dir.to_path_buf(),
        })
    }

    /// The folder.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Writes the entry of a job that is about to create `temp` for `target`. The entry exists BEFORE the temporary file does, so a crash between
    /// the two cannot leave a file that nobody knows about.
    pub fn begin(
        &self,
        id: &str,
        owner: Owner,
        file: (usize, usize),
        temp: &Path,
        target: &Path,
    ) -> io::Result<JobGuard> {
        if !valid_id(id) || !no_newline(temp) || !no_newline(target) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the job id or a path cannot be recorded",
            ));
        }
        let entry = JobEntry {
            id: id.to_string(),
            owner,
            state: JobState::Intent,
            file,
            temp: temp.to_path_buf(),
            target: target.to_path_buf(),
            created: now_secs(),
        };
        let path = self.dir.join(format!("{id}.{ENTRY_EXT}"));
        write_atomic(&path, &entry.render())?;
        Ok(JobGuard { path, entry })
    }
}

/// What a scan found for one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// The owner is running: left alone.
    Active(JobEntry),
    /// The owner is gone and the temporary file does not exist: only the entry is left.
    Stale(JobEntry),
    /// The owner is gone and the temporary file is provably ours.
    Abandoned {
        /// The entry.
        entry: JobEntry,
        /// Size of the leftover file.
        bytes: u64,
    },
    /// Something is not provable: nothing is deleted; the reason is told to the user.
    Ambiguous {
        /// Entry file (or the temporary file) concerned.
        path: PathBuf,
        /// Why.
        why: String,
    },
}

fn temp_name_matches(entry: &JobEntry) -> bool {
    let Some(name) = entry
        .temp
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
    else {
        return false;
    };
    let Some(target_name) = entry
        .target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
    else {
        return false;
    };
    name.starts_with(&format!(".{target_name}.mf-tmp-"))
        && name.ends_with(".part")
        && name.contains(&entry.id)
        && entry.temp.parent() == entry.target.parent()
}

/// Looks at every entry of the registry. `is_alive` says whether the owner process of an entry is running now (id and creation time).
pub fn scan(reg: &Registry, is_alive: &dyn Fn(Owner) -> bool) -> Vec<Finding> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(&reg.dir) else {
        return out;
    };
    for (n, e) in rd.flatten().enumerate() {
        if n >= MAX_ENTRIES {
            out.push(Finding::Ambiguous {
                path: reg.dir.clone(),
                why: format!("more than {MAX_ENTRIES} entries, the rest were not read"),
            });
            break;
        }
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some(ENTRY_EXT) {
            continue;
        }
        let read = (|| -> Result<JobEntry, String> {
            let md = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if !md.file_type().is_file() {
                return Err("the entry is not a plain file".into());
            }
            if md.len() > MAX_ENTRY_BYTES {
                return Err("the entry is unreasonably large".into());
            }
            let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let entry = JobEntry::parse(&text)?;
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            if stem.as_deref() != Some(entry.id.as_str()) {
                return Err("the entry's name does not match its id".into());
            }
            Ok(entry)
        })();
        let entry = match read {
            Ok(en) => en,
            Err(why) => {
                out.push(Finding::Ambiguous { path, why });
                continue;
            }
        };
        if entry.owner.start == 0 {
            out.push(Finding::Ambiguous {
                path,
                why: "the owner process cannot be proven to be gone (its start time was not recorded)"
                    .into(),
            });
            continue;
        }
        if is_alive(entry.owner) {
            out.push(Finding::Active(entry));
            continue;
        }
        match fs::symlink_metadata(&entry.temp) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => out.push(Finding::Stale(entry)),
            Err(e) => out.push(Finding::Ambiguous {
                path: entry.temp.clone(),
                why: format!("the temporary file cannot be examined: {e}"),
            }),
            Ok(md) => {
                if !md.file_type().is_file() {
                    out.push(Finding::Ambiguous {
                        path: entry.temp.clone(),
                        why: "the registered path is not a plain file (a link or a folder): left alone"
                            .into(),
                    });
                } else if !temp_name_matches(&entry) {
                    out.push(Finding::Ambiguous {
                        path: entry.temp.clone(),
                        why: "the file name is not the temporary name of this job: left alone"
                            .into(),
                    });
                } else {
                    out.push(Finding::Abandoned {
                        bytes: md.len(),
                        entry,
                    });
                }
            }
        }
    }
    out
}

/// What [`cleanup`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupReport {
    /// Leftover temporary files removed.
    pub removed_files: Vec<PathBuf>,
    /// Entries removed (stale ones and those of removed files).
    pub removed_entries: usize,
    /// Left alone because the owner is running.
    pub active: usize,
    /// Kept, with the reason.
    pub kept: Vec<(PathBuf, String)>,
}

/// Acts on the findings of [`scan`]. Stale entries (no file) are always dropped; abandoned files are removed only when `remove_abandoned` is true
/// (the caller asks the user, or has a standing setting); ambiguous cases are never touched.
pub fn cleanup(reg: &Registry, findings: &[Finding], remove_abandoned: bool) -> CleanupReport {
    let mut r = CleanupReport::default();
    let entry_path = |e: &JobEntry| reg.dir.join(format!("{}.{ENTRY_EXT}", e.id));
    for f in findings {
        match f {
            Finding::Active(_) => r.active += 1,
            Finding::Stale(e) => {
                if fs::remove_file(entry_path(e)).is_ok() {
                    r.removed_entries += 1;
                }
            }
            Finding::Abandoned { entry, .. } => {
                if remove_abandoned {
                    // checked again right before removing: still a plain file at the registered path
                    let still = fs::symlink_metadata(&entry.temp)
                        .is_ok_and(|m| m.file_type().is_file())
                        && temp_name_matches(entry);
                    if still && fs::remove_file(&entry.temp).is_ok() {
                        r.removed_files.push(entry.temp.clone());
                        if fs::remove_file(entry_path(entry)).is_ok() {
                            r.removed_entries += 1;
                        }
                    } else {
                        r.kept.push((
                            entry.temp.clone(),
                            "could not be removed or changed meanwhile".into(),
                        ));
                    }
                } else {
                    r.kept.push((
                        entry.temp.clone(),
                        "unfinished file of an earlier session, not removed (no permission given)"
                            .into(),
                    ));
                }
            }
            Finding::Ambiguous { path, why } => r.kept.push((path.clone(), why.clone())),
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "mf-edit-core-recovery-{}-{}-{tag}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&p).unwrap();
            Scratch(p)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if self.0.starts_with(std::env::temp_dir())
                && self
                    .0
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("mf-edit-core-recovery-"))
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    const DEAD: Owner = Owner {
        pid: 4242,
        start: 777,
    };
    const LIVE: Owner = Owner { pid: 1, start: 5 };

    fn alive(o: Owner) -> bool {
        o == LIVE
    }

    /// A registered job with a real temp file next to its target.
    fn job(s: &Scratch, reg: &Registry, id: &str, owner: Owner) -> (JobGuard, PathBuf, PathBuf) {
        let out = s.0.join("out");
        fs::create_dir_all(&out).unwrap();
        let target = out.join("clip.mp4");
        let temp = out.join(format!(".clip.mp4.mf-tmp-{id}.part"));
        let g = reg.begin(id, owner, (0, 1), &temp, &target).unwrap();
        fs::write(&temp, b"partial data").unwrap();
        (g, temp, target)
    }

    fn registry(s: &Scratch) -> Registry {
        Registry::open(&s.0.join("jobs")).unwrap()
    }

    #[test]
    fn entry_round_trips_and_a_forgotten_job_leaves_nothing() {
        let s = Scratch::new("rt");
        let reg = registry(&s);
        let (mut g, temp, _t) = job(&s, &reg, "job-1", DEAD);
        g.set_state(JobState::Writing).unwrap();
        let f = scan(&reg, &alive);
        assert!(
            matches!(&f[0], Finding::Abandoned { entry, bytes: 12 } if entry.state == JobState::Writing && entry.temp == temp)
        );
        g.forget();
        assert!(scan(&reg, &alive).is_empty());
    }

    #[test]
    fn a_running_owner_is_never_touched_even_if_asked_to_clean_everything() {
        let s = Scratch::new("live");
        let reg = registry(&s);
        let (_g, temp, _t) = job(&s, &reg, "job-live", LIVE);
        let f = scan(&reg, &alive);
        assert!(matches!(f[0], Finding::Active(_)));
        let r = cleanup(&reg, &f, true);
        assert_eq!(r.active, 1);
        assert!(temp.exists(), "the file of a running job must stay");
        assert!(r.removed_files.is_empty());
    }

    #[test]
    fn a_reused_pid_with_another_start_time_is_not_the_owner() {
        let s = Scratch::new("reuse");
        let reg = registry(&s);
        let (_g, temp, _t) = job(&s, &reg, "job-pid", Owner { pid: 1, start: 999 });
        // pid 1 is "running" (LIVE has start 5) but the entry says start 999 → another process: the job is abandoned
        let f = scan(&reg, &alive);
        assert!(matches!(f[0], Finding::Abandoned { .. }));
        let r = cleanup(&reg, &f, true);
        assert_eq!(r.removed_files, vec![temp.clone()]);
        assert!(!temp.exists());
    }

    #[test]
    fn abandoned_files_are_kept_unless_removal_is_allowed_and_nothing_else_is_removed() {
        let s = Scratch::new("abandoned");
        let reg = registry(&s);
        let (_g, temp, target) = job(&s, &reg, "job-a", DEAD);
        let other = temp.parent().unwrap().join("unrelated.part");
        let user_clip = temp.parent().unwrap().join("my clip.mp4");
        fs::write(&other, b"x").unwrap();
        fs::write(&user_clip, b"y").unwrap();
        let f = scan(&reg, &alive);
        let r = cleanup(&reg, &f, false);
        assert!(
            temp.exists() && r.kept.len() == 1,
            "no permission, no removal"
        );
        let r = cleanup(&reg, &f, true);
        assert_eq!(r.removed_files, vec![temp.clone()]);
        assert!(!temp.exists());
        assert!(other.exists(), "another .part file is not ours: untouched");
        assert!(user_clip.exists(), "user files are untouched");
        assert!(!target.exists(), "an abandoned file is never published");
        assert!(scan(&reg, &alive).is_empty(), "its entry is gone too");
    }

    #[test]
    fn a_missing_temp_file_leaves_only_a_stale_entry_that_is_dropped() {
        let s = Scratch::new("stale");
        let reg = registry(&s);
        let (_g, temp, _t) = job(&s, &reg, "job-s", DEAD);
        fs::remove_file(&temp).unwrap();
        let f = scan(&reg, &alive);
        assert!(matches!(f[0], Finding::Stale(_)));
        let r = cleanup(&reg, &f, false);
        assert_eq!(r.removed_entries, 1);
        assert!(scan(&reg, &alive).is_empty());
    }

    #[test]
    fn ambiguous_cases_are_kept_and_explained() {
        let s = Scratch::new("ambig");
        let reg = registry(&s);
        // 1. a temp path whose name is not the job's temporary name
        let out = s.0.join("out");
        fs::create_dir_all(&out).unwrap();
        let wrong = out.join("holiday.mp4");
        fs::write(&wrong, b"precious").unwrap();
        reg.begin("job-w", DEAD, (0, 1), &wrong, &out.join("clip.mp4"))
            .unwrap();
        // 2. an unreadable entry
        fs::write(reg.dir().join("junk.mfjob"), b"garbage").unwrap();
        // 3. an owner whose start time was not recorded
        let (_g3, temp3, _t3) = job(&s, &reg, "job-n", Owner { pid: 9, start: 0 });
        // 4. the registered temp path is a folder
        let dir_as_temp = out.join(".clip.mp4.mf-tmp-job-d.part");
        fs::create_dir_all(&dir_as_temp).unwrap();
        reg.begin("job-d", DEAD, (0, 1), &dir_as_temp, &out.join("clip.mp4"))
            .unwrap();
        let f = scan(&reg, &alive);
        assert_eq!(f.len(), 4);
        assert!(
            f.iter().all(|x| matches!(x, Finding::Ambiguous { .. })),
            "{f:?}"
        );
        let r = cleanup(&reg, &f, true);
        assert!(r.removed_files.is_empty() && r.kept.len() == 4);
        assert!(wrong.exists() && temp3.exists() && dir_as_temp.exists());
    }

    #[test]
    fn oversized_or_mismatched_entries_are_ambiguous_not_trusted() {
        let s = Scratch::new("big");
        let reg = registry(&s);
        fs::write(
            reg.dir().join("huge.mfjob"),
            vec![b'a'; (MAX_ENTRY_BYTES + 1) as usize],
        )
        .unwrap();
        let (_g, _t, _x) = job(&s, &reg, "job-m", DEAD);
        // copy the entry under another file name: the name no longer matches the id
        fs::copy(reg.dir().join("job-m.mfjob"), reg.dir().join("other.mfjob")).unwrap();
        let f = scan(&reg, &alive);
        let amb = f
            .iter()
            .filter(|x| matches!(x, Finding::Ambiguous { .. }))
            .count();
        assert_eq!(amb, 2);
    }

    #[test]
    fn the_job_id_and_paths_are_validated_before_anything_is_written() {
        let s = Scratch::new("val");
        let reg = registry(&s);
        let p = s.0.join("a");
        assert!(reg.begin("../evil", DEAD, (0, 1), &p, &p).is_err());
        assert!(reg.begin("", DEAD, (0, 1), &p, &p).is_err());
        assert!(
            reg.begin("ok", DEAD, (0, 1), Path::new("a\nb"), &p)
                .is_err()
        );
        assert_eq!(fs::read_dir(reg.dir()).unwrap().count(), 0);
    }
}
