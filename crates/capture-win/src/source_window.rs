//! The window backend of the common source model (Task 033, Phase 06-F, ADR 0065): how `capture-win` takes part in
//! `recording_core::source` - discovery of candidates, the policy of this build, and the backend that opens the capture.
//!
//! * [`fixture_candidate`] describes ONE window whose identity the caller already knows (process id, process creation time, handle, nonce): our own test
//!   windows, whose `READY` line gives exactly that. It never enumerates the windows of the machine; its availability comes from the full identity proof
//!   ([`identity::verify_target`]) and, when that refuses, from [`identity::probe`] (hidden / gone / anything else). Listing candidates captures nothing.
//! * [`OwnTestWindowsPolicy`] grants a window only when it passes the identity proof of our own test windows (class, exact title with the nonce, one
//!   window with the nonce, process and creation time). Monitors and games are refused (06-H, D-149), so the default stays deny.
//! * [`WindowBackend`] opens [`WgcFeed`] for the granted identity; [`WgcFeed::open`] verifies the identity again before the capture item exists.
//!   A window of another class (an application of the user) is refused as unsupported: its proof of identity and its picker come with Phase 06-G.
//!
//! * Task 034 (Phase 06-G, ADR 0066): [`UserSelectedWindowPolicy`] grants a window the USER chose in the window picker (token `user:`), only with an
//!   explicit [`UserChoice`] for exactly that identity, only inside the list scope (test mode: own processes) and only after the proof of
//!   [`identity::verify_user_window`]. [`WindowBackend`] opens such a window only with a grant of that policy; test windows keep their own proof.
//!
//! The backend contains no `unsafe` and no system call of its own: everything that touches the system is in `identity`, `wgc` and `window_sys`.
#![forbid(unsafe_code)]

use crate::identity::{
    self, FIXTURE_CLASS, Probe, TargetSpec, USER_TOKEN_PREFIX, UserWindowSpec, WindowProof,
};
use crate::wgc::WgcFeed;
use crate::window_list::{self, ListScope};
use recording_core::feed::FrameFeed;
use recording_core::session::SourceBinding;
use recording_core::source::{
    Availability, Backends, Candidate, CaptureBackend, DenyByDefault, Grant, Refusal,
    SourceIdentity, SourceKind, SourcePolicy, WindowIdentity,
};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// The spec of a window identity (the nonce is the proof token of our own test windows).
fn spec_of(w: &WindowIdentity) -> TargetSpec {
    TargetSpec {
        pid: w.binding.pid,
        hwnd: w.binding.hwnd,
        created: w.binding.created,
        nonce: w.token.clone(),
    }
}

/// Whether the window of `spec` can be captured now, judged by the full identity proof; a refusal is classified by a probe of the same identity.
pub fn window_availability(spec: &TargetSpec) -> Availability {
    match identity::verify_target(spec) {
        Ok(_) => Availability::Available,
        Err(why) => {
            let b = SourceBinding {
                pid: spec.pid,
                created: spec.created,
                hwnd: spec.hwnd,
            };
            match identity::probe(b) {
                Probe::Hidden(_) => Availability::Hidden(why),
                Probe::Gone(_) => Availability::Gone(why),
                // the window is there (or the handle now belongs to something else) but it is not a source this build may capture
                Probe::Valid | Probe::Other(_) => Availability::Unsupported(why),
            }
        }
    }
}

/// A candidate for one of OUR test windows, from the identity its `READY` line gave. The class in the identity is the class the discovery expects
/// (the test window class); whether the real window has it is part of the availability proof.
pub fn fixture_candidate(id: u32, spec: &TargetSpec) -> Candidate {
    Candidate {
        id,
        identity: SourceIdentity::Window(WindowIdentity {
            binding: SourceBinding {
                pid: spec.pid,
                created: spec.created,
                hwnd: spec.hwnd,
            },
            class: FIXTURE_CLASS.into(),
            token: spec.nonce.clone(),
        }),
        label: identity::fixture_title(&spec.nonce),
        availability: window_availability(spec),
    }
}

/// The only policy of this build that grants anything: pictures of one of our own test windows, after the full identity proof. Never audio.
#[derive(Debug, Clone, Copy, Default)]
pub struct OwnTestWindowsPolicy;

impl SourcePolicy for OwnTestWindowsPolicy {
    fn name(&self) -> &'static str {
        "own-test-windows"
    }
    fn authorize(&self, c: &Candidate) -> Result<Grant, Refusal> {
        let SourceIdentity::Window(w) = &c.identity else {
            return DenyByDefault.authorize(c);
        };
        if w.class != FIXTURE_CLASS {
            return Err(Refusal::NotAuthorized(
                "only our own test windows may be recorded in this build".into(),
            ));
        }
        identity::verify_target(&spec_of(w)).map_err(Refusal::NotAuthorized)?;
        Ok(Grant::issue(
            c.identity.clone(),
            self.name(),
            "pictures of one own test window (mf-capwin); no audio, no other window",
        ))
    }
}

/// The identity the window picker policy granted last in THIS process (Task 034, review A1). A `Grant` is a plain value that any code could build with the
/// policy's name; the backend therefore opens a chosen window only when this capability - set exclusively by [`UserSelectedWindowPolicy::authorize`] after
/// all its checks, private to this module - names exactly that identity. It is taken (single use): one grant, one capture.
static ISSUED_USER_GRANT: std::sync::Mutex<Option<WindowIdentity>> = std::sync::Mutex::new(None);

/// The spec of the identity of a window the user chose.
fn user_spec_of(w: &WindowIdentity) -> UserWindowSpec {
    UserWindowSpec {
        pid: w.binding.pid,
        hwnd: w.binding.hwnd,
        created: w.binding.created,
        class: w.class.clone(),
        image: w.token.clone(),
    }
}

/// The user's explicit choice of ONE listed window, made by the "start recording" action of the window picker. It names the exact identity; the policy
/// grants nothing else. (Across the process boundary it is passed to the worker as `--confirmed`; see ADR 0066 pt 4 for what that does and does not prove.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserChoice {
    identity: WindowIdentity,
}

impl UserChoice {
    /// The choice of a listed entry (the picker, after the user pressed "start").
    pub fn of_entry(e: &window_list::WindowEntry) -> UserChoice {
        UserChoice {
            identity: e.identity.clone(),
        }
    }
    /// The choice as the worker received it (`--confirmed`).
    pub fn from_arg(s: &str) -> Result<UserChoice, String> {
        Ok(UserChoice {
            identity: window_list::parse_identity_arg(s)?,
        })
    }
    pub fn identity(&self) -> &WindowIdentity {
        &self.identity
    }
}

/// Grants pictures of the ONE window the user chose in the window picker: never without a choice, never another identity, never outside the list scope,
/// never without the current identity proof. Monitors and games are refused (06-H, D-149). Never audio.
#[derive(Debug, Clone)]
pub struct UserSelectedWindowPolicy {
    choice: Option<UserChoice>,
    scope: ListScope,
}

impl UserSelectedWindowPolicy {
    pub const NAME: &'static str = "user-selected-window";
    pub fn new(choice: Option<UserChoice>, scope: ListScope) -> Self {
        UserSelectedWindowPolicy { choice, scope }
    }
}

impl SourcePolicy for UserSelectedWindowPolicy {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn authorize(&self, c: &Candidate) -> Result<Grant, Refusal> {
        let SourceIdentity::Window(w) = &c.identity else {
            return DenyByDefault.authorize(c);
        };
        if !w.token.starts_with(USER_TOKEN_PREFIX) {
            return Err(Refusal::NotAuthorized(
                "this policy grants only windows chosen in the window picker".into(),
            ));
        }
        let Some(choice) = &self.choice else {
            return Err(Refusal::NotAuthorized(
                "the user has not chosen this window (no explicit choice)".into(),
            ));
        };
        if choice.identity != *w {
            return Err(Refusal::NotAuthorized(
                "this is not the window the user chose".into(),
            ));
        }
        if let ListScope::OwnProcesses(own) = &self.scope
            && !own
                .iter()
                .any(|&(p, cr)| p == w.binding.pid && cr == w.binding.created)
        {
            return Err(Refusal::NotAuthorized(
                "the window is outside the scope of this run (own processes only)".into(),
            ));
        }
        identity::verify_user_window(&user_spec_of(w)).map_err(Refusal::NotAuthorized)?;
        if let Ok(mut g) = ISSUED_USER_GRANT.lock() {
            *g = Some(w.clone());
        } else {
            return Err(Refusal::NotAuthorized(
                "the grant of the window picker could not be recorded".into(),
            ));
        }
        Ok(Grant::issue(
            c.identity.clone(),
            self.name(),
            "pictures of the one window the user chose; no audio of its process, no microphone, no system sound, no other window",
        ))
    }
}

/// The worker's own discovery of the window the user chose: the entry of exactly that window, found with the same scope rules as the list (nothing of any
/// window outside the scope is read). The label is generic: the recorder never prints or logs titles.
pub fn user_window_candidate(
    id: u32,
    scope: &ListScope,
    pid: u32,
    hwnd: u64,
    created: u64,
) -> Result<Candidate, String> {
    let e = window_list::describe(scope, &[std::process::id()], pid, hwnd, created).ok_or(
        "the window is not a listed window of the given process inside the scope (closed, hidden from the list, another process or outside the scope)",
    )?;
    Ok(Candidate {
        label: "okno wybrane przez użytkownika".into(),
        ..window_list::candidate(id, &e)
    })
}

/// Opens the capture of one granted window.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowBackend;

impl CaptureBackend for WindowBackend {
    fn kind(&self) -> SourceKind {
        SourceKind::Window
    }
    fn open(&self, grant: &Grant, stop: Arc<AtomicBool>) -> Result<Box<dyn FrameFeed>, Refusal> {
        let SourceIdentity::Window(w) = grant.identity() else {
            return Err(Refusal::Unsupported(
                "the window backend opens windows only".into(),
            ));
        };
        let proof = if w.token.starts_with(USER_TOKEN_PREFIX) {
            // a window the user chose: only with the grant of the policy that requires the user's explicit choice (Task 034)
            if grant.policy() != UserSelectedWindowPolicy::NAME {
                return Err(Refusal::Unsupported(
                    "a window chosen by the user is opened only with the grant of the window picker policy".into(),
                ));
            }
            // the grant must have been issued by the policy itself in this process (a value built elsewhere with the policy's name is refused)
            let issued = ISSUED_USER_GRANT.lock().ok().and_then(|mut g| g.take());
            if issued.as_ref() != Some(w) {
                return Err(Refusal::NotAuthorized(
                    "this grant was not issued by the window picker policy for this window".into(),
                ));
            }
            WindowProof::User(user_spec_of(w))
        } else {
            if w.class != FIXTURE_CLASS {
                return Err(Refusal::Unsupported(
                    "windows of other applications are recorded only when chosen in the window picker (Phase 06-G)".into(),
                ));
            }
            WindowProof::Fixture(spec_of(w))
        };
        // `WgcFeed::open` runs the full identity proof again before the capture item exists (the window may have changed since the grant)
        match WgcFeed::open(&proof, stop) {
            Ok(f) => Ok(Box::new(f)),
            Err(e) if e.0.starts_with("refused:") => Err(Refusal::IdentityChanged(e.0)),
            Err(e) => Err(Refusal::Unavailable(e.0)),
        }
    }
}

/// One of our own test windows recorded through the whole source model - a one-entry list, the choice of that entry, the grant of
/// [`OwnTestWindowsPolicy`], the start through [`backends`] - for a tool that was given exactly one window. Returns the active slot and the feed,
/// or the refusal named by its stage (`select`, `authorize`, `start`).
pub fn start_own_test_window(
    spec: &TargetSpec,
    stop: Arc<AtomicBool>,
) -> Result<(recording_core::source::SourceSlot, Box<dyn FrameFeed>), String> {
    let list = [fixture_candidate(0, spec)];
    let mut slot = recording_core::source::SourceSlot::new();
    slot.select(&list, 0).map_err(|r| format!("select: {r}"))?;
    slot.authorize(&OwnTestWindowsPolicy)
        .map_err(|r| format!("authorize: {r}"))?;
    let feed = slot
        .start(&backends(None), stop)
        .map_err(|r| format!("start: {r}"))?;
    Ok((slot, feed))
}

/// The backends of this build: windows and (Task 036, ADR 0068) monitors - the monitor backend refuses every live start while
/// `source_monitor::LIVE_MONITOR_CAPTURE_RELEASED` is false. Games (D-149) have none, so they are refused as unsupported.
/// `monitor_salt`: the identity salt of the session that listed the monitors (`None` when no monitor was listed).
pub fn backends(monitor_salt: Option<crate::monitor_list::IdSalt>) -> Backends {
    let mut b = Backends::new();
    // a fresh registry with one backend per kind: registering cannot collide
    let _ = b.register(Box::new(WindowBackend));
    let _ = b.register(Box::new(crate::source_monitor::MonitorBackend::new(
        monitor_salt,
    )));
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use recording_core::source::{GameIdentity, MonitorIdentity};

    fn window(class: &str) -> Candidate {
        Candidate {
            id: 0,
            identity: SourceIdentity::Window(WindowIdentity {
                binding: SourceBinding {
                    pid: 1,
                    created: 2,
                    hwnd: 3,
                },
                class: class.into(),
                token: "0123456789abcdef".into(),
            }),
            label: "x".into(),
            availability: Availability::Available,
        }
    }

    #[test]
    fn the_build_has_a_window_and_a_blocked_monitor_backend_and_no_game_backend() {
        let b = backends(None);
        assert!(b.get(SourceKind::Window).is_some());
        assert!(b.get(SourceKind::Monitor).is_some());
        assert!(b.get(SourceKind::Game).is_none());
        let m = MonitorIdentity::stand_in("D", 1, 0);
        let g = Grant::issue(SourceIdentity::Monitor(m), "any", "test");
        let r = b
            .get(SourceKind::Monitor)
            .map(|be| be.open(&g, Arc::new(AtomicBool::new(false))));
        assert!(
            matches!(r, Some(Err(Refusal::Unsupported(ref w))) if w == crate::source_monitor::BLOCKED_REASON)
        );
    }

    #[test]
    fn the_policy_refuses_monitors_games_and_foreign_windows() {
        let p = OwnTestWindowsPolicy;
        let m = Candidate {
            identity: SourceIdentity::Monitor(MonitorIdentity::stand_in("D", 1, 0)),
            ..window(FIXTURE_CLASS)
        };
        assert!(p.authorize(&m).unwrap_err().to_string().contains("06-H"));
        let SourceIdentity::Window(w) = window(FIXTURE_CLASS).identity else {
            unreachable!()
        };
        let g = Candidate {
            identity: SourceIdentity::Game(GameIdentity {
                window: w,
                executable: "x.exe".into(),
            }),
            ..window(FIXTURE_CLASS)
        };
        assert!(p.authorize(&g).unwrap_err().to_string().contains("D-149"));
        assert!(matches!(
            p.authorize(&window("Notepad")),
            Err(Refusal::NotAuthorized(_))
        ));
        // a test-window identity that does not exist is refused by the identity proof
        assert!(matches!(
            p.authorize(&window(FIXTURE_CLASS)),
            Err(Refusal::NotAuthorized(_))
        ));
    }

    fn user_window(pid: u32) -> Candidate {
        Candidate {
            identity: SourceIdentity::Window(WindowIdentity {
                binding: SourceBinding {
                    pid,
                    created: 2,
                    hwnd: 3,
                },
                class: "Notepad".into(),
                token: "user:0123456789abcdef".into(),
            }),
            ..window("Notepad")
        }
    }

    #[test]
    fn the_user_policy_needs_the_exact_choice_and_the_scope() {
        let c = user_window(1);
        let SourceIdentity::Window(w) = c.identity.clone() else {
            unreachable!()
        };
        let own = ListScope::OwnProcesses(vec![(1, 2)]);
        // no choice: refused (a pid and a handle alone are not an authorization)
        let p = UserSelectedWindowPolicy::new(None, own.clone());
        assert!(
            matches!(p.authorize(&c), Err(Refusal::NotAuthorized(ref m)) if m.contains("no explicit choice"))
        );
        // a choice of another window: refused
        let other = UserChoice::from_arg(&window_list::identity_arg(&WindowIdentity {
            binding: SourceBinding {
                pid: 1,
                created: 2,
                hwnd: 4,
            },
            ..w.clone()
        }))
        .unwrap();
        let p = UserSelectedWindowPolicy::new(Some(other), own.clone());
        assert!(
            matches!(p.authorize(&c), Err(Refusal::NotAuthorized(ref m)) if m.contains("not the window"))
        );
        // the right choice but outside the scope of own processes: refused
        let mine = UserChoice::from_arg(&window_list::identity_arg(&w)).unwrap();
        let p = UserSelectedWindowPolicy::new(
            Some(mine.clone()),
            ListScope::OwnProcesses(vec![(9, 2)]),
        );
        assert!(
            matches!(p.authorize(&c), Err(Refusal::NotAuthorized(ref m)) if m.contains("scope"))
        );
        // the right choice in scope: the identity proof still decides (process 1 created at 2 does not exist)
        let p = UserSelectedWindowPolicy::new(Some(mine), own);
        assert!(
            matches!(p.authorize(&c), Err(Refusal::NotAuthorized(ref m)) if m.contains("refused"))
        );
        // test windows (nonce token), monitors and games are not granted by this policy
        assert!(p.authorize(&window(FIXTURE_CLASS)).is_err());
        let m = Candidate {
            identity: SourceIdentity::Monitor(MonitorIdentity::stand_in("D", 1, 0)),
            ..window(FIXTURE_CLASS)
        };
        assert!(p.authorize(&m).unwrap_err().to_string().contains("06-H"));
    }

    #[test]
    fn the_backend_opens_a_chosen_window_only_with_the_picker_grant() {
        let g = Grant::issue(user_window(1).identity, "own-test-windows", "test");
        let r = WindowBackend.open(&g, Arc::new(AtomicBool::new(false)));
        assert!(
            matches!(r, Err(Refusal::Unsupported(ref w)) if w.contains("window picker policy"))
        );
        // a grant built outside the policy, even with the policy's name, is refused before anything is opened (review A1)
        let g = Grant::issue(
            user_window(1).identity,
            UserSelectedWindowPolicy::NAME,
            "test",
        );
        let r = WindowBackend.open(&g, Arc::new(AtomicBool::new(false)));
        assert!(
            matches!(r, Err(Refusal::NotAuthorized(ref m)) if m.contains("not issued")),
            "{:?}",
            r.as_ref().err()
        );
    }

    #[test]
    fn the_backend_refuses_foreign_windows_before_touching_anything() {
        let g = Grant::issue(window("Notepad").identity, "test", "test");
        let r = WindowBackend.open(&g, Arc::new(AtomicBool::new(false)));
        assert!(matches!(r, Err(Refusal::Unsupported(ref w)) if w.contains("06-G")));
    }
}
