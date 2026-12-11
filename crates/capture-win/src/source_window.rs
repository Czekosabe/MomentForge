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
//! The backend contains no `unsafe` and no system call of its own: everything that touches the system is in `identity` and `wgc`.
#![forbid(unsafe_code)]

use crate::identity::{self, FIXTURE_CLASS, Probe, TargetSpec};
use crate::wgc::WgcFeed;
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
        if w.class != FIXTURE_CLASS {
            return Err(Refusal::Unsupported(
                "windows of other applications are recorded from Phase 06-G (window picker)".into(),
            ));
        }
        // `WgcFeed::open` runs the full identity proof again before the capture item exists (the window may have changed since the grant)
        match WgcFeed::open(&spec_of(w), stop) {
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
        .start(&backends(), stop)
        .map_err(|r| format!("start: {r}"))?;
    Ok((slot, feed))
}

/// The backends of this build: windows only. Monitors (Phase 06-H) and games (D-149) have none, so they are refused as unsupported.
pub fn backends() -> Backends {
    let mut b = Backends::new();
    // a fresh registry: registering the only backend cannot collide
    let _ = b.register(Box::new(WindowBackend));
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
    fn the_build_has_a_window_backend_only() {
        let b = backends();
        assert!(b.get(SourceKind::Window).is_some());
        assert!(b.get(SourceKind::Monitor).is_none());
        assert!(b.get(SourceKind::Game).is_none());
    }

    #[test]
    fn the_policy_refuses_monitors_games_and_foreign_windows() {
        let p = OwnTestWindowsPolicy;
        let m = Candidate {
            identity: SourceIdentity::Monitor(MonitorIdentity {
                device: "D".into(),
                adapter_luid: 1,
                output: 0,
            }),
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

    #[test]
    fn the_backend_refuses_foreign_windows_before_touching_anything() {
        let g = Grant::issue(window("Notepad").identity, "test", "test");
        let r = WindowBackend.open(&g, Arc::new(AtomicBool::new(false)));
        assert!(matches!(r, Err(Refusal::Unsupported(ref w)) if w.contains("06-G")));
    }
}
