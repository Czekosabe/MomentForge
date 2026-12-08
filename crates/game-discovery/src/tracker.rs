//! Sessions over time and the deterministic choice of the active source (REQ-SRC-03, REQ-SWT-01…03; recording itself is not part of this task).
//!
//! * A **session** is one process identity (PID + creation time) that the classifier calls a game (or a possible one). A PID that comes back with
//!   another creation time is a **different** process: the old session ends with [`EndReason::PidReused`] and a new one starts.
//! * **Stability:** a candidate becomes `Started` only after it was seen for at least `min_stable_ms` and in two snapshots, so splash screens,
//!   installers and one-frame windows do not produce events. A process that exits is ended at once — but never on an *incomplete* snapshot.
//! * **Selection** ([`Selection`]) never invents a source: a manual pin wins and survives Alt+Tab; follow-the-foreground switches only after
//!   `focus_hysteresis_ms`; when the foreground is not a game the current choice is *held* (never replaced by the desktop); two equally good games
//!   without a focus signal are `Ambiguous` and nothing is chosen. A pin is bound to the application (`app_key`), so it finds the game again after a restart.
//! * Memory is bounded: at most `max_sessions` sessions; events are returned to the caller, not queued here.

use crate::classify::{Candidate, Classification, Kind};
use crate::model::{ProcessIdentity, Snapshot};
use crate::rules::Policy;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackerConfig {
    pub min_stable_ms: u64,
    pub focus_hysteresis_ms: u64,
    pub max_sessions: usize,
    /// Follow the focused eligible game (REQ-SWT-02); when `false`, only a pin or a single eligible game is ever selected.
    pub follow_foreground: bool,
}

impl Default for TrackerConfig {
    fn default() -> Self {
        Self {
            min_stable_ms: 1500,
            focus_hysteresis_ms: 1500,
            max_sessions: 256,
            follow_foreground: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    ProcessExited,
    /// The PID is now owned by a process with another creation time (or, for partial identities, another image).
    PidReused,
    /// The process lives on but is no longer a game candidate (rule changed, evidence gone) for longer than the grace period.
    NoLongerCandidate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Pinned,
    Foreground,
    OnlyCandidate,
    /// The foreground moved to something that is not a game; the previous choice is kept (no fallback to the desktop).
    Held,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    Idle,
    Active {
        identity: ProcessIdentity,
        group: ProcessIdentity,
        via: Via,
    },
    /// Several eligible games and no focus signal to tell them apart: nothing is chosen (REQ-SWT-03).
    Ambiguous(Vec<ProcessIdentity>),
    /// The pinned application is not running (or became blocked).
    PinnedUnavailable {
        app_key: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Started {
        identity: ProcessIdentity,
        name: String,
        kind: Kind,
        auto_eligible: bool,
    },
    Ended {
        identity: ProcessIdentity,
        name: String,
        reason: EndReason,
    },
    /// Kind, policy or eligibility of a running session changed (rule edited, evidence changed).
    Reclassified {
        identity: ProcessIdentity,
        kind: Kind,
        policy: Policy,
        auto_eligible: bool,
    },
    SelectionChanged {
        from: Selection,
        to: Selection,
    },
    /// The process list could not be read completely: sessions were kept as they were.
    SnapshotIncomplete,
    /// A new candidate was ignored because `max_sessions` is reached.
    SessionLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinError {
    NotFound,
    /// Block is absolute (REQ-PRF-02): a blocked application cannot be pinned.
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub identity: ProcessIdentity,
    pub group: ProcessIdentity,
    pub exe_name: String,
    pub name: String,
    pub app_key: String,
    pub kind: Kind,
    pub policy: Policy,
    pub auto_eligible: bool,
    pub manual_eligible: bool,
    /// May be kept as the current choice although it has no capturable window right now (never a reason to start a choice).
    pub holdable: bool,
    pub foreground: bool,
    pub window: Option<u64>,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    pub seen: u32,
    pub started: bool,
    missing_since: Option<u64>,
}

fn app_key_of(c: &Candidate) -> String {
    c.image_path.clone().unwrap_or_else(|| c.exe_name.clone())
}

#[derive(Debug)]
pub struct Tracker {
    cfg: TrackerConfig,
    sessions: BTreeMap<ProcessIdentity, Session>,
    pin: Option<String>,
    selection: Selection,
    /// (group, since): the focused eligible group that is waiting out the hysteresis.
    switch_candidate: Option<(ProcessIdentity, u64)>,
    /// `SessionLimit` is reported once per episode, not on every poll.
    at_limit: bool,
}

impl Tracker {
    pub fn new(cfg: TrackerConfig) -> Self {
        Self {
            cfg,
            sessions: BTreeMap::new(),
            pin: None,
            selection: Selection::Idle,
            switch_candidate: None,
            at_limit: false,
        }
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }
    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.sessions.values().filter(|s| s.started)
    }
    pub fn pinned(&self) -> Option<&str> {
        self.pin.as_deref()
    }
    pub fn session(&self, id: ProcessIdentity) -> Option<&Session> {
        self.sessions.get(&id).filter(|s| s.started)
    }

    /// Pin the application of a running session (by its identity). Blocked applications are refused.
    pub fn pin_session(&mut self, id: ProcessIdentity) -> Result<(), PinError> {
        let s = self
            .sessions
            .get(&id)
            .filter(|s| s.started)
            .ok_or(PinError::NotFound)?;
        if s.policy == Policy::Block || !s.manual_eligible {
            return Err(PinError::Blocked);
        }
        self.pin = Some(s.app_key.clone());
        Ok(())
    }
    /// Pin an application that is not running (by image path), so that it is chosen when it starts (REQ-SWT-02).
    pub fn pin_app(&mut self, app_key: &str) {
        self.pin = Some(crate::paths::normalize(app_key));
    }
    pub fn unpin(&mut self) {
        self.pin = None;
    }

    pub fn update(&mut self, class: &Classification, snap: &Snapshot) -> Vec<Event> {
        let now = snap.taken_ms;
        let mut events = Vec::new();
        let mut proc_by_pid: HashMap<u32, &crate::model::ProcessInfo> = HashMap::new();
        for p in &snap.processes {
            proc_by_pid.insert(p.identity.pid, p);
        }
        if !snap.complete {
            events.push(Event::SnapshotIncomplete);
        }

        // 1. PID reuse and process exit (exit only on a complete snapshot)
        let ids: Vec<ProcessIdentity> = self.sessions.keys().copied().collect();
        for id in ids {
            let Some(s) = self.sessions.get(&id) else {
                continue;
            };
            let reason = match proc_by_pid.get(&id.pid) {
                Some(p) if p.identity == id => {
                    // partial identities cannot see a creation-time change: compare the image as well
                    let same = id.is_complete()
                        || (p.exe_name == s.exe_name
                            && p.image_path
                                .as_deref()
                                .map(|x| x == s.app_key)
                                .unwrap_or(true));
                    if same {
                        None
                    } else {
                        Some(EndReason::PidReused)
                    }
                }
                // the same PID with a partial identity on one side (creation time unreadable once): same process when the image matches
                Some(p)
                    if (!p.identity.is_complete() || !id.is_complete())
                        && p.exe_name == s.exe_name
                        && p.image_path.as_deref().is_none_or(|x| x == s.app_key) =>
                {
                    None
                }
                Some(_) => Some(EndReason::PidReused),
                None if snap.complete => Some(EndReason::ProcessExited),
                None => None,
            };
            if let Some(r) = reason
                && let Some(s) = self.sessions.remove(&id)
                && s.started
            {
                events.push(Event::Ended {
                    identity: id,
                    name: s.name,
                    reason: r,
                });
            }
        }

        // 2. refresh known sessions, create new ones
        let present: HashMap<ProcessIdentity, &Candidate> = class
            .candidates
            .iter()
            .filter(|c| matches!(c.kind, Kind::Game | Kind::Possible))
            .map(|c| (c.identity, c))
            .collect();
        let known: Vec<ProcessIdentity> = self.sessions.keys().copied().collect();
        for id in known {
            match present.get(&id) {
                Some(c) => {
                    let Some(s) = self.sessions.get_mut(&id) else {
                        continue;
                    };
                    s.missing_since = None;
                    s.last_seen_ms = now;
                    s.seen = s.seen.saturating_add(1);
                    s.group = c.group;
                    s.window = c.window.as_ref().map(|w| w.hwnd);
                    s.foreground = c.window.as_ref().is_some_and(|w| w.foreground);
                    s.name = c.display_name();
                    let changed = (s.kind, s.policy, s.auto_eligible, s.manual_eligible)
                        != (c.kind, c.policy, c.auto_eligible, c.manual_eligible);
                    s.kind = c.kind;
                    s.policy = c.policy;
                    s.auto_eligible = c.auto_eligible;
                    s.manual_eligible = c.manual_eligible;
                    s.holdable = c.holdable;
                    if s.started {
                        if changed {
                            events.push(Event::Reclassified {
                                identity: id,
                                kind: c.kind,
                                policy: c.policy,
                                auto_eligible: c.auto_eligible,
                            });
                        }
                    } else if s.seen >= 2
                        && now.saturating_sub(s.first_seen_ms) >= self.cfg.min_stable_ms
                    {
                        s.started = true;
                        events.push(Event::Started {
                            identity: id,
                            name: s.name.clone(),
                            kind: s.kind,
                            auto_eligible: s.auto_eligible,
                        });
                    }
                }
                None => {
                    // an incomplete snapshot proves nothing about a process it does not list: leave the session as it was
                    if !snap.complete && !proc_by_pid.contains_key(&id.pid) {
                        continue;
                    }
                    // the process lives but is not (or no longer) a candidate
                    let grace = self.cfg.min_stable_ms;
                    let Some(s) = self.sessions.get_mut(&id) else {
                        continue;
                    };
                    s.foreground = false;
                    let since = *s.missing_since.get_or_insert(now);
                    if now.saturating_sub(since) >= grace
                        && let Some(s) = self.sessions.remove(&id)
                        && s.started
                    {
                        events.push(Event::Ended {
                            identity: id,
                            name: s.name,
                            reason: EndReason::NoLongerCandidate,
                        });
                    }
                }
            }
        }
        // new sessions in a stable order, real games before "possible" windows (which slot wins at the cap must not be random)
        let mut fresh: Vec<(&ProcessIdentity, &&Candidate)> = present
            .iter()
            .filter(|(id, _)| !self.sessions.contains_key(*id))
            .collect();
        fresh.sort_by_key(|(id, c)| (c.kind != Kind::Game, **id));
        let mut hit_limit = false;
        for (id, c) in fresh {
            if self.sessions.len() >= self.cfg.max_sessions {
                hit_limit = true;
                break;
            }
            self.sessions.insert(
                *id,
                Session {
                    identity: *id,
                    group: c.group,
                    exe_name: c.exe_name.clone(),
                    name: c.display_name(),
                    app_key: app_key_of(c),
                    kind: c.kind,
                    policy: c.policy,
                    auto_eligible: c.auto_eligible,
                    manual_eligible: c.manual_eligible,
                    holdable: c.holdable,
                    foreground: c.window.as_ref().is_some_and(|w| w.foreground),
                    window: c.window.as_ref().map(|w| w.hwnd),
                    first_seen_ms: now,
                    last_seen_ms: now,
                    seen: 1,
                    started: false,
                    missing_since: None,
                },
            );
        }
        if hit_limit && !self.at_limit {
            events.push(Event::SessionLimit);
        }
        self.at_limit = hit_limit;

        // 3. selection (a change of `via` alone is not a change of the chosen source: no event)
        let new_sel = self.compute_selection(now);
        if new_sel != self.selection {
            let same_source = match (&self.selection, &new_sel) {
                (
                    Selection::Active {
                        identity: a,
                        group: ga,
                        ..
                    },
                    Selection::Active {
                        identity: b,
                        group: gb,
                        ..
                    },
                ) => a == b && ga == gb,
                _ => false,
            };
            let from = std::mem::replace(&mut self.selection, new_sel.clone());
            if !same_source {
                events.push(Event::SelectionChanged { from, to: new_sel });
            }
        }
        events
    }

    /// The process that stands for a group: only members that may be chosen (never a blocked, ignored or window-less helper-like member).
    fn representative(&self, group: ProcessIdentity) -> Option<&Session> {
        let members = |strict: bool| {
            self.sessions.values().filter(move |s| {
                s.started
                    && s.group == group
                    && s.policy != Policy::Block
                    && if strict { s.auto_eligible } else { s.holdable }
            })
        };
        [true, false].into_iter().find_map(|strict| {
            members(strict)
                .find(|s| s.foreground)
                .or_else(|| members(strict).find(|s| s.identity == group))
                .or_else(|| members(strict).min_by_key(|s| (s.first_seen_ms, s.identity)))
        })
    }

    fn compute_selection(&mut self, now: u64) -> Selection {
        // a pin decides everything (REQ-SWT-01): foreground changes never move it
        if let Some(key) = self.pin.clone() {
            self.switch_candidate = None;
            let mut hits: Vec<&Session> = self
                .sessions
                .values()
                .filter(|s| {
                    s.started && s.app_key == key && s.policy != Policy::Block && s.manual_eligible
                })
                .collect();
            hits.sort_by_key(|s| (!s.foreground, s.first_seen_ms, s.identity));
            return match hits.first() {
                Some(s) => Selection::Active {
                    identity: s.identity,
                    group: s.group,
                    via: Via::Pinned,
                },
                None => Selection::PinnedUnavailable { app_key: key },
            };
        }

        // eligible groups (one entry per group: the app counts once however many of its processes have windows)
        let mut groups: Vec<ProcessIdentity> = self
            .sessions
            .values()
            .filter(|s| s.started && s.auto_eligible)
            .map(|s| s.group)
            .collect();
        groups.sort();
        groups.dedup();
        // the current choice is followed by the identity it points at (its group may change when a bootstrap process exits) and may be held while
        // it has no capturable window for a moment (another virtual desktop, a mode switch)
        let current_group = match &self.selection {
            Selection::Active {
                identity, group, ..
            } => {
                let g = self
                    .sessions
                    .get(identity)
                    .filter(|s| s.started && s.policy != Policy::Block)
                    .map_or(*group, |s| s.group);
                let holdable = groups.contains(&g)
                    || self.sessions.values().any(|s| {
                        s.started && s.group == g && s.holdable && s.policy != Policy::Block
                    });
                holdable.then_some(g)
            }
            _ => None,
        };
        if groups.is_empty() && current_group.is_none() {
            self.switch_candidate = None;
            return Selection::Idle;
        }
        // without "follow the foreground" the focus is not a signal at all: only a pin or a single eligible game can be chosen
        let fg_group = if self.cfg.follow_foreground {
            self.sessions
                .values()
                .find(|s| s.started && s.auto_eligible && s.foreground)
                .map(|s| s.group)
        } else {
            None
        };

        let chosen: Option<(ProcessIdentity, Via)> = match (fg_group, current_group) {
            (Some(fg), Some(cur)) if fg == cur => {
                self.switch_candidate = None;
                Some((cur, Via::Foreground))
            }
            (Some(fg), Some(cur)) if self.cfg.follow_foreground => {
                // another eligible game has the focus: switch only when it keeps it long enough
                let since = match self.switch_candidate {
                    Some((g, t)) if g == fg => t,
                    _ => {
                        self.switch_candidate = Some((fg, now));
                        now
                    }
                };
                if now.saturating_sub(since) >= self.cfg.focus_hysteresis_ms {
                    self.switch_candidate = None;
                    Some((fg, Via::Foreground))
                } else {
                    Some((cur, Via::Held))
                }
            }
            (Some(_), Some(cur)) => Some((cur, Via::Held)),
            (Some(fg), None) => {
                self.switch_candidate = None;
                Some((fg, Via::Foreground))
            }
            (None, Some(cur)) => {
                // the focus is on something that is not an eligible game: keep what we had, never fall back to the desktop
                self.switch_candidate = None;
                Some((cur, Via::Held))
            }
            (None, None) => {
                self.switch_candidate = None;
                if groups.len() == 1 {
                    Some((groups[0], Via::OnlyCandidate))
                } else {
                    None
                }
            }
        };
        match chosen {
            Some((g, via)) => match self.representative(g) {
                Some(s) => Selection::Active {
                    identity: s.identity,
                    group: g,
                    via,
                },
                None => Selection::Idle,
            },
            None => Selection::Ambiguous(
                groups
                    .iter()
                    .filter_map(|g| self.representative(*g).map(|s| s.identity))
                    .collect(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::Classifier;
    use crate::installed::InstalledIndex;
    use crate::model::{ProcessInfo, Rect, WindowInfo};
    use crate::rules::{Matcher, Rule, RuleSet};

    const MON: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    /// A scripted world: processes and windows changed by hand, snapshots taken at chosen times.
    struct World {
        procs: Vec<ProcessInfo>,
        wins: Vec<WindowInfo>,
        fg: Option<u64>,
        complete: bool,
        rules: RuleSet,
    }

    impl World {
        fn new() -> Self {
            let mut rules = RuleSet::new();
            // every test app is declared by a rule so that the tracker, not the heuristics, is under test
            rules
                .add(Rule {
                    label: String::new(),
                    policy: Policy::Auto,
                    matcher: Matcher {
                        dir: Some("d:\\games".into()),
                        ..Matcher::default()
                    },
                })
                .expect("rule");
            Self {
                procs: vec![ProcessInfo::new(4, 1, 0, "system", None)],
                wins: vec![],
                fg: None,
                complete: true,
                rules,
            }
        }
        fn game(&mut self, pid: u32, created: u64, name: &str) -> ProcessIdentity {
            let path = format!("D:\\Games\\{name}\\{name}.exe");
            self.procs.push(ProcessInfo::new(
                pid,
                created,
                4,
                &format!("{name}.exe"),
                Some(&path),
            ));
            self.wins.push(WindowInfo::simple(
                1000 + pid as u64,
                pid,
                "Game",
                name,
                Rect::new(100, 100, 900, 700),
                MON,
            ));
            ProcessIdentity::new(pid, created)
        }
        fn kill(&mut self, pid: u32) {
            self.procs.retain(|p| p.identity.pid != pid);
            self.wins.retain(|w| w.pid != pid);
        }
        fn focus(&mut self, pid: Option<u32>) {
            self.fg = pid.map(|p| 1000 + p as u64);
        }
        fn step(&self, t: &mut Tracker, ms: u64) -> Vec<Event> {
            let snap = Snapshot {
                processes: self.procs.clone(),
                windows: self.wins.clone(),
                foreground: self.fg,
                taken_ms: ms,
                complete: self.complete,
                ..Snapshot::default()
            };
            let inst = InstalledIndex::default();
            let class = Classifier::new(&self.rules, &inst).classify(&snap);
            t.update(&class, &snap)
        }
    }

    fn sel_id(t: &Tracker) -> Option<u32> {
        match t.selection() {
            Selection::Active { identity, .. } => Some(identity.pid),
            _ => None,
        }
    }

    #[test]
    fn start_needs_stability_and_a_transient_window_never_reports() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        let a = w.game(100, 10, "alpha");
        assert!(w.step(&mut t, 0).is_empty(), "first sight is not a start");
        assert!(
            w.step(&mut t, 1000).is_empty(),
            "still inside the stability period"
        );
        let ev = w.step(&mut t, 1600);
        assert!(
            ev.iter()
                .any(|e| matches!(e, Event::Started { identity, .. } if *identity == a))
        );
        // a splash window that disappears before it is stable
        let mut w2 = World::new();
        let mut t2 = Tracker::new(TrackerConfig::default());
        w2.game(200, 10, "splash");
        w2.step(&mut t2, 0);
        w2.kill(200);
        let ev = w2.step(&mut t2, 400);
        assert!(
            ev.iter()
                .all(|e| !matches!(e, Event::Started { .. } | Event::Ended { .. })),
            "{ev:?}"
        );
        assert_eq!(t2.sessions().count(), 0);
    }

    #[test]
    fn exit_and_restart_with_pid_reuse_are_different_sessions() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        let old = w.game(100, 10, "alpha");
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(t.sessions().count(), 1);
        // the game exits and Windows hands PID 100 to a new process (another creation time) with the same exe
        w.kill(100);
        let new = w.game(100, 99, "alpha");
        let ev = w.step(&mut t, 2000);
        assert!(
            ev.contains(&Event::Ended {
                identity: old,
                name: "alpha.exe".into(),
                reason: EndReason::PidReused
            }),
            "{ev:?}"
        );
        assert!(
            t.session(new).is_none(),
            "the new process must prove itself again"
        );
        assert!(t.session(old).is_none());
        w.step(&mut t, 2800);
        let ev = w.step(&mut t, 3600);
        assert!(
            ev.iter()
                .any(|e| matches!(e, Event::Started { identity, .. } if *identity == new)),
            "{ev:?}"
        );
        // plain exit
        w.kill(100);
        let ev = w.step(&mut t, 4000);
        assert!(ev.contains(&Event::Ended {
            identity: new,
            name: "alpha.exe".into(),
            reason: EndReason::ProcessExited
        }));
        assert_eq!(t.selection(), &Selection::Idle);
    }

    #[test]
    fn incomplete_snapshot_never_ends_sessions() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        w.kill(100);
        w.complete = false;
        let ev = w.step(&mut t, 2000);
        assert!(ev.contains(&Event::SnapshotIncomplete));
        assert!(
            ev.iter().all(|e| !matches!(e, Event::Ended { .. })),
            "{ev:?}"
        );
        assert_eq!(t.sessions().count(), 1);
        w.complete = true;
        let ev = w.step(&mut t, 2400);
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::Ended {
                reason: EndReason::ProcessExited,
                ..
            }
        )));
    }

    #[test]
    fn single_game_is_chosen_without_focus_and_two_games_are_ambiguous() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(sel_id(&t), Some(100));
        assert!(matches!(
            t.selection(),
            Selection::Active {
                via: Via::OnlyCandidate,
                ..
            }
        ));
        w.game(200, 20, "beta");
        for ms in [2000, 2800, 3600] {
            w.step(&mut t, ms);
        }
        // alpha was chosen and is still alive; nobody has the focus → held, not ambiguous
        assert_eq!(sel_id(&t), Some(100));
        // a fresh tracker that sees both at once and no focus has nothing to prefer
        let mut t2 = Tracker::new(TrackerConfig::default());
        for ms in [0, 800, 1600] {
            w.step(&mut t2, ms);
        }
        match t2.selection() {
            Selection::Ambiguous(v) => {
                assert_eq!(v.iter().map(|i| i.pid).collect::<Vec<_>>(), vec![100, 200])
            }
            other => panic!("expected ambiguity, got {other:?}"),
        }
    }

    #[test]
    fn focus_changes_use_hysteresis_and_the_desktop_never_replaces_a_game() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        w.game(200, 20, "beta");
        w.focus(Some(100));
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(sel_id(&t), Some(100));
        // quick Alt+Tab flicker to beta and back: no switch
        w.focus(Some(200));
        w.step(&mut t, 2000);
        assert_eq!(sel_id(&t), Some(100), "hysteresis");
        w.focus(Some(100));
        w.step(&mut t, 2400);
        w.focus(Some(200));
        w.step(&mut t, 2800);
        w.step(&mut t, 3600);
        assert_eq!(sel_id(&t), Some(100), "the flicker restarted the timer");
        // beta keeps the focus long enough
        let ev = w.step(&mut t, 4400);
        assert_eq!(sel_id(&t), Some(200));
        assert!(
            ev.iter()
                .any(|e| matches!(e, Event::SelectionChanged { .. }))
        );
        // focus goes to the desktop (no eligible game focused): the choice is held
        w.focus(None);
        w.step(&mut t, 5000);
        assert!(matches!(
            t.selection(),
            Selection::Active { via: Via::Held, .. }
        ));
        assert_eq!(sel_id(&t), Some(200));
        // the chosen game exits: the other one is NOT picked silently while the desktop has the focus (two eligible → ambiguous → here only one left)
        w.kill(200);
        w.step(&mut t, 5400);
        assert!(matches!(
            t.selection(),
            Selection::Active {
                via: Via::OnlyCandidate,
                ..
            }
        ));
        assert_eq!(sel_id(&t), Some(100));
    }

    #[test]
    fn pin_survives_focus_change_and_finds_the_game_after_a_restart() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        let a = w.game(100, 10, "alpha");
        w.game(200, 20, "beta");
        w.focus(Some(200));
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(sel_id(&t), Some(200));
        t.pin_session(a).expect("pin alpha");
        w.step(&mut t, 2000);
        assert!(
            matches!(t.selection(), Selection::Active { via: Via::Pinned, identity, .. } if identity.pid == 100),
            "{:?}",
            t.selection()
        );
        w.focus(Some(200));
        w.step(&mut t, 5000);
        assert_eq!(sel_id(&t), Some(100), "Alt+Tab must not move a pin");
        // alpha exits: unavailable, NOT silently beta
        w.kill(100);
        w.step(&mut t, 5400);
        assert!(
            matches!(t.selection(), Selection::PinnedUnavailable { .. }),
            "{:?}",
            t.selection()
        );
        // alpha restarts with a new PID: the pin finds it again once it is stable
        w.game(300, 77, "alpha");
        for ms in [6000, 6800, 7600] {
            w.step(&mut t, ms);
        }
        assert_eq!(sel_id(&t), Some(300));
        t.unpin();
        w.step(&mut t, 8000);
        assert_eq!(
            sel_id(&t),
            Some(300),
            "unpinning does not jump at once: the focus rule needs its hysteresis"
        );
        w.step(&mut t, 9600);
        assert_eq!(
            sel_id(&t),
            Some(200),
            "focus is on beta, so beta is chosen after the hysteresis"
        );
    }

    #[test]
    fn blocked_applications_cannot_be_pinned_or_selected() {
        let mut w = World::new();
        w.rules
            .add(Rule {
                label: "no beta".into(),
                policy: Policy::Block,
                matcher: Matcher {
                    exe_name: Some("beta.exe".into()),
                    ..Matcher::default()
                },
            })
            .expect("block");
        let mut t = Tracker::new(TrackerConfig::default());
        let b = w.game(200, 20, "beta");
        w.focus(Some(200));
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        // a blocked app is never auto-eligible; it may not even become a started session's pin
        assert_eq!(t.selection(), &Selection::Idle);
        assert_eq!(t.pin_session(b), Err(PinError::Blocked));
        t.pin_app("D:\\Games\\beta\\beta.exe");
        w.step(&mut t, 2000);
        assert!(
            matches!(t.selection(), Selection::PinnedUnavailable { .. }),
            "block beats a pin: {:?}",
            t.selection()
        );
    }

    #[test]
    fn rule_change_reclassifies_and_eventually_ends() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(sel_id(&t), Some(100));
        w.rules
            .add(Rule {
                label: "ignore alpha".into(),
                policy: Policy::Ignore,
                matcher: Matcher {
                    exe_path: Some("D:\\Games\\alpha\\alpha.exe".into()),
                    ..Matcher::default()
                },
            })
            .expect("ignore");
        let ev = w.step(&mut t, 2000);
        assert!(
            ev.iter().any(|e| matches!(
                e,
                Event::Reclassified {
                    auto_eligible: false,
                    ..
                }
            )),
            "{ev:?}"
        );
        assert_eq!(
            t.selection(),
            &Selection::Idle,
            "an ignored game is not chosen automatically"
        );
    }

    #[test]
    fn without_follow_foreground_the_focus_never_chooses() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig {
            follow_foreground: false,
            ..TrackerConfig::default()
        });
        w.game(100, 10, "alpha");
        w.game(200, 20, "beta");
        w.focus(Some(200));
        for ms in [0, 800, 1600, 4000] {
            w.step(&mut t, ms);
        }
        assert!(
            matches!(t.selection(), Selection::Ambiguous(_)),
            "two games, focus ignored → nothing is chosen: {:?}",
            t.selection()
        );
        w.kill(200);
        w.step(&mut t, 4400);
        assert_eq!(
            sel_id(&t),
            Some(100),
            "a single eligible game is still chosen"
        );
    }

    #[test]
    fn session_cap_is_enforced_and_reported() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig {
            max_sessions: 2,
            ..TrackerConfig::default()
        });
        for i in 0..4u32 {
            w.game(100 + i, 10 + i as u64, &format!("g{i}"));
        }
        let ev = w.step(&mut t, 0);
        assert!(ev.contains(&Event::SessionLimit));
        assert_eq!(t.sessions.len(), 2);
    }

    #[test]
    fn partial_identity_is_never_automatic_and_exe_change_is_reuse() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        // creation time unreadable (0): the process is known but not auto-eligible
        w.game(100, 0, "alpha");
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(t.sessions().count(), 1);
        assert_eq!(t.selection(), &Selection::Idle);
        // the PID now belongs to another executable: partial identity cannot see the creation time, but the image changed
        w.kill(100);
        w.game(100, 0, "omega");
        let ev = w.step(&mut t, 2000);
        assert!(
            ev.iter().any(|e| matches!(
                e,
                Event::Ended {
                    reason: EndReason::PidReused,
                    ..
                }
            )),
            "{ev:?}"
        );
    }

    fn child_of(w: &mut World, parent_pid: u32, pid: u32, created: u64, exe: &str, dir: &str) {
        let path = format!("D:\\Games\\{dir}\\{exe}");
        w.procs
            .push(ProcessInfo::new(pid, created, parent_pid, exe, Some(&path)));
        w.wins.push(WindowInfo::simple(
            1000 + pid as u64,
            pid,
            "Game",
            exe,
            Rect::new(100, 100, 900, 700),
            MON,
        ));
    }

    #[test]
    fn persistent_incomplete_snapshots_never_end_a_session() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(t.sessions().count(), 1);
        // the process vanishes from every snapshot, and every snapshot is incomplete: nothing is proven, nothing ends
        w.kill(100);
        w.complete = false;
        for ms in [2000, 3600, 5200, 9000] {
            let ev = w.step(&mut t, ms);
            assert!(
                !ev.iter().any(|e| matches!(e, Event::Ended { .. })),
                "{ev:?}"
            );
        }
        assert_eq!(t.sessions().count(), 1);
        // the first complete snapshot proves the exit
        w.complete = true;
        let ev = w.step(&mut t, 9500);
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::Ended {
                reason: EndReason::ProcessExited,
                ..
            }
        )));
    }

    #[test]
    fn a_transient_unreadable_creation_time_is_not_pid_reuse() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        // one snapshot in which OpenProcess/GetProcessTimes failed for this process
        w.kill(100);
        w.game(100, 0, "alpha");
        let ev = w.step(&mut t, 2000);
        assert!(
            !ev.iter().any(|e| matches!(e, Event::Ended { .. })),
            "{ev:?}"
        );
        w.kill(100);
        let id = w.game(100, 10, "alpha");
        let ev = w.step(&mut t, 2400);
        assert!(
            !ev.iter().any(|e| matches!(e, Event::Ended { .. })),
            "{ev:?}"
        );
        assert!(t.session(id).is_some_and(|s| s.auto_eligible));
        assert_eq!(sel_id(&t), Some(100));
    }

    #[test]
    fn a_minimized_game_keeps_its_session_and_the_selection() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(sel_id(&t), Some(100));
        // Windows reports this tiny off-screen rectangle for a minimized window
        let win = &mut w.wins[0];
        win.minimized = true;
        win.rect = Rect::new(-32000, -32000, -31840, -31972);
        for ms in [2000, 3000, 4000, 6000] {
            let ev = w.step(&mut t, ms);
            assert!(
                !ev.iter()
                    .any(|e| matches!(e, Event::Ended { .. } | Event::Reclassified { .. })),
                "{ev:?}"
            );
        }
        assert_eq!(sel_id(&t), Some(100));
        assert_eq!(t.sessions().count(), 1);
    }

    #[test]
    fn a_blocked_member_of_a_group_is_never_the_selected_identity() {
        let mut w = World::new();
        w.rules
            .add(Rule {
                label: "reporter".into(),
                policy: Policy::Block,
                matcher: Matcher {
                    exe_name: Some("reporter.exe".into()),
                    ..Matcher::default()
                },
            })
            .expect("rule");
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        child_of(&mut w, 100, 101, 11, "reporter.exe", "alpha");
        w.focus(Some(100));
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(sel_id(&t), Some(100));
        // the blocked reporter window takes the focus: the choice is held, and the reporter is never the identity
        w.focus(Some(101));
        for ms in [2000, 3000, 4000, 6000] {
            w.step(&mut t, ms);
            assert_eq!(sel_id(&t), Some(100), "at {ms} ms: {:?}", t.selection());
        }
    }

    #[test]
    fn block_on_a_group_root_blocks_its_child_processes_too() {
        let mut w = World::new();
        w.rules
            .add(Rule {
                label: "alpha".into(),
                policy: Policy::Block,
                matcher: Matcher {
                    exe_name: Some("alpha.exe".into()),
                    ..Matcher::default()
                },
            })
            .expect("rule");
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        child_of(&mut w, 100, 101, 11, "alpha_render.exe", "alpha");
        for ms in [0, 800, 1600, 3000] {
            w.step(&mut t, ms);
        }
        assert_eq!(t.selection(), &Selection::Idle);
        assert!(t.sessions().all(|s| !s.auto_eligible && !s.manual_eligible));
    }

    #[test]
    fn a_change_of_how_the_source_was_chosen_is_not_a_selection_event() {
        let mut w = World::new();
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        w.focus(Some(100));
        let mut changes = 0;
        for (i, ms) in [0u64, 800, 1600, 2400, 3200, 4000, 4800, 5600]
            .into_iter()
            .enumerate()
        {
            w.focus(if i % 2 == 0 { Some(100) } else { None });
            changes += w
                .step(&mut t, ms)
                .iter()
                .filter(|e| matches!(e, Event::SelectionChanged { .. }))
                .count();
        }
        assert_eq!(changes, 1, "only the first choice is an event");
    }

    #[test]
    fn a_manual_only_member_of_a_group_never_becomes_the_automatic_identity() {
        let mut w = World::new();
        w.rules
            .add(Rule {
                label: "extra".into(),
                policy: Policy::ManualOnly,
                matcher: Matcher {
                    exe_path: Some("D:\\Games\\alpha\\extra.exe".into()),
                    ..Matcher::default()
                },
            })
            .expect("rule");
        let mut t = Tracker::new(TrackerConfig::default());
        w.game(100, 10, "alpha");
        child_of(&mut w, 100, 101, 11, "extra.exe", "alpha");
        w.focus(Some(100));
        for ms in [0, 800, 1600] {
            w.step(&mut t, ms);
        }
        assert_eq!(sel_id(&t), Some(100));
        w.focus(Some(101));
        for ms in [2000, 3000, 4000] {
            w.step(&mut t, ms);
            assert_eq!(sel_id(&t), Some(100), "at {ms} ms: {:?}", t.selection());
        }
    }
}
