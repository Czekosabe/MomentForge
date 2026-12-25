//! The hotkey registrar thread (Task 035, Phase 06-I, ADR 0067): the only unsafe part of the global hotkeys.
//!
//! One dedicated thread owns every registration (Microsoft: `UnregisterHotKey` frees a hot key registered "by the calling thread", and with
//! `hWnd = NULL` the `WM_HOTKEY` is posted to the queue of the registering thread):
//!
//! * start: the thread creates its message queue with `PeekMessageW(PM_NOREMOVE)` (the pattern of the `PostThreadMessageW` documentation) and only
//!   then reports its id; a thread that could not start is a typed error, never "no hotkeys";
//! * loop: `GetMessageW(NULL)`; `-1` is an error (the thread releases everything and ends); `WM_APP+0x35` wakes it for commands from the bounded
//!   command channel; `WM_HOTKEY` goes through [`Registrar::on_hotkey`] (only an armed registration whose keys match triggers an action);
//! * every registration uses `MOD_NOREPEAT`; what to register is decided by the safe [`Registrar`] (fresh ids, new-before-old on a change,
//!   failed releases disarmed and retried);
//! * stop: a command; the thread releases everything, reports what could not be released and ends; the caller waits a bounded time and reports
//!   "not confirmed" when the thread does not answer — never a silent success.
//!
//! The thread has no window, so no modal loop can swallow its thread messages. `WM_HOTKEY` is not authenticated: any process of the same desktop
//! and integrity level can post it; the action it triggers is exactly what the button of the UI could do (ADR 0067 §6).

#![allow(unsafe_code)] // RegisterHotKey/UnregisterHotKey and the thread message queue only; SAFETY comments below

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_USER,
};

use crate::hotkeys::{
    ApplyReport, Binding, HotkeyAction, HotkeySys, MOD_NOREPEAT, Registrar, ReleaseFailure,
};

/// The thread message that wakes the registrar for commands.
const WM_WAKE: u32 = WM_APP + 0x35;
/// Commands waiting for the thread (the UI sends at most one per change of the configuration).
const CMD_CAPACITY: usize = 16;
/// Triggered actions waiting for the UI; when full, further triggers are counted and dropped (the thread never waits for the UI).
const EVENT_CAPACITY: usize = 32;

/// The Win32 error code of a `windows` error (`HRESULT_FROM_WIN32` back to the code; other values as they are).
fn win32_code(e: &windows::core::Error) -> u32 {
    let h = e.code().0 as u32;
    if h & 0xFFFF_0000 == 0x8007_0000 {
        h & 0xFFFF
    } else {
        h
    }
}

/// The real system: both calls run on the registrar thread (the only owner of this value).
#[derive(Debug)]
struct Win32Sys;

impl HotkeySys for Win32Sys {
    fn register(&mut self, id: u16, mods: u32, vk: u16) -> Result<(), u32> {
        // SAFETY: plain value arguments; hWnd NULL associates the hot key with this thread's queue; id is in 1..=0xBFFF (application range).
        unsafe {
            RegisterHotKey(
                None,
                i32::from(id),
                HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT),
                u32::from(vk),
            )
        }
        .map_err(|e| win32_code(&e))
    }

    fn unregister(&mut self, id: u16) -> Result<(), u32> {
        // SAFETY: plain value arguments; called on the thread that registered the id (the registrar thread).
        unsafe { UnregisterHotKey(None, i32::from(id)) }.map_err(|e| win32_code(&e))
    }
}

/// A triggered action (only from an armed registration whose keys matched).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    pub action: HotkeyAction,
    pub binding: Binding,
}

/// What the thread reports about the state of the registrations; overwritten on every change (never lost in a full queue).
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// The generation of the last applied configuration (0 = none yet).
    pub generation: u64,
    pub report: ApplyReport,
    /// `GetMessageW` returned -1 (the thread ended): the code.
    pub fault: Option<u32>,
}

/// Counters of the thread.
#[derive(Debug, Default)]
pub struct Counters {
    pub triggered: AtomicU64,
    /// Triggers dropped because the UI did not take them in time.
    pub dropped: AtomicU64,
    /// `WM_HOTKEY` that matched no armed registration.
    pub stale: AtomicU64,
}

enum Cmd {
    Apply {
        generation: u64,
        wanted: Vec<(HotkeyAction, Binding)>,
    },
    Quit,
}

/// Why the service could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    Spawn(String),
    /// The thread ended before it reported its message queue.
    NotReady,
    /// The command queue is full (the thread does not keep up).
    Busy,
    /// The thread is gone.
    Gone,
    /// `PostThreadMessageW` failed (code).
    Wake(u32),
}

impl ServiceError {
    /// The error as a message of the interface language (LOC-1); the details are diagnostic and shown as they are.
    pub fn msg(&self) -> localization::Msg {
        use localization::Msg;
        match self {
            ServiceError::Spawn(e) => Msg::new("hk.service.spawn").text("detail", e.clone()),
            ServiceError::NotReady => Msg::new("hk.service.not-ready"),
            ServiceError::Busy => Msg::new("hk.service.busy"),
            ServiceError::Gone => Msg::new("hk.service.gone"),
            ServiceError::Wake(c) => Msg::new("hk.service.wake").text("code", c.to_string()),
        }
    }
}

/// The result of stopping the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopResult {
    /// The thread released everything it could and ended; the list holds what the system did not confirm.
    Stopped(Vec<ReleaseFailure>),
    /// The thread did not answer in time: the release is NOT confirmed.
    NotConfirmed,
}

/// The running registrar thread.
#[derive(Debug)]
pub struct HotkeyService {
    tid: u32,
    /// None after a stop: dropping the sender also ends the thread when the queue was full (the thread treats a closed channel as Quit).
    cmd: Option<SyncSender<Cmd>>,
    triggers: Receiver<Trigger>,
    status: Arc<Mutex<Status>>,
    counters: Arc<Counters>,
    done: Receiver<Vec<ReleaseFailure>>,
    join: Option<JoinHandle<()>>,
    stopped: bool,
}

type Waker = Arc<dyn Fn() + Send + Sync>;

impl HotkeyService {
    /// Starts the thread and waits (at most 2 s) until its message queue exists.
    pub fn start(waker: Waker) -> Result<HotkeyService, ServiceError> {
        Self::start_inner(waker, false)
    }

    fn start_inner(waker: Waker, fictional: bool) -> Result<HotkeyService, ServiceError> {
        let (ready_tx, ready_rx) = sync_channel::<u32>(1);
        let (cmd_tx, cmd_rx) = sync_channel::<Cmd>(CMD_CAPACITY);
        let (trig_tx, trig_rx) = sync_channel::<Trigger>(EVENT_CAPACITY);
        let (done_tx, done_rx) = sync_channel::<Vec<ReleaseFailure>>(1);
        let status = Arc::new(Mutex::new(Status::default()));
        let counters = Arc::new(Counters::default());
        let (st, ct) = (Arc::clone(&status), Arc::clone(&counters));
        let join = std::thread::Builder::new()
            .name("mf-hotkeys".into())
            .spawn(move || {
                #[cfg(test)]
                if fictional {
                    return run(
                        ready_tx,
                        cmd_rx,
                        trig_tx,
                        done_tx,
                        st,
                        ct,
                        waker,
                        crate::fictional::FictionalHotkeys,
                    );
                }
                let _ = fictional;
                run(ready_tx, cmd_rx, trig_tx, done_tx, st, ct, waker, Win32Sys);
            })
            .map_err(|e| ServiceError::Spawn(e.kind().to_string()))?;
        let tid = ready_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| ServiceError::NotReady)?;
        Ok(HotkeyService {
            tid,
            cmd: Some(cmd_tx),
            triggers: trig_rx,
            status,
            counters,
            done: done_rx,
            join: Some(join),
            stopped: false,
        })
    }

    /// Task 056: the same service on a stand-in registrar (nothing is registered in the system) - for the tests of the view tree and the evidence build.
    #[cfg(test)]
    pub fn start_fictional(waker: Waker) -> Result<HotkeyService, ServiceError> {
        Self::start_inner(waker, true)
    }

    /// The id of the registrar thread (event log; a test posts `WM_HOTKEY` to it).
    pub fn thread_id(&self) -> u32 {
        self.tid
    }

    fn send(&self, c: Cmd) -> Result<(), ServiceError> {
        let Some(cmd) = &self.cmd else {
            return Err(ServiceError::Gone);
        };
        match cmd.try_send(c) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(ServiceError::Busy),
            Err(TrySendError::Disconnected(_)) => return Err(ServiceError::Gone),
        }
        post(self.tid, WM_WAKE, 0, 0).map_err(ServiceError::Wake)
    }

    /// Asks the thread to make the registrations equal to `wanted`; the result appears in [`HotkeyService::status`] with this generation.
    pub fn apply(
        &self,
        generation: u64,
        wanted: Vec<(HotkeyAction, Binding)>,
    ) -> Result<(), ServiceError> {
        self.send(Cmd::Apply { generation, wanted })
    }

    /// The last reported state of the registrations.
    pub fn status(&self) -> Status {
        self.status
            .lock()
            .map_or_else(|p| p.into_inner().clone(), |s| s.clone())
    }

    pub fn counters(&self) -> &Counters {
        &self.counters
    }

    /// Triggers waiting for the UI (`Err(Gone)` when the thread ended).
    pub fn take_triggers(&self) -> Result<Vec<Trigger>, ServiceError> {
        let mut v = Vec::new();
        loop {
            match self.triggers.try_recv() {
                Ok(t) => v.push(t),
                Err(TryRecvError::Empty) => return Ok(v),
                Err(TryRecvError::Disconnected) => {
                    return if v.is_empty() {
                        Err(ServiceError::Gone)
                    } else {
                        Ok(v)
                    };
                }
            }
        }
    }

    /// Releases every registration and ends the thread, waiting at most `timeout` for its confirmation.
    pub fn stop(mut self, timeout: Duration) -> StopResult {
        self.stop_inner(timeout)
    }

    fn stop_inner(&mut self, timeout: Duration) -> StopResult {
        if self.stopped {
            return StopResult::NotConfirmed;
        }
        self.stopped = true;
        // the thread may already have ended (fault): its final report is then already waiting. If the command queue is full the Quit is
        // not queued: the sender is dropped anyway and the thread is woken, so it ends after the queued commands (closed channel = Quit).
        let _ = self.send(Cmd::Quit);
        self.cmd = None;
        let _ = post(self.tid, WM_WAKE, 0, 0);
        match self.done.recv_timeout(timeout) {
            Ok(unreleased) => {
                if let Some(j) = self.join.take() {
                    let _ = j.join();
                }
                StopResult::Stopped(unreleased)
            }
            // not confirmed: the thread is left alone (never joined without a bound); the process end releases what it holds
            Err(_) => StopResult::NotConfirmed,
        }
    }
}

impl Drop for HotkeyService {
    fn drop(&mut self) {
        if !self.stopped {
            let _ = self.stop_inner(Duration::from_secs(1));
        }
    }
}

fn post(tid: u32, msg: u32, wparam: usize, lparam: isize) -> Result<(), u32> {
    // SAFETY: plain value arguments; the system checks the thread id and the target queue (no pointers are passed).
    unsafe { PostThreadMessageW(tid, msg, WPARAM(wparam), LPARAM(lparam)) }
        .map_err(|e| win32_code(&e))
}

impl HotkeyService {
    /// Posts a `WM_HOTKEY` to THIS service's own registrar thread — used ONLY by tests and the probe to drive the handling path (it proves the
    /// handling of the message, not a physical key press). L-260: the product executable has no way to post to any other thread; the thread id
    /// is never taken from outside. A test of another process uses the separate test tool `mf-hotkey-post`, which verifies its target.
    pub fn post_hotkey(&self, id: usize, lparam: isize) -> Result<(), u32> {
        post(self.tid, WM_HOTKEY, id, lparam)
    }
}

#[allow(clippy::too_many_arguments)]
fn run<S: HotkeySys>(
    ready: SyncSender<u32>,
    cmds: Receiver<Cmd>,
    triggers: SyncSender<Trigger>,
    done: SyncSender<Vec<ReleaseFailure>>,
    status: Arc<Mutex<Status>>,
    counters: Arc<Counters>,
    waker: Waker,
    sys: S,
) {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid, writable MSG; PM_NOREMOVE leaves the queue as it is. The call makes the system create this thread's message
    // queue before the id is handed out (PostThreadMessageW fails for a thread without a queue).
    let _ = unsafe { PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE) };
    // SAFETY: no arguments; returns the id of the calling thread.
    let tid = unsafe { GetCurrentThreadId() };
    if ready.send(tid).is_err() {
        return;
    }
    let mut reg = Registrar::new(sys);
    let set_status = |f: &mut dyn FnMut(&mut Status)| {
        let mut g = status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut g);
    };
    loop {
        // SAFETY: `msg` is a valid, writable MSG; hWnd NULL retrieves the thread messages of this thread (it owns no windows).
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 == -1 {
            let code = windows::core::Error::from_thread();
            set_status(&mut |s| s.fault = Some(win32_code(&code)));
            break;
        }
        if r.0 == 0 {
            break; // WM_QUIT (never posted by this program; handled anyway)
        }
        match msg.message {
            WM_HOTKEY => {
                if let Some((action, binding)) = reg.on_hotkey(msg.wParam.0, msg.lParam.0) {
                    counters.triggered.fetch_add(1, Ordering::Relaxed);
                    if triggers.try_send(Trigger { action, binding }).is_err() {
                        counters.dropped.fetch_add(1, Ordering::Relaxed);
                    }
                    waker();
                } else {
                    counters.stale.store(reg.stale, Ordering::Relaxed);
                }
            }
            WM_WAKE => {
                let mut quit = false;
                loop {
                    match cmds.try_recv() {
                        Ok(Cmd::Apply { generation, wanted }) => {
                            let report = reg.apply(&wanted);
                            set_status(&mut |s| {
                                s.generation = generation;
                                s.report = report.clone();
                            });
                            waker();
                        }
                        Ok(Cmd::Quit) | Err(TryRecvError::Disconnected) => {
                            quit = true;
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                    }
                }
                if quit {
                    break;
                }
            }
            _ => {}
        }
    }
    let unreleased = reg.release_all();
    set_status(&mut |s| s.report.unreleased = unreleased.clone());
    let _ = done.try_send(unreleased);
    waker();
}

#[cfg(test)]
mod tests {
    //! Real `RegisterHotKey` in the test process itself: combinations with F13–F24 that keyboards practically never send, held for milliseconds.
    use super::*;
    use crate::hotkeys::{RegOutcome, hotkey_lparam};
    use std::time::Instant;

    fn b(s: &str) -> Binding {
        Binding::parse(s).expect("binding")
    }

    fn wait_status(s: &HotkeyService, generation: u64) -> Status {
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            let st = s.status();
            if st.generation == generation || Instant::now() > end {
                return st;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_triggers(s: &HotkeyService) -> Vec<Trigger> {
        let end = Instant::now() + Duration::from_millis(500);
        let mut v = Vec::new();
        while Instant::now() < end {
            v.extend(s.take_triggers().expect("alive"));
            if !v.is_empty() {
                // a little longer: a duplicate would arrive right behind
                std::thread::sleep(Duration::from_millis(50));
                v.extend(s.take_triggers().expect("alive"));
                return v;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        v
    }

    #[test]
    fn real_registration_handling_path_stale_events_and_release() {
        const A: HotkeyAction = HotkeyAction::ToggleRecording;
        let svc = HotkeyService::start(Arc::new(|| {})).expect("start");
        let x = b("Ctrl+Alt+Shift+F21");
        svc.apply(1, vec![(A, x)]).expect("apply");
        let st = wait_status(&svc, 1);
        let RegOutcome::Registered { id } = st.report.results[0].2.clone() else {
            panic!("not registered: {:?}", st.report);
        };
        // the handling path of WM_HOTKEY (posted to our own thread: not a physical key press)
        svc.post_hotkey(usize::from(id), hotkey_lparam(x))
            .expect("post");
        assert_eq!(
            wait_triggers(&svc),
            vec![Trigger {
                action: A,
                binding: x
            }]
        );
        // a second registration of the same keys by this process (another id) is refused by the system: a real conflict
        let mut other = Win32Sys;
        assert_eq!(
            other.register(0xB000, x.mods, x.vk),
            Err(crate::hotkeys::ERROR_HOTKEY_ALREADY_REGISTERED)
        );
        // change: the old id is released, an event of the old id still arriving triggers nothing
        let y = b("Ctrl+Alt+Shift+F20");
        svc.apply(2, vec![(A, y)]).expect("apply");
        let st = wait_status(&svc, 2);
        let RegOutcome::Registered { id: id2 } = st.report.results[0].2.clone() else {
            panic!("{:?}", st.report);
        };
        assert_ne!(id, id2);
        svc.post_hotkey(usize::from(id), hotkey_lparam(x))
            .expect("post");
        assert!(
            wait_triggers(&svc).is_empty(),
            "stale event of the old combination"
        );
        assert_eq!(
            other.register(0xB000, x.mods, x.vk),
            Ok(()),
            "the old combination is really free again"
        );
        assert_eq!(other.unregister(0xB000), Ok(()));
        // switched off: released for real
        svc.apply(3, vec![]).expect("apply");
        wait_status(&svc, 3);
        svc.post_hotkey(usize::from(id2), hotkey_lparam(y))
            .expect("post");
        assert!(wait_triggers(&svc).is_empty());
        assert!(svc.counters().stale.load(Ordering::Relaxed) >= 2);
        assert_eq!(
            svc.stop(Duration::from_secs(2)),
            StopResult::Stopped(vec![])
        );
        let mut again = Win32Sys;
        assert_eq!(
            again.register(0xB001, y.mods, y.vk),
            Ok(()),
            "released at stop"
        );
        assert_eq!(again.unregister(0xB001), Ok(()));
        // releasing an id that is not registered reports the system's code (used for the "not confirmed" state)
        assert_eq!(
            again.unregister(0xB001),
            Err(crate::hotkeys::ERROR_HOTKEY_NOT_REGISTERED)
        );
    }

    #[test]
    fn a_burst_of_events_is_bounded_and_counted() {
        const A: HotkeyAction = HotkeyAction::ToggleRecording;
        let svc = HotkeyService::start(Arc::new(|| {})).expect("start");
        let x = b("Ctrl+Alt+Shift+F19");
        svc.apply(1, vec![(A, x)]).expect("apply");
        let st = wait_status(&svc, 1);
        let RegOutcome::Registered { id } = st.report.results[0].2.clone() else {
            panic!("{:?}", st.report);
        };
        for _ in 0..(EVENT_CAPACITY + 20) {
            svc.post_hotkey(usize::from(id), hotkey_lparam(x))
                .expect("post");
        }
        let end = Instant::now() + Duration::from_secs(2);
        while svc.counters().triggered.load(Ordering::Relaxed) < (EVENT_CAPACITY + 20) as u64
            && Instant::now() < end
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        let got = svc.take_triggers().expect("alive").len();
        assert_eq!(got, EVENT_CAPACITY, "the queue to the UI is bounded");
        assert_eq!(svc.counters().dropped.load(Ordering::Relaxed), 20);
        assert_eq!(
            svc.stop(Duration::from_secs(2)),
            StopResult::Stopped(vec![])
        );
    }
}

#[cfg(test)]
mod replay_real_tests {
    //! Task 053: the Instant Replay actions on the real `RegisterHotKey`, with OWN free test combinations only (Ctrl+Alt+Shift+F22/F23: keys that keyboards
    //! practically never send, held for milliseconds, released at the end and confirmed free). Three things are kept apart:
    //! 1. REGISTRATION: the system accepted both combinations, refuses a second owner (a real conflict) and has them free again after the release;
    //! 2. HANDLING: a WM_HOTKEY posted to the registrar thread of this very process (not a key press) reaches the right action exactly once;
    //! 3. a PHYSICAL key press is NOT RUN here (no input injection, no hook, no foreign focus).
    use super::*;
    use crate::hotkeys::{RegOutcome, hotkey_lparam};
    use std::time::Instant;

    fn b(s: &str) -> Binding {
        Binding::parse(s).expect("binding")
    }

    fn wait_generation(s: &HotkeyService, generation: u64) -> Status {
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            let st = s.status();
            if st.generation == generation || Instant::now() > end {
                return st;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn triggers(s: &HotkeyService) -> Vec<Trigger> {
        let end = Instant::now() + Duration::from_millis(500);
        let mut v = Vec::new();
        while Instant::now() < end {
            v.extend(s.take_triggers().expect("alive"));
            if !v.is_empty() {
                std::thread::sleep(Duration::from_millis(50));
                v.extend(s.take_triggers().expect("alive"));
                return v;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        v
    }

    #[test]
    fn the_replay_actions_register_on_own_test_combinations_are_handled_once_and_released() {
        let svc = HotkeyService::start(Arc::new(|| {})).expect("start");
        let (save, toggle) = (b("Ctrl+Alt+Shift+F22"), b("Ctrl+Alt+Shift+F23"));
        svc.apply(
            1,
            vec![
                (HotkeyAction::SaveReplay, save),
                (HotkeyAction::ToggleReplay, toggle),
            ],
        )
        .expect("apply");
        let st = wait_generation(&svc, 1);
        let ids: Vec<u16> = st
            .report
            .results
            .iter()
            .map(|(_, _, r)| match r {
                RegOutcome::Registered { id } => *id,
                other => panic!("not registered: {other:?} in {:?}", st.report),
            })
            .collect();
        assert_eq!(
            ids.len(),
            2,
            "REGISTRATION: both combinations were accepted by the system"
        );
        // HANDLING (own process, posted message): each id reaches ITS action, once
        for (id, action, binding) in [
            (ids[0], HotkeyAction::SaveReplay, save),
            (ids[1], HotkeyAction::ToggleReplay, toggle),
        ] {
            svc.post_hotkey(usize::from(id), hotkey_lparam(binding))
                .expect("post");
            assert_eq!(
                triggers(&svc),
                vec![Trigger { action, binding }],
                "HANDLING of {action:?}"
            );
        }
        // a conflict: another owner of the same keys is refused by the system, and the refusal is what the panel would say
        let mut other = Win32Sys;
        assert_eq!(
            other.register(0xB001, save.mods, save.vk),
            Err(crate::hotkeys::ERROR_HOTKEY_ALREADY_REGISTERED)
        );
        assert_eq!(
            other.register(0xB002, toggle.mods, toggle.vk),
            Err(crate::hotkeys::ERROR_HOTKEY_ALREADY_REGISTERED)
        );
        // release, and confirmation that they are really free (the test takes them and gives them back)
        svc.apply(2, vec![]).expect("apply");
        wait_generation(&svc, 2);
        for (id, binding) in [(0xB001u16, save), (0xB002, toggle)] {
            assert_eq!(
                other.register(id, binding.mods, binding.vk),
                Ok(()),
                "RELEASE: {binding:?} is free again"
            );
            assert_eq!(other.unregister(id), Ok(()));
        }
        // a message of a released id triggers nothing
        svc.post_hotkey(usize::from(ids[0]), hotkey_lparam(save))
            .expect("post");
        assert!(triggers(&svc).is_empty(), "a stale event after the release");
        let stop = svc.stop(Duration::from_secs(3));
        println!(
            "REPLAY-HOTKEYS registered {ids:?}, handled by posted message, conflict refused, released and confirmed free; physical key press NOT RUN; stop: {stop:?}"
        );
    }
}
