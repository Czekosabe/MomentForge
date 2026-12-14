//! The persisted language setting (REQ-LANG-03): `<settings>/language.txt` of the existing data folders of the application.
//!
//! ```text
//! format=1
//! language=auto
//! ```
//!
//! `language` is `auto` or the tag of a registered language. A missing file is the default (Automatic). A damaged file (not UTF-8, too large, an
//! unknown key or value, a repeated or missing line), a file of another format version or a file that cannot be read also give Automatic and never
//! stop the start; such a file is replaced only by an explicit choice of the user. Writing is atomic (a temporary file in the same folder, flushed,
//! renamed over the old one).

use std::path::Path;

use crate::Lang;

pub const FILE_NAME: &str = "language.txt";
const FORMAT: u32 = 1;
const MAX_FILE_BYTES: u64 = 4096;

/// What the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LanguageSetting {
    /// Follow the Windows user UI language (the default).
    #[default]
    Auto,
    Fixed(Lang),
}

impl LanguageSetting {
    /// Stable value (settings file, event log, accessibility ids).
    pub fn key(self) -> &'static str {
        match self {
            LanguageSetting::Auto => "auto",
            LanguageSetting::Fixed(l) => l.tag(),
        }
    }
    pub fn parse(v: &str) -> Option<LanguageSetting> {
        if v == "auto" {
            Some(LanguageSetting::Auto)
        } else {
            Lang::all()
                .find(|l| l.tag() == v)
                .map(LanguageSetting::Fixed)
        }
    }
    /// The interface language: a fixed choice wins over the system.
    pub fn resolve(self, system: Lang) -> Lang {
        match self {
            LanguageSetting::Auto => system,
            LanguageSetting::Fixed(l) => l,
        }
    }
}

/// The result of reading the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    Missing,
    Loaded,
    /// Damaged: a diagnostic code (`line 2: unknown-value`), never shown as a sentence.
    Damaged(String),
    /// Another format version (the file is kept until the user chooses).
    Unsupported(u32),
    /// Not readable (the error kind).
    Unreadable(String),
}

impl LoadStatus {
    pub fn key(&self) -> &'static str {
        match self {
            LoadStatus::Missing => "missing",
            LoadStatus::Loaded => "loaded",
            LoadStatus::Damaged(_) => "damaged",
            LoadStatus::Unsupported(_) => "unsupported",
            LoadStatus::Unreadable(_) => "unreadable",
        }
    }
}

pub fn encode(s: LanguageSetting) -> String {
    format!("format={FORMAT}\nlanguage={}\n", s.key())
}

/// Decodes the file text (strict).
pub fn decode(text: &str) -> Result<LanguageSetting, LoadStatus> {
    let mut format = None;
    let mut language = None;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |why: &str| LoadStatus::Damaged(format!("line {}: {why}", no + 1));
        let Some((k, v)) = line.split_once('=') else {
            return Err(bad("missing-equals"));
        };
        match (k.trim(), v.trim()) {
            ("format", v) => {
                if format.is_some() {
                    return Err(bad("repeated-key"));
                }
                let n: u32 = v.parse().map_err(|_| bad("bad-format-number"))?;
                if n != FORMAT {
                    return Err(LoadStatus::Unsupported(n));
                }
                format = Some(n);
            }
            ("language", v) => {
                if language.is_some() {
                    return Err(bad("repeated-key"));
                }
                language = Some(LanguageSetting::parse(v).ok_or_else(|| bad("unknown-value"))?);
            }
            _ => return Err(bad("unknown-key")),
        }
    }
    if format.is_none() {
        return Err(LoadStatus::Damaged("missing-format-line".into()));
    }
    language.ok_or_else(|| LoadStatus::Damaged("missing-language-line".into()))
}

/// Reads the setting. Never fails: every problem gives Automatic with the reason.
pub fn load(path: &Path) -> (LanguageSetting, LoadStatus) {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (LanguageSetting::Auto, LoadStatus::Missing);
        }
        Err(e) => {
            return (
                LanguageSetting::Auto,
                LoadStatus::Unreadable(e.kind().to_string()),
            );
        }
        Ok(m) if !m.is_file() => {
            return (
                LanguageSetting::Auto,
                LoadStatus::Unreadable("not-a-file".into()),
            );
        }
        Ok(m) if m.len() > MAX_FILE_BYTES => {
            return (
                LanguageSetting::Auto,
                LoadStatus::Damaged("file-too-large".into()),
            );
        }
        Ok(_) => {}
    }
    let text = match std::fs::read(path).map(String::from_utf8) {
        Ok(Ok(t)) => t,
        Ok(Err(_)) => {
            return (
                LanguageSetting::Auto,
                LoadStatus::Damaged("not-utf8".into()),
            );
        }
        Err(e) => {
            return (
                LanguageSetting::Auto,
                LoadStatus::Unreadable(e.kind().to_string()),
            );
        }
    };
    match decode(&text) {
        Ok(s) => (s, LoadStatus::Loaded),
        Err(st) => (LanguageSetting::Auto, st),
    }
}

/// Writes the setting atomically (temporary file in the same folder, flushed to disk, renamed over the old file).
pub fn save(path: &Path, s: LanguageSetting) -> std::io::Result<()> {
    use std::io::Write as _;
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("no parent folder"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("txt.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(encode(s).as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "mf-lang-settings-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        d
    }

    #[test]
    fn a_fixed_choice_wins_and_automatic_follows_the_system() {
        assert_eq!(LanguageSetting::Fixed(Lang::PL).resolve(Lang::EN), Lang::PL);
        assert_eq!(LanguageSetting::Fixed(Lang::EN).resolve(Lang::PL), Lang::EN);
        assert_eq!(LanguageSetting::Auto.resolve(Lang::PL), Lang::PL);
        assert_eq!(LanguageSetting::Auto.resolve(Lang::EN), Lang::EN);
        assert_eq!(LanguageSetting::default(), LanguageSetting::Auto);
    }

    #[test]
    fn the_setting_survives_a_restart_and_back_to_automatic() {
        let d = dir("persist");
        let p = d.join(FILE_NAME);
        assert_eq!(load(&p), (LanguageSetting::Auto, LoadStatus::Missing));
        for s in [
            LanguageSetting::Fixed(Lang::PL),
            LanguageSetting::Fixed(Lang::EN),
            LanguageSetting::Auto,
        ] {
            save(&p, s).expect("save");
            assert_eq!(load(&p), (s, LoadStatus::Loaded), "{s:?}");
        }
        assert!(
            !d.join("language.txt.tmp").exists(),
            "no temporary file is left"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_missing_damaged_unsupported_or_unreadable_file_gives_automatic() {
        let d = dir("damaged");
        let p = d.join(FILE_NAME);
        for (text, want) in [
            ("format=1\nlanguage=de\n", "damaged"),
            ("format=1\nlanguage=\n", "damaged"),
            ("format=1\n", "damaged"),
            ("language=pl\n", "damaged"),
            ("format=1\nlanguage=pl\nlanguage=en\n", "damaged"),
            ("format=1\nlanguage=pl\ncolour=red\n", "damaged"),
            ("garbage", "damaged"),
            ("format=x\nlanguage=pl\n", "damaged"),
            ("format=2\nlanguage=pl\n", "unsupported"),
        ] {
            std::fs::write(&p, text).expect("w");
            let (s, st) = load(&p);
            assert_eq!(s, LanguageSetting::Auto, "{text:?}");
            assert_eq!(st.key(), want, "{text:?}");
        }
        std::fs::write(&p, [0xff_u8, 0xfe, 0x00]).expect("w");
        assert_eq!(load(&p).1, LoadStatus::Damaged("not-utf8".into()));
        std::fs::write(&p, vec![b'#'; 5000]).expect("w");
        assert_eq!(load(&p).1, LoadStatus::Damaged("file-too-large".into()));
        std::fs::remove_file(&p).expect("rm");
        std::fs::create_dir_all(p.join("x")).expect("dir in place of the file");
        let (s, st) = load(&p);
        assert_eq!((s, st.key()), (LanguageSetting::Auto, "unreadable"));
        // a byte-order mark and comments are accepted
        let q = d.join("bom.txt");
        std::fs::write(&q, "\u{feff}# MomentForge\nformat=1\nlanguage=pl\n").expect("w");
        assert_eq!(
            load(&q),
            (LanguageSetting::Fixed(Lang::PL), LoadStatus::Loaded)
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
