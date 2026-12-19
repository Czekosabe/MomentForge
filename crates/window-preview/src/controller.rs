//! The preview controller: owns at most ONE thumbnail registration and is driven once per UI frame with the panel rectangle (physical pixels of the destination
//! window). All rules of REQ-PRV-01/02 live here and are tested on a fake backend (no window, no DWM).
//!
//! Rules: (1) at most one registration at any moment - a new selection releases the old registration BEFORE the new one is made; (2) closing the panel or
//! dropping the controller releases it; (3) a closed, minimized or capture-protected source is reported, never shown, and never replaced by another window or
//! the desktop (there is no code path that picks another source); (4) `DwmUpdateThumbnailProperties` is called only when the source size or the target
//! rectangle changed; (5) nothing is read, saved or logged from the picture - the controller never sees one.

use crate::identity::{Identity, LiveFacts, judge};
use crate::model::{PanelRect, PreviewState, Reason, fit_rect};

/// The window to preview: its handle, the process that owned it when it was selected, that process's creation time and a token of the window class and
/// process image ([`crate::facts_token`]). A handle that now belongs to another process, to a process created at another time or to a window of another class or
/// image is never previewed (see [`crate::identity`]): the picker could otherwise show the content of a window the user never chose. An incomplete choice
/// (a zero field) is never confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewTarget {
    pub hwnd: u64,
    pub pid: u32,
    pub created: u64,
    pub facts: u64,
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
    /// The identity facts the system reports for the handle right now (see [`LiveFacts`]); `pid` is the chosen process id.
    fn live_facts(&mut self, hwnd: u64, pid: u32) -> LiveFacts;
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

/// How many frames a thumbnail stays unregistered after its identity could not be confirmed right after the registration.
const RETRY_HOLD_FRAMES: u32 = 6;

/// The single-thumbnail controller. See the module documentation for the rules.
#[derive(Debug)]
pub struct PreviewController<B: ThumbnailBackend> {
    backend: B,
    dest: u64,
    target: Option<PreviewTarget>,
    active: Option<Active<B::Handle>>,
    state: PreviewState,
    /// Frames to wait before registering again after an identity that could not be confirmed right after a registration (no register/unregister cycle on
    /// every frame when a fact is intermittently unreadable).
    hold: u32,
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
            hold: 0,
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
        self.hold = 0;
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
        if !self.backend.is_window(src) {
            return self.unavailable(Reason::SourceClosed);
        }
        if self.hold > 0 {
            self.hold -= 1;
            return self.unavailable(Reason::Unconfirmed);
        }
        if let Some(r) = self.identity_problem(target) {
            return self.unavailable(r);
        }
        if self.backend.is_protected(src) {
            return self.unavailable(Reason::Protected);
        }
        if self.backend.is_minimized(src) {
            return self.unavailable(Reason::Minimized);
        }
        if self.active.is_none() {
            match self.backend.register(self.dest, src) {
                Ok(handle) => {
                    self.active = Some(Active { handle, last: None });
                    // the window may have been replaced between the check above and the registration: look again, release at once when it was
                    if let Some(r) = self.identity_problem(target) {
                        if r == Reason::Unconfirmed {
                            self.hold = RETRY_HOLD_FRAMES;
                        }
                        return self.unavailable(r);
                    }
                }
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

    /// `None` when the chosen window is confirmed; otherwise why nothing may be shown (another window under the handle = closed; unreadable = unconfirmed).
    fn identity_problem(&mut self, target: PreviewTarget) -> Option<Reason> {
        let live = self.backend.live_facts(target.hwnd, target.pid);
        match judge(&target, &live) {
            Identity::Confirmed => None,
            Identity::Mismatch => Some(Reason::SourceClosed),
            Identity::Unconfirmed => Some(Reason::Unconfirmed),
        }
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
        starts: HashMap<u32, u64>,
        facts: HashMap<u64, u64>,
        unreadable_start: HashSet<u32>,
        unreadable_owner: HashSet<u64>,
        /// the window handle `h` is re-created under the SAME value by the same process right after the first identity check (the race)
        swap_after_register: Option<(u64, u32)>,
        /// the owner of window `h` becomes unreadable once something is registered (an intermittent access problem)
        unreadable_after_register: Option<u64>,
        live_calls: u32,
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
        fn live_facts(&mut self, h: u64, pid: u32) -> LiveFacts {
            self.live_calls += 1;
            if let Some((hh, other)) = self.swap_after_register
                && hh == h
                && self.registers > 0
            {
                self.pids.insert(h, other);
            }
            let flaky = self.unreadable_after_register == Some(h) && self.registers > 0;
            LiveFacts {
                window_exists: self.windows.contains(&h),
                owner_pid: if self.unreadable_owner.contains(&h) || flaky {
                    None
                } else {
                    self.pids.get(&h).copied()
                },
                process_start: if self.unreadable_start.contains(&pid) {
                    None
                } else {
                    self.starts.get(&pid).copied()
                },
                facts: self.facts.get(&h).copied(),
            }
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
            created: 5000 + h,
            facts: 77,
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
            f.starts.insert(100 + i as u32, 5000 + i);
            f.facts.insert(i, 77);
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

    // ---- Task 045: identity of the source (REQ-PRV-04, L-252) ----

    #[test]
    fn a_process_id_reused_with_another_creation_time_is_never_previewed() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        assert!(matches!(c.frame(panel()), PreviewState::Showing { .. }));
        // same handle, same pid, but the process was created later (a recycled process id)
        c.backend.starts.insert(101, 999_999);
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::SourceClosed)
        );
        assert_eq!(c.active_count(), 0);
    }

    #[test]
    fn a_window_of_another_class_or_image_under_the_same_handle_is_never_previewed() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        c.frame(panel());
        c.backend.facts.insert(1, 78);
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::SourceClosed)
        );
        assert_eq!(c.active_count(), 0);
    }

    #[test]
    fn identity_data_that_cannot_be_read_means_no_preview_and_no_registration() {
        // access denied for the process start
        let mut f = fake_with(&[1]);
        f.unreadable_start.insert(101);
        let mut c = PreviewController::new(f, 99);
        c.select(tgt(1));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Unconfirmed)
        );
        assert_eq!(c.backend().registers, 0);
        // the owner cannot be read
        let mut f = fake_with(&[2]);
        f.unreadable_owner.insert(2);
        let mut c = PreviewController::new(f, 99);
        c.select(tgt(2));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Unconfirmed)
        );
        assert_eq!(c.backend().registers, 0);
    }

    #[test]
    fn it_recovers_when_the_unreadable_fact_becomes_readable_again() {
        let mut f = fake_with(&[1]);
        f.unreadable_start.insert(101);
        let mut c = PreviewController::new(f, 99);
        c.select(tgt(1));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Unconfirmed)
        );
        c.backend.unreadable_start.clear();
        assert!(matches!(c.frame(panel()), PreviewState::Showing { .. }));
    }

    #[test]
    fn an_incomplete_choice_is_never_registered() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(Some(PreviewTarget {
            created: 0,
            ..tgt(1).unwrap()
        }));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Unconfirmed)
        );
        assert_eq!(c.backend().registers, 0);
        c.select(Some(PreviewTarget {
            facts: 0,
            ..tgt(1).unwrap()
        }));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Unconfirmed)
        );
        assert_eq!(c.backend().registers, 0);
    }

    #[test]
    fn a_window_replaced_between_the_check_and_the_registration_is_released_at_once() {
        // the first check passes, the registration happens, and the handle is taken over by another process right then: the second check releases it
        let mut f = fake_with(&[1]);
        f.swap_after_register = Some((1, 4242));
        let mut c = PreviewController::new(f, 99);
        c.select(tgt(1));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::SourceClosed)
        );
        assert_eq!(c.active_count(), 0, "nothing stays registered");
        assert_eq!(c.backend().registers, 1);
        assert_eq!(c.backend().unregisters, 1);
        assert_eq!(c.backend().live.len(), 0);
    }

    #[test]
    fn an_intermittently_unreadable_fact_does_not_cause_a_register_cycle_on_every_frame() {
        let mut f = fake_with(&[1]);
        f.unreadable_after_register = Some(1);
        let mut c = PreviewController::new(f, 99);
        c.select(tgt(1));
        for _ in 0..(RETRY_HOLD_FRAMES + 1) {
            assert_eq!(
                c.frame(panel()),
                PreviewState::Unavailable(Reason::Unconfirmed)
            );
        }
        assert_eq!(
            c.backend().registers,
            1,
            "held for {RETRY_HOLD_FRAMES} frames, not registered again each frame"
        );
        assert_eq!(c.active_count(), 0);
        // after the hold the identity is looked at again (the fact is still unreadable here, so nothing is registered)
        let calls = c.backend().live_calls;
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Unconfirmed)
        );
        assert_eq!(c.backend().live_calls, calls + 1);
        assert_eq!(c.backend().registers, 1);
    }

    #[test]
    fn the_identity_is_checked_before_and_after_the_registration_and_on_every_frame() {
        let mut c = PreviewController::new(fake_with(&[1]), 99);
        c.select(tgt(1));
        c.frame(panel());
        assert_eq!(
            c.backend().live_calls,
            2,
            "before and right after the registration"
        );
        c.frame(panel());
        c.frame(panel());
        assert_eq!(c.backend().live_calls, 4, "once per later frame");
    }

    #[test]
    fn a_closed_and_re_created_window_under_a_new_handle_is_another_choice() {
        let mut c = PreviewController::new(fake_with(&[1, 2]), 99);
        c.select(tgt(1));
        c.frame(panel());
        c.backend.windows.remove(&1);
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::SourceClosed)
        );
        // the re-created window has another handle: it is previewed only when the user chooses it
        assert_eq!(c.backend().registers, 1);
        assert_eq!(c.target(), tgt(1));
    }
}
