//! Synthetic capture source: a plain Win32 window rendered with D3D11 (flip-model swap chain, no shaders, no UI toolkit).
//!
//! Every presented frame carries a machine-readable id (see `ids`) and the process records, per frame, the QPC time just
//! before rendering and right after `Present` returns. Modes: animated, static (one frame), resize. The process has a
//! hard deadline, a controlled close, and writes a ready file (HWND, PID, client size, DPI, refresh rate, adapter LUID)
//! so that the capture tool can verify the identity of the window it is about to capture.

#![allow(unsafe_code)] // thin FFI calls over the windows crate; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, RegisterClassExW, SW_SHOW,
    SWP_NOZORDER, SetWindowPos, ShowWindow, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_QUIT,
    WNDCLASSEXW, WS_EX_APPWINDOW, WS_POPUP, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

use crate::gpuinfo;
use crate::ids;

/// Source behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Animated frames at the configured rate.
    Animate,
    /// One frame, then silence.
    Static,
    /// Animated, and the client size alternates between full and 2/3 size every 3 s.
    Resize,
}

/// Configuration of the synthetic source.
#[derive(Debug, Clone)]
pub struct SourceConfig {
    /// Client width in pixels.
    pub width: u32,
    /// Client height in pixels.
    pub height: u32,
    /// Target frame rate.
    pub fps: u32,
    /// Hard deadline in seconds.
    pub duration_s: f64,
    /// Behaviour.
    pub mode: Mode,
    /// LUID (text) of the adapter that renders and presents; `None` = adapter 0.
    pub adapter_luid: Option<String>,
    /// File that receives `key=value` lines once the first frame was presented.
    pub ready_file: PathBuf,
    /// Per-frame CSV log written at exit.
    pub log_file: PathBuf,
    /// Close the window after this many seconds (controlled close of the source during capture).
    pub close_after_s: Option<f64>,
    /// Device name of a monitor (`\\.\DISPLAYn`): make the window a borderless window covering that monitor.
    pub borderless_on_monitor: Option<String>,
    /// Optional timeline of phases (animate?, seconds): while a phase is not animating nothing is presented (the window keeps
    /// its last frame, like a static application). Empty = the mode decides.
    pub phases: Vec<(bool, f64)>,
    /// Deterministic scene drawn instead of the flat colour (Task 006, P01-D); the id strip is still painted on top.
    pub scene: Option<crate::scene::Scene>,
}

/// What the source did.
#[derive(Debug, Clone, Default)]
pub struct SourceSummary {
    /// Frames presented.
    pub presented: u64,
    /// Observed present rate over the run.
    pub presented_fps: f64,
    /// Client size at the end.
    pub client: (u32, u32),
    /// Number of swap-chain resizes performed.
    pub resizes: u32,
}

static CLOSED: AtomicBool = AtomicBool::new(false);

// SAFETY: invoked only by the system as the window procedure registered for this class, with arguments it provides;
// the body touches only the handle it was given and a static atomic.
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            // SAFETY: valid window handle given by the system for this window procedure.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            CLOSED.store(true, Ordering::SeqCst);
            // SAFETY: no preconditions.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: forwards the unchanged arguments of the window procedure.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn qpc() -> i64 {
    let mut v = 0i64;
    // SAFETY: `v` is a live local.
    let _ = unsafe { QueryPerformanceCounter(&mut v) };
    v
}

fn qpc_freq() -> i64 {
    let mut v = 0i64;
    // SAFETY: `v` is a live local.
    let _ = unsafe { QueryPerformanceFrequency(&mut v) };
    v.max(1)
}

fn pump() -> bool {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a live local; the loop drains this thread's queue.
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_QUIT {
            return false;
        }
        // SAFETY: `msg` was filled by PeekMessageW.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    // SAFETY: valid window handle; `r` is a live local.
    let _ = unsafe { GetClientRect(hwnd, &mut r) };
    (
        (r.right - r.left).max(0) as u32,
        (r.bottom - r.top).max(0) as u32,
    )
}

fn set_client_size(
    hwnd: HWND,
    w: u32,
    h: u32,
    style: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE,
    x: i32,
    y: i32,
) {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: w as i32,
        bottom: h as i32,
    };
    // SAFETY: `r` is a live local; valid style/ex-style values.
    let _ = unsafe { AdjustWindowRectEx(&mut r, style, false, WS_EX_APPWINDOW) };
    // SAFETY: valid window handle.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER,
        )
    };
}

fn monitor_rect(device_name: &str) -> Option<(i32, i32, i32, i32)> {
    gpuinfo::enumerate()
        .ok()?
        .into_iter()
        .flat_map(|a| a.outputs)
        .find(|o| o.device_name.eq_ignore_ascii_case(device_name))
        .map(|o| o.rect)
}

fn refresh_hz() -> u32 {
    let mut dm = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: `dm` is a live, initialised DEVMODEW with dmSize set; null device name = primary display.
    if unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() {
        dm.dmDisplayFrequency
    } else {
        0
    }
}

/// Whether the phase timeline animates at lapsed_s (after the last phase: animating).
pub fn phase_animating(phases: &[(bool, f64)], elapsed_s: f64) -> bool {
    let mut t = 0.0;
    for (animate, secs) in phases {
        t += secs;
        if elapsed_s < t {
            return *animate;
        }
    }
    true
}

/// Runs the source until its deadline or until the window is closed.
pub fn run(cfg: &SourceConfig) -> Result<SourceSummary, String> {
    // SAFETY: plain call; failure (already set) is not an error for us.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    let class = w!("MomentForgeSyntheticSource");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wnd_proc),
        lpszClassName: class,
        ..Default::default()
    };
    // SAFETY: `wc` is a live, fully initialised WNDCLASSEXW.
    if unsafe { RegisterClassExW(&wc) } == 0 {
        return Err("RegisterClassExW failed".into());
    }
    let borderless = cfg.borderless_on_monitor.as_deref().and_then(monitor_rect);
    let (x, y, style) = match borderless {
        Some((l, t, _, _)) => (l, t, WS_POPUP),
        // Borderless popup at the desktop origin: the captured window surface then equals the client area, so the id
        // strip (painted at the client origin) sits at (0,0) of every captured frame. A decorated window would add a
        // title bar and borders to the captured size (measured in A02: 1282x759 for a 1280x720 client).
        None => (0, 0, WS_POPUP),
    };
    let (w0, h0) = match borderless {
        Some((l, t, r, b)) => ((r - l) as u32, (b - t) as u32),
        None => (cfg.width, cfg.height),
    };
    // Unique generation of THIS window (QPC xor pid): published in the title and the ready file so that a capture can tell
    // this window from any later window that happens to receive the same handle value (Task 004, A06R).
    let generation = (qpc() as u64) ^ (u64::from(std::process::id()) << 32) ^ 0x4D46_4F52_4745_0001;
    let title = windows::core::HSTRING::from(crate::identity::title_for(generation));
    // SAFETY: valid class name and parameters; no parent, no menu.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            &title,
            style | WS_VISIBLE,
            x,
            y,
            640,
            480,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW: {e}"))?;
    set_client_size(hwnd, w0, h0, style, x, y);
    // SAFETY: valid window handle.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    pump();
    let (mut w, mut h) = client_size(hwnd);

    let adapter =
        gpuinfo::find_adapter(cfg.adapter_luid.as_deref()).map_err(|e| format!("adapter: {e}"))?;
    // SAFETY: valid adapter.
    let desc = unsafe { adapter.GetDesc1() }.map_err(|e| e.to_string())?;
    let (device, ctx, level) =
        gpuinfo::create_device(Some(&adapter)).map_err(|e| format!("D3D11 device: {e}"))?;
    // SAFETY: valid adapter; the parent of an adapter is its factory.
    let factory: IDXGIFactory2 =
        unsafe { adapter.GetParent() }.map_err(|e| format!("factory: {e}"))?;
    let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: w,
        Height: h,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 3,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        ..Default::default()
    };
    // SAFETY: valid factory, device and window; the descriptor is a live local.
    let swap: IDXGISwapChain1 =
        unsafe { factory.CreateSwapChainForHwnd(&device, hwnd, &sc_desc, None, None) }
            .map_err(|e| format!("swap chain: {e}"))?;

    let scene_renderer = match cfg.scene {
        Some(_) => {
            Some(crate::scene::SceneRenderer::new(&device).map_err(|e| format!("scene: {e}"))?)
        }
        None => None,
    };
    let freq = qpc_freq();
    let period_qpc = (freq as f64 / f64::from(cfg.fps.max(1))) as i64;
    let max_log = (f64::from(cfg.fps) * cfg.duration_s) as usize + 2000;
    let mut log: Vec<(u32, i64, i64)> = Vec::with_capacity(max_log.min(2_000_000));
    let mut frame_id: u32 = 0;
    let mut resizes = 0u32;
    let start = Instant::now();
    let t_start_qpc = qpc();
    let mut next = t_start_qpc;
    let mut ready_written = false;
    let mut size_toggle_at = 3.0f64;
    let mut resize_step = 0u32;
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    let mut close_posted_qpc: Option<i64> = None;

    'main: loop {
        if !pump() || CLOSED.load(Ordering::SeqCst) {
            break;
        }
        let el = start.elapsed().as_secs_f64();
        if el >= cfg.duration_s {
            break;
        }
        if let Some(c) = cfg.close_after_s
            && el >= c
        {
            close_posted_qpc.get_or_insert_with(qpc);
            // SAFETY: valid window handle; WM_CLOSE leads to a controlled destroy through the window procedure.
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(hwnd),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        if cfg.mode == Mode::Resize && el >= size_toggle_at && borderless.is_none() {
            // cycle through THREE sizes (full, 2/3, 1/2) so that the resize scenario really sees >= 3 distinct sizes
            resize_step += 1;
            size_toggle_at += 3.0;
            let (nw, nh) = match resize_step % 3 {
                1 => (cfg.width * 2 / 3, cfg.height * 2 / 3),
                2 => (cfg.width / 2, cfg.height / 2),
                _ => (cfg.width, cfg.height),
            };
            set_client_size(hwnd, nw, nh, style, x, y);
        }
        let (cw, ch) = client_size(hwnd);
        if (cw, ch) != (w, h) && cw > 0 && ch > 0 {
            rtv = None;
            // ResizeBuffers fails with DXGI_ERROR_INVALID_CALL while the pipeline still references the back buffers
            // (A05, first run); unbinding everything and flushing releases the deferred references first.
            // SAFETY: valid immediate context used only by this thread.
            unsafe {
                ctx.ClearState();
                ctx.Flush();
            }
            // SAFETY: valid swap chain; no outstanding references to its buffers (the RTV was dropped above).
            if let Err(e) = unsafe {
                swap.ResizeBuffers(
                    0,
                    cw,
                    ch,
                    DXGI_FORMAT_UNKNOWN,
                    windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0),
                )
            } {
                return Err(format!("ResizeBuffers: {e}"));
            }
            (w, h) = (cw, ch);
            resizes += 1;
        }

        // pacing: sleep until ~1 ms before the deadline, spin for the rest
        let now = qpc();
        if now < next {
            let wait_ms = ((next - now) as f64 / freq as f64 * 1000.0) - 1.0;
            if wait_ms > 1.0 {
                std::thread::sleep(Duration::from_secs_f64((wait_ms - 0.5) / 1000.0));
            }
            while qpc() < next {
                std::hint::spin_loop();
            }
        }
        if !cfg.phases.is_empty() && frame_id >= 1 && !phase_animating(&cfg.phases, el) {
            std::thread::sleep(Duration::from_millis(10));
            continue 'main;
        }
        if cfg.mode == Mode::Static && frame_id >= 1 {
            std::thread::sleep(Duration::from_millis(10));
            continue 'main;
        }
        let t_gen = qpc();
        // SAFETY: valid swap chain; buffer 0 is the current back buffer of a flip-model swap chain.
        let back: ID3D11Texture2D =
            unsafe { swap.GetBuffer(0) }.map_err(|e| format!("GetBuffer: {e}"))?;
        // The out parameter is overwritten WITHOUT releasing its previous value, so the previous view must be dropped first.
        // (Found in A05: one leaked view reference per frame pinned the back buffers and made ResizeBuffers fail.)
        rtv = None;
        // SAFETY: valid device and texture.
        unsafe { device.CreateRenderTargetView(&back, None, Some(&mut rtv)) }
            .map_err(|e| format!("RTV: {e}"))?;
        let r = f32::from((frame_id.wrapping_mul(3) % 256) as u8) / 255.0;
        let g = f32::from((frame_id.wrapping_mul(5) % 256) as u8) / 255.0;
        let b = f32::from((frame_id.wrapping_mul(7) % 256) as u8) / 255.0;
        let strip = ids::encode_bgra(frame_id);
        let region = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: (ids::STRIP_W as u32).min(w),
            bottom: (ids::STRIP_H as u32).min(h),
            back: 1,
        };
        if let Some(view) = rtv.as_ref() {
            // SAFETY: valid context, view and texture; the strip buffer holds STRIP_H rows of STRIP_W*4 bytes; when the
            // window is narrower than the strip the box is clipped but the row pitch stays that of the source buffer.
            unsafe {
                match (cfg.scene, scene_renderer.as_ref()) {
                    (Some(sc), Some(rd)) => {
                        rd.render(
                            &ctx,
                            view,
                            w,
                            h,
                            sc,
                            crate::scene::scene_time(sc, u64::from(frame_id), f64::from(cfg.fps)),
                        );
                    }
                    _ => ctx.ClearRenderTargetView(view, &[r, g, b, 1.0]),
                }
                ctx.UpdateSubresource(
                    &back,
                    0,
                    Some(&region),
                    strip.as_ptr().cast(),
                    (ids::STRIP_W * 4) as u32,
                    0,
                );
            }
        }
        // SAFETY: valid swap chain; Present(0) = no vsync wait (pacing is done by this loop).
        let hr = unsafe { swap.Present(0, DXGI_PRESENT(0)) };
        let t_present = qpc();
        if hr.is_err() {
            return Err(format!("Present failed: {hr:?}"));
        }
        if log.len() < log.capacity() {
            log.push((frame_id, t_gen, t_present));
        }
        frame_id = frame_id.wrapping_add(1);
        next += period_qpc;
        if next < t_present - period_qpc * 2 {
            next = t_present; // fell behind: do not burst
        }
        if !ready_written {
            ready_written = true;
            // SAFETY: valid window handle.
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            let txt = format!(
                "hwnd=0x{:X}\npid={}\ngeneration={:016X}\nclient={}x{}\ndpi={}\nrefresh_hz={}\nadapter_luid={}\nadapter_name={}\nfeature_level={}\nmode={:?}\nfps_target={}\nqpc_freq={}\n",
                hwnd.0 as usize,
                // SAFETY: no preconditions.
                unsafe { GetCurrentProcessId() },
                generation,
                w,
                h,
                dpi,
                refresh_hz(),
                gpuinfo::luid_text(desc.AdapterLuid),
                String::from_utf16_lossy(&desc.Description).trim_end_matches('\0'),
                level,
                cfg.mode,
                cfg.fps,
                freq
            );
            std::fs::write(&cfg.ready_file, txt).map_err(|e| format!("ready file: {e}"))?;
        }
    }

    let elapsed = start.elapsed().as_secs_f64().max(1e-6);
    let mut csv = String::from("frame_id,t_gen_qpc,t_present_qpc\n");
    for (id, a, b) in &log {
        csv.push_str(&format!("{id},{a},{b}\n"));
    }
    if let Some(q) = close_posted_qpc {
        // marker line (ignored by the CSV readers): the moment the controlled close of the window was requested
        csv.push_str(&format!("#close_posted_qpc={q}\n"));
    }
    std::fs::write(&cfg.log_file, csv).map_err(|e| format!("log file: {e}"))?;
    let summary = SourceSummary {
        presented: u64::from(frame_id),
        presented_fps: f64::from(frame_id) / elapsed,
        client: (w, h),
        resizes,
    };
    drop(rtv);
    drop(swap);
    // SAFETY: valid window handle if it still exists; failure after a user close is expected and ignored.
    let _ = unsafe { DestroyWindow(hwnd) };
    drop(ctx);
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::phase_animating;

    #[test]
    fn phases_select_animation_static_animation() {
        let ph = [(true, 10.0), (false, 5.0), (true, 10.0)];
        assert!(phase_animating(&ph, 0.0));
        assert!(phase_animating(&ph, 9.99));
        assert!(!phase_animating(&ph, 10.0));
        assert!(!phase_animating(&ph, 14.99));
        assert!(phase_animating(&ph, 15.0));
        assert!(
            phase_animating(&ph, 100.0),
            "after the last phase the source animates"
        );
        assert!(phase_animating(&[], 3.0));
    }
}
