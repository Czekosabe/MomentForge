//! The Win32 layer of the preview (Task 044, ADR 0073): `DwmRegisterThumbnail`, `DwmUpdateThumbnailProperties`, `DwmQueryThumbnailSourceSize`,
//! `DwmUnregisterThumbnail` and three read-only window queries. DWM composes the thumbnail itself: no pixel is returned to this process, so nothing can be
//! read, copied or written to disk from here. The thumbnail is always registered with "client area only" so the invisible resize borders are not part of it
//! (Task 042 W2).
#![allow(unsafe_code)] // thin FFI calls over windows-sys; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use crate::controller::{BackendError, ThumbnailBackend};
use crate::identity::LiveFacts;
use crate::model::PanelRect;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{HWND, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, GetWindowThreadProcessId, IsIconic, IsWindow, WDA_NONE,
};

/// `E_INVALIDARG`: what DWM answers when the source window no longer exists (measured in Task 042, W5).
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

/// Thumbnails currently registered by this process through [`DwmBackend`] (an instrument for the leak tests; the product never reads it).
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// The number of live DWM thumbnail registrations made through this module.
pub fn live_thumbnails() -> usize {
    LIVE.load(Ordering::SeqCst)
}

fn handle(hwnd: u64) -> HWND {
    hwnd as usize as HWND
}

fn map_hr(hr: i32) -> BackendError {
    if hr == E_INVALIDARG {
        BackendError::SourceGone
    } else {
        BackendError::Failed(hr)
    }
}

/// A registered thumbnail. Unregistered by [`DwmBackend::unregister`]; it is deliberately not `Clone`.
#[derive(Debug)]
pub struct ThumbnailId(isize);

/// Supplies the application's identity facts of a window: a token of its class and process image ([`crate::facts_token`]), `None` when unreadable. The
/// application owns this (it already has the discovery of classes and image tokens); this crate does not duplicate that mechanism. `process_start` is the
/// creation time already read for the same check, so the provider can cache per process instead of reading the image path on every frame.
pub type FactsProvider = fn(hwnd: u64, pid: u32, process_start: Option<u64>) -> Option<u64>;

/// The real backend.
#[derive(Debug, Default)]
pub struct DwmBackend {
    facts: Option<FactsProvider>,
}

impl DwmBackend {
    /// A backend without a facts provider: every identity check ends `Unconfirmed` (class and image cannot be compared), so nothing is shown.
    pub fn new() -> Self {
        Self { facts: None }
    }

    pub fn with_facts_provider(provider: FactsProvider) -> Self {
        Self {
            facts: Some(provider),
        }
    }
}

impl ThumbnailBackend for DwmBackend {
    type Handle = ThumbnailId;

    fn is_window(&mut self, hwnd: u64) -> bool {
        // SAFETY: `IsWindow` only reads; any value (also a stale or garbage handle) is allowed and answers FALSE for a window that does not exist.
        unsafe { IsWindow(handle(hwnd)) != 0 }
    }

    fn live_facts(&mut self, hwnd: u64, pid: u32) -> LiveFacts {
        let mut owner = 0u32;
        // SAFETY: `owner` is a live u32 the call writes to; a handle that names no window returns 0 (thread id) and leaves `owner` 0, which is mapped to `None`.
        let thread = unsafe { GetWindowThreadProcessId(handle(hwnd), &raw mut owner) };
        let exists = self.is_window(hwnd);
        let process_start = proc_job::ProcessIdentity::of(pid).map(|p| p.start);
        LiveFacts {
            window_exists: exists,
            owner_pid: (thread != 0 && owner != 0).then_some(owner),
            // the creation time of the CHOSEN process id; `None` when it is not running or cannot be opened (never replaced by another value)
            process_start,
            facts: if exists {
                self.facts.and_then(|f| f(hwnd, pid, process_start))
            } else {
                None
            },
        }
    }

    fn is_minimized(&mut self, hwnd: u64) -> bool {
        // SAFETY: `IsIconic` only reads; a stale handle answers FALSE.
        unsafe { IsIconic(handle(hwnd)) != 0 }
    }

    fn is_protected(&mut self, hwnd: u64) -> bool {
        let mut affinity = 0u32;
        // SAFETY: `affinity` is a live u32 the call writes to; a failing call (access denied or window gone) leaves it 0 and returns FALSE.
        let ok = unsafe { GetWindowDisplayAffinity(handle(hwnd), &raw mut affinity) } != 0;
        if ok {
            return affinity != WDA_NONE;
        }
        // fail closed: the query failed for a window that still exists, so its protection is unknown and it is treated as protected (never thumbnailed)
        self.is_window(hwnd)
    }

    fn register(&mut self, dest: u64, src: u64) -> Result<Self::Handle, BackendError> {
        let mut id: isize = 0;
        // SAFETY: both handles are plain values (DWM validates them and answers an error HRESULT for an invalid one); `id` is a live local the call writes to.
        let hr = unsafe { DwmRegisterThumbnail(handle(dest), handle(src), &raw mut id) };
        if hr != 0 || id == 0 {
            return Err(if hr == 0 {
                BackendError::Failed(-1)
            } else {
                map_hr(hr)
            });
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        let thumb = ThumbnailId(id);
        // client area only from the very first call, so the size DWM reports excludes the invisible resize borders (Task 042 W2: 642x399 without the flag, 640x360 with it);
        // the thumbnail stays invisible until the first `update` (no flash at the wrong place).
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rcSource: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            opacity: 255,
            fVisible: 0,
            fSourceClientAreaOnly: 1,
        };
        // SAFETY: `id` is the registration just made; `props` is a fully initialised local that outlives the call.
        let hr = unsafe { DwmUpdateThumbnailProperties(thumb.0, &raw const props) };
        if hr != 0 {
            self.unregister(thumb);
            return Err(map_hr(hr));
        }
        Ok(thumb)
    }

    fn source_size(&mut self, h: &Self::Handle) -> Result<(i32, i32), BackendError> {
        let mut size = SIZE { cx: 0, cy: 0 };
        // SAFETY: `h.0` was returned by `DwmRegisterThumbnail` and is not yet unregistered (the controller owns it); `size` is a live local the call writes to.
        let hr = unsafe { DwmQueryThumbnailSourceSize(h.0, &raw mut size) };
        if hr == 0 {
            Ok((size.cx, size.cy))
        } else {
            Err(map_hr(hr))
        }
    }

    fn update(&mut self, h: &Self::Handle, rect: PanelRect) -> Result<(), BackendError> {
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            },
            rcSource: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            opacity: 255,
            fVisible: 1,
            fSourceClientAreaOnly: 1,
        };
        // SAFETY: `h.0` is a live registration (see `source_size`); `props` is a fully initialised local that outlives the call and only the flagged fields are read.
        let hr = unsafe { DwmUpdateThumbnailProperties(h.0, &raw const props) };
        if hr == 0 { Ok(()) } else { Err(map_hr(hr)) }
    }

    fn unregister(&mut self, h: Self::Handle) {
        // SAFETY: `h.0` is a registration made by `register` and consumed here exactly once (the handle type is not Clone), so it is never unregistered twice.
        // A failure (the source or destination window is gone) leaves nothing to clean up: DWM drops the thumbnail with the destination window.
        let _ = unsafe { DwmUnregisterThumbnail(h.0) };
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}
