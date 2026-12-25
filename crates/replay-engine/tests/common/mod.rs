#![allow(dead_code)]
pub mod judge;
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

/// Task folder name used when `MF_REPLAY_IT_TASK` is unset. It is the CURRENT task: a default that points at an earlier task would mix
/// new evidence into a finished task's folder.
pub const DEFAULT_TASK: &str = "task052";

/// Rejects names that could leave the evidence area (separators, `..`, drive letters, empty or oversized names).
pub fn safe_component(name: &str) -> Result<&str, String> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name != "."
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if ok {
        Ok(name)
    } else {
        Err(format!("bad evidence path component: {name:?}"))
    }
}

/// A fresh, atomically created working folder `<base>/<tag>-<pid>-<unix_ms>-<n>`. An existing folder is NEVER reused, emptied or deleted:
/// `create_dir` fails when the name exists (a reused process id, a rerun, another test), and the next name is tried. Earlier evidence is therefore
/// never lost, and every run keeps its own logs. The result is canonical and verified to lie under `base`.
pub fn fresh_dir_in(base: &Path, tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tag = safe_component(tag).unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(base).expect("evidence base");
    let base = std::fs::canonicalize(base).expect("canonical evidence base");
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    for _ in 0..1000 {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let d = base.join(format!("{tag}-{}-{ms}-{n}", std::process::id()));
        match std::fs::create_dir(&d) {
            Ok(()) => {
                let c = std::fs::canonicalize(&d).expect("canonical work dir");
                assert!(
                    c.starts_with(&base),
                    "work dir escaped the evidence area: {c:?}"
                );
                return c;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("work dir: {e}"),
        }
    }
    panic!("work dir: no free name under the evidence area");
}

/// A fresh working folder under the git-ignored `perf-results/<task>/it` (the task of `MF_REPLAY_IT_TASK`, default [`DEFAULT_TASK`]; never inside a
/// library root). Never deletes anything.
pub fn work_dir(tag: &str) -> PathBuf {
    let task = std::env::var("MF_REPLAY_IT_TASK").unwrap_or_else(|_| DEFAULT_TASK.into());
    let task = safe_component(&task)
        .unwrap_or_else(|e| panic!("{e}"))
        .to_string();
    fresh_dir_in(&repo_root().join("perf-results").join(task).join("it"), tag)
}

pub fn config(root: &Path, library: &Path, call_log: &Path) -> EngineConfig {
    let bin = ffmpeg_dir();
    // every FFmpeg / ffprobe launch of a test goes through the counting gate when the task has a launch limit (never the application's own business)
    let task = std::env::var("MF_REPLAY_IT_TASK").unwrap_or_else(|_| DEFAULT_TASK.into());
    let (ffmpeg, ffprobe) = match launch_limit(&task) {
        Some(limit) if std::env::var("MF_CALL_GATE_OFF").is_err() => {
            let gate_dir = call_log.parent().unwrap_or(root).join("gate");
            let label = call_log
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            install_gate(&gate_dir, &call_registry(&task), limit, &bin, &label)
        }
        _ => (bin.join("ffmpeg.exe"), bin.join("ffprobe.exe")),
    };
    EngineConfig {
        ffmpeg,
        ffprobe,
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

/// Number of FFmpeg + ffprobe launches allowed for the task: `MF_CALL_LIMIT`, else `launch_limit` of `perf-results/<task>/budget/limits.json`.
pub fn launch_limit(task: &str) -> Option<u32> {
    if let Ok(v) = std::env::var("MF_CALL_LIMIT") {
        return v.trim().parse().ok();
    }
    let t = std::fs::read_to_string(
        repo_root()
            .join("perf-results")
            .join(task)
            .join("budget")
            .join("limits.json"),
    )
    .ok()?;
    let i = t.find("\"launch_limit\"")?;
    let rest = &t[i + "\"launch_limit\"".len()..];
    let digits: String = rest
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// Where the launch registry of the task lives (shared by every test process of the task): `MF_CALL_REGISTRY`, else `perf-results/<task>/calls`.
pub fn call_registry(task: &str) -> PathBuf {
    match std::env::var("MF_CALL_REGISTRY") {
        Ok(p) => PathBuf::from(p),
        Err(_) => repo_root().join("perf-results").join(task).join("calls"),
    }
}

/// The built `call_gate` example (the counting gate): `MF_CALL_GATE_EXE`, else `examples/call_gate.exe` of the target folder of this build.
pub fn call_gate_exe() -> PathBuf {
    if let Ok(p) = std::env::var("MF_CALL_GATE_EXE") {
        return PathBuf::from(p);
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        for a in exe.ancestors().skip(1) {
            candidates.push(a.join("examples").join("call_gate.exe"));
        }
    }
    for profile in ["release", "debug"] {
        candidates.push(
            repo_root()
                .join("target")
                .join(profile)
                .join("examples")
                .join("call_gate.exe"),
        );
    }
    let found = candidates.into_iter().find(|p| p.is_file());
    found.unwrap_or_else(|| {
        panic!("build the gate first: cargo build --release -p replay-engine --example call_gate")
    })
}
/// Installs a gate in `dir` (copies of the gate named `ffmpeg.exe` / `ffprobe.exe` + `gate.cfg`) and returns (ffmpeg, ffprobe) of the gate.
pub fn install_gate(
    dir: &Path,
    registry: &Path,
    limit: u32,
    real_dir: &Path,
    label: &str,
) -> (PathBuf, PathBuf) {
    std::fs::create_dir_all(dir).expect("gate dir");
    let gate = call_gate_exe();
    for n in ["ffmpeg.exe", "ffprobe.exe"] {
        std::fs::copy(&gate, dir.join(n)).expect("copy gate");
    }
    let cfg = format!(
        "registry={}\nlimit={limit}\nreal_dir={}\nlabel={label}\n",
        registry.display(),
        real_dir.display()
    );
    std::fs::write(dir.join("gate.cfg"), cfg).expect("gate.cfg");
    (dir.join("ffmpeg.exe"), dir.join("ffprobe.exe"))
}

/// Number of launches already reserved in a registry (every `call-*.rec`).
pub fn launches_used(registry: &Path) -> usize {
    std::fs::read_dir(registry)
        .map(|d| {
            d.filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().starts_with("call-"))
                .count()
        })
        .unwrap_or(0)
}
