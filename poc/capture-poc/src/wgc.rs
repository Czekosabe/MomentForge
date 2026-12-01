//! Windows Graphics Capture of ONE window (our own synthetic source) into D3D11 textures.
//!
//! Design (docs/phases/PHASE_01_P01_A_VIDEO_CAPTURE.md, revised by PHASE_01_P01_AR_CAPTURE_RELIABILITY.md):
//!
//! * the `FrameArrived` callback (free-threaded frame pool) does almost nothing: it takes the frame, stamps it (QPC before
//!   and after reading `SystemRelativeTime`) and hands it to a BOUNDED queue (`try_send`); a full queue closes the frame
//!   immediately and counts a drop;
//! * ONE consumer thread owns the immediate context, the texture pool and the scheduler. Every WGC frame is closed
//!   promptly; when the scheduler is enabled the newest frame is kept as a COPY in an application-owned pooled texture;
//! * per-frame diagnostics are streaming (constant memory): histograms, an O(1) id tracker and an optional frame log that
//!   is written to disk with a line cap. Nothing grows with the session length;
//! * the source is verified by identity (process, HWND, owning PID, published generation), not by `IsWindow` alone; the
//!   session ends with an explicit stop reason; a silent stream is never interpreted as a closed source;
//! * all WinRT/COM resources of a session are owned by [`Capture`], whose `shutdown` is idempotent and also runs on drop.

#![allow(unsafe_code)] // thin FFI calls over the windows crate; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use std::cell::RefCell;
use std::io::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use mf_harness::json::Json;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::{IInspectable, Interface};

use crate::gpuinfo;
use crate::identity::{Loss, SourceIdentity, Watch};
use crate::ids;
use crate::scheduler::{EndReason, Output, Policy, Rate, SchedConfig, Scheduler};
use crate::stream_stats::{Hist, IdTracker};
use crate::texpool::{CopyTimer, Lease, TexPool};

/// How the `GraphicsCaptureItem` of a session is obtained.
///
/// Evidence (docs/phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md §A07): every NEW item leaves one `ALPC Port` handle behind
/// for the life of the process MTA although the item object itself is destroyed (weak-reference check: 16 of 16 freed);
/// reusing the SAME item for repeated sessions leaves nothing behind. Creating the item on another thread (worker, STA)
/// does not change this while an MTA exists, so no such mode exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemMode {
    /// A new item for every session (baseline; reproduces the per-item handle growth).
    Direct,
    /// One item per verified source (identity key), reused by every session of that source and released when the source
    /// identity changes. This is the rule for production use.
    Reuse,
}

/// Frame scheduler settings of a capture run.
#[derive(Debug, Clone, Copy)]
pub struct SchedSpec {
    /// Target rate (frames per second = `num / den`).
    pub rate: Rate,
    /// CFR or VFR placeholder.
    pub policy: Policy,
}

/// WGC run configuration.
#[derive(Debug, Clone)]
pub struct WgcConfig {
    /// Identity of the source (HWND, PID, published generation).
    pub identity: SourceIdentity,
    /// LUID (text) of the adapter on which the capture device is created.
    pub adapter_luid: Option<String>,
    /// Capture duration in seconds.
    pub duration_s: f64,
    /// Frame-pool buffer count (2..=6).
    pub buffers: i32,
    /// Verify frame ids through a 320x8 staging copy (diagnostic path).
    pub verify_ids: bool,
    /// Artificial per-frame (or per-output, with the scheduler) delay of the consumer (overload scenario).
    pub sink_delay_ms: u64,
    /// Capacity of the callback → consumer queue.
    pub queue_cap: usize,
    /// Optional per-frame CSV for the offline comparison (streamed to disk, capped by `frame_log_max_lines`).
    pub frame_log: Option<std::path::PathBuf>,
    /// Maximum number of lines written to the frame log; further frames are counted as `lines_dropped_over_cap`.
    pub frame_log_max_lines: u64,
    /// Test-only fault: `session-start` fails after resources were created (cleanup path), `device` fails before.
    pub inject: Option<String>,
    /// How the capture item is created/reused.
    pub item_mode: ItemMode,
    /// Run the capture thread in a single-threaded apartment and pump its message queue.
    pub sta: bool,
    /// Frame scheduler; `None` = plain capture.
    pub sched: Option<SchedSpec>,
    /// Cooperative cancellation flag (checked between initialisation stages and in the loop).
    pub cancel: Option<Arc<AtomicBool>>,
    /// Test-only: behave as if cancellation arrived when this initialisation stage is reached
    /// (`device`, `item`, `pool`, `session`, `handlers`, `start`).
    pub cancel_at_stage: Option<String>,
    /// Optional per-output-slot CSV (Task 005, A04R2): one row per selected frame and per skipped interval, streamed to
    /// disk and capped by `frame_log_max_lines` (diagnostic mode; the synthetic id is a test aid only).
    pub slot_log: Option<std::path::PathBuf>,
    /// Optional progress counter incremented on every iteration of the capture loop (at least every 50 ms while the loop
    /// runs); a supervisor uses it to tell a busy worker from a hung one.
    pub progress: Option<Arc<AtomicU64>>,
    /// Test-only fault (Task 005, "worker does not respond"): the capture loop stops iterating, ignoring cancellation,
    /// this many milliseconds after the capture started. Never set in normal operation.
    pub test_hang_after_ms: Option<u64>,
    /// Hardware encoding of the scheduler output (Task 006, P01-D); requires the scheduler. `None` = capture only.
    pub encode: Option<crate::encode_pipeline::EncodeSpec>,
}

impl WgcConfig {
    /// A configuration with the defaults used by the scenarios.
    #[must_use]
    pub fn new(identity: SourceIdentity, duration_s: f64) -> Self {
        Self {
            identity,
            adapter_luid: None,
            duration_s,
            buffers: 3,
            verify_ids: true,
            sink_delay_ms: 0,
            queue_cap: 2,
            frame_log: None,
            frame_log_max_lines: 2_000_000,
            inject: None,
            item_mode: ItemMode::Reuse,
            sta: false,
            sched: None,
            cancel: None,
            cancel_at_stage: None,
            slot_log: None,
            progress: None,
            test_hang_after_ms: None,
            encode: None,
        }
    }
}

struct Item {
    frame: Direct3D11CaptureFrame,
    arrived_qpc: i64,
    pre_sys_qpc: i64,
    post_sys_qpc: i64,
    sys_raw_100ns: i64,
    content: (i32, i32),
}

fn qpc() -> i64 {
    let mut v = 0i64;
    // SAFETY: `v` is a live local.
    let _ = unsafe { QueryPerformanceCounter(&mut v) };
    v
}

fn freq() -> i64 {
    let mut v = 0i64;
    // SAFETY: `v` is a live local.
    let _ = unsafe { QueryPerformanceFrequency(&mut v) };
    v.max(1)
}

thread_local! {
    static ITEM_CACHE: RefCell<Option<(SourceIdentity, GraphicsCaptureItem)>> = const { RefCell::new(None) };
}

/// Releases the cached capture item (call when the source is replaced or capture is over for good). Idempotent.
pub fn release_cached_item() {
    ITEM_CACHE.with(|c| *c.borrow_mut() = None);
}

fn create_item_here(hwnd: isize) -> Result<GraphicsCaptureItem, String> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .map_err(|e| format!("interop factory: {e}"))?;
    // SAFETY: valid interop object; the window handle was verified by `Watch::open` just before.
    unsafe { interop.CreateForWindow(HWND(hwnd as *mut core::ffi::c_void)) }
        .map_err(|e| format!("CreateForWindow: {e}"))
}

/// Obtains the capture item for `id` according to `mode`.
fn obtain_item(mode: ItemMode, id: SourceIdentity) -> Result<GraphicsCaptureItem, String> {
    match mode {
        ItemMode::Direct => create_item_here(id.hwnd),
        ItemMode::Reuse => {
            let cached = ITEM_CACHE.with(|c| {
                c.borrow()
                    .as_ref()
                    .filter(|(k, _)| *k == id)
                    .map(|(_, i)| i.clone())
            });
            if let Some(i) = cached {
                return Ok(i);
            }
            // identity changed (or first use): the OLD item is released before the new one is created
            release_cached_item();
            let item = create_item_here(id.hwnd)?;
            ITEM_CACHE.with(|c| *c.borrow_mut() = Some((id, item.clone())));
            Ok(item)
        }
    }
}

/// Owns every WinRT resource of one session; `shutdown` is idempotent and is also called on drop.
struct Capture {
    item: Option<GraphicsCaptureItem>,
    pool: Option<Direct3D11CaptureFramePool>,
    session: Option<GraphicsCaptureSession>,
    frame_token: Option<i64>,
    closed_token: Option<i64>,
    done: bool,
}

impl Capture {
    fn shutdown(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        // 1) stop callbacks reaching us, 2) end the session, 3) close the pool, 4) release the item
        if let (Some(p), Some(t)) = (self.pool.as_ref(), self.frame_token.take()) {
            let _ = p.RemoveFrameArrived(t);
        }
        if let (Some(i), Some(t)) = (self.item.as_ref(), self.closed_token.take()) {
            let _ = i.RemoveClosed(t);
        }
        if let Some(s) = self.session.take() {
            let _ = s.Close();
        }
        if let Some(p) = self.pool.take() {
            let _ = p.Close();
        }
        self.item = None;
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Keeps the process-wide multi-threaded apartment alive for the rest of the process (`CoIncrementMTAUsage`).
///
/// Evidence (Task 004): when the LAST thread of the MTA exits, the MTA is torn down while the WinRT activation factories
/// cached by the bindings still point into it; the next capture session started on a new thread then crashes with an access
/// violation (0xC0000005). Capture threads may therefore come and go only while an anchor keeps the MTA alive. Idempotent.
pub fn keep_process_mta() {
    static ANCHOR: std::sync::Once = std::sync::Once::new();
    if std::env::var_os("MF_NO_MTA_ANCHOR").is_some() {
        return; // experiment switch (Task 004 leak analysis): behave like P01-A
    }
    ANCHOR.call_once(|| {
        // SAFETY: plain call without pointers; the cookie is intentionally never released (process lifetime).
        let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
    });
}
/// Drains the message queue of the calling thread for `dur` (`Duration::ZERO` = one non-blocking pass).
pub fn pump_messages_for(dur: Duration) {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };
    let t0 = Instant::now();
    loop {
        let mut msg = MSG::default();
        // SAFETY: `msg` is a live local; the loop drains only this thread's queue.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: `msg` was filled by PeekMessageW.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if t0.elapsed() >= dur {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Diagnostic only (A07 leak localisation): creates the resources of a WGC session up to `stage` and releases them again.
/// Stages, each including the previous ones: `device`, `winrt-device`, `item`, `pool`, `session`, `handlers`, `start`.
///
/// Suffixes: `+reuse` keeps one item for all cycles; `+pump` drains this thread's message queue for 200 ms afterwards;
/// `+sta` runs the stage on a fresh STA thread; `+thread` on a fresh MTA thread; `+stamain` makes the calling thread an
/// STA (the first call decides).
pub fn probe_stage(cfg: &WgcConfig, stage: &str) -> Result<(), String> {
    keep_process_mta();
    let pump_after = stage.contains("+pump");
    let r = probe_stage_inner(cfg, &stage.replace("+pump", ""));
    resolve_probe_weak();
    if pump_after {
        pump_messages_for(Duration::from_millis(200));
    }
    r
}

thread_local! {
    static PROBE_WEAK: RefCell<Option<windows::Win32::System::WinRT::IWeakReference>> = const { RefCell::new(None) };
}
static PROBE_ITEM_ALIVE: AtomicU64 = AtomicU64::new(0);
static PROBE_ITEM_FREED: AtomicU64 = AtomicU64::new(0);
static PROBE_WEAK_UNSUPPORTED: AtomicU64 = AtomicU64::new(0);

/// Diagnostic: remembers a WinRT weak reference to the probe's item so that `resolve_probe_weak` can tell, after every
/// strong reference was dropped, whether the item object was really destroyed.
fn note_probe_weak(item: &GraphicsCaptureItem) {
    use windows::Win32::System::WinRT::IWeakReferenceSource;
    // SAFETY: valid interface pointer; plain COM call.
    let w = item
        .cast::<IWeakReferenceSource>()
        .and_then(|s| unsafe { s.GetWeakReference() });
    match w {
        Ok(w) => PROBE_WEAK.with(|c| *c.borrow_mut() = Some(w)),
        Err(_) => {
            PROBE_WEAK_UNSUPPORTED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn resolve_probe_weak() {
    let w = PROBE_WEAK.with(|c| c.borrow_mut().take());
    if let Some(w) = w {
        // SAFETY: valid weak reference; Resolve returns a new strong reference or an error when the object is gone.
        match unsafe { w.Resolve::<GraphicsCaptureItem>() } {
            Ok(_) => PROBE_ITEM_ALIVE.fetch_add(1, Ordering::Relaxed),
            Err(_) => PROBE_ITEM_FREED.fetch_add(1, Ordering::Relaxed),
        };
    }
}

/// `(item still alive after all references were dropped, item destroyed, weak references unsupported)`.
#[must_use]
pub fn probe_weak_counters() -> (u64, u64, u64) {
    (
        PROBE_ITEM_ALIVE.load(Ordering::Relaxed),
        PROBE_ITEM_FREED.load(Ordering::Relaxed),
        PROBE_WEAK_UNSUPPORTED.load(Ordering::Relaxed),
    )
}

fn probe_stage_inner(cfg: &WgcConfig, stage: &str) -> Result<(), String> {
    if stage.contains("+sta") && !stage.contains("+stamain") {
        let (cfg2, stage2) = (cfg.clone(), stage.replace("+sta", ""));
        return std::thread::spawn(move || {
            use windows::Win32::System::WinRT::RO_INIT_SINGLETHREADED;
            // SAFETY: plain call on a fresh thread; this thread stays in its own STA for its whole life.
            unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }
                .map_err(|e| format!("RoInitialize STA: {e}"))?;
            let r = probe_stage_body(&cfg2, &stage2);
            pump_messages_for(Duration::from_millis(200));
            r
        })
        .join()
        .unwrap_or_else(|_| Err("sta thread panicked".into()));
    }
    if stage.contains("+thread") {
        let (cfg2, stage2) = (cfg.clone(), stage.replace("+thread", ""));
        return std::thread::spawn(move || {
            // SAFETY: plain call on a fresh thread.
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
                .map_err(|e| format!("RoInitialize: {e}"))?;
            probe_stage_body(&cfg2, &stage2)
        })
        .join()
        .unwrap_or_else(|_| Err("worker thread panicked".into()));
    }
    if stage.contains("+stamain") {
        use windows::Win32::System::WinRT::RO_INIT_SINGLETHREADED;
        // SAFETY: plain call; an already initialised apartment of the same kind is fine.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }
            .map_err(|e| format!("RoInitialize STA main: {e}"))?;
        let r = probe_stage_body(cfg, &stage.replace("+stamain", ""));
        pump_messages_for(Duration::from_millis(200));
        return r;
    }
    // SAFETY: plain call; multi-threaded apartment for the free-threaded frame pool.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|e| format!("RoInitialize: {e}"))?;
    probe_stage_body(cfg, stage)
}

fn probe_stage_body(cfg: &WgcConfig, stage: &str) -> Result<(), String> {
    let adapter =
        gpuinfo::find_adapter(cfg.adapter_luid.as_deref()).map_err(|e| format!("adapter: {e}"))?;
    let (device, _ctx, _) =
        gpuinfo::create_device(Some(&adapter)).map_err(|e| format!("D3D11 device: {e}"))?;
    if stage == "device" {
        return Ok(());
    }
    let dxgi: IDXGIDevice = device.cast().map_err(|e| e.to_string())?;
    // SAFETY: valid DXGI device.
    let d3d: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .and_then(|i| i.cast())
        .map_err(|e| format!("WinRT device: {e}"))?;
    if stage == "winrt-device" {
        return Ok(());
    }
    let reuse = stage.ends_with("+reuse");
    let stage = stage.trim_end_matches("+reuse");
    let item = if reuse {
        obtain_item(ItemMode::Reuse, cfg.identity)?
    } else {
        let i = create_item_here(cfg.identity.hwnd)?;
        note_probe_weak(&i);
        i
    };
    if stage == "item" {
        return Ok(());
    }
    let size = item.Size().map_err(|e| e.to_string())?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &d3d,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        3,
        size,
    )
    .map_err(|e| format!("CreateFreeThreaded: {e}"))?;
    if stage == "pool" {
        let _ = pool.Close();
        return Ok(());
    }
    let session = pool
        .CreateCaptureSession(&item)
        .map_err(|e| format!("CreateCaptureSession: {e}"))?;
    if stage == "session" {
        let _ = session.Close();
        let _ = pool.Close();
        return Ok(());
    }
    let h = TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(|_, _| Ok(()));
    let t1 = pool.FrameArrived(&h).map_err(|e| e.to_string())?;
    let t2 = item
        .Closed(&TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(|_, _| Ok(())))
        .map_err(|e| e.to_string())?;
    if stage == "handlers" {
        let _ = pool.RemoveFrameArrived(t1);
        let _ = item.RemoveClosed(t2);
        let _ = session.Close();
        let _ = pool.Close();
        return Ok(());
    }
    session.StartCapture().map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(150));
    let _ = pool.RemoveFrameArrived(t1);
    let _ = item.RemoveClosed(t2);
    if stage == "start" {
        let _ = session.Close();
        let _ = pool.Close();
        return Ok(());
    }
    // stage `frames`: frames really flow and are taken, read and closed by a callback (like the real pipeline)
    let h2 = TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(|sender, _| {
        if let Some(p) = sender.as_ref() {
            while let Ok(f) = p.TryGetNextFrame() {
                let _ = f.SystemRelativeTime();
                let _ = f.ContentSize();
                let _ = f.Close();
            }
        }
        Ok(())
    });
    let t3 = pool.FrameArrived(&h2).map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(400));
    let _ = pool.RemoveFrameArrived(t3);
    let _ = session.Close();
    let _ = pool.Close();
    Ok(())
}

/// Optional capped, streaming frame log (constant memory; the cap bounds the file size).
struct FrameLog {
    w: Option<std::io::BufWriter<std::fs::File>>,
    max_lines: u64,
    lines: u64,
    dropped: u64,
}

impl FrameLog {
    fn open(path: Option<&std::path::Path>, max_lines: u64, header: &str) -> Result<Self, String> {
        let w = match path {
            Some(p) => {
                let f = std::fs::File::create(p).map_err(|e| format!("frame log: {e}"))?;
                let mut w = std::io::BufWriter::with_capacity(64 * 1024, f);
                writeln!(w, "{header}").map_err(|e| format!("frame log: {e}"))?;
                Some(w)
            }
            None => None,
        };
        Ok(Self {
            w,
            max_lines,
            lines: 0,
            dropped: 0,
        })
    }

    fn line(&mut self, text: &str) {
        let Some(w) = self.w.as_mut() else { return };
        if self.lines >= self.max_lines {
            self.dropped += 1;
            return;
        }
        if writeln!(w, "{text}").is_ok() {
            self.lines += 1;
        } else {
            self.dropped += 1;
        }
    }

    fn finish(&mut self) -> Result<(), String> {
        match self.w.as_mut() {
            Some(w) => w.flush().map_err(|e| format!("frame log: {e}")),
            None => Ok(()),
        }
    }
}

fn early_report(cfg: &WgcConfig, stage: &str) -> Json {
    Json::obj([
        ("method", Json::str("WindowsGraphicsCapture")),
        (
            "stop_reason",
            Json::str(format!("cancelled_during_init:{stage}")),
        ),
        ("frames_processed", Json::UInt(0)),
        ("callbacks_frames_arrived", Json::UInt(0)),
        ("frames_live_at_end", Json::Num(0.0)),
        ("item_mode", Json::str(format!("{:?}", cfg.item_mode))),
    ])
}

fn cancelled(cfg: &WgcConfig) -> bool {
    cfg.cancel
        .as_ref()
        .is_some_and(|c| c.load(Ordering::SeqCst))
        || mf_harness::win::cancel_requested()
}

fn stage_cancel(cfg: &WgcConfig, stage: &str) -> bool {
    cfg.cancel_at_stage.as_deref() == Some(stage) || cancelled(cfg)
}

/// Runs one capture session and returns its report. All COM/WinRT resources are released before returning.
#[allow(clippy::too_many_lines)] // one linear session: initialise, run the loop, shut down, report
pub fn run(cfg: &WgcConfig) -> Result<Json, String> {
    keep_process_mta();
    let init = if cfg.sta {
        windows::Win32::System::WinRT::RO_INIT_SINGLETHREADED
    } else {
        RO_INIT_MULTITHREADED
    };
    // SAFETY: plain call; the free-threaded frame pool does not depend on the apartment kind of the calling thread.
    unsafe { RoInitialize(init) }.map_err(|e| format!("RoInitialize: {e}"))?;
    if !GraphicsCaptureSession::IsSupported().map_err(|e| format!("IsSupported: {e}"))? {
        return Err("GraphicsCaptureSession.IsSupported() = false".into());
    }
    // Identity first: nothing is created for a window that is not the one we were told about.
    let watch = Watch::open(cfg.identity)?;
    if cfg.inject.as_deref() == Some("device") {
        return Err("injected fault: device creation".into());
    }
    if stage_cancel(cfg, "device") {
        return Ok(early_report(cfg, "device"));
    }
    let adapter =
        gpuinfo::find_adapter(cfg.adapter_luid.as_deref()).map_err(|e| format!("adapter: {e}"))?;
    // SAFETY: valid adapter.
    let adesc = unsafe { adapter.GetDesc1() }.map_err(|e| e.to_string())?;
    let (device, ctx, level) =
        gpuinfo::create_device(Some(&adapter)).map_err(|e| format!("D3D11 device: {e}"))?;
    let dxgi: IDXGIDevice = device.cast().map_err(|e| e.to_string())?;
    // SAFETY: valid DXGI device.
    let d3d: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .and_then(|i| i.cast())
        .map_err(|e| format!("WinRT device: {e}"))?;

    if stage_cancel(cfg, "item") {
        return Ok(early_report(cfg, "item"));
    }
    let item = obtain_item(cfg.item_mode, cfg.identity)?;
    let mut size = item.Size().map_err(|e| e.to_string())?;
    let fmt = DirectXPixelFormat::B8G8R8A8UIntNormalized;
    let buffers = cfg.buffers.clamp(2, 6);
    let mut cap = Capture {
        item: Some(item.clone()),
        pool: None,
        session: None,
        frame_token: None,
        closed_token: None,
        done: false,
    };
    if stage_cancel(cfg, "pool") {
        return Ok(early_report(cfg, "pool"));
    }
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&d3d, fmt, buffers, size)
        .map_err(|e| format!("CreateFreeThreaded: {e}"))?;
    cap.pool = Some(pool.clone());
    if stage_cancel(cfg, "session") {
        return Ok(early_report(cfg, "session"));
    }
    let session = pool
        .CreateCaptureSession(&item)
        .map_err(|e| format!("CreateCaptureSession: {e}"))?;
    let _ = session.SetIsCursorCaptureEnabled(false);
    cap.session = Some(session.clone());

    let freq = freq();
    let arrived = Arc::new(AtomicU64::new(0));
    let dropped_full = Arc::new(AtomicU64::new(0));
    let closed = Arc::new(AtomicBool::new(false));
    let live = Arc::new(AtomicI64::new(0));
    let max_live = Arc::new(AtomicI64::new(0));
    let (tx, rx) = sync_channel::<Item>(cfg.queue_cap.clamp(1, 16));

    if stage_cancel(cfg, "handlers") {
        return Ok(early_report(cfg, "handlers"));
    }
    let (a2, d2, l2, m2) = (
        arrived.clone(),
        dropped_full.clone(),
        live.clone(),
        max_live.clone(),
    );
    let handler =
        TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |sender, _| {
            if let Some(pool) = sender.as_ref() {
                while let Ok(frame) = pool.TryGetNextFrame() {
                    let now = qpc();
                    a2.fetch_add(1, Ordering::Relaxed);
                    let l = l2.fetch_add(1, Ordering::Relaxed) + 1;
                    m2.fetch_max(l, Ordering::Relaxed);
                    let pre = qpc();
                    let sys_raw = frame.SystemRelativeTime().map(|t| t.Duration).unwrap_or(0);
                    let post = qpc();
                    let content = frame
                        .ContentSize()
                        .map(|s| (s.Width, s.Height))
                        .unwrap_or((0, 0));
                    let it = Item {
                        frame,
                        arrived_qpc: now,
                        pre_sys_qpc: pre,
                        post_sys_qpc: post,
                        sys_raw_100ns: sys_raw,
                        content,
                    };
                    match tx.try_send(it) {
                        Ok(()) => {}
                        Err(TrySendError::Full(it) | TrySendError::Disconnected(it)) => {
                            let _ = it.frame.Close();
                            l2.fetch_sub(1, Ordering::Relaxed);
                            d2.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
            Ok(())
        });
    cap.frame_token = Some(
        pool.FrameArrived(&handler)
            .map_err(|e| format!("FrameArrived: {e}"))?,
    );
    let c2 = closed.clone();
    cap.closed_token = Some(
        item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                c2.store(true, Ordering::SeqCst);
                Ok(())
            }),
        )
        .map_err(|e| format!("Closed: {e}"))?,
    );

    // staging texture for the diagnostic id read-back
    let staging = if cfg.verify_ids {
        let d = D3D11_TEXTURE2D_DESC {
            Width: ids::STRIP_W as u32,
            Height: ids::STRIP_H as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut t: Option<ID3D11Texture2D> = None;
        // SAFETY: valid device; `d` and `t` are live locals.
        unsafe { device.CreateTexture2D(&d, None, Some(&mut t)) }
            .map_err(|e| format!("staging texture: {e}"))?;
        t
    } else {
        None
    };

    // scheduler + application-owned texture pool (max 4 textures: newest frame + frame in hand + slack)
    let tex_pool = cfg.sched.map(|_| TexPool::new(&device, 4));
    let mut copy_timer = cfg.sched.and_then(|_| CopyTimer::new(&device, 30));
    let mut sched: Option<Scheduler<Lease>> = cfg.sched.map(|s| {
        Scheduler::new(SchedConfig {
            rate: s.rate,
            qpc_freq: freq,
            policy: s.policy,
        })
    });

    if cfg.inject.as_deref() == Some("session-start") {
        // cleanup path under test: `cap` (and everything else) is released by RAII when we return
        return Err("injected fault: session start (resources were released)".into());
    }
    if stage_cancel(cfg, "start") {
        return Ok(early_report(cfg, "start"));
    }

    // hardware encoder (no software fallback: a failure here ends the session before the capture starts)
    let mut encoder = match cfg.encode.clone() {
        Some(mut spec) => {
            if sched.is_none() {
                return Err("encoding requires the frame scheduler (--sched-fps)".into());
            }
            spec.vendor_id = adesc.VendorId;
            spec.luid = Some((adesc.AdapterLuid.HighPart, adesc.AdapterLuid.LowPart));
            Some(crate::encode_pipeline::EncodePipeline::new(
                spec,
                &device,
                &ctx,
                (size.Width.max(0) as u32, size.Height.max(0) as u32),
            )?)
        }
        None => None,
    };

    let t0 = Instant::now();
    session
        .StartCapture()
        .map_err(|e| format!("StartCapture: {e}"))?;
    let start_qpc = qpc();

    // ---- streaming metrics (constant memory) ----
    let ms = |ticks: i64| ticks as f64 * 1000.0 / freq as f64;
    let mut arr_int = Hist::millis();
    let mut sys_int = Hist::millis();
    let mut latency = Hist::millis(); // arrival - SystemRelativeTime (negative = timestamp is LATER than the callback)
    let mut sys_read = Hist::millis();
    let mut diag_ms = Hist::millis();
    let mut handle_ms = Hist::millis();
    let mut copy_submit_ms = Hist::millis();
    let mut ids_all = IdTracker::default();
    let mut ids_selected = IdTracker::default();
    let mut slot_age = Hist::millis();
    let mut tick_late = Hist::millis();
    // per-iteration stage costs (Task 007, AMD diagnosis): wait for a frame / frame handling / encoder poll / scheduler tick + encode
    let mut st_recv = Hist::millis();
    let mut st_poll = Hist::millis();
    let mut st_tick = Hist::millis();
    let mut st_busy = Hist::millis();
    let (mut long_total, mut long_handle, mut long_poll, mut long_tick) = (0u64, 0u64, 0u64, 0u64);
    let mut prev_arr: Option<i64> = None;
    let mut prev_sys: Option<i64> = None;
    let mut last_pts: Option<u64> = None;
    let mut pts_violations = 0u64;
    let mut max_skip_run = 0u64;
    let mut pool_exhausted_frames = 0u64;
    let mut frames = 0u64;
    let mut resizes = 0u32;
    let mut sizes_seen: Vec<String> = vec![format!("{}x{}", size.Width, size.Height)];
    let mut first_frame_ms: Option<f64> = None;
    let mut closed_seen_ms: Option<f64> = None;
    let mut loss: Option<(Loss, f64, i64)> = None; // (kind, ms since start, qpc at detection)
    let mut event_detect_qpc: Option<i64> = None;
    let mut wrong_size = 0u64;
    let mut log = FrameLog::open(
        cfg.frame_log.as_deref(),
        cfg.frame_log_max_lines,
        "arrival_qpc,system_relative_qpc,frame_id,sys_raw_100ns,pre_sys_qpc,post_sys_qpc,content_w,content_h",
    )?;
    let mut slot_log = FrameLog::open(
        cfg.slot_log.as_deref(),
        cfg.frame_log_max_lines,
        "rec,slot,pts_ns,slot_start_qpc,kind,id,aux",
    )?;
    let deadline = Duration::from_secs_f64(cfg.duration_s);
    let mut last_watch = Instant::now();
    let mut stop_reason = "duration_elapsed".to_string();
    let stop_detect_qpc: i64; // assigned on every path that leaves the loop

    loop {
        if let Some(p) = cfg.progress.as_ref() {
            p.fetch_add(1, Ordering::Relaxed);
        }
        if cfg
            .test_hang_after_ms
            .is_some_and(|ms| t0.elapsed() >= Duration::from_millis(ms))
        {
            // injected fault: the loop is stuck (no progress, cancellation ignored) until the process is terminated
            loop {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if cancelled(cfg) {
            stop_reason = "cancelled".into();
            stop_detect_qpc = qpc();
            break;
        }
        let el = t0.elapsed();
        if el >= deadline {
            stop_detect_qpc = qpc();
            break;
        }
        let now_ms = el.as_secs_f64() * 1000.0;
        if closed.load(Ordering::SeqCst) {
            closed_seen_ms.get_or_insert(now_ms);
            event_detect_qpc = Some(qpc());
            stop_reason = "source_closed_event".into();
            stop_detect_qpc = qpc();
            break;
        }
        if last_watch.elapsed() >= Duration::from_millis(50) {
            last_watch = Instant::now();
            if let Err(l) = watch.check() {
                let q = qpc();
                loss = Some((l, now_ms, q));
                stop_reason = l.as_str().into();
                stop_detect_qpc = q;
                break;
            }
        }
        if cfg.sta {
            pump_messages_for(Duration::ZERO);
        }
        let wait = match sched.as_ref().and_then(Scheduler::next_deadline) {
            Some(dl) => Duration::from_secs_f64((ms(dl - qpc()) / 1000.0).clamp(0.0, 0.02)),
            None => Duration::from_millis(if cfg.sta { 20 } else { 50 }),
        };
        let mut seg_handle = 0.0f64;
        let r0 = Instant::now();
        let recv_res = rx.recv_timeout(wait);
        st_recv.add(r0.elapsed().as_secs_f64() * 1e3);
        match recv_res {
            Ok(it) => {
                let h0 = Instant::now();
                first_frame_ms.get_or_insert(t0.elapsed().as_secs_f64() * 1000.0);
                frames += 1;
                let sys_qpc = (i128::from(it.sys_raw_100ns) * i128::from(freq) / 10_000_000) as i64;
                if let Some(p) = prev_arr {
                    arr_int.add(ms(it.arrived_qpc - p));
                }
                if let Some(p) = prev_sys {
                    sys_int.add(ms(sys_qpc - p));
                }
                prev_arr = Some(it.arrived_qpc);
                prev_sys = Some(sys_qpc);
                latency.add(ms(it.arrived_qpc - sys_qpc));
                sys_read.add(ms(it.post_sys_qpc - it.pre_sys_qpc));
                if cfg.sink_delay_ms > 0 && sched.is_none() {
                    std::thread::sleep(Duration::from_millis(cfg.sink_delay_ms));
                }
                if it.content != (size.Width, size.Height) && it.content.0 > 0 && it.content.1 > 0 {
                    size = SizeInt32 {
                        Width: it.content.0,
                        Height: it.content.1,
                    };
                    if pool.Recreate(&d3d, fmt, buffers, size).is_ok() {
                        resizes += 1;
                        if sizes_seen.len() < 64 {
                            sizes_seen.push(format!("{}x{}", size.Width, size.Height));
                        }
                    }
                }
                // texture of the frame (needed for the id strip and for the pooled copy)
                let tex = if staging.is_some() || tex_pool.is_some() {
                    it.frame
                        .Surface()
                        .and_then(|s| s.cast::<IDirect3DDxgiInterfaceAccess>())
                        .and_then(|a| {
                            // SAFETY: valid interface; the requested interface is the documented texture of a capture surface.
                            unsafe { a.GetInterface::<ID3D11Texture2D>() }
                        })
                        .ok()
                } else {
                    None
                };
                let mut tex_size = (0u32, 0u32);
                if let Some(t) = tex.as_ref() {
                    let mut td = D3D11_TEXTURE2D_DESC::default();
                    // SAFETY: valid texture; `td` is a live local.
                    unsafe { t.GetDesc(&mut td) };
                    tex_size = (td.Width, td.Height);
                }
                let mut id = None;
                if let (Some(stg), Some(tex)) = (staging.as_ref(), tex.as_ref()) {
                    let d0 = Instant::now();
                    if tex_size.0 < ids::STRIP_W as u32 || tex_size.1 < ids::STRIP_H as u32 {
                        wrong_size += 1;
                    } else {
                        let bx = D3D11_BOX {
                            left: 0,
                            top: 0,
                            front: 0,
                            right: ids::STRIP_W as u32,
                            bottom: ids::STRIP_H as u32,
                            back: 1,
                        };
                        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                        // SAFETY: valid context/textures; the box lies inside both resources; Map/Unmap are paired and
                        // only this thread uses the immediate context.
                        unsafe {
                            ctx.CopySubresourceRegion(stg, 0, 0, 0, 0, tex, 0, Some(&bx));
                            if ctx.Map(stg, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_ok() {
                                let len =
                                    m.RowPitch as usize * (ids::STRIP_H - 1) + ids::STRIP_W * 4;
                                let data = std::slice::from_raw_parts(m.pData.cast::<u8>(), len);
                                id = ids::decode_bgra(data, m.RowPitch as usize);
                                ctx.Unmap(stg, 0);
                            }
                        }
                    }
                    diag_ms.add(d0.elapsed().as_secs_f64() * 1e3);
                }
                ids_all.record(id);
                log.line(&format!(
                    "{},{},{},{},{},{},{},{}",
                    it.arrived_qpc,
                    sys_qpc,
                    id.map_or("NA".into(), |v| v.to_string()),
                    it.sys_raw_100ns,
                    it.pre_sys_qpc,
                    it.post_sys_qpc,
                    it.content.0,
                    it.content.1
                ));
                // scheduler path: keep the newest frame as an application-owned copy, then close the WGC frame
                if let (Some(s), Some(tp), Some(src)) =
                    (sched.as_mut(), tex_pool.as_ref(), tex.as_ref())
                    && tex_size.0 > 0
                {
                    if let Some(mut lease) = tp.acquire(tex_size) {
                        let timed = copy_timer.as_mut().is_some_and(|t| t.start(&ctx));
                        let c0 = Instant::now();
                        // SAFETY: valid context and textures of identical size/format created on the same device; only
                        // this thread uses the immediate context.
                        unsafe { ctx.CopyResource(lease.texture(), src) };
                        copy_submit_ms.add(c0.elapsed().as_secs_f64() * 1e3);
                        if timed && let Some(t) = copy_timer.as_ref() {
                            t.stop(&ctx);
                        }
                        lease.id = id;
                        let content = (it.content.0.max(0) as u32, it.content.1.max(0) as u32);
                        // a rejected frame (late/duplicate/after end) is simply dropped here, returning its texture
                        let _ = s.push(Rc::new(lease), it.arrived_qpc, content, None, None);
                    } else {
                        pool_exhausted_frames += 1;
                    }
                }
                let _ = it.frame.Close();
                live.fetch_sub(1, Ordering::Relaxed);
                handle_ms.add(h0.elapsed().as_secs_f64() * 1e3);
                seg_handle = h0.elapsed().as_secs_f64() * 1e3;
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        }
        if let Some(t) = copy_timer.as_mut() {
            t.poll(&ctx);
        }
        let p0 = Instant::now();
        if let Some(e) = encoder.as_mut() {
            e.poll();
        }
        let seg_poll = p0.elapsed().as_secs_f64() * 1e3;
        st_poll.add(seg_poll);
        let tick0 = Instant::now();
        if let Some(s) = sched.as_mut() {
            let now = qpc();
            for out in s.tick(now) {
                match out {
                    Output::Frame(sel) => {
                        if last_pts.is_some_and(|p| sel.pts_ns <= p) {
                            pts_violations += 1;
                        }
                        last_pts = Some(sel.pts_ns);
                        slot_age.add(ms(sel.age_ticks));
                        if let Some(st) = s.slot_start_qpc(sel.slot) {
                            tick_late.add(ms(now - st));
                        }
                        ids_selected.record(sel.frame.id);
                        if let Some(e) = encoder.as_mut() {
                            e.on_frame(sel.frame.texture(), sel.pts_ns, sel.size);
                        }
                        slot_log.line(&format!(
                            "F,{},{},{},{},{},{}",
                            sel.slot,
                            sel.pts_ns,
                            s.slot_start_qpc(sel.slot).unwrap_or(0),
                            if sel.kind == crate::scheduler::Kind::New {
                                'N'
                            } else {
                                'R'
                            },
                            sel.frame.id.map_or("NA".into(), |v| v.to_string()),
                            sel.age_ticks
                        ));
                        if cfg.sink_delay_ms > 0 {
                            std::thread::sleep(Duration::from_millis(cfg.sink_delay_ms));
                        }
                    }
                    Output::Skipped { first_slot, count } => {
                        max_skip_run = max_skip_run.max(count);
                        slot_log.line(&format!(
                            "S,{first_slot},0,{},-,NA,{count}",
                            s.slot_start_qpc(first_slot).unwrap_or(0)
                        ));
                    }
                    Output::Ended(_) => {}
                }
            }
        }
        let seg_tick = tick0.elapsed().as_secs_f64() * 1e3;
        st_tick.add(seg_tick);
        let busy = seg_handle + seg_poll + seg_tick;
        st_busy.add(busy);
        if busy > 8.0 {
            long_total += 1;
            if seg_handle >= seg_poll && seg_handle >= seg_tick {
                long_handle += 1;
            } else if seg_poll >= seg_tick {
                long_poll += 1;
            } else {
                long_tick += 1;
            }
        }
    }
    let stop_qpc = qpc();
    let shutdown_t0 = Instant::now();
    if let Some(e) = encoder.as_mut() {
        e.finish(); // drain: every accepted frame yields its packet before the resources are released
    }

    // controlled stop: end the scheduler, then release callbacks/session/pool exactly once, then drain the queue
    if let Some(s) = sched.as_mut() {
        s.finish(match stop_reason.as_str() {
            "duration_elapsed" => EndReason::Duration,
            "cancelled" => EndReason::Cancelled,
            _ => EndReason::SourceClosed,
        });
        let _ = s.tick(stop_qpc);
    }
    cap.shutdown();
    let mut drained = 0u64;
    while let Ok(it) = rx.try_recv() {
        let _ = it.frame.Close();
        live.fetch_sub(1, Ordering::Relaxed);
        drained += 1;
    }
    drop(rx);
    drop(staging);
    drop(handler);
    let sched_json = sched.as_ref().map(Scheduler::stats_json);
    drop(sched); // releases the newest frame lease
    let (pool_stats, pool_alive, pool_leased) = tex_pool
        .as_ref()
        .map_or((None, 0, 0), |p| (Some(p.stats()), p.alive(), p.leased()));
    let shutdown_ms = shutdown_t0.elapsed().as_secs_f64() * 1e3;
    log.finish()?;
    slot_log.finish()?;
    let live_at_end = live.load(Ordering::Relaxed);
    let measured_s = ms(stop_qpc - start_qpc) / 1000.0;

    let loss_json = match loss {
        Some((l, at_ms, q)) => Json::obj([
            ("kind", Json::str(l.as_str())),
            ("detected_at_ms", Json::Num(at_ms)),
            ("detected_qpc", Json::Num(q as f64)),
            ("detail", Json::str(format!("{l:?}"))),
        ]),
        None => Json::Null,
    };
    let mut fields: Vec<(String, Json)> = vec![
        ("method".into(), Json::str("WindowsGraphicsCapture")),
        (
            "capture_adapter_luid".into(),
            Json::str(gpuinfo::luid_text(adesc.AdapterLuid)),
        ),
        (
            "capture_adapter_name".into(),
            Json::str(String::from_utf16_lossy(&adesc.Description).trim_end_matches('\0')),
        ),
        ("d3d_feature_level".into(), Json::str(level)),
        (
            "item_mode".into(),
            Json::str(format!("{:?}", cfg.item_mode)),
        ),
        (
            "apartment".into(),
            Json::str(if cfg.sta { "STA+pump" } else { "MTA" }),
        ),
        ("pool_buffers".into(), Json::UInt(buffers as u64)),
        ("queue_capacity".into(), Json::UInt(cfg.queue_cap as u64)),
        ("verify_ids".into(), Json::Bool(cfg.verify_ids)),
        ("sink_delay_ms".into(), Json::UInt(cfg.sink_delay_ms)),
        ("start_qpc".into(), Json::Num(start_qpc as f64)),
        ("stop_qpc".into(), Json::Num(stop_qpc as f64)),
        ("stop_detect_qpc".into(), Json::Num(stop_detect_qpc as f64)),
        ("qpc_freq".into(), Json::Num(freq as f64)),
        ("measured_s".into(), Json::Num(measured_s)),
        ("stop_reason".into(), Json::Str(stop_reason)),
        ("source_loss".into(), loss_json),
        (
            "callbacks_frames_arrived".into(),
            Json::UInt(arrived.load(Ordering::Relaxed)),
        ),
        ("frames_processed".into(), Json::UInt(frames)),
        (
            "frames_dropped_queue_full".into(),
            Json::UInt(dropped_full.load(Ordering::Relaxed)),
        ),
        ("frames_drained_at_stop".into(), Json::UInt(drained)),
        (
            "ids_decoded".into(),
            Json::UInt(ids_all.delivered - ids_all.undecodable),
        ),
        ("ids_unique".into(), Json::UInt(ids_all.unique)),
        ("duplicate_ids".into(), Json::UInt(ids_all.duplicates)),
        ("reordered_ids".into(), Json::UInt(ids_all.reordered)),
        (
            "id_gaps_between_first_and_last".into(),
            Json::UInt(ids_all.gaps),
        ),
        ("undecodable_frames".into(), Json::UInt(ids_all.undecodable)),
        (
            "frames_smaller_than_id_strip".into(),
            Json::UInt(wrong_size),
        ),
        (
            "first_id".into(),
            ids_all
                .range()
                .map_or(Json::Null, |(a, _)| Json::UInt(u64::from(a))),
        ),
        (
            "last_id".into(),
            ids_all
                .range()
                .map_or(Json::Null, |(_, b)| Json::UInt(u64::from(b))),
        ),
        (
            "mean_fps_processed".into(),
            Json::Num(frames as f64 / measured_s.max(1e-9)),
        ),
        ("arrival_interval_ms".into(), arr_int.to_json()),
        ("system_relative_interval_ms".into(), sys_int.to_json()),
        (
            "callback_latency_ms_arrival_minus_systemrelativetime".into(),
            latency.to_json(),
        ),
        (
            "system_relative_time_read_cost_ms".into(),
            sys_read.to_json(),
        ),
        ("diagnostic_id_read_ms".into(), diag_ms.to_json()),
        ("frame_handling_ms_total".into(), handle_ms.to_json()),
        ("resizes".into(), Json::UInt(u64::from(resizes))),
        (
            "content_sizes_seen".into(),
            Json::Arr(sizes_seen.into_iter().map(Json::Str).collect()),
        ),
        (
            "first_frame_after_start_ms".into(),
            Json::opt(first_frame_ms),
        ),
        (
            "source_closed_event_seen".into(),
            Json::Bool(closed.load(Ordering::SeqCst)),
        ),
        ("source_closed_at_ms".into(), Json::opt(closed_seen_ms)),
        (
            "source_closed_event_detect_qpc".into(),
            event_detect_qpc.map_or(Json::Null, |v| Json::Num(v as f64)),
        ),
        (
            "window_gone_seen_by_polling_at_ms".into(),
            Json::opt(loss.map(|(_, m, _)| m)),
        ),
        (
            "max_frames_held_simultaneously".into(),
            Json::UInt(max_live.load(Ordering::Relaxed).max(0) as u64),
        ),
        ("frames_live_at_end".into(), Json::Num(live_at_end as f64)),
        ("shutdown_ms".into(), Json::Num(shutdown_ms)),
        (
            "explicit_copy_resource_calls_per_frame".into(),
            Json::str(if cfg.sched.is_some() {
                "1 full-frame GPU->GPU CopyResource into an application-owned pooled texture (+1 sub-rectangle 320x8 readback in the diagnostic id path)"
            } else if cfg.verify_ids {
                "1 sub-rectangle (320x8) in the diagnostic path; 0 in the normal path"
            } else {
                "0"
            }),
        ),
        (
            "internal_system_copies".into(),
            Json::str("UNVERIFIED (not observable from application code)"),
        ),
        (
            "frame_log".into(),
            Json::obj([
                ("lines_written", Json::UInt(log.lines)),
                ("lines_dropped_over_cap", Json::UInt(log.dropped)),
                ("max_lines", Json::UInt(log.max_lines)),
            ]),
        ),
        (
            "bounded_structures".into(),
            Json::obj([
                (
                    "histograms_bytes_each",
                    Json::UInt(arr_int.memory_bytes() as u64),
                ),
                ("histogram_count", Json::UInt(10)),
                (
                    "id_tracker_bytes",
                    Json::UInt(size_of::<IdTracker>() as u64),
                ),
                (
                    "callback_queue_capacity_frames",
                    Json::UInt(cfg.queue_cap.clamp(1, 16) as u64),
                ),
                ("sizes_seen_cap", Json::UInt(64)),
                (
                    "texture_pool_max_textures",
                    Json::UInt(if cfg.sched.is_some() { 4 } else { 0 }),
                ),
                ("per_frame_vectors", Json::UInt(0)),
            ]),
        ),
    ];
    if let Some(e) = encoder.as_ref() {
        fields.push(("encoder".into(), e.report()));
    }
    if let Some(sj) = sched_json {
        fields.push(("scheduler".into(), sj));
        fields.push((
            "scheduler_outputs".into(),
            Json::obj([
                ("pts_monotonic_violations", Json::UInt(pts_violations)),
                ("max_skipped_run_slots", Json::UInt(max_skip_run)),
                ("frame_age_at_slot_start_ms", slot_age.to_json()),
                ("tick_lateness_ms", tick_late.to_json()),
                (
                    "loop_stage_ms",
                    Json::obj([
                        ("wait_for_frame_or_deadline", st_recv.to_json()),
                        ("frame_handling_copy_and_push", handle_ms.to_json()),
                        ("encoder_poll", st_poll.to_json()),
                        ("scheduler_tick_and_encode", st_tick.to_json()),
                        ("busy_total_per_iteration", st_busy.to_json()),
                        ("iterations_busy_over_8ms", Json::UInt(long_total)),
                        (
                            "long_iterations_dominated_by_frame_handling",
                            Json::UInt(long_handle),
                        ),
                        (
                            "long_iterations_dominated_by_encoder_poll",
                            Json::UInt(long_poll),
                        ),
                        (
                            "long_iterations_dominated_by_scheduler_tick_and_encode",
                            Json::UInt(long_tick),
                        ),
                    ]),
                ),
                ("selected_ids", ids_selected.to_json()),
                ("pool_exhausted_frames", Json::UInt(pool_exhausted_frames)),
            ]),
        ));
    }
    if let Some(ps) = pool_stats {
        fields.push((
            "texture_pool".into(),
            Json::obj([
                ("textures_created", Json::UInt(ps.created)),
                ("textures_destroyed", Json::UInt(ps.destroyed)),
                ("acquire_refused_exhausted", Json::UInt(ps.exhausted)),
                ("pool_resizes", Json::UInt(ps.resizes)),
                (
                    "max_leased_simultaneously",
                    Json::UInt(ps.max_leased as u64),
                ),
                (
                    "alive_at_end_before_pool_drop",
                    Json::UInt(pool_alive as u64),
                ),
                ("leased_at_end", Json::UInt(pool_leased as u64)),
                ("copy_cpu_submit_ms", copy_submit_ms.to_json()),
                (
                    "copy_gpu_ms_sampled_every_30th",
                    copy_timer
                        .as_ref()
                        .map_or(Json::Null, |t| t.gpu_ms.to_json()),
                ),
                (
                    "copy_gpu_samples_started",
                    Json::UInt(copy_timer.as_ref().map_or(0, |t| t.started)),
                ),
                (
                    "copy_gpu_disjoint_discards",
                    Json::UInt(copy_timer.as_ref().map_or(0, |t| t.disjoint_discards)),
                ),
            ]),
        ));
    }
    Ok(Json::Obj(fields))
}
