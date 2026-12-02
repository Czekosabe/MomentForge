//! Windows path handling for the library: normalised identity keys, reparse-point detection, supported extensions.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The Windows path separator.
const SEP: char = '\u{5c}';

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
