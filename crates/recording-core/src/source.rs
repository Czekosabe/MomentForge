//! The common capture source model (Task 033, Phase 06-F, ADR 0065).
//!
//! One model for every kind of picture source - an automatically detected game, a window the user chose, a monitor the user chose - in front of ONE
//! recording engine (the [`FrameFeed`] seam, the session state machine and the pipeline of this crate). The model keeps apart what must never be merged:
//!
//! * **discovery** - a [`Candidate`] says that a source exists, what it is and whether it can be captured now. Listing candidates never captures anything:
//!   the only way to a picture is [`SourceSlot::start`], which needs a selection AND a grant;
//! * **selection** - the user's explicit choice of ONE candidate ([`SourceSlot::select`]); it is bound to that candidate's identity, never to its label;
//! * **authorisation** - a [`Grant`] issued by a [`SourcePolicy`] for exactly the selected identity ([`SourceSlot::authorize`]); a selection is not a grant,
//!   and a picture source never authorises any audio source (REQ-SRC-10);
//! * **active session** - [`SourceSlot::start`] asks the [`CaptureBackend`] of the source's kind to verify the identity again and open the feed; the feed
//!   must be bound to the granted identity;
//! * **loss, refusal, unsupported** - a lost source is a state ([`SlotState::Lost`]); only the SAME identity may come back; anything else is counted and
//!   refused; the slot never switches to another window, monitor or the desktop. A source that ended needs a new selection and a new grant (a window that an
//!   application re-created is a new identity).
//!
//! What is implemented and verified in this step: the model, the window backend of `capture-win` (own test windows only), stand-in backends in tests. A
//! monitor (Task 036, Phase 06-H, ADR 0068) has a complete identity - logical source + physical target + fingerprints - and a session binding
//! (`pid 0`, `created` = the fingerprint, `hwnd` = the HMONITOR); its live capture backend stays blocked in `capture-win` until it is verified on real
//! hardware. Games are refused by the default policy until the real game test (D-149).

use crate::RecError;
use crate::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
use crate::session::SourceBinding;
use std::fmt;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The three equal kinds of picture source (REQ-SRC-04).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// A game found by Game Discovery and recorded through its window.
    Game,
    /// A window the user chose.
    Window,
    /// A whole monitor the user chose (never all monitors at once).
    Monitor,
}

/// The identity of ONE window instance: process id + process creation time + window handle (a recycled id or handle never matches), the window class and
/// a proof token issued at discovery (for test windows: the random nonce in their title; empty when the discovery has no such proof).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowIdentity {
    pub binding: SourceBinding,
    pub class: String,
    pub token: String,
}

/// The identity of one monitor source (Phase 06-H, ADR 0068). The LOGICAL source Windows composes (GDI view name + CCD adapter LUID + CCD source id),
/// the HMONITOR it had when it was verified, a token of the PHYSICAL target (a salted hash; the raw device data never leave the reader) and two salted
/// fingerprints: of this monitor with its geometry, and of the whole topology. No single part is an identity: two identities are equal only when every
/// part is. The values of one application session are not comparable with another session (the salt changes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorIdentity {
    /// The GDI view name (`\\.\DISPLAYn`) of the logical source.
    pub device: String,
    /// The CCD adapter LUID of the logical source.
    pub adapter_luid: u64,
    /// The CCD source id of the logical source on that adapter.
    pub output: u32,
    /// The HMONITOR at verification (the handle a capture item is created for).
    pub hmonitor: u64,
    /// Salted token of the physical target (CCD target, device path, EDID ids, connector); never the raw data.
    pub target: u64,
    /// Salted hash of every part above and of the geometry (position, mode size, rotation, refresh rate); never 0.
    pub fingerprint: u64,
    /// Salted hash of the whole topology the monitor was verified in; never 0.
    pub topology: u64,
}

impl MonitorIdentity {
    /// A complete stand-in identity for refusal tests: never enumerated, never matches a real topology (its values are not salted hashes of anything).
    pub fn stand_in(device: &str, adapter_luid: u64, output: u32) -> Self {
        MonitorIdentity {
            device: device.into(),
            adapter_luid,
            output,
            hmonitor: 1,
            target: 1,
            fingerprint: 1,
            topology: 1,
        }
    }
}

/// The identity of a detected game: the verified window of the game's process and its executable (contract for Phase 06-J).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameIdentity {
    pub window: WindowIdentity,
    pub executable: String,
}

/// What a source IS. Labels (titles, names) are never part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceIdentity {
    Window(WindowIdentity),
    Monitor(MonitorIdentity),
    Game(GameIdentity),
}

impl SourceIdentity {
    pub fn kind(&self) -> SourceKind {
        match self {
            SourceIdentity::Window(_) => SourceKind::Window,
            SourceIdentity::Monitor(_) => SourceKind::Monitor,
            SourceIdentity::Game(_) => SourceKind::Game,
        }
    }

    /// True when every part of the identity is known; a partial identity is never selected.
    pub fn is_complete(&self) -> bool {
        let win = |w: &WindowIdentity| {
            w.binding.pid != 0
                && w.binding.created != 0
                && w.binding.hwnd != 0
                && !w.class.is_empty()
        };
        match self {
            SourceIdentity::Window(w) => win(w),
            SourceIdentity::Monitor(m) => {
                !m.device.is_empty()
                    && m.adapter_luid != 0
                    && m.hmonitor != 0
                    && m.target != 0
                    && m.fingerprint != 0
                    && m.topology != 0
            }
            SourceIdentity::Game(g) => win(&g.window) && !g.executable.is_empty(),
        }
    }

    /// The binding the recording session watches. A monitor (ADR 0068): no process (`pid 0`), its fingerprint as `created` (never 0, so the session
    /// accepts it) and its HMONITOR as `hwnd`; `None` for an incomplete monitor identity.
    pub fn session_binding(&self) -> Option<SourceBinding> {
        match self {
            SourceIdentity::Window(w) => Some(w.binding),
            SourceIdentity::Game(g) => Some(g.window.binding),
            SourceIdentity::Monitor(m) if self.is_complete() => Some(SourceBinding {
                pid: 0,
                created: m.fingerprint,
                hwnd: m.hmonitor,
            }),
            SourceIdentity::Monitor(_) => None,
        }
    }
}

/// Whether a discovered source can be captured right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    /// It exists but shows nothing now (minimised, hidden, session locked ...).
    Hidden(String),
    /// It no longer exists.
    Gone(String),
    /// It exists but this build cannot or may not capture it (protected window, unsupported configuration ...).
    Unsupported(String),
}

/// One discovered source. Discovery fills it in; nothing is captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Position in the list the user saw; only meaningful together with that list.
    pub id: u32,
    pub identity: SourceIdentity,
    /// What the user reads (title, application, monitor name). Display only - never compared, never part of the identity.
    pub label: String,
    pub availability: Availability,
}

impl Candidate {
    pub fn kind(&self) -> SourceKind {
        self.identity.kind()
    }
}

/// Why something was refused. A refusal never changes what is selected, granted or recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The chosen entry is not in the list.
    NoSuchCandidate(u32),
    /// The identity of the candidate is partial.
    Incomplete,
    /// The candidate cannot be captured now.
    Unavailable(String),
    /// No policy allows this source.
    NotAuthorized(String),
    /// The source is no longer the one that was selected or granted (recycled id or handle, re-created window ...).
    IdentityChanged(String),
    /// This kind of source or configuration is not supported by this build.
    Unsupported(String),
    /// The operation needs another state of the slot (e.g. a grant without a selection, a second start, a selection during a session).
    WrongState(&'static str),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NoSuchCandidate(i) => write!(f, "no candidate {i} in the list"),
            Refusal::Incomplete => f.write_str(
                "the identity is partial (every part of the identity of the source is required)",
            ),
            Refusal::Unavailable(w) => write!(f, "the source is not available: {w}"),
            Refusal::NotAuthorized(w) => write!(f, "not authorised: {w}"),
            Refusal::IdentityChanged(w) => write!(f, "the source changed: {w}"),
            Refusal::Unsupported(w) => write!(f, "unsupported: {w}"),
            Refusal::WrongState(w) => write!(f, "not allowed now: {w}"),
        }
    }
}

impl From<Refusal> for RecError {
    fn from(r: Refusal) -> Self {
        RecError(format!("refused: {r}"))
    }
}

/// Permission to capture exactly one identity, issued by a policy. It grants pictures of that source only - never audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    identity: SourceIdentity,
    policy: &'static str,
    scope: String,
}

impl Grant {
    /// Issued by a [`SourcePolicy`]; `scope` says in words what was allowed (it is reported, never interpreted).
    pub fn issue(identity: SourceIdentity, policy: &'static str, scope: impl Into<String>) -> Self {
        Grant {
            identity,
            policy,
            scope: scope.into(),
        }
    }
    pub fn identity(&self) -> &SourceIdentity {
        &self.identity
    }
    pub fn policy(&self) -> &'static str {
        self.policy
    }
    pub fn scope(&self) -> &str {
        &self.scope
    }
}

/// Decides whether a selected candidate may be captured.
pub trait SourcePolicy {
    fn name(&self) -> &'static str;
    fn authorize(&self, candidate: &Candidate) -> Result<Grant, Refusal>;
}

/// The default: nothing is captured unless a narrower policy allows it. Monitors need the authorisation of Phase 06-H; games need the real game test
/// first (D-149); windows need a policy that knows which windows the user (or the test) may record.
#[derive(Debug, Clone, Copy, Default)]
pub struct DenyByDefault;

impl SourcePolicy for DenyByDefault {
    fn name(&self) -> &'static str {
        "deny-by-default"
    }
    fn authorize(&self, c: &Candidate) -> Result<Grant, Refusal> {
        Err(Refusal::NotAuthorized(
            match c.kind() {
                SourceKind::Monitor => {
                    "capturing a monitor is not authorised by this policy (Phase 06-H: only the user-selected monitor policy)"
                }
                SourceKind::Game => {
                    "automatic game recording is not authorised before the real game test (D-149)"
                }
                SourceKind::Window => "no policy allows this window",
            }
            .into(),
        ))
    }
}

/// Opens the feed of one kind of source. `open` verifies the identity of the grant AGAIN (it can change between selection and start) and returns a feed
/// bound to exactly that identity.
pub trait CaptureBackend: Send + Sync {
    fn kind(&self) -> SourceKind;
    fn open(&self, grant: &Grant, stop: Arc<AtomicBool>) -> Result<Box<dyn FrameFeed>, Refusal>;
}

/// The backends of this build, at most one per kind. A kind without a backend is "unsupported", never replaced by another kind.
#[derive(Default)]
pub struct Backends {
    list: Vec<Box<dyn CaptureBackend>>,
}

impl fmt::Debug for Backends {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.list.iter().map(|b| b.kind()))
            .finish()
    }
}

impl Backends {
    pub fn new() -> Self {
        Backends::default()
    }
    /// Adds a backend; a second backend for the same kind replaces nothing and is refused.
    pub fn register(&mut self, b: Box<dyn CaptureBackend>) -> Result<(), Refusal> {
        if self.get(b.kind()).is_some() {
            return Err(Refusal::WrongState(
                "a backend for this kind is already registered",
            ));
        }
        self.list.push(b);
        Ok(())
    }
    pub fn get(&self, kind: SourceKind) -> Option<&dyn CaptureBackend> {
        self.list
            .iter()
            .find(|b| b.kind() == kind)
            .map(|b| b.as_ref())
    }
}

/// Why an active source ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    UserRequest,
    SourceGone,
    DiskExhausted,
    Fault,
}

/// The state of the one source a recording uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotState {
    Empty,
    Selected,
    Authorized,
    Active,
    Lost { since_ms: u64 },
    Ended(EndReason),
}

/// What the user interface may show about the source of a recording.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlotCounters {
    pub refusals: u32,
    pub losses: u32,
    pub resumes: u32,
    /// A different identity reported while the source was lost: never recorded.
    pub rejected_returns: u32,
    /// The SAME identity came back after the grace period (the session has already stopped): not a resume.
    pub late_returns: u32,
    pub last_refusal: Option<String>,
}

const SLOT_HISTORY: usize = 64;

/// One source of one recording: selection -> grant -> active -> lost/ended. Every method that refuses leaves the slot as it was (only the refusal is
/// counted) - with one exception on the safe side: when the backend finds at start that the source is no longer the granted one, the grant is dropped
/// and a new authorisation is needed.
#[derive(Debug, Clone)]
pub struct SourceSlot {
    state: SlotState,
    selected: Option<Candidate>,
    grant: Option<Grant>,
    counters: SlotCounters,
    history: Vec<SlotState>,
    /// The grace period of the recording session (`SessionPolicy::lost_grace_ms`): a return after it is not a resume. `None` = no limit.
    lost_grace_ms: Option<u64>,
}

impl Default for SourceSlot {
    fn default() -> Self {
        Self::new()
    }
}

impl SourceSlot {
    pub fn new() -> Self {
        SourceSlot {
            state: SlotState::Empty,
            selected: None,
            grant: None,
            counters: SlotCounters::default(),
            history: vec![SlotState::Empty],
            lost_grace_ms: None,
        }
    }
    /// Uses the grace period of the recording session, so that the slot never shows a resume that the session refused.
    pub fn with_lost_grace_ms(mut self, ms: u64) -> Self {
        self.lost_grace_ms = Some(ms);
        self
    }
    pub fn state(&self) -> SlotState {
        self.state
    }
    pub fn selected(&self) -> Option<&Candidate> {
        self.selected.as_ref()
    }
    pub fn grant(&self) -> Option<&Grant> {
        self.grant.as_ref()
    }
    pub fn counters(&self) -> &SlotCounters {
        &self.counters
    }
    /// Bounded list of the states the slot went through, oldest first.
    pub fn history(&self) -> &[SlotState] {
        &self.history
    }

    fn go(&mut self, s: SlotState) {
        if self.state != s {
            self.state = s;
            if self.history.len() >= SLOT_HISTORY {
                self.history.remove(0);
            }
            self.history.push(s);
        }
    }

    fn refuse<T>(&mut self, r: Refusal) -> Result<T, Refusal> {
        self.counters.refusals += 1;
        self.counters.last_refusal = Some(r.to_string());
        Err(r)
    }

    fn in_session(&self) -> bool {
        matches!(self.state, SlotState::Active | SlotState::Lost { .. })
    }

    /// The user chose entry `id` of `list`. Refused during a session (a source is never changed under a running recording), for an entry that is not in
    /// the list, for a partial identity and for a source that cannot be captured now. A new selection drops any earlier grant.
    pub fn select(&mut self, list: &[Candidate], id: u32) -> Result<(), Refusal> {
        if self.in_session() {
            return self.refuse(Refusal::WrongState(
                "the source of a running recording is not changed; stop it first",
            ));
        }
        if list.iter().filter(|c| c.id == id).count() > 1 {
            return self.refuse(Refusal::WrongState(
                "the list has several entries with this id",
            ));
        }
        let Some(c) = list.iter().find(|c| c.id == id) else {
            return self.refuse(Refusal::NoSuchCandidate(id));
        };
        if !c.identity.is_complete() {
            return self.refuse(Refusal::Incomplete);
        }
        if let Availability::Hidden(w) | Availability::Gone(w) | Availability::Unsupported(w) =
            &c.availability
        {
            let r = match &c.availability {
                Availability::Unsupported(_) => Refusal::Unsupported(w.clone()),
                _ => Refusal::Unavailable(w.clone()),
            };
            return self.refuse(r);
        }
        self.selected = Some(c.clone());
        self.grant = None;
        self.go(SlotState::Selected);
        Ok(())
    }

    /// Asks `policy` for permission to capture the selected source. The grant must be for exactly the selected identity.
    pub fn authorize(&mut self, policy: &dyn SourcePolicy) -> Result<(), Refusal> {
        if self.state != SlotState::Selected {
            return self.refuse(Refusal::WrongState("authorisation needs a fresh selection"));
        }
        let Some(c) = self.selected.clone() else {
            return self.refuse(Refusal::WrongState("nothing is selected"));
        };
        let g = match policy.authorize(&c) {
            Ok(g) => g,
            Err(r) => return self.refuse(r),
        };
        if g.identity() != &c.identity {
            return self.refuse(Refusal::IdentityChanged(
                "the grant is for another identity than the selection".into(),
            ));
        }
        self.grant = Some(g);
        self.go(SlotState::Authorized);
        Ok(())
    }

    /// Opens the feed of the granted source through the backend of its kind. The backend verifies the identity again; the feed must be bound to the
    /// granted identity. Only here can a capture begin.
    pub fn start(
        &mut self,
        backends: &Backends,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn FrameFeed>, Refusal> {
        if self.state != SlotState::Authorized {
            return self.refuse(Refusal::WrongState(
                "a capture starts only for a granted selection, once",
            ));
        }
        let Some(g) = self.grant.clone() else {
            return self.refuse(Refusal::WrongState("there is no grant"));
        };
        let Some(binding) = g.identity().session_binding() else {
            return self.refuse(Refusal::Unsupported(
                "the identity has no session binding (incomplete monitor identity)".into(),
            ));
        };
        let Some(backend) = backends.get(g.identity().kind()) else {
            return self.refuse(Refusal::Unsupported(format!(
                "no capture backend for {:?} sources in this build",
                g.identity().kind()
            )));
        };
        let feed = match backend.open(&g, stop) {
            Ok(f) => f,
            Err(r) => {
                if matches!(r, Refusal::IdentityChanged(_)) {
                    self.drop_grant();
                }
                return self.refuse(r);
            }
        };
        if feed.binding() != binding {
            drop(feed);
            self.drop_grant();
            return self.refuse(Refusal::IdentityChanged(
                "the backend opened another source than the granted one".into(),
            ));
        }
        self.go(SlotState::Active);
        Ok(feed)
    }

    /// The source is no longer the granted one: the grant goes, the selection stays (a new authorisation is needed).
    fn drop_grant(&mut self) {
        self.grant = None;
        self.go(SlotState::Selected);
    }

    /// The active source disappeared. The slot waits for the SAME identity and never picks another one.
    pub fn on_lost(&mut self, now_ms: u64) {
        if self.state == SlotState::Active {
            self.counters.losses += 1;
            self.go(SlotState::Lost { since_ms: now_ms });
        }
    }

    /// A source became visible again at `now_ms`. Accepted only when it is the granted identity AND it came back within the grace period; a different
    /// identity is counted as rejected, the same one after the grace period as late. Returns true when accepted.
    pub fn on_returned(&mut self, b: SourceBinding, now_ms: u64) -> bool {
        let SlotState::Lost { since_ms } = self.state else {
            return false;
        };
        let same = self
            .grant
            .as_ref()
            .and_then(|g| g.identity().session_binding())
            == Some(b);
        if !same {
            self.counters.rejected_returns += 1;
            return false;
        }
        if self
            .lost_grace_ms
            .is_some_and(|g| now_ms.saturating_sub(since_ms) > g)
        {
            self.counters.late_returns += 1;
            return false;
        }
        self.counters.resumes += 1;
        self.go(SlotState::Active);
        true
    }

    /// The recording of this source is over. The grant is dropped: recording again needs a new selection and a new grant.
    pub fn end(&mut self, why: EndReason) {
        if self.in_session() {
            self.grant = None;
            self.go(SlotState::Ended(why));
        }
    }
}

/// A feed wrapper that keeps a shared [`SourceSlot`] in step with what the feed reports (loss, return, end) while a recording runs, so that the state shown
/// to the user is the live state. It forwards every event unchanged: the session of the pipeline still makes its own decision about a return.
pub struct SlotFeed {
    inner: Box<dyn FrameFeed>,
    slot: Arc<Mutex<SourceSlot>>,
    started: std::time::Instant,
}

impl fmt::Debug for SlotFeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlotFeed")
            .field("binding", &self.inner.binding())
            .finish_non_exhaustive()
    }
}

impl SlotFeed {
    pub fn new(inner: Box<dyn FrameFeed>, slot: Arc<Mutex<SourceSlot>>) -> Self {
        SlotFeed {
            inner,
            slot,
            started: std::time::Instant::now(),
        }
    }
}

impl FrameFeed for SlotFeed {
    fn binding(&self) -> SourceBinding {
        self.inner.binding()
    }
    fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), RecError> {
        self.inner.begin(pool)
    }
    fn next(&mut self, timeout: Duration) -> FeedEvent {
        let ev = self.inner.next(timeout);
        if let Ok(mut s) = self.slot.lock() {
            match &ev {
                FeedEvent::Lost => {
                    s.on_lost(u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX))
                }
                FeedEvent::Returned(b) => {
                    s.on_returned(
                        *b,
                        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    );
                }
                _ => {}
            }
        }
        ev
    }
    fn stats(&self) -> FeedStats {
        self.inner.stats()
    }
    fn picture_size(&self) -> Option<(u32, u32)> {
        self.inner.picture_size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn bind(pid: u32, hwnd: u64) -> SourceBinding {
        SourceBinding {
            pid,
            created: 1_000 + u64::from(pid),
            hwnd,
        }
    }
    fn window(pid: u32, hwnd: u64) -> SourceIdentity {
        SourceIdentity::Window(WindowIdentity {
            binding: bind(pid, hwnd),
            class: "C".into(),
            token: format!("t{pid}"),
        })
    }
    fn cand(id: u32, identity: SourceIdentity, label: &str) -> Candidate {
        Candidate {
            id,
            identity,
            label: label.into(),
            availability: Availability::Available,
        }
    }
    fn monitor() -> SourceIdentity {
        SourceIdentity::Monitor(MonitorIdentity {
            device: r"\\.\DISPLAY1".into(),
            adapter_luid: 77,
            output: 0,
            hmonitor: 0x1001,
            target: 0xA1,
            fingerprint: 0xF1,
            topology: 0x7001,
        })
    }
    fn game() -> SourceIdentity {
        SourceIdentity::Game(GameIdentity {
            window: WindowIdentity {
                binding: bind(30, 300),
                class: "G".into(),
                token: String::new(),
            },
            executable: r"C:\Games\x.exe".into(),
        })
    }

    /// Allows every candidate of the listed kinds (test only).
    struct AllowKinds(Vec<SourceKind>);
    impl SourcePolicy for AllowKinds {
        fn name(&self) -> &'static str {
            "test-allow"
        }
        fn authorize(&self, c: &Candidate) -> Result<Grant, Refusal> {
            if self.0.contains(&c.kind()) {
                Ok(Grant::issue(c.identity.clone(), "test-allow", "test"))
            } else {
                Err(Refusal::NotAuthorized(
                    "kind not allowed in the test".into(),
                ))
            }
        }
    }
    /// A policy that grants a DIFFERENT identity than asked (must be caught by the slot).
    struct Swapper;
    impl SourcePolicy for Swapper {
        fn name(&self) -> &'static str {
            "swapper"
        }
        fn authorize(&self, _c: &Candidate) -> Result<Grant, Refusal> {
            Ok(Grant::issue(window(99, 990), "swapper", "wrong"))
        }
    }

    struct EndFeed(SourceBinding);
    impl FrameFeed for EndFeed {
        fn binding(&self) -> SourceBinding {
            self.0
        }
        fn begin(&mut self, _pool: Arc<BufferPool>) -> Result<(), RecError> {
            Ok(())
        }
        fn next(&mut self, _t: Duration) -> FeedEvent {
            FeedEvent::End
        }
        fn stats(&self) -> FeedStats {
            FeedStats::default()
        }
    }

    /// A stand-in backend that counts how often it was asked to open something (the only way a capture could begin).
    struct Stub {
        kind: SourceKind,
        opens: Arc<AtomicU32>,
        /// Bind the feed to this instead of the granted identity (a misbehaving backend).
        bind_to: Option<SourceBinding>,
    }
    impl CaptureBackend for Stub {
        fn kind(&self) -> SourceKind {
            self.kind
        }
        fn open(&self, g: &Grant, _s: Arc<AtomicBool>) -> Result<Box<dyn FrameFeed>, Refusal> {
            self.opens.fetch_add(1, Ordering::SeqCst);
            let b = self
                .bind_to
                .or_else(|| g.identity().session_binding())
                .ok_or_else(|| Refusal::Unsupported("stub".into()))?;
            Ok(Box::new(EndFeed(b)))
        }
    }
    fn backends(kinds: &[SourceKind], opens: &Arc<AtomicU32>) -> Backends {
        let mut b = Backends::new();
        for &k in kinds {
            b.register(Box::new(Stub {
                kind: k,
                opens: Arc::clone(opens),
                bind_to: None,
            }))
            .unwrap();
        }
        b
    }
    fn stop() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    #[test]
    fn listing_and_selecting_never_open_a_capture() {
        let opens = Arc::new(AtomicU32::new(0));
        let be = backends(&[SourceKind::Window, SourceKind::Game], &opens);
        let list = vec![cand(0, window(1, 10), "A"), cand(1, window(2, 20), "B")];
        let mut s = SourceSlot::new();
        s.select(&list, 1).unwrap();
        s.select(&list, 0).unwrap();
        assert_eq!(
            opens.load(Ordering::SeqCst),
            0,
            "discovery and selection open nothing"
        );
        // a selection is not a grant: starting without authorisation is refused and opens nothing
        assert!(matches!(s.start(&be, stop()), Err(Refusal::WrongState(_))));
        assert_eq!(opens.load(Ordering::SeqCst), 0);
        s.authorize(&AllowKinds(vec![SourceKind::Window])).unwrap();
        let f = s.start(&be, stop()).unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert_eq!(
            f.binding(),
            bind(1, 10),
            "exactly the selected window (A), not B"
        );
        assert_eq!(s.state(), SlotState::Active);
    }

    #[test]
    fn the_selection_follows_the_identity_not_the_label() {
        // two windows with the SAME label: the chosen entry decides, never the text
        let list = vec![
            cand(0, window(1, 10), "Same title"),
            cand(1, window(1, 11), "Same title"),
        ];
        let mut s = SourceSlot::new();
        s.select(&list, 1).unwrap();
        assert_eq!(s.selected().unwrap().identity, window(1, 11));
    }

    #[test]
    fn refusals_leave_the_slot_unchanged() {
        let mut list = vec![cand(0, window(1, 10), "A")];
        list.push(Candidate {
            availability: Availability::Hidden("minimised".into()),
            ..cand(1, window(2, 20), "B")
        });
        list.push(Candidate {
            availability: Availability::Unsupported("protected window".into()),
            ..cand(2, window(3, 30), "C")
        });
        let partial = SourceIdentity::Window(WindowIdentity {
            binding: SourceBinding {
                pid: 4,
                created: 0,
                hwnd: 40,
            },
            class: "C".into(),
            token: String::new(),
        });
        list.push(cand(3, partial, "D"));
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        assert_eq!(s.select(&list, 9), Err(Refusal::NoSuchCandidate(9)));
        assert!(matches!(s.select(&list, 1), Err(Refusal::Unavailable(_))));
        assert!(matches!(s.select(&list, 2), Err(Refusal::Unsupported(_))));
        assert_eq!(s.select(&list, 3), Err(Refusal::Incomplete));
        assert_eq!(s.selected().unwrap().id, 0, "the earlier selection stays");
        assert_eq!(s.state(), SlotState::Selected);
        assert_eq!(s.counters().refusals, 4);
    }

    #[test]
    fn the_default_policy_refuses_monitors_games_and_unknown_windows() {
        let list = vec![
            cand(0, monitor(), "Monitor 1"),
            cand(1, game(), "Game"),
            cand(2, window(1, 10), "A"),
        ];
        for (id, why) in [(0, "06-H"), (1, "D-149"), (2, "no policy")] {
            let mut s = SourceSlot::new();
            s.select(&list, id).unwrap();
            let e = s.authorize(&DenyByDefault).unwrap_err();
            assert!(e.to_string().contains(why), "{e}");
            assert_eq!(s.state(), SlotState::Selected);
            assert!(s.grant().is_none());
        }
    }

    #[test]
    fn a_grant_for_another_identity_is_refused() {
        let list = vec![cand(0, window(1, 10), "A")];
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        assert!(matches!(
            s.authorize(&Swapper),
            Err(Refusal::IdentityChanged(_))
        ));
        assert!(s.grant().is_none());
    }

    #[test]
    fn a_backend_that_opens_another_source_is_refused() {
        let opens = Arc::new(AtomicU32::new(0));
        let mut be = Backends::new();
        be.register(Box::new(Stub {
            kind: SourceKind::Window,
            opens: Arc::clone(&opens),
            bind_to: Some(bind(2, 20)),
        }))
        .unwrap();
        let list = vec![cand(0, window(1, 10), "A")];
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Window])).unwrap();
        assert!(matches!(
            s.start(&be, stop()),
            Err(Refusal::IdentityChanged(_))
        ));
        assert_eq!(s.state(), SlotState::Selected, "the grant was dropped");
    }

    #[test]
    fn a_monitor_session_is_bound_to_its_fingerprint_and_handle_and_never_falls_back() {
        // Phase 06-H (ADR 0068): pid 0, the fingerprint as `created` (never 0), the HMONITOR as `hwnd`
        let m = monitor();
        assert_eq!(
            m.session_binding(),
            Some(SourceBinding {
                pid: 0,
                created: 0xF1,
                hwnd: 0x1001
            })
        );
        // an incomplete monitor identity has no binding and is never selected
        for broken in [
            MonitorIdentity {
                hmonitor: 0,
                ..MonitorIdentity::stand_in("D", 1, 0)
            },
            MonitorIdentity {
                target: 0,
                ..MonitorIdentity::stand_in("D", 1, 0)
            },
            MonitorIdentity {
                fingerprint: 0,
                ..MonitorIdentity::stand_in("D", 1, 0)
            },
            MonitorIdentity {
                topology: 0,
                ..MonitorIdentity::stand_in("D", 1, 0)
            },
            MonitorIdentity {
                adapter_luid: 0,
                ..MonitorIdentity::stand_in("D", 1, 0)
            },
            MonitorIdentity {
                device: String::new(),
                ..MonitorIdentity::stand_in("D", 1, 0)
            },
        ] {
            let id = SourceIdentity::Monitor(broken);
            assert!(!id.is_complete() && id.session_binding().is_none());
            let mut s = SourceSlot::new();
            assert!(matches!(
                s.select(&[cand(0, id, "M")], 0),
                Err(Refusal::Incomplete)
            ));
        }
        // the default policy still refuses monitors
        assert!(
            DenyByDefault
                .authorize(&cand(0, monitor(), "M"))
                .unwrap_err()
                .to_string()
                .contains("06-H")
        );
        // without a monitor backend the start is unsupported and the window backend is never asked
        let opens = Arc::new(AtomicU32::new(0));
        let be = backends(&[SourceKind::Window], &opens);
        let list = vec![cand(0, monitor(), "Monitor 1")];
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Monitor])).unwrap();
        assert!(matches!(s.start(&be, stop()), Err(Refusal::Unsupported(_))));
        assert_eq!(opens.load(Ordering::SeqCst), 0, "nothing was opened");
        // with a monitor backend the feed must carry exactly the granted binding; another monitor's binding is refused
        let be = backends(&[SourceKind::Monitor], &opens);
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Monitor])).unwrap();
        let f = s.start(&be, stop()).unwrap();
        assert_eq!(f.binding(), monitor().session_binding().unwrap());
        // a monitor that comes back with another fingerprint (re-plugged elsewhere, another mode, a reused handle) is not resumed
        s.on_lost(10);
        assert!(!s.on_returned(
            SourceBinding {
                pid: 0,
                created: 0xF2,
                hwnd: 0x1001
            },
            20
        ));
        assert!(!s.on_returned(
            SourceBinding {
                pid: 0,
                created: 0xF1,
                hwnd: 0x1002
            },
            30
        ));
        assert!(s.on_returned(monitor().session_binding().unwrap(), 40));
        let mut wrong = Backends::new();
        wrong
            .register(Box::new(Stub {
                kind: SourceKind::Monitor,
                opens: Arc::clone(&opens),
                bind_to: Some(SourceBinding {
                    pid: 0,
                    created: 0xF9,
                    hwnd: 0x1009,
                }),
            }))
            .unwrap();
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Monitor])).unwrap();
        assert!(matches!(
            s.start(&wrong, stop()),
            Err(Refusal::IdentityChanged(_))
        ));
    }

    #[test]
    fn a_kind_without_a_backend_is_unsupported_never_another_kind() {
        let opens = Arc::new(AtomicU32::new(0));
        let be = backends(&[SourceKind::Window], &opens);
        let list = vec![cand(0, game(), "Game")];
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Game])).unwrap();
        assert!(matches!(s.start(&be, stop()), Err(Refusal::Unsupported(_))));
        assert_eq!(opens.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_game_stand_in_goes_through_the_same_slot_and_backend_seam() {
        let opens = Arc::new(AtomicU32::new(0));
        let be = backends(&[SourceKind::Game], &opens);
        let list = vec![cand(0, game(), "Game")];
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Game])).unwrap();
        let f = s.start(&be, stop()).unwrap();
        assert_eq!(f.binding(), bind(30, 300));
    }

    #[test]
    fn loss_waits_for_the_same_identity_and_the_end_needs_a_new_selection() {
        let opens = Arc::new(AtomicU32::new(0));
        let be = backends(&[SourceKind::Window], &opens);
        let list = vec![cand(0, window(1, 10), "A"), cand(1, window(2, 20), "B")];
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Window])).unwrap();
        let _f = s.start(&be, stop()).unwrap();
        // no change of source during a session
        assert!(matches!(s.select(&list, 1), Err(Refusal::WrongState(_))));
        s.on_lost(100);
        assert_eq!(s.state(), SlotState::Lost { since_ms: 100 });
        // the other window, the same window handle of a new process (recycled), a new handle of the same process (re-created window): all refused
        for other in [
            bind(2, 20),
            SourceBinding {
                created: 5,
                ..bind(1, 10)
            },
            bind(1, 11),
        ] {
            assert!(!s.on_returned(other, 150));
        }
        assert_eq!(s.counters().rejected_returns, 3);
        assert!(matches!(s.state(), SlotState::Lost { .. }));
        assert!(s.on_returned(bind(1, 10), 150));
        assert_eq!(s.state(), SlotState::Active);
        s.on_lost(200);
        s.end(EndReason::SourceGone);
        assert_eq!(s.state(), SlotState::Ended(EndReason::SourceGone));
        // no automatic restart: the grant is gone; a new selection and a new grant are needed
        assert!(matches!(s.start(&be, stop()), Err(Refusal::WrongState(_))));
        assert!(matches!(
            s.authorize(&AllowKinds(vec![SourceKind::Window])),
            Err(Refusal::WrongState(_))
        ));
        s.select(&list, 1).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Window])).unwrap();
        assert_eq!(s.start(&be, stop()).unwrap().binding(), bind(2, 20));
        assert_eq!(opens.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_second_start_is_refused_and_registering_a_kind_twice_too() {
        let opens = Arc::new(AtomicU32::new(0));
        let mut be = backends(&[SourceKind::Window], &opens);
        assert!(
            be.register(Box::new(Stub {
                kind: SourceKind::Window,
                opens: Arc::clone(&opens),
                bind_to: None
            }))
            .is_err()
        );
        let list = vec![cand(0, window(1, 10), "A")];
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Window])).unwrap();
        let _f = s.start(&be, stop()).unwrap();
        assert!(matches!(s.start(&be, stop()), Err(Refusal::WrongState(_))));
        assert_eq!(opens.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_slot_feed_mirrors_loss_and_return_and_passes_events_through() {
        struct Script(Vec<FeedEvent>);
        impl FrameFeed for Script {
            fn binding(&self) -> SourceBinding {
                bind(1, 10)
            }
            fn begin(&mut self, _p: Arc<BufferPool>) -> Result<(), RecError> {
                Ok(())
            }
            fn next(&mut self, _t: Duration) -> FeedEvent {
                if self.0.is_empty() {
                    FeedEvent::End
                } else {
                    self.0.remove(0)
                }
            }
            fn stats(&self) -> FeedStats {
                FeedStats::default()
            }
        }
        let opens = Arc::new(AtomicU32::new(0));
        let be = backends(&[SourceKind::Window], &opens);
        let list = vec![cand(0, window(1, 10), "A")];
        let slot = Arc::new(Mutex::new(SourceSlot::new()));
        {
            let mut s = slot.lock().unwrap();
            s.select(&list, 0).unwrap();
            s.authorize(&AllowKinds(vec![SourceKind::Window])).unwrap();
            let _ = s.start(&be, stop()).unwrap();
        }
        let mut f = SlotFeed::new(
            Box::new(Script(vec![
                FeedEvent::Lost,
                FeedEvent::Returned(bind(9, 90)),
                FeedEvent::Returned(bind(1, 10)),
            ])),
            Arc::clone(&slot),
        );
        assert!(matches!(f.next(Duration::ZERO), FeedEvent::Lost));
        assert!(matches!(
            slot.lock().unwrap().state(),
            SlotState::Lost { .. }
        ));
        assert!(
            matches!(f.next(Duration::ZERO), FeedEvent::Returned(_)),
            "forwarded unchanged"
        );
        assert!(matches!(
            slot.lock().unwrap().state(),
            SlotState::Lost { .. }
        ));
        let _ = f.next(Duration::ZERO);
        let s = slot.lock().unwrap();
        assert_eq!(s.state(), SlotState::Active);
        assert_eq!(
            (
                s.counters().losses,
                s.counters().resumes,
                s.counters().rejected_returns
            ),
            (1, 1, 1)
        );
    }

    #[test]
    fn a_return_after_the_grace_period_is_not_a_resume() {
        let opens = Arc::new(AtomicU32::new(0));
        let be = backends(&[SourceKind::Window], &opens);
        let list = vec![cand(0, window(1, 10), "A")];
        let mut s = SourceSlot::new().with_lost_grace_ms(2_000);
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Window])).unwrap();
        let _f = s.start(&be, stop()).unwrap();
        s.on_lost(1_000);
        assert!(
            !s.on_returned(bind(1, 10), 3_001),
            "the session has already stopped"
        );
        assert_eq!((s.counters().resumes, s.counters().late_returns), (0, 1));
        assert!(matches!(s.state(), SlotState::Lost { .. }));
        s.end(EndReason::SourceGone);
        assert_eq!(s.state(), SlotState::Ended(EndReason::SourceGone));
    }

    #[test]
    fn duplicate_ids_in_a_list_are_refused() {
        let list = vec![cand(0, window(1, 10), "A"), cand(0, window(2, 20), "B")];
        let mut s = SourceSlot::new();
        assert!(matches!(s.select(&list, 0), Err(Refusal::WrongState(_))));
        assert!(s.selected().is_none());
    }

    #[test]
    fn a_source_that_changed_at_start_loses_its_grant() {
        let opens = Arc::new(AtomicU32::new(0));
        let mut be = Backends::new();
        be.register(Box::new(Stub {
            kind: SourceKind::Window,
            opens: Arc::clone(&opens),
            bind_to: Some(bind(2, 20)),
        }))
        .unwrap();
        let list = vec![cand(0, window(1, 10), "A")];
        let mut s = SourceSlot::new();
        s.select(&list, 0).unwrap();
        s.authorize(&AllowKinds(vec![SourceKind::Window])).unwrap();
        assert!(matches!(
            s.start(&be, stop()),
            Err(Refusal::IdentityChanged(_))
        ));
        assert!(s.grant().is_none());
        assert!(matches!(s.start(&be, stop()), Err(Refusal::WrongState(_))));
        assert_eq!(opens.load(Ordering::SeqCst), 1);
    }
}
