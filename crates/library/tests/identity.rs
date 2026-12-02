//! Clip identity (LIB-21): content fingerprint, replacement under the same path, bounded read cost, placeholder identities.

mod common;

use common::TestDir;
use library::identity::{fingerprint, legacy, needs_upgrade, weak, wip};
use std::fs::File;

fn data(n: usize, seed: u8) -> Vec<u8> {
    (0..n)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

#[test]
fn same_content_same_fingerprint_whatever_the_name() {
    let t = TestDir::new("id-same");
    let (a, b) = (t.join("a.mp4"), t.join("renamed elsewhere.mp4"));
    let bytes = data(300_000, 1);
    std::fs::write(&a, &bytes).expect("write");
    std::fs::write(&b, &bytes).expect("write");
    let fa = fingerprint(&a, bytes.len() as u64).expect("fp");
    let fb = fingerprint(&b, bytes.len() as u64).expect("fp");
    assert_eq!(fa, fb);
    assert!(fa.starts_with("fp2-"));
}

#[test]
fn a_different_film_under_the_same_path_gets_another_fingerprint() {
    let t = TestDir::new("id-replace");
    let p = t.join("clip.mp4");
    let old = data(300_000, 1);
    std::fs::write(&p, &old).expect("write");
    let f1 = fingerprint(&p, old.len() as u64).expect("fp");
    for (label, at) in [("head", 10usize), ("tail", 299_990)] {
        let mut new = old.clone();
        new[at] ^= 0xff;
        std::fs::write(&p, &new).expect("write");
        let f2 = fingerprint(&p, new.len() as u64).expect("fp");
        assert_ne!(f1, f2, "{label} edit must change the identity");
    }
    // a change inside a sampled middle block is detected too (since Task 011); one confined to a gap between the samples is the documented
    // residual limit (see identity_safety.rs)
    let off = library::identity::mid_offsets(old.len() as u64)[0] as usize + 5;
    let mut mid = old.clone();
    mid[off] ^= 0xff;
    std::fs::write(&p, &mid).expect("write");
    assert_ne!(f1, fingerprint(&p, mid.len() as u64).expect("fp"));
    // a different size always changes the identity
    let longer = data(300_001, 1);
    std::fs::write(&p, &longer).expect("write");
    assert_ne!(f1, fingerprint(&p, longer.len() as u64).expect("fp"));
}

#[test]
fn small_empty_missing_and_racing_files() {
    let t = TestDir::new("id-small");
    let p = t.join("s.mp4");
    std::fs::write(&p, b"").expect("write");
    assert!(fingerprint(&p, 0).is_ok());
    std::fs::write(&p, data(1000, 3)).expect("write");
    assert!(fingerprint(&p, 1000).is_ok());
    let err = fingerprint(&p, 999).expect_err("size changed");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(fingerprint(&t.join("missing.mp4"), 5).is_err());
    // between SAMPLE and 2 x SAMPLE the head and the tail overlap; every byte is covered and the result is stable
    let mid = data(100_000, 9);
    std::fs::write(&p, &mid).expect("write");
    let a = fingerprint(&p, 100_000).expect("fp");
    assert_eq!(a, fingerprint(&p, 100_000).expect("fp"));
}

#[test]
fn read_cost_is_bounded_for_huge_files() {
    // a sparse 3 GiB file is fingerprinted by reading at most 2 x 64 KiB, not the film
    let t = TestDir::new("id-sparse");
    let p = t.join("huge.mp4");
    let f = File::create(&p).expect("create");
    f.set_len(3 * 1024 * 1024 * 1024).expect("sparse");
    drop(f);
    let start = std::time::Instant::now();
    let id = fingerprint(&p, 3 * 1024 * 1024 * 1024).expect("fp");
    assert!(id.starts_with("fp2-"));
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn placeholder_identities_are_recognised_and_state_bound() {
    assert!(needs_upgrade(&legacy("abc")));
    assert!(needs_upgrade(&weak("k", 1, Some(2))));
    assert!(needs_upgrade(&wip("k")));
    // the current fingerprint is final; the Task 010 one is a scheme to be upgraded (Task 011, see identity_safety.rs)
    assert!(!needs_upgrade("fp2-1-00"));
    assert!(needs_upgrade("fp1-1-00"));
    assert_ne!(weak("k", 1, Some(2)), weak("k", 1, Some(3)));
    assert_ne!(weak("k", 1, Some(2)), weak("k", 2, Some(2)));
}
