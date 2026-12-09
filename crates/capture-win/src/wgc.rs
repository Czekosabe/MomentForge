//! Windows.Graphics.Capture of ONE verified window, delivered to the recorder as a [`FrameFeed`].
//!
//! * The capture item is created with `CreateForWindow` for the handle that [`crate::identity::verify_target`] accepted. There is no code path that
//!   creates an item for a monitor, a desktop or any other handle (checked statically by `tests/source_rule.rs`), and when the window is
//!   lost nothing else is selected: the feed reports `Lost`, discards what the capture still delivers, and reports `Returned(binding)` for whatever
//!   answers to the recorded handle later - the session accepts only an identical binding.
//! * The `FrameArrived` callback (free-threaded frame pool) does almost nothing: it hands the frame to a BOUNDED channel (`try_send`); a full channel
//!   closes the frame at once and counts a drop at the source. ONE consumer (the recorder's producer thread) owns the immediate context.
//! * One GPU -> CPU copy per delivered picture: `CopyResource` into a single STAGING texture, `Map`, rows copied into a buffer of the recorder's bounded
//!   [`BufferPool`] (no allocation per picture once warm). The conversion to YUV stays in the encoder helper (the documented non-target path, L-190).
//! * All WinRT/COM resources of a session are owned by [`Active`], released in a fixed order by `Drop` (callbacks first), also on every error path.
//! * The identity of the window is probed every 50 ms ([`crate::identity::probe`]); hidden or minimised windows count as lost (explicit state), they are
//!   never silently "recorded" as a frozen picture.
#![allow(unsafe_code)] // thin FFI calls over the windows crate; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use crate::identity::{self, Probe, TargetSpec};
use recording_core::RecError;
use recording_core::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
use recording_core::session::SourceBinding;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, Once};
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
    rx: Receiver<(Direct3D11CaptureFrame, Instant)>,
}

impl Drop for Active {
    fn drop(&mut self) {
        // 1) no callback may reach us any more, 2) end the session, 3) close the pool, 4) frames still queued are closed by dropping the receiver
        let _ = self.pool.RemoveFrameArrived(self.frame_token);
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
        while let Ok((f, _)) = self.rx.try_recv() {
            let _ = f.Close();
        }
    }
}

/// The capture of one verified window.
pub struct WgcFeed {
    binding: SourceBinding,
    size: (u32, u32),
    stop: Arc<AtomicBool>,
    ctx: ID3D11DeviceContext,
    d3d: IDirect3DDevice,
    item: GraphicsCaptureItem,
    staging: ID3D11Texture2D,
    shared: Arc<Shared>,
    active: Option<Active>,
    buffers: Option<Arc<BufferPool>>,
    _timer: Option<TimerResolution>,
    lost: bool,
    /// The window currently has another size than the recording (a resized window is a lost source until it has the recorded size again).
    resized: bool,
    last_other: Option<SourceBinding>,
    last_probe: Instant,
    pending: VecDeque<FeedEvent>,
    stats: FeedStats,
}

impl std::fmt::Debug for WgcFeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WgcFeed")
            .field("binding", &self.binding)
            .field("size", &self.size)
            .field("lost", &self.lost)
            .finish_non_exhaustive()
    }
}

// SAFETY: the COM objects held here are agile: the D3D11 device is created multithread-protected and the WinRT capture objects are free-threaded.
// The feed is moved to the recorder's producer thread once (before `begin`) and used by that single thread only; nothing in it is shared with another
// thread except the `Shared` atomics and the bounded channel, which are thread-safe by construction.
unsafe impl Send for WgcFeed {}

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
    /// Verifies the target (see [`identity::verify_target`]) and prepares the capture of exactly that window. Nothing is started yet.
    pub fn open(spec: &TargetSpec, stop: Arc<AtomicBool>) -> Result<WgcFeed, RecError> {
        let binding = identity::verify_target(spec).map_err(RecError)?;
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
        // SAFETY: valid interop object. THE ONLY place an item is created: for a window handle that passed `verify_target` a moment ago.
        let item: GraphicsCaptureItem = unsafe {
            interop.CreateForWindow(HWND(binding.hwnd as usize as *mut core::ffi::c_void))
        }
        .map_err(|e| err("CreateForWindow", e))?;
        // the window may have died and its handle been recycled between the check and the creation of the item
        identity::recheck(binding, &spec.nonce).map_err(RecError)?;
        let s = item.Size().map_err(|e| err("item size", e))?;
        let size = (
            u32::try_from(s.Width).unwrap_or(0),
            u32::try_from(s.Height).unwrap_or(0),
        );
        if size.0 == 0 || size.1 == 0 {
            return Err(RecError("the window has no size".into()));
        }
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
            size,
            stop,
            ctx,
            d3d,
            item,
            staging,
            shared: Arc::new(Shared::default()),
            active: None,
            buffers: None,
            _timer: None,
            lost: false,
            resized: false,
            last_other: None,
            last_probe: Instant::now(),
            pending: VecDeque::new(),
            stats: FeedStats::default(),
        })
    }

    /// The size of the captured window in pixels (the size of every picture this feed delivers).
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    fn start_session(&mut self) -> Result<Active, RecError> {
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
        let (tx, rx): (SyncSender<(Direct3D11CaptureFrame, Instant)>, _) =
            sync_channel(HANDOFF_CAPACITY);
        let sh = Arc::clone(&self.shared);
        // callbacks of a free-threaded pool may overlap: one at a time, so that the order of the channel is the order of the stamps
        let order = Arc::new(Mutex::new(()));
        let handler =
            TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |sender, _| {
                if let Some(pool) = sender.as_ref() {
                    let _one_at_a_time = order.lock();
                    while let Ok(frame) = pool.TryGetNextFrame() {
                        let at = Instant::now(); // the moment of the capture, before any queueing or copying
                        sh.arrived.fetch_add(1, Ordering::Relaxed);
                        let live = sh.live.fetch_add(1, Ordering::Relaxed) + 1;
                        sh.max_live.fetch_max(live, Ordering::Relaxed);
                        match tx.try_send((frame, at)) {
                            Ok(()) => {}
                            Err(
                                TrySendError::Full((f, _)) | TrySendError::Disconnected((f, _)),
                            ) => {
                                let _ = f.Close();
                                sh.live.fetch_sub(1, Ordering::Relaxed);
                                sh.dropped_full.fetch_add(1, Ordering::Relaxed);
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
            rx,
        };
        active
            .session
            .StartCapture()
            .map_err(|e| err("StartCapture", e))?;
        Ok(active)
    }

    /// Copies one captured picture into `buf` (exactly `width * height * 4` bytes). One GPU -> CPU copy.
    fn copy_out(&self, frame: &Direct3D11CaptureFrame, buf: &mut [u8]) -> Result<(), RecError> {
        let surface = frame.Surface().map_err(|e| err("frame surface", e))?;
        let access: IDirect3DDxgiInterfaceAccess =
            surface.cast().map_err(|e| err("surface interface", e))?;
        // SAFETY: valid interface of a surface that belongs to the device this feed created.
        let tex: ID3D11Texture2D =
            unsafe { access.GetInterface() }.map_err(|e| err("frame texture", e))?;
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: valid context and textures of equal size and format; only this thread uses the immediate context; Map and Unmap are paired and
        // the mapped range (`RowPitch * (h - 1) + w * 4` bytes) lies inside the mapped subresource; the slice is dropped before Unmap.
        unsafe {
            self.ctx.CopyResource(&self.staging, &tex);
            self.ctx
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut m))
                .map_err(|e| err("Map", e))?;
            let pitch = m.RowPitch as usize;
            let src = std::slice::from_raw_parts(m.pData.cast::<u8>(), pitch * (h - 1) + w * 4);
            for y in 0..h {
                buf[y * w * 4..(y + 1) * w * 4].copy_from_slice(&src[y * pitch..y * pitch + w * 4]);
            }
            self.ctx.Unmap(&self.staging, 0);
        }
        Ok(())
    }

    fn watch_identity(&mut self) {
        if self.last_probe.elapsed() < PROBE_EVERY {
            return;
        }
        self.last_probe = Instant::now();
        let closed = self.shared.closed.load(Ordering::SeqCst);
        let p = if closed {
            Probe::Gone("the capture item was closed")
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

    fn handle_frame(&mut self, frame: Direct3D11CaptureFrame, at: Instant) -> Option<FeedEvent> {
        self.shared.live.fetch_sub(1, Ordering::Relaxed);
        let content = frame.ContentSize().map(|s| (s.Width, s.Height)).ok();
        let result = if self.lost && !self.resized {
            self.stats.discarded_while_lost += 1;
            None
        } else if content != Some((self.size.0 as i32, self.size.1 as i32)) {
            // the window was resized: a picture of another size is never mixed into a recording of this size, and the recorder is told explicitly
            // (a frozen picture repeated for as long as the window stays at another size would pass as a recording)
            self.stats.wrong_size += 1;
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
                Ok(()) => {
                    let us = u64::try_from(t.elapsed().as_micros()).unwrap_or(u64::MAX);
                    self.stats.copies += 1;
                    self.stats.copy_us_sum += us;
                    self.stats.copy_us_max = self.stats.copy_us_max.max(us);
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
                    self.stats.dropped_at_source += 1;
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
}

impl FrameFeed for WgcFeed {
    fn binding(&self) -> SourceBinding {
        self.binding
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
        self.buffers = Some(pool);
        self._timer = Some(TimerResolution::request());
        self.active = Some(self.start_session()?);
        // the first picture the capture delivers is checked against the identity at once (the next `next` probes immediately)
        self.last_probe = Instant::now()
            .checked_sub(PROBE_EVERY * 2)
            .unwrap_or_else(Instant::now);
        Ok(())
    }

    fn next(&mut self, timeout: Duration) -> FeedEvent {
        if self.stop.load(Ordering::Relaxed) {
            return FeedEvent::End;
        }
        let deadline = Instant::now() + timeout;
        loop {
            self.watch_identity();
            if let Some(ev) = self.pending.pop_front() {
                return ev;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait = remaining.min(Duration::from_millis(10));
            let got = match &self.active {
                Some(a) => a.rx.recv_timeout(wait),
                None => return FeedEvent::End,
            };
            match got {
                Ok((frame, at)) => {
                    // every picture is copied, in order: the recorder decides by the stamp which slot it belongs to (a late wake-up of the recorder
                    // must not make the feed throw away the picture of the slot that just ended). At most the hand-off capacity is ever waiting.
                    if let Some(ev) = self.handle_frame(frame, at) {
                        return ev;
                    }
                    if Instant::now() >= deadline {
                        return FeedEvent::Idle; // pictures that were discarded must not make the caller overrun its timeout
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if self.stop.load(Ordering::Relaxed) {
                        return FeedEvent::End;
                    }
                    if remaining.is_zero() {
                        return FeedEvent::Idle;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return FeedEvent::End,
            }
        }
    }

    fn stats(&self) -> FeedStats {
        FeedStats {
            delivered: self.shared.arrived.load(Ordering::Relaxed),
            dropped_at_source: self.shared.dropped_full.load(Ordering::Relaxed)
                + self.stats.dropped_at_source,
            max_in_flight: u64::try_from(self.shared.max_live.load(Ordering::Relaxed)).unwrap_or(0),
            ..self.stats
        }
    }
}
