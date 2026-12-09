//! The recording state machine.
//!
//! Rules that the tests pin down:
//! * a source is identified by process id **and** creation time **and** window; a binding with a zero creation time (partial identity) is refused;
//! * when the source is lost the session never switches to the desktop or to another window: it waits for the SAME source (same identity) for a bounded
//!   grace period and then stops safely, finalising what was recorded;
//! * every fault still goes through `Stopping` -> `Finalizing` when there is data to keep (data safety first), except a fault while arming (nothing recorded);
//! * a terminal state (`Finished`, `Failed`) never changes again.
//!
//! Time is passed in (`now_ms`), so the machine is deterministic.

use std::fmt;

/// Who is being recorded. `created` is the process creation time (FILETIME); zero means "unknown" and is never accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceBinding {
    pub pid: u32,
    pub created: u64,
    pub hwnd: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    UserRequest,
    SourceGone,
    DiskExhausted,
    Fault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Arming,
    Recording,
    SourceLost,
    Stopping(StopReason),
    Finalizing,
    Finished,
    Failed,
}

impl State {
    pub fn is_terminal(self) -> bool {
        matches!(self, State::Finished | State::Failed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Arm(SourceBinding),
    Started,
    SourceLost,
    SourceReturned(SourceBinding),
    StopRequested,
    DiskExhausted,
    EncoderDrained,
    Finalized,
    Fault(String),
    Tick,
}

impl Event {
    fn name(&self) -> &'static str {
        match self {
            Event::Arm(_) => "Arm",
            Event::Started => "Started",
            Event::SourceLost => "SourceLost",
            Event::SourceReturned(_) => "SourceReturned",
            Event::StopRequested => "StopRequested",
            Event::DiskExhausted => "DiskExhausted",
            Event::EncoderDrained => "EncoderDrained",
            Event::Finalized => "Finalized",
            Event::Fault(_) => "Fault",
            Event::Tick => "Tick",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionError {
    pub from: State,
    pub event: &'static str,
    pub why: &'static str,
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "event {} is not allowed in state {:?}: {}",
            self.event, self.from, self.why
        )
    }
}

impl std::error::Error for TransitionError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionPolicy {
    /// How long a lost source may take to come back (same identity) before the session stops.
    pub lost_grace_ms: u64,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        SessionPolicy {
            lost_grace_ms: 10_000,
        }
    }
}

/// What the user interface may show about the source (REQ-CAP-07: an honest state).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceStats {
    pub losses: u32,
    pub resumes: u32,
    /// Returns refused because the identity differed (a different process or window): never recorded.
    pub rejected_rebinds: u32,
}

const HISTORY_LIMIT: usize = 256;

#[derive(Debug, Clone)]
pub struct Session {
    state: State,
    binding: Option<SourceBinding>,
    lost_since_ms: Option<u64>,
    policy: SessionPolicy,
    stats: SourceStats,
    history: Vec<(u64, State)>,
    fault: Option<String>,
}

impl Session {
    pub fn new(policy: SessionPolicy) -> Self {
        Session {
            state: State::Idle,
            binding: None,
            lost_since_ms: None,
            policy,
            stats: SourceStats::default(),
            history: Vec::new(),
            fault: None,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn binding(&self) -> Option<SourceBinding> {
        self.binding
    }

    pub fn source_stats(&self) -> SourceStats {
        self.stats
    }

    /// The text of the fault that ended or degraded the session, when there was one.
    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    /// Bounded history of (time, state) changes, oldest first.
    pub fn history(&self) -> &[(u64, State)] {
        &self.history
    }

    fn go(&mut self, now_ms: u64, to: State) -> Result<State, TransitionError> {
        if self.state != to {
            self.state = to;
            if self.history.len() >= HISTORY_LIMIT {
                self.history.remove(0);
            }
            self.history.push((now_ms, to));
        }
        Ok(to)
    }

    fn refuse(&self, ev: &Event, why: &'static str) -> Result<State, TransitionError> {
        Err(TransitionError {
            from: self.state,
            event: ev.name(),
            why,
        })
    }

    /// Applies one event. An illegal event is refused and leaves the state untouched.
    pub fn apply(&mut self, ev: Event, now_ms: u64) -> Result<State, TransitionError> {
        use State::{Arming, Failed, Finalizing, Finished, Idle, Recording, SourceLost, Stopping};
        if self.state.is_terminal() {
            return self.refuse(&ev, "the session is over");
        }
        match (self.state, &ev) {
            (_, Event::Tick) if !matches!(self.state, SourceLost) => Ok(self.state),
            (Idle, Event::Arm(b)) => {
                if b.created == 0 {
                    return self.refuse(
                        &ev,
                        "the source identity is partial (unknown creation time)",
                    );
                }
                self.binding = Some(*b);
                self.go(now_ms, Arming)
            }
            (Arming, Event::Started) => self.go(now_ms, Recording),
            (Arming, Event::StopRequested) => self.go(now_ms, Stopping(StopReason::UserRequest)),
            (Arming, Event::Fault(why)) => {
                self.fault = Some(why.clone());
                self.go(now_ms, Failed)
            }
            (Recording, Event::SourceLost) => {
                self.stats.losses += 1;
                self.lost_since_ms = Some(now_ms);
                self.go(now_ms, SourceLost)
            }
            (Recording, Event::StopRequested) => self.go(now_ms, Stopping(StopReason::UserRequest)),
            (Recording, Event::DiskExhausted) => {
                self.go(now_ms, Stopping(StopReason::DiskExhausted))
            }
            (Recording | SourceLost, Event::Fault(why)) => {
                self.fault = Some(why.clone());
                self.go(now_ms, Stopping(StopReason::Fault))
            }
            (SourceLost, Event::SourceReturned(b)) => {
                let since = self.lost_since_ms.unwrap_or(now_ms);
                if now_ms.saturating_sub(since) >= self.policy.lost_grace_ms {
                    // too late, whoever returns (and even when the periodic tick was missed): the decision to stop stands
                    self.go(now_ms, Stopping(StopReason::SourceGone))
                } else if Some(*b) == self.binding {
                    self.stats.resumes += 1;
                    self.lost_since_ms = None;
                    self.go(now_ms, Recording)
                } else {
                    // a different process/window: never recorded, never adopted; the grace period keeps running
                    self.stats.rejected_rebinds += 1;
                    Ok(self.state)
                }
            }
            (SourceLost, Event::Tick) => {
                let since = self.lost_since_ms.unwrap_or(now_ms);
                if now_ms.saturating_sub(since) >= self.policy.lost_grace_ms {
                    self.go(now_ms, Stopping(StopReason::SourceGone))
                } else {
                    Ok(self.state)
                }
            }
            (SourceLost, Event::StopRequested) => {
                self.go(now_ms, Stopping(StopReason::UserRequest))
            }
            (SourceLost, Event::DiskExhausted) => {
                self.go(now_ms, Stopping(StopReason::DiskExhausted))
            }
            (Stopping(_), Event::EncoderDrained) => self.go(now_ms, Finalizing),
            // a second stop request, a disk warning or another source loss while stopping changes nothing
            (Stopping(_), Event::StopRequested | Event::DiskExhausted | Event::SourceLost) => {
                Ok(self.state)
            }
            (Stopping(_), Event::Fault(why)) => {
                self.fault.get_or_insert_with(|| why.clone());
                Ok(self.state)
            }
            (Finalizing, Event::Finalized) => self.go(now_ms, Finished),
            (Finalizing, Event::Fault(why)) => {
                self.fault = Some(why.clone());
                self.go(now_ms, Failed)
            }
            (Finalizing, Event::StopRequested | Event::DiskExhausted | Event::SourceLost) => {
                Ok(self.state)
            }
            _ => self.refuse(&ev, "not valid in this state"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(pid: u32, created: u64, hwnd: u64) -> SourceBinding {
        SourceBinding { pid, created, hwnd }
    }

    fn running() -> Session {
        let mut s = Session::new(SessionPolicy {
            lost_grace_ms: 1000,
        });
        assert_eq!(s.apply(Event::Arm(b(10, 111, 7)), 0), Ok(State::Arming));
        assert_eq!(s.apply(Event::Started, 1), Ok(State::Recording));
        s
    }

    #[test]
    fn happy_path_ends_in_finished() {
        let mut s = running();
        assert_eq!(
            s.apply(Event::StopRequested, 10),
            Ok(State::Stopping(StopReason::UserRequest))
        );
        assert_eq!(s.apply(Event::EncoderDrained, 11), Ok(State::Finalizing));
        assert_eq!(s.apply(Event::Finalized, 12), Ok(State::Finished));
        assert!(s.state().is_terminal());
        let states: Vec<State> = s.history().iter().map(|h| h.1).collect();
        assert_eq!(
            states,
            vec![
                State::Arming,
                State::Recording,
                State::Stopping(StopReason::UserRequest),
                State::Finalizing,
                State::Finished
            ]
        );
    }

    #[test]
    fn partial_identity_is_refused() {
        let mut s = Session::new(SessionPolicy::default());
        let r = s.apply(Event::Arm(b(10, 0, 7)), 0);
        assert!(r.is_err());
        assert_eq!(s.state(), State::Idle);
        assert!(s.binding().is_none());
    }

    #[test]
    fn the_same_source_returning_resumes_recording() {
        let mut s = running();
        assert_eq!(s.apply(Event::SourceLost, 100), Ok(State::SourceLost));
        assert_eq!(s.apply(Event::Tick, 500), Ok(State::SourceLost));
        assert_eq!(
            s.apply(Event::SourceReturned(b(10, 111, 7)), 600),
            Ok(State::Recording)
        );
        let st = s.source_stats();
        assert_eq!((st.losses, st.resumes, st.rejected_rebinds), (1, 1, 0));
    }

    #[test]
    fn the_same_source_returning_after_the_grace_period_does_not_resume_even_without_a_tick() {
        let mut s = running();
        let _ = s.apply(Event::SourceLost, 100);
        assert_eq!(
            s.apply(Event::SourceReturned(b(10, 111, 7)), 1100),
            Ok(State::Stopping(StopReason::SourceGone))
        );
        assert_eq!(s.source_stats().resumes, 0);
    }

    #[test]
    fn a_different_source_is_never_adopted_and_the_grace_period_still_ends_the_session() {
        let mut s = running();
        let _ = s.apply(Event::SourceLost, 100);
        // same pid but a recycled process (different creation time), a different window of the same process, and another process
        for other in [b(10, 999, 7), b(10, 111, 8), b(11, 111, 7)] {
            assert_eq!(
                s.apply(Event::SourceReturned(other), 200),
                Ok(State::SourceLost),
                "{other:?}"
            );
        }
        assert_eq!(s.source_stats().rejected_rebinds, 3);
        assert_eq!(s.apply(Event::Tick, 1099), Ok(State::SourceLost));
        assert_eq!(
            s.apply(Event::Tick, 1100),
            Ok(State::Stopping(StopReason::SourceGone))
        );
        assert_eq!(
            s.binding(),
            Some(b(10, 111, 7)),
            "the binding never changes"
        );
    }

    #[test]
    fn a_fault_while_recording_still_finalises_the_data() {
        let mut s = running();
        assert_eq!(
            s.apply(Event::Fault("encoder died".into()), 5),
            Ok(State::Stopping(StopReason::Fault))
        );
        assert_eq!(s.fault(), Some("encoder died"));
        assert_eq!(s.apply(Event::EncoderDrained, 6), Ok(State::Finalizing));
        assert_eq!(s.apply(Event::Finalized, 7), Ok(State::Finished));
    }

    #[test]
    fn a_fault_during_finalising_or_arming_fails_the_session() {
        let mut s = running();
        let _ = s.apply(Event::StopRequested, 1);
        let _ = s.apply(Event::EncoderDrained, 2);
        assert_eq!(
            s.apply(Event::Fault("mux failed".into()), 3),
            Ok(State::Failed)
        );
        let mut a = Session::new(SessionPolicy::default());
        let _ = a.apply(Event::Arm(b(1, 1, 1)), 0);
        assert_eq!(
            a.apply(Event::Fault("no encoder".into()), 1),
            Ok(State::Failed)
        );
    }

    #[test]
    fn disk_exhaustion_stops_safely_from_recording_and_from_source_lost() {
        let mut s = running();
        assert_eq!(
            s.apply(Event::DiskExhausted, 3),
            Ok(State::Stopping(StopReason::DiskExhausted))
        );
        let mut l = running();
        let _ = l.apply(Event::SourceLost, 3);
        assert_eq!(
            l.apply(Event::DiskExhausted, 4),
            Ok(State::Stopping(StopReason::DiskExhausted))
        );
    }

    #[test]
    fn repeated_stop_requests_while_stopping_are_harmless() {
        let mut s = running();
        let _ = s.apply(Event::StopRequested, 1);
        assert_eq!(
            s.apply(Event::StopRequested, 2),
            Ok(State::Stopping(StopReason::UserRequest))
        );
        assert_eq!(
            s.apply(Event::SourceLost, 3),
            Ok(State::Stopping(StopReason::UserRequest))
        );
        let _ = s.apply(Event::EncoderDrained, 4);
        assert_eq!(s.apply(Event::StopRequested, 5), Ok(State::Finalizing));
    }

    /// Exhaustive table: no combination panics, an illegal one leaves the state untouched, and terminal states accept nothing.
    #[test]
    fn every_state_event_pair_is_total_and_terminal_states_are_final() {
        let id = b(10, 111, 7);
        let other = b(11, 5, 5);
        let events = || {
            vec![
                Event::Arm(id),
                Event::Arm(b(1, 0, 1)),
                Event::Started,
                Event::SourceLost,
                Event::SourceReturned(id),
                Event::SourceReturned(other),
                Event::StopRequested,
                Event::DiskExhausted,
                Event::EncoderDrained,
                Event::Finalized,
                Event::Fault("x".into()),
                Event::Tick,
            ]
        };
        // reach every state by a path of events, then try every event
        let paths: Vec<Vec<Event>> = vec![
            vec![],
            vec![Event::Arm(id)],
            vec![Event::Arm(id), Event::Started],
            vec![Event::Arm(id), Event::Started, Event::SourceLost],
            vec![Event::Arm(id), Event::Started, Event::StopRequested],
            vec![
                Event::Arm(id),
                Event::Started,
                Event::StopRequested,
                Event::EncoderDrained,
            ],
            vec![
                Event::Arm(id),
                Event::Started,
                Event::StopRequested,
                Event::EncoderDrained,
                Event::Finalized,
            ],
            vec![Event::Arm(id), Event::Fault("f".into())],
        ];
        let mut seen = std::collections::BTreeSet::new();
        for path in paths {
            for ev in events() {
                let mut s = Session::new(SessionPolicy { lost_grace_ms: 10 });
                for p in &path {
                    let _ = s.apply(p.clone(), 0);
                }
                let before = s.state();
                seen.insert(format!("{before:?}"));
                let r = s.apply(ev.clone(), 1);
                if before.is_terminal() {
                    assert!(r.is_err(), "{before:?} accepted {ev:?}");
                    assert_eq!(s.state(), before);
                }
                if r.is_err() {
                    assert_eq!(s.state(), before, "an illegal event changed the state");
                }
            }
        }
        for want in [
            "Idle",
            "Arming",
            "Recording",
            "SourceLost",
            "Finalizing",
            "Finished",
            "Failed",
        ] {
            assert!(
                seen.contains(want),
                "state {want} was not reached by the table"
            );
        }
        assert!(seen.iter().any(|s| s.starts_with("Stopping")));
    }

    #[test]
    fn history_is_bounded() {
        let mut s = Session::new(SessionPolicy {
            lost_grace_ms: u64::MAX,
        });
        let _ = s.apply(Event::Arm(b(1, 1, 1)), 0);
        let _ = s.apply(Event::Started, 0);
        for i in 0..1000u64 {
            let _ = s.apply(Event::SourceLost, i);
            let _ = s.apply(Event::SourceReturned(b(1, 1, 1)), i);
        }
        assert!(s.history().len() <= HISTORY_LIMIT);
        assert_eq!(s.source_stats().losses, 1000);
    }
}
