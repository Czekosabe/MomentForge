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

impl TestDir {
    pub fn new(name: &str) -> Self {
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let path = base.join(format!(
            "{name}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("create test dir");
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
