//! Windows shell integration of the library window (Task 010): the Known Folder `LocalAppData` and the native folder picker.
//!
//! Both are plain Win32/COM calls through the `windows` crate that the project already depends on (no new package; ADR 0017). The code is small and
//! every `unsafe` block carries a SAFETY comment (docs/UNSAFE_INVENTORY.md).
//!
//! * `local_app_data()` asks the shell for `FOLDERID_LocalAppData` (never the `%LOCALAPPDATA%` variable, which a process can inherit wrongly).
//! * `pick_folder()` shows the standard Windows "select folder" dialog (`IFileOpenDialog` with `FOS_PICKFOLDERS`). It runs on its own short-lived
//!   thread with its own COM apartment, so the UI thread never blocks; the result arrives through a channel. Cancelling is a normal outcome.
//!
//! Not done here: nothing is scanned or added by this module; it only returns a path the user chose.

#![allow(unsafe_code)] // Win32 shell calls only; SAFETY comments below

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    IFileOpenDialog, IShellItem, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
    SHGetKnownFolderPath, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::{HRESULT, PCWSTR, PWSTR};

/// `HRESULT_FROM_WIN32(ERROR_CANCELLED)`: what the dialog returns when the user closes it without choosing.
const CANCELLED: HRESULT = HRESULT(0x8007_04C7_u32 as i32);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Converts and frees a shell-allocated wide string.
fn take_pwstr(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: `p` is a NUL-terminated UTF-16 string allocated by the shell with the COM task allocator; it is read once and freed once below.
    let s = unsafe { p.to_string() }.ok();
    // SAFETY: allocated by the COM task allocator (documented for SHGetKnownFolderPath and IShellItem::GetDisplayName); not used afterwards.
    unsafe { CoTaskMemFree(Some(p.0.cast_const().cast())) };
    s
}

/// Offset of local time from UTC in minutes (positive east of Greenwich), as Windows reports it for the current moment (daylight saving
/// included). `0` when Windows cannot tell: dates then follow UTC and the user sees the UTC calendar day (never a wrong crash).
#[must_use]
pub fn local_utc_offset_min() -> i32 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tz = TIME_ZONE_INFORMATION::default();
    // SAFETY: `tz` is a valid, exclusively borrowed TIME_ZONE_INFORMATION that lives for the whole call; the function only writes into it.
    let id = unsafe { GetTimeZoneInformation(&raw mut tz) };
    const INVALID: u32 = 0xFFFF_FFFF;
    const DAYLIGHT: u32 = 2;
    if id == INVALID {
        return 0;
    }
    let extra = if id == DAYLIGHT {
        tz.DaylightBias
    } else {
        tz.StandardBias
    };
    // Windows: UTC = local + Bias (minutes), so the offset east of UTC is the negated sum
    let off = -(tz.Bias + extra);
    if (-14 * 60..=14 * 60).contains(&off) {
        off
    } else {
        0
    }
}

/// The Known Folder `LocalAppData` (the per-user `AppData` `Local` folder, `%LOCALAPPDATA%`).
///
/// # Errors
/// The shell could not resolve the folder.
pub fn local_app_data() -> Result<PathBuf, String> {
    // SAFETY: the known-folder id is a valid static GUID; no token means the current user; the returned string is freed in `take_pwstr`.
    let p = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }
        .map_err(|e| format!("SHGetKnownFolderPath(LocalAppData): {e}"))?;
    take_pwstr(p)
        .map(PathBuf::from)
        .ok_or_else(|| "LocalAppData: the shell returned no path".into())
}

/// File-system path of a shell item (Unicode, spaces and long names preserved).
fn item_path(item: &IShellItem) -> Result<PathBuf, String> {
    // SAFETY: valid shell item; the returned string is freed in `take_pwstr`.
    let p = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
        .map_err(|e| format!("GetDisplayName: {e}"))?;
    take_pwstr(p)
        .map(PathBuf::from)
        .ok_or_else(|| "the chosen item has no file-system path".into())
}

/// Shell item of a file-system path (the shell parses the Unicode path itself).
fn item_from_path(path: &Path) -> Result<IShellItem, String> {
    let w = wide(&path.to_string_lossy());
    // SAFETY: `w` is a NUL-terminated UTF-16 string that outlives the call; no bind context is needed.
    unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }
        .map_err(|e| format!("SHCreateItemFromParsingName: {e}"))
}

/// Converts a path through the shell exactly as the dialog's result would be converted (Unicode, spaces, long names). Tests only.
///
/// # Errors
/// The path does not exist or cannot be parsed by the shell.
#[cfg(test)]
pub fn shell_roundtrip(path: &Path) -> Result<PathBuf, String> {
    let _com = ComScope::enter()?;
    item_path(&item_from_path(path)?)
}

/// COM initialised for the current thread for the lifetime of the value.
struct ComScope(bool);

impl ComScope {
    fn enter() -> Result<Self, String> {
        // SAFETY: plain COM initialisation of the calling thread; balanced by `CoUninitialize` in `Drop` when it succeeded.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self(false)) // the thread already has an apartment of another kind: usable, nothing to undo
        } else {
            Err(format!("CoInitializeEx: {hr:?}"))
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful `CoInitializeEx` of `enter` on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Outcome of the folder dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// The user chose a folder.
    Folder(PathBuf),
    /// The user closed the dialog without choosing.
    Cancelled,
    /// The dialog could not be shown or read (message for the user).
    Failed(String),
}

fn run_dialog(owner: isize, start: Option<&Path>) -> Picked {
    let _com = match ComScope::enter() {
        Ok(c) => c,
        Err(e) => return Picked::Failed(e),
    };
    // SAFETY: standard in-process creation of the system file dialog on a thread with an initialised apartment.
    let dialog: IFileOpenDialog =
        match unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) } {
            Ok(d) => d,
            Err(e) => return Picked::Failed(format!("the folder dialog is unavailable: {e}")),
        };
    // SAFETY: valid dialog object; options are plain flags: folders only, real file-system folders only, the folder must exist.
    let opts = unsafe { dialog.GetOptions() }.unwrap_or_default();
    // SAFETY: as above.
    if let Err(e) = unsafe {
        dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
    } {
        return Picked::Failed(format!("SetOptions: {e}"));
    }
    if let Some(item) = start.and_then(|dir| item_from_path(dir).ok()) {
        // SAFETY: valid dialog and item; a failure only means the dialog opens in its default folder.
        let _ = unsafe { dialog.SetFolder(&item) };
    }
    // SAFETY: `owner` is a window handle value of this process captured when the button was clicked (or 0 = no owner); the call blocks this
    // dedicated thread only. A stale handle only makes the dialog unowned.
    let shown = unsafe { dialog.Show(Some(HWND(owner as *mut _))) };
    match shown {
        Ok(()) => {
            // SAFETY: the dialog returned success, so a result item exists.
            match unsafe { dialog.GetResult() } {
                Ok(item) => match item_path(&item) {
                    Ok(p) => Picked::Folder(p),
                    Err(e) => Picked::Failed(e),
                },
                Err(e) => Picked::Failed(format!("GetResult: {e}")),
            }
        }
        Err(e) if e.code() == CANCELLED => Picked::Cancelled,
        Err(e) => Picked::Failed(format!("the folder dialog failed: {e}")),
    }
}

/// Shows the native folder dialog on its own thread and returns the receiver of the single result. The UI thread must keep polling it
/// (`try_recv`); it is never blocked. `start` is the folder the dialog opens in, if any.
///
/// The owner is the foreground window at the time of the call (the library window, since the user just clicked it), which makes the dialog
/// modal to the application.
#[must_use]
pub fn pick_folder(start: Option<PathBuf>) -> Receiver<Picked> {
    let (tx, rx) = channel();
    // SAFETY: only reads the handle of the current foreground window.
    let owner = unsafe { GetForegroundWindow() }.0 as isize;
    let spawned = std::thread::Builder::new()
        .name("mf-folder-dialog".into())
        .spawn({
            let tx = tx.clone();
            move || {
                let _ = tx.send(run_dialog(owner, start.as_deref()));
            }
        });
    if let Err(e) = spawned {
        let _ = tx.send(Picked::Failed(format!(
            "cannot start the dialog thread: {e}"
        )));
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    };
    use windows::core::BOOL;

    fn scratch(name: &str) -> PathBuf {
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("perf-results")
            .join("task010")
            .join("unit-tmp")
            .join(format!("{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("create scratch dir");
        let c = std::fs::canonicalize(&d).expect("canonical scratch dir");
        // the shell does not parse the verbatim `\?\` prefix that `canonicalize` adds
        PathBuf::from(c.to_string_lossy().trim_start_matches("\\\\?\\"))
    }

    // SAFETY: only ever passed to `EnumWindows` below, which calls it with a valid window handle and the `lparam` given there.
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the address of a `Vec<isize>` that the caller keeps alive for the whole `EnumWindows` call.
        let found = unsafe { &mut *(lparam.0 as *mut Vec<isize>) };
        let mut pid = 0u32;
        // SAFETY: `hwnd` comes from the enumeration; `pid` is a live local.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        // SAFETY: `hwnd` comes from the enumeration.
        if pid == std::process::id() && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            found.push(hwnd.0 as isize);
        }
        BOOL(1)
    }

    /// Visible top-level windows of this process (the test process owns no window except the dialog under test).
    fn own_visible_windows() -> Vec<isize> {
        let mut found: Vec<isize> = Vec::new();
        // SAFETY: the callback only reads window properties and pushes into `found`, which outlives the call.
        let _ = unsafe {
            EnumWindows(
                Some(collect),
                LPARAM(std::ptr::addr_of_mut!(found) as isize),
            )
        };
        found
    }

    fn norm(p: &Path) -> String {
        p.to_string_lossy()
            .trim_start_matches("\\\\?\\")
            .to_lowercase()
    }

    #[test]
    fn the_shell_returns_unicode_spaced_and_long_paths_unchanged() {
        let base = scratch("shell-paths");
        let long = "x".repeat(120);
        for name in [
            "Zażółć gęślą jaźń 試合 folder with spaces".to_string(),
            "plain".to_string(),
            long,
        ] {
            let p = base.join(&name);
            std::fs::create_dir_all(&p).expect("mkdir");
            let back = shell_roundtrip(&p).unwrap_or_else(|e| {
                panic!(
                    "{e}; path {} ({} chars)",
                    p.display(),
                    p.to_string_lossy().chars().count()
                )
            });
            assert_eq!(norm(&back), norm(&p), "name {name}");
        }
        assert!(shell_roundtrip(&base.join("does not exist")).is_err());
    }

    #[test]
    fn closing_the_dialog_without_choosing_is_a_cancel_not_an_error() {
        let rx = pick_folder(Some(scratch("dialog-start")));
        let end = Instant::now() + Duration::from_secs(20);
        let mut closed = false;
        while Instant::now() < end {
            if let Ok(r) = rx.try_recv() {
                assert_eq!(r, Picked::Cancelled);
                assert!(
                    closed,
                    "the dialog must have been open and closed by this test"
                );
                return;
            }
            let windows = own_visible_windows();
            for h in &windows {
                // SAFETY: posts a close request to a window of this very process found a moment ago.
                let _ = unsafe {
                    PostMessageW(Some(HWND(*h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0))
                };
                closed = true;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        panic!("the folder dialog neither appeared nor closed within 20 s");
    }
}
