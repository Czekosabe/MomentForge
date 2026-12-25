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
    IFileDialogEvents, IFileOpenDialog, IShellItem, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
    SHGetKnownFolderPath, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId, IsWindow,
};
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

/// Why a window handle was refused as the owner of the folder dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerRejected {
    /// The handle value is 0.
    Null,
    /// Not (or no longer) a window: a stale or invented handle.
    NotAWindow,
    /// The window belongs to another process: never made modal to a window of someone else's application.
    ForeignProcess,
    /// A child window (or a window whose root is another window): only a top-level window can own a dialog.
    NotTopLevel,
}

/// A top-level window of THIS process that may own the folder dialog (L-277). The dialog becomes modal to it (the owner is disabled while the
/// dialog is open), so a window of another application is never accepted - not even the one that happens to be in the foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerWindow(isize);

impl OwnerWindow {
    /// Validates a raw handle value: not null, a live window, of this process, top-level.
    ///
    /// # Errors
    /// The reason the handle cannot own the dialog.
    pub fn validated(handle: isize) -> Result<Self, OwnerRejected> {
        if handle == 0 {
            return Err(OwnerRejected::Null);
        }
        let hwnd = HWND(handle as *mut _);
        // SAFETY: `IsWindow` only tests whether the value names a live window; it accepts any value, including stale ones.
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return Err(OwnerRejected::NotAWindow);
        }
        let mut pid = 0u32;
        // SAFETY: `hwnd` was just seen to be a window; `pid` is a live local the call writes to. Only reads window properties.
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
        if thread == 0 || pid != std::process::id() {
            return Err(OwnerRejected::ForeignProcess);
        }
        // SAFETY: plain query on a window handle that is live and ours.
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        if root.0 as isize != handle {
            return Err(OwnerRejected::NotTopLevel);
        }
        Ok(Self(handle))
    }

    /// The foreground window, but only when it is a window of this process (the library window the user just clicked); otherwise `None`:
    /// the dialog then has no owner, which the API allows. The foreground window of another application is never used.
    #[must_use]
    pub fn foreground_of_this_process() -> Option<Self> {
        // SAFETY: only reads the handle of the current foreground window.
        let fg = unsafe { GetForegroundWindow() };
        Self::validated(fg.0 as isize).ok()
    }

    /// The raw handle value (for tests and the owner argument of `Show`).
    #[must_use]
    pub const fn handle(self) -> isize {
        self.0
    }
}

/// Maps what `IModalWindow::Show` returned to the outcome. Only `ERROR_CANCELLED` is a cancel; every other failure stays a failure (never
/// reinterpreted as a cancel); success reads the chosen item through `read`.
fn interpret_show(shown: windows::core::Result<()>, read: impl FnOnce() -> Picked) -> Picked {
    match shown {
        Ok(()) => read(),
        Err(e) if e.code() == CANCELLED => Picked::Cancelled,
        Err(e) => Picked::Failed(format!("the folder dialog failed: {e}")),
    }
}

/// The chosen folder of a dialog that `Show` completed successfully.
fn read_result(dialog: &IFileOpenDialog) -> Picked {
    // SAFETY: the dialog returned success, so a result item exists.
    match unsafe { dialog.GetResult() } {
        Ok(item) => match item_path(&item) {
            Ok(p) => Picked::Folder(p),
            Err(e) => Picked::Failed(e),
        },
        Err(e) => Picked::Failed(format!("GetResult: {e}")),
    }
}

/// Configures and shows `dialog` and interprets the outcome. The dialog object comes from the caller (production: the system registration through
/// `CoCreateInstance`; tests: the Microsoft implementation created explicitly), `events` is an optional observer (tests: the readiness signal and
/// the documented `IFileDialog::Close` from a callback). The owner is validated again right before `Show` (a window can be destroyed meanwhile).
fn show_dialog(
    dialog: &IFileOpenDialog,
    owner: Option<OwnerWindow>,
    start: Option<&Path>,
    events: Option<&IFileDialogEvents>,
) -> Picked {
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
    // SAFETY: valid dialog and event sink that outlive the call; the cookie is released below on the same thread.
    let cookie = events.and_then(|sink| unsafe { dialog.Advise(sink) }.ok());
    let owner_hwnd = owner
        .and_then(|o| OwnerWindow::validated(o.handle()).ok())
        .map(|o| HWND(o.handle() as *mut _));
    // SAFETY: `owner_hwnd` is a live top-level window of this process confirmed a moment ago (or `None` = no owner); the call blocks this
    // dedicated thread only.
    let shown = unsafe { dialog.Show(owner_hwnd) };
    if let Some(c) = cookie {
        // SAFETY: the cookie came from `Advise` on this dialog; released exactly once.
        let _ = unsafe { dialog.Unadvise(c) };
    }
    interpret_show(shown, || read_result(dialog))
}

/// The folder dialog object as the system registration of the user provides it (a third-party replacement is honoured: its answers are
/// interpreted like any other, never assumed). Must run on a thread with an initialised COM apartment.
#[cfg_attr(
    test,
    allow(
        dead_code,
        reason = "the in-memory and evidence builds never open a system dialog"
    )
)]
fn system_dialog() -> Result<IFileOpenDialog, String> {
    // SAFETY: standard in-process creation of the system file dialog on a thread with an initialised apartment.
    unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| format!("the folder dialog is unavailable: {e}"))
}

fn run_dialog(
    owner: Option<OwnerWindow>,
    start: Option<&Path>,
    create: impl FnOnce() -> Result<IFileOpenDialog, String>,
) -> Picked {
    let _com = match ComScope::enter() {
        Ok(c) => c,
        Err(e) => return Picked::Failed(e),
    };
    match create() {
        Ok(dialog) => show_dialog(&dialog, owner, start, None),
        Err(e) => Picked::Failed(e),
    }
}

/// Shows the native folder dialog on its own thread and returns the receiver of the single result. The UI thread must keep polling it
/// (`try_recv`); it is never blocked. `start` is the folder the dialog opens in, if any.
///
/// The owner is the foreground window only when it is a window of this application (the library window, since the user just clicked it), which
/// makes the dialog modal to the application; with any other foreground window the dialog has no owner (L-277).
#[must_use]
pub fn pick_folder(start: Option<PathBuf>) -> Receiver<Picked> {
    // Task 056: the tests and the evidence build never open the system dialog; they get the scripted answer (cancel when none was given)
    #[cfg(test)]
    {
        let _ = start;
        let (tx, rx) = channel();
        let _ = tx.send(scripted_pick::take().unwrap_or(Picked::Cancelled));
        rx
    }
    #[cfg(not(test))]
    pick_folder_with_owner(OwnerWindow::foreground_of_this_process(), start)
}

/// The scripted answers of the folder dialog of the tests (one per `pick_folder` call, in order).
#[cfg(test)]
pub mod scripted_pick {
    use super::Picked;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    static NEXT: Mutex<VecDeque<Picked>> = Mutex::new(VecDeque::new());

    pub fn push(p: Picked) {
        NEXT.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_back(p);
    }

    pub fn take() -> Option<Picked> {
        NEXT.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front()
    }
}

/// As `pick_folder`, with the owner chosen by the caller (`None` = no owner).
#[must_use]
#[cfg_attr(
    test,
    allow(
        dead_code,
        reason = "the in-memory and evidence builds never open a system dialog"
    )
)]
pub fn pick_folder_with_owner(
    owner: Option<OwnerWindow>,
    start: Option<PathBuf>,
) -> Receiver<Picked> {
    spawn_pick(owner, start, system_dialog)
}

/// The dialog thread of `pick_folder` with the way the dialog object is created supplied by the caller (production: `system_dialog`; tests: the
/// Microsoft implementation created explicitly, so the real thread/channel/owner path is exercised independently of third-party registrations).
fn spawn_pick(
    owner: Option<OwnerWindow>,
    start: Option<PathBuf>,
    create: impl FnOnce() -> Result<IFileOpenDialog, String> + Send + 'static,
) -> Receiver<Picked> {
    let (tx, rx) = channel();
    let spawned = std::thread::Builder::new()
        .name("mf-folder-dialog".into())
        .spawn({
            let tx = tx.clone();
            move || {
                let _ = tx.send(run_dialog(owner, start.as_deref(), create));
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, Sender};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Com::IClassFactory;
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows::Win32::UI::Shell::{
        FDE_OVERWRITE_RESPONSE, FDE_SHAREVIOLATION_RESPONSE, IFileDialog, IFileDialogEvents_Impl,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, EnumWindows, GW_OWNER, GetClassNameW,
        GetDesktopWindow, GetDlgItem, GetShellWindow, GetWindow, IsWindowVisible, MSG, PM_REMOVE,
        PeekMessageW, PostMessageW, WINDOW_EX_STYLE, WM_CLOSE, WM_COMMAND, WS_CHILD, WS_POPUP,
    };
    use windows::core::{BOOL, GUID, IUnknown, Interface, Ref, implement, s, w};

    /// Upper bound of every wait of these tests. A timeout is always a FAILURE, never read as a cancel.
    const STEP: Duration = Duration::from_secs(10);
    const ID_OK: i32 = 1;
    const ID_CANCEL: i32 = 2;
    const E_FAIL_HR: HRESULT = HRESULT(0x8000_4005_u32 as i32);
    const E_ABORT_HR: HRESULT = HRESULT(0x8000_4004_u32 as i32);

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

    // ---- own, controlled windows -------------------------------------------------------------------------------------------------------

    /// A window of this test process that is never shown: a top-level popup (owner candidate) or a child of `parent`.
    fn make_window(parent: Option<isize>) -> isize {
        let style = if parent.is_some() { WS_CHILD } else { WS_POPUP };
        let parent_hwnd = parent.map(|p| HWND(p as *mut _));
        // SAFETY: predefined STATIC class (no instance handle needed); created on the calling thread and never shown; the parent, if any, is a live
        // window of this process created by the caller.
        let created = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("mf-test-window"),
                style,
                0,
                0,
                10,
                10,
                parent_hwnd,
                None,
                None,
                None,
            )
        };
        created.expect("create the test window").0 as isize
    }

    /// Destroys a window of this test (on the thread that created it); a window that is already gone is fine.
    struct TestWindow(isize);
    impl Drop for TestWindow {
        fn drop(&mut self) {
            // SAFETY: destroys a window this test created on this thread (a repeated or stale call just fails harmlessly).
            let _ = unsafe { DestroyWindow(HWND(self.0 as *mut _)) };
        }
    }

    fn class_of(h: isize) -> String {
        let mut buf = [0u16; 64];
        // SAFETY: `buf` is a live local; only reads the class name of a window handle (stale handles give 0).
        let n = unsafe { GetClassNameW(HWND(h as *mut _), &mut buf) };
        String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0)])
    }

    // SAFETY: only ever passed to `EnumWindows` below, which calls it with a valid window handle and the `lparam` given there.
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the address of a `Vec<isize>` that the caller keeps alive for the whole `EnumWindows` call.
        let found = unsafe { &mut *(lparam.0 as *mut Vec<isize>) };
        found.push(hwnd.0 as isize);
        BOOL(1)
    }

    /// Visible top-level windows of THIS process that are owned by `owner` and have the dialog class: the frames of the dialog of this test.
    fn frames_owned_by(owner: isize) -> Vec<isize> {
        let mut all: Vec<isize> = Vec::new();
        // SAFETY: the callback only pushes into `all`, which outlives the call.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(std::ptr::addr_of_mut!(all) as isize)) };
        all.into_iter()
            .filter(|&h| {
                let hwnd = HWND(h as *mut _);
                let mut pid = 0u32;
                // SAFETY: handle from the enumeration; `pid` is a live local.
                unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
                // SAFETY: handle from the enumeration.
                let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
                // SAFETY: handle from the enumeration; only reads the owner.
                let its_owner = unsafe { GetWindow(hwnd, GW_OWNER) }
                    .map(|o| o.0 as isize)
                    .unwrap_or(0);
                pid == std::process::id()
                    && visible
                    && its_owner == owner
                    && class_of(h) == "#32770"
            })
            .collect()
    }

    // ---- the Microsoft dialog, created explicitly -------------------------------------------------------------------------------------

    // SAFETY: a function-pointer TYPE only (no unsafe operation); it is used for the one `transmute` below, whose signature is the documented
    // `DllGetClassObject` contract of an in-process COM server.
    type DllGetClassObjectFn =
        unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut core::ffi::c_void) -> HRESULT;

    /// The Microsoft implementation of the folder dialog from the system `comdlg32.dll`, independent of the per-user class registration (a
    /// third-party replacement of the dialog classes must not decide what these tests exercise, and must not open its window on the screen of
    /// the person using the machine).
    fn native_open_dialog() -> Result<IFileOpenDialog, String> {
        // SAFETY: loads the library by name from System32 only (no search path); the module stays loaded for the process lifetime.
        let module =
            unsafe { LoadLibraryExW(w!("comdlg32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
                .map_err(|e| format!("LoadLibraryExW(comdlg32): {e}"))?;
        // SAFETY: valid module handle; the export name is a NUL-terminated literal.
        let proc = unsafe { GetProcAddress(module, s!("DllGetClassObject")) }
            .ok_or_else(|| "comdlg32.dll has no DllGetClassObject".to_string())?;
        // SAFETY: `DllGetClassObject` has exactly this signature (the in-process COM server contract).
        let get: DllGetClassObjectFn = unsafe { std::mem::transmute(proc) };
        let mut raw: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: valid GUID pointers and a live out pointer; on success `raw` receives an owned IClassFactory.
        let hr = unsafe { get(&FileOpenDialog, &IClassFactory::IID, &raw mut raw) };
        if hr.is_err() || raw.is_null() {
            return Err(format!("DllGetClassObject(FileOpenDialog): {hr:?}"));
        }
        // SAFETY: on success `raw` is a valid owned IClassFactory pointer; ownership moves into the wrapper.
        let factory = unsafe { IClassFactory::from_raw(raw) };
        // SAFETY: plain factory call without aggregation.
        unsafe { factory.CreateInstance::<Option<&IUnknown>, IFileOpenDialog>(None) }
            .map_err(|e| format!("IClassFactory::CreateInstance: {e}"))
    }

    /// Observer of the dialog: signals readiness from `OnFolderChange` (documented: the dialog has navigated to its folder) and, if asked,
    /// ends the dialog from that callback with `IFileDialog::Close(hr)` - the documented way to close it programmatically.
    #[implement(IFileDialogEvents)]
    struct Observer {
        ready: Sender<()>,
        close_with: Option<HRESULT>,
        fired: AtomicBool,
    }

    impl IFileDialogEvents_Impl for Observer_Impl {
        fn OnFileOk(&self, _dialog: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
            Ok(())
        }
        fn OnFolderChanging(
            &self,
            _dialog: Ref<'_, IFileDialog>,
            _folder: Ref<'_, IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn OnFolderChange(&self, dialog: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
            if !self.fired.swap(true, Ordering::SeqCst) {
                let _ = self.ready.send(());
                if let (Some(hr), Some(d)) = (self.close_with, dialog.as_ref()) {
                    // SAFETY: called from a callback of this very dialog on its own thread, which is the documented use of `Close`.
                    let _ = unsafe { d.Close(hr) };
                }
            }
            Ok(())
        }
        fn OnSelectionChange(&self, _dialog: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
            Ok(())
        }
        fn OnShareViolation(
            &self,
            _dialog: Ref<'_, IFileDialog>,
            _item: Ref<'_, IShellItem>,
        ) -> windows::core::Result<FDE_SHAREVIOLATION_RESPONSE> {
            Ok(FDE_SHAREVIOLATION_RESPONSE(0))
        }
        fn OnTypeChange(&self, _dialog: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
            Ok(())
        }
        fn OnOverwrite(
            &self,
            _dialog: Ref<'_, IFileDialog>,
            _item: Ref<'_, IShellItem>,
        ) -> windows::core::Result<FDE_OVERWRITE_RESPONSE> {
            Ok(FDE_OVERWRITE_RESPONSE(0))
        }
    }

    /// One dialog of a test, running on its own thread with its own COM apartment and its own hidden owner window.
    struct NativeRun {
        picked: Receiver<Picked>,
        ready: Receiver<()>,
        owner: isize,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    fn start_native(close_with: Option<HRESULT>, start: PathBuf) -> NativeRun {
        let (picked_tx, picked_rx) = channel();
        let (owner_tx, owner_rx) = channel();
        let (ready_tx, ready_rx) = channel();
        let thread = std::thread::Builder::new()
            .name("mf-native-dialog-test".into())
            .spawn(move || {
                let outcome = (|| {
                    let _com = ComScope::enter().map_err(Picked::Failed)?;
                    let owner = TestWindow(make_window(None));
                    let _ = owner_tx.send(owner.0);
                    let dialog = native_open_dialog().map_err(Picked::Failed)?;
                    let sink: IFileDialogEvents = Observer {
                        ready: ready_tx,
                        close_with,
                        fired: AtomicBool::new(false),
                    }
                    .into();
                    Ok::<Picked, Picked>(show_dialog(
                        &dialog,
                        OwnerWindow::validated(owner.0).ok(),
                        Some(&start),
                        Some(&sink),
                    ))
                })();
                let _ = picked_tx.send(outcome.unwrap_or_else(|e| e));
            })
            .expect("spawn the dialog thread");
        let owner = owner_rx
            .recv_timeout(STEP)
            .expect("the test owner window must be created");
        NativeRun {
            picked: picked_rx,
            ready: ready_rx,
            owner,
            thread: Some(thread),
        }
    }

    /// Sleeps `ms` while dispatching the messages of THIS thread: a dialog on another thread disables its owner with a cross-thread message that
    /// the thread of the owner must answer (owners created by a test on its own thread need this).
    fn nap(ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            let mut msg = MSG::default();
            // SAFETY: `msg` is a live local; only the queue of this thread (windows of this test) is read.
            while unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                // SAFETY: dispatches a message taken from the queue of this thread.
                let _ = unsafe { DispatchMessageW(&raw const msg) };
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ends dialogs that did not finish: closes ONLY frames verified as owned by this test's owner window (this process, class #32770).
    fn close_own_frames(owner: isize) {
        for f in frames_owned_by(owner) {
            // SAFETY: a verified own dialog frame (this process, class #32770, owned by this test's own owner window).
            let _ =
                unsafe { PostMessageW(Some(HWND(f as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    /// The single dialog frame owned by `owner` (identity: this process, class `#32770`, visible, owner = that window); `None` after 10 s.
    fn find_frame(owner: isize) -> Option<isize> {
        let end = Instant::now() + STEP;
        while Instant::now() < end {
            let frames = frames_owned_by(owner);
            match frames.len() {
                0 => nap(25),
                1 => return Some(frames[0]),
                n => panic!("{n} dialog frames are owned by the test owner window"),
            }
        }
        None
    }

    /// Sends the click of the native button `id` of the verified `frame` once the button is visible and enabled: the `WM_COMMAND` / `BN_CLICKED`
    /// notification that the button itself sends to its dialog (a `BM_CLICK` fails on a dialog that is not active, as documented). No key or
    /// mouse input is injected. `false` after 10 s.
    fn click_button(frame: isize, id: i32) -> bool {
        let end = Instant::now() + STEP;
        while Instant::now() < end {
            // SAFETY: control lookup in a dialog frame of this process that was verified a moment ago.
            if let Ok(button) = unsafe { GetDlgItem(Some(HWND(frame as *mut _)), id) } {
                // SAFETY: handle just obtained from the verified frame.
                let usable = unsafe { IsWindowVisible(button) }.as_bool()
                    && unsafe { IsWindowEnabled(button) }.as_bool()
                    && class_of(button.0 as isize) == "Button";
                if usable {
                    // SAFETY: notifies the verified own dialog frame that its own button was clicked (BN_CLICKED is 0 in the high word).
                    return unsafe {
                        PostMessageW(
                            Some(HWND(frame as *mut _)),
                            WM_COMMAND,
                            WPARAM(usize::try_from(id).unwrap_or(0)),
                            LPARAM(button.0 as isize),
                        )
                    }
                    .is_ok();
                }
            }
            nap(25);
        }
        false
    }

    impl NativeRun {
        /// The dialog has really been created and navigated (callback of the dialog itself); bounded.
        fn wait_ready(&self) {
            self.ready
                .recv_timeout(STEP)
                .expect("the dialog never reported readiness (OnFolderChange) within 10 s");
        }

        /// Ends a dialog that did not finish, then fails the test: a timeout is a failure, never a cancel.
        fn fail_after_timeout(&self, what: &str) -> ! {
            close_own_frames(self.owner);
            let _ = self.picked.recv_timeout(Duration::from_secs(5));
            panic!("{what}: no result within 10 s (a timeout is a failure, never a cancel)");
        }

        fn wait_frame(&self) -> isize {
            find_frame(self.owner).unwrap_or_else(|| {
                self.fail_after_timeout("no dialog frame owned by the test owner window appeared")
            })
        }

        fn click(&self, frame: isize, id: i32) {
            if !click_button(frame, id) {
                self.fail_after_timeout(&format!("the dialog has no usable button {id}"));
            }
        }

        /// The outcome of `Show`, bounded; afterwards the thread has ended and nothing of the dialog is left.
        fn finish(mut self) -> Picked {
            let Ok(p) = self.picked.recv_timeout(STEP) else {
                self.fail_after_timeout("the dialog did not finish")
            };
            if let Some(t) = self.thread.take() {
                t.join().expect("the dialog thread must end normally");
            }
            assert!(
                frames_owned_by(self.owner).is_empty(),
                "a dialog frame is left behind"
            );
            // SAFETY: only tests a handle value.
            let owner_alive = unsafe { IsWindow(Some(HWND(self.owner as *mut _))) }.as_bool();
            assert!(!owner_alive, "the owner window of the test is left behind");
            p
        }
    }

    impl Drop for NativeRun {
        /// A test that panics must not leave its dialog open until the end of the test process.
        fn drop(&mut self) {
            close_own_frames(self.owner);
        }
    }

    // ---- B: real dialog, documented close from the callback -------------------------------------------------------------------------

    #[test]
    fn closing_from_the_dialog_callback_with_error_cancelled_is_a_cancel() {
        let run = start_native(Some(CANCELLED), scratch("close-cancel"));
        run.wait_ready();
        assert_eq!(run.finish(), Picked::Cancelled);
    }

    #[test]
    fn closing_from_the_dialog_callback_with_a_real_error_is_a_failure_not_a_cancel() {
        for hr in [E_FAIL_HR, E_ABORT_HR] {
            let run = start_native(Some(hr), scratch("close-error"));
            run.wait_ready();
            match run.finish() {
                Picked::Failed(m) => assert!(m.contains("failed"), "message: {m}"),
                other => panic!("{hr:?} must be a failure, got {other:?}"),
            }
        }
    }

    // ---- C: the native buttons of the verified own dialog -----------------------------------------------------------------------------

    #[test]
    fn the_native_cancel_button_of_the_own_dialog_is_a_cancel() {
        let run = start_native(None, scratch("click-cancel"));
        run.wait_ready();
        let frame = run.wait_frame();
        run.click(frame, ID_CANCEL);
        assert_eq!(run.finish(), Picked::Cancelled);
    }

    #[test]
    fn the_native_select_button_of_the_own_dialog_returns_the_shown_folder() {
        let start = scratch("click-select");
        let run = start_native(None, start.clone());
        run.wait_ready();
        let frame = run.wait_frame();
        run.click(frame, ID_OK);
        match run.finish() {
            Picked::Folder(p) => assert_eq!(norm(&p), norm(&start)),
            other => panic!("choosing the shown folder must give a folder, got {other:?}"),
        }
    }

    #[test]
    fn two_dialogs_at_once_only_ever_touch_their_own_frames() {
        let (dir_a, dir_b) = (scratch("both-a"), scratch("both-b"));
        let a = start_native(None, dir_a);
        let b = start_native(None, dir_b.clone());
        a.wait_ready();
        b.wait_ready();
        let (fa, fb) = (a.wait_frame(), b.wait_frame());
        assert_ne!(fa, fb);
        a.click(fa, ID_CANCEL);
        // `a` ended; the other dialog must still be open and answer to its own button only
        assert_eq!(a.finish(), Picked::Cancelled);
        assert_eq!(frames_owned_by(b.owner), vec![fb]);
        b.click(fb, ID_OK);
        match b.finish() {
            Picked::Folder(p) => assert_eq!(norm(&p), norm(&dir_b)),
            other => panic!("the second dialog must return its own folder, got {other:?}"),
        }
    }

    // ---- the production path (thread, channel, owner, interpretation) with the Microsoft dialog ----------------------------------------

    /// Runs `spawn_pick` - the very thread/channel/owner path of `pick_folder` - with the Microsoft dialog created explicitly and a hidden owner of
    /// this test, clicks `button` of the verified frame and returns what the channel delivered. This test thread dispatches messages while it waits.
    fn production_path(button: i32, start: &Path) -> Picked {
        let owner = TestWindow(make_window(None));
        let handle = OwnerWindow::validated(owner.0).expect("the test owner is valid");
        let rx = spawn_pick(Some(handle), Some(start.to_path_buf()), native_open_dialog);
        let Some(frame) = find_frame(owner.0) else {
            close_own_frames(owner.0);
            panic!(
                "no dialog frame owned by the owner passed to the production path (owner not applied, or no dialog) within 10 s"
            );
        };
        if !click_button(frame, button) {
            close_own_frames(owner.0);
            panic!("the dialog has no usable button {button}");
        }
        let end = Instant::now() + STEP;
        let picked = loop {
            match rx.try_recv() {
                Ok(p) => break p,
                Err(_) if Instant::now() < end => nap(10),
                Err(_) => {
                    close_own_frames(owner.0);
                    panic!("the production path delivered no result within 10 s");
                }
            }
        };
        assert!(
            frames_owned_by(owner.0).is_empty(),
            "a dialog frame is left behind"
        );
        picked
    }

    #[test]
    fn the_production_path_delivers_a_cancel_and_a_real_choice() {
        assert_eq!(
            production_path(ID_CANCEL, &scratch("prod-cancel")),
            Picked::Cancelled
        );
        let dir = scratch("prod-select");
        match production_path(ID_OK, &dir) {
            Picked::Folder(p) => assert_eq!(norm(&p), norm(&dir)),
            other => panic!("choosing the shown folder must give a folder, got {other:?}"),
        }
    }

    #[test]
    fn an_owner_destroyed_before_show_is_dropped_and_the_dialog_still_works() {
        let (tx, rx) = channel();
        let thread = std::thread::Builder::new()
            .name("mf-stale-owner-test".into())
            .spawn(move || {
                let _com = ComScope::enter().expect("COM");
                let w = make_window(None);
                let owner = OwnerWindow::validated(w).expect("valid when taken");
                drop(TestWindow(w)); // destroyed between taking the handle and showing the dialog
                let dialog = native_open_dialog().expect("the Microsoft dialog");
                let (ready_tx, _ready_rx) = channel();
                let sink: IFileDialogEvents = Observer {
                    ready: ready_tx,
                    close_with: Some(CANCELLED),
                    fired: AtomicBool::new(false),
                }
                .into();
                let _ = tx.send(show_dialog(
                    &dialog,
                    Some(owner),
                    Some(&scratch("stale-owner")),
                    Some(&sink),
                ));
            })
            .expect("spawn");
        let picked = rx
            .recv_timeout(STEP)
            .expect("the dialog with a stale owner did not finish within 10 s");
        thread.join().expect("the thread ends normally");
        assert_eq!(picked, Picked::Cancelled);
    }

    // ---- A: deterministic interpretation of the result --------------------------------------------------------------------------------

    #[test]
    fn only_error_cancelled_is_a_cancel_every_other_outcome_keeps_its_meaning() {
        let folder = PathBuf::from("C:\\x");
        assert_eq!(
            interpret_show(Ok(()), || Picked::Folder(folder.clone())),
            Picked::Folder(folder.clone())
        );
        let cancel = interpret_show(Err(CANCELLED.into()), || panic!("no result is read"));
        assert_eq!(cancel, Picked::Cancelled);
        for hr in [
            E_FAIL_HR,
            E_ABORT_HR,
            HRESULT(0x8007_0005_u32 as i32),
            HRESULT(0x8000_FFFF_u32 as i32),
            HRESULT(0x0000_04C7),
        ] {
            let r = interpret_show(Err(hr.into()), || panic!("no result is read"));
            assert!(matches!(r, Picked::Failed(_)), "{hr:?} -> {r:?}");
        }
        // a successful Show whose result cannot be read is a failure, not a cancel and not a folder
        let unreadable = interpret_show(Ok(()), || Picked::Failed("GetResult".into()));
        assert!(matches!(unreadable, Picked::Failed(_)));
    }

    // ---- the owner of the dialog ----------------------------------------------------------------------------------------------------

    #[test]
    fn only_a_live_top_level_window_of_this_process_may_own_the_dialog() {
        let top = TestWindow(make_window(None));
        assert_eq!(
            OwnerWindow::validated(top.0).map(OwnerWindow::handle),
            Ok(top.0)
        );
        // null, stale, child
        assert_eq!(OwnerWindow::validated(0), Err(OwnerRejected::Null));
        let child = TestWindow(make_window(Some(top.0)));
        assert_eq!(
            OwnerWindow::validated(child.0),
            Err(OwnerRejected::NotTopLevel)
        );
        let stale = make_window(None);
        drop(TestWindow(stale));
        assert_eq!(
            OwnerWindow::validated(stale),
            Err(OwnerRejected::NotAWindow)
        );
        assert_eq!(
            OwnerWindow::validated(0x7fff_fff1),
            Err(OwnerRejected::NotAWindow)
        );
        // a window of another process: the desktop window belongs to the system (it is only QUERIED, nothing is attached to it)
        // SAFETY: returns the handle of the desktop window; no side effects.
        let desktop = unsafe { GetDesktopWindow() }.0 as isize;
        assert_eq!(
            OwnerWindow::validated(desktop),
            Err(OwnerRejected::ForeignProcess)
        );
        // a real top-level window of another process: the shell window (explorer) is only QUERIED, nothing is attached to it
        // SAFETY: returns the handle of the shell window or null; no side effects.
        let shell = unsafe { GetShellWindow() };
        if !shell.0.is_null() {
            assert_eq!(
                OwnerWindow::validated(shell.0 as isize),
                Err(OwnerRejected::ForeignProcess)
            );
        }
        // the foreground window of this test process is either ours or nothing - never a window of another application
        if let Some(o) = OwnerWindow::foreground_of_this_process() {
            assert!(OwnerWindow::validated(o.handle()).is_ok());
        }
    }
}
