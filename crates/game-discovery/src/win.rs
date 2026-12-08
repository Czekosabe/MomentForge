//! The Windows snapshot source — the only module of this crate with `unsafe` (registered in `docs/UNSAFE_INVENTORY.md`).
//!
//! What it does, and — as importantly — what it does not do:
//! * Lists processes (`CreateToolhelp32Snapshot`/`Process32*W`: PID, parent PID, exe name) and, per process, opens a handle with
//!   `PROCESS_QUERY_LIMITED_INFORMATION` **only** to read the creation time (`GetProcessTimes`) and the full image path
//!   (`QueryFullProcessImageNameW`). The handle is closed before the next process. No memory, module list, command line, token or environment of
//!   any process is read; nothing is written to or injected into any process; no hook, no debugger, no elevation, no driver.
//! * Lists visible top-level windows (`EnumWindows`) with class, title, rectangle, a few style bits, DWM "cloaked" state and monitor rectangle, and
//!   reads the foreground window. `GetWindowTextW` on a window of another process reads the stored caption without sending it a message, so a hung
//!   window cannot block the snapshot.
//! * A process that cannot be opened (protected, other session) is still listed, with an unknown creation time and image path: such an identity is
//!   *partial* and the classifier never trusts it for automatic choices.
//! * Hard limits: at most [`MAX_PROCESSES`] processes and [`MAX_WINDOWS`] windows per snapshot; what exceeds them is counted in the snapshot.

use crate::installed::DiscoveryEnv;
use crate::model::{ProcessIdentity, ProcessInfo, Rect, Snapshot, WindowInfo};
use crate::paths;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_MORE_FILES, FILETIME, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LPARAM,
    RECT,
};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, WS_CAPTION, WS_EX_TOOLWINDOW,
};

pub const MAX_PROCESSES: usize = 8192;
pub const MAX_WINDOWS: usize = 4096;

/// Monotonic milliseconds since the first call in this process (the tracker only uses differences).
pub fn monotonic_ms() -> u64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A kernel handle closed exactly once.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by a successful Win32 call, is owned only by this value and is closed exactly once, here.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn filetime_to_u64(ft: &FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn wide_to_string(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Creation time and full image path of `pid`, when the process can be opened with limited rights.
fn query_process(pid: u32) -> (u64, Option<String>) {
    if pid == 0 {
        return (0, None);
    }
    // SAFETY: plain value arguments; a null return means failure and is handled below.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return (0, None);
    }
    let h = Handle(h);
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: `h.0` is a valid process handle with query rights; the four out-pointers point to live, initialised FILETIME locals.
    let ok = unsafe { GetProcessTimes(h.0, &mut created, &mut exit, &mut kernel, &mut user) };
    let created = if ok != 0 {
        filetime_to_u64(&created)
    } else {
        0
    };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` is a live, writable buffer of `len` UTF-16 units; the API writes at most `len` units and updates `len` to the count written.
    let ok = unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) };
    let path = (ok != 0 && (len as usize) <= buf.len())
        .then(|| paths::normalize(&String::from_utf16_lossy(&buf[..len as usize])));
    (created, path)
}

/// Returns the processes and whether the list is complete.
fn list_processes(out: &mut Vec<ProcessInfo>, truncated: &mut u32) -> bool {
    // SAFETY: plain value arguments; `INVALID_HANDLE_VALUE` means failure and is handled below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return false;
    }
    let snap = Handle(snap);
    // SAFETY: PROCESSENTRY32W is plain old data; all-zero is a valid initial state and `dwSize` is set right below as the API requires.
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: `snap.0` is a valid snapshot handle and `e` a live, correctly sized entry.
    let mut ok = unsafe { Process32FirstW(snap.0, &mut e) };
    while ok != 0 {
        if out.len() >= MAX_PROCESSES {
            *truncated += 1;
        } else {
            let pid = e.th32ProcessID;
            let name = wide_to_string(&e.szExeFile).to_lowercase();
            let (created, path) = query_process(pid);
            out.push(ProcessInfo {
                identity: ProcessIdentity::new(pid, created),
                parent_pid: e.th32ParentProcessID,
                exe_name: name,
                image_path: path,
            });
        }
        // SAFETY: as for `Process32FirstW`.
        ok = unsafe { Process32NextW(snap.0, &mut e) };
    }
    // SAFETY: reads the calling thread's last-error value; no pointers.
    unsafe { GetLastError() == ERROR_NO_MORE_FILES }
}

struct EnumState {
    windows: Vec<WindowInfo>,
    truncated: u32,
}

/// WNDENUMPROC callback.
///
/// # Safety
/// Only the system calls this, from inside `EnumWindows`, with a window handle it just enumerated and the `lparam` that `list_windows` passed in
/// (the address of an `EnumState` that stays alive and exclusively borrowed for the whole call).
unsafe extern "system" fn enum_proc(hwnd: HANDLE, lparam: LPARAM) -> i32 {
    // SAFETY: `lparam` is the address of the `EnumState` that `list_windows` keeps alive for the whole `EnumWindows` call and that nothing else accesses.
    let st = unsafe { &mut *(lparam as *mut EnumState) };
    // SAFETY: `hwnd` comes from the system's enumeration; the calls below only read window properties and tolerate windows that disappear meanwhile.
    unsafe {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        if st.windows.len() >= MAX_WINDOWS {
            st.truncated += 1;
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut r) == 0 {
            return 1;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has_owner = !GetWindow(hwnd, GW_OWNER).is_null();
        let minimized = IsIconic(hwnd) != 0;
        let mut cloaked = 0u32;
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast::<c_void>(),
            4,
        );
        let mut title = [0u16; 256];
        let tl =
            GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32).clamp(0, 255) as usize;
        let mut class = [0u16; 128];
        let cl = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32).clamp(0, 127) as usize;
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let monitor = if !mon.is_null() && GetMonitorInfoW(mon, &mut mi) != 0 {
            Rect::new(
                mi.rcMonitor.left,
                mi.rcMonitor.top,
                mi.rcMonitor.right,
                mi.rcMonitor.bottom,
            )
        } else {
            Rect::default()
        };
        st.windows.push(WindowInfo {
            hwnd: hwnd as usize as u64,
            pid,
            title: String::from_utf16_lossy(&title[..tl]),
            class: String::from_utf16_lossy(&class[..cl]),
            rect: Rect::new(r.left, r.top, r.right, r.bottom),
            monitor,
            visible: true,
            minimized,
            cloaked: hr == 0 && cloaked != 0,
            tool_window: ex & WS_EX_TOOLWINDOW != 0,
            has_owner,
            caption: style & WS_CAPTION == WS_CAPTION,
        });
    }
    1
}

fn list_windows() -> (Vec<WindowInfo>, u32, bool) {
    let mut st = EnumState {
        windows: Vec::new(),
        truncated: 0,
    };
    // SAFETY: `enum_proc` matches the WNDENUMPROC signature; `st` outlives the call and is the only thing the callback reaches through `lparam`.
    let ok = unsafe { EnumWindows(Some(enum_proc), (&mut st as *mut EnumState) as LPARAM) };
    (st.windows, st.truncated, ok != 0)
}

/// Take one snapshot of the processes, the visible top-level windows and the foreground window.
pub fn take_snapshot() -> Snapshot {
    let mut s = Snapshot {
        taken_ms: monotonic_ms(),
        ..Snapshot::default()
    };
    let procs_ok = list_processes(&mut s.processes, &mut s.truncated_processes);
    let (wins, trunc, wins_ok) = list_windows();
    s.windows = wins;
    s.truncated_windows = trunc;
    // SAFETY: no arguments; returns a window handle or null.
    let fg = unsafe { GetForegroundWindow() };
    s.foreground = (!fg.is_null()).then_some(fg as usize as u64);
    // a truncated process list could make a live process look gone: such a snapshot is not "complete" for the tracker
    s.complete = procs_ok && wins_ok && s.truncated_processes == 0 && s.truncated_windows == 0;
    s
}

fn read_registry_string(subkey: &str, value: &str) -> Option<String> {
    let sub: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: `sub` and `val` are NUL-terminated UTF-16 strings that live through the call; `buf` is writable for `size` bytes and the API updates
    // `size` to the number of bytes written (including the terminator); HKEY_CURRENT_USER is a predefined key (no handle to close).
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast::<c_void>(),
            &mut size,
        )
    };
    (rc == 0)
        .then(|| wide_to_string(&buf))
        .filter(|s| !s.is_empty())
}

/// Where launcher manifests normally live on this machine. Only well-known locations; the Steam path comes from the current user's own key.
pub fn discovery_env() -> DiscoveryEnv {
    let mut steam_roots: Vec<PathBuf> = Vec::new();
    if let Some(p) = read_registry_string("Software\\Valve\\Steam", "SteamPath") {
        steam_roots.push(PathBuf::from(p.replace('/', "\\")));
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(pf) = std::env::var_os(var) {
            steam_roots.push(PathBuf::from(pf).join("Steam"));
        }
    }
    let epic_manifests = std::env::var_os("ProgramData").map(|pd| {
        PathBuf::from(pd)
            .join("Epic")
            .join("EpicGamesLauncher")
            .join("Data")
            .join("Manifests")
    });
    DiscoveryEnv {
        steam_roots,
        epic_manifests,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_sees_this_process_with_complete_identity_and_path() {
        let s = take_snapshot();
        assert!(s.complete, "a normal snapshot is complete");
        let me = s
            .process(std::process::id())
            .expect("own process is listed");
        assert!(
            me.identity.is_complete(),
            "own creation time must be readable"
        );
        let exe = std::env::current_exe().expect("exe");
        assert_eq!(
            me.image_path.as_deref(),
            Some(paths::normalize(&exe.to_string_lossy()).as_str())
        );
        assert!(me.exe_name.ends_with(".exe"));
        assert!(s.processes.len() > 20 && s.processes.len() < MAX_PROCESSES);
        assert!(
            s.processes
                .iter()
                .any(|p| p.identity.pid == 4 || p.identity.pid == 0),
            "system processes are listed even when not openable"
        );
    }

    #[test]
    fn identity_is_stable_between_snapshots_and_monotonic_time_advances() {
        let a = take_snapshot();
        std::thread::sleep(std::time::Duration::from_millis(15));
        let b = take_snapshot();
        let pid = std::process::id();
        assert_eq!(
            a.process(pid).map(|p| p.identity),
            b.process(pid).map(|p| p.identity)
        );
        assert!(b.taken_ms > a.taken_ms);
    }

    #[test]
    fn windows_are_sane() {
        let s = take_snapshot();
        for w in &s.windows {
            assert!(w.visible);
            assert!(
                w.rect.right >= w.rect.left && w.rect.bottom >= w.rect.top,
                "{w:?}"
            );
            assert!(w.class.chars().count() < 128 && w.title.chars().count() < 256);
        }
    }

    #[test]
    fn discovery_env_has_candidate_roots() {
        let e = discovery_env();
        assert!(!e.steam_roots.is_empty());
        assert!(e.epic_manifests.is_some());
    }

    #[test]
    fn registry_reads_missing_values_as_none() {
        assert_eq!(
            read_registry_string("Software\\MomentForge\\DoesNotExist", "Nope"),
            None
        );
    }
}
