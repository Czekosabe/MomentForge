//! The real system behind the window list (Task 034, ADR 0066): thin read-only calls. No window is captured, painted, moved or activated; the only
//! message sent to a window is `WM_GETICON` with `SendMessageTimeoutW` (`SMTO_ABORTIFHUNG | SMTO_BLOCK`, 50 ms), and only for a window that passed the scope
//! filter of `window_list` (which asks this layer for nothing but the owner process id and, for a declared own process, its creation time before that).
//! Icon handles returned by the window or its class are NOT destroyed (they belong to the window or the class); the bitmaps created by `GetIconInfo` are.
#![allow(unsafe_code)] // thin FFI calls over windows-sys; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use crate::identity;
use crate::window_list::{Icon, MAX_ICON_SIDE, MAX_TITLE, WindowFacts, WindowSys};
use proc_job::ProcessIdentity;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GCLP_HICON, GCLP_HICONSM, GW_OWNER, GWL_EXSTYLE, GetAncestor,
    GetClassLongPtrW, GetIconInfo, GetWindow, GetWindowDisplayAffinity, GetWindowLongPtrW,
    GetWindowTextW, GetWindowThreadProcessId, HICON, ICON_SMALL2, ICONINFO, IsIconic,
    IsWindowVisible, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WDA_NONE, WM_GETICON,
    WS_EX_TOOLWINDOW,
};

fn handle(hwnd: u64) -> HWND {
    hwnd as usize as HWND
}

/// True when the compositor hides the window (cloaked by the application, the shell or its owner). A failing query counts as "not cloaked".
pub fn cloaked(hwnd: u64) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is a live u32 and its exact size is passed; a failing call leaves it 0.
    let ok = unsafe {
        DwmGetWindowAttribute(
            handle(hwnd),
            DWMWA_CLOAKED as u32,
            (&raw mut cloaked).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    } == 0;
    ok && cloaked != 0
}

/// `Some(true)` when the window has a display affinity other than none (protected from capture), `Some(false)` when none, `None` when it cannot be read.
pub fn display_protected(hwnd: u64) -> Option<bool> {
    let mut affinity = 0u32;
    // SAFETY: `affinity` is a live local; a failing call returns 0 (the documentation: it succeeds only for some windows).
    let ok = unsafe { GetWindowDisplayAffinity(handle(hwnd), &raw mut affinity) } != 0;
    ok.then_some(affinity != WDA_NONE)
}

/// The real windows of this session.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealWindows;

/// # Safety
/// Called by the system from `EnumWindows` on the calling thread with the `LPARAM` this module passed (a pointer to a live `Vec<u64>`).
unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> i32 {
    // SAFETY: `lparam` is the address of the vector that `top_level_windows` keeps alive for the whole enumeration.
    let v = unsafe { &mut *(lparam as *mut Vec<u64>) };
    if v.len() < 65_536 {
        v.push(hwnd as usize as u64);
    }
    1
}

impl WindowSys for RealWindows {
    fn top_level_windows(&self) -> Vec<u64> {
        let mut v: Vec<u64> = Vec::new();
        // SAFETY: the callback only runs during this call and `v` outlives it; the pointer is passed as an integer and only cast back in `collect`.
        unsafe {
            EnumWindows(Some(collect), &raw mut v as LPARAM);
        }
        v
    }

    fn owner_pid(&self, hwnd: u64) -> Option<u32> {
        let mut pid = 0u32;
        // SAFETY: `pid` is a live local; a stale handle makes the call return 0 without touching it.
        let thread = unsafe { GetWindowThreadProcessId(handle(hwnd), &raw mut pid) };
        (thread != 0 && pid != 0).then_some(pid)
    }

    fn process_created(&self, pid: u32) -> Option<u64> {
        ProcessIdentity::of(pid).map(|p| p.start)
    }

    fn facts(&self, hwnd: u64) -> WindowFacts {
        let h = handle(hwnd);
        // SAFETY: plain queries on a handle value; a stale handle gives 0 / null.
        let (visible, minimised, root, owner, exstyle) = unsafe {
            (
                IsWindowVisible(h) != 0,
                IsIconic(h) != 0,
                GetAncestor(h, GA_ROOT),
                GetWindow(h, GW_OWNER),
                GetWindowLongPtrW(h, GWL_EXSTYLE),
            )
        };
        let mut buf = [0u16; MAX_TITLE + 1];
        // SAFETY: `buf` is a live array and its length is passed; the call writes at most that many UTF-16 units.
        let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
        WindowFacts {
            visible,
            unowned_top_level: root == h && owner.is_null(),
            minimised,
            cloaked: cloaked(hwnd),
            tool_window: (exstyle as u32) & WS_EX_TOOLWINDOW != 0,
            protected: display_protected(hwnd),
            class: identity::class_name(hwnd),
            title: String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0).min(MAX_TITLE)]),
            rect: identity::window_rect(hwnd),
        }
    }

    fn image_path(&self, pid: u32) -> Option<String> {
        identity::image_path(pid)
    }

    fn icon(&self, hwnd: u64) -> Option<Icon> {
        let h = handle(hwnd);
        let mut result: usize = 0;
        // SAFETY: plain message with integer arguments and a live result slot; the call gives up after 50 ms or at once when the window hangs.
        let sent = unsafe {
            SendMessageTimeoutW(
                h,
                WM_GETICON,
                ICON_SMALL2 as usize,
                0,
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                50,
                &raw mut result,
            )
        };
        let mut icon: HICON = if sent != 0 {
            result as HICON
        } else {
            std::ptr::null_mut()
        };
        if icon.is_null() {
            // SAFETY: plain query of the class of a handle value; 0 when there is none.
            icon = unsafe { GetClassLongPtrW(h, GCLP_HICONSM) } as HICON;
        }
        if icon.is_null() {
            // SAFETY: as above.
            icon = unsafe { GetClassLongPtrW(h, GCLP_HICON) } as HICON;
        }
        if icon.is_null() {
            return None;
        }
        icon_rgba(icon)
    }
}

/// The colour picture of an icon as RGBA (straight alpha), when it is a colour icon of at most [`MAX_ICON_SIDE`] pixels per side.
fn icon_rgba(icon: HICON) -> Option<Icon> {
    // SAFETY: all-zero is a valid ICONINFO (plain integers and null handles).
    let mut ii: ICONINFO = unsafe { std::mem::zeroed() };
    // SAFETY: `ii` is a live local; on success the call creates two bitmaps that this function deletes below.
    if unsafe { GetIconInfo(icon, &raw mut ii) } == 0 {
        return None;
    }
    let out = (|| {
        if ii.hbmColor.is_null() {
            return None; // a monochrome icon: not shown
        }
        // SAFETY: all-zero is a valid BITMAP.
        let mut bm: BITMAP = unsafe { std::mem::zeroed() };
        // SAFETY: `bm` is a live local and its exact size is passed.
        let got = unsafe {
            GetObjectW(
                ii.hbmColor,
                std::mem::size_of::<BITMAP>() as i32,
                (&raw mut bm).cast(),
            )
        };
        let (w, h) = (
            u32::try_from(bm.bmWidth).ok()?,
            u32::try_from(bm.bmHeight).ok()?,
        );
        if got == 0 || w == 0 || h == 0 || w > MAX_ICON_SIDE || h > MAX_ICON_SIDE {
            return None;
        }
        // SAFETY: all-zero is a valid BITMAPINFO; the header fields are set below.
        let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..bmi.bmiHeader
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        // SAFETY: a memory device context compatible with the screen; nothing is selected into it.
        let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        if dc.is_null() {
            return None;
        }
        // SAFETY: `px` holds exactly h rows of w 32-bit pixels (DWORD-aligned); `bmi` describes that layout; the bitmap is not selected into any DC.
        let lines = unsafe {
            GetDIBits(
                dc,
                ii.hbmColor,
                0,
                h,
                px.as_mut_ptr().cast(),
                &raw mut bmi,
                DIB_RGB_COLORS,
            )
        };
        // SAFETY: `dc` was created above and is deleted exactly once.
        unsafe { DeleteDC(dc) };
        if lines != h as i32 {
            return None;
        }
        let any_alpha = px.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2); // BGRA -> RGBA
            if !any_alpha {
                p[3] = 255;
            }
        }
        Some(Icon { w, h, rgba: px })
    })();
    // SAFETY: the bitmaps were created by GetIconInfo for this call and are owned by the caller (documented); each is deleted exactly once.
    unsafe {
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
    }
    out
}
