//! Windows path handling for the library: normalised identity keys, reparse-point detection, supported extensions.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The Windows path separator.
const SEP: char = '\u{5c}';

/// The marker file of an Instant Replay buffer folder (Task 049, ADR 0077, L-324). A folder that contains it holds private, unfinished buffer data (`init.mp4`,
/// fragments): the scanner and the watcher never index anything in it, whatever way the folder got under a library root.
pub const REPLAY_BUFFER_MARKER: &str = ".mf-replay-buffer";

/// True when `dir` is an Instant Replay buffer folder.
#[must_use]
pub fn is_replay_buffer_dir(dir: &Path) -> bool {
    dir.join(REPLAY_BUFFER_MARKER).is_file()
}

/// Extensions the scanner treats as candidate media files (lower case, without the dot). Others are ignored and counted.
pub const SUPPORTED_EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "mkv", "webm"];

/// True when `name` ends in a supported extension (ASCII case-insensitive, as NTFS treats extensions).
#[must_use]
pub fn is_supported_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && SUPPORTED_EXTENSIONS
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
    })
}

/// Removes the `\\?\` (and `\\?\UNC\`) verbatim prefix that `canonicalize` and long-path handling add.
#[must_use]
pub fn strip_verbatim(p: &str) -> String {
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        p.to_string()
    }
}

/// Identity key of a path: no verbatim prefix, `\` separators, no trailing separator (except a drive root), Unicode lower case.
///
/// NTFS compares names case-insensitively using its own upper-case table; `str::to_lowercase` is a close approximation, not an exact
/// equivalent (documented limitation: two names that differ only in exotic case pairs may be merged or kept apart wrongly).
#[must_use]
pub fn path_key(p: &str) -> String {
    let s = strip_verbatim(p).replace('/', "\u{5c}");
    let t = if s.len() > 3 {
        s.trim_end_matches(SEP)
    } else {
        s.as_str()
    };
    t.to_lowercase()
}

/// True when `child` (a key) lies strictly below `parent` (a key).
#[must_use]
pub fn is_under(child: &str, parent: &str) -> bool {
    let p = parent.trim_end_matches(SEP);
    child.len() > p.len() + 1 && child.starts_with(p) && child.as_bytes()[p.len()] == SEP as u8
}

/// True for `\\server\share\…` paths (not for `\\?\C:\…`).
#[must_use]
pub fn is_unc(p: &Path) -> bool {
    let s = p.to_string_lossy();
    s.starts_with(r"\\") && !s.starts_with(r"\\?\") && !s.starts_with(r"\\.\")
}

/// True for symbolic links, junctions and other reparse points (they are not followed by default).
#[must_use]
pub fn is_reparse_point(md: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || md.file_type().is_symlink()
    }
    #[cfg(not(windows))]
    {
        md.file_type().is_symlink()
    }
}

/// Canonical, verbatim-free form of a folder chosen by the user (resolves `..`, relative paths, short names and links of the ROOT only).
///
/// # Errors
/// I/O errors (the folder does not exist, no access).
pub fn canonical_folder(p: &Path) -> std::io::Result<PathBuf> {
    let c = std::fs::canonicalize(p)?;
    Ok(PathBuf::from(strip_verbatim(&c.to_string_lossy())))
}

/// Unix milliseconds of a file-system time (`None` when the file system does not provide it or it predates 1970).
#[must_use]
pub fn unix_ms(t: std::io::Result<SystemTime>) -> Option<i64> {
    let d = t.ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    i64::try_from(d.as_millis()).ok()
}

/// Now, Unix milliseconds.
#[must_use]
pub fn now_ms() -> i64 {
    unix_ms(Ok(SystemTime::now())).unwrap_or(0)
}

/// Width of the zone in which a modification time in the FUTURE still counts as "just written" (clock skew between the writer and this machine, for
/// instance a network share). Beyond it the file is treated as settled, so a wrong timestamp can never keep a file unprobed for ever.
pub const CLOCK_SKEW_TOLERANCE_MS: i64 = 60_000;

/// The settle rule of the library (Task 038, L-271): is a file modified at `modified_ms` still "being written" at `now_ms`?
///
/// True when its age `now - modified` is below `settle_ms` (strict: an age of exactly `settle_ms` is settled) and the modification time is not
/// further in the future than [`CLOCK_SKEW_TOLERANCE_MS`] (strict: exactly that far ahead is settled). One pure function shared by the scanner
/// (`scanner.rs`) and the watcher (`watch.rs`), which used to carry the same expression twice; no clock is read here. The subtraction saturates
/// (identical result for every value a file system time can take; an overflow is impossible there, so this only keeps the function total).
#[must_use]
pub fn is_unsettled(now_ms: i64, modified_ms: i64, settle_ms: i64) -> bool {
    let age = now_ms.saturating_sub(modified_ms);
    age < settle_ms && age > -CLOCK_SKEW_TOLERANCE_MS
}

#[cfg(test)]
mod tests {
    use super::{CLOCK_SKEW_TOLERANCE_MS, is_unsettled};

    const NOW: i64 = 1_800_000_000_000; // a realistic Unix time in milliseconds

    /// `is_unsettled` for a file of the given age (milliseconds before `NOW`; negative = modified in the future).
    fn age(age_ms: i64, settle_ms: i64) -> bool {
        is_unsettled(NOW, NOW - age_ms, settle_ms)
    }

    #[test]
    fn default_window_is_strict_at_2000_ms() {
        assert!(age(0, 2000), "just written");
        assert!(age(1, 2000));
        assert!(age(1999, 2000), "1999 ms: still being written");
        assert!(
            !age(2000, 2000),
            "exactly 2000 ms: settled (strict comparison)"
        );
        assert!(!age(2001, 2000));
        assert!(!age(3_600_000, 2000), "an hour old");
    }

    #[test]
    fn other_windows_move_the_boundary_with_them() {
        for settle in [0_i64, 1, 2, 50, 1999, 2001, 10_000, 600_000] {
            assert!(
                settle == 0 || age(settle - 1, settle),
                "settle {settle}: age {}",
                settle - 1
            );
            assert!(!age(settle, settle), "settle {settle}: age {settle}");
            assert!(
                !age(settle + 1, settle),
                "settle {settle}: age {}",
                settle + 1
            );
        }
        // a zero window never reports a file of age 0 or more as unsettled; only the future zone can
        assert!(!age(0, 0));
        assert!(
            age(-1, 0),
            "1 ms in the future is inside the tolerance zone"
        );
    }

    #[test]
    fn future_times_are_unsettled_only_inside_the_skew_tolerance() {
        assert_eq!(CLOCK_SKEW_TOLERANCE_MS, 60_000, "documented tolerance");
        assert!(age(-1, 2000));
        assert!(age(-50_000, 2000));
        assert!(age(-59_999, 2000), "1 ms inside the tolerance");
        assert!(!age(-60_000, 2000), "exactly the tolerance ahead: settled");
        assert!(!age(-60_001, 2000));
        assert!(
            !age(-3_600_000, 2000),
            "an hour ahead: a wrong clock must not hold a file back"
        );
    }

    #[test]
    fn matches_an_independent_formulation_for_every_age_around_the_edges() {
        // the rule as an interval: unsettled <=> age in [-59_999, settle - 1]
        for settle in [0_i64, 1, 1999, 2000, 2001, 5000] {
            for a in -60_010..=6_000 {
                let expected = (-59_999..settle).contains(&a);
                assert_eq!(age(a, settle), expected, "age {a}, settle {settle}");
            }
        }
    }

    #[test]
    fn extreme_values_neither_panic_nor_report_unsettled() {
        for (now, modified) in [
            (i64::MAX, i64::MIN),
            (i64::MIN, i64::MAX),
            (0, i64::MIN),
            (i64::MAX, 0),
            (i64::MIN, 0),
            (0, i64::MAX),
        ] {
            assert!(!is_unsettled(now, modified, 2000), "{now} {modified}");
        }
        assert!(!is_unsettled(0, 0, i64::MIN), "an absurd negative window");
    }
}
