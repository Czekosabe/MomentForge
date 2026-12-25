//! Task 052: the evidence folder helper never reuses, empties or deletes an existing folder and never leaves its area.
mod common;

use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let base = common::repo_root()
        .join("target")
        .join("tmp")
        .join(format!("evidence-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&base).expect("unexpected failure in a test or example");
    base
}

#[test]
fn a_second_folder_with_the_same_tag_never_touches_the_first() {
    let base = scratch("collision");
    let first = common::fresh_dir_in(&base, "t");
    std::fs::write(first.join("calls.log"), b"earlier evidence")
        .expect("unexpected failure in a test or example");
    let second = common::fresh_dir_in(&base, "t");
    assert_ne!(first, second);
    assert_eq!(
        std::fs::read(first.join("calls.log")).expect("unexpected failure in a test or example"),
        b"earlier evidence"
    );
    assert_eq!(
        std::fs::read_dir(&second)
            .expect("unexpected failure in a test or example")
            .count(),
        0
    );
}

#[test]
fn a_pre_existing_folder_with_the_next_name_is_skipped_not_emptied() {
    let base = scratch("preexisting");
    let probe = common::fresh_dir_in(&base, "p");
    // Simulate a reused process id from an earlier day: occupy the names the next calls would try.
    let stem = probe
        .file_name()
        .expect("unexpected failure in a test or example")
        .to_string_lossy()
        .to_string();
    let parts: Vec<&str> = stem.rsplitn(2, '-').collect();
    let n: u64 = parts[0]
        .parse()
        .expect("unexpected failure in a test or example");
    let head = parts[1].to_string();
    for k in 1..=3 {
        let occupied = base.join(format!("{head}-{}", n + k));
        std::fs::create_dir(&occupied).expect("unexpected failure in a test or example");
        std::fs::write(occupied.join("keep.txt"), b"old run")
            .expect("unexpected failure in a test or example");
    }
    let next = common::fresh_dir_in(&base, "p");
    assert!(
        std::fs::read_dir(&next)
            .expect("unexpected failure in a test or example")
            .next()
            .is_none()
    );
    for k in 1..=3 {
        assert_eq!(
            std::fs::read(base.join(format!("{head}-{}", n + k)).join("keep.txt"))
                .expect("unexpected failure in a test or example"),
            b"old run"
        );
    }
}

#[test]
fn components_that_leave_the_area_are_refused() {
    for bad in [
        "", "..", ".", "a/b", "a\\b", "..\\x", "C:", "a..b", "x:y", "a b",
    ] {
        assert!(
            common::safe_component(bad).is_err(),
            "{bad:?} must be refused"
        );
    }
    for good in ["task052", "soak", "save-30s_1.run"] {
        assert!(
            common::safe_component(good).is_ok(),
            "{good:?} must be accepted"
        );
    }
}

#[test]
#[should_panic(expected = "bad evidence path component")]
fn a_tag_with_a_path_separator_panics_before_creating_anything() {
    let base = scratch("tag");
    let _ = common::fresh_dir_in(&base, "..\\escape");
}

#[test]
fn concurrent_callers_get_distinct_folders() {
    let base = scratch("threads");
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let b = base.clone();
            std::thread::spawn(move || common::fresh_dir_in(&b, "c"))
        })
        .collect();
    let mut dirs: Vec<PathBuf> = hs
        .into_iter()
        .map(|h| h.join().expect("unexpected failure in a test or example"))
        .collect();
    dirs.sort();
    dirs.dedup();
    assert_eq!(dirs.len(), 8);
}
