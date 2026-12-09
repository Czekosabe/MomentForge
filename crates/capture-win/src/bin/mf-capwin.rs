//! TEST FIXTURE - never started by the product. Our own animated window, the only kind of source Phase 06-B records.
//!
//! * A borderless, non-activating window (a tool window would be refused by Windows.Graphics.Capture) at a fixed position, with the random nonce in its title. Its picture is exactly its
//!   size: the 32-bit frame number in black/white blocks with an inverted check row (the pattern of `recording_core::synthetic`) under a moving gradient.
//!   `--pattern decoy` draws a different picture (no frame number) so that a recording can be checked for foreign content.
//! * Frame numbers are SEQUENTIAL (0, 1, 2, ...) at `--hz`, painted on an absolute schedule; a late paint is painted late, never skipped. Therefore the
//!   number of frames the window produced is exactly `last_index + 1`, printed on exit, and every gap in a recording is a real loss.
//! * `--script "1500:minimize;3000:restore;5000:resize:800x450;7000:close"` lets the window do things to itself (no input is read from anybody).
//! * It ends on its own after `--seconds` (hard cap 400). Prints `READY pid=.. hwnd=.. nonce=..` when the first picture is painted and a `DONE {json}`.
#![allow(unsafe_code)]

use capture_win::arg_value;
use recording_core::synthetic::fill_bgra;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, ReleaseDC, SetDIBitsToDevice,
};
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassExW, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, ShowWindow, TranslateMessage, WNDCLASSEXW,
    WS_EX_APPWINDOW, WS_POPUP,
};

/// # Safety
/// Only the system calls this, on the thread that owns the window, with the arguments of a message it is delivering.
unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const WM_ERASEBKGND: u32 = 0x0014;
    if msg == WM_ERASEBKGND {
        return 1; // the picture is painted completely by the timer loop
    }
    // SAFETY: forwards the unmodified message to the default window procedure, as every window procedure may.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[derive(Debug, Clone)]
enum Action {
    Minimize,
    Restore,
    Hide,
    Show,
    Resize(i32, i32),
    Close,
}

fn parse_script(s: &str) -> Vec<(u64, Action)> {
    let mut v: Vec<(u64, Action)> = s
        .split(';')
        .filter(|p| !p.is_empty())
        .filter_map(|p| {
            let mut it = p.splitn(3, ':');
            let at: u64 = it.next()?.parse().ok()?;
            let a = match it.next()? {
                "minimize" => Action::Minimize,
                "restore" => Action::Restore,
                "hide" => Action::Hide,
                "show" => Action::Show,
                "close" => Action::Close,
                "resize" => {
                    let (w, h) = it.next()?.split_once('x')?;
                    Action::Resize(w.parse().ok()?, h.parse().ok()?)
                }
                _ => return None,
            };
            Some((at, a))
        })
        .collect();
    v.sort_by_key(|(t, _)| *t);
    v
}

struct Painter {
    hwnd: HWND,
    w: i32,
    h: i32,
    buf: Vec<u8>,
    decoy: bool,
}

impl Painter {
    fn paint(&mut self, index: u32) {
        let (w, h) = (self.w as usize, self.h as usize);
        if self.decoy {
            // no frame number: a loud checkerboard that cannot be mistaken for the pattern of the recorded window
            for y in 0..h {
                for x in 0..w {
                    let on = ((x / 40) + (y / 40) + index as usize / 8).is_multiple_of(2);
                    let p = &mut self.buf[(y * w + x) * 4..(y * w + x) * 4 + 4];
                    p.copy_from_slice(if on {
                        &[255, 0, 255, 255]
                    } else {
                        &[0, 220, 255, 255]
                    });
                }
            }
        } else {
            fill_bgra(&mut self.buf, w, h, index);
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.w,
                biHeight: -self.h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [windows_sys::Win32::Graphics::Gdi::RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };
        // SAFETY: `hwnd` is the window of this thread; the DC is released right below; `buf` holds `w * h * 4` bytes (checked by `resize`) and `bmi`
        // describes exactly that top-down 32-bit bitmap.
        unsafe {
            let dc = GetDC(self.hwnd);
            if !dc.is_null() {
                SetDIBitsToDevice(
                    dc,
                    0,
                    0,
                    self.w as u32,
                    self.h as u32,
                    0,
                    0,
                    0,
                    self.h as u32,
                    self.buf.as_ptr().cast(),
                    &bmi,
                    DIB_RGB_COLORS,
                );
                ReleaseDC(self.hwnd, dc);
            }
        }
    }

    fn resize(&mut self, w: i32, h: i32) {
        let (w, h) = (w.clamp(512, 3840), h.clamp(64, 2160));
        let (w, h) = (w & !1, h & !1);
        // SAFETY: `hwnd` is the window of this thread; plain geometry change without activation.
        unsafe {
            SetWindowPos(
                self.hwnd,
                std::ptr::null_mut(),
                0,
                0,
                w,
                h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.w = w;
        self.h = h;
        self.buf = vec![0u8; (w * h * 4) as usize];
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let nonce = arg_value(&args, "--nonce").unwrap_or_else(|| "0000000000000000".into());
    let num = |k: &str, d: i64| {
        arg_value(&args, k)
            .and_then(|s| s.parse().ok())
            .unwrap_or(d)
    };
    let (w, h) = (num("--w", 1280) as i32, num("--h", 720) as i32);
    let hz = (num("--hz", 30) as u32).clamp(1, 240);
    let seconds = (num("--seconds", 10) as u64).clamp(1, 400);
    let (x, y) = (num("--x", 0) as i32, num("--y", 0) as i32);
    let decoy = arg_value(&args, "--pattern").as_deref() == Some("decoy");
    let script = parse_script(&arg_value(&args, "--script").unwrap_or_default());
    if w < 512 || h < 64 || w % 2 != 0 || h % 2 != 0 || w > 3840 || h > 2160 {
        eprintln!("the window must be 512x64 .. 3840x2160 with even sides");
        std::process::exit(2);
    }
    // SAFETY: plain calls without pointers; both are process-wide settings of THIS process (exact pixel size; 1 ms timer resolution for the schedule).
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        timeBeginPeriod(1);
    }
    // the class is changeable only to test that the recorder refuses a window of another class (default: the class the recorder requires)
    let class = wide(&arg_value(&args, "--class").unwrap_or_else(|| "MfCapWinFixture".into()));
    let title = wide(&format!(
        "MomentForge {} {nonce}",
        if decoy { "decoy" } else { "capwin" }
    ));
    // SAFETY: a null module name asks for the handle of the calling executable.
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    // SAFETY: WNDCLASSEXW is plain old data; all-zero is valid and the needed fields are set right below.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(wnd_proc);
    wc.hInstance = hinst;
    wc.lpszClassName = class.as_ptr();
    // SAFETY: `wc` is fully initialised and `class` (NUL-terminated) outlives the registration.
    if unsafe { RegisterClassExW(&wc) } == 0 {
        eprintln!("RegisterClassExW failed");
        std::process::exit(2);
    }
    // SAFETY: the class was registered above; `class`/`title` are NUL-terminated and live through the call; null parent/menu/param are allowed.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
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
    let mut painter = Painter {
        hwnd,
        w,
        h,
        buf: vec![0u8; (w * h * 4) as usize],
        decoy,
    };
    let t0 = Instant::now();
    let end = Duration::from_secs(seconds);
    let period = Duration::from_secs_f64(1.0 / f64::from(hz));
    let (mut next_index, mut late_ticks, mut max_late_us) = (0u32, 0u64, 0u128);
    let mut script_pos = 0usize;
    let mut closed = false;
    // SAFETY: MSG is plain old data; all-zero is a valid initial value for PeekMessageW to fill.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        // SAFETY: `msg` is a live MSG; this thread owns the window, so pumping its queue is the required handling.
        unsafe {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let now = t0.elapsed();
        if closed || now >= end {
            break;
        }
        while let Some((at, a)) = script.get(script_pos) {
            if now < Duration::from_millis(*at) {
                break;
            }
            // SAFETY: `hwnd` is the window of this thread (or already destroyed by `Close`, in which case `closed` ends the loop).
            unsafe {
                match a {
                    Action::Minimize => {
                        ShowWindow(hwnd, SW_MINIMIZE);
                    }
                    Action::Restore => {
                        ShowWindow(hwnd, SW_RESTORE);
                    }
                    Action::Hide => {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    Action::Show => {
                        ShowWindow(hwnd, SW_SHOW);
                    }
                    Action::Resize(rw, rh) => painter.resize(*rw, *rh),
                    Action::Close => {
                        DestroyWindow(hwnd);
                        closed = true;
                    }
                }
            }
            script_pos += 1;
        }
        if closed {
            break;
        }
        let due = period * next_index;
        if now >= due {
            let late = (now - due).as_micros();
            if late > u128::from(period.as_micros() as u64 / 2) {
                late_ticks += 1;
            }
            max_late_us = max_late_us.max(late);
            painter.paint(next_index);
            if next_index == 0 {
                println!(
                    "READY pid={} hwnd={} nonce={nonce}",
                    std::process::id(),
                    hwnd as usize
                );
            }
            next_index += 1;
        } else {
            let wait = due - now;
            if wait > Duration::from_millis(2) {
                std::thread::sleep(wait - Duration::from_millis(1));
            } else {
                std::hint::spin_loop();
            }
        }
    }
    if !closed {
        // SAFETY: destroys the window owned by this thread.
        unsafe {
            DestroyWindow(hwnd);
        }
    }
    // SAFETY: balances the timeBeginPeriod above.
    unsafe {
        timeEndPeriod(1);
    }
    println!(
        "DONE {{\"painted\":{next_index},\"last_index\":{},\"late_ticks\":{late_ticks},\"max_late_ms\":{:.2},\"hz\":{hz},\"w\":{},\"h\":{}}}",
        i64::from(next_index) - 1,
        max_late_us as f64 / 1000.0,
        painter.w,
        painter.h
    );
}
