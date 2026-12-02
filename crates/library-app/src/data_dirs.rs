//! Where MomentForge keeps its own data (Task 010). The recordings stay where the user keeps them; only the application's data lives here.
//!
//! ```text
//! <root>\db\library.db      the library database (+ its -wal/-shm files)
//! <root>\settings\          settings (reserved; created, not used yet)
//! <root>\thumbs\            thumbnail disk cache (disposable: can be deleted at any time without losing user data)
//! <root>\tmp\               temporary files of the application (disposable)
//! <root>\logs\              diagnostic logs (reserved)
//! ```
//!
//! `<root>` is, in this order: `--data-dir DIR` (tests, benchmarks, anything explicit), `--portable` (`MomentForge-data` next to the executable),
//! otherwise the Known Folder `LocalAppData` + `\MomentForge`. The legacy flat layout (`--library-dir DIR`: `library.db` and `thumbs\` directly in DIR,
//! as used by the Phase 02-A benchmarks) is still understood so that earlier measurements stay reproducible.
//!
//! Nothing here moves or deletes existing data. A real user database is never created by the automatic tests: they always pass an explicit root.

use std::path::{Path, PathBuf};

/// Name of the application folder below `LocalAppData`.
pub const APP_DIR: &str = "MomentForge";
/// Name of the folder next to the executable in portable mode.
pub const PORTABLE_DIR: &str = "MomentForge-data";

/// How the root was chosen (reported in the benchmark output and the UI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// `--data-dir`.
    Explicit,
    /// `--portable`.
    Portable,
    /// Known Folder LocalAppData.
    LocalAppData,
    /// `--library-dir`: the flat layout of Phase 02-A.
    LegacyFlat,
}

impl Origin {
    /// Stable text for logs and reports.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Portable => "portable",
            Self::LocalAppData => "local-app-data",
            Self::LegacyFlat => "legacy-flat",
        }
    }
}

/// The directories of one data root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDirs {
    /// Root.
    pub root: PathBuf,
    /// Directory of `library.db`.
    pub db_dir: PathBuf,
    /// Settings.
    pub settings: PathBuf,
    /// Thumbnail disk cache.
    pub thumbs: PathBuf,
    /// Temporary files.
    pub tmp: PathBuf,
    /// Logs.
    pub logs: PathBuf,
    /// How it was chosen.
    pub origin: Origin,
}

impl DataDirs {
    /// The structured layout below `root`.
    #[must_use]
    pub fn under(root: &Path, origin: Origin) -> Self {
        Self {
            root: root.to_path_buf(),
            db_dir: root.join("db"),
            settings: root.join("settings"),
            thumbs: root.join("thumbs"),
            tmp: root.join("tmp"),
            logs: root.join("logs"),
            origin,
        }
    }

    /// The flat layout of Phase 02-A: database and `thumbs\` directly in `dir`.
    #[must_use]
    pub fn legacy_flat(dir: &Path) -> Self {
        Self {
            root: dir.to_path_buf(),
            db_dir: dir.to_path_buf(),
            settings: dir.join("settings"),
            thumbs: dir.join("thumbs"),
            tmp: dir.join("tmp"),
            logs: dir.join("logs"),
            origin: Origin::LegacyFlat,
        }
    }

    /// Chooses the root from the command line. `exe_dir` is the directory of the executable (portable mode); `local_app_data` is looked up only
    /// when neither an explicit directory nor portable mode was requested.
    ///
    /// # Errors
    /// The default location could not be determined.
    pub fn resolve(
        explicit: Option<&Path>,
        legacy_flat: Option<&Path>,
        portable: bool,
        exe_dir: Option<&Path>,
        local_app_data: impl FnOnce() -> Result<PathBuf, String>,
    ) -> Result<Self, String> {
        if let Some(dir) = explicit {
            return Ok(Self::under(dir, Origin::Explicit));
        }
        if let Some(dir) = legacy_flat {
            return Ok(Self::legacy_flat(dir));
        }
        if portable {
            let exe = exe_dir.ok_or("portable mode needs the directory of the executable")?;
            return Ok(Self::under(&exe.join(PORTABLE_DIR), Origin::Portable));
        }
        let base = local_app_data()?;
        Ok(Self::under(&base.join(APP_DIR), Origin::LocalAppData))
    }

    /// Path of the database file.
    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        self.db_dir.join("library.db")
    }

    /// Creates every directory (existing ones are left as they are).
    ///
    /// # Errors
    /// I/O errors.
    pub fn ensure(&self) -> std::io::Result<()> {
        for d in [
            &self.db_dir,
            &self.settings,
            &self.thumbs,
            &self.tmp,
            &self.logs,
        ] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        // inside the cargo target directory of the build, never a user location
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("perf-results")
            .join("task010")
            .join("unit-tmp");
        let d = base.join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d
    }

    fn never() -> Result<PathBuf, String> {
        Err("LocalAppData must not be consulted here".into())
    }

    #[test]
    fn explicit_directory_wins_and_never_consults_local_app_data() {
        let root = scratch("explicit");
        let d = DataDirs::resolve(Some(&root), None, true, Some(Path::new("x")), never)
            .expect("resolve");
        assert_eq!(d.origin, Origin::Explicit);
        assert_eq!(d.db_path(), root.join("db").join("library.db"));
        assert_eq!(d.thumbs, root.join("thumbs"));
        d.ensure().expect("ensure");
        for sub in ["db", "settings", "thumbs", "tmp", "logs"] {
            assert!(root.join(sub).is_dir(), "{sub}");
        }
        // idempotent
        d.ensure().expect("ensure again");
    }

    #[test]
    fn legacy_flat_layout_keeps_database_and_thumbs_in_one_folder() {
        let root = scratch("legacy");
        let d = DataDirs::resolve(None, Some(&root), false, None, never).expect("resolve");
        assert_eq!(d.origin, Origin::LegacyFlat);
        assert_eq!(d.db_path(), root.join("library.db"));
        assert_eq!(d.thumbs, root.join("thumbs"));
    }

    #[test]
    fn portable_mode_lives_next_to_the_executable() {
        let exe = scratch("portable");
        let d = DataDirs::resolve(None, None, true, Some(&exe), never).expect("resolve");
        assert_eq!(d.origin, Origin::Portable);
        assert_eq!(d.root, exe.join(PORTABLE_DIR));
        assert!(DataDirs::resolve(None, None, true, None, never).is_err());
    }

    #[test]
    fn default_is_the_known_folder_local_app_data_without_creating_anything() {
        // only asks the shell; nothing is created (no `ensure`)
        let d = DataDirs::resolve(None, None, false, None, crate::winshell::local_app_data)
            .expect("resolve");
        assert_eq!(d.origin, Origin::LocalAppData);
        assert!(d.root.ends_with(APP_DIR));
        let parent = d.root.parent().expect("parent");
        assert!(parent.is_dir(), "LocalAppData exists: {}", parent.display());
        assert!(
            parent.ends_with("Local"),
            "LocalAppData ends with \\Local: {}",
            parent.display()
        );
    }
}
