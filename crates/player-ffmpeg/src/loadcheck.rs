//! What the loader REALLY loaded (Task 014, L-82). A hash of a file says what was on disk; this module says which modules are in the process after the
//! four FFmpeg DLLs were loaded: each pinned DLL must be there, loaded from the canonical folder, and no other module may have come from that folder
//! (a stray DLL found as a dependency) or from a location that is not the folder itself, System32 or WinSxS.
//!
//! Limit (honest): this is a check after the fact. DLL initialisation code has already run when it is evaluated; the protection BEFORE the load is the
//! exclusive handle held by `ffi::verify_pinned` and the restricted search flags.

#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};

/// Upper bound of modules read (a process has some hundreds; the bound keeps a faulty iteration finite).
const MAX_MODULES: usize = 8192;

struct Snapshot(HANDLE);

impl Drop for Snapshot {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by CreateToolhelp32Snapshot and is closed exactly once, here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn wide_to_path(w: &[u16]) -> PathBuf {
    let n = w.iter().position(|c| *c == 0).unwrap_or(w.len());
    PathBuf::from(String::from_utf16_lossy(&w[..n]))
}

/// Full paths of all modules loaded in this process now.
pub fn loaded_modules() -> Result<Vec<PathBuf>, String> {
    // SAFETY: plain snapshot of the module list of the current process (process id 0 = current); the handle is owned by `Snapshot`.
    let snap = Snapshot(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, 0) }
            .map_err(|e| format!("module snapshot: {e}"))?,
    );
    let mut e = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    // SAFETY: `snap.0` is a valid snapshot handle; `e` is a live local MODULEENTRY32W with dwSize set as the API requires.
    let mut ok = unsafe { Module32FirstW(snap.0, &raw mut e) }.is_ok();
    while ok && out.len() < MAX_MODULES {
        out.push(wide_to_path(&e.szExePath));
        // SAFETY: same handle and entry as above; the call overwrites `e`.
        ok = unsafe { Module32NextW(snap.0, &raw mut e) }.is_ok();
    }
    Ok(out)
}

fn norm(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_start_matches(r"\\?\")
        .to_ascii_lowercase()
}

fn is_system_location(p: &str) -> bool {
    let root = std::env::var("SystemRoot")
        .unwrap_or_else(|_| r"C:\Windows".into())
        .to_ascii_lowercase();
    p.starts_with(&format!("{root}\\system32\\"))
        || p.starts_with(&format!("{root}\\syswow64\\"))
        || p.starts_with(&format!("{root}\\winsxs\\"))
}

/// Checks the module list after the load against the pinned set. `before` is the module list taken before the DLLs were loaded.
pub fn verify_loaded(dir: &Path, pins: &[(&str, &str)], before: &[PathBuf]) -> Result<(), String> {
    check_modules(dir, pins, before, &loaded_modules()?)
}

/// The pure part of [`verify_loaded`]: judges a module list (`now`) against the list before the load.
pub fn check_modules(
    dir: &Path,
    pins: &[(&str, &str)],
    before: &[PathBuf],
    now: &[PathBuf],
) -> Result<(), String> {
    let dir_n = format!("{}\\", norm(dir).trim_end_matches('\\'));
    for (name, _) in pins {
        let want = format!("{dir_n}{}", name.to_ascii_lowercase());
        if !now.iter().any(|m| norm(m) == want) {
            return Err(format!(
                "{name} is not loaded from the verified folder (the loader used another file)"
            ));
        }
    }
    let was: Vec<String> = before.iter().map(|m| norm(m)).collect();
    for m in now {
        let n = norm(m);
        if was.contains(&n) {
            continue;
        }
        let pinned = pins
            .iter()
            .any(|(name, _)| n == format!("{dir_n}{}", name.to_ascii_lowercase()));
        if pinned {
            continue;
        }
        if n.starts_with(&dir_n) {
            return Err(format!(
                "an unverified module was loaded from the FFmpeg folder: {}",
                m.file_name()
                    .map_or_else(String::new, |f| f.to_string_lossy().into_owned())
            ));
        }
        if !is_system_location(&n) {
            return Err(format!(
                "a module outside the FFmpeg folder and the system folders was loaded as a dependency: {}",
                m.display()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PINS: [(&str, &str); 2] = [("avutil-60.dll", ""), ("avcodec-62.dll", "")];

    fn mods(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn accepts_the_pinned_set_and_system_dependencies() {
        let dir = Path::new(r"D:\ff\bin");
        let before = mods(&[r"C:\Windows\System32\kernel32.dll"]);
        let now = mods(&[
            r"C:\Windows\System32\kernel32.dll",
            r"D:\ff\bin\avutil-60.dll",
            r"\\?\D:\FF\BIN\avcodec-62.dll",
            r"C:\Windows\System32\bcrypt.dll",
        ]);
        assert_eq!(check_modules(dir, &PINS, &before, &now), Ok(()));
    }

    #[test]
    fn refuses_a_pinned_dll_loaded_from_elsewhere() {
        let dir = Path::new(r"D:\ff\bin");
        let now = mods(&[r"D:\ff\bin\avutil-60.dll", r"D:\other\avcodec-62.dll"]);
        let e = check_modules(dir, &PINS, &[], &now).unwrap_err();
        assert!(e.contains("avcodec-62.dll"), "{e}");
    }

    #[test]
    fn refuses_a_stray_dll_from_the_ffmpeg_folder_and_one_from_a_search_location() {
        let dir = Path::new(r"D:\ff\bin");
        let base = [r"D:\ff\bin\avutil-60.dll", r"D:\ff\bin\avcodec-62.dll"];
        let mut stray = mods(&base);
        stray.push(PathBuf::from(r"D:\ff\bin\evil.dll"));
        assert!(
            check_modules(dir, &PINS, &[], &stray)
                .unwrap_err()
                .contains("evil.dll")
        );
        let mut path_dll = mods(&base);
        path_dll.push(PathBuf::from(r"C:\tools\bin\helper.dll"));
        assert!(
            check_modules(dir, &PINS, &[], &path_dll)
                .unwrap_err()
                .contains("helper.dll")
        );
    }

    #[test]
    fn the_real_module_list_contains_this_executable() {
        let now = loaded_modules().expect("module list");
        assert!(now.len() > 3);
        let exe = std::env::current_exe().expect("exe");
        assert!(
            now.iter().any(|m| norm(m) == norm(&exe)),
            "the test executable must be in its own module list"
        );
    }
}
