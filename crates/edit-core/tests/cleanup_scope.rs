//! EDIT-25e-R (Task 015): what the save protocol and the cleanup of unfinished saves may touch, and what not.
//!
//! One output folder holds files of every kind that can be found next to a clip: the user's own clips, a user file whose name only LOOKS like a
//! temporary file of ours, the unfinished file of an earlier session (registered, owner gone), the file of a save that is running now (registered,
//! owner alive), and a registry entry that points at a file which is not provably ours. A new save then fails because the disk is full (the failure is
//! injected: no real disk is filled) and a cleanup runs. Only the one provable leftover of the earlier session may disappear — and only with permission.
//! No name-prefix, no wildcard and no "everything that ends in .part" deletion exists: the check below proves it by the files that stay.

use std::fs;
use std::path::{Path, PathBuf};

use edit_core::recovery::{Finding, Owner, Registry, cleanup, scan};
use edit_core::savesafe::{CancelToken, SaveError, SaveJob, SourceGuard, run_save};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("mf-t015-cleanup-scope-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).expect("create the scratch folder");
        Scratch(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        // only the folder this test created (name and location checked)
        if self.0.starts_with(std::env::temp_dir())
            && self
                .0
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("mf-t015-cleanup-scope-"))
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

const ME: Owner = Owner {
    pid: 777,
    start: 42,
};
const GONE: Owner = Owner {
    pid: 888,
    start: 43,
};

fn alive(o: Owner) -> bool {
    o == ME
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .expect("read the folder")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn only_the_provable_leftover_of_an_earlier_session_is_ever_removed() {
    let s = Scratch::new();
    let out = s.0.join("out");
    let regdir = s.0.join("registry");
    fs::create_dir_all(&out).unwrap();
    let reg = Registry::open(&regdir).unwrap();
    let src = s.0.join("source.mp4");
    fs::write(&src, b"original recording").unwrap();

    // 1. the user's own files
    fs::write(out.join("my clip.mp4"), b"user clip").unwrap();
    // 2. a user file whose name only looks like one of our temporary files (no registry entry)
    let lookalike = out.join(".my clip.mp4.mf-tmp-1-1-1.part");
    fs::write(&lookalike, b"user data").unwrap();
    // 3. the unfinished file of an earlier session: registered, owner gone, the name has the exact shape of this job
    let prev_temp = out.join(".prev.mp4.mf-tmp-prev-1.part");
    let _g1 = reg
        .begin("prev-1", GONE, (0, 1), &prev_temp, &out.join("prev.mp4"))
        .unwrap();
    fs::write(&prev_temp, b"half a file").unwrap();
    // 4. the file of a save that is running now (owner alive)
    let live_temp = out.join(".live.mp4.mf-tmp-live-1.part");
    let _g2 = reg
        .begin("live-1", ME, (0, 1), &live_temp, &out.join("live.mp4"))
        .unwrap();
    fs::write(&live_temp, b"being written").unwrap();
    // 5. an entry whose temporary path is not provably this job's (the id is not in the name)
    let odd = out.join(".odd.mp4.mf-tmp-other.part");
    let _g3 = reg
        .begin("odd-1", GONE, (0, 1), &odd, &out.join("odd.mp4"))
        .unwrap();
    fs::write(&odd, b"who knows").unwrap();
    let before = names(&out);
    let entries_before = names(&regdir);

    // 6. a new save fails with "no space" (injected into the writer): nothing is published, its temporary file and its entry are gone
    let guard = SourceGuard::capture(&src).unwrap();
    let names_v = vec!["new.mp4".to_string()];
    let est = [1_000u64];
    let cancel = CancelToken::new();
    let job = SaveJob {
        guard: &guard,
        dir: &out,
        names: &names_v,
        estimated_bytes: &est,
        cancel: &cancel,
        registry: Some((&reg, ME)),
    };
    let o = run_save(
        &job,
        &|_| Some(u64::MAX),
        &mut |_, tmp, _, _| {
            fs::write(tmp, b"partial").map_err(|e| e.to_string())?;
            Err("There is not enough space on the disk (injected)".to_string())
        },
        &mut |_, _| Ok(()),
        &mut |_| {},
    );
    assert!(o.published.is_empty());
    assert!(
        matches!(o.error, Some(SaveError::WriteFailed(_))),
        "{:?}",
        o.error
    );
    assert_eq!(
        names(&out),
        before,
        "only the files that were there before are there"
    );
    assert_eq!(
        names(&regdir),
        entries_before,
        "no entry of the failed job is left"
    );

    // 7. the free-space check refuses before anything is created
    let job2 = SaveJob {
        estimated_bytes: &[10_000_000u64],
        ..job
    };
    let o = run_save(
        &job2,
        &|_| Some(100),
        &mut |_, _, _, _| panic!("must not be called: refused before writing"),
        &mut |_, _| Ok(()),
        &mut |_| {},
    );
    assert!(matches!(o.error, Some(SaveError::NoSpace { .. })));
    assert_eq!(names(&out), before);

    // 8. what the scan says about the folder
    let f = scan(&reg, &alive);
    let abandoned: Vec<_> = f
        .iter()
        .filter(|x| matches!(x, Finding::Abandoned { .. }))
        .collect();
    let active = f.iter().filter(|x| matches!(x, Finding::Active(_))).count();
    let ambiguous = f
        .iter()
        .filter(|x| matches!(x, Finding::Ambiguous { .. }))
        .count();
    assert_eq!((abandoned.len(), active, ambiguous), (1, 1, 1), "{f:?}");

    // 9. no permission: nothing at all is removed
    let r = cleanup(&reg, &f, false);
    assert_eq!(names(&out), before);
    assert!(r.removed_files.is_empty());

    // 10. with permission: exactly the leftover of the earlier session
    let r = cleanup(&reg, &f, true);
    assert_eq!(r.removed_files, vec![prev_temp.clone()]);
    let after = names(&out);
    let expected: Vec<String> = before
        .iter()
        .filter(|n| n.as_str() != ".prev.mp4.mf-tmp-prev-1.part")
        .cloned()
        .collect();
    assert_eq!(after, expected);
    for stays in [
        out.join("my clip.mp4"),
        lookalike,
        live_temp,
        odd,
        src.clone(),
    ] {
        assert!(stays.exists(), "{} must stay", stays.display());
    }
    assert_eq!(
        fs::read(&src).unwrap(),
        b"original recording",
        "the original is untouched"
    );
}
