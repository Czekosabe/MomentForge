//! Shared helpers for the library integration tests: self-cleaning temporary directories inside `target/` and media file writers.
#![allow(dead_code)]

use media_core::synth::{MkvTrack, Mp4Track, mkv, mp4};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A temporary directory created by the test inside cargo's target tmp dir; removed on drop (only that directory).
pub struct TestDir {
    pub path: PathBuf,
    base: PathBuf,
}

/// How many names are tried before the allocation gives up (each attempt uses a fresh nonce; an existing directory is never reused).
const ALLOC_ATTEMPTS: u32 = 64;

/// Creates a NEW directory below `base`, atomically (`create_dir` fails when the name exists, so a directory left behind by an earlier run of a process that had
/// the same id, a half-finished earlier run or a directory that could not be deleted is never mistaken for one made by this test; L-313). `name_for(attempt)`
/// proposes the directory name; an existing name is skipped (bounded retries), any other error is returned. Nothing existing is touched or deleted.
pub fn alloc_new_dir(
    base: &Path,
    mut name_for: impl FnMut(u32) -> String,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(base)?;
    for attempt in 0..ALLOC_ATTEMPTS {
        let path = base.join(name_for(attempt));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("no free test directory name after {ALLOC_ATTEMPTS} attempts"),
    ))
}

impl TestDir {
    pub fn new(name: &str) -> Self {
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = alloc_new_dir(&base, |attempt| {
            format!(
                "{name}-{}-{counter}-{:x}",
                std::process::id(),
                nanos.wrapping_add(u128::from(attempt))
            )
        })
        .expect("create test dir");
        Self { path, base }
    }
    pub fn join(&self, p: &str) -> PathBuf {
        self.path.join(p)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        // only ever delete what this test created, below the cargo tmp dir
        if self.path.starts_with(&self.base) && self.path != self.base {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// Writes a file and sets its modification time `age_secs` into the past (so the scanner does not treat it as "still being written").
pub fn write_aged(path: &Path, bytes: &[u8], age_secs: u64) {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).expect("mkdir");
    }
    std::fs::write(path, bytes).expect("write");
    set_age(path, age_secs);
}

pub fn set_age(path: &Path, age_secs: u64) {
    let f = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open for mtime");
    f.set_modified(SystemTime::now() - Duration::from_secs(age_secs))
        .expect("set mtime");
}

pub fn good_mp4(frames: u32) -> Vec<u8> {
    mp4(
        &[
            Mp4Track::video(1, b"avc1", 1920, 1080, 60, frames),
            Mp4Track::audio(2, 2, 48_000, frames / 60 + 1),
        ],
        frames * 1000 / 60,
        3_800_000_000,
        0,
    )
}

pub fn good_mkv() -> Vec<u8> {
    mkv(
        "matroska",
        &[
            MkvTrack::video(1, 11, "V_MPEG4/ISO/AVC", 1280, 720, 30),
            MkvTrack::audio(2, 22, "A_AAC", 2, 48_000),
        ],
        Some(2000.0),
        None,
        1,
        60,
        33,
    )
}

pub fn good_webm() -> Vec<u8> {
    mkv(
        "webm",
        &[
            MkvTrack::video(1, 5, "V_VP9", 640, 360, 30),
            MkvTrack::audio(2, 6, "A_OPUS", 2, 48_000),
        ],
        Some(1000.0),
        None,
        1,
        30,
        33,
    )
}

/// FNV-1a over name, size, mtime and content of every file below `root` (sorted): a fingerprint of the user's files.
pub fn fingerprint(root: &Path) -> u64 {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(e.path());
            }
        }
    }
    let mut files = Vec::new();
    walk(root, &mut files);
    files.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |b: &[u8]| {
        for x in b {
            h ^= u64::from(*x);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for f in files {
        mix(f.to_string_lossy().as_bytes());
        if let Ok(md) = std::fs::metadata(&f) {
            mix(&md.len().to_le_bytes());
            if let Ok(t) = md.modified().and_then(|t| {
                t.duration_since(SystemTime::UNIX_EPOCH)
                    .map_err(std::io::Error::other)
            }) {
                mix(&t.as_nanos().to_le_bytes());
            }
        }
        if let Ok(b) = std::fs::read(&f) {
            mix(&b);
        }
    }
    h
}

/// Creates a directory junction `link` → `target` (no administrator rights needed). Returns false when it cannot be created.
pub fn make_junction(link: &Path, target: &Path) -> bool {
    std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Removes a junction without touching its target.
pub fn remove_junction(link: &Path) {
    let _ = std::fs::remove_dir(link);
}

/// Creates a database with the schema of VERSION 1 only and fills it with `n` clips (paths `<root>/clip<i>.mp4`, uid `uid<i>`) through plain SQL
/// (the current scanner needs the v2 schema). `favorites` lists clip indexes with a favourite flag; `games` lists (index, game override).
/// Returns the clip paths.
pub fn seed_v1_database(
    db: &Path,
    root: &Path,
    n: usize,
    favorites: &[usize],
    games: &[(usize, &str)],
) -> Vec<String> {
    let lib = library::Library::open_with(db, &[library::db::MIGRATIONS[0]]).expect("v1 database");
    lib.close().expect("close");
    let c = rusqlite::Connection::open(db).expect("raw connection");
    // the folder path exactly as the scanner stores it (canonical, no verbatim prefix) so that a later scan finds these rows
    let root = library::paths::canonical_folder(root).unwrap_or_else(|_| root.to_path_buf());
    let rp = library::paths::strip_verbatim(&root.to_string_lossy());
    c.execute(
        "INSERT INTO folders(id, uid, path, path_key, display_name, added_ms) VALUES(1, 'folder-uid', ?1, ?2, 'Seed', 1000)",
        [&rp, &library::paths::path_key(&rp)],
    )
    .expect("folder");
    let mut paths = Vec::new();
    for i in 0..n {
        let path =
            library::paths::strip_verbatim(&root.join(format!("clip{i}.mp4")).to_string_lossy());
        // when the file exists the record describes it exactly (size, date), as a real v1 scan would have written it
        let (size, modified) = std::fs::metadata(&path).map_or((1000i64, None), |m| {
            (
                i64::try_from(m.len()).unwrap_or(0),
                library::paths::unix_ms(m.modified()),
            )
        });
        c.execute(
            "INSERT INTO clips(id, uid, path, path_key, file_name, name_key, folder_id, size_bytes, modified_ms, sort_date_ms, meta_state,
               first_seen_ms, last_seen_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8, ?9, 1, 1000, 2000)",
            rusqlite::params![
                i as i64 + 1,
                format!("uid{i}"),
                path,
                library::paths::path_key(&path),
                format!("clip{i}.mp4"),
                format!("clip{i}.mp4"),
                size,
                modified,
                10_000 + i as i64
            ],
        )
        .expect("clip");
        c.execute(
            "INSERT INTO clip_folders(folder_id, clip_id) VALUES(1, ?1)",
            [i as i64 + 1],
        )
        .expect("membership");
        paths.push(path);
    }
    for &i in favorites {
        c.execute(
            "INSERT INTO clip_user(clip_id, favorite) VALUES(?1, 1)
             ON CONFLICT(clip_id) DO UPDATE SET favorite = 1",
            [i as i64 + 1],
        )
        .expect("favorite");
    }
    for (i, g) in games {
        c.execute(
            "INSERT INTO clip_user(clip_id, game_override) VALUES(?1, ?2)
             ON CONFLICT(clip_id) DO UPDATE SET game_override = excluded.game_override",
            rusqlite::params![*i as i64 + 1, g],
        )
        .expect("game");
        c.execute(
            "UPDATE clips SET game = ?2, game_source = 'user' WHERE id = ?1",
            rusqlite::params![*i as i64 + 1, g],
        )
        .expect("clip game");
    }
    paths
}

/// Task 038 (L-204, L-228, L-268): optional observability of the timing tests; it changes neither their limits, scenarios, data sizes nor what is measured.
/// When the environment variable `MF_TIMING_LOG` names a file, one TAB-separated line per measured repetition and per setup phase is appended:
/// `wall_start_unix_ms  test  label  index  duration_ms`. Lines are buffered in memory while a variant is measured and written ONCE after its repetitions
/// (no file I/O between two repetitions; `record` only formats a line and pushes it into the buffer, outside the `Instant::now()..elapsed()` section), so the
/// measured sections are unchanged; nothing is written when the variable is unset.
/// The wall-clock start lets an external sampler timeline (CPU, disk, memory, background processes) be correlated with a slow repetition.
pub struct TimingLog {
    path: Option<PathBuf>,
    test: String,
    lines: Vec<String>,
}

/// Task 057H (L-377): names THIS process to the sampler, once and before anything is measured: one line `unix_ms<TAB>process id` in `<log>.proc`, next to the
/// repetition log of the same run. The sampler reads the counters of exactly this process instead of guessing one by name; an error here is ignored.
fn mark_process(log: &std::path::Path) {
    use std::io::Write;
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut file = log.as_os_str().to_owned();
        file.push(".proc");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
        {
            let line = format!("{}\t{}\n", TimingLog::wall_ms(), std::process::id());
            let _ = f.write_all(line.as_bytes());
        }
    });
}

impl TimingLog {
    pub fn new(test: &str) -> Self {
        let path = std::env::var_os("MF_TIMING_LOG").map(PathBuf::from);
        if let Some(p) = &path {
            mark_process(p);
        }
        Self {
            path,
            test: test.to_string(),
            lines: Vec::new(),
        }
    }

    /// Unix milliseconds now (read BEFORE `Instant::now()` of a measured section, so it is outside it).
    pub fn wall_ms() -> i64 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
    }

    pub fn record(&mut self, label: &str, index: usize, wall_start_ms: i64, ms: f64) {
        if self.path.is_some() {
            self.lines.push(format!(
                "{wall_start_ms}\t{}\t{label}\t{index}\t{ms:.3}",
                self.test
            ));
        }
    }

    /// Appends the buffered lines (best effort: a failure to write never changes a test result).
    pub fn flush(&mut self) {
        use std::io::Write;
        let Some(p) = &self.path else { return };
        if self.lines.is_empty() {
            return;
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
        {
            let _ = f.write_all((self.lines.join("\n") + "\n").as_bytes());
        }
        self.lines.clear();
    }
}
