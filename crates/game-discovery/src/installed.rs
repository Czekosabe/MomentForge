//! Local discovery of installed games (REQ-GDI-01…06): independent launcher adapters over an injectable file system.
//!
//! * **Local manifests only.** No login, no launcher process contacted, no network, no disk-wide search, no elevation. An adapter reads a handful of
//!   small files at known locations, in bounded size, and is cheap enough to run on demand (measured; there is no background scan).
//! * **Verified or reported as unsupported.** An adapter is declared `Verified` only after its format was checked on a real installation (see
//!   `docs/phases/GAME_DISCOVERY.md`); every other launcher of REQ-GDI-04 is reported as `Unsupported` with the reason — never silently skipped.
//! * **Locations are verified.** An entry whose install directory does not exist on disk is stale and is dropped (counted in the report).
//! * Steam: `libraryfolders.vdf` → library folders → `appmanifest_*.acf` (`name`, `installdir`) → `<library>\steamapps\common\<installdir>`.
//!   Epic: `<ProgramData>\Epic\EpicGamesLauncher\Data\Manifests\*.item` (JSON: `DisplayName`, `InstallLocation`, `LaunchExecutable`).

use crate::json::{self, Json};
use crate::paths;
use std::io;
use std::path::{Path, PathBuf};

pub const MAX_MANIFEST_BYTES: u64 = 1 << 20;
pub const MAX_LIBRARIES: usize = 64;
pub const MAX_MANIFESTS_PER_DIR: usize = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledGame {
    pub store: &'static str,
    pub id: String,
    pub name: String,
    /// Normalised install directory (exists on disk when the entry was created).
    pub install_dir: String,
    /// Normalised launch executable when the store records it (Epic); `None` otherwise (Steam: everything under the directory).
    pub exe_path: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct InstalledIndex {
    games: Vec<InstalledGame>,
}

impl InstalledIndex {
    pub fn new(games: Vec<InstalledGame>) -> Self {
        Self { games }
    }
    pub fn games(&self) -> &[InstalledGame] {
        &self.games
    }
    pub fn len(&self) -> usize {
        self.games.len()
    }
    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }
    /// The installed game that owns this (normalised) image path: an exact launch-exe match first, then the longest install directory.
    pub fn find(&self, image_path: &str) -> Option<&InstalledGame> {
        if let Some(g) = self
            .games
            .iter()
            .find(|g| g.exe_path.as_deref() == Some(image_path))
        {
            return Some(g);
        }
        self.games
            .iter()
            .filter(|g| paths::is_under(image_path, &g.install_dir))
            .max_by_key(|g| g.install_dir.len())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterStatus {
    /// Format checked on a real installation; `games` found (after dropping stale entries and tools).
    Verified {
        games: usize,
    },
    NotInstalled,
    /// Not implemented / format not verified (REQ-GDI-04: compatibility is declared only after verification).
    Unsupported {
        reason: &'static str,
    },
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct AdapterReport {
    pub store: &'static str,
    pub status: AdapterStatus,
    pub stale_dropped: usize,
    pub tools_skipped: usize,
    pub unreadable: usize,
}

impl AdapterReport {
    fn new(store: &'static str, status: AdapterStatus) -> Self {
        Self {
            store,
            status,
            stale_dropped: 0,
            tools_skipped: 0,
            unreadable: 0,
        }
    }
}

/// The few file-system operations adapters need; tests inject a fake.
pub trait Fs {
    fn read_text(&self, path: &Path, max_bytes: u64) -> io::Result<String>;
    fn is_dir(&self, path: &Path) -> bool;
    /// File names (not paths) in `dir`, at most `max` entries, sorted.
    fn list(&self, dir: &Path, max: usize) -> io::Result<Vec<String>>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RealFs;

impl Fs for RealFs {
    fn read_text(&self, path: &Path, max_bytes: u64) -> io::Result<String> {
        let md = std::fs::metadata(path)?;
        if md.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "file larger than the limit",
            ));
        }
        std::fs::read_to_string(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }
    fn list(&self, dir: &Path, max: usize) -> io::Result<Vec<String>> {
        let mut v: Vec<String> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .take(max)
            .collect();
        v.sort();
        Ok(v)
    }
}

/// Where to look. Built from the environment by [`crate::win::discovery_env`]; tests build it by hand.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryEnv {
    /// Candidate Steam installation roots (the first that has a `steamapps` folder wins; extra libraries come from `libraryfolders.vdf`).
    pub steam_roots: Vec<PathBuf>,
    /// `<ProgramData>\Epic\EpicGamesLauncher\Data\Manifests`.
    pub epic_manifests: Option<PathBuf>,
}

/// Launchers of REQ-GDI-04 without a verified adapter. Reported, not hidden.
pub const UNSUPPORTED: &[&str] = &[
    "gog galaxy",
    "ea app",
    "ubisoft connect",
    "battle.net",
    "xbox / microsoft store",
    "riot client",
    "rockstar games launcher",
    "amazon games",
    "minecraft launcher",
    "prism launcher",
    "modrinth app",
    "curseforge",
];

pub fn discover(fs: &dyn Fs, env: &DiscoveryEnv) -> (InstalledIndex, Vec<AdapterReport>) {
    let mut games = Vec::new();
    let mut reports = Vec::new();
    let (g, r) = steam(fs, env);
    games.extend(g);
    reports.push(r);
    let (g, r) = epic(fs, env);
    games.extend(g);
    reports.push(r);
    for s in UNSUPPORTED {
        reports.push(AdapterReport::new(
            s,
            AdapterStatus::Unsupported { reason: "format not verified on a real installation (REQ-GDI-04); add the game by hand with a rule" },
        ));
    }
    (InstalledIndex::new(games), reports)
}

// ---- Steam --------------------------------------------------------------------------------------------------------------------------

/// Valve text KeyValues (`"key" "value"` and `"key" { … }`), enough for `libraryfolders.vdf` and `appmanifest_*.acf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Vdf {
    Str(String),
    Obj(Vec<(String, Vdf)>),
}

impl Vdf {
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Obj(v) => v
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            Vdf::Str(_) => None,
        }
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Vdf::Str(s) => Some(s),
            Vdf::Obj(_) => None,
        }
    }
    pub fn entries(&self) -> &[(String, Vdf)] {
        match self {
            Vdf::Obj(v) => v,
            Vdf::Str(_) => &[],
        }
    }
}

pub fn parse_vdf(text: &str) -> Result<Vdf, String> {
    let b = text.strip_prefix('\u{feff}').unwrap_or(text).as_bytes();
    let mut i = 0usize;
    let v = vdf_object(b, &mut i, 0, true)?;
    Ok(Vdf::Obj(v))
}

fn vdf_ws(b: &[u8], i: &mut usize) {
    loop {
        while *i < b.len() && b[*i].is_ascii_whitespace() {
            *i += 1;
        }
        if b[*i..].starts_with(b"//") {
            while *i < b.len() && b[*i] != b'\n' {
                *i += 1;
            }
        } else {
            return;
        }
    }
}

fn vdf_string(b: &[u8], i: &mut usize) -> Result<String, String> {
    if b.get(*i) != Some(&b'"') {
        return Err(format!("expected '\"' at byte {}", *i));
    }
    *i += 1;
    let mut out = Vec::new();
    loop {
        let c = *b.get(*i).ok_or("unterminated string")?;
        *i += 1;
        match c {
            b'"' => return String::from_utf8(out).map_err(|_| "invalid UTF-8".to_string()),
            b'\\' => {
                let e = *b.get(*i).ok_or("dangling backslash")?;
                *i += 1;
                out.push(match e {
                    b'n' => b'\n',
                    b't' => b'\t',
                    other => other, // `\\` and `\"` are the other documented escapes
                });
            }
            c => out.push(c),
        }
    }
}

fn vdf_object(
    b: &[u8],
    i: &mut usize,
    depth: usize,
    top: bool,
) -> Result<Vec<(String, Vdf)>, String> {
    if depth > 16 {
        return Err("nesting too deep".into());
    }
    let mut out = Vec::new();
    loop {
        vdf_ws(b, i);
        match b.get(*i) {
            None if top => return Ok(out),
            None => return Err("unexpected end (missing '}')".into()),
            Some(b'}') if !top => {
                *i += 1;
                return Ok(out);
            }
            Some(b'}') => return Err(format!("unexpected '}}' at byte {}", *i)),
            _ => {}
        }
        let k = vdf_string(b, i)?;
        vdf_ws(b, i);
        match b.get(*i) {
            Some(b'{') => {
                *i += 1;
                let o = vdf_object(b, i, depth + 1, false)?;
                out.push((k, Vdf::Obj(o)));
            }
            Some(b'"') => {
                let v = vdf_string(b, i)?;
                out.push((k, Vdf::Str(v)));
            }
            _ => return Err(format!("expected value for '{k}' at byte {}", *i)),
        }
    }
}

fn is_steam_tool(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("redistributable")
        || n.starts_with("steamworks common")
        || n.starts_with("proton ")
        || n.starts_with("steam linux runtime")
        || n == "steam controller configs"
}

fn steam(fs: &dyn Fs, env: &DiscoveryEnv) -> (Vec<InstalledGame>, AdapterReport) {
    let mut rep = AdapterReport::new("steam", AdapterStatus::NotInstalled);
    let root = env
        .steam_roots
        .iter()
        .find(|r| fs.is_dir(&r.join("steamapps")));
    let Some(root) = root else {
        return (Vec::new(), rep);
    };
    let lf = root.join("steamapps").join("libraryfolders.vdf");
    let mut libs: Vec<PathBuf> = vec![root.clone()];
    match fs
        .read_text(&lf, MAX_MANIFEST_BYTES)
        .map_err(|e| e.to_string())
        .and_then(|t| parse_vdf(&t))
    {
        Ok(v) => {
            if let Some(folders) = v.get("libraryfolders") {
                for (k, entry) in folders.entries() {
                    if k.chars().all(|c| c.is_ascii_digit())
                        && let Some(p) = entry.str("path")
                        && !libs
                            .iter()
                            .any(|l| paths::normalize(&l.to_string_lossy()) == paths::normalize(p))
                        && libs.len() < MAX_LIBRARIES
                    {
                        libs.push(PathBuf::from(p));
                    }
                }
            }
        }
        Err(e) => {
            // the Steam root itself is still scanned; the failure is reported
            rep.status = AdapterStatus::Failed(format!("libraryfolders.vdf: {e}"));
            rep.unreadable += 1;
        }
    }
    let failed_lf = matches!(rep.status, AdapterStatus::Failed(_));
    let mut games = Vec::new();
    for lib in &libs {
        let apps = lib.join("steamapps");
        if !fs.is_dir(&apps) {
            rep.stale_dropped += 1; // a library folder that is gone (disk removed)
            continue;
        }
        let Ok(files) = fs.list(&apps, MAX_MANIFESTS_PER_DIR) else {
            rep.unreadable += 1;
            continue;
        };
        for f in files
            .iter()
            .filter(|f| f.starts_with("appmanifest_") && f.ends_with(".acf"))
        {
            let parsed = fs
                .read_text(&apps.join(f), MAX_MANIFEST_BYTES)
                .map_err(|e| e.to_string())
                .and_then(|t| parse_vdf(&t));
            let Ok(v) = parsed else {
                rep.unreadable += 1;
                continue;
            };
            let Some(st) = v.get("AppState") else {
                rep.unreadable += 1;
                continue;
            };
            let (Some(id), Some(name), Some(dir)) =
                (st.str("appid"), st.str("name"), st.str("installdir"))
            else {
                rep.unreadable += 1;
                continue;
            };
            if is_steam_tool(name) {
                rep.tools_skipped += 1;
                continue;
            }
            // `installdir` is a single folder name below `common`; refuse anything that could escape it
            if dir.contains(['\\', '/', ':']) || dir.ends_with(['.', ' ']) || dir.is_empty() {
                rep.unreadable += 1;
                continue;
            }
            let full = apps.join("common").join(dir);
            if !fs.is_dir(&full) {
                rep.stale_dropped += 1;
                continue;
            }
            games.push(InstalledGame {
                store: "steam",
                id: id.to_string(),
                name: name.to_string(),
                install_dir: paths::normalize(&full.to_string_lossy()),
                exe_path: None,
            });
        }
    }
    if !failed_lf {
        rep.status = AdapterStatus::Verified { games: games.len() };
    }
    (games, rep)
}

// ---- Epic ---------------------------------------------------------------------------------------------------------------------------

fn epic(fs: &dyn Fs, env: &DiscoveryEnv) -> (Vec<InstalledGame>, AdapterReport) {
    let mut rep = AdapterReport::new("epic games", AdapterStatus::NotInstalled);
    let Some(dir) = env.epic_manifests.as_ref().filter(|d| fs.is_dir(d)) else {
        return (Vec::new(), rep);
    };
    let Ok(files) = fs.list(dir, MAX_MANIFESTS_PER_DIR) else {
        rep.status = AdapterStatus::Failed("manifest folder unreadable".into());
        return (Vec::new(), rep);
    };
    let mut games = Vec::new();
    for f in files.iter().filter(|f| f.to_lowercase().ends_with(".item")) {
        let parsed = fs
            .read_text(&dir.join(f), MAX_MANIFEST_BYTES)
            .map_err(|e| e.to_string())
            .and_then(|t| json::parse(&t));
        let Ok(j) = parsed else {
            rep.unreadable += 1;
            continue;
        };
        let (Some(name), Some(loc)) = (
            j.get("DisplayName").and_then(Json::as_str),
            j.get("InstallLocation").and_then(Json::as_str),
        ) else {
            rep.unreadable += 1;
            continue;
        };
        if j.get("bIsIncompleteInstall").and_then(Json::as_bool) == Some(true) {
            rep.stale_dropped += 1;
            continue;
        }
        // only entries that say they are games (the launcher's own components and engine tools are listed here too)
        if let Some(cats) = j.get("AppCategories").and_then(Json::as_array)
            && !cats.iter().any(|c| c.as_str() == Some("games"))
        {
            rep.tools_skipped += 1;
            continue;
        }
        // a drive root or a top-level folder ("C:\", "C:\Program Files") would make every executable below it "installed"
        if paths::normalize(loc)
            .split('\\')
            .filter(|c| !c.is_empty())
            .count()
            < 2
        {
            rep.unreadable += 1;
            continue;
        }
        if !fs.is_dir(Path::new(loc)) {
            rep.stale_dropped += 1;
            continue;
        }
        let exe = j
            .get("LaunchExecutable")
            .and_then(Json::as_str)
            .filter(|e| !e.is_empty())
            .map(|e| paths::normalize(&format!("{loc}\\{e}")));
        let id = j
            .get("AppName")
            .and_then(Json::as_str)
            .unwrap_or(f)
            .to_string();
        games.push(InstalledGame {
            store: "epic games",
            id,
            name: name.to_string(),
            install_dir: paths::normalize(loc),
            exe_path: exe,
        });
    }
    rep.status = AdapterStatus::Verified { games: games.len() };
    (games, rep)
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)] // test fixtures build FakeFs step by step
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct FakeFs {
        files: BTreeMap<String, String>,
        dirs: Vec<String>,
    }
    impl FakeFs {
        fn key(p: &Path) -> String {
            paths::normalize(&p.to_string_lossy())
        }
    }
    impl Fs for FakeFs {
        fn read_text(&self, path: &Path, max: u64) -> io::Result<String> {
            let t = self
                .files
                .get(&Self::key(path))
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "nf"))?;
            if t.len() as u64 > max {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "big"));
            }
            Ok(t.clone())
        }
        fn is_dir(&self, path: &Path) -> bool {
            let k = Self::key(path);
            self.dirs.iter().any(|d| paths::normalize(d) == k)
        }
        fn list(&self, dir: &Path, max: usize) -> io::Result<Vec<String>> {
            let k = Self::key(dir);
            let pre = format!("{k}\\");
            Ok(self
                .files
                .keys()
                .filter_map(|f| f.strip_prefix(&pre))
                .filter(|r| !r.contains('\\'))
                .map(String::from)
                .take(max)
                .collect())
        }
    }

    const LIBS: &str = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Steam\"\n\t\t\"apps\" { \"1\" \"2\" }\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n\t\"2\"\n\t{\n\t\t\"path\"\t\t\"E:\\\\Gone\"\n\t}\n}\n";

    fn acf(id: &str, name: &str, dir: &str) -> String {
        format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{dir}\"\n\t\"StateFlags\"\t\t\"4\"\n}}\n"
        )
    }

    fn steam_env() -> DiscoveryEnv {
        DiscoveryEnv {
            steam_roots: vec![PathBuf::from("C:\\Missing"), PathBuf::from("C:\\Steam")],
            epic_manifests: None,
        }
    }

    #[test]
    fn steam_multi_library_stale_tools_and_traversal() {
        let mut fs = FakeFs::default();
        fs.dirs = vec![
            "C:\\Steam\\steamapps".into(),
            "C:\\Steam\\steamapps\\common\\Alpha".into(),
            "D:\\SteamLibrary\\steamapps".into(),
            "D:\\SteamLibrary\\steamapps\\common\\Beta Game".into(),
        ];
        fs.files.insert(
            "c:\\steam\\steamapps\\libraryfolders.vdf".into(),
            LIBS.into(),
        );
        fs.files.insert(
            "c:\\steam\\steamapps\\appmanifest_1.acf".into(),
            acf("1", "Alpha", "Alpha"),
        );
        fs.files.insert(
            "c:\\steam\\steamapps\\appmanifest_2.acf".into(),
            acf(
                "2",
                "Steamworks Common Redistributables",
                "Steamworks Shared",
            ),
        );
        fs.files.insert(
            "c:\\steam\\steamapps\\appmanifest_3.acf".into(),
            acf("3", "Removed", "Removed"),
        ); // folder gone → stale
        fs.files.insert(
            "c:\\steam\\steamapps\\appmanifest_4.acf".into(),
            acf("4", "Evil", "..\\\\..\\\\Windows"),
        ); // traversal (VDF-escaped backslashes, as Steam writes them)
        fs.files.insert(
            "c:\\steam\\steamapps\\appmanifest_5.acf".into(),
            "not vdf {".into(),
        );
        fs.files.insert(
            "d:\\steamlibrary\\steamapps\\appmanifest_9.acf".into(),
            acf("9", "Beta Game", "Beta Game"),
        );
        let (idx, reps) = discover(&fs, &steam_env());
        let steam = &reps[0];
        assert_eq!(steam.status, AdapterStatus::Verified { games: 2 });
        assert_eq!(
            (steam.stale_dropped, steam.tools_skipped, steam.unreadable),
            (2, 1, 2),
            "gone library + removed game / redistributable / traversal and garbage: {steam:?}"
        );
        let names: Vec<&str> = idx.games().iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "Beta Game"]);
        assert_eq!(
            idx.find("c:\\steam\\steamapps\\common\\alpha\\bin\\a.exe")
                .map(|g| g.name.as_str()),
            Some("Alpha")
        );
        assert!(
            idx.find("c:\\steam\\steamapps\\common\\alphabet\\a.exe")
                .is_none(),
            "directory boundary"
        );
        assert!(
            reps.iter().any(|r| r.store == "gog galaxy"
                && matches!(r.status, AdapterStatus::Unsupported { .. })),
            "unsupported launchers are reported"
        );
        assert!(matches!(
            reps.iter()
                .find(|r| r.store == "epic games")
                .map(|r| &r.status),
            Some(AdapterStatus::NotInstalled)
        ));
    }

    #[test]
    fn steam_without_installation_is_not_installed_and_broken_library_file_is_failed() {
        let fs = FakeFs::default();
        let (_, reps) = discover(&fs, &steam_env());
        assert_eq!(reps[0].status, AdapterStatus::NotInstalled);
        let mut fs = FakeFs::default();
        fs.dirs = vec![
            "C:\\Steam\\steamapps".into(),
            "C:\\Steam\\steamapps\\common\\Alpha".into(),
        ];
        fs.files.insert(
            "c:\\steam\\steamapps\\libraryfolders.vdf".into(),
            "\"libraryfolders\" {".into(),
        );
        fs.files.insert(
            "c:\\steam\\steamapps\\appmanifest_1.acf".into(),
            acf("1", "Alpha", "Alpha"),
        );
        let (idx, reps) = discover(&fs, &steam_env());
        assert!(
            matches!(reps[0].status, AdapterStatus::Failed(_)),
            "{:?}",
            reps[0].status
        );
        assert_eq!(
            idx.len(),
            1,
            "the root library is still read; the failure is reported, not hidden"
        );
    }

    #[test]
    fn epic_manifests() {
        let mut fs = FakeFs::default();
        fs.dirs = vec![
            "C:\\PD\\Manifests".into(),
            "D:\\Epic\\Fortress".into(),
            "C:\\Program Files\\Epic Games\\Launcher".into(),
        ];
        fs.files.insert(
            "c:\\pd\\manifests\\a.item".into(),
            "{\"DisplayName\":\"Fortress\",\"AppName\":\"Fort1\",\"InstallLocation\":\"D:\\\\Epic\\\\Fortress\",\"LaunchExecutable\":\"Bin/Fortress.exe\",\"AppCategories\":[\"public\",\"games\",\"applications\"],\"bIsIncompleteInstall\":false}"
                .into(),
        );
        fs.files.insert(
            "c:\\pd\\manifests\\b.item".into(),
            "{\"DisplayName\":\"Launcher\",\"InstallLocation\":\"C:\\\\Program Files\\\\Epic Games\\\\Launcher\",\"AppCategories\":[\"public\",\"applications\"]}".into(),
        );
        fs.files.insert("c:\\pd\\manifests\\c.item".into(), "{\"DisplayName\":\"Gone\",\"InstallLocation\":\"D:\\\\Nope\",\"AppCategories\":[\"games\"]}".into());
        fs.files.insert(
            "c:\\pd\\manifests\\d.item".into(),
            "{\"DisplayName\":\"Half\",\"InstallLocation\":\"D:\\\\Epic\\\\Fortress\",\"AppCategories\":[\"games\"],\"bIsIncompleteInstall\":true}".into(),
        );
        fs.files
            .insert("c:\\pd\\manifests\\e.item".into(), "{broken".into());
        fs.files
            .insert("c:\\pd\\manifests\\readme.txt".into(), "x".into());
        let (idx, reps) = discover(
            &fs,
            &DiscoveryEnv {
                steam_roots: vec![],
                epic_manifests: Some(PathBuf::from("C:\\PD\\Manifests")),
            },
        );
        let r = reps.iter().find(|r| r.store == "epic games").expect("epic");
        assert_eq!(r.status, AdapterStatus::Verified { games: 1 });
        assert_eq!((r.stale_dropped, r.tools_skipped, r.unreadable), (2, 1, 1));
        let g = &idx.games()[0];
        assert_eq!(
            g.exe_path.as_deref(),
            Some("d:\\epic\\fortress\\bin\\fortress.exe")
        );
        assert_eq!(
            idx.find("d:\\epic\\fortress\\bin\\fortress.exe")
                .map(|g| g.id.as_str()),
            Some("Fort1")
        );
    }

    #[test]
    fn vdf_comments_escapes_and_errors() {
        let v =
            parse_vdf("// c\n\"a\" { \"b\" \"x\\\\y\\\"z\" } // tail\n\"c\" \"d\"").expect("ok");
        assert_eq!(v.get("a").and_then(|a| a.str("b")), Some("x\\y\"z"));
        assert_eq!(v.str("C"), Some("d"), "keys are case-insensitive");
        let deep = format!("{}{}", "\"k\" {".repeat(40), "}".repeat(40));
        for bad in ["\"a\" {", "}", "\"a\"", "\"a\" \"b", deep.as_str()] {
            assert!(parse_vdf(bad).is_err(), "{bad:.20}");
        }
    }
}
