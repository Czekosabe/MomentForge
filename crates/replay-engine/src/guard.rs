//! The buffer folder and its relation to the library (L-324): own folder, marker file, no overlap with any library root, safe recognition of leftovers.

use crate::types::EngineError;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The marker every session folder carries. The library scanner skips every folder that contains it.
pub const MARKER: &str = ".mf-replay-buffer";
const MARKER_HEADER: &str = "mf-replay-buffer 1";

/// The names this engine creates inside a session folder (everything else found there is NOT ours and is never touched).
#[must_use]
pub fn is_own_file_name(name: &str) -> bool {
    name == MARKER
        || name == "init.mp4"
        || name == "index.m3u8"
        || name == "index.m3u8.tmp"
        || name == "index.mfri"
        || name == "index.mfri.tmp"
        || name == "ffmpeg.log"
        || (name.starts_with("seg_") && (name.ends_with(".m4s") || name.ends_with(".m4s.tmp")))
        // the intermediate files of an export (.export-<id>-<stem>.audio<N>.part, .export-<id>-<stem>.boundary.part): a crash during an export leaves them
        // behind, and an unrecognised file kept the whole session folder for ever (Task 054, restart test)
        || (name.starts_with(".export-") && name.ends_with(".part"))
}

/// Resolves a path as far as it exists (junctions, links, `..`, case are resolved by the OS) and normalises the verbatim prefix and the case, so two
/// spellings of one folder compare equal. A path that does not exist yet is resolved through its nearest existing ancestor.
#[must_use]
pub fn resolve(p: &Path) -> PathBuf {
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(c) = fs::canonicalize(&cur) {
            let mut base = c;
            for t in tail.iter().rev() {
                base.push(t);
            }
            return normalise(&base);
        }
        match (cur.file_name().map(std::ffi::OsString::from), cur.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name);
                cur = parent.to_path_buf();
            }
            _ => return normalise(p),
        }
    }
}

fn normalise(p: &Path) -> PathBuf {
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s
        .strip_prefix("\\\\?\\UNC\\")
        .map(|r| format!("\\\\{r}"))
        .or_else(|| s.strip_prefix("\\\\?\\").map(str::to_string))
        .unwrap_or(s);
    PathBuf::from(s.trim_end_matches('\\').to_lowercase())
}

/// True when `a` and `b` are the same folder or one lies inside the other.
#[must_use]
pub fn overlaps(a: &Path, b: &Path) -> bool {
    let (a, b) = (resolve(a), resolve(b));
    a.starts_with(&b) || b.starts_with(&a)
}

/// The buffer root must not overlap any library root. Called when the engine starts AND whenever a library folder is added afterwards.
pub fn check_against_library(root: &Path, library_roots: &[PathBuf]) -> Result<(), EngineError> {
    for l in library_roots {
        if overlaps(root, l) {
            return Err(EngineError::RootInsideLibrary(
                "the buffer folder and a library folder overlap".to_string(),
            ));
        }
    }
    Ok(())
}

/// Creates a new session folder under `root` with the marker file. Never reuses an existing folder.
pub fn create_session_dir(root: &Path, unique: u64) -> Result<PathBuf, EngineError> {
    fs::create_dir_all(root).map_err(|e| EngineError::Io(format!("root: {e}")))?;
    let dir = root.join(format!("s-{unique:016x}"));
    fs::create_dir(&dir).map_err(|e| EngineError::Io(format!("session folder: {e}")))?;
    fs::write(
        dir.join(MARKER),
        format!("{MARKER_HEADER}\npid {}\n", std::process::id()),
    )
    .map_err(|e| EngineError::Io(format!("marker: {e}")))?;
    Ok(dir)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub folders_seen: usize,
    pub folders_removed: usize,
    pub files_removed: u64,
    /// Files in a marked folder that are not ours: left untouched (the folder is kept).
    pub foreign_files_kept: usize,
    pub failures: usize,
}

/// Removes the leftovers of earlier sessions (a crash, a power loss): ONLY folders that carry the marker and are named like ours, ONLY files with our
/// names. Nothing is ever published or moved; unknown files are left in place. `except` is the live session folder.
/// A folder whose newest file was written less than `min_age` ago may belong to a session that is still running (another instance): it is left alone.
fn recently_written(dir: &Path, min_age: Duration) -> bool {
    if min_age.is_zero() {
        return false;
    }
    fs::read_dir(dir).is_ok_and(|rd| {
        rd.flatten().any(|e| {
            e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_none_or(|age| age < min_age)
        })
    })
}

pub fn sweep_stale(root: &Path, except: Option<&Path>, min_age: Duration) -> SweepReport {
    let mut r = SweepReport::default();
    let Ok(rd) = fs::read_dir(root) else {
        return r;
    };
    let live = except.map(resolve);
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let ours = name.starts_with("s-")
            && name.len() == 18
            && name[2..].chars().all(|c| c.is_ascii_hexdigit())
            && p.is_dir()
            && fs::read_to_string(p.join(MARKER))
                .map(|t| t.starts_with(MARKER_HEADER))
                .unwrap_or(false);
        if !ours
            || live.as_ref().is_some_and(|l| *l == resolve(&p))
            || recently_written(&p, min_age)
        {
            continue;
        }
        r.folders_seen += 1;
        let mut foreign = 0usize;
        if let Ok(files) = fs::read_dir(&p) {
            for f in files.flatten() {
                let fname = f.file_name().to_string_lossy().to_string();
                let is_file = f.file_type().map(|t| t.is_file()).unwrap_or(false);
                if is_file && is_own_file_name(&fname) {
                    if fs::remove_file(f.path()).is_ok() {
                        r.files_removed += 1;
                    } else {
                        r.failures += 1;
                    }
                } else {
                    foreign += 1;
                }
            }
        }
        r.foreign_files_kept += foreign;
        if foreign == 0 {
            if fs::remove_dir(&p).is_ok() {
                r.folders_removed += 1;
            } else {
                r.failures += 1;
            }
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mf-guard-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("tmp");
        d
    }

    #[test]
    fn the_intermediate_files_of_an_export_are_ours_and_lookalikes_are_not() {
        assert!(is_own_file_name(".export-3-Instant Replay 1.audio0.part"));
        assert!(is_own_file_name(".export-12-x.boundary.part"));
        assert!(!is_own_file_name("export-3-x.part"), "no leading dot");
        assert!(!is_own_file_name(".export-3-x.mp4"), "not a part file");
        assert!(!is_own_file_name("clip.part"));
    }

    #[test]
    fn a_buffer_root_inside_equal_to_or_around_a_library_root_is_refused() {
        let base = tmp("overlap");
        let lib = base.join("Library");
        let buf = base.join("Buffer");
        fs::create_dir_all(&lib).expect("lib");
        fs::create_dir_all(&buf).expect("buf");
        let roots = vec![lib.clone()];
        assert!(check_against_library(&buf, &roots).is_ok());
        assert!(
            check_against_library(&lib, &roots).is_err(),
            "the same folder"
        );
        assert!(
            check_against_library(&lib.join("sub").join("deeper"), &roots).is_err(),
            "nested, not yet created"
        );
        assert!(
            check_against_library(&base, &roots).is_err(),
            "a root that contains the library"
        );
        // another spelling of the library root: dots and upper case
        let alias = base.join("Buffer").join("..").join("LIBRARY");
        assert!(
            check_against_library(&alias, &roots).is_err(),
            "spelling must not matter"
        );
        // a sibling whose name only starts like the library root is NOT inside it
        let sibling = base.join("Library2");
        assert!(check_against_library(&sibling, &roots).is_ok());
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_to_a_library_folder_is_seen_through() {
        let base = tmp("junction");
        let lib = base.join("Library");
        let buf = base.join("Buffer");
        fs::create_dir_all(&lib).expect("lib");
        fs::create_dir_all(&buf).expect("buf");
        let link = buf.join("looks-harmless");
        // `mklink /J` needs no privileges; the junction is created inside our own temporary folder only
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&lib)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            assert!(
                check_against_library(&link, std::slice::from_ref(&lib)).is_err(),
                "a junction into the library is the library"
            );
            // remove the junction itself, never its target
            let _ = fs::remove_dir(&link);
        }
        assert!(lib.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn only_marked_folders_and_own_file_names_are_swept_foreign_files_are_kept() {
        let root = tmp("sweep");
        let ours = create_session_dir(&root, 1).expect("dir");
        fs::write(ours.join("init.mp4"), b"x").expect("init");
        fs::write(ours.join("seg_00000001.m4s"), b"x").expect("seg");
        fs::write(ours.join("seg_00000002.m4s.tmp"), b"x").expect("tmp");
        let mixed = create_session_dir(&root, 2).expect("dir2");
        fs::write(mixed.join("init.mp4"), b"x").expect("init");
        fs::write(mixed.join("my-notes.txt"), b"private").expect("private");
        // a look-alike without the marker and a user folder
        let fake = root.join("s-00000000000000ff");
        fs::create_dir_all(&fake).expect("fake");
        fs::write(fake.join("init.mp4"), b"user").expect("user");
        let user = root.join("Holiday");
        fs::create_dir_all(&user).expect("user");
        fs::write(user.join("clip.mp4"), b"user").expect("user");
        let live = create_session_dir(&root, 3).expect("live");
        let r = sweep_stale(&root, Some(&live), Duration::ZERO);
        assert_eq!(r.folders_seen, 2);
        assert_eq!(r.folders_removed, 1, "{r:?}");
        assert_eq!(r.foreign_files_kept, 1);
        assert!(!ours.exists());
        assert!(
            mixed.join("my-notes.txt").exists(),
            "a private file is never removed"
        );
        assert!(!mixed.join("init.mp4").exists());
        assert!(fake.join("init.mp4").exists() && user.join("clip.mp4").exists());
        assert!(
            live.join(MARKER).exists(),
            "the live session is never swept"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_written_a_moment_ago_may_be_a_live_session_and_is_not_swept() {
        let root = tmp("age");
        let other = create_session_dir(&root, 1).expect("other");
        fs::write(other.join("init.mp4"), b"x").expect("init");
        let mine = create_session_dir(&root, 2).expect("mine");
        let r = sweep_stale(&root, Some(&mine), Duration::from_secs(30));
        assert_eq!(r.folders_seen, 0, "{r:?}");
        assert!(
            other.join("init.mp4").exists(),
            "the other session is untouched"
        );
        // the same folder with no age limit would be a leftover
        let r = sweep_stale(&root, Some(&mine), Duration::ZERO);
        assert_eq!(r.folders_removed, 1, "{r:?}");
        let _ = fs::remove_dir_all(&root);
    }
}
