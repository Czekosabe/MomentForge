//! The monitor backend of the common source model (Task 036, Phase 06-H, ADR 0068): candidates of the monitors the user can choose, the policy that grants
//! exactly the monitor the user confirmed, and the backend that would open `wgc` for it. No `unsafe`.
//!
//! **Live monitor capture is BLOCKED** ([`LIVE_MONITOR_CAPTURE_RELEASED`] = `false`): it has not been verified on real hardware and is not authorised. The
//! block is the FIRST statement of [`MonitorBackend`]'s `open` and of `wgc::WgcFeed::open_monitor`, i.e. before the grant capability, the topology, the
//! D3D device and any capture item. It is a constant: no command line option, environment variable, setting or test switch can release it; releasing it
//! needs a new ADR and a change of the static rule in `tests/source_rule.rs`.
//!
//! Stages kept apart: discovery (`monitor_list`, metadata only) -> conscious choice (the user's selection never starts anything) -> authorisation
//! ([`UserSelectedMonitorPolicy`]: the confirmed identity, re-verified against a fresh topology) -> backend verification -> session. Choosing a monitor
//! never authorises system audio or a microphone (L-234). Nothing falls back to the primary monitor, the desktop or any other source.
#![forbid(unsafe_code)]

use crate::monitor_list::{self, IdSalt, MonitorEntry, MonitorSys};
use recording_core::feed::FrameFeed;
use recording_core::source::{
    Availability, Candidate, CaptureBackend, DenyByDefault, Grant, MonitorIdentity, Refusal,
    SourceIdentity, SourceKind, SourcePolicy,
};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Live monitor capture is released only after its verification on real hardware under a separate authorisation (ADR 0068). Never derived from input.
pub const LIVE_MONITOR_CAPTURE_RELEASED: bool = false;

/// Why a monitor recording is refused while the block holds.
pub const BLOCKED_REASON: &str =
    "live monitor capture is blocked until it is verified on real hardware (Task 036, ADR 0068)";

/// Whether the live monitor backend may run in this build (the UI asks before it offers the start; the backend checks again).
pub const fn live_monitor_capture_released() -> bool {
    LIVE_MONITOR_CAPTURE_RELEASED
}

/// How many monitor capture items this process tried to create (0 while the block holds; evidence of the refusal paths).
pub fn monitor_items_attempted() -> u64 {
    crate::wgc::monitor_items_attempted()
}

/// The candidate of one listed monitor (the label is display text only).
pub fn monitor_candidate(id: u32, e: &MonitorEntry) -> Candidate {
    Candidate {
        id,
        identity: SourceIdentity::Monitor(e.identity.clone()),
        label: format!("monitor {}", e.identity.device),
        availability: e.availability.clone(),
    }
}

/// The identity the monitor policy granted last in THIS process: the backend opens a monitor only for this one-time capability (as for windows,
/// `source_window::ISSUED_USER_GRANT`). Set only by [`UserSelectedMonitorPolicy::authorize`] after all its checks; taken once.
static ISSUED_MONITOR_GRANT: std::sync::Mutex<Option<MonitorIdentity>> =
    std::sync::Mutex::new(None);

/// Takes the one-time capability for `m` (true only once, and only when the policy issued exactly this identity). Taking never creates one.
pub fn take_issued_monitor_grant(m: &MonitorIdentity) -> bool {
    let Ok(mut issued) = ISSUED_MONITOR_GRANT.lock() else {
        return false;
    };
    if issued.as_ref() != Some(m) {
        return false;
    }
    *issued = None;
    true
}

/// Grants ONE monitor: the one the user confirmed (exact identity), still identical in a fresh reading of the topology, and available.
pub struct UserSelectedMonitorPolicy {
    choice: Option<MonitorIdentity>,
    sys: Arc<dyn MonitorSys>,
    salt: IdSalt,
}

impl std::fmt::Debug for UserSelectedMonitorPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserSelectedMonitorPolicy")
            .field("confirmed", &self.choice.is_some())
            .finish_non_exhaustive()
    }
}

impl UserSelectedMonitorPolicy {
    pub const NAME: &'static str = "user-selected-monitor";

    pub fn new(choice: Option<MonitorIdentity>, sys: Arc<dyn MonitorSys>, salt: IdSalt) -> Self {
        UserSelectedMonitorPolicy { choice, sys, salt }
    }
}

impl SourcePolicy for UserSelectedMonitorPolicy {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn authorize(&self, c: &Candidate) -> Result<Grant, Refusal> {
        let SourceIdentity::Monitor(m) = &c.identity else {
            return DenyByDefault.authorize(c);
        };
        let Some(choice) = &self.choice else {
            return Err(Refusal::NotAuthorized(
                "the user has not confirmed this monitor (no explicit choice)".into(),
            ));
        };
        if choice != m {
            return Err(Refusal::NotAuthorized(
                "this is not the monitor the user chose".into(),
            ));
        }
        if c.availability != Availability::Available {
            return Err(Refusal::Unavailable(format!("{:?}", c.availability)));
        }
        match monitor_list::verify(self.sys.as_ref(), self.salt, m) {
            Ok(_) => {}
            Err(monitor_list::Stale::Unavailable(w)) => return Err(Refusal::Unavailable(w)),
            Err(s) => return Err(Refusal::IdentityChanged(s.to_string())),
        }
        if let Ok(mut issued) = ISSUED_MONITOR_GRANT.lock() {
            *issued = Some(m.clone());
        } else {
            return Err(Refusal::NotAuthorized(
                "the grant could not be recorded".into(),
            ));
        }
        Ok(Grant::issue(
            c.identity.clone(),
            self.name(),
            "pictures of one monitor the user chose; no audio, no other monitor, no desktop fallback",
        ))
    }
}

/// The live monitor backend (WGC `CreateForMonitor`). BLOCKED: see the module documentation.
#[derive(Debug)]
pub struct MonitorBackend {
    salt: Option<IdSalt>,
}

impl MonitorBackend {
    /// `salt`: the identity salt of the session that listed the monitors (`None`: every monitor is refused).
    pub fn new(salt: Option<IdSalt>) -> Self {
        MonitorBackend { salt }
    }
}

impl CaptureBackend for MonitorBackend {
    fn kind(&self) -> SourceKind {
        SourceKind::Monitor
    }
    fn open(&self, grant: &Grant, stop: Arc<AtomicBool>) -> Result<Box<dyn FrameFeed>, Refusal> {
        if !LIVE_MONITOR_CAPTURE_RELEASED {
            return Err(Refusal::Unsupported(BLOCKED_REASON.into()));
        }
        let SourceIdentity::Monitor(m) = grant.identity() else {
            return Err(Refusal::Unsupported(
                "the monitor backend opens monitors only".into(),
            ));
        };
        if grant.policy() != UserSelectedMonitorPolicy::NAME {
            return Err(Refusal::NotAuthorized(
                "a monitor is opened only with the grant of the user-selected monitor policy"
                    .into(),
            ));
        }
        if !take_issued_monitor_grant(m) {
            return Err(Refusal::NotAuthorized(
                "this monitor grant was not issued by the policy in this process (or was used)"
                    .into(),
            ));
        }
        let Some(salt) = self.salt else {
            return Err(Refusal::Unsupported("no identity salt for monitors".into()));
        };
        let feed = crate::wgc::WgcFeed::open_monitor(m, salt, stop)
            .map_err(|e| Refusal::IdentityChanged(e.to_string()))?;
        Ok(Box::new(feed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor_list::tests::two_identical;
    use crate::monitor_list::{RawTopology, build_list};

    struct Fixed(std::sync::Mutex<RawTopology>);
    impl MonitorSys for Fixed {
        fn read(&self) -> RawTopology {
            self.0.lock().map(|t| t.clone()).unwrap_or_default()
        }
    }
    /// The one-time capability is process-wide: tests that issue or take it run one at a time.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn setup() -> (Arc<Fixed>, IdSalt, Vec<Candidate>) {
        let salt = IdSalt::fixed(0xabc);
        let sys = Arc::new(Fixed(std::sync::Mutex::new(two_identical())));
        let l = build_list(&two_identical(), salt);
        let c = l
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| monitor_candidate(i as u32, e))
            .collect();
        (sys, salt, c)
    }
    fn ident(c: &Candidate) -> MonitorIdentity {
        let SourceIdentity::Monitor(m) = &c.identity else {
            unreachable!()
        };
        m.clone()
    }

    #[test]
    fn the_block_is_a_constant_and_the_backend_refuses_even_a_valid_grant_before_anything_else() {
        let _serial = serial();
        assert!(!LIVE_MONITOR_CAPTURE_RELEASED && !live_monitor_capture_released());
        let (sys, salt, c) = setup();
        let p = UserSelectedMonitorPolicy::new(Some(ident(&c[1])), sys, salt);
        let g = p.authorize(&c[1]).expect("a valid grant");
        let r = MonitorBackend::new(Some(salt)).open(&g, Arc::new(AtomicBool::new(false)));
        assert!(matches!(r, Err(Refusal::Unsupported(ref w)) if w == BLOCKED_REASON));
        assert_eq!(
            monitor_items_attempted(),
            0,
            "no capture item was attempted"
        );
        // the block came first: the one-time capability is still there (nothing after the block ran)
        assert!(take_issued_monitor_grant(&ident(&c[1])));
        assert!(!take_issued_monitor_grant(&ident(&c[1])), "single use");
    }

    #[test]
    fn the_policy_grants_only_the_confirmed_identical_available_monitor() {
        let _serial = serial();
        let (sys, salt, c) = setup();
        // no explicit choice
        let p = UserSelectedMonitorPolicy::new(None, sys.clone(), salt);
        assert!(matches!(p.authorize(&c[0]), Err(Refusal::NotAuthorized(_))));
        // the confirmation names another monitor (identical model on another connector): refused, never swapped
        let p = UserSelectedMonitorPolicy::new(Some(ident(&c[1])), sys.clone(), salt);
        assert!(
            matches!(p.authorize(&c[0]), Err(Refusal::NotAuthorized(ref w)) if w.contains("not the monitor"))
        );
        // windows and games are not granted by this policy
        let w = Candidate {
            identity: SourceIdentity::Window(recording_core::source::WindowIdentity {
                binding: recording_core::session::SourceBinding {
                    pid: 1,
                    created: 1,
                    hwnd: 1,
                },
                class: "C".into(),
                token: String::new(),
            }),
            ..c[0].clone()
        };
        assert!(p.authorize(&w).is_err());
        // another salt (another application session): the identity does not verify
        let p =
            UserSelectedMonitorPolicy::new(Some(ident(&c[1])), sys.clone(), IdSalt::fixed(0xdef));
        assert!(matches!(
            p.authorize(&c[1]),
            Err(Refusal::IdentityChanged(_))
        ));
        // the topology changed between the choice and the authorisation (stale choice)
        sys.0.lock().unwrap().sources[1].width = 1280;
        let p = UserSelectedMonitorPolicy::new(Some(ident(&c[1])), sys.clone(), salt);
        assert!(matches!(
            p.authorize(&c[1]),
            Err(Refusal::IdentityChanged(_))
        ));
        // disconnected before Start
        let mut t = two_identical();
        t.sources[1].targets[0].available = false;
        *sys.0.lock().unwrap() = t;
        assert!(p.authorize(&c[1]).is_err());
        // an unavailable candidate is never granted
        *sys.0.lock().unwrap() = two_identical();
        let mut u = c[1].clone();
        u.availability = Availability::Unsupported("x".into());
        assert!(matches!(p.authorize(&u), Err(Refusal::Unavailable(_))));
        // the exact choice, unchanged: granted, and the grant names exactly it
        let g = p.authorize(&c[1]).unwrap();
        assert_eq!(g.identity(), &c[1].identity);
        assert_eq!(g.policy(), UserSelectedMonitorPolicy::NAME);
        assert!(take_issued_monitor_grant(&ident(&c[1])));
    }

    #[test]
    fn a_grant_built_outside_the_policy_never_opens_and_choosing_authorises_no_audio() {
        let _serial = serial();
        let (sys, salt, c) = setup();
        let g = Grant::issue(
            c[0].identity.clone(),
            UserSelectedMonitorPolicy::NAME,
            "forged",
        );
        assert!(
            !take_issued_monitor_grant(&ident(&c[0])),
            "nothing was issued"
        );
        let r = MonitorBackend::new(None).open(&g, Arc::new(AtomicBool::new(false)));
        assert!(r.is_err());
        assert_eq!(monitor_items_attempted(), 0);
        // the grant of the policy names a picture source only: it never allows audio (L-234)
        let real = UserSelectedMonitorPolicy::new(Some(ident(&c[0])), sys, salt)
            .authorize(&c[0])
            .expect("grant");
        assert!(
            real.scope().contains("no audio")
                && real.scope().starts_with("pictures of one monitor")
        );
        assert!(
            take_issued_monitor_grant(&ident(&c[0])),
            "clean up the capability"
        );
    }

    /// Task 036 follow-up (coordinator §3): deterministic refusal on SYNTHETIC identities only (the synthetic topology of `setup`; no real monitor is
    /// ever named). Every input below would be refused by a DIFFERENT check behind the block (no salt, a forged grant, the grant of another policy, a
    /// window grant); each one is refused by the block itself, with its exact reason, and nothing behind it ran: the one-time capability is untouched
    /// and no capture item was attempted. The block is asserted FIRST, so a build with the block released never reaches an open path from this test.
    #[test]
    fn the_block_precedes_every_later_check_of_the_backend_for_synthetic_inputs() {
        assert!(
            !live_monitor_capture_released(),
            "precondition: a test never calls the open path of a build without the block"
        );
        let _serial = serial();
        let (sys, salt, c) = setup();
        let stop = || Arc::new(AtomicBool::new(false));
        let blocked = |r: Result<Box<dyn FrameFeed>, Refusal>| matches!(r, Err(Refusal::Unsupported(ref w)) if w == BLOCKED_REASON);
        let valid = UserSelectedMonitorPolicy::new(Some(ident(&c[0])), sys, salt)
            .authorize(&c[0])
            .expect("a valid grant of the synthetic topology");
        let forged = Grant::issue(
            c[1].identity.clone(),
            UserSelectedMonitorPolicy::NAME,
            "forged",
        );
        let other_policy = Grant::issue(c[1].identity.clone(), "user-selected-window", "other");
        let window = Grant::issue(
            SourceIdentity::Window(recording_core::source::WindowIdentity {
                binding: recording_core::session::SourceBinding {
                    pid: 1,
                    created: 1,
                    hwnd: 1,
                },
                class: "C".into(),
                token: String::new(),
            }),
            UserSelectedMonitorPolicy::NAME,
            "window",
        );
        for (what, g, s) in [
            ("valid grant", &valid, Some(salt)),
            ("valid grant, no salt", &valid, None),
            ("forged grant", &forged, Some(salt)),
            ("grant of another policy", &other_policy, Some(salt)),
            ("window grant", &window, Some(salt)),
        ] {
            assert!(
                blocked(MonitorBackend::new(s).open(g, stop())),
                "{what}: refused by the block"
            );
        }
        assert_eq!(monitor_items_attempted(), 0, "no capture item attempted");
        assert!(
            take_issued_monitor_grant(&ident(&c[0])),
            "the capability behind the block was never taken"
        );
    }
}
