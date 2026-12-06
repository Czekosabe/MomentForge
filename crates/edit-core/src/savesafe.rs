//! File-safety rules of "cut and save": the original is never touched, an existing file is never overwritten, the result appears under its final name only
//! after it was written to a temporary file next to it **and verified**, and only the program's own temporary files are ever removed.
//!
//! The actual muxing and the verification are supplied by the caller as closures (the FFmpeg backend lives in another crate); this module owns the
//! order of the steps and every failure path, so that all of them can be tested without any media.

use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use crate::edl::SaveMode;

/// Extra room demanded beyond the estimated size (10 %) and a fixed margin.
const SPACE_MARGIN_BYTES: u64 = 16 * 1024 * 1024;

/// A cooperative cancellation flag shared with the writer.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    #[must_use]
    pub fn new() -> Self {
        CancelToken::default()
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// True after [`CancelToken::cancel`].
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// What the job is doing (for the progress display).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Copying packets into the temporary file.
    Writing,
    /// Checking the finished temporary file.
    Verifying,
    /// Giving the file its final name.
    Publishing,
}

/// A progress report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    /// Position of the file among the outputs (0-based) and their number.
    pub file: usize,
    /// Number of output files.
    pub files: usize,
    /// Phase.
    pub phase: Phase,
    /// Fraction of the current file written (0..=1; 1 when not applicable).
    pub fraction: f32,
}

/// Why a save failed or stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// The source file changed (size or modification time) or disappeared since the plan was made.
    SourceChanged(String),
    /// The target name already exists (the file is NOT overwritten).
    Collision(PathBuf),
    /// The target name is not acceptable (path separators, reserved characters, empty, the source itself).
    BadName(String),
    /// Not enough free space on the target volume.
    NoSpace {
        /// Bytes estimated to be needed (with margin).
        needed: u64,
        /// Bytes free.
        free: u64,
    },
    /// A file-system error.
    Io(String),
    /// The user cancelled.
    Cancelled,
    /// The writer reported an error.
    WriteFailed(String),
    /// The finished file did not pass verification.
    VerifyFailed(String),
    /// The writer panicked (caught; nothing was published).
    Panicked,
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::SourceChanged(w) => write!(
                f,
                "the source file changed during editing ({w}); nothing was saved"
            ),
            SaveError::Collision(p) => {
                write!(f, "{} already exists; it was not overwritten", p.display())
            }
            SaveError::BadName(w) => write!(f, "unacceptable file name: {w}"),
            SaveError::NoSpace { needed, free } => write!(
                f,
                "not enough free space: about {needed} bytes needed, {free} free"
            ),
            SaveError::Io(e) => write!(f, "file error: {e}"),
            SaveError::Cancelled => f.write_str("cancelled; the unfinished file was removed"),
            SaveError::WriteFailed(e) => write!(f, "writing failed: {e}"),
            SaveError::VerifyFailed(e) => write!(
                f,
                "the written file failed verification and was not kept: {e}"
            ),
            SaveError::Panicked => {
                f.write_str("the writer failed unexpectedly; nothing was published")
            }
        }
    }
}

impl std::error::Error for SaveError {}

/// Identity of the source file as it was when the plan was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceGuard {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

impl SourceGuard {
    /// Records size and modification time of `path`.
    pub fn capture(path: &Path) -> io::Result<Self> {
        let m = fs::metadata(path)?;
        Ok(SourceGuard {
            path: path.to_path_buf(),
            size: m.len(),
            modified: m.modified().ok(),
        })
    }

    /// Fails when the file is gone, has another size or another modification time.
    pub fn verify(&self) -> Result<(), SaveError> {
        let m = fs::metadata(&self.path)
            .map_err(|e| SaveError::SourceChanged(format!("cannot read: {e}")))?;
        if m.len() != self.size {
            return Err(SaveError::SourceChanged(format!(
                "size {} -> {}",
                self.size,
                m.len()
            )));
        }
        if m.modified().ok() != self.modified {
            return Err(SaveError::SourceChanged("modification time".into()));
        }
        Ok(())
    }

    /// The guarded path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Default name of an output: `<stem> (cut).<ext>` for one joined file, `<stem> (clip 2 of 3).<ext>` for separate clips.
#[must_use]
pub fn default_output_name(source: &Path, mode: SaveMode, index: usize, of: usize) -> String {
    let stem = source
        .file_stem()
        .map_or_else(|| "clip".to_string(), |s| s.to_string_lossy().into_owned());
    let ext = source
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    match mode {
        SaveMode::Joined => format!("{stem} (cut){ext}"),
        SaveMode::Separate => format!("{stem} (clip {} of {of}){ext}", index + 1),
    }
}

/// The first name `<stem> (2).<ext>`, `<stem> (3).<ext>` … that does not exist in `dir` (a suggestion for the UI; the save itself never renames silently).
#[must_use]
pub fn suggest_free_name(dir: &Path, name: &str) -> String {
    let p = Path::new(name);
    let stem = p
        .file_stem()
        .map_or_else(|| name.to_string(), |s| s.to_string_lossy().into_owned());
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for n in 2..10_000 {
        let cand = format!("{stem} ({n}){ext}");
        if fs::symlink_metadata(dir.join(&cand)).is_err() {
            return cand;
        }
    }
    format!("{stem} (copy){ext}")
}

/// Rejects names that are not a plain file name.
fn check_name(name: &str, source: &Path) -> Result<(), SaveError> {
    let bad = |w: &str| Err(SaveError::BadName(format!("{w}: '{name}'")));
    if name.is_empty() || name.trim() != name || name.ends_with('.') {
        return bad("empty, padded with spaces or ending with a dot");
    }
    if name.chars().any(|c| {
        matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
    }) {
        return bad("contains a path separator or a reserved character");
    }
    if name == "." || name == ".." {
        return bad("not a file name");
    }
    if source
        .file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case(name))
    {
        return bad("it is the name of the source file");
    }
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_uppercase())
        .unwrap_or_default();
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        return bad("reserved device name");
    }
    Ok(())
}

/// A temporary file that is removed on drop unless it was published. It only ever removes the path it created, and only when that path has the
/// program's temporary-file shape and lives in the output directory.
#[derive(Debug)]
pub struct TempFile {
    path: PathBuf,
    dir: PathBuf,
    armed: bool,
    guard: Option<crate::recovery::JobGuard>,
}

impl TempFile {
    /// Creates `dir/.<name>.mf-tmp-<pid>-<n>.part` (it must not exist).
    pub fn create(dir: &Path, name: &str) -> Result<Self, SaveError> {
        Self::create_registered(dir, name, None, (0, 1), Path::new(name))
    }

    /// Like [`TempFile::create`], and when `registry` is given the job is written into the registry FIRST (see [`crate::recovery`]): a temporary file
    /// that could not be registered is not created. `target` is the planned final path, `file` the position of this output among the files.
    pub fn create_registered(
        dir: &Path,
        name: &str,
        registry: Option<(&crate::recovery::Registry, crate::recovery::Owner)>,
        file: (usize, usize),
        target: &Path,
    ) -> Result<Self, SaveError> {
        use std::sync::atomic::AtomicU64;
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let id = format!("{}-{n}-{nanos}", std::process::id());
        let path = dir.join(format!(".{name}.mf-tmp-{id}.part"));
        let guard = match registry {
            Some((reg, owner)) => Some(
                reg.begin(&id, owner, file, &path, target)
                    .map_err(|e| SaveError::Io(format!("cannot record the save job: {e}")))?,
            ),
            None => None,
        };
        if let Err(e) = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            if let Some(g) = guard {
                g.forget();
            }
            return Err(SaveError::Io(format!(
                "cannot create the temporary file: {e}"
            )));
        }
        Ok(TempFile {
            path,
            dir: dir.to_path_buf(),
            armed: true,
            guard,
        })
    }

    /// Records the state of the job in the registry (advisory: a failure does not stop the save).
    pub fn set_state(&mut self, state: crate::recovery::JobState) {
        if let Some(g) = self.guard.as_mut() {
            let _ = g.set_state(state);
        }
    }

    /// Path of the temporary file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn is_ours(&self) -> bool {
        let n = self
            .path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.path.parent() == Some(self.dir.as_path())
            && n.starts_with('.')
            && n.contains(".mf-tmp-")
            && n.ends_with(".part")
    }

    /// Stops the automatic removal (after a successful publish); the registry entry goes with it.
    pub fn disarm(&mut self) {
        self.armed = false;
        if let Some(g) = self.guard.take() {
            g.forget();
        }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.armed && self.is_ours() {
            let gone = match fs::remove_file(&self.path) {
                Ok(()) => true,
                Err(e) => e.kind() == io::ErrorKind::NotFound,
            };
            // the entry is dropped only when the file is certainly gone; otherwise it stays for the recovery at the next start
            if gone && let Some(g) = self.guard.take() {
                g.forget();
            }
        }
    }
}

/// Gives `tmp` the final name `dest` **without ever replacing an existing file**: a hard link (atomic, fails if `dest` exists) and removal of the
/// temporary name; when the volume does not support hard links, the name is reserved with `create_new` and then replaced by the temporary file.
pub fn publish_no_clobber(tmp: &Path, dest: &Path) -> Result<(), SaveError> {
    match fs::hard_link(tmp, dest) {
        Ok(()) => fs::remove_file(tmp).map_err(|e| {
            SaveError::Io(format!(
                "published, but the temporary name could not be removed: {e}"
            ))
        }),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            Err(SaveError::Collision(dest.to_path_buf()))
        }
        Err(_) => publish_by_reservation(tmp, dest),
    }
}

/// The fallback of [`publish_no_clobber`] (public for tests).
pub fn publish_by_reservation(tmp: &Path, dest: &Path) -> Result<(), SaveError> {
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
    {
        Ok(f) => drop(f),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(SaveError::Collision(dest.to_path_buf()));
        }
        Err(e) => return Err(SaveError::Io(format!("cannot create the target: {e}"))),
    }
    // `dest` is now OUR empty placeholder; renaming over it replaces nothing of the user's.
    match fs::rename(tmp, dest) {
        Ok(()) => Ok(()),
        Err(e) => {
            if fs::metadata(dest).is_ok_and(|m| m.len() == 0) {
                let _ = fs::remove_file(dest);
            }
            Err(SaveError::Io(format!("cannot give the file its name: {e}")))
        }
    }
}

/// Removes the verbatim prefix of a drive path (`\\?\C:\x` becomes `C:\x`): the canonical form Windows returns is correct but unreadable for users and
/// for components that compare paths. UNC verbatim paths (`\\?\UNC\...`) are left as they are.
#[must_use]
pub fn plain_path(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\")
        && rest.len() > 2
        && rest.as_bytes()[1] == b':'
    {
        return PathBuf::from(rest);
    }
    p
}

/// What a save job needs to know.
#[derive(Debug)]
pub struct SaveJob<'a> {
    /// Guard of the source file.
    pub guard: &'a SourceGuard,
    /// Output directory (must exist).
    pub dir: &'a Path,
    /// Output file names, one per output file.
    pub names: &'a [String],
    /// Estimated size of each output (bytes), same length as `names`.
    pub estimated_bytes: &'a [u64],
    /// Cancellation.
    pub cancel: &'a CancelToken,
    /// Registry of unfinished saves and the identity of this process (`None`: no registry; used by tests and tools that do not need recovery).
    pub registry: Option<(&'a crate::recovery::Registry, crate::recovery::Owner)>,
}

/// Result of a job: the files published (each complete and verified) and, when the job stopped early, why.
#[derive(Debug, PartialEq, Eq)]
pub struct SaveOutcome {
    /// Paths of the published files, in order.
    pub published: Vec<PathBuf>,
    /// `None` when every output was written.
    pub error: Option<SaveError>,
}

/// Produces one output file: `(index, temporary path, cancellation, progress sink)`.
pub type WriteFn<'a> =
    dyn FnMut(usize, &Path, &CancelToken, &mut dyn FnMut(f32)) -> Result<(), String> + 'a;

/// Runs a save. For every output: refuse collisions → check space → write to a temporary file → verify → publish. Stops at the first problem; files
/// already published stay (they are complete), the unfinished temporary file is removed.
///
/// * `free_space` — free bytes of the volume of the directory (`None` = unknown: the check is skipped and the write may still fail cleanly).
/// * `write(index, temp_path, cancel, progress)` — produces the file; `progress(f)` takes the fraction written.
/// * `verify(index, temp_path)` — checks the file; any `Err` discards it.
pub fn run_save(
    job: &SaveJob<'_>,
    free_space: &dyn Fn(&Path) -> Option<u64>,
    write: &mut WriteFn<'_>,
    verify: &mut dyn FnMut(usize, &Path) -> Result<(), String>,
    report: &mut dyn FnMut(Progress),
) -> SaveOutcome {
    let mut published = Vec::new();
    let files = job.names.len();
    let result = (|| -> Result<(), SaveError> {
        if job.names.len() != job.estimated_bytes.len() {
            return Err(SaveError::Io(
                "internal: names and size estimates differ in length".into(),
            ));
        }
        let dir = plain_path(
            fs::canonicalize(job.dir).map_err(|e| SaveError::Io(format!("output folder: {e}")))?,
        );
        if !dir.is_dir() {
            return Err(SaveError::Io("the output location is not a folder".into()));
        }
        // names first, so that nothing is written when one of them is unacceptable or taken
        let mut dests = Vec::new();
        for name in job.names {
            check_name(name, job.guard.path())?;
            let dest = dir.join(name);
            if fs::symlink_metadata(&dest).is_ok() {
                return Err(SaveError::Collision(dest));
            }
            if dests.contains(&dest) {
                return Err(SaveError::BadName(format!(
                    "two outputs share the name '{name}'"
                )));
            }
            dests.push(dest);
        }
        for (i, dest) in dests.iter().enumerate() {
            if job.cancel.is_cancelled() {
                return Err(SaveError::Cancelled);
            }
            job.guard.verify()?;
            let needed = job.estimated_bytes[i]
                .saturating_add(job.estimated_bytes[i] / 10)
                .saturating_add(SPACE_MARGIN_BYTES);
            if let Some(free) = free_space(&dir)
                && free < needed
            {
                return Err(SaveError::NoSpace { needed, free });
            }
            let name = job.names[i].as_str();
            let mut tmp = TempFile::create_registered(&dir, name, job.registry, (i, files), dest)?;
            tmp.set_state(crate::recovery::JobState::Writing);
            report(Progress {
                file: i,
                files,
                phase: Phase::Writing,
                fraction: 0.0,
            });
            let w = catch_unwind(AssertUnwindSafe(|| {
                write(i, tmp.path(), job.cancel, &mut |f| {
                    report(Progress {
                        file: i,
                        files,
                        phase: Phase::Writing,
                        fraction: f.clamp(0.0, 1.0),
                    });
                })
            }));
            match w {
                Err(_) => return Err(SaveError::Panicked),
                Ok(Err(e)) if job.cancel.is_cancelled() => {
                    let _ = e;
                    return Err(SaveError::Cancelled);
                }
                Ok(Err(e)) => return Err(SaveError::WriteFailed(e)),
                Ok(Ok(())) => {}
            }
            if job.cancel.is_cancelled() {
                return Err(SaveError::Cancelled);
            }
            tmp.set_state(crate::recovery::JobState::Verifying);
            report(Progress {
                file: i,
                files,
                phase: Phase::Verifying,
                fraction: 1.0,
            });
            match catch_unwind(AssertUnwindSafe(|| verify(i, tmp.path()))) {
                Err(_) => return Err(SaveError::Panicked),
                // a cancel during the (long) validation is a cancel, not a damaged file (Task 017-S)
                Ok(Err(_)) if job.cancel.is_cancelled() => return Err(SaveError::Cancelled),
                Ok(Err(e)) => return Err(SaveError::VerifyFailed(e)),
                Ok(Ok(())) => {}
            }
            // the original must still be the original
            job.guard.verify()?;
            tmp.set_state(crate::recovery::JobState::Publishing);
            report(Progress {
                file: i,
                files,
                phase: Phase::Publishing,
                fraction: 1.0,
            });
            publish_no_clobber(tmp.path(), dest)?;
            tmp.disarm();
            published.push(dest.clone());
        }
        Ok(())
    })();
    SaveOutcome {
        published,
        error: result.err(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::AtomicU32;

    /// A scratch directory created by the test and removed by it (the removal re-checks the prefix of the path it deletes).
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "mf-edit-core-test-{}-{}-{tag}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&p).unwrap();
            Scratch(p)
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            fs::write(&p, bytes).unwrap();
            p
        }

        fn names(&self) -> Vec<String> {
            let mut v: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if self.0.starts_with(std::env::temp_dir())
                && self
                    .0
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("mf-edit-core-test-"))
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    fn job<'a>(
        g: &'a SourceGuard,
        dir: &'a Path,
        names: &'a [String],
        est: &'a [u64],
        c: &'a CancelToken,
    ) -> SaveJob<'a> {
        SaveJob {
            guard: g,
            dir,
            names,
            estimated_bytes: est,
            cancel: c,
            registry: None,
        }
    }

    fn ok_write(
        _: usize,
        p: &Path,
        _: &CancelToken,
        prog: &mut dyn FnMut(f32),
    ) -> Result<(), String> {
        prog(0.5);
        fs::write(p, b"OUTPUT").map_err(|e| e.to_string())
    }

    fn ok_verify(_: usize, _: &Path) -> Result<(), String> {
        Ok(())
    }

    fn plenty(_: &Path) -> Option<u64> {
        Some(u64::MAX / 2)
    }

    #[test]
    fn happy_path_publishes_after_verification_and_leaves_no_temp_file() {
        let s = Scratch::new("ok");
        let src = s.file("movie.mp4", b"ORIGINAL");
        let g = SourceGuard::capture(&src).unwrap();
        let names = vec!["movie (cut).mp4".to_string()];
        let c = CancelToken::new();
        let mut phases = Vec::new();
        let o = run_save(
            &job(&g, &s.0, &names, &[6], &c),
            &plenty,
            &mut ok_write,
            &mut ok_verify,
            &mut |p| phases.push(p.phase),
        );
        assert_eq!(o.error, None);
        assert_eq!(o.published.len(), 1);
        assert_eq!(fs::read(&o.published[0]).unwrap(), b"OUTPUT");
        assert_eq!(
            s.names(),
            vec!["movie (cut).mp4", "movie.mp4"],
            "no temporary file remains"
        );
        assert_eq!(
            fs::read(&src).unwrap(),
            b"ORIGINAL",
            "the original is untouched"
        );
        assert!(
            phases.contains(&Phase::Writing)
                && phases.contains(&Phase::Verifying)
                && phases.contains(&Phase::Publishing)
        );
    }

    #[test]
    fn existing_target_is_never_overwritten() {
        let s = Scratch::new("coll");
        let src = s.file("movie.mp4", b"ORIGINAL");
        s.file("movie (cut).mp4", b"PRECIOUS");
        let g = SourceGuard::capture(&src).unwrap();
        let names = vec!["movie (cut).mp4".to_string()];
        let c = CancelToken::new();
        let wrote = Cell::new(false);
        let o = run_save(
            &job(&g, &s.0, &names, &[6], &c),
            &plenty,
            &mut |i, p, c2, pr| {
                wrote.set(true);
                ok_write(i, p, c2, pr)
            },
            &mut ok_verify,
            &mut |_| {},
        );
        assert!(
            matches!(o.error, Some(SaveError::Collision(_))),
            "{:?}",
            o.error
        );
        assert!(!wrote.get(), "nothing is written when the name is taken");
        assert_eq!(fs::read(s.0.join("movie (cut).mp4")).unwrap(), b"PRECIOUS");
        assert_eq!(s.names(), vec!["movie (cut).mp4", "movie.mp4"]);
        assert_eq!(
            suggest_free_name(&s.0, "movie (cut).mp4"),
            "movie (cut) (2).mp4"
        );
    }

    #[test]
    fn a_collision_between_publish_and_check_is_caught_by_the_no_clobber_publish() {
        let s = Scratch::new("race");
        let tmp = s.file(".x.mf-tmp-1.part", b"NEW");
        let dest = s.file("final.mp4", b"OLD");
        assert!(matches!(
            publish_no_clobber(&tmp, &dest),
            Err(SaveError::Collision(_))
        ));
        assert!(matches!(
            publish_by_reservation(&tmp, &dest),
            Err(SaveError::Collision(_))
        ));
        assert_eq!(fs::read(&dest).unwrap(), b"OLD");
        assert_eq!(
            fs::read(&tmp).unwrap(),
            b"NEW",
            "the temporary file is still there for the caller to clean up"
        );
        // the fallback publishes into a free name too
        let free = s.0.join("free.mp4");
        publish_by_reservation(&tmp, &free).unwrap();
        assert_eq!(fs::read(&free).unwrap(), b"NEW");
        assert!(!tmp.exists());
    }

    #[test]
    fn bad_names_are_refused_before_anything_is_written() {
        let s = Scratch::new("names");
        let src = s.file("movie.mp4", b"ORIGINAL");
        let g = SourceGuard::capture(&src).unwrap();
        let c = CancelToken::new();
        for bad in [
            "",
            " a.mp4",
            "a.mp4 ",
            "dir/a.mp4",
            "dir\\a.mp4",
            "..",
            "a:b.mp4",
            "con.mp4",
            "NUL",
            "LPT1.mp4",
            "a?.mp4",
            "movie.mp4",
            "MOVIE.MP4",
            "x.",
        ] {
            let names = vec![bad.to_string()];
            let o = run_save(
                &job(&g, &s.0, &names, &[1], &c),
                &plenty,
                &mut ok_write,
                &mut ok_verify,
                &mut |_| {},
            );
            assert!(
                matches!(o.error, Some(SaveError::BadName(_))),
                "{bad:?}: {:?}",
                o.error
            );
        }
        let names = vec!["a.mp4".to_string(), "a.mp4".to_string()];
        let o = run_save(
            &job(&g, &s.0, &names, &[1, 1], &c),
            &plenty,
            &mut ok_write,
            &mut ok_verify,
            &mut |_| {},
        );
        assert!(matches!(o.error, Some(SaveError::BadName(_))));
        assert_eq!(s.names(), vec!["movie.mp4"]);
    }

    #[test]
    fn writer_failure_cancel_panic_and_failed_verification_leave_nothing_behind() {
        let s = Scratch::new("fail");
        let src = s.file("movie.mp4", b"ORIGINAL");
        let g = SourceGuard::capture(&src).unwrap();
        let names = vec!["out.mp4".to_string()];
        let c = CancelToken::new();
        // writer error after partial output
        let o = run_save(
            &job(&g, &s.0, &names, &[1], &c),
            &plenty,
            &mut |_, p, _, _| {
                fs::write(p, b"PARTIAL").unwrap();
                Err("disk went away".into())
            },
            &mut ok_verify,
            &mut |_| {},
        );
        assert_eq!(
            o.error,
            Some(SaveError::WriteFailed("disk went away".into()))
        );
        assert_eq!(
            s.names(),
            vec!["movie.mp4"],
            "the partial temporary file was removed"
        );
        // panic in the writer
        let o = run_save(
            &job(&g, &s.0, &names, &[1], &c),
            &plenty,
            &mut |_, _, _, _| panic!("boom"),
            &mut ok_verify,
            &mut |_| {},
        );
        assert_eq!(o.error, Some(SaveError::Panicked));
        assert_eq!(s.names(), vec!["movie.mp4"]);
        // verification failure: the file is not kept
        let o = run_save(
            &job(&g, &s.0, &names, &[1], &c),
            &plenty,
            &mut ok_write,
            &mut |_, _| Err("no video".into()),
            &mut |_| {},
        );
        assert_eq!(o.error, Some(SaveError::VerifyFailed("no video".into())));
        assert_eq!(s.names(), vec!["movie.mp4"]);
        // cancel while the finished file is being validated: reported as a cancel, nothing published, the temporary file removed (Task 017-S)
        let cv = CancelToken::new();
        let cv2 = cv.clone();
        let o = run_save(
            &job(&g, &s.0, &names, &[1], &cv),
            &plenty,
            &mut ok_write,
            &mut |_, _| {
                cv2.cancel();
                Err("cancelled".into())
            },
            &mut |_| {},
        );
        assert_eq!(o.error, Some(SaveError::Cancelled));
        assert!(o.published.is_empty());
        assert_eq!(s.names(), vec!["movie.mp4"]);
        // cancel while writing
        let c2 = CancelToken::new();
        let c3 = c2.clone();
        let o = run_save(
            &job(&g, &s.0, &names, &[1], &c2),
            &plenty,
            &mut |_, p, _, _| {
                fs::write(p, b"HALF").unwrap();
                c3.cancel();
                Err("interrupted".into())
            },
            &mut ok_verify,
            &mut |_| {},
        );
        assert_eq!(o.error, Some(SaveError::Cancelled));
        assert_eq!(s.names(), vec!["movie.mp4"]);
        // cancelled before it starts
        let o = run_save(
            &job(&g, &s.0, &names, &[1], &c2),
            &plenty,
            &mut ok_write,
            &mut ok_verify,
            &mut |_| {},
        );
        assert_eq!(o.error, Some(SaveError::Cancelled));
        assert_eq!(fs::read(&src).unwrap(), b"ORIGINAL");
    }

    #[test]
    fn not_enough_space_is_refused_before_writing() {
        let s = Scratch::new("space");
        let src = s.file("movie.mp4", b"ORIGINAL");
        let g = SourceGuard::capture(&src).unwrap();
        let names = vec!["out.mp4".to_string()];
        let c = CancelToken::new();
        let wrote = Cell::new(false);
        let o = run_save(
            &job(&g, &s.0, &names, &[1_000_000_000], &c),
            &|_| Some(500_000_000),
            &mut |i, p, c2, pr| {
                wrote.set(true);
                ok_write(i, p, c2, pr)
            },
            &mut ok_verify,
            &mut |_| {},
        );
        assert!(
            matches!(
                o.error,
                Some(SaveError::NoSpace {
                    free: 500_000_000,
                    ..
                })
            ),
            "{:?}",
            o.error
        );
        assert!(!wrote.get());
        // 10 % + 16 MiB margin is demanded
        let o = run_save(
            &job(&g, &s.0, &names, &[1_000_000_000], &c),
            &|_| Some(1_100_000_000),
            &mut ok_write,
            &mut ok_verify,
            &mut |_| {},
        );
        assert!(matches!(o.error, Some(SaveError::NoSpace { .. })));
        let o = run_save(
            &job(&g, &s.0, &names, &[1_000_000_000], &c),
            &|_| Some(1_200_000_000),
            &mut ok_write,
            &mut ok_verify,
            &mut |_| {},
        );
        assert_eq!(o.error, None);
    }

    #[test]
    fn a_source_changed_or_replaced_since_the_plan_blocks_the_save() {
        let s = Scratch::new("guard");
        let src = s.file("movie.mp4", b"ORIGINAL");
        let g = SourceGuard::capture(&src).unwrap();
        let names = vec!["out.mp4".to_string()];
        let c = CancelToken::new();
        fs::write(&src, b"ORIGINAL-EDITED").unwrap();
        let o = run_save(
            &job(&g, &s.0, &names, &[1], &c),
            &plenty,
            &mut ok_write,
            &mut ok_verify,
            &mut |_| {},
        );
        assert!(
            matches!(o.error, Some(SaveError::SourceChanged(_))),
            "{:?}",
            o.error
        );
        assert_eq!(s.names(), vec!["movie.mp4"]);
        // modified DURING the write: caught before publishing
        let src2 = s.file("other.mp4", b"ABCDEFGH");
        let g2 = SourceGuard::capture(&src2).unwrap();
        let names2 = vec!["out2.mp4".to_string()];
        let o = run_save(
            &job(&g2, &s.0, &names2, &[1], &c),
            &plenty,
            &mut |i, p, c2, pr| {
                fs::write(&src2, b"CHANGED-WHILE-WRITING").unwrap();
                ok_write(i, p, c2, pr)
            },
            &mut ok_verify,
            &mut |_| {},
        );
        assert!(matches!(o.error, Some(SaveError::SourceChanged(_))));
        assert!(
            !s.names()
                .iter()
                .any(|n| n.contains("out2") || n.contains("mf-tmp")),
            "{:?}",
            s.names()
        );
        // deleted source
        fs::remove_file(&src2).unwrap();
        assert!(g2.verify().is_err());
    }

    #[test]
    fn separate_outputs_keep_the_finished_ones_when_a_later_one_fails() {
        let s = Scratch::new("partial");
        let src = s.file("movie.mp4", b"ORIGINAL");
        let g = SourceGuard::capture(&src).unwrap();
        let names = vec!["a.mp4".to_string(), "b.mp4".to_string()];
        let c = CancelToken::new();
        let o = run_save(
            &job(&g, &s.0, &names, &[1, 1], &c),
            &plenty,
            &mut |i, p, c2, pr| {
                if i == 0 {
                    ok_write(i, p, c2, pr)
                } else {
                    Err("second failed".into())
                }
            },
            &mut ok_verify,
            &mut |_| {},
        );
        assert_eq!(o.published.len(), 1);
        assert_eq!(
            o.error,
            Some(SaveError::WriteFailed("second failed".into()))
        );
        assert_eq!(
            s.names(),
            vec!["a.mp4", "movie.mp4"],
            "a.mp4 is complete and kept; the temporary file of b.mp4 is gone"
        );
    }

    #[test]
    fn temp_file_only_removes_its_own_path_and_only_in_its_directory() {
        let s = Scratch::new("temp");
        let victim = s.file("important.mp4", b"KEEP");
        let t = TempFile::create(&s.0, "x.mp4").unwrap();
        let p = t.path().to_path_buf();
        assert!(p.exists());
        drop(t);
        assert!(!p.exists());
        // a TempFile pointing at something that does not have the temporary shape is never removed
        let fake = TempFile {
            path: victim.clone(),
            dir: s.0.clone(),
            armed: true,
            guard: None,
        };
        drop(fake);
        assert!(
            victim.exists(),
            "a path without the temporary-file shape is never deleted"
        );
        let other = Scratch::new("other");
        let fake = TempFile {
            path: other.file(".x.mf-tmp-9.part", b"Z"),
            dir: s.0.clone(),
            armed: true,
            guard: None,
        };
        let fp = fake.path.clone();
        drop(fake);
        assert!(
            fp.exists(),
            "a file outside the output directory is never deleted"
        );
    }

    #[test]
    fn verbatim_drive_prefix_is_removed_and_unc_is_kept() {
        assert_eq!(
            plain_path(PathBuf::from(r"\\?\C:\a\b")),
            PathBuf::from(r"C:\a\b")
        );
        assert_eq!(
            plain_path(PathBuf::from(r"\\?\UNC\srv\share")),
            PathBuf::from(r"\\?\UNC\srv\share")
        );
        assert_eq!(plain_path(PathBuf::from(r"C:\a")), PathBuf::from(r"C:\a"));
    }

    #[test]
    fn default_names() {
        let p = Path::new("C:/clips/Round 3.mp4");
        assert_eq!(
            default_output_name(p, SaveMode::Joined, 0, 1),
            "Round 3 (cut).mp4"
        );
        assert_eq!(
            default_output_name(p, SaveMode::Separate, 1, 3),
            "Round 3 (clip 2 of 3).mp4"
        );
        assert_eq!(
            default_output_name(Path::new("x"), SaveMode::Joined, 0, 1),
            "x (cut)"
        );
    }

    // ---- registry integration (Task 014, L-81) ----

    fn run_registered(
        s: &Scratch,
        reg: &crate::recovery::Registry,
        write: &mut WriteFn<'_>,
        verify: &mut dyn FnMut(usize, &Path) -> Result<(), String>,
    ) -> (SaveOutcome, PathBuf) {
        let src = s.file("src.mp4", b"SOURCE");
        let g = SourceGuard::capture(&src).unwrap();
        let out = s.0.join("out");
        fs::create_dir_all(&out).unwrap();
        let names = vec!["clip.mp4".to_string()];
        let est = vec![10u64];
        let c = CancelToken::new();
        let mut sj = job(&g, &out, &names, &est, &c);
        sj.registry = Some((
            reg,
            crate::recovery::Owner {
                pid: std::process::id(),
                start: 1,
            },
        ));
        (run_save(&sj, &|_| None, write, verify, &mut |_| {}), out)
    }

    fn entries(reg: &crate::recovery::Registry) -> Vec<String> {
        fs::read_dir(reg.dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_registered_job_is_visible_while_it_writes_and_gone_after_publishing() {
        let s = Scratch::new("reg-ok");
        let reg = crate::recovery::Registry::open(&s.0.join("jobs")).unwrap();
        let seen = std::cell::RefCell::new(Vec::new());
        let (o, out) = run_registered(
            &s,
            &reg,
            &mut |_, p, _, _| {
                // while writing: the entry exists and names exactly this temporary file
                let f = crate::recovery::scan(&reg, &|_| true);
                seen.borrow_mut().push(f);
                fs::write(p, b"OUTPUT").map_err(|e| e.to_string())
            },
            &mut |_, _| Ok(()),
        );
        assert_eq!(o.error, None);
        let seen = seen.into_inner();
        assert!(matches!(&seen[0][0], crate::recovery::Finding::Active(e)
            if e.state == crate::recovery::JobState::Writing && e.target == out.join("clip.mp4")));
        assert!(entries(&reg).is_empty(), "published: the entry is removed");
        assert!(out.join("clip.mp4").exists());
    }

    #[test]
    fn failed_cancelled_and_unverified_jobs_leave_no_entry_and_no_file() {
        for case in ["write", "verify"] {
            let s = Scratch::new(&format!("reg-{case}"));
            let reg = crate::recovery::Registry::open(&s.0.join("jobs")).unwrap();
            let (o, out) = run_registered(
                &s,
                &reg,
                &mut |_, p, _, _| {
                    fs::write(p, b"PARTIAL").map_err(|e| e.to_string())?;
                    if case == "write" {
                        Err("boom".into())
                    } else {
                        Ok(())
                    }
                },
                &mut |_, _| Err("bad file".into()),
            );
            assert!(o.error.is_some(), "{case}");
            assert!(
                entries(&reg).is_empty(),
                "{case}: entry removed with the file"
            );
            let left: Vec<_> = fs::read_dir(&out).unwrap().collect();
            assert!(left.is_empty(), "{case}: no file left");
        }
    }

    #[test]
    fn an_unregistrable_job_creates_no_temporary_file() {
        let s = Scratch::new("reg-none");
        // a registry folder that is removed under the job: the entry cannot be written
        let reg = crate::recovery::Registry::open(&s.0.join("jobs")).unwrap();
        fs::remove_dir_all(reg.dir()).unwrap();
        let (o, out) = run_registered(
            &s,
            &reg,
            &mut |_, p, _, _| fs::write(p, b"X").map_err(|e| e.to_string()),
            &mut |_, _| Ok(()),
        );
        assert!(matches!(o.error, Some(SaveError::Io(_))), "{:?}", o.error);
        assert!(fs::read_dir(&out).unwrap().next().is_none());
    }
}
