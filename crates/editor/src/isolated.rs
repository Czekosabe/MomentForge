//! Runs the scan of a source file and the stream-copy writer in the media helper process (FFI-ISO-01, ADR 0035) instead of inside the editor.
//!
//! Guarantees: the helper runs in a Job Object that is killed with its last handle (no helper outlives the editor, none stays idle: one process per
//! operation, gone when the operation ends); its output is bounded (lines and total bytes), it has a wall-clock limit and obeys the caller's cancel; at most
//! [`MAX_ACTIVE_HELPERS`] run at the same time; whatever the helper says is parsed by `helperproto`, which refuses anything that is not exactly the
//! protocol. There is NO silent fall-back to the in-process path: a missing or failing helper is an error the caller sees.
//!
//! What this does not do (stated in docs/KNOWN_ISSUES.md): the helper is not a sandbox — it runs with the rights of the user, and the helper
//! executable and the FFmpeg folder are found next to / by the path the caller gives (FFI-R01).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use player_ffmpeg::mux::{CANCELLED, RemuxJob, RemuxReport, Scan};
use proc_job::{HelperEnd, HelperSpec, run_helper};

use crate::helperproto::{ReportReader, ScanReader, job_to_text};

/// Most helpers that may run at once; one more is refused (not queued without bound).
pub const MAX_ACTIVE_HELPERS: usize = 2;
/// Largest scan output accepted (about 48 bytes per packet line at the editor's packet limit, plus metadata).
pub const MAX_SCAN_OUTPUT_BYTES: u64 = 256 * 1024 * 1024;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// Number of helpers running now (for tests and the status line).
#[must_use]
pub fn active_helpers() -> usize {
    ACTIVE.load(Ordering::SeqCst)
}

struct Slot;

impl Slot {
    fn take() -> Result<Slot, String> {
        let mut cur = ACTIVE.load(Ordering::SeqCst);
        loop {
            if cur >= MAX_ACTIVE_HELPERS {
                return Err(format!(
                    "too many media helpers are running ({cur}); wait for one to finish"
                ));
            }
            match ACTIVE.compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Ok(Slot),
                Err(v) => cur = v,
            }
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How to reach the helper.
#[derive(Debug, Clone)]
pub struct Isolation {
    /// Absolute path of `mf-mediahelper.exe`.
    pub helper: PathBuf,
    /// The FFmpeg folder the helper loads (the helper verifies it itself, as the editor does).
    pub ffmpeg_dir: PathBuf,
    /// Wall-clock limit of a scan.
    pub scan_timeout: Duration,
    /// Wall-clock limit of one stream-copy write.
    pub remux_timeout: Duration,
    /// The helper as identified and held by [`crate::helperguard::verify_helper`] (FFI-R02). `None` only for [`Isolation::new`] (tests and comparisons):
    /// the program and the library always use [`Isolation::new_verified`].
    verified: Option<std::sync::Arc<crate::helperguard::VerifiedHelper>>,
}

/// The helper next to the running executable, if it exists.
#[must_use]
pub fn helper_next_to_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.join("mf-mediahelper.exe");
    p.is_file().then_some(p)
}

fn describe_end(end: HelperEnd, tail: &str) -> String {
    let last = tail
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .unwrap_or("no message");
    match end {
        HelperEnd::Exited(c) => format!("the media helper stopped with code {c}: {last}"),
        HelperEnd::Cancelled => CANCELLED.to_string(),
        HelperEnd::TimedOut => "the media helper did not finish in time and was stopped".into(),
        HelperEnd::OutputLimit => {
            "the media helper produced too much output and was stopped".into()
        }
    }
}

impl Isolation {
    /// A helper setup with the default limits (scan 5 minutes, write 2 hours) and NO identity check of the helper (tests of the protocol only).
    #[must_use]
    pub fn new(helper: PathBuf, ffmpeg_dir: PathBuf) -> Self {
        Isolation {
            helper,
            ffmpeg_dir,
            scan_timeout: Duration::from_secs(300),
            remux_timeout: Duration::from_secs(2 * 3600),
            verified: None,
        }
    }

    /// The setup used by the program: the helper is identified against the manifest of its artifact set and held unchanged while this value lives (FFI-R02);
    /// it runs from its own folder. A helper that is not part of a verified artifact set is an error the caller sees (no fall-back).
    pub fn new_verified(helper: &Path, ffmpeg_dir: PathBuf) -> Result<Self, String> {
        let v = crate::helperguard::verify_helper(helper)?;
        let mut s = Isolation::new(v.path.clone(), ffmpeg_dir);
        s.verified = Some(std::sync::Arc::new(v));
        Ok(s)
    }

    /// The identity of the helper this setup runs, when it was verified: `(artifact set, SHA-256)`.
    #[must_use]
    pub fn identity(&self) -> Option<(&str, &str)> {
        self.verified
            .as_ref()
            .map(|v| (v.artifact_set.as_str(), v.sha256.as_str()))
    }

    fn spec(&self, args: Vec<std::ffi::OsString>) -> HelperSpec {
        let mut spec = HelperSpec::new(&self.helper, args);
        spec.cwd = self.verified.as_ref().map(|v| v.dir.clone());
        spec
    }

    /// Scans `input` in the helper.
    pub fn scan(
        &self,
        input: &Path,
        cancel: &dyn Fn() -> bool,
        max_packets: usize,
    ) -> Result<Scan, String> {
        let _slot = Slot::take()?;
        let args = vec![
            "scan".into(),
            "--ffmpeg-dir".into(),
            self.ffmpeg_dir.as_os_str().to_os_string(),
            "--input".into(),
            input.as_os_str().to_os_string(),
            "--max-packets".into(),
            max_packets.to_string().into(),
        ];
        let mut spec = self.spec(args);
        spec.max_line_bytes = 256 * 1024;
        spec.max_stdout_bytes = MAX_SCAN_OUTPUT_BYTES;
        spec.timeout = Some(self.scan_timeout);
        let mut reader = ScanReader::new(max_packets);
        let mut bad: Option<String> = None;
        let mut helper_error: Option<String> = None;
        let outcome = run_helper(&spec, cancel, &mut |l| {
            if let Some(h) = l.strip_prefix("ERR ") {
                // the helper's own message about why it could not read the file
                helper_error = crate::helperproto::unhex(h).ok();
            } else if bad.is_none()
                && let Err(e) = reader.line(l)
            {
                bad = Some(e);
            }
        })?;
        match outcome.end {
            HelperEnd::Exited(0) => {}
            HelperEnd::Exited(_) => {
                return Err(
                    helper_error.unwrap_or_else(|| describe_end(outcome.end, &outcome.stderr_tail))
                );
            }
            other => return Err(describe_end(other, &outcome.stderr_tail)),
        }
        if let Some(b) = bad {
            return Err(format!("the media helper's answer was refused: {b}"));
        }
        reader.finish()
    }

    /// Runs the stream-copy job in the helper; `progress` gets the fraction written.
    pub fn remux(
        &self,
        job: &RemuxJob,
        cancel: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<RemuxReport, String> {
        let _slot = Slot::take()?;
        // the job file lives in a folder of its own, removed when the call ends
        let work = std::env::temp_dir().join(format!(
            "mf-helperjob-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir(&work).map_err(|e| format!("cannot create the work folder: {e}"))?;
        let result = (|| {
            let file = work.join("job.txt");
            std::fs::write(&file, job_to_text(job))
                .map_err(|e| format!("cannot write the job file: {e}"))?;
            let args = vec![
                "remux".into(),
                "--ffmpeg-dir".into(),
                self.ffmpeg_dir.as_os_str().to_os_string(),
                "--job".into(),
                file.as_os_str().to_os_string(),
            ];
            let mut spec = self.spec(args);
            spec.max_line_bytes = 64 * 1024;
            spec.max_stdout_bytes = 16 * 1024 * 1024;
            spec.timeout = Some(self.remux_timeout);
            let mut reader = ReportReader::default();
            let mut bad: Option<String> = None;
            let outcome = run_helper(&spec, cancel, &mut |l| {
                if bad.is_none() {
                    match reader.line(l) {
                        Ok(()) => progress(reader.progress),
                        Err(e) => bad = Some(e),
                    }
                }
            })?;
            match outcome.end {
                HelperEnd::Exited(0) => {}
                HelperEnd::Exited(_) => {
                    // an `ERR` line carries the helper's own message
                    return match reader.finish() {
                        Err(m) if bad.is_none() && !m.starts_with("the helper ended") => Err(m),
                        _ => Err(describe_end(outcome.end, &outcome.stderr_tail)),
                    };
                }
                other => return Err(describe_end(other, &outcome.stderr_tail)),
            }
            if let Some(b) = bad {
                return Err(format!("the media helper's answer was refused: {b}"));
            }
            reader.finish()
        })();
        // only the folder created above (name and location checked)
        if work.starts_with(std::env::temp_dir())
            && work
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("mf-helperjob-"))
        {
            let _ = std::fs::remove_dir_all(&work);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // the slot counter is process-wide: these tests must not overlap
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn the_helper_slots_are_bounded_and_released() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let a = Slot::take().unwrap();
        let b = Slot::take().unwrap();
        assert!(Slot::take().is_err(), "a third helper is refused");
        drop(a);
        let c = Slot::take().unwrap();
        drop((b, c));
        assert_eq!(active_helpers(), 0);
    }

    #[test]
    fn a_missing_helper_is_an_error_not_a_fallback() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let iso = Isolation::new(
            PathBuf::from("C:\\definitely\\not\\here\\mf-mediahelper.exe"),
            PathBuf::from("C:\\x"),
        );
        let e = iso
            .scan(Path::new("C:\\x\\f.mp4"), &|| false, 10)
            .unwrap_err();
        assert!(!e.is_empty());
        assert_eq!(active_helpers(), 0, "the slot was released");
    }
}
