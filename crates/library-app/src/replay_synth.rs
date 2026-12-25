//! The controlled synthetic Instant Replay backend and the scenario tests of the section (Task 048, ADR 0076). TESTS ONLY: this module is compiled
//! only for tests, nothing of it reaches a build of the product.
//!
//! The backend drives the real buffer model of Task 046 (`replay_buffer::Buffer`: sessions, pins, limits, the Save Clip contract) with a manual clock, so
//! the states, the saving rules and the failure cases of the section are exercised without any capture, encoder or file. It is a model of the
//! pipeline's behaviour, not the pipeline: it proves the rules of the section, not the media quality (that is Task 047's measurement).

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use replay_buffer::{Buffer, BufferError, Limits, SaveId, SaveOutcome, SourceKey, SourceKind};

use crate::replay_model::{
    AUDIO_BYTES_PER_S_PER_TRACK, AudioSource, AudioState, LengthProblem, Refusal, ReplayBackend,
    ReplayState, ReplayStatus, SaveAccepted, SaveReport, SaveResult, Unavailable,
    VIDEO_BYTES_PER_S, buffer_limit_bytes, validate_history_s,
};

/// How long the simulated copy of a clip takes.
const SAVE_MS: u64 = 2000;
/// Simultaneous saves the synthetic buffer allows.
const MAX_SAVES: usize = 4;

#[derive(Debug)]
struct RunningSave {
    id: SaveId,
    remaining_ms: u64,
    requested_ms: u64,
    actual_ms: u64,
    complete: bool,
    name: String,
}

/// The synthetic backend. The public fields and methods are the test controls (they inject what the real world does to a pipeline).
#[derive(Debug)]
pub struct SyntheticBackend {
    buf: Buffer,
    history_s: u32,
    max_bytes_override: Option<u64>,
    source: Option<String>,
    source_alive: bool,
    source_token: u64,
    enabled: bool,
    stopping: bool,
    prepare_ms: u64,
    fault: Option<&'static str>,
    storage_full: bool,
    now_us: u64,
    carry_ms: u64,
    segment_open: bool,
    saves: Vec<RunningSave>,
    next_clip: u32,
    audio: Vec<AudioSource>,
    free_disk: Option<u64>,
    last_save: Option<SaveReport>,
    recent: Vec<crate::replay_model::SaveEntry>,
    /// Finished clips: the only files the library may show.
    pub library: Vec<String>,
    /// Files of saves in progress (never shown by the library; removed on cancel and failure).
    pub temp: Vec<String>,
    /// How many capture sessions were started (a language change or a window redraw must never add one).
    pub sessions_started: u32,
}

impl SyntheticBackend {
    pub fn new(history_s: u32) -> Self {
        Self::with_max_bytes(history_s, None)
    }

    /// `max_bytes` replaces the byte limit of the buffer (to reach the storage limit in a test).
    pub fn with_max_bytes(history_s: u32, max_bytes: Option<u64>) -> Self {
        let limits = Self::limits(history_s, max_bytes, 0);
        SyntheticBackend {
            buf: Buffer::new(limits).expect("valid limits"),
            history_s,
            max_bytes_override: max_bytes,
            source: None,
            source_alive: true,
            source_token: 0,
            enabled: false,
            stopping: false,
            prepare_ms: 0,
            fault: None,
            storage_full: false,
            now_us: 0,
            carry_ms: 0,
            segment_open: false,
            saves: Vec::new(),
            next_clip: 1,
            audio: Vec::new(),
            free_disk: None,
            last_save: None,
            recent: Vec::new(),
            library: Vec::new(),
            temp: Vec::new(),
            sessions_started: 0,
        }
    }

    fn limits(history_s: u32, max_bytes: Option<u64>, tracks: u32) -> Limits {
        Limits {
            history: u64::from(history_s) * 1_000_000,
            max_bytes: max_bytes.unwrap_or_else(|| buffer_limit_bytes(history_s, tracks)),
            max_segments: usize::try_from(history_s).unwrap_or(usize::MAX) + 128,
            max_saves: MAX_SAVES,
        }
    }

    fn tracks(&self) -> u32 {
        u32::try_from(
            self.audio
                .iter()
                .filter(|a| a.state != AudioState::Off)
                .count(),
        )
        .unwrap_or(u32::MAX)
    }

    fn bytes_per_s(&self) -> u64 {
        VIDEO_BYTES_PER_S + u64::from(self.tracks()) * AUDIO_BYTES_PER_S_PER_TRACK
    }

    // ---- test controls ------------------------------------------------------------------------------------------------------------------------

    /// The user chose a source (the backend never chooses one).
    pub fn choose_source(&mut self, label: &str) {
        self.source = Some(label.to_string());
        self.source_alive = true;
        self.source_token += 1;
    }

    pub fn set_audio(&mut self, sources: &[(&str, AudioState)]) {
        self.audio = sources
            .iter()
            .map(|(l, s)| AudioSource {
                label: (*l).to_string(),
                state: *s,
            })
            .collect();
    }

    pub fn set_free_disk(&mut self, free: Option<u64>) {
        self.free_disk = free;
    }

    /// The source disappears (window closed, device removed).
    pub fn lose_source(&mut self) {
        self.source_alive = false;
        self.close_segment();
    }

    /// The source is back. History of the lost source is never mixed with it: a new session starts (the old history becomes stale).
    pub fn restore_source(&mut self) {
        self.source_alive = true;
        if self.enabled && !self.stopping {
            self.begin_new_session();
        }
    }

    pub fn fill_storage(&mut self) {
        self.storage_full = true;
        self.close_segment();
    }

    pub fn inject_fault(&mut self, code: &'static str) {
        self.fault = Some(code);
        self.close_segment();
    }

    pub fn lose_audio(&mut self, label: &str) {
        for a in &mut self.audio {
            if a.label == label {
                a.state = AudioState::Lost;
            }
        }
    }

    /// Every running save is cancelled: no clip is published and the temporary file is removed.
    pub fn cancel_saves(&mut self) {
        self.end_saves(SaveResult::Cancelled, SaveOutcome::Cancelled);
    }

    /// Every running save fails (a copy error): no clip is published and the temporary file is removed.
    pub fn fail_saves(&mut self) {
        self.end_saves(SaveResult::Failed("copy-error"), SaveOutcome::Failed);
    }

    pub fn buffer_bytes(&self) -> u64 {
        self.buf.stats().bytes
    }

    pub fn buffer_segments(&self) -> usize {
        self.buf.stats().segments
    }

    pub fn buffer_verify(&self) -> Result<(), String> {
        self.buf.verify()
    }

    // ---- the simulation -----------------------------------------------------------------------------------------------------------------------

    fn begin_new_session(&mut self) {
        self.sessions_started += 1;
        let _ = self.buf.begin_session(SourceKey {
            kind: SourceKind::Synthetic,
            token: self.source_token,
        });
        self.now_us = 0;
        self.segment_open = false;
        self.storage_full = false;
    }

    fn close_segment(&mut self) {
        if self.segment_open {
            let _ = self.buf.seal(self.now_us);
            self.segment_open = false;
        }
    }

    fn capturing_allowed(&self) -> bool {
        self.enabled
            && !self.stopping
            && self.fault.is_none()
            && !self.storage_full
            && self.source_alive
    }

    fn derive_state(&self) -> ReplayState {
        if self.stopping {
            ReplayState::Stopping
        } else if !self.enabled {
            ReplayState::Disabled
        } else if self.fault.is_some() {
            ReplayState::Error
        } else if self.storage_full {
            ReplayState::StorageFull
        } else if !self.source_alive {
            ReplayState::SourceLost
        } else if !self.saves.is_empty() {
            ReplayState::SavingClip
        } else if self.prepare_ms > 0 {
            ReplayState::Preparing
        } else if self.buf.available_history() == 0 {
            ReplayState::Buffering
        } else {
            ReplayState::HistoryAvailable
        }
    }

    fn end_saves(&mut self, result: SaveResult, outcome: SaveOutcome) {
        let saves = std::mem::take(&mut self.saves);
        for s in saves {
            let _ = self.buf.release_save(s.id, outcome);
            self.temp.retain(|t| *t != format!("{}.part", s.name));
            let rep = SaveReport {
                requested_ms: s.requested_ms,
                actual_ms: 0,
                outcome: result,
            };
            self.last_save = Some(rep);
            self.record(s.id.0, rep);
        }
        self.finish_stop_if_ready();
    }

    /// One entry per finished save, bounded like the real backend's list.
    fn record(&mut self, id: u64, report: SaveReport) {
        if self.recent.len() == crate::replay_model::RECENT_SAVES_MAX {
            self.recent.remove(0);
        }
        self.recent
            .push(crate::replay_model::SaveEntry { id, report });
    }

    fn finish_stop_if_ready(&mut self) {
        if self.stopping && self.saves.is_empty() {
            self.close_segment();
            let _ = self.buf.end_session();
            self.enabled = false;
            self.stopping = false;
            self.now_us = 0;
            self.prepare_ms = 0;
            // a fault or a full buffer disk belongs to the session that ended
            self.fault = None;
            self.storage_full = false;
        }
    }

    fn step_second(&mut self) {
        // saves
        let mut done = Vec::new();
        for s in &mut self.saves {
            s.remaining_ms = s.remaining_ms.saturating_sub(1000);
            if s.remaining_ms == 0 {
                done.push(s.id);
            }
        }
        for id in done {
            if let Some(pos) = self.saves.iter().position(|s| s.id == id) {
                let s = self.saves.remove(pos);
                let _ = self.buf.release_save(s.id, SaveOutcome::Completed);
                // the file becomes visible to the library only now, complete
                self.temp.retain(|t| *t != format!("{}.part", s.name));
                self.library.push(s.name);
                let rep = SaveReport {
                    requested_ms: s.requested_ms,
                    actual_ms: s.actual_ms,
                    outcome: SaveResult::Completed {
                        complete: s.complete,
                    },
                };
                self.last_save = Some(rep);
                self.record(s.id.0, rep);
            }
        }
        // capture
        if self.capturing_allowed() {
            if self.prepare_ms > 0 {
                self.prepare_ms = self.prepare_ms.saturating_sub(1000);
            } else {
                self.capture_one_segment();
            }
        }
        self.finish_stop_if_ready();
    }

    fn capture_one_segment(&mut self) {
        let start = self.now_us;
        let end = start + 1_000_000;
        let bytes = self.bytes_per_s();
        let r = (|| -> Result<(), BufferError> {
            self.buf.open_segment(start)?;
            self.segment_open = true;
            self.buf.append(bytes, end)?;
            self.buf.seal(end)?;
            self.segment_open = false;
            Ok(())
        })();
        match r {
            Ok(()) => self.now_us = end,
            Err(BufferError::ResourceLimit(_)) => {
                // the buffer disk is full: capture stops explicitly, what is in the buffer stays
                self.storage_full = true;
                self.close_segment();
            }
            Err(_) => {
                self.fault = Some("buffer");
                self.close_segment();
            }
        }
    }
}

impl ReplayBackend for SyntheticBackend {
    fn status(&self) -> ReplayStatus {
        let state = self.derive_state();
        let unavailable = if self.fault.is_some() {
            self.fault.map(Unavailable::Fault)
        } else if self.enabled && self.storage_full {
            Some(Unavailable::StorageFull)
        } else if self.enabled && !self.source_alive {
            Some(Unavailable::SourceLost)
        } else if !self.enabled && self.source.is_none() {
            Some(Unavailable::NoSource)
        } else {
            None
        };
        ReplayStatus {
            state,
            source: self.source.clone(),
            available_ms: if self.enabled {
                self.buf.available_history() / 1000
            } else {
                0
            },
            configured_ms: u64::from(self.history_s) * 1000,
            buffer_bytes: self.buf.stats().bytes,
            buffer_limit_bytes: self.buf.limits().max_bytes,
            free_disk_bytes: self.free_disk,
            audio: self.audio.clone(),
            saves_running: u32::try_from(self.saves.len()).unwrap_or(u32::MAX),
            unavailable,
            last_save: self.last_save,
            recent_saves: self.recent.clone(),
        }
    }

    fn enable(&mut self) -> Result<(), Refusal> {
        if self.enabled {
            return Ok(());
        }
        if self.source.is_none() {
            return Err(Refusal::NoSource);
        }
        if !self.source_alive {
            return Err(Refusal::SourceUnavailable);
        }
        if self.fault.is_some() {
            return Err(Refusal::Error);
        }
        if validate_history_s(self.history_s, self.tracks(), self.free_disk).is_err() {
            return Err(Refusal::DiskTooSmall);
        }
        let limits = Self::limits(self.history_s, self.max_bytes_override, self.tracks());
        self.buf.set_limits(limits).map_err(|_| Refusal::Error)?;
        self.begin_new_session();
        self.enabled = true;
        self.stopping = false;
        self.prepare_ms = 1000;
        Ok(())
    }

    fn disable(&mut self) {
        if !self.enabled || self.stopping {
            return;
        }
        // an error or a stopped capture is switched off at once; a running save is finished first
        self.stopping = true;
        self.close_segment();
        self.finish_stop_if_ready();
    }

    fn save_last(&mut self, secs: u32, _accepted_at: Instant) -> Result<SaveAccepted, Refusal> {
        if !self.enabled {
            return Err(Refusal::NotEnabled);
        }
        if self.stopping {
            return Err(Refusal::Stopping);
        }
        if self.fault.is_some() {
            return Err(Refusal::Error);
        }
        let len_us = u64::from(secs) * 1_000_000;
        let available_ms = self.buf.available_history() / 1000;
        // T is the moment the command is accepted (the end of the newest material of this clock)
        let id = match self.buf.request_save(self.now_us, len_us) {
            Ok(id) => id,
            Err(BufferError::ResourceLimit(_)) => return Err(Refusal::TooManySaves),
            Err(BufferError::InvalidLength) => return Err(Refusal::InvalidLength),
            Err(BufferError::NoSession) => return Err(Refusal::NotEnabled),
            Err(_) => return Err(Refusal::Error),
        };
        let ticket = match self.buf.resolve_save(id, true) {
            Ok(t) => t,
            Err(BufferError::NothingToSave) => {
                let _ = self.buf.release_save(id, SaveOutcome::Failed);
                return Err(Refusal::NoHistory);
            }
            Err(_) => {
                let _ = self.buf.release_save(id, SaveOutcome::Failed);
                return Err(Refusal::Error);
            }
        };
        let name = format!("clip-{:03}.mp4", self.next_clip);
        self.next_clip += 1;
        self.temp.push(format!("{name}.part"));
        self.saves.push(RunningSave {
            id,
            remaining_ms: SAVE_MS,
            requested_ms: u64::from(secs) * 1000,
            actual_ms: ticket.actual_len / 1000,
            complete: ticket.complete,
            name,
        });
        Ok(SaveAccepted {
            requested_ms: u64::from(secs) * 1000,
            available_ms,
        })
    }

    fn set_history_s(&mut self, secs: u32) -> Result<(), LengthProblem> {
        validate_history_s(secs, self.tracks(), self.free_disk)?;
        self.history_s = secs;
        let limits = Self::limits(secs, self.max_bytes_override, self.tracks());
        self.buf
            .set_limits(limits)
            .map_err(|_| LengthProblem::TooLong)?;
        Ok(())
    }

    fn tick(&mut self, elapsed: Duration) {
        let mut ms = self
            .carry_ms
            .saturating_add(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
        while ms >= 1000 {
            self.step_second();
            ms -= 1000;
        }
        self.carry_ms = ms;
    }
}

/// The controller owns its backend; a test keeps a second handle to inject what the real world does to the pipeline.
#[derive(Debug, Clone)]
pub struct SharedBackend(pub Rc<RefCell<SyntheticBackend>>);

impl ReplayBackend for SharedBackend {
    fn status(&self) -> ReplayStatus {
        self.0.borrow().status()
    }
    fn enable(&mut self) -> Result<(), Refusal> {
        self.0.borrow_mut().enable()
    }
    fn disable(&mut self) {
        self.0.borrow_mut().disable();
    }
    fn save_last(&mut self, secs: u32, accepted_at: Instant) -> Result<SaveAccepted, Refusal> {
        self.0.borrow_mut().save_last(secs, accepted_at)
    }
    fn set_history_s(&mut self, secs: u32) -> Result<(), LengthProblem> {
        self.0.borrow_mut().set_history_s(secs)
    }
    fn tick(&mut self, elapsed: Duration) {
        self.0.borrow_mut().tick(elapsed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::time::Instant;

    use crate::replay_model::{
        DEFAULT_SAVE_S, FREE_RESERVE_BYTES, LENGTH_CHOICES_S, MAX_HISTORY_S, MIN_HISTORY_S,
        NotReleasedBackend, Origin, Outcome, ReplayCommand, ReplayController, ReplaySettings,
        history_choices, save_choices,
    };

    const SEC: Duration = Duration::from_secs(1);

    struct Rig {
        ctl: ReplayController,
        h: Rc<RefCell<SyntheticBackend>>,
        now: Instant,
    }

    impl Rig {
        fn new(history_s: u32) -> Rig {
            Rig::with(SyntheticBackend::new(history_s), history_s)
        }

        fn with(b: SyntheticBackend, history_s: u32) -> Rig {
            let h = Rc::new(RefCell::new(b));
            let settings = ReplaySettings {
                history_s,
                save_s: history_s.min(DEFAULT_SAVE_S),
            };
            Rig {
                ctl: ReplayController::new(Box::new(SharedBackend(h.clone())), settings),
                h,
                now: Instant::now(),
            }
        }

        fn wait(&mut self, secs: u32) {
            for _ in 0..secs {
                self.ctl.tick(SEC);
                self.now += SEC;
            }
        }

        fn cmd(&mut self, c: ReplayCommand, o: Origin) -> Outcome {
            self.ctl.command(c, o, self.now)
        }

        fn state(&self) -> ReplayState {
            self.ctl.status().state
        }

        /// A source is chosen by the user and Instant Replay is switched on with the button.
        fn on(&mut self) {
            self.h.borrow_mut().choose_source("Test window");
            assert_eq!(
                self.cmd(ReplayCommand::Enable, Origin::Button),
                Outcome::Enabled
            );
        }

        fn clips(&self) -> Vec<String> {
            self.h.borrow().library.clone()
        }
    }

    #[test]
    fn production_backend_is_unavailable_and_refuses_everything_with_the_reason() {
        let mut c = ReplayController::new(
            Box::new(NotReleasedBackend::new(300)),
            ReplaySettings::default(),
        );
        let st = c.status();
        assert_eq!(st.state, ReplayState::Disabled);
        assert_eq!(st.unavailable, Some(Unavailable::NotReleased));
        assert_eq!(st.available_ms, 0);
        let now = Instant::now();
        for origin in [Origin::Button, Origin::Hotkey] {
            for cmd in [
                ReplayCommand::Enable,
                ReplayCommand::Toggle,
                ReplayCommand::SaveLast(60),
            ] {
                assert_eq!(
                    c.command(cmd, origin, now + Duration::from_secs(10)),
                    Outcome::Refused(Refusal::NotReleased),
                    "{cmd:?} {origin:?}"
                );
            }
        }
        assert_eq!(
            c.command(ReplayCommand::Disable, Origin::Button, now),
            Outcome::Ignored("ignored-already-off")
        );
        assert!(!std::hint::black_box(
            crate::replay_model::INSTANT_REPLAY_RELEASED
        ));
    }

    #[test]
    fn every_state_is_reachable_and_reported() {
        let mut seen = HashSet::new();
        let mut r = Rig::new(60);
        seen.insert(r.state());
        // switching on without a chosen source is refused: nothing is chosen automatically
        assert_eq!(
            r.cmd(ReplayCommand::Enable, Origin::Hotkey),
            Outcome::Refused(Refusal::NoSource)
        );
        assert_eq!(r.state(), ReplayState::Disabled);
        r.on();
        seen.insert(r.state()); // preparing
        r.wait(1);
        seen.insert(r.state()); // buffering: capturing, no history yet
        r.wait(1);
        seen.insert(r.state()); // history available
        assert!(matches!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::SaveAccepted { shorter: true, .. }
        ));
        seen.insert(r.state()); // saving clip
        r.wait(2);
        assert_eq!(r.state(), ReplayState::HistoryAvailable);
        r.h.borrow_mut().lose_source();
        seen.insert(r.state()); // source lost
        r.cmd(ReplayCommand::Disable, Origin::Button);
        assert_eq!(r.state(), ReplayState::Disabled);
        r.h.borrow_mut().restore_source();
        r.on_again();
        r.wait(3);
        r.h.borrow_mut().fill_storage();
        seen.insert(r.state()); // storage full
        r.cmd(ReplayCommand::Disable, Origin::Button);
        r.on_again();
        r.h.borrow_mut().inject_fault("encoder");
        seen.insert(r.state()); // error
        r.cmd(ReplayCommand::Toggle, Origin::Hotkey);
        assert_eq!(r.state(), ReplayState::Disabled);
        r.now += Duration::from_secs(2);
        r.on_again();
        r.wait(3);
        r.cmd(ReplayCommand::SaveLast(15), Origin::Button);
        r.cmd(ReplayCommand::Disable, Origin::Button);
        seen.insert(r.state()); // stopping (a running save is finished first)
        r.wait(3);
        assert_eq!(r.state(), ReplayState::Disabled);
        for s in ReplayState::ALL {
            assert!(seen.contains(&s), "state not reached: {}", s.key());
        }
    }

    impl Rig {
        fn on_again(&mut self) {
            assert_eq!(
                self.cmd(ReplayCommand::Enable, Origin::Button),
                Outcome::Enabled
            );
        }
    }

    #[test]
    fn save_five_minutes_is_exact_nothing_after_the_command_and_capture_continues() {
        let mut r = Rig::new(300);
        r.on();
        r.wait(1 + 305);
        let before = r.ctl.status();
        assert!(before.available_ms >= 300_000, "{}", before.available_ms);
        let o = r.cmd(ReplayCommand::SaveLast(300), Origin::Button);
        assert_eq!(
            o,
            Outcome::SaveAccepted {
                requested_ms: 300_000,
                shorter: false
            }
        );
        assert_eq!(r.state(), ReplayState::SavingClip);
        r.wait(2);
        assert_eq!(r.clips(), vec!["clip-001.mp4".to_string()]);
        let st = r.ctl.status();
        let rep = st.last_save.expect("a result");
        assert_eq!(rep.requested_ms, 300_000);
        assert_eq!(rep.actual_ms, 300_000, "exactly the requested length");
        assert_eq!(rep.outcome, SaveResult::Completed { complete: true });
        // saving did not stop capture: the buffer keeps growing / rotating and the state is back
        assert_eq!(st.state, ReplayState::HistoryAvailable);
        assert!(st.buffer_bytes > 0);
        r.h.borrow().buffer_verify().expect("buffer invariants");
        assert!(r.h.borrow().temp.is_empty());
    }

    #[test]
    fn a_short_buffer_gives_an_explicitly_shorter_clip_never_a_full_length_claim() {
        let mut r = Rig::new(300);
        r.on();
        r.wait(1 + 40);
        let o = r.cmd(ReplayCommand::SaveLast(300), Origin::Button);
        assert!(
            matches!(
                o,
                Outcome::SaveAccepted {
                    requested_ms: 300_000,
                    shorter: true
                }
            ),
            "{o:?}"
        );
        r.wait(2);
        let rep = r.ctl.status().last_save.expect("a result");
        assert_eq!(rep.requested_ms, 300_000);
        assert_eq!(
            rep.actual_ms, 40_000,
            "only what the buffer held at the command"
        );
        assert_eq!(rep.outcome, SaveResult::Completed { complete: false });
        assert_eq!(r.clips().len(), 1);
    }

    #[test]
    fn no_material_means_no_clip() {
        let mut r = Rig::new(60);
        // off
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Hotkey),
            Outcome::Refused(Refusal::NotEnabled)
        );
        r.on();
        // preparing, then buffering without any history
        r.now += SEC;
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::Refused(Refusal::Preparing)
        );
        r.wait(1);
        assert_eq!(r.state(), ReplayState::Buffering);
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::Refused(Refusal::NoHistory)
        );
        assert!(r.clips().is_empty());
        assert!(r.h.borrow().temp.is_empty());
        // an invalid length is refused before anything is looked at
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(0), Origin::Button),
            Outcome::Refused(Refusal::InvalidLength)
        );
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(61), Origin::Button),
            Outcome::Refused(Refusal::ExceedsHistory)
        );
    }

    #[test]
    fn overlapping_saves_are_independent_and_the_limit_is_explicit() {
        let mut r = Rig::new(60);
        r.on();
        r.wait(31);
        for _ in 0..MAX_SAVES {
            assert!(matches!(
                r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
                Outcome::SaveAccepted { .. }
            ));
        }
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::Refused(Refusal::TooManySaves)
        );
        assert_eq!(r.ctl.status().saves_running, 4);
        r.wait(2);
        let mut clips = r.clips();
        clips.sort();
        clips.dedup();
        assert_eq!(clips.len(), 4, "four distinct finished clips");
        assert!(r.h.borrow().temp.is_empty());
        r.h.borrow().buffer_verify().expect("buffer invariants");
    }

    #[test]
    fn a_burst_of_one_hotkey_press_is_one_command_and_a_button_is_never_delayed() {
        let mut r = Rig::new(60);
        r.h.borrow_mut().choose_source("Test window");
        assert_eq!(
            r.cmd(ReplayCommand::Toggle, Origin::Hotkey),
            Outcome::Enabled
        );
        // key repeat / contact bounce
        r.now += Duration::from_millis(100);
        assert_eq!(
            r.cmd(ReplayCommand::Toggle, Origin::Hotkey),
            Outcome::Ignored("ignored-burst")
        );
        assert_ne!(r.state(), ReplayState::Disabled);
        // the button is not subject to the guard
        assert_eq!(
            r.cmd(ReplayCommand::Toggle, Origin::Button),
            Outcome::Disabling
        );
        assert_eq!(r.state(), ReplayState::Disabled);
        // after the interval a hotkey is accepted again
        r.now += Duration::from_millis(600);
        assert_eq!(
            r.cmd(ReplayCommand::Toggle, Origin::Hotkey),
            Outcome::Enabled
        );
        // save has its own guard: a press of Toggle does not delay Save
        r.wait(31);
        r.now += SEC;
        assert!(matches!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Hotkey),
            Outcome::SaveAccepted { .. }
        ));
        r.now += Duration::from_millis(50);
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Hotkey),
            Outcome::Ignored("ignored-burst")
        );
        assert_eq!(
            r.ctl.status().saves_running,
            1,
            "the repeat did not start a second save"
        );
    }

    fn scenario(origin: Origin) -> Vec<&'static str> {
        fn k(r: &mut Rig, c: ReplayCommand, o: Origin) -> &'static str {
            r.now += Duration::from_secs(2);
            r.cmd(c, o).key()
        }
        let mut r = Rig::new(60);
        let mut out = vec![
            k(&mut r, ReplayCommand::SaveLast(15), origin),
            k(&mut r, ReplayCommand::Enable, origin),
        ];
        r.h.borrow_mut().choose_source("Test window");
        out.push(k(&mut r, ReplayCommand::Toggle, origin));
        out.push(k(&mut r, ReplayCommand::SaveLast(15), origin));
        r.wait(2);
        out.push(k(&mut r, ReplayCommand::SaveLast(15), origin));
        r.wait(1);
        out.push(k(&mut r, ReplayCommand::SaveLast(120), origin));
        out.push(k(&mut r, ReplayCommand::Enable, origin));
        r.h.borrow_mut().lose_source();
        out.push(k(&mut r, ReplayCommand::SaveLast(15), origin));
        out.push(k(&mut r, ReplayCommand::Toggle, origin));
        out.push(k(&mut r, ReplayCommand::Enable, origin));
        out
    }

    #[test]
    fn the_button_and_the_hotkey_give_the_same_answer_to_the_same_command() {
        let b = scenario(Origin::Button);
        let h = scenario(Origin::Hotkey);
        assert_eq!(b, h);
        // the scenario really covers acceptances and several refusals
        assert!(b.contains(&"enabled") && b.contains(&"disabling"));
        assert!(b.contains(&"refused-not-enabled") && b.contains(&"refused-no-source"));
        assert!(b.contains(&"refused-exceeds-history") && b.contains(&"ignored-already-on"));
        assert!(b.contains(&"save-accepted-shorter") && b.contains(&"refused-preparing"));
        assert!(b.contains(&"ignored-transition"));
    }

    #[test]
    fn a_lost_source_keeps_its_history_and_a_new_source_never_mixes_into_it() {
        let mut r = Rig::new(60);
        r.on();
        r.wait(1 + 20);
        r.h.borrow_mut().lose_source();
        let st = r.ctl.status();
        assert_eq!(st.state, ReplayState::SourceLost);
        assert_eq!(st.unavailable, Some(Unavailable::SourceLost));
        assert!(
            st.available_ms >= 19_000,
            "history before the loss stays: {}",
            st.available_ms
        );
        // time passes; nothing is captured and nothing is invented
        r.wait(10);
        assert_eq!(r.ctl.status().available_ms, st.available_ms);
        // a clip of what exists is possible and complete as far as material goes
        assert!(matches!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::SaveAccepted { shorter: false, .. }
        ));
        r.wait(2);
        assert_eq!(r.clips().len(), 1);
        // the source returns: a NEW session; the old history is not part of anything new
        r.h.borrow_mut().restore_source();
        assert_eq!(r.state(), ReplayState::Buffering);
        assert_eq!(r.ctl.status().available_ms, 0);
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::Refused(Refusal::NoHistory)
        );
        // while the source is gone Instant Replay cannot be switched on
        r.cmd(ReplayCommand::Disable, Origin::Button);
        r.h.borrow_mut().lose_source();
        assert_eq!(
            r.cmd(ReplayCommand::Enable, Origin::Button),
            Outcome::Refused(Refusal::SourceUnavailable)
        );
        r.h.borrow().buffer_verify().expect("buffer invariants");
    }

    #[test]
    fn a_full_buffer_stops_capture_explicitly_and_the_saved_clip_is_not_touched() {
        // history 15 s, room for three seconds of video only
        let b = SyntheticBackend::with_max_bytes(15, Some(3 * VIDEO_BYTES_PER_S));
        let mut r = Rig::with(b, 15);
        r.on();
        r.wait(1 + 3);
        assert!(matches!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::SaveAccepted { .. }
        ));
        // the running save keeps its segments: there is no room for the next second
        r.wait(1);
        let st = r.ctl.status();
        assert_eq!(st.state, ReplayState::StorageFull);
        assert_eq!(st.unavailable, Some(Unavailable::StorageFull));
        r.wait(1);
        assert_eq!(
            r.clips(),
            vec!["clip-001.mp4".to_string()],
            "the clip was finished"
        );
        assert_eq!(r.state(), ReplayState::StorageFull);
        // switching off and on again starts clean; the clip stays
        assert_eq!(
            r.cmd(ReplayCommand::Disable, Origin::Button),
            Outcome::Disabling
        );
        assert_eq!(r.state(), ReplayState::Disabled);
        assert_eq!(r.h.borrow().buffer_bytes(), 0);
        r.on_again();
        r.wait(3);
        assert_eq!(r.state(), ReplayState::HistoryAvailable);
        assert_eq!(r.clips().len(), 1);
    }

    #[test]
    fn switching_off_while_saving_finishes_the_clip_first_and_leaves_no_buffer() {
        let mut r = Rig::new(60);
        r.on();
        r.wait(31);
        assert!(matches!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::SaveAccepted { .. }
        ));
        assert_eq!(
            r.cmd(ReplayCommand::Disable, Origin::Button),
            Outcome::Disabling
        );
        assert_eq!(r.state(), ReplayState::Stopping);
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::Refused(Refusal::Stopping)
        );
        assert_eq!(
            r.cmd(ReplayCommand::Toggle, Origin::Button),
            Outcome::Ignored("ignored-transition")
        );
        r.wait(2);
        assert_eq!(r.state(), ReplayState::Disabled);
        assert_eq!(r.clips().len(), 1, "the requested clip was finished");
        assert_eq!(
            r.h.borrow().buffer_bytes(),
            0,
            "no history stays after switching off"
        );
        assert_eq!(r.h.borrow().buffer_segments(), 0);
    }

    #[test]
    fn a_cancelled_or_failed_save_publishes_nothing_and_leaves_no_temporary_file() {
        let mut r = Rig::new(60);
        r.on();
        r.wait(31);
        r.cmd(ReplayCommand::SaveLast(15), Origin::Button);
        assert_eq!(
            r.h.borrow().temp.len(),
            1,
            "an unfinished file exists only as a temporary one"
        );
        assert!(
            r.clips().is_empty(),
            "the library sees nothing before the clip is finished"
        );
        r.h.borrow_mut().cancel_saves();
        assert!(r.h.borrow().temp.is_empty() && r.clips().is_empty());
        assert_eq!(
            r.ctl.status().last_save.map(|s| s.outcome),
            Some(SaveResult::Cancelled)
        );
        r.cmd(ReplayCommand::SaveLast(15), Origin::Button);
        r.h.borrow_mut().fail_saves();
        assert!(r.h.borrow().temp.is_empty() && r.clips().is_empty());
        assert_eq!(
            r.ctl.status().last_save.map(|s| s.outcome),
            Some(SaveResult::Failed("copy-error"))
        );
        // the pins were released: a new save works and finishes
        r.cmd(ReplayCommand::SaveLast(15), Origin::Button);
        r.wait(2);
        assert_eq!(r.clips().len(), 1);
        r.h.borrow().buffer_verify().expect("buffer invariants");
    }

    #[test]
    fn a_fault_stops_everything_but_switching_off() {
        let mut r = Rig::new(60);
        r.on();
        r.wait(10);
        r.h.borrow_mut().inject_fault("encoder");
        let st = r.ctl.status();
        assert_eq!(st.state, ReplayState::Error);
        assert_eq!(st.unavailable, Some(Unavailable::Fault("encoder")));
        assert_eq!(
            r.cmd(ReplayCommand::SaveLast(15), Origin::Button),
            Outcome::Refused(Refusal::Error)
        );
        assert_eq!(
            r.cmd(ReplayCommand::Toggle, Origin::Button),
            Outcome::Disabling
        );
        assert_eq!(r.state(), ReplayState::Disabled);
        r.on_again();
        assert_eq!(r.state(), ReplayState::Preparing, "a fresh start");
    }

    #[test]
    fn audio_sources_are_separate_and_a_lost_one_does_not_change_the_others() {
        let mut r = Rig::new(60);
        r.h.borrow_mut().set_audio(&[
            ("Game", AudioState::Active),
            ("Messenger", AudioState::Active),
            ("Microphone", AudioState::Off),
        ]);
        r.on();
        r.wait(10);
        r.h.borrow_mut().lose_audio("Messenger");
        let st = r.ctl.status();
        let states: Vec<_> = st
            .audio
            .iter()
            .map(|a| (a.label.as_str(), a.state))
            .collect();
        assert_eq!(
            states,
            vec![
                ("Game", AudioState::Active),
                ("Messenger", AudioState::Lost),
                ("Microphone", AudioState::Off)
            ]
        );
        assert_eq!(st.state, ReplayState::HistoryAvailable, "capture continues");
        // two tracks count toward the size, the switched-off one does not
        assert_eq!(
            st.buffer_limit_bytes,
            buffer_limit_bytes(60, 2),
            "limit follows the active tracks"
        );
    }

    #[test]
    fn lengths_follow_the_real_limits_and_the_save_length_follows_the_history() {
        let mut r = Rig::new(300);
        assert_eq!(
            r.ctl.set_history_s(MIN_HISTORY_S - 1),
            Err(LengthProblem::TooShort)
        );
        assert_eq!(
            r.ctl.set_history_s(MAX_HISTORY_S + 1),
            Err(LengthProblem::TooLong)
        );
        // a custom value inside the bounds is accepted
        assert_eq!(
            r.ctl.set_history_s(90),
            Ok(true),
            "save length 90 s < 300 s was lowered to 90"
        );
        assert_eq!(
            r.ctl.settings(),
            ReplaySettings {
                history_s: 90,
                save_s: 90
            }
        );
        assert_eq!(r.ctl.set_save_s(120), Err(LengthProblem::ExceedsHistory));
        assert_eq!(r.ctl.set_save_s(45), Ok(()));
        assert_eq!(r.ctl.set_history_s(600), Ok(false));
        // the disk: a history that does not fit is refused with the numbers
        r.h.borrow_mut()
            .set_free_disk(Some(FREE_RESERVE_BYTES + 400 * 1024 * 1024));
        let e = r.ctl.set_history_s(300).expect_err("does not fit");
        assert!(matches!(e, LengthProblem::DiskTooSmall { .. }), "{e:?}");
        assert_eq!(
            r.ctl.settings().history_s,
            600,
            "a refused change changes nothing"
        );
        // the list marks what is not offered now
        let free = Some(FREE_RESERVE_BYTES + 400 * 1024 * 1024);
        let offered: Vec<u32> = history_choices(0, free)
            .into_iter()
            .filter_map(|(s, ok)| ok.then_some(s))
            .collect();
        assert_eq!(
            offered,
            vec![15, 30],
            "only what fits the free space: {offered:?}"
        );
        let all: Vec<u32> = history_choices(0, None)
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(all, LENGTH_CHOICES_S.to_vec());
        assert!(history_choices(0, None).iter().all(|(_, ok)| *ok));
        let save_ok: Vec<u32> = save_choices(300)
            .into_iter()
            .filter_map(|(s, ok)| ok.then_some(s))
            .collect();
        assert_eq!(save_ok, vec![15, 30, 60, 120, 180, 300]);
        // the model's own history limits are the ones the product uses
        assert_eq!(u64::from(MIN_HISTORY_S) * 1_000_000, Limits::MIN_HISTORY);
        assert!(u64::from(MAX_HISTORY_S) * 1_000_000 <= Limits::MAX_HISTORY);
    }

    #[test]
    fn the_event_log_has_commands_states_and_lengths_but_no_source_names() {
        let mut r = Rig::new(60);
        r.h.borrow_mut().choose_source("SECRET-WINDOW-TITLE");
        r.cmd(ReplayCommand::Enable, Origin::Hotkey);
        r.wait(31);
        r.cmd(ReplayCommand::SaveLast(15), Origin::Hotkey);
        r.wait(2);
        let log = r.ctl.take_log();
        assert!(log.iter().any(|(k, f)| k == "replay-command"
            && f.contains("\"cmd\":\"save\"")
            && f.contains("\"secs\":15")));
        assert!(log.iter().any(|(k, _)| k == "replay-state"));
        for (k, f) in &log {
            assert!(!f.contains("SECRET") && !k.contains("SECRET"), "{k} {f}");
            assert!(
                !f.contains(".mp4") && !f.contains('\\'),
                "no file names or paths: {f}"
            );
        }
        assert!(r.ctl.take_log().is_empty(), "the log is taken once");
    }
    /// The library indexes files by name. A clip in progress carries a name it never indexes; a finished one is a candidate. The first segment
    /// file of a fragmented MP4 session (`init.mp4`, ADR 0075) WOULD be a candidate: the buffer folder must therefore stay outside every library
    /// root (a requirement for the production backend, L-324).
    #[test]
    fn unfinished_files_carry_names_the_library_never_indexes() {
        use library::paths::is_supported_name;
        use library::watch::is_own_temporary;
        let candidate = |n: &str| is_supported_name(n) && !is_own_temporary(n);
        let mut r = Rig::new(60);
        r.on();
        r.wait(31);
        r.cmd(ReplayCommand::SaveLast(15), Origin::Button);
        let temp = r.h.borrow().temp.clone();
        assert_eq!(temp.len(), 1);
        for t in &temp {
            assert!(!candidate(t), "an unfinished clip must not be indexed: {t}");
        }
        r.wait(2);
        assert!(r.h.borrow().temp.is_empty());
        for c in r.clips() {
            assert!(candidate(&c), "a finished clip is a library candidate: {c}");
        }
        assert!(
            candidate("init.mp4"),
            "the init segment of a buffer is a media name: keep the buffer out of the library roots"
        );
        assert!(!candidate("seg_00001.m4s"));
    }
}
