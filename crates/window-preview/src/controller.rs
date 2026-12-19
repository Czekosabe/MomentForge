//! The preview controller: owns at most ONE thumbnail registration and is driven once per UI frame with the panel rectangle (physical pixels of the destination
//! window). All rules of REQ-PRV-01/02 live here and are tested on a fake backend (no window, no DWM).
//!
//! Rules: (1) at most one registration at any moment - a new selection releases the old registration BEFORE the new one is made; (2) closing the panel or
//! dropping the controller releases it; (3) a closed, minimized or capture-protected source is reported, never shown, and never replaced by another window or
//! the desktop (there is no code path that picks another source); (4) `DwmUpdateThumbnailProperties` is called only when the source size or the target
//! rectangle changed; (5) nothing is read, saved or logged from the picture - the controller never sees one.

use crate::model::{PanelRect, PreviewState, Reason, fit_rect};

/// The window to preview: its handle AND the process that owned it when it was selected. A handle that now belongs to another process (the number was
/// reused after the window closed) is never previewed: the picker could otherwise show the content of a window the user never chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewTarget {
    pub hwnd: u64,
    pub pid: u32,
}

/// What the backend reports for a failed call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendError {
    /// The source window no longer exists (DWM answers `E_INVALIDARG`, Task 042 W5).
    SourceGone,
    /// Any other failure (the HRESULT is kept for diagnostics only).
    Failed(i32),
}

/// The calls the controller needs. The real implementation is [`crate::sys::DwmBackend`].
pub trait ThumbnailBackend {
    type Handle;
    fn is_window(&mut self, hwnd: u64) -> bool;
    /// The id of the process that owns the window (`None` when it does not exist).
    fn owner_pid(&mut self, hwnd: u64) -> Option<u32>;
    fn is_minimized(&mut self, hwnd: u64) -> bool;
    /// True when the window opted out of capture (display affinity other than none): such a window is never previewed.
    fn is_protected(&mut self, hwnd: u64) -> bool;
    fn register(&mut self, dest: u64, src: u64) -> Result<Self::Handle, BackendError>;
    /// The size DWM reports for the source (client area only).
    fn source_size(&mut self, handle: &Self::Handle) -> Result<(i32, i32), BackendError>;
    /// Shows the thumbnail inside `rect` (destination client pixels).
    fn update(&mut self, handle: &Self::Handle, rect: PanelRect) -> Result<(), BackendError>;
    fn unregister(&mut self, handle: Self::Handle);
}

struct Active<H> {
    handle: H,
    last: Option<((i32, i32), PanelRect)>,
}

/// The single-thumbnail controller. See the module documentation for the rules.
#[derive(Debug)]
pub struct PreviewController<B: ThumbnailBackend> {
    backend: B,
    dest: u64,
    target: Option<PreviewTarget>,
    active: Option<Active<B::Handle>>,
    state: PreviewState,
}

impl<H> std::fmt::Debug for Active<H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Active")
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

impl<B: ThumbnailBackend> PreviewController<B> {
    /// `dest` is the window the thumbnail is drawn into (the application's own main window).
    pub fn new(backend: B, dest: u64) -> Self {
        Self {
            backend,
            dest,
            target: None,
            active: None,
            state: PreviewState::Idle,
        }
    }

    /// Selects the window to preview (`None` = nothing). A different selection releases the current registration immediately; the same selection changes nothing.
    pub fn select(&mut self, target: Option<PreviewTarget>) {
        if self.target == target {
            return;
        }
        self.release();
        self.target = target;
        self.state = PreviewState::Idle;
    }

    /// The panel is closed or hidden: everything is released and the state is idle (the selection stays, so reopening shows it again).
    pub fn close_panel(&mut self) {
        self.release();
        self.state = PreviewState::Idle;
    }

    /// Called once per UI frame while the preview panel is on screen; `panel` is its rectangle in physical pixels of the destination window.
    pub fn frame(&mut self, panel: PanelRect) -> PreviewState {
        let Some(target) = self.target else {
            self.release();
            self.state = PreviewState::Idle;
            return self.state;
        };
        let src = target.hwnd;
        if !self.backend.is_window(src) || self.backend.owner_pid(src) != Some(target.pid) {
            return self.unavailable(Reason::SourceClosed);
        }
        if self.backend.is_protected(src) {
            return self.unavailable(Reason::Protected);
        }
        if self.backend.is_minimized(src) {
            return self.unavailable(Reason::Minimized);
        }
        if self.active.is_none() {
            match self.backend.register(self.dest, src) {
                Ok(handle) => self.active = Some(Active { handle, last: None }),
                Err(BackendError::SourceGone) => return self.unavailable(Reason::SourceClosed),
                Err(BackendError::Failed(_)) => return self.unavailable(Reason::NotAvailable),
            }
        }
        let size = match self
            .active
            .as_ref()
            .map(|a| self.backend.source_size(&a.handle))
        {
            Some(Ok(s)) => s,
            Some(Err(BackendError::SourceGone)) => return self.unavailable(Reason::SourceClosed),
            Some(Err(BackendError::Failed(_))) | None => {
                return self.unavailable(Reason::NotAvailable);
            }
        };
        let Some(shown) = fit_rect(size, panel) else {
            return self.unavailable(Reason::TooSmall);
        };
        let unchanged = self.active.as_ref().and_then(|a| a.last) == Some((size, shown));
        if !unchanged {
            let result = match self.active.as_ref() {
                Some(a) => self.backend.update(&a.handle, shown),
                None => Err(BackendError::Failed(0)),
            };
            match result {
                Ok(()) => {
                    if let Some(a) = self.active.as_mut() {
                        a.last = Some((size, shown));
                    }
                }
                Err(BackendError::SourceGone) => return self.unavailable(Reason::SourceClosed),
                Err(BackendError::Failed(_)) => return self.unavailable(Reason::NotAvailable),
            }
        }
        self.state = PreviewState::Showing { shown };
        self.state
    }

    pub fn state(&self) -> PreviewState {
        self.state
    }

    /// 0 or 1: the number of live thumbnail registrations of this controller.
    pub fn active_count(&self) -> usize {
        usize::from(self.active.is_some())
    }

    pub fn target(&self) -> Option<PreviewTarget> {
        self.target
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    fn unavailable(&mut self, reason: Reason) -> PreviewState {
        self.release();
        self.state = PreviewState::Unavailable(reason);
        self.state
    }

    fn release(&mut self) {
        if let Some(a) = self.active.take() {
            self.backend.unregister(a.handle);
        }
    }
}

impl<B: ThumbnailBackend> Drop for PreviewController<B> {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    #[derive(Default, Debug)]
    struct Fake {
        windows: HashSet<u64>,
        minimized: HashSet<u64>,
        protected: HashSet<u64>,
        sizes: HashMap<u64, (i32, i32)>,
        pids: HashMap<u64, u32>,
        fail_register: bool,
        gone_on_update: bool,
        live: Vec<u32>,
        next: u32,
        max_live: usize,
        registers: u32,
        unregisters: u32,
        updates: u32,
        registered_sources: Vec<u64>,
        shared_unregisters: Option<std::rc::Rc<std::cell::Cell<u32>>>,
    }

    impl ThumbnailBackend for Fake {
        type Handle = (u32, u64);
        fn is_window(&mut self, h: u64) -> bool {
            self.windows.contains(&h)
        }
        fn owner_pid(&mut self, h: u64) -> Option<u32> {
            self.pids.get(&h).copied()
        }
        fn is_minimized(&mut self, h: u64) -> bool {
            self.minimized.contains(&h)
        }
        fn is_protected(&mut self, h: u64) -> bool {
            self.protected.contains(&h)
        }
        fn register(&mut self, _dest: u64, src: u64) -> Result<Self::Handle, BackendError> {
            if self.fail_register {
                return Err(BackendError::Failed(-1));
            }
            self.next += 1;
            self.live.push(self.next);
            self.max_live = self.max_live.max(self.live.len());
            self.registers += 1;
            self.registered_sources.push(src);
            Ok((self.next, src))
        }
        fn source_size(&mut self, h: &Self::Handle) -> Result<(i32, i32), BackendError> {
            self.sizes
                .get(&h.1)
                .copied()
                .ok_or(BackendError::SourceGone)
        }
        fn update(&mut self, _h: &Self::Handle, _r: PanelRect) -> Result<(), BackendError> {
            if self.gone_on_update {
                return Err(BackendError::SourceGone);
            }
            self.updates += 1;
            Ok(())
        }
        fn unregister(&mut self, h: Self::Handle) {
            self.live.retain(|x| *x != h.0);
            self.unregisters += 1;
            if let Some(s) = &self.shared_unregisters {
                s.set(s.get() + 1);
            }
        }
    }

    fn tgt(h: u64) -> Option<PreviewTarget> {
        Some(PreviewTarget {
            hwnd: h,
            pid: 100 + h as u32,
        })
    }

    fn panel() -> PanelRect {
        PanelRect {
            left: 0,
            top: 0,
            right: 320,
            bottom: 180,
        }
    }

    fn fake_with(ids: &[u64]) -> Fake {
        let mut f = Fake::default();
        for &i in ids {
            f.windows.insert(i);
            f.pids.insert(i, 100 + i as u32);
            f.sizes.insert(i, (640, 360));
        }
        f
    }

    #[test]
    fn a_selected_window_is_registered_once_and_fitted() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        let s = c.frame(panel());
        assert_eq!(s, PreviewState::Showing { shown: panel() });
        assert_eq!(c.active_count(), 1);
        assert_eq!(c.backend().registers, 1);
        assert_eq!(c.backend().updates, 1);
    }

    #[test]
    fn unchanged_frames_do_not_touch_dwm_again() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        for _ in 0..50 {
            c.frame(panel());
        }
        assert_eq!((c.backend().registers, c.backend().updates), (1, 1));
        // a resized panel updates exactly once more
        c.frame(PanelRect {
            left: 0,
            top: 0,
            right: 200,
            bottom: 200,
        });
        assert_eq!(c.backend().updates, 2);
        assert_eq!(c.backend().registers, 1);
    }

    #[test]
    fn a_resized_source_is_refitted() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        c.frame(panel());
        // the window grows to a different aspect ratio: the fitted rectangle follows
        // (the fake reports the size per source id)
        let mut f = fake_with(&[1]);
        f.sizes.insert(1, (300, 900));
        let mut c2 = PreviewController::new(f, 99);
        c2.select(tgt(1));
        match c2.frame(panel()) {
            PreviewState::Showing { shown } => {
                assert!(shown.width() < shown.height() && shown.height() == 180)
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn repeated_selection_changes_never_hold_two_registrations() {
        let ids: Vec<u64> = (1..=5).collect();
        let mut c = PreviewController::new(fake_with(&ids), 99);
        for round in 0..1000u64 {
            c.select(tgt(1 + round % 5));
            c.frame(panel());
            assert!(c.active_count() <= 1);
        }
        assert_eq!(
            c.backend().max_live,
            1,
            "the old registration is released before the new one is made"
        );
        c.select(None);
        assert_eq!(c.backend().live.len(), 0);
        assert_eq!(c.backend().registers, c.backend().unregisters);
    }

    #[test]
    fn selecting_the_same_window_again_changes_nothing() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        c.frame(panel());
        c.select(tgt(1));
        c.frame(panel());
        assert_eq!((c.backend().registers, c.backend().unregisters), (1, 0));
    }

    #[test]
    fn closing_the_panel_releases_everything_and_reopening_shows_it_again() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        c.frame(panel());
        c.close_panel();
        assert_eq!(
            (c.active_count(), c.state(), c.backend().live.len()),
            (0, PreviewState::Idle, 0)
        );
        assert_eq!(c.target(), tgt(1));
        assert!(matches!(c.frame(panel()), PreviewState::Showing { .. }));
        assert_eq!(c.backend().registers, 2);
    }

    #[test]
    fn dropping_the_controller_releases_the_registration() {
        let unregistered = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let mut f = fake_with(&[1]);
        f.shared_unregisters = Some(std::rc::Rc::clone(&unregistered));
        {
            let mut c = PreviewController::new(f, 99);
            c.select(tgt(1));
            c.frame(panel());
            assert_eq!(unregistered.get(), 0);
        }
        assert_eq!(unregistered.get(), 1, "the drop released the thumbnail");
    }

    #[test]
    fn a_closed_source_is_reported_released_and_never_replaced() {
        let mut c = PreviewController::new(fake_with(&[1, 2]), 99);
        c.select(tgt(1));
        c.frame(panel());
        c.backend.windows.remove(&1);
        c.backend.sizes.remove(&1);
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::SourceClosed)
        );
        assert_eq!(c.active_count(), 0);
        // window 2 exists but was never selected: no automatic choice
        assert_eq!(c.backend().registered_sources, vec![1]);
        assert_eq!(c.target(), tgt(1));
    }

    #[test]
    fn a_source_that_vanishes_between_calls_is_reported_as_closed() {
        let mut f = fake_with(&[1]);
        f.gone_on_update = true;
        let mut c = PreviewController::new(f, 99);
        c.select(tgt(1));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::SourceClosed)
        );
        assert_eq!(c.backend().live.len(), 0);
    }

    #[test]
    fn a_stale_handle_that_names_no_window_is_never_registered() {
        let mut c = PreviewController::new(fake_with(&[]), 99);
        c.select(tgt(0xDEAD));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::SourceClosed)
        );
        assert_eq!(c.backend().registers, 0);
    }

    #[test]
    fn a_handle_reused_by_another_process_is_never_previewed() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        c.frame(panel());
        // the window closed and the same handle value now belongs to a window of ANOTHER process
        c.backend.pids.insert(1, 4242);
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::SourceClosed)
        );
        assert_eq!(c.active_count(), 0);
        c.frame(panel());
        assert_eq!(
            c.backend().registers,
            1,
            "no second registration for the foreign window"
        );
    }

    #[test]
    fn a_minimized_window_is_unavailable_and_released() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        c.frame(panel());
        c.backend.minimized.insert(1);
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Minimized)
        );
        assert_eq!(c.active_count(), 0);
        c.backend.minimized.remove(&1);
        assert!(
            matches!(c.frame(panel()), PreviewState::Showing { .. }),
            "restoring the window brings the preview back"
        );
    }

    #[test]
    fn a_capture_protected_window_is_never_registered() {
        let mut f = fake_with(&[1]);
        f.protected.insert(1);
        let mut c = PreviewController::new(f, 99);
        c.select(tgt(1));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Protected)
        );
        assert_eq!(c.backend().registers, 0);
    }

    #[test]
    fn a_registration_failure_is_reported_without_a_fallback() {
        let mut f = fake_with(&[1]);
        f.fail_register = true;
        let mut c = PreviewController::new(f, 99);
        c.select(tgt(1));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::NotAvailable)
        );
        assert_eq!(c.backend().registered_sources, Vec::<u64>::new());
    }

    #[test]
    fn a_panel_without_area_shows_nothing() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        let s = c.frame(PanelRect {
            left: 5,
            top: 5,
            right: 5,
            bottom: 50,
        });
        assert_eq!(s, PreviewState::Unavailable(Reason::TooSmall));
        assert_eq!(c.active_count(), 0);
    }

    #[test]
    fn no_selection_is_idle_and_registers_nothing() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        assert_eq!(c.frame(panel()), PreviewState::Idle);
        c.select(tgt(1));
        c.frame(panel());
        c.select(None);
        assert_eq!(c.frame(panel()), PreviewState::Idle);
        assert_eq!(c.backend().live.len(), 0);
    }
}
