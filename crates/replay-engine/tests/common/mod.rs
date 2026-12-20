#![allow(dead_code)]
use replay_engine::{EncoderKind, EngineConfig};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

pub fn ffmpeg_dir() -> PathBuf {
    repo_root()
        .join("tools")
        .join("ffmpeg-lgpl")
        .join("n8.1")
        .join("ffmpeg-n8.1-latest-win64-lgpl-shared-8.1")
        .join("bin")
}

/// A fresh working folder under the git-ignored `perf-results/<task>/it` (the task of `MF_REPLAY_IT_TASK`, default `task051`) (never inside a library root).
pub fn work_dir(tag: &str) -> PathBuf {
    let d = repo_root()
        .join("perf-results")
        .join(std::env::var("MF_REPLAY_IT_TASK").unwrap_or_else(|_| "task051".into()))
        .join("it")
        .join(format!("{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("work dir");
    std::fs::canonicalize(&d).expect("canonical work dir")
}

pub fn config(root: &Path, library: &Path, call_log: &Path) -> EngineConfig {
    let bin = ffmpeg_dir();
    EngineConfig {
        ffmpeg: bin.join("ffmpeg.exe"),
        ffprobe: bin.join("ffprobe.exe"),
        root: root.to_path_buf(),
        library_roots: vec![library.to_path_buf()],
        width: 1920,
        height: 1080,
        fps: 60,
        tracks: vec!["game".into(), "messenger".into(), "microphone".into()],
        video_kbps: 20_000,
        encoder: EncoderKind::Nvenc,
        fragment_seconds: 1,
        history: Duration::from_secs(60),
        max_bytes: 400 * 1024 * 1024,
        max_segments: 200,
        max_saves: 4,
        tail_wait: Duration::from_secs(6),
        export_budget_bytes: 2 * 1024 * 1024 * 1024,
        call_log: Some(call_log.to_path_buf()),
        keep_buffer: false,
        verify_encoder: true,
        strategy: replay_engine::ExportStrategy::WholeFragments,
    }
}
