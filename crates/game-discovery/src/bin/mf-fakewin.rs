//! TEST FIXTURE — never started by the product. Opens ONE small, non-activating top-level window with a chosen class name and title and keeps it
//! for a few seconds, so that the Game Discovery tests can exercise the real window/process enumeration without any real game.
//!
//! * The window is shown with `SW_SHOWNOACTIVATE` and `WS_EX_NOACTIVATE`: it never takes the foreground from the user.
//! * It lives at most `--seconds` (default 10, hard cap 120) and exits on its own; it reads no input and touches no other process.
//!
//! Usage: `mf-fakewin --class GLFW30 --title "Minecraft 1.21" [--seconds 10] [--x 20 --y 20 --w 400 --h 240]`
//! Prints `READY <hwnd>` on stdout once the window is visible.
#![allow(unsafe_code)]

use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG,
    PM_REMOVE, PeekMessageW, RegisterClassExW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
};

/// Window procedure of the fixture window.
///
/// # Safety
/// Only the system calls this, on the thread that owns the window, with the arguments of a message it is delivering.
unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: forwards the unmodified message to the default window procedure, as every window procedure may.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.windows(2).find(|w| w[0] == k).map(|w| w[1].clone());
    let class = get("--class").unwrap_or_else(|| "MfFakeWin".into());
    let title = get("--title").unwrap_or_else(|| "mf-fakewin".into());
    let secs: u64 = get("--seconds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10)
        .min(120);
    let num = |k: &str, d: i32| get(k).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (x, y, w, h) = (
        num("--x", CW_USEDEFAULT),
        num("--y", CW_USEDEFAULT),
        num("--w", 400),
        num("--h", 240),
    );

    let class_w = wide(&class);
    let title_w = wide(&title);
    // SAFETY: a null module name asks for the handle of the calling executable; no pointers are retained.
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    // SAFETY: WNDCLASSEXW is plain old data; all-zero is valid and the fields the API needs are set right below.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(wnd_proc);
    wc.hInstance = hinst;
    wc.lpszClassName = class_w.as_ptr();
    // SAFETY: `wc` is fully initialised and `class_w` (NUL-terminated) outlives the window class use below.
    if unsafe { RegisterClassExW(&wc) } == 0 {
        eprintln!("RegisterClassExW failed");
        std::process::exit(2);
    }
    // SAFETY: the class was registered above; `class_w`/`title_w` are NUL-terminated and live through the call; null parent/menu/param are allowed.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            class_w.as_ptr(),
            title_w.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        eprintln!("CreateWindowExW failed");
        std::process::exit(3);
    }
    // SAFETY: `hwnd` is the window just created by this thread.
    unsafe {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    println!("READY {}", hwnd as usize);
    let end = Instant::now() + Duration::from_secs(secs);
    // SAFETY: MSG is plain old data; all-zero is a valid initial value for PeekMessageW to fill.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while Instant::now() < end {
        // SAFETY: `msg` is a live MSG; this thread owns the window, so pumping its queue is the required handling.
        unsafe {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: destroys the window owned by this thread.
    unsafe {
        DestroyWindow(hwnd);
    }
}
