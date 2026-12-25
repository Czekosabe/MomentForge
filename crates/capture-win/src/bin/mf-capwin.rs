//! TEST FIXTURE - never started by the product. Our own animated window, the only kind of source Phase 06-B records.
//!
//! * A borderless, non-activating window (a tool window would be refused by Windows.Graphics.Capture) at a fixed position, with the random nonce in its title. Its picture is exactly its
//!   size: the 32-bit frame number in black/white blocks with an inverted check row (the pattern of `recording_core::synthetic`) under a moving gradient.
//!   `--pattern decoy` draws a different picture (no frame number) so that a recording can be checked for foreign content.
//! * Frame numbers are SEQUENTIAL (0, 1, 2, ...) at `--hz`, painted on an absolute schedule; a late paint is painted late, never skipped. Therefore the
//!   number of frames the window produced is exactly `last_index + 1`, printed on exit, and every gap in a recording is a real loss.
//! * `--script "1500:minimize;3000:restore;5000:resize:800x450;7000:close"` lets the window do things to itself (no input is read from anybody).
//!   `recreate` (Task 033, GDI only) destroys the window and creates a new one of the same class and title in the same process (a new handle, the way an
//!   application re-creates its window); its pictures carry a different number range (`--index-base` + 0x0100_0000) and it prints `RECREATED hwnd=..`.
//! * `--index-base N` (Task 033) adds N to every painted picture number, so that the pictures of two test windows can be told apart in a recording.
//! * `--gpu-load N` (Task 055, d3d only): N extra full-size GPU copy round trips per picture (a heavier scene).
//! * It ends on its own after `--seconds` (hard cap 400). Prints `READY pid=.. hwnd=.. nonce=..` when the first picture is painted and a `DONE {json}`.
//! * Task 034 (window picker tests): `--second-window` (GDI only) opens a SECOND window of the same class and the SAME title in the same process, 40 px lower
//!   right, whose pictures carry `--index-base` + 0x0200_0000; it prints `READY2 hwnd=..` and is not affected by `--script`. `--icon` gives the window class
//!   the standard application icon (so that the picker shows an icon).
#![allow(unsafe_code)]

use capture_win::arg_value;
use recording_core::synthetic::{fill_bgra, fill_local_bgra, local_pattern_supported};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HMODULE, HWND as WinHwnd};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_FRAME_STATISTICS, DXGI_PRESENT, DXGI_SCALING_NONE, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2,
    IDXGISwapChain1,
};
use windows::core::Interface;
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
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, IDI_APPLICATION, LoadIconW,
    MSG, PM_REMOVE, PeekMessageW, RegisterClassExW, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, ShowWindow,
    TranslateMessage, WNDCLASSEXW, WS_EX_APPWINDOW, WS_POPUP,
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
    Recreate,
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
                "recreate" => Action::Recreate,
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
    /// the number only in small cells between the rows of the recorder's sparse fingerprint (Task 028 round 3, L-220)
    local: bool,
    /// Task 029 (A/V): `Some(hz)` = a black picture, white during the first tenth of every second (the schedule starts on a whole QPC second)
    flash: Option<u32>,
}

/// The whole QPC second (seconds since the QPC epoch) on which the flash schedule starts (Task 029).
static FLASH_SEC0: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The A/V marker picture (Task 029): white during the first tenth of every second of the schedule, black otherwise - except on the QPC seconds divisible
/// by 5 (the gaps identify the second, as in the clicks of the test-tone generator). True when it was drawn.
fn fill_flash(buf: &mut [u8], index: u32, flash: Option<u32>) -> bool {
    let Some(hz) = flash else { return false };
    let second = FLASH_SEC0.load(std::sync::atomic::Ordering::Relaxed) + u64::from(index / hz);
    let on = index % hz < (hz / 10).max(1) && !second.is_multiple_of(5);
    buf.fill(if on { 255 } else { 0 });
    true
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
        } else if fill_flash(&mut self.buf, index, self.flash) {
        } else if !(self.local && fill_local_bgra(&mut self.buf, w, h, index)) {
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

/// The second, independent way of showing the numbered picture (`--render d3d`, Task 028): a flip-model DXGI swap chain presented with a sync interval of 1.
/// Unlike the GDI path it yields EVIDENCE of presentation: `GetFrameStatistics` reports which present was displayed and when (QPC time of its vertical blank).
struct D3dPainter {
    ctx: ID3D11DeviceContext,
    sc: IDXGISwapChain1,
    w: usize,
    h: usize,
    buf: Vec<u8>,
    last_seen: u32,
    local: bool,
    flash: Option<u32>,
    /// Task 055: extra GPU work of a heavier scene: `load` round trips of a full-size copy between two textures per picture (`--gpu-load N`, 0 = none).
    load: u32,
    scratch: Option<(ID3D11Texture2D, ID3D11Texture2D)>,
}

impl D3dPainter {
    fn new(
        hwnd: HWND,
        w: i32,
        h: i32,
        local: bool,
        flash: Option<u32>,
        load: u32,
    ) -> Result<D3dPainter, String> {
        let levels = [D3D_FEATURE_LEVEL_11_0];
        let mut device: Option<ID3D11Device> = None;
        let mut ctx: Option<ID3D11DeviceContext> = None;
        // SAFETY: all pointers refer to live locals; a null adapter asks for the default hardware adapter.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
        }
        .map_err(|e| format!("D3D11CreateDevice: {e}"))?;
        let (Some(device), Some(ctx)) = (device, ctx) else {
            return Err("no D3D11 device".into());
        };
        let dxgi: IDXGIDevice = device.cast().map_err(|e| format!("IDXGIDevice: {e}"))?;
        // SAFETY: valid DXGI device; the adapter and its factory are plain COM queries.
        let factory: IDXGIFactory2 = unsafe { dxgi.GetAdapter().and_then(|a| a.GetParent()) }
            .map_err(|e| format!("IDXGIFactory2: {e}"))?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w as u32,
            Height: h as u32,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_NONE,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };
        // SAFETY: valid factory, device and window handle of this process; `desc` is a live local.
        let sc =
            unsafe { factory.CreateSwapChainForHwnd(&device, WinHwnd(hwnd), &desc, None, None) }
                .map_err(|e| format!("CreateSwapChainForHwnd: {e}"))?;
        let scratch = if load > 0 {
            let tex_desc = D3D11_TEXTURE2D_DESC {
                Width: w as u32,
                Height: h as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut a: Option<ID3D11Texture2D> = None;
            let mut b: Option<ID3D11Texture2D> = None;
            // SAFETY: valid device and a live descriptor; the outputs are live locals.
            unsafe {
                device
                    .CreateTexture2D(&tex_desc, None, Some(&mut a))
                    .map_err(|e| format!("CreateTexture2D: {e}"))?;
                device
                    .CreateTexture2D(&tex_desc, None, Some(&mut b))
                    .map_err(|e| format!("CreateTexture2D: {e}"))?;
            }
            a.zip(b)
        } else {
            None
        };
        Ok(D3dPainter {
            load,
            scratch,
            ctx,
            sc,
            w: w as usize,
            h: h as usize,
            buf: vec![0u8; (w * h * 4) as usize],
            last_seen: 0,
            local,
            flash,
        })
    }

    /// Draws picture `index` into the back buffer and presents it; returns the present count the swap chain assigned to it.
    fn paint(&mut self, index: u32) -> u32 {
        if fill_flash(&mut self.buf, index, self.flash) {
        } else if !(self.local && fill_local_bgra(&mut self.buf, self.w, self.h, index)) {
            fill_bgra(&mut self.buf, self.w, self.h, index);
        }
        // SAFETY: the back buffer belongs to this swap chain and has exactly `w * h * 4` bytes per `w * 4` row pitch; `buf` holds that many bytes and
        // `UpdateSubresource` copies them before it returns.
        unsafe {
            if let Ok(bb) = self.sc.GetBuffer::<ID3D11Texture2D>(0) {
                self.ctx.UpdateSubresource(
                    &bb,
                    0,
                    None,
                    self.buf.as_ptr().cast(),
                    (self.w * 4) as u32,
                    0,
                );
            }
            if let Some((a, b)) = &self.scratch {
                for _ in 0..self.load {
                    self.ctx.CopyResource(b, a);
                    self.ctx.CopyResource(a, b);
                }
            }
            let _ = self.sc.Present(1, DXGI_PRESENT(0));
            self.sc.GetLastPresentCount().unwrap_or(0)
        }
    }

    /// The statistics of the most recently displayed present, when it is a new one.
    fn poll(&mut self) -> Option<DXGI_FRAME_STATISTICS> {
        let mut st = DXGI_FRAME_STATISTICS::default();
        // SAFETY: valid swap chain; `st` is a live local.
        if unsafe { self.sc.GetFrameStatistics(&mut st) }.is_ok()
            && st.PresentCount != self.last_seen
        {
            self.last_seen = st.PresentCount;
            Some(st)
        } else {
            None
        }
    }
}

/// The compositor's own counters (global, not per window): refresh rate and frames composed/dropped/missed/late. Used only as context of a trace.
fn dwm_line(tag: &str) -> String {
    use windows_sys::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
    // SAFETY: DWM_TIMING_INFO is plain old data; all-zero is valid and `cbSize` is set as the API requires.
    let mut ti: DWM_TIMING_INFO = unsafe { std::mem::zeroed() };
    ti.cbSize = std::mem::size_of::<DWM_TIMING_INFO>() as u32;
    // SAFETY: a null window asks for the global composition timing; `ti` is a live local with its size set.
    let hr = unsafe { DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut ti) };
    if hr != 0 {
        return format!("D,{tag},error,{hr:#x}\n");
    }
    // the struct is packed: the fields are copied out by value (a reference to a packed field would be misaligned)
    let (num, den) = (ti.rateRefresh.uiNumerator, ti.rateRefresh.uiDenominator);
    let (refresh, frame, dropped, missed, late) = (
        ti.cRefresh,
        ti.cFrame,
        ti.cFramesDropped,
        ti.cFramesMissed,
        ti.cFramesLate,
    );
    format!("D,{tag},{num},{den},{refresh},{frame},{dropped},{missed},{late}\n")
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
    // `--repeat N`: every numbered picture is presented N times (evenly spread over its period) - the way a compositor that refreshes faster than the content
    // delivers an UNCHANGED picture again (Task 028 round 2: a controlled reproduction of the 2-3 deliveries per picture seen in the heavy display state);
    // the driver cannot pass options through, so the environment variable `MF_FIXTURE_REPEAT` is read as well
    let repeat = (num(
        "--repeat",
        std::env::var("MF_FIXTURE_REPEAT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1),
    ) as u32)
        .clamp(1, 8);
    let seconds = (num("--seconds", 10) as u64).clamp(1, 400);
    let (x, y) = (num("--x", 0) as i32, num("--y", 0) as i32);
    let mut index_base = u32::try_from(num("--index-base", 0)).unwrap_or(0);
    let pattern = arg_value(&args, "--pattern")
        .or_else(|| std::env::var("MF_FIXTURE_PATTERN").ok())
        .unwrap_or_default();
    let decoy = pattern == "decoy";
    // `--pattern local` (or MF_FIXTURE_PATTERN=local, which the driver sets): the picture number lives only in small cells that the recorder's sparse
    // fingerprint cannot see; everything else is one flat grey (Task 028 round 3, L-220)
    let local = pattern == "local";
    // `--pattern flash` (Task 029, A/V synchronisation): black, white during the first tenth of every second; the schedule starts on a whole QPC second,
    // so picture `k * hz` is due exactly on a whole second of the QPC clock - the moment the test-tone generator starts its click
    let flash = (pattern == "flash").then_some(hz);
    if local && !local_pattern_supported(w as usize, h as usize) {
        eprintln!("the local pattern needs a picture of at least 512 x 256");
        std::process::exit(2);
    }
    let script = parse_script(&arg_value(&args, "--script").unwrap_or_default());
    // `--render gdi|d3d` (default gdi: the source of Task 027) and `--trace <file>`: a bounded log of when every picture was painted/presented
    let use_d3d = arg_value(&args, "--render").as_deref() == Some("d3d");
    let trace_path = arg_value(&args, "--trace");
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
    if args.iter().any(|a| a == "--icon") {
        // SAFETY: a standard system icon (no module handle); the shared handle is never destroyed.
        let icon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
        wc.hIcon = icon;
        wc.hIconSm = icon;
    }
    // SAFETY: `wc` is fully initialised and `class` (NUL-terminated) outlives the registration.
    if unsafe { RegisterClassExW(&wc) } == 0 {
        eprintln!("RegisterClassExW failed");
        std::process::exit(2);
    }
    let create_at = |x: i32, y: i32| -> HWND {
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
        hwnd
    };
    let create = || create_at(x, y);
    let mut hwnd = create();
    let second_window = args.iter().any(|a| a == "--second-window");
    if second_window && use_d3d {
        eprintln!("--second-window is supported by the GDI renderer only");
        std::process::exit(2);
    }
    let mut second = second_window.then(|| Painter {
        hwnd: create_at(x + 40, y + 40),
        w,
        h,
        buf: vec![0u8; (w * h * 4) as usize],
        decoy,
        local,
        flash,
    });
    let mut painter = Painter {
        hwnd,
        w,
        h,
        buf: vec![0u8; (w * h * 4) as usize],
        decoy,
        local,
        flash,
    };
    let mut d3d = if use_d3d {
        match D3dPainter::new(
            hwnd,
            w,
            h,
            local,
            flash,
            num("--gpu-load", 0).clamp(0, 2000) as u32,
        ) {
            Ok(p) => Some(p),
            Err(e) => {
                eprintln!("the d3d renderer could not start: {e}");
                std::process::exit(4);
            }
        }
    } else {
        None
    };
    let mut log = String::new();
    if flash.is_some() {
        // start the schedule on the next whole second of the QPC clock (sleep to 2 ms before it, then wait actively)
        let q = capture_win::clock::qpc_ns();
        let boundary = (q / 1_000_000_000 + 1) * 1_000_000_000;
        let wait = boundary - q;
        if wait > 2_000_000 {
            std::thread::sleep(Duration::from_nanos(wait - 2_000_000));
        }
        while capture_win::clock::qpc_ns() < boundary {
            std::hint::spin_loop();
        }
        FLASH_SEC0.store(
            boundary / 1_000_000_000,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    let t0 = Instant::now();
    let t0_qpc = capture_win::clock::qpc_ns();
    if flash.is_some() {
        println!("FLASH t0_qpc_ns={t0_qpc}");
    }
    let abs = |at: Instant| t0_qpc + u64::try_from(at.duration_since(t0).as_nanos()).unwrap_or(0);
    if trace_path.is_some() {
        log.push_str(&format!(
            "#fixture render={} hz={hz} w={w} h={h} t0_qpc_ns={t0_qpc}\n",
            if use_d3d { "d3d" } else { "gdi" }
        ));
        log.push_str(&dwm_line("start"));
    }
    let end = Duration::from_secs(seconds);
    let period = Duration::from_secs_f64(1.0 / f64::from(hz));
    let (mut next_index, mut late_ticks, mut max_late_us) = (0u32, 0u64, 0u128);
    let mut sub = 0u32;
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
                    Action::Recreate if d3d.is_some() => {
                        eprintln!("recreate is supported by the GDI renderer only; ignored");
                    }
                    Action::Recreate => {
                        DestroyWindow(hwnd);
                        hwnd = create();
                        painter.hwnd = hwnd;
                        index_base = index_base.wrapping_add(0x0100_0000);
                        println!("RECREATED hwnd={}", hwnd as usize);
                    }
                }
            }
            script_pos += 1;
        }
        if closed {
            break;
        }
        let due = period * next_index + period * sub / repeat;
        if now >= due {
            let late = (now - due).as_micros();
            if late > u128::from(period.as_micros() as u64 / 2) {
                late_ticks += 1;
            }
            max_late_us = max_late_us.max(late);
            let started = Instant::now();
            let shown = index_base.wrapping_add(next_index);
            let present_count = match d3d.as_mut() {
                Some(p) => p.paint(shown),
                None => {
                    painter.paint(shown);
                    0
                }
            };
            if let Some(s) = second.as_mut() {
                s.paint(shown.wrapping_add(0x0200_0000));
            }
            if trace_path.is_some() && sub == 0 {
                let finished = Instant::now();
                log.push_str(&format!(
                    "P,{next_index},{},{},{},{present_count}\n",
                    abs(t0 + due),
                    abs(started),
                    abs(finished)
                ));
            }
            if next_index == 0 {
                println!(
                    "READY pid={} hwnd={} nonce={nonce}",
                    std::process::id(),
                    hwnd as usize
                );
                if let Some(s) = &second {
                    println!("READY2 hwnd={}", s.hwnd as usize);
                }
            }
            sub += 1;
            if sub >= repeat {
                sub = 0;
                next_index += 1;
            }
        } else {
            let wait = due - now;
            if let Some(p) = d3d.as_mut() {
                // the presentation evidence is collected while waiting: one record per newly displayed present
                if let Some(st) = p.poll() {
                    log.push_str(&format!(
                        "S,{},{},{},{},{}\n",
                        st.PresentCount,
                        st.PresentRefreshCount,
                        st.SyncRefreshCount,
                        capture_win::clock::ticks_to_ns(st.SyncQPCTime),
                        abs(Instant::now())
                    ));
                }
                std::thread::sleep(Duration::from_micros(400));
            } else if wait > Duration::from_millis(2) {
                std::thread::sleep(wait - Duration::from_millis(1));
            } else {
                std::hint::spin_loop();
            }
        }
    }
    if let Some(path) = &trace_path {
        // the last presents are still on their way to the screen: collect their statistics for a moment, then write the log once
        if let Some(p) = d3d.as_mut() {
            let until = Instant::now() + Duration::from_millis(150);
            while Instant::now() < until {
                if let Some(st) = p.poll() {
                    log.push_str(&format!(
                        "S,{},{},{},{},{}\n",
                        st.PresentCount,
                        st.PresentRefreshCount,
                        st.SyncRefreshCount,
                        capture_win::clock::ticks_to_ns(st.SyncQPCTime),
                        abs(Instant::now())
                    ));
                }
                std::thread::sleep(Duration::from_micros(400));
            }
        }
        log.push_str(&dwm_line("end"));
        if let Err(e) = std::fs::write(path, &log) {
            eprintln!("the trace could not be written: {e}");
        }
    }
    if let Some(s) = &second {
        // SAFETY: the second window was created by this thread and is destroyed once.
        unsafe {
            DestroyWindow(s.hwnd);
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
