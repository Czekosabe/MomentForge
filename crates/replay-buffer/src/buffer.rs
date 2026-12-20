//! The buffer: segments of the current session, saves, limits and rotation. See the crate documentation for the contract.

use crate::model::{
    BufferError, Limits, SaveId, SegmentNo, SegmentState, SessionId, SourceKey, Us,
};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
struct Seg {
    session: SessionId,
    no: SegmentNo,
    start: Us,
    end: Us,
    bytes: u64,
    state: SegmentState,
    pins: u32,
}

#[derive(Debug, Clone)]
struct Session {
    id: SessionId,
    source: SourceKey,
    next_no: u64,
    open: Option<SegmentNo>,
    /// The end of the newest material of the session (the open segment counts up to what was appended so far).
    newest_end: Us,
}

#[derive(Debug, Clone)]
enum SaveState {
    /// Accepted, the tail up to `T` has not been resolved yet: the range `[T - X, ..)` of the session is protected by the horizon.
    Pending,
    /// Resolved: the slices are pinned.
    Resolved(Vec<SegmentNo>),
}

#[derive(Debug, Clone)]
struct Save {
    session: SessionId,
    t: Us,
    x: Us,
    state: SaveState,
}

/// A segment (or part of one) that a clip needs, in timeline order. `from`/`to` are exact times of the clip range inside the segment: a `from` later than the
/// segment's start means the head must be trimmed by the media pipeline (Task 047).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice {
    pub no: SegmentNo,
    pub from: Us,
    pub to: Us,
    pub bytes: u64,
    /// True only when the segment is `Sealed`: its file is complete and may be READ for an export. A logically available segment (`usable`) may still be
    /// `Open` (its newest part is being written); the history of the buffer counts it, an export must wait for it (Task 049).
    pub sealed: bool,
}

/// The answer of `resolve_save`: what the clip will contain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveTicket {
    pub id: SaveId,
    pub session: SessionId,
    /// The requested range `[T - X, T)` (start saturates at 0).
    pub requested: (Us, Us),
    /// What is really available (the contiguous run nearest `T`, clipped to the request).
    pub actual: (Us, Us),
    pub requested_len: Us,
    pub actual_len: Us,
    /// True only when the clip has exactly the requested length.
    pub complete: bool,
    /// Missing at the head (history not there yet, rotated out, or a gap) and at the tail (the data up to `T` did not arrive).
    pub head_shortfall: Us,
    pub tail_shortfall: Us,
    /// The part of `head_shortfall` that lies before the session began (the history was never there, nothing was lost or rotated out).
    pub before_session: Us,
    pub slices: Vec<Slice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
    Completed,
    Cancelled,
    Failed,
}

/// A segment the caller must delete from the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evicted {
    pub session: SessionId,
    pub no: SegmentNo,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BufferStats {
    pub bytes: u64,
    pub segments: usize,
    pub pinned_segments: usize,
    pub active_saves: usize,
    pub evicted: u64,
    /// Evictions made only to respect a byte or segment limit although the history window still needed them (the history became shorter than configured).
    pub history_shortened: u64,
    /// Limit evictions that left an OLDER segment of the same session in place (a pinned one), i.e. a hole in the history: the clip is then only the run after
    /// the hole.
    pub history_split: u64,
    pub rejected: u64,
    pub saves_resolved: u64,
    pub saves_released: u64,
}

#[derive(Debug)]
pub struct Buffer {
    limits: Limits,
    session: Option<Session>,
    next_session: u64,
    segs: BTreeMap<(SessionId, SegmentNo), Seg>,
    saves: HashMap<SaveId, Save>,
    next_save: u64,
    bytes: u64,
    stats: BufferStats,
    /// Segments evicted by an operation that was then refused: the model has forgotten them, so the caller must still be told. Handed out by the next
    /// operation that returns evictions, or by `take_evicted`.
    deferred: Vec<Evicted>,
}

impl SaveTicket {
    /// True when every segment of the clip is sealed, i.e. the files may be read now. Logical availability of the history (`Buffer::available_history`)
    /// is a different question and includes the segment that is still being written.
    #[must_use]
    pub fn ready(&self) -> bool {
        !self.slices.is_empty() && self.slices.iter().all(|s| s.sealed)
    }
}

impl Buffer {
    pub fn new(limits: Limits) -> Result<Self, BufferError> {
        limits.validate()?;
        Ok(Self {
            limits,
            session: None,
            next_session: 1,
            segs: BTreeMap::new(),
            saves: HashMap::new(),
            next_save: 1,
            bytes: 0,
            stats: BufferStats::default(),
            deferred: Vec::new(),
        })
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn session(&self) -> Option<SessionId> {
        self.session.as_ref().map(|s| s.id)
    }

    pub fn source(&self) -> Option<&SourceKey> {
        self.session.as_ref().map(|s| &s.source)
    }

    pub fn stats(&self) -> BufferStats {
        let mut s = self.stats;
        s.bytes = self.bytes;
        s.segments = self.segs.len();
        s.pinned_segments = self.segs.values().filter(|g| g.pins > 0).count();
        s.active_saves = self.saves.len();
        s
    }

    /// True when the bytes held exceed the limit because pins keep segments that a lowered limit would otherwise evict.
    pub fn over_budget(&self) -> bool {
        self.bytes > self.limits.max_bytes || self.segs.len() > self.limits.max_segments
    }

    /// Starts a session for a source. A previous session is closed (its open segment is sealed at what was written) and its segments become STALE: never part of
    /// a clip, evicted first; the unpinned ones are returned at once for deletion. A change of source therefore never mixes history.
    pub fn begin_session(&mut self, source: SourceKey) -> (SessionId, Vec<Evicted>) {
        if let Some(old) = self.session.take()
            && let Some(no) = old.open
            && let Some(g) = self.segs.get_mut(&(old.id, no))
        {
            g.state = SegmentState::Sealed;
        }
        let id = SessionId(self.next_session);
        self.next_session += 1;
        self.session = Some(Session {
            id,
            source,
            next_no: 1,
            open: None,
            newest_end: 0,
        });
        let ev = self.rotate();
        (id, ev)
    }

    /// Ends the current session without starting another (capture stopped): the same effect on the old segments as a source change.
    pub fn end_session(&mut self) -> Vec<Evicted> {
        if let Some(old) = self.session.take()
            && let Some(no) = old.open
            && let Some(g) = self.segs.get_mut(&(old.id, no))
        {
            g.state = SegmentState::Sealed;
        }
        self.rotate()
    }

    /// Changes the history to keep. Saves that are running keep their segments; a shorter history frees the surplus, a longer one does not bring back anything
    /// already rotated out (the available history only grows as new material arrives).
    pub fn set_history(&mut self, history: Us) -> Result<Vec<Evicted>, BufferError> {
        let l = Limits {
            history,
            ..self.limits
        };
        l.validate()?;
        self.limits = l;
        Ok(self.rotate())
    }

    /// Replaces all limits (validated). If pins keep the buffer over the new limit nothing is deleted and `over_budget` says so.
    pub fn set_limits(&mut self, limits: Limits) -> Result<Vec<Evicted>, BufferError> {
        limits.validate()?;
        self.limits = limits;
        Ok(self.rotate())
    }

    /// Opens the next segment at `start`. At most one is open; `start` must not precede the end of the newest material (monotonic timeline).
    pub fn open_segment(&mut self, start: Us) -> Result<(SegmentNo, Vec<Evicted>), BufferError> {
        let (sid, newest, has_open) = {
            let s = self.session.as_ref().ok_or(BufferError::NoSession)?;
            (s.id, s.newest_end, s.open.is_some())
        };
        if has_open {
            return Err(BufferError::OpenSegmentExists);
        }
        if start < newest {
            return Err(BufferError::NonMonotonic);
        }
        let mut ev = Vec::new();
        if self.segs.len() >= self.limits.max_segments {
            ev = self.make_room(0, 1);
            if self.segs.len() >= self.limits.max_segments {
                self.stats.rejected += 1;
                self.deferred.append(&mut ev);
                return Err(BufferError::ResourceLimit("segments"));
            }
        }
        let s = self.session.as_mut().ok_or(BufferError::NoSession)?;
        let no = SegmentNo(s.next_no);
        s.next_no += 1;
        s.open = Some(no);
        s.newest_end = start;
        self.segs.insert(
            (sid, no),
            Seg {
                session: sid,
                no,
                start,
                end: start,
                bytes: 0,
                state: SegmentState::Open,
                pins: 0,
            },
        );
        Ok((no, self.with_deferred(ev)))
    }

    /// Adds `bytes` to the open segment, which now ends at `end` (never earlier than before). Refused when the byte limit would be exceeded and nothing can be
    /// rotated out: the segment is left as it was and the caller decides what to drop.
    pub fn append(&mut self, bytes: u64, end: Us) -> Result<Vec<Evicted>, BufferError> {
        let (sid, no) = self.open_ref()?;
        let cur_end = self.segs.get(&(sid, no)).map_or(0, |g| g.end);
        if end < cur_end {
            return Err(BufferError::NonMonotonic);
        }
        let mut ev = Vec::new();
        if self.bytes.saturating_add(bytes) > self.limits.max_bytes {
            ev = self.make_room(bytes, 0);
            if self.bytes.saturating_add(bytes) > self.limits.max_bytes {
                self.stats.rejected += 1;
                self.deferred.append(&mut ev);
                return Err(BufferError::ResourceLimit("bytes"));
            }
        }
        if let Some(g) = self.segs.get_mut(&(sid, no)) {
            g.bytes += bytes;
            g.end = end;
        }
        self.bytes += bytes;
        if let Some(s) = self.session.as_mut() {
            s.newest_end = s.newest_end.max(end);
        }
        Ok(self.with_deferred(ev))
    }

    /// Seals the open segment at `end` and rotates.
    pub fn seal(&mut self, end: Us) -> Result<Vec<Evicted>, BufferError> {
        let (sid, no) = self.open_ref()?;
        let g = self
            .segs
            .get_mut(&(sid, no))
            .ok_or(BufferError::UnknownSegment)?;
        if end < g.end {
            return Err(BufferError::NonMonotonic);
        }
        g.end = end;
        g.state = SegmentState::Sealed;
        if let Some(s) = self.session.as_mut() {
            s.open = None;
            s.newest_end = s.newest_end.max(end);
        }
        Ok(self.rotate())
    }

    /// A segment turned out unreadable (corrupt file, failed copy): its range becomes a gap. Allowed for any segment, also a pinned one (the save learns it
    /// when the clip is resolved or fails). Allowed for the OPEN segment too (its file broke while being written): it stops being the open one, so the writer's
    /// next `append`/`seal` answers `SegmentNotOpen` and it must start a new segment with `open_segment`; the bytes already counted stay counted until it rotates out.
    pub fn mark_damaged(&mut self, session: SessionId, no: SegmentNo) -> Result<(), BufferError> {
        self.set_state(session, no, SegmentState::Damaged)
    }

    /// The file of a segment is gone.
    pub fn mark_missing(&mut self, session: SessionId, no: SegmentNo) -> Result<(), BufferError> {
        self.set_state(session, no, SegmentState::Missing)
    }

    fn set_state(
        &mut self,
        session: SessionId,
        no: SegmentNo,
        state: SegmentState,
    ) -> Result<(), BufferError> {
        let g = self
            .segs
            .get_mut(&(session, no))
            .ok_or(BufferError::UnknownSegment)?;
        if g.state == SegmentState::Open {
            // the open segment becomes a gap and is no longer the open one: the writer is told by `SegmentNotOpen` and opens a new segment
            if let Some(s) = self.session.as_mut()
                && s.id == session
            {
                s.open = None;
            }
        }
        g.state = state;
        Ok(())
    }

    /// The contiguous, usable history that ends at the newest material (what `Save Clip` could give right now at most).
    pub fn available_history(&self) -> Us {
        let Some(s) = self.session.as_ref() else {
            return 0;
        };
        match self.run(s.id, s.newest_end) {
            Some((start, end)) => end - start,
            None => 0,
        }
    }

    /// Accepts a Save Clip command at the moment `now` for the last `length` microseconds (`T = now`, `X = length`). Nothing is read yet; the range
    /// `[T - X, ..)` is protected from rotation until the save is resolved and released.
    pub fn request_save(&mut self, now: Us, length: Us) -> Result<SaveId, BufferError> {
        let sid = self.session.as_ref().ok_or(BufferError::NoSession)?.id;
        if length == 0 || length > self.limits.history {
            return Err(BufferError::InvalidLength);
        }
        if self.saves.len() >= self.limits.max_saves {
            self.stats.rejected += 1;
            return Err(BufferError::ResourceLimit("saves"));
        }
        let id = SaveId(self.next_save);
        self.next_save += 1;
        self.saves.insert(
            id,
            Save {
                session: sid,
                t: now,
                x: length,
                state: SaveState::Pending,
            },
        );
        Ok(id)
    }

    /// Computes the clip of a save: `[T - X, T)` clipped to the contiguous usable run nearest `T`, pins its segments and returns the ticket. With `force == false`
    /// the answer is `NotYet` until the newest material reaches `T` (the encoder lags behind the command); the caller forces it after a bounded wait and gets a
    /// ticket with an explicit `tail_shortfall`. Resolving twice returns the same slices.
    pub fn resolve_save(&mut self, id: SaveId, force: bool) -> Result<SaveTicket, BufferError> {
        let r = self.resolve_inner(id, force);
        if matches!(r, Err(BufferError::NothingToSave)) {
            // nothing to save: the save ends here and frees its slot and its protection (a later `release_save` answers `AlreadyReleased`)
            self.saves.remove(&id);
        }
        r
    }

    fn resolve_inner(&mut self, id: SaveId, force: bool) -> Result<SaveTicket, BufferError> {
        let save = self
            .saves
            .get(&id)
            .cloned()
            .ok_or(BufferError::UnknownSave)?;
        let newest = self.newest_end_of(save.session);
        if newest < save.t && !force && matches!(save.state, SaveState::Pending) {
            return Err(BufferError::NotYet);
        }
        let req_start = save.t.saturating_sub(save.x);
        let req = (req_start, save.t);
        if let SaveState::Resolved(nos) = &save.state {
            // idempotent: rebuild the same ticket from the pinned segments
            let (a_start, a_end) = self.range_of(save.session, nos, req).unwrap_or((0, 0));
            return Ok(self.ticket(id, &save, req, (a_start, a_end), nos.clone()));
        }
        let end = save.t.min(newest);
        let Some((run_start, run_end)) = self.run(save.session, end) else {
            return Err(BufferError::NothingToSave);
        };
        let a_start = run_start.max(req_start);
        let a_end = run_end.min(save.t);
        if a_start >= a_end {
            return Err(BufferError::NothingToSave);
        }
        let nos: Vec<SegmentNo> = self
            .segs
            .values()
            .filter(|g| {
                g.session == save.session
                    && usable(g.state)
                    && g.end > a_start
                    && g.start < a_end
                    && g.end > g.start
            })
            .map(|g| g.no)
            .collect();
        if nos.is_empty() {
            return Err(BufferError::NothingToSave);
        }
        for no in &nos {
            if let Some(g) = self.segs.get_mut(&(save.session, *no)) {
                g.pins += 1;
            }
        }
        if let Some(sv) = self.saves.get_mut(&id) {
            sv.state = SaveState::Resolved(nos.clone());
        }
        self.stats.saves_resolved += 1;
        Ok(self.ticket(id, &save, req, (a_start, a_end), nos))
    }

    fn ticket(
        &self,
        id: SaveId,
        save: &Save,
        req: (Us, Us),
        actual: (Us, Us),
        nos: Vec<SegmentNo>,
    ) -> SaveTicket {
        let slices = nos
            .iter()
            .filter_map(|no| self.segs.get(&(save.session, *no)))
            .map(|g| Slice {
                no: g.no,
                from: g.start.max(actual.0),
                to: g.end.min(actual.1),
                bytes: g.bytes,
                sealed: g.state == SegmentState::Sealed,
            })
            .collect();
        let actual_len = actual.1 - actual.0;
        let tail = save.t - actual.1;
        let shortfall = save.x - actual_len.min(save.x);
        let head = shortfall.saturating_sub(tail);
        SaveTicket {
            id,
            session: save.session,
            requested: req,
            actual,
            requested_len: save.x,
            actual_len,
            complete: shortfall == 0 && tail == 0,
            head_shortfall: head,
            tail_shortfall: tail,
            before_session: save.x.saturating_sub(save.t).min(head),
            slices,
        }
    }

    /// Ends a save (completed, cancelled or failed): its pins and its protection are released and the buffer rotates. Releasing twice is an error, so a
    /// double release cannot unpin another save's segment.
    pub fn release_save(
        &mut self,
        id: SaveId,
        _outcome: SaveOutcome,
    ) -> Result<Vec<Evicted>, BufferError> {
        let Some(save) = self.saves.remove(&id) else {
            return Err(if id.0 < self.next_save && id.0 != 0 {
                BufferError::AlreadyReleased
            } else {
                BufferError::UnknownSave
            });
        };
        if let SaveState::Resolved(nos) = save.state {
            for no in nos {
                if let Some(g) = self.segs.get_mut(&(save.session, no)) {
                    g.pins = g.pins.saturating_sub(1);
                }
            }
        }
        self.stats.saves_released += 1;
        Ok(self.rotate())
    }

    /// Segments found on the disk after a restart (an unclean end, a lost index). They are NEVER part of a clip and are never published: they are adopted as a
    /// stale session and returned for deletion at once (the buffer is temporary data, not a user clip).
    pub fn adopt_stale(&mut self, found: &[(u64, Us, Us, u64)]) -> Vec<Evicted> {
        let sid = SessionId(self.next_session);
        self.next_session += 1;
        let mut duplicates = Vec::new();
        for &(no, start, end, bytes) in found {
            let no = SegmentNo(no);
            if self.segs.contains_key(&(sid, no)) {
                // two files claim the same number: the second one is not in the model, but its file must still go
                duplicates.push(Evicted {
                    session: sid,
                    no,
                    bytes,
                });
                continue;
            }
            self.segs.insert(
                (sid, no),
                Seg {
                    session: sid,
                    no,
                    start,
                    end,
                    bytes,
                    state: SegmentState::Sealed,
                    pins: 0,
                },
            );
            self.bytes += bytes;
        }
        let mut out = self.rotate();
        out.append(&mut duplicates);
        out
    }

    /// The segments of the buffer for display and tests (oldest first).
    pub fn segments(&self) -> Vec<SegmentInfo> {
        self.segs
            .values()
            .map(|g| SegmentInfo {
                session: g.session,
                no: g.no,
                start: g.start,
                end: g.end,
                bytes: g.bytes,
                state: g.state,
                pins: g.pins,
            })
            .collect()
    }

    /// The invariants of the model; `Ok` at every point between operations (used by the simulation after each step).
    pub fn verify(&self) -> Result<(), String> {
        let sum: u64 = self.segs.values().map(|g| g.bytes).sum();
        if sum != self.bytes {
            return Err(format!("bytes {} != sum {}", self.bytes, sum));
        }
        if self.over_budget() && self.saves.is_empty() {
            return Err("over budget without any save to blame".into());
        }
        let mut per: BTreeMap<SessionId, Vec<&Seg>> = BTreeMap::new();
        for g in self.segs.values() {
            per.entry(g.session).or_default().push(g);
        }
        for (sid, v) in &per {
            let opens = v.iter().filter(|g| g.state == SegmentState::Open).count();
            if opens > 1 {
                return Err(format!("session {sid:?}: {opens} open segments"));
            }
            let mut prev_end = 0;
            for g in v {
                if g.end < g.start {
                    return Err(format!("segment {:?} ends before it starts", g.no));
                }
                if g.start < prev_end {
                    return Err(format!("segment {:?} overlaps the previous one", g.no));
                }
                prev_end = g.end;
            }
        }
        let mut pins: HashMap<(SessionId, SegmentNo), u32> = HashMap::new();
        for sv in self.saves.values() {
            if let SaveState::Resolved(nos) = &sv.state {
                for no in nos {
                    *pins.entry((sv.session, *no)).or_default() += 1;
                }
            }
        }
        for (k, g) in &self.segs {
            if pins.get(k).copied().unwrap_or(0) != g.pins {
                return Err(format!(
                    "pin count of {:?} is {} but saves hold {}",
                    g.no,
                    g.pins,
                    pins.get(k).copied().unwrap_or(0)
                ));
            }
        }
        for k in pins.keys() {
            if !self.segs.contains_key(k) {
                return Err(format!("a save holds {k:?}, which no longer exists"));
            }
        }
        Ok(())
    }

    // ---- internals ----

    fn open_ref(&self) -> Result<(SessionId, SegmentNo), BufferError> {
        let s = self.session.as_ref().ok_or(BufferError::NoSession)?;
        let no = s.open.ok_or(BufferError::SegmentNotOpen)?;
        Ok((s.id, no))
    }

    fn newest_end_of(&self, session: SessionId) -> Us {
        match self.session.as_ref() {
            Some(s) if s.id == session => s.newest_end,
            _ => self
                .segs
                .values()
                .filter(|g| g.session == session)
                .map(|g| g.end)
                .max()
                .unwrap_or(0),
        }
    }

    /// The contiguous run of usable segments of a session that ends at the newest usable material not later than `limit`: `(start, end)`.
    fn run(&self, session: SessionId, limit: Us) -> Option<(Us, Us)> {
        let mut segs: Vec<&Seg> = self
            .segs
            .values()
            .filter(|g| {
                g.session == session && usable(g.state) && g.end > g.start && g.start < limit
            })
            .collect();
        segs.sort_by_key(|g| g.start);
        let last = segs.last()?;
        let end = last.end.min(limit);
        let mut start = last.start;
        for g in segs.iter().rev().skip(1) {
            if g.end == start {
                start = g.start;
            } else {
                break;
            }
        }
        Some((start, end))
    }

    fn range_of(&self, session: SessionId, nos: &[SegmentNo], req: (Us, Us)) -> Option<(Us, Us)> {
        let gs: Vec<&Seg> = nos
            .iter()
            .filter_map(|no| self.segs.get(&(session, *no)))
            .collect();
        let start = gs.iter().map(|g| g.start).min()?.max(req.0);
        let end = gs.iter().map(|g| g.end).max()?.min(req.1);
        Some((start, end))
    }

    /// A segment that a PENDING save (accepted, not resolved yet) may still need: it belongs to the save's session and ends after `T - X`. Such segments are
    /// never rotated out, also not when their session has become stale (a source change after the command must not take the data of an accepted save).
    fn protected_by_pending(&self, g: &Seg) -> bool {
        self.saves.values().any(|s| {
            matches!(s.state, SaveState::Pending)
                && s.session == g.session
                && g.end > s.t.saturating_sub(s.x)
        })
    }

    /// Rotation: the normal rule first, then the limits (so a lowered limit takes effect as soon as the pins that held it are released).
    fn rotate(&mut self) -> Vec<Evicted> {
        let mut out = self.rotate_normal();
        out.extend(self.enforce_limits(0, 0));
        self.with_deferred(out)
    }

    fn with_deferred(&mut self, mut ev: Vec<Evicted>) -> Vec<Evicted> {
        let mut all = std::mem::take(&mut self.deferred);
        all.append(&mut ev);
        all
    }

    /// Segments evicted by an operation that was refused afterwards (their files must still be deleted). Normally they arrive with the next operation that
    /// returns evictions; a caller that wants them at once drains them here.
    pub fn take_evicted(&mut self) -> Vec<Evicted> {
        std::mem::take(&mut self.deferred)
    }

    /// Normal rotation: stale sessions first, then segments of the current session that are entirely older than the history window; pins and the segments of
    /// pending saves are respected; the open segment is never evicted.
    fn rotate_normal(&mut self) -> Vec<Evicted> {
        let mut out = Vec::new();
        let cur = self.session.as_ref().map(|s| s.id);
        let newest = self.session.as_ref().map_or(0, |s| s.newest_end);
        let cut = newest.saturating_sub(self.limits.history);
        let victims: Vec<(SessionId, SegmentNo)> = self
            .segs
            .values()
            .filter(|g| g.pins == 0 && g.state != SegmentState::Open)
            .filter(|g| !self.protected_by_pending(g))
            .filter(|g| match cur {
                Some(c) if g.session == c => g.end <= cut,
                _ => true,
            })
            .map(|g| (g.session, g.no))
            .collect();
        for k in victims {
            if let Some(e) = self.evict(k) {
                out.push(e);
            }
        }
        out
    }

    /// Frees room for `bytes` more bytes and `segs` more segments.
    fn make_room(&mut self, bytes: u64, segs: usize) -> Vec<Evicted> {
        let mut out = self.rotate_normal();
        out.extend(self.enforce_limits(bytes, segs));
        out
    }

    /// While a limit is exceeded (with `bytes`/`segs` still to be added): the oldest unpinned sealed segments are taken even though the history window still wants
    /// them (counted in `history_shortened`). Segments protected by a pin or by a pending save are never taken; if nothing else can go the loop ends and the
    /// caller refuses the operation (or `over_budget` reports it).
    fn enforce_limits(&mut self, bytes: u64, segs: usize) -> Vec<Evicted> {
        let mut out = Vec::new();
        let cur = self.session.as_ref().map(|s| s.id);
        while self.bytes.saturating_add(bytes) > self.limits.max_bytes
            || self.segs.len() + segs > self.limits.max_segments
        {
            let victim = self
                .segs
                .values()
                .find(|g| {
                    g.pins == 0 && g.state != SegmentState::Open && !self.protected_by_pending(g)
                })
                .map(|g| (g.session, g.no));
            let Some(k) = victim else { break };
            let was_current = Some(k.0) == cur;
            let leaves_hole =
                was_current && self.segs.keys().any(|(s, n)| *s == k.0 && n.0 < k.1.0);
            if let Some(e) = self.evict(k) {
                if was_current {
                    self.stats.history_shortened += 1;
                }
                if leaves_hole {
                    self.stats.history_split += 1;
                }
                out.push(e);
            }
        }
        out
    }

    fn evict(&mut self, k: (SessionId, SegmentNo)) -> Option<Evicted> {
        let g = self.segs.remove(&k)?;
        self.bytes -= g.bytes;
        self.stats.evicted += 1;
        Some(Evicted {
            session: g.session,
            no: g.no,
            bytes: g.bytes,
        })
    }
}

fn usable(s: SegmentState) -> bool {
    matches!(s, SegmentState::Sealed | SegmentState::Open)
}

/// A read-only view of a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentInfo {
    pub session: SessionId,
    pub no: SegmentNo,
    pub start: Us,
    pub end: Us,
    pub bytes: u64,
    pub state: SegmentState,
    pub pins: u32,
}
