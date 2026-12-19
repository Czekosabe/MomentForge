//! L-313 regression: the test directory allocator never adopts a directory that already exists (a leftover of an earlier run, e.g. one made by a process
//! with the same id), never deletes it, retries a bounded number of times and reports other errors.

mod common;

use common::{TestDir, alloc_new_dir};
use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> TestDir {
    TestDir::new(tag)
}

/// The behaviour before the fix: `create_dir_all` succeeds for an existing directory, so a leftover is adopted as the test's own directory.
fn legacy_alloc(base: &Path, name: &str) -> PathBuf {
    let path = base.join(name);
    std::fs::create_dir_all(&path).expect("create test dir");
    path
}

#[test]
fn an_existing_directory_is_never_adopted_or_touched() {
    let base = scratch("td-base");
    let stale = base.path.join("org-x-1234-5");
    std::fs::create_dir_all(stale.join("data")).unwrap();
    std::fs::write(stale.join("data").join("library.db"), b"stale database").unwrap();

    // attempt 0 proposes the name of the leftover, attempt 1 a free one
    let got = alloc_new_dir(&base.path, |a| {
        if a == 0 {
            "org-x-1234-5".to_string()
        } else {
            format!("org-x-1234-5-{a}")
        }
    })
    .expect("alloc");
    assert_ne!(got, stale, "the leftover must not be adopted");
    assert!(got.is_dir());
    assert_eq!(
        std::fs::read_dir(&got).unwrap().count(),
        0,
        "the new directory is empty"
    );
    assert_eq!(
        std::fs::read(stale.join("data").join("library.db")).unwrap(),
        b"stale database",
        "the leftover is untouched"
    );
}

#[test]
fn the_historical_behaviour_adopts_the_leftover_and_the_check_detects_it() {
    // A DEMONSTRATION, not a guard of production code: it runs the old allocation (a local copy) to show that the symptom the other tests assert against is
    // real. The guard against a regression is `an_existing_directory_is_never_adopted_or_touched` and the parallel/bounded tests, which call `alloc_new_dir`.
    let base = scratch("td-mutant");
    let stale = base.path.join("org-y-77-1");
    std::fs::create_dir_all(stale.join("data")).unwrap();
    std::fs::write(stale.join("data").join("library.db"), b"stale database").unwrap();
    let got = legacy_alloc(&base.path, "org-y-77-1");
    assert_eq!(got, stale, "the old allocation adopts the leftover");
    assert_ne!(
        std::fs::read_dir(&got).unwrap().count(),
        0,
        "and the 'new' directory is not empty (the symptom: a database that already holds the folder)"
    );
}

#[test]
fn the_allocation_is_bounded_and_says_so() {
    let base = scratch("td-bounded");
    std::fs::create_dir_all(base.path.join("same")).unwrap();
    let mut calls = 0;
    let err = alloc_new_dir(&base.path, |_| {
        calls += 1;
        "same".to_string()
    })
    .expect_err("every name is taken");
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(calls, 64, "bounded retries");
}

#[test]
fn other_errors_are_reported_not_retried() {
    let base = scratch("td-error");
    // a name with a missing intermediate directory: `create_dir` is not recursive, so this is a hard error (NotFound) on every platform, not "exists"
    let mut calls = 0;
    let err = alloc_new_dir(&base.path, |_| {
        calls += 1;
        "no-such-parent/child".to_string()
    })
    .expect_err("the parent does not exist");
    assert_eq!(calls, 1, "no retry loop on a hard error");
    assert_ne!(err.kind(), std::io::ErrorKind::AlreadyExists);
}

#[test]
fn parallel_allocations_with_one_proposed_name_get_distinct_directories() {
    let base = scratch("td-parallel");
    let root = base.path.clone();
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let root = root.clone();
            std::thread::spawn(move || {
                alloc_new_dir(&root, |a| format!("same-{a}")).expect("alloc")
            })
        })
        .collect();
    let mut got: Vec<PathBuf> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    got.sort();
    got.dedup();
    assert_eq!(got.len(), 8, "every thread owns its own directory");
}

#[test]
fn a_test_dir_is_unique_even_when_the_pid_and_counter_repeat() {
    // two TestDirs of the same name in one process differ; the name carries a nonce besides pid and counter
    let a = TestDir::new("td-same");
    let b = TestDir::new("td-same");
    assert_ne!(a.path, b.path);
    let name = a.path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.matches('-').count() >= 4,
        "name-pid-counter-nonce: {name}"
    );
}
