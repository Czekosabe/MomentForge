//! Windows.Graphics.Capture of ONE verified window, delivered to the recorder as a [`FrameFeed`].
//!
//! * The capture item is created with `CreateForWindow` for the handle that [`crate::identity::verify_proof`] accepted (the test-window proof or, Task 034, the proof of a window the user chose). There is no code path that
//!   creates an item for a monitor, a desktop or any other handle (checked statically by `tests/source_rule.rs`), and when the window is
//!   lost nothing else is selected: the feed reports `Lost`, discards what the capture still delivers, and reports `Returned(binding)` for whatever
//!   answers to the recorded handle later - the session accepts only an identical binding.
//! * The `FrameArrived` callback (free-threaded frame pool) does almost nothing: it hands the frame to a BOUNDED channel (`try_send`); a full channel
//!   closes the frame at once and counts a drop at the source. ONE dedicated copy thread (started by `begin`, Task 028 round 2) takes the frames from that
//!   channel, owns the immediate context and makes the copy; the recorder's producer thread only receives finished events from a small bounded channel, so
//!   that the cost of the GPU -> CPU copies (about 2-3 per picture when the compositor re-delivers an unchanged picture) never delays the slot clock.
//! * One GPU -> CPU copy per delivered picture: `CopyResource` into a single STAGING texture, `Map`, rows copied into a buffer of the recorder's bounded
//!   [`BufferPool`] (no allocation per picture once warm). The conversion to YUV stays in the encoder helper (the documented non-target path, L-190).
//! * All WinRT/COM resources of a session are owned by [`Active`], released in a fixed order by `Drop` (callbacks first), also on every error path.
//! * The identity of the window is probed every 50 ms ([`crate::identity::probe`]); hidden or minimised windows count as lost (explicit state), they are
//!   never silently "recorded" as a frozen picture.
#![allow(unsafe_code)] // thin FFI calls over the windows crate; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use crate::identity::{self, Probe, WindowProof};
use crate::monitor_list::{self, IdSalt, RealMonitors};
use recording_core::RecError;
use recording_core::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
use recording_core::session::SourceBinding;
use recording_core::source::{MonitorIdentity, SourceIdentity};
use recording_core::trace::{self, Stage};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, Once};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::{IInspectable, Interface};

/// Pictures the callback may hand over before it starts dropping (the bound of the capture stage's own queue).
const HANDOFF_CAPACITY: usize = 2;
/// Buffers of the Windows frame pool.
const POOL_BUFFERS: i32 = 3;
const PROBE_EVERY: Duration = Duration::from_millis(50);
/// The identity of a monitor is a reading of the whole display topology: probed less often than a window (ADR 0068 §7).
const MONITOR_PROBE_EVERY: Duration = Duration::from_millis(500);

/// Monitor capture items this process tried to create (Task 036): stays 0 while `source_monitor::LIVE_MONITOR_CAPTURE_RELEASED` is false.
static MONITOR_ITEMS_ATTEMPTED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn monitor_items_attempted() -> u64 {
    MONITOR_ITEMS_ATTEMPTED.load(Ordering::SeqCst)
}

fn err(what: &str, e: impl std::fmt::Display) -> RecError {
    RecError(format!("{what}: {e}"))
}

/// Keeps the process-wide multi-threaded apartment alive for the rest of the process. Evidence (Phase 01, Task 004): when the last thread of the MTA
/// exits, the WinRT factories cached by the bindings point into a dead apartment and the next session crashes; capture threads come and go here.
fn keep_process_mta() {
    static ANCHOR: Once = Once::new();
    ANCHOR.call_once(|| {
        // SAFETY: plain call without pointers; the cookie is intentionally never released (process lifetime).
        let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
    });
}

/// A 1 ms timer resolution for THIS process while a capture runs. Since Windows 10 (2004) the resolution another program asked for no longer applies to this
/// process, so without the request every wait of the recorder (slot deadlines, hand-off timeouts) could wake up to 15.6 ms late - almost a whole slot at 60 fps.
/// Balanced by `timeEndPeriod` in `Drop`.
struct TimerResolution;

impl TimerResolution {
    fn request() -> TimerResolution {
        // SAFETY: plain call with a constant argument and no pointers; the matching `timeEndPeriod(1)` is made in `Drop` (one request, one release).
        let _ = unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) };
        TimerResolution
    }
}

impl Drop for TimerResolution {
    fn drop(&mut self) {
        // SAFETY: plain call with the same constant argument that `request` used.
        let _ = unsafe { windows_sys::Win32::Media::timeEndPeriod(1) };
    }
}

#[derive(Debug, Default)]
struct Shared {
    arrived: AtomicU64,
    dropped_full: AtomicU64,
    live: AtomicI64,
    max_live: AtomicI64,
    closed: AtomicBool,
}

/// Everything that exists only while a session runs; dropping it releases the WinRT objects in a safe order.
struct Active {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    frame_token: i64,
    closed_token: i64,
    item: GraphicsCaptureItem,
}

/// One picture the capture callback handed over: the frame, the moment it arrived and its delivery sequence number (for the trace).
type Arrival = (Direct3D11CaptureFrame, Instant, u64);

impl Drop for Active {
    fn drop(&mut self) {
        // 1) no callback may reach us any more, 2) end the session, 3) close the pool; the frames still queued are closed by the copy thread, which is
        // stopped (and joined) before this runs
        let _ = self.pool.RemoveFrameArrived(self.frame_token);
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// Pictures (and events) the copy thread may have finished while the recorder is busy: the bound of the stage between the copy and the slot clock.
const OUT_CAPACITY: usize = 3;

/// The capture of one verified window (or, behind the block of Task 036, one verified monitor).
pub struct WgcFeed {
    binding: SourceBinding,
    /// A monitor source: its identity and the salt of its hashes (the copy stage re-verifies it instead of probing a window).
    monitor: Option<(MonitorIdentity, IdSalt)>,
    size: (u32, u32),
    stop: Arc<AtomicBool>,
    ctx: ID3D11DeviceContext,
    d3d: IDirect3DDevice,
    item: GraphicsCaptureItem,
    staging: ID3D11Texture2D,
    shared: Arc<Shared>,
    active: Option<Active>,
    _timer: Option<TimerResolution>,
    /// The finished events of the copy thread (pictures, loss and return of the source).
    out_rx: Option<Receiver<FeedEvent>>,
    copy_thread: Option<JoinHandle<()>>,
    /// Asks the copy thread to end (set before it is joined).
    halt: Arc<AtomicBool>,
    /// The counters of the copy thread, published after every picture.
    stats: Arc<Mutex<FeedStats>>,
}

impl std::fmt::Debug for WgcFeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WgcFeed")
            .field("binding", &self.binding)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

// SAFETY: the COM objects held here are agile: the D3D11 device is created multithread-protected and the WinRT capture objects are free-threaded.
// The feed is moved to the recorder's producer thread once (before `begin`) and used by that single thread only; the copy thread gets its own clones of
// the context and the staging texture in `begin` and is the only user of the context from then on; the two share nothing but the `Shared` atomics, the
// bounded channels and the mutex-protected counters, which are thread-safe by construction.
unsafe impl Send for WgcFeed {}

/// The state of the copy thread: everything that touches the GPU copy, the identity of the window and the loss/return events. It runs the loop that
/// the producer thread of the recorder used to run inside `FrameFeed::next` (Task 027) - unchanged logic, another thread.
struct CopyStage {
    binding: SourceBinding,
    monitor: Option<(MonitorIdentity, IdSalt)>,
    size: (u32, u32),
    stop: Arc<AtomicBool>,
    halt: Arc<AtomicBool>,
    ctx: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
    shared: Arc<Shared>,
    buffers: Option<Arc<BufferPool>>,
    rx: Receiver<Arrival>,
    out: SyncSender<FeedEvent>,
    lost: bool,
    /// The window currently has another size than the recording (a resized window is a lost source until it has the recorded size again).
    resized: bool,
    last_other: Option<SourceBinding>,
    last_probe: Instant,
    pending: VecDeque<FeedEvent>,
    local: FeedStats,
    published: Arc<Mutex<FeedStats>>,
}

// SAFETY: see `WgcFeed`: the context and the staging texture are used by the copy thread only; the device is multithread-protected; the frames received
// through `rx` are free-threaded WinRT objects.
unsafe impl Send for CopyStage {}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext), RecError> {
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    // SAFETY: all pointers refer to live locals; a null adapter requires the hardware driver type (documented).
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
            Some(&mut context),
        )
    }
    .map_err(|e| err("D3D11 device", e))?;
    let (Some(device), Some(context)) = (device, context) else {
        return Err(RecError("D3D11 device: no device returned".into()));
    };
    // The capture runtime may touch the device from its own threads: enable the documented protection.
    let mt = context
        .cast::<ID3D11Multithread>()
        .map_err(|e| err("multithread protection", e))?;
    // SAFETY: valid COM interface; the call only toggles an internal lock.
    let _ = unsafe { mt.SetMultithreadProtected(true) };
    Ok((device, context))
}

impl WgcFeed {
    /// Verifies the target (see [`identity::verify_proof`]: the test-window proof or, Task 034, the proof of a window the user chose) and prepares the
    /// capture of exactly that window. Nothing is started yet.
    /// Visible only inside this crate (Task 033): every capture is opened by `source_window::WindowBackend`, i.e. through the common source model.
    pub(crate) fn open(proof: &WindowProof, stop: Arc<AtomicBool>) -> Result<WgcFeed, RecError> {
        let binding = identity::verify_proof(proof).map_err(RecError)?;
        let (device, ctx, d3d, interop) = prepare()?;
        // SAFETY: valid interop object. THE ONLY place a window item is created: for a window handle that passed `verify_proof` a moment ago.
        let item: GraphicsCaptureItem = unsafe {
            interop.CreateForWindow(HWND(binding.hwnd as usize as *mut core::ffi::c_void))
        }
        .map_err(|e| err("CreateForWindow", e))?;
        // the window may have died and its handle been recycled between the check and the creation of the item
        identity::recheck_proof(binding, proof).map_err(RecError)?;
        let s = item.Size().map_err(|e| err("item size", e))?;
        let size = (
            u32::try_from(s.Width).unwrap_or(0),
            u32::try_from(s.Height).unwrap_or(0),
        );
        if size.0 == 0 || size.1 == 0 {
            return Err(RecError("the window has no size".into()));
        }
        assemble(device, ctx, d3d, item, binding, size, stop, None)
    }

    /// Task 036 (ADR 0068): prepares the capture of exactly one verified monitor. BLOCKED while `LIVE_MONITOR_CAPTURE_RELEASED` is false - the block is the
    /// first statement, before the topology is read, before the device and before any capture item. Behind it: the identity is verified against a fresh
    /// topology, the item is created for the verified HMONITOR, the identity is verified AGAIN (the topology may change between the check and the item),
    /// and the item must have the size of the verified mode.
    pub(crate) fn open_monitor(
        m: &MonitorIdentity,
        salt: IdSalt,
        stop: Arc<AtomicBool>,
    ) -> Result<WgcFeed, RecError> {
        if !crate::source_monitor::LIVE_MONITOR_CAPTURE_RELEASED {
            return Err(RecError(crate::source_monitor::BLOCKED_REASON.into()));
        }
        let entry = monitor_list::verify(&RealMonitors, salt, m).map_err(|e| err("monitor", e))?;
        let binding = SourceIdentity::Monitor(m.clone())
            .session_binding()
            .ok_or_else(|| RecError("the monitor identity is partial".into()))?;
        let (device, ctx, d3d, interop) = prepare()?;
        MONITOR_ITEMS_ATTEMPTED.fetch_add(1, Ordering::SeqCst);
        // SAFETY: valid interop object. THE ONLY place a monitor item is created: for the HMONITOR of an identity verified a moment ago.
        let item: GraphicsCaptureItem = unsafe {
            interop.CreateForMonitor(HMONITOR(m.hmonitor as usize as *mut core::ffi::c_void))
        }
        .map_err(|e| err("CreateForMonitor", e))?;
        // the monitor may have been disconnected, re-plugged or changed between the check and the creation of the item
        monitor_list::verify(&RealMonitors, salt, m).map_err(|e| err("monitor re-check", e))?;
        let s = item.Size().map_err(|e| err("item size", e))?;
        let size = (
            u32::try_from(s.Width).unwrap_or(0),
            u32::try_from(s.Height).unwrap_or(0),
        );
        if size != (entry.width, entry.height) || size.0 == 0 || size.1 == 0 {
            return Err(RecError(
                "the capture item does not have the size of the verified monitor mode".into(),
            ));
        }
        assemble(
            device,
            ctx,
            d3d,
            item,
            binding,
            size,
            stop,
            Some((m.clone(), salt)),
        )
    }

    /// The size of the captured window in pixels (the size of every picture this feed delivers).
    pub fn size(&self) -> (u32, u32) {
        self.size
    }
}

/// The device, its WinRT wrapper and the capture interop of one capture (no item yet).
fn prepare() -> Result<
    (
        ID3D11Device,
        ID3D11DeviceContext,
        IDirect3DDevice,
        IGraphicsCaptureItemInterop,
    ),
    RecError,
> {
    keep_process_mta();
    // SAFETY: plain call; the free-threaded frame pool does not depend on the apartment kind of the calling thread.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|e| err("RoInitialize", e))?;
    if !GraphicsCaptureSession::IsSupported().map_err(|e| err("IsSupported", e))? {
        return Err(RecError(
            "Windows.Graphics.Capture is not supported here".into(),
        ));
    }
    let (device, ctx) = create_device()?;
    let dxgi: IDXGIDevice = device.cast().map_err(|e| err("DXGI device", e))?;
    // SAFETY: valid DXGI device.
    let d3d: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .and_then(|i| i.cast())
        .map_err(|e| err("WinRT device", e))?;
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .map_err(|e| err("capture interop", e))?;
    Ok((device, ctx, d3d, interop))
}

/// The staging texture and the feed around a created and re-verified item.
#[allow(clippy::too_many_arguments)]
fn assemble(
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    d3d: IDirect3DDevice,
    item: GraphicsCaptureItem,
    binding: SourceBinding,
    size: (u32, u32),
    stop: Arc<AtomicBool>,
    monitor: Option<(MonitorIdentity, IdSalt)>,
) -> Result<WgcFeed, RecError> {
    {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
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
        let mut staging: Option<ID3D11Texture2D> = None;
        // SAFETY: valid device; `desc` and `staging` are live locals.
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging)) }
            .map_err(|e| err("staging texture", e))?;
        let Some(staging) = staging else {
            return Err(RecError("staging texture: none returned".into()));
        };
        Ok(WgcFeed {
            binding,
            monitor,
            size,
            stop,
            ctx,
            d3d,
            item,
            staging,
            shared: Arc::new(Shared::default()),
            active: None,
            _timer: None,
            out_rx: None,
            copy_thread: None,
            halt: Arc::new(AtomicBool::new(false)),
            stats: Arc::new(Mutex::new(FeedStats::default())),
        })
    }
}

impl WgcFeed {
    fn start_session(&mut self) -> Result<(Active, Receiver<Arrival>), RecError> {
        let fmt = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let sz = windows::Graphics::SizeInt32 {
            Width: self.size.0 as i32,
            Height: self.size.1 as i32,
        };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&self.d3d, fmt, POOL_BUFFERS, sz)
            .map_err(|e| err("CreateFreeThreaded", e))?;
        let session = pool
            .CreateCaptureSession(&self.item)
            .map_err(|e| err("CreateCaptureSession", e))?;
        session
            .SetIsCursorCaptureEnabled(false)
            .map_err(|e| err("cursor capture off", e))?;
        let (tx, rx): (SyncSender<Arrival>, _) = sync_channel(HANDOFF_CAPACITY);
        let sh = Arc::clone(&self.shared);
        // callbacks of a free-threaded pool may overlap: one at a time, so that the order of the channel is the order of the stamps
        let order = Arc::new(Mutex::new(()));
        let handler =
            TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |sender, _| {
                if let Some(pool) = sender.as_ref() {
                    let _one_at_a_time = order.lock();
                    while let Ok(frame) = pool.TryGetNextFrame() {
                        let at = Instant::now(); // the moment of the capture, before any queueing or copying
                        let seq = sh.arrived.fetch_add(1, Ordering::Relaxed);
                        if trace::enabled() {
                            // the capture's own timestamp (the system-relative time of the composition, 100 ns units)
                            let sys_ns = frame
                                .SystemRelativeTime()
                                .map_or(-1, |t| t.Duration.saturating_mul(100));
                            trace::emit_at(at, Stage::Arrive, seq as i64, sys_ns, 0, 0);
                        }
                        let live = sh.live.fetch_add(1, Ordering::Relaxed) + 1;
                        sh.max_live.fetch_max(live, Ordering::Relaxed);
                        match tx.try_send((frame, at, seq)) {
                            Ok(()) => trace::emit(Stage::Handoff, seq as i64, 1, 0, 0),
                            Err(
                                TrySendError::Full((f, _, _))
                                | TrySendError::Disconnected((f, _, _)),
                            ) => {
                                let _ = f.Close();
                                sh.live.fetch_sub(1, Ordering::Relaxed);
                                sh.dropped_full.fetch_add(1, Ordering::Relaxed);
                                trace::emit(Stage::Handoff, seq as i64, 0, 0, 0);
                            }
                        }
                    }
                }
                Ok(())
            });
        let frame_token = pool
            .FrameArrived(&handler)
            .map_err(|e| err("FrameArrived", e))?;
        let sh = Arc::clone(&self.shared);
        let closed_token = self
            .item
            .Closed(
                &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                    sh.closed.store(true, Ordering::SeqCst);
                    Ok(())
                }),
            )
            .map_err(|e| err("Closed", e))?;
        let active = Active {
            pool,
            session,
            frame_token,
            closed_token,
            item: self.item.clone(),
        };
        active
            .session
            .StartCapture()
            .map_err(|e| err("StartCapture", e))?;
        Ok((active, rx))
    }
}

impl CopyStage {
    /// Copies one captured picture into `buf` (exactly `width * height * 4` bytes). One GPU -> CPU copy.
    fn copy_out(&self, frame: &Direct3D11CaptureFrame, buf: &mut [u8]) -> Result<u64, RecError> {
        let surface = frame.Surface().map_err(|e| err("frame surface", e))?;
        let access: IDirect3DDxgiInterfaceAccess =
            surface.cast().map_err(|e| err("surface interface", e))?;
        // SAFETY: valid interface of a surface that belongs to the device this feed created.
        let tex: ID3D11Texture2D =
            unsafe { access.GetInterface() }.map_err(|e| err("frame texture", e))?;
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        let issued = Instant::now();
        let waited_us;
        // SAFETY: valid context and textures of equal size and format; only this thread uses the immediate context; Map and Unmap are paired and
        // the mapped range (`RowPitch * (h - 1) + w * 4` bytes) lies inside the mapped subresource; the slice is dropped before Unmap.
        unsafe {
            self.ctx.CopyResource(&self.staging, &tex);
            self.ctx
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut m))
                .map_err(|e| err("Map", e))?;
            // the GPU copy has finished when `Map` returns: the time up to here is the wait for the GPU, the rest is the copy of the memory
            waited_us = u64::try_from(issued.elapsed().as_micros()).unwrap_or(u64::MAX);
            let pitch = m.RowPitch as usize;
            let src = std::slice::from_raw_parts(m.pData.cast::<u8>(), pitch * (h - 1) + w * 4);
            for y in 0..h {
                buf[y * w * 4..(y + 1) * w * 4].copy_from_slice(&src[y * pitch..y * pitch + w * 4]);
            }
            self.ctx.Unmap(&self.staging, 0);
        }
        Ok(waited_us)
    }

    fn watch_identity(&mut self) {
        let every = if self.monitor.is_some() {
            MONITOR_PROBE_EVERY
        } else {
            PROBE_EVERY
        };
        if self.last_probe.elapsed() < every {
            return;
        }
        self.last_probe = Instant::now();
        let closed = self.shared.closed.load(Ordering::SeqCst);
        let p = if closed {
            Probe::Gone("the capture item was closed")
        } else if let Some((m, salt)) = &self.monitor {
            // a monitor (ADR 0068 §7): valid only while a fresh topology still holds exactly the same identity; anything else is a loss, and only the
            // same identity can come back (no other monitor is ever reported as this one)
            match monitor_list::verify(&RealMonitors, *salt, m) {
                Ok(_) => Probe::Valid,
                Err(_) => Probe::Gone("the monitor or the display topology changed"),
            }
        } else {
            identity::probe(self.binding)
        };
        match p {
            Probe::Valid => {
                if self.lost && !self.resized {
                    self.lost = false;
                    self.last_other = None;
                    self.pending.push_back(FeedEvent::Returned(self.binding));
                }
            }
            Probe::Hidden(_) | Probe::Gone(_) => {
                if !self.lost {
                    self.lost = true;
                    self.pending.push_back(FeedEvent::Lost);
                }
            }
            Probe::Other(other) => {
                if !self.lost {
                    self.lost = true;
                    self.pending.push_back(FeedEvent::Lost);
                }
                if self.last_other != Some(other) {
                    self.last_other = Some(other);
                    self.pending.push_back(FeedEvent::Returned(other));
                }
            }
        }
    }

    fn handle_frame(
        &mut self,
        frame: Direct3D11CaptureFrame,
        at: Instant,
        seq: u64,
    ) -> Option<FeedEvent> {
        self.shared.live.fetch_sub(1, Ordering::Relaxed);
        let content = frame.ContentSize().map(|s| (s.Width, s.Height)).ok();
        let result = if self.lost && !self.resized {
            self.local.discarded_while_lost += 1;
            trace::emit(Stage::Copied, seq as i64, -2, 0, 0);
            None
        } else if content != Some((self.size.0 as i32, self.size.1 as i32)) {
            trace::emit(Stage::Copied, seq as i64, -3, 0, 0);
            // the window was resized: a picture of another size is never mixed into a recording of this size, and the recorder is told explicitly
            // (a frozen picture repeated for as long as the window stays at another size would pass as a recording)
            self.local.wrong_size += 1;
            if !self.lost {
                self.lost = true;
                self.resized = true;
                self.pending.push_back(FeedEvent::Lost);
            }
            None
        } else {
            let mut buf = match &self.buffers {
                Some(p) => p.take(),
                None => vec![0u8; self.size.0 as usize * self.size.1 as usize * 4],
            };
            let t = Instant::now();
            match self.copy_out(&frame, &mut buf) {
                Ok(waited_us) => {
                    let us = u64::try_from(t.elapsed().as_micros()).unwrap_or(u64::MAX);
                    self.local.copies += 1;
                    self.local.copy_us_sum += us;
                    self.local.copy_us_max = self.local.copy_us_max.max(us);
                    if trace::enabled() {
                        let id = trace::picture_id(&buf, self.size.0 as usize);
                        trace::emit(Stage::Copied, seq as i64, id, us as i64, waited_us as i64);
                    }
                    if self.resized {
                        // the recorded size is back: the same source returns (the session still compares the binding)
                        self.resized = false;
                        self.lost = false;
                        self.pending.push_back(FeedEvent::Returned(self.binding));
                        self.pending.push_back(FeedEvent::Picture {
                            data: buf,
                            at: Some(at),
                        });
                        let _ = frame.Close();
                        return self.pending.pop_front();
                    }
                    Some(FeedEvent::Picture {
                        data: buf,
                        at: Some(at),
                    })
                }
                Err(_) => {
                    self.local.dropped_at_source += 1;
                    trace::emit(Stage::Copied, seq as i64, -4, 0, 0);
                    if let Some(p) = &self.buffers {
                        p.put(buf);
                    }
                    None
                }
            }
        };
        let _ = frame.Close();
        result
    }

    /// Hands one event to the recorder. A full channel means the recorder is busy: wait for it (the hand-off channel in front of this thread is bounded and
    /// counts what it has to drop meanwhile). False when the recorder is gone or the recording is ending (the event is dropped; a picture buffer is freed).
    fn send(&self, ev: FeedEvent) -> bool {
        let mut ev = ev;
        loop {
            match self.out.try_send(ev) {
                Ok(()) => return true,
                Err(TrySendError::Full(back)) => {
                    if self.halt.load(Ordering::Relaxed) || self.stop.load(Ordering::Relaxed) {
                        return false;
                    }
                    ev = back;
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(TrySendError::Disconnected(_)) => return false,
            }
        }
    }

    fn publish(&self) {
        if let Ok(mut g) = self.published.lock() {
            *g = self.local;
        }
    }

    /// The loop of the copy thread: probe the window identity, pass on loss/return events, take the next delivered picture, copy it, hand it on.
    fn run(mut self) {
        'outer: loop {
            if self.halt.load(Ordering::Relaxed) || self.stop.load(Ordering::Relaxed) {
                break;
            }
            self.watch_identity();
            while let Some(ev) = self.pending.pop_front() {
                if !self.send(ev) {
                    break 'outer;
                }
            }
            match self.rx.recv_timeout(Duration::from_millis(10)) {
                Ok((frame, at, seq)) => {
                    // every picture is copied, in order: the recorder decides by the stamp which slot it belongs to
                    if let Some(ev) = self.handle_frame(frame, at, seq) {
                        self.publish();
                        if !self.send(ev) {
                            break 'outer;
                        }
                    } else {
                        self.publish();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.publish();
        // frames that are still waiting are closed here (the callback may still be handing some over until the session is closed; a closed channel makes
        // it close them itself)
        while let Ok((f, _, _)) = self.rx.try_recv() {
            let _ = f.Close();
            self.shared.live.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl FrameFeed for WgcFeed {
    fn binding(&self) -> SourceBinding {
        self.binding
    }

    fn picture_size(&self) -> Option<(u32, u32)> {
        Some(self.size)
    }

    fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), RecError> {
        if self.active.is_some() {
            return Err(RecError("the capture was already started".into()));
        }
        if pool.frame_bytes() != self.size.0 as usize * self.size.1 as usize * 4 {
            return Err(RecError(
                "the recording size differs from the size of the captured window".into(),
            ));
        }
        self._timer = Some(TimerResolution::request());
        let (active, rx) = self.start_session()?;
        let (out, out_rx) = sync_channel::<FeedEvent>(OUT_CAPACITY);
        let stage = CopyStage {
            binding: self.binding,
            monitor: self.monitor.clone(),
            size: self.size,
            stop: Arc::clone(&self.stop),
            halt: Arc::clone(&self.halt),
            ctx: self.ctx.clone(),
            staging: self.staging.clone(),
            shared: Arc::clone(&self.shared),
            buffers: Some(pool),
            rx,
            out,
            lost: false,
            resized: false,
            last_other: None,
            // the first picture the capture delivers is checked against the identity at once (the loop probes immediately)
            last_probe: Instant::now()
                .checked_sub(PROBE_EVERY * 2)
                .unwrap_or_else(Instant::now),
            pending: VecDeque::new(),
            local: FeedStats::default(),
            published: Arc::clone(&self.stats),
        };
        let handle = std::thread::Builder::new()
            .name("mf-copy".into())
            .spawn(move || stage.run())
            .map_err(|e| err("copy thread", e))?;
        self.copy_thread = Some(handle);
        self.out_rx = Some(out_rx);
        self.active = Some(active);
        Ok(())
    }

    fn next(&mut self, timeout: Duration) -> FeedEvent {
        if self.stop.load(Ordering::Relaxed) {
            return FeedEvent::End;
        }
        let Some(rx) = &self.out_rx else {
            return FeedEvent::End;
        };
        match rx.recv_timeout(timeout) {
            Ok(ev) => ev,
            Err(RecvTimeoutError::Timeout) => {
                if self.stop.load(Ordering::Relaxed) {
                    FeedEvent::End
                } else {
                    FeedEvent::Idle
                }
            }
            Err(RecvTimeoutError::Disconnected) => FeedEvent::End,
        }
    }

    fn stats(&self) -> FeedStats {
        let copied = self.stats.lock().map(|g| *g).unwrap_or_default();
        FeedStats {
            delivered: self.shared.arrived.load(Ordering::Relaxed),
            dropped_at_source: self.shared.dropped_full.load(Ordering::Relaxed)
                + copied.dropped_at_source,
            max_in_flight: u64::try_from(self.shared.max_live.load(Ordering::Relaxed)).unwrap_or(0),
            ..copied
        }
    }
}

impl Drop for WgcFeed {
    fn drop(&mut self) {
        // the copy thread first (it may be in the middle of a copy and holds frames of the pool), then `Active` (callbacks, session, pool) by the normal
        // field drop that follows
        self.halt.store(true, Ordering::Relaxed);
        self.out_rx = None;
        if let Some(h) = self.copy_thread.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Task 036 follow-up (coordinator §3): the second block, in `open_monitor` itself, refuses before anything else - for a SYNTHETIC identity that
    /// names no monitor of any machine (an invented GDI name, the null handle 0, invented tokens), so even a broken block could not reach a real
    /// monitor from this test. The refusal carries exactly the block's reason (a later stage would fail with another message: `monitor: ...` from the
    /// topology check, a device error, `CreateForMonitor: ...`) and no capture item was attempted. The block is asserted FIRST: a build with the block
    /// released never calls the open path from here.
    #[test]
    fn open_monitor_refuses_a_synthetic_identity_at_the_block_before_any_system_call() {
        assert!(
            !crate::source_monitor::live_monitor_capture_released(),
            "precondition: a test never calls the open path of a build without the block"
        );
        let synthetic = MonitorIdentity {
            device: "MF-SYNTHETIC-NO-SUCH-DISPLAY".into(),
            adapter_luid: 0x5157,
            output: 7,
            hmonitor: 0,
            target: 0x7e57,
            fingerprint: 0xf1f1,
            topology: 0x70b0,
        };
        let before = monitor_items_attempted();
        let r = WgcFeed::open_monitor(
            &synthetic,
            IdSalt::fixed(0x5a17),
            Arc::new(AtomicBool::new(false)),
        );
        let Err(e) = r else {
            panic!("a synthetic identity was opened")
        };
        assert_eq!(e.0, crate::source_monitor::BLOCKED_REASON);
        assert_eq!(monitor_items_attempted(), before);
        assert_eq!(monitor_items_attempted(), 0);
    }
}
