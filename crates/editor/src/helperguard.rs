//! Launch hardening of the media helper process (FFI-R02, Task 016, L-95).
//!
//! What the editor launches is not "whatever `mf-mediahelper.exe` is next to me" any more but a file that was **identified** and then **held**:
//! - the path must be absolute and its folder and file must not be links/reparse points (a junction or symbolic link could point anywhere);
//! - the file name must be exactly `mf-mediahelper.exe`;
//! - the folder must carry `mf-artifacts.txt`, the manifest of the **artifact set** this build belongs to (one line `SHA256  name` per file, plus `set: <id>`);
//!   the helper is accepted only when its SHA-256 equals the manifest's entry. Each build has its own set; no single hash is compiled in for all future
//!   builds, and a helper from another build (or a half-updated folder) is refused with a message that names both hashes;
//! - the file is opened ONCE with `FILE_SHARE_READ` only and hashed through that very handle ([`player_ffmpeg::ffi::verify_pinned`]); the handle stays open
//!   while the helper runs, so no other process can overwrite, delete or rename it between the check and the launch (time-of-check/time-of-use).
//!
//! What this does NOT do: it does not defend against someone who can already write to the application folder (they can replace the helper AND its manifest
//! before the program starts): the manifest ties the helper to its build and closes the swap window; it is not a signature. The helper is not a sandbox
//! either (a Job Object limits lifetime and resources, not what the process may read or write).

use std::path::{Path, PathBuf};

use player_ffmpeg::ffi::{PinnedFile, canonical_dll_dir, verify_pinned};

/// Name of the only helper program.
pub const HELPER_NAME: &str = "mf-mediahelper.exe";
/// Name of the manifest of the artifact set, in the folder of the helper.
pub const MANIFEST_NAME: &str = "mf-artifacts.txt";
/// Largest manifest accepted (it lists a handful of files).
const MAX_MANIFEST_BYTES: u64 = 16 * 1024;

/// A helper that was identified and is held unchanged.
#[derive(Debug)]
pub struct VerifiedHelper {
    /// Absolute canonical path of the helper.
    pub path: PathBuf,
    /// Its folder (used as the helper's working directory).
    pub dir: PathBuf,
    /// Identifier of the artifact set from the manifest.
    pub artifact_set: String,
    /// SHA-256 of the helper (upper case hex).
    pub sha256: String,
    _held: Vec<PinnedFile>,
}

/// The parsed manifest: the set id and `(name, sha256)` entries.
#[derive(Debug, PartialEq, Eq)]
pub struct Manifest {
    /// `set:` line.
    pub set: String,
    /// Entries.
    pub files: Vec<(String, String)>,
}

/// Parses the text of a manifest. Blank lines and `#` comments are ignored; every other line is `set: <id>` or `<64 hex>  <name>`.
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let mut set = None;
    let mut files = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(id) = line.strip_prefix("set:") {
            let id = id.trim();
            if id.is_empty() || id.len() > 120 || !id.chars().all(|c| c.is_ascii_graphic()) {
                return Err(format!("{MANIFEST_NAME} line {}: bad set id", n + 1));
            }
            set = Some(id.to_string());
            continue;
        }
        let (hash, name) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| format!("{MANIFEST_NAME} line {}: expected `SHA256  name`", n + 1))?;
        let name = name.trim().trim_start_matches('*');
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("{MANIFEST_NAME} line {}: not a SHA-256", n + 1));
        }
        if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
            return Err(format!("{MANIFEST_NAME} line {}: bad file name", n + 1));
        }
        files.push((name.to_string(), hash.to_ascii_uppercase()));
    }
    Ok(Manifest {
        set: set.ok_or_else(|| format!("{MANIFEST_NAME} has no `set:` line"))?,
        files,
    })
}

/// Identifies `helper`, checks it against the manifest next to it and holds it. See the module documentation.
pub fn verify_helper(helper: &Path) -> Result<VerifiedHelper, String> {
    use std::os::windows::fs::MetadataExt;
    if !helper.is_absolute() {
        return Err(format!(
            "the helper path must be absolute: {}",
            helper.display()
        ));
    }
    if helper.file_name().is_none_or(|n| n != HELPER_NAME) {
        return Err(format!("the helper must be named {HELPER_NAME}"));
    }
    let parent = helper
        .parent()
        .ok_or("the helper has no folder")?
        .to_path_buf();
    // the folder AS GIVEN must not be a link: canonicalising would silently resolve a junction to wherever it points
    let pmd = std::fs::symlink_metadata(&parent)
        .map_err(|e| format!("the helper's folder {}: {e}", parent.display()))?;
    if pmd.file_attributes() & 0x400 != 0 {
        return Err(format!(
            "the helper's folder {} is a link/reparse point (refused)",
            parent.display()
        ));
    }
    let dir = canonical_dll_dir(&parent)?;
    let manifest_path = dir.join(MANIFEST_NAME);
    let md = std::fs::symlink_metadata(&manifest_path).map_err(|e| {
        format!(
            "no artifact manifest ({MANIFEST_NAME}) next to the helper: {e}; run scripts/write-artifact-manifest.ps1 for this build"
        )
    })?;
    if !md.is_file() || md.file_attributes() & 0x400 != 0 {
        return Err(format!(
            "{MANIFEST_NAME} is not a regular file (links are refused)"
        ));
    }
    if md.len() > MAX_MANIFEST_BYTES {
        return Err(format!("{MANIFEST_NAME} is too large"));
    }
    let text =
        std::fs::read_to_string(&manifest_path).map_err(|e| format!("{MANIFEST_NAME}: {e}"))?;
    let manifest = parse_manifest(&text)?;
    let want = manifest
        .files
        .iter()
        .find(|(n, _)| n == HELPER_NAME)
        .map(|(_, h)| h.clone())
        .ok_or_else(|| {
            format!(
                "artifact set `{}` does not list {HELPER_NAME}; this is not a verified build",
                manifest.set
            )
        })?;
    let held = verify_pinned(&dir, &[(HELPER_NAME, want.as_str())]).map_err(|e| {
        format!(
            "the media helper is not the one of artifact set `{}`: {e}",
            manifest.set
        )
    })?;
    let path = held
        .first()
        .map(|p| p.path.clone())
        .ok_or("internal: no pinned helper")?;
    Ok(VerifiedHelper {
        path,
        dir,
        artifact_set: manifest.set,
        sha256: want,
        _held: held,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_ffmpeg::sha256::sha256_hex;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let p = std::env::temp_dir().join(format!(
                "mf-hguard-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            ));
            std::fs::create_dir(&p).unwrap();
            Scratch(p)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            // only the folder created above (name and location checked)
            if self.0.starts_with(std::env::temp_dir())
                && self
                    .0
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("mf-hguard-"))
            {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    fn install(dir: &Path, bytes: &[u8], set: &str) -> PathBuf {
        let exe = dir.join(HELPER_NAME);
        std::fs::write(&exe, bytes).unwrap();
        std::fs::write(
            dir.join(MANIFEST_NAME),
            format!("# test\nset: {set}\n{}  {HELPER_NAME}\n", sha256_hex(bytes)),
        )
        .unwrap();
        exe
    }

    #[test]
    fn a_helper_that_matches_its_artifact_set_is_accepted_and_held() {
        let s = Scratch::new("ok");
        let exe = install(&s.0, b"helper build A", "build-A");
        let v = verify_helper(&exe).unwrap();
        assert_eq!(v.artifact_set, "build-A");
        assert_eq!(v.sha256, sha256_hex(b"helper build A").to_ascii_uppercase());
        // while it is held nobody can overwrite or delete it (the swap window between the check and the launch is closed)
        assert!(
            std::fs::write(&exe, b"evil").is_err(),
            "overwrite must be refused while held"
        );
        assert!(
            std::fs::remove_file(&exe).is_err(),
            "delete must be refused while held"
        );
        drop(v);
        assert!(std::fs::write(&exe, b"free again").is_ok());
    }

    #[test]
    fn a_replaced_helper_is_refused_naming_the_set() {
        let s = Scratch::new("tamper");
        let exe = install(&s.0, b"helper build A", "build-A");
        std::fs::write(&exe, b"helper from another build").unwrap();
        let e = verify_helper(&exe).unwrap_err();
        assert!(e.contains("build-A") && e.contains("SHA-256"), "{e}");
    }

    #[test]
    fn a_missing_manifest_or_entry_is_refused() {
        let s = Scratch::new("nomf");
        let exe = s.0.join(HELPER_NAME);
        std::fs::write(&exe, b"x").unwrap();
        assert!(verify_helper(&exe).unwrap_err().contains(MANIFEST_NAME));
        std::fs::write(
            s.0.join(MANIFEST_NAME),
            format!("set: s1\n{}  other.exe\n", sha256_hex(b"x")),
        )
        .unwrap();
        assert!(verify_helper(&exe).unwrap_err().contains("does not list"));
    }

    #[test]
    fn a_helper_that_does_not_exist_or_has_another_name_or_a_relative_path_is_refused() {
        let s = Scratch::new("names");
        assert!(verify_helper(&s.0.join(HELPER_NAME)).is_err());
        let other = s.0.join("evil.exe");
        std::fs::write(&other, b"x").unwrap();
        assert!(verify_helper(&other).unwrap_err().contains("named"));
        assert!(
            verify_helper(Path::new(HELPER_NAME))
                .unwrap_err()
                .contains("absolute")
        );
    }

    #[test]
    fn a_folder_that_is_a_junction_is_refused() {
        let s = Scratch::new("junction");
        let real = s.0.join("real");
        std::fs::create_dir(&real).unwrap();
        install(&real, b"helper", "set-J");
        let link = s.0.join("link");
        // a junction needs no privilege (a symbolic link does)
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&real)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !made {
            eprintln!("junction could not be created here; case not exercised");
            return;
        }
        let e = verify_helper(&link.join(HELPER_NAME)).unwrap_err();
        assert!(e.contains("link"), "{e}");
        // the same helper through its real folder is fine
        assert!(verify_helper(&real.join(HELPER_NAME)).is_ok());
        // remove the junction itself (not its target) before the scratch folder is cleaned
        let _ = std::process::Command::new("cmd")
            .args(["/C", "rmdir"])
            .arg(&link)
            .output();
    }

    #[test]
    fn the_manifest_parser_refuses_malformed_lines() {
        assert!(parse_manifest("set: a\nnothex  x.exe\n").is_err());
        assert!(parse_manifest(&format!("{}  ..\\x.exe\nset: a\n", "A".repeat(64))).is_err());
        assert!(
            parse_manifest(&format!("{}  x.exe\n", "A".repeat(64))).is_err(),
            "no set line"
        );
        let ok = parse_manifest(&format!("# c\nset: s\n{}  *x.exe\n", "a".repeat(64))).unwrap();
        assert_eq!(ok.files, vec![("x.exe".into(), "A".repeat(64))]);
    }
}
