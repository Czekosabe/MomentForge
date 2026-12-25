//! Evidence folders of the tests of this crate (Task 053): a folder is created ATOMICALLY under the CURRENT task's area and is never reused, emptied or
//! deleted. A reused process id, a rerun or a parallel test therefore never touches an earlier run's files. (At commit 46 these tests used
//! `<name>-<pid>` under an earlier task and `remove_dir_all`.)

use std::path::{Path, PathBuf};

/// The task whose area new evidence goes to by default.
pub const TASK: &str = "task056";

/// The task of this run: `MF_APP_IT_TASK` (the driver scripts of another task set it), else [`TASK`].
pub fn task() -> String {
    std::env::var("MF_APP_IT_TASK")
        .ok()
        .filter(|v| {
            v.starts_with("task") && v.len() <= 12 && v.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| TASK.to_string())
}

fn safe(tag: &str) -> &str {
    assert!(
        !tag.is_empty()
            && tag.len() <= 64
            && !tag.contains("..")
            && tag
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')),
        "bad evidence tag {tag:?}"
    );
    tag
}

/// `<repo>/perf-results/<TASK>/it/<tag>-<pid>-<unix ms>-<n>`, canonical, created by `create_dir` (it fails when the name exists, then the next is tried).
pub fn fresh_dir(tag: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("perf-results")
        .join(task())
        .join("it");
    std::fs::create_dir_all(&base).expect("evidence base");
    let base = std::fs::canonicalize(&base).expect("canonical base");
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    for n in 0..10_000u32 {
        let dir = base.join(format!("{}-{}-{ms}-{n}", safe(tag), std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                let c = std::fs::canonicalize(&dir).expect("canonical");
                assert!(c.starts_with(&base), "the folder left the evidence area");
                return c;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("evidence folder: {e}"),
        }
    }
    panic!("no free evidence folder name");
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// The launch limit of the task (`MF_CALL_LIMIT`, else `launch_limit` of `perf-results/<task>/budget/limits.json`); `None` when the task has none.
fn launch_limit(task: &str) -> Option<u32> {
    if let Ok(v) = std::env::var("MF_CALL_LIMIT") {
        return v.trim().parse().ok();
    }
    let t = std::fs::read_to_string(
        repo()
            .join("perf-results")
            .join(task)
            .join("budget")
            .join("limits.json"),
    )
    .ok()?;
    let i = t.find("\"launch_limit\"")?;
    let digits: String = t[i + "\"launch_limit\"".len()..]
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// FFmpeg and ffprobe for a test that launches them: the COUNTING GATE of the task (a copy of the `call_gate` example named `ffmpeg.exe` / `ffprobe.exe` that
/// reserves one launch slot atomically, refuses when the limit is used up and otherwise starts the real program), so that every child, control read, failed
/// attempt and repeat is counted. The gate is a tool of the tests: the application never contains it. Without a limit the real programs are returned.
pub fn gated_bins(task: &str, real_dir: &Path) -> (PathBuf, PathBuf) {
    let real = (real_dir.join("ffmpeg.exe"), real_dir.join("ffprobe.exe"));
    let Some(limit) = launch_limit(task) else {
        return real;
    };
    if std::env::var_os("MF_CALL_GATE_OFF").is_some() {
        return real;
    }
    let gate = std::env::var_os("MF_CALL_GATE_EXE")
        .map(PathBuf::from)
        .or_else(|| {
            ["release", "debug"]
                .iter()
                .map(|p| {
                    repo()
                        .join("target")
                        .join(p)
                        .join("examples")
                        .join("call_gate.exe")
                })
                .find(|p| p.is_file())
        });
    let gate = gate
        .expect("build the gate first: cargo build --release -p replay-engine --example call_gate");
    let dir = fresh_dir("gate");
    for n in ["ffmpeg.exe", "ffprobe.exe"] {
        std::fs::copy(&gate, dir.join(n)).expect("copy the gate");
    }
    let registry = std::env::var_os("MF_CALL_REGISTRY")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo().join("perf-results").join(task).join("calls"));
    let cfg = format!(
        "registry={}\nlimit={limit}\nreal_dir={}\nlabel=library-app\n",
        registry.display(),
        real_dir.display()
    );
    std::fs::write(dir.join("gate.cfg"), cfg).expect("gate.cfg");
    (dir.join("ffmpeg.exe"), dir.join("ffprobe.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_folders_of_one_tag_are_distinct_and_the_first_is_never_touched() {
        let a = fresh_dir("evidence-self-test");
        std::fs::write(a.join("keep.txt"), b"x").expect("write");
        let b = fresh_dir("evidence-self-test");
        assert_ne!(a, b);
        assert!(
            a.join("keep.txt").is_file(),
            "an earlier folder is never emptied"
        );
        assert!(a.to_string_lossy().contains(TASK));
    }

    #[test]
    #[should_panic(expected = "bad evidence tag")]
    fn a_tag_that_could_leave_the_area_is_refused() {
        let _ = fresh_dir("..\\elsewhere");
    }
}
