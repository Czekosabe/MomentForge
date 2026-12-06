//! FFI-R01 (Task 014, L-82): the DLL verification holds the verified bytes, refuses links and wrong content. Uses small temporary files only.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

use player_ffmpeg::ffi::{canonical_dll_dir, verify_pinned};
use player_ffmpeg::sha256::sha256_hex;

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mf-load-hardening-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

fn cleanup(d: &Path) {
    // only the directory created by this test (name and location checked)
    if d.file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with("mf-load-hardening-"))
        && d.starts_with(std::env::temp_dir())
    {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn verified_file_cannot_be_changed_deleted_or_renamed_while_held() {
    let d = temp_dir("hold");
    let f = d.join("a.dll");
    std::fs::write(&f, b"verified content").expect("write");
    let pin = sha256_hex(b"verified content");
    let held = verify_pinned(&d, &[("a.dll", pin.as_str())]).expect("verify");
    assert_eq!(held.len(), 1);
    assert!(
        OpenOptions::new().write(true).open(&f).is_err(),
        "writing to a verified, held file must be refused (time-of-check/time-of-use)"
    );
    assert!(std::fs::remove_file(&f).is_err(), "delete must be refused");
    assert!(
        std::fs::rename(&f, d.join("b.dll")).is_err(),
        "rename must be refused"
    );
    assert_eq!(std::fs::read(&f).expect("read"), b"verified content");
    drop(held);
    assert!(
        OpenOptions::new().write(true).open(&f).is_ok(),
        "released after the handle is dropped"
    );
    cleanup(&d);
}

#[test]
fn wrong_content_and_missing_files_are_refused() {
    let d = temp_dir("wrong");
    std::fs::write(d.join("a.dll"), b"other content").expect("write");
    let pin = sha256_hex(b"verified content");
    let e = verify_pinned(&d, &[("a.dll", pin.as_str())]).unwrap_err();
    assert!(e.contains("not the verified build"), "{e}");
    assert!(verify_pinned(&d, &[("missing.dll", pin.as_str())]).is_err());
    cleanup(&d);
}

#[test]
fn a_file_open_for_writing_by_someone_else_is_refused() {
    let d = temp_dir("busy");
    let f = d.join("a.dll");
    std::fs::write(&f, b"x").expect("write");
    let writer = OpenOptions::new().write(true).open(&f).expect("writer");
    let pin = sha256_hex(b"x");
    assert!(
        verify_pinned(&d, &[("a.dll", pin.as_str())]).is_err(),
        "a file that another handle may write to must not be verified"
    );
    drop(writer);
    cleanup(&d);
}

#[test]
fn a_junction_as_folder_is_refused() {
    let d = temp_dir("junction");
    let real = d.join("real");
    std::fs::create_dir_all(&real).expect("real");
    std::fs::write(real.join("a.dll"), b"x").expect("write");
    let link = d.join("link");
    let st = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(&real)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("mklink");
    assert!(st.success(), "creating the junction failed");
    let pin = sha256_hex(b"x");
    let e = verify_pinned(&link, &[("a.dll", pin.as_str())]).unwrap_err();
    assert!(e.contains("link/reparse point"), "{e}");
    // the real folder is accepted
    assert!(verify_pinned(&real, &[("a.dll", pin.as_str())]).is_ok());
    // remove the junction itself first (never follow it), then the rest
    std::fs::remove_dir(&link).expect("remove junction");
    cleanup(&d);
}

#[test]
fn relative_and_non_folder_paths_are_refused() {
    assert!(canonical_dll_dir(Path::new(r"tools\ffmpeg")).is_err());
    let d = temp_dir("nonfolder");
    let f = d.join("file.txt");
    std::fs::write(&f, b"x").expect("write");
    assert!(canonical_dll_dir(&f).is_err());
    cleanup(&d);
}
