//! A deterministic generator of events and a driver for the buffer model (Task 046 §4.5). It simulates the capture side (segments of a given duration and
//! bitrate), save requests, export durations, damaged segments, source changes and restarts, and checks the invariants of the model and of every ticket after
//! each step. A simulation of 8 hours runs in seconds; it does NOT replace the real 8-hour stability test, which needs the real pipeline (Phase 07 closure).

use crate::buffer::Evicted;
use crate::buffer::{Buffer, SaveOutcome, SaveTicket};
use crate::model::{BufferError, Limits, SaveId, SegmentNo, SessionId, SourceKey, SourceKind, Us};
use std::collections::BTreeSet;

/// xorshift64*: small, deterministic, no dependencies.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// A value in `0..n` (n > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
    pub fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }
}

#[derive(Debug, Clone)]
pub struct SimConfig {
    pub seed: u64,
    pub hours: u64,
    pub segment_us: Us,
    pub bitrate_bps: u64,
    pub limits: Limits,
    /// Mean time between save commands (seconds); 0 = none.
    pub save_every_s: u64,
    /// The lengths a save may ask for (microseconds); each must be <= the history.
    pub lengths: Vec<Us>,
    /// Mean time between source changes (seconds); 0 = none.
    pub source_change_every_s: u64,
    /// One in N segments is found damaged shortly after it was sealed (0 = never).
    pub damage_one_in: u64,
    /// One in N segments is found missing (0 = never).
    pub missing_one_in: u64,
    /// Mean time between simulated application restarts (seconds; 0 = none).
    pub restart_every_s: u64,
}

impl SimConfig {
    /// 5 minutes of history at 20 Mb/s with 1 s segments, saves roughly every 90 s: the owner's default scenario (§2.4).
    pub fn default_v1(hours: u64, seed: u64) -> Self {
        let bitrate_bps = 20_000_000;
        let history = 300 * 1_000_000;
        Self {
            seed,
            hours,
            segment_us: 1_000_000,
            bitrate_bps,
            limits: Limits {
                history,
                // history + two spare minutes of segments + room for running saves
                max_bytes: bitrate_bps / 8 * 700,
                max_segments: 2_000,
                max_saves: 8,
            },
            save_every_s: 90,
            lengths: vec![15_000_000, 30_000_000, 60_000_000, 120_000_000, 300_000_000],
            source_change_every_s: 0,
            damage_one_in: 0,
            missing_one_in: 0,
            restart_every_s: 0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SimReport {
    pub steps: u64,
    pub segments_written: u64,
    pub saves_requested: u64,
    pub saves_ok: u64,
    pub saves_complete: u64,
    pub saves_shorter: u64,
    pub saves_rejected: u64,
    pub saves_nothing: u64,
    pub appends_rejected: u64,
    pub source_changes: u64,
    pub restarts: u64,
    pub peak_bytes: u64,
    pub peak_segments: usize,
    pub peak_saves: usize,
    pub history_shortened: u64,
    pub violations: Vec<String>,
}

struct Held {
    id: SaveId,
    ticket: SaveTicket,
    release_at: Us,
}

/// Runs the simulation. `violations` of the report is empty when every check held.
pub fn run(cfg: &SimConfig) -> SimReport {
    let mut rep = SimReport::default();
    let Ok(mut buf) = Buffer::new(cfg.limits) else {
        rep.violations.push("invalid limits".into());
        return rep;
    };
    let mut rng = Rng::new(cfg.seed);
    let end_time: Us = cfg.hours * 3_600 * 1_000_000;
    let chunk: Us = cfg.segment_us / 4;
    let bytes_per_segment = cfg.bitrate_bps / 8 * cfg.segment_us / 1_000_000;
    let mut token = 1_u64;
    let src = |t: u64| SourceKey {
        kind: SourceKind::Synthetic,
        token: t,
    };
    // the files on the disk as the pipeline would hold them: every segment gets a file, every `Evicted` removes one, nothing else does
    let mut disk: BTreeSet<(SessionId, SegmentNo)> = BTreeSet::new();
    let apply =
        |disk: &mut BTreeSet<(SessionId, SegmentNo)>, ev: &[Evicted], rep: &mut SimReport| {
            for e in ev {
                if !disk.remove(&(e.session, e.no)) {
                    rep.violations
                        .push(format!("a segment that has no file was handed back: {e:?}"));
                }
            }
        };
    let (_, ev0) = buf.begin_session(src(token));
    apply(&mut disk, &ev0, &mut rep);
    // the timeline of a session starts at 0
    let mut now: Us = 0; // session time
    let mut seg_open_at: Option<Us> = None;
    let mut pending: Vec<(SaveId, Us, Us)> = Vec::new(); // (id, T, deadline)
    let mut held: Vec<Held> = Vec::new();
    let mut last_damage_candidate: Option<(crate::model::SessionId, crate::model::SegmentNo)> =
        None;
    let mut global: Us = 0;

    while global < end_time {
        rep.steps += 1;
        // --- capture side: write one chunk of the open segment
        if seg_open_at.is_none() {
            match buf.open_segment(now) {
                Ok((no, ev)) => {
                    seg_open_at = Some(now);
                    apply(&mut disk, &ev, &mut rep);
                    if let Some(sid) = buf.session() {
                        disk.insert((sid, no));
                    }
                }
                Err(e) => rep
                    .violations
                    .push(format!("open_segment failed: {e:?} at {global}")),
            }
        }
        if let Some(opened) = seg_open_at {
            let jitter = rng.below(bytes_per_segment / 20 + 1) / 4;
            let part = bytes_per_segment / 4 + jitter;
            match buf.append(part, now + chunk) {
                Ok(ev) => apply(&mut disk, &ev, &mut rep),
                Err(BufferError::ResourceLimit(_)) => {
                    rep.appends_rejected += 1;
                    let ev = buf.take_evicted();
                    apply(&mut disk, &ev, &mut rep);
                }
                Err(e) => rep.violations.push(format!("append failed: {e:?}")),
            }
            if now + chunk >= opened + cfg.segment_us {
                match buf.seal(now + chunk) {
                    Ok(ev) => apply(&mut disk, &ev, &mut rep),
                    Err(e) => rep.violations.push(format!("seal failed: {e:?}")),
                }
                rep.segments_written += 1;
                seg_open_at = None;
                if let (Some(sid), Some(seg)) = (
                    buf.session(),
                    buf.segments()
                        .into_iter()
                        .rfind(|g| Some(g.session) == buf.session()),
                ) {
                    last_damage_candidate = Some((sid, seg.no));
                }
                if let Some((sid, no)) = last_damage_candidate.take() {
                    if cfg.damage_one_in > 0 && rng.chance(cfg.damage_one_in) {
                        let _ = buf.mark_damaged(sid, no);
                    } else if cfg.missing_one_in > 0 && rng.chance(cfg.missing_one_in) {
                        let _ = buf.mark_missing(sid, no);
                    }
                }
            }
        }
        now += chunk;
        global += chunk;

        // --- commands
        if cfg.save_every_s > 0 && rng.chance(cfg.save_every_s * 4) {
            let x = cfg.lengths[rng.below(cfg.lengths.len() as u64) as usize];
            rep.saves_requested += 1;
            match buf.request_save(now, x) {
                Ok(id) => pending.push((id, now, now + 3 * cfg.segment_us)),
                Err(BufferError::ResourceLimit(_)) => rep.saves_rejected += 1,
                Err(e) => rep.violations.push(format!("request_save: {e:?}")),
            }
        }
        // resolve the pending saves whose data arrived (or whose wait is over)
        let mut still = Vec::new();
        for (id, t, deadline) in pending.drain(..) {
            match buf.resolve_save(id, now >= deadline) {
                Ok(ticket) => {
                    check_ticket(&ticket, t, &mut rep);
                    rep.saves_ok += 1;
                    if ticket.complete {
                        rep.saves_complete += 1;
                    } else {
                        rep.saves_shorter += 1;
                    }
                    let hold = 1_000_000 + rng.below(20_000_000);
                    held.push(Held {
                        id,
                        ticket,
                        release_at: now + hold,
                    });
                }
                Err(BufferError::NotYet) => still.push((id, t, deadline)),
                Err(BufferError::NothingToSave) => {
                    rep.saves_nothing += 1;
                    if let Ok(ev) = buf.release_save(id, SaveOutcome::Failed) {
                        apply(&mut disk, &ev, &mut rep);
                    }
                }
                Err(e) => rep.violations.push(format!("resolve_save: {e:?}")),
            }
        }
        pending = still;
        // release the finished exports
        let mut keep = Vec::new();
        for h in held.drain(..) {
            if now >= h.release_at {
                match buf.release_save(
                    h.id,
                    if rng.chance(10) {
                        SaveOutcome::Cancelled
                    } else {
                        SaveOutcome::Completed
                    },
                ) {
                    Ok(ev) => apply(&mut disk, &ev, &mut rep),
                    Err(e) => rep.violations.push(format!("release_save: {e:?}")),
                }
            } else {
                keep.push(h);
            }
        }
        held = keep;

        // --- the slices of every held ticket must still be there (pinned) and unchanged in bytes
        let segs = buf.segments();
        for h in &held {
            for s in &h.ticket.slices {
                if !segs
                    .iter()
                    .any(|g| g.session == h.ticket.session && g.no == s.no)
                {
                    rep.violations.push(format!(
                        "a held save lost segment {:?} (evicted while pinned)",
                        s.no
                    ));
                }
            }
        }

        // --- source change / restart
        if cfg.source_change_every_s > 0 && rng.chance(cfg.source_change_every_s * 4) {
            token += 1;
            // the open segment ends with the session; the timeline of the new session starts at 0
            let (_, ev) = buf.begin_session(src(token));
            apply(&mut disk, &ev, &mut rep);
            now = 0;
            seg_open_at = None;
            rep.source_changes += 1;
        }
        if cfg.restart_every_s > 0 && rng.chance(cfg.restart_every_s * 4) {
            // a crash: the process is gone, every held and pending save with it; the files stay
            let files: Vec<(u64, Us, Us, u64)> = buf
                .segments()
                .iter()
                .map(|g| (g.no.0, g.start, g.end, g.bytes))
                .collect();
            buf = Buffer::new(cfg.limits).expect("limits");
            let ev = buf.adopt_stale(&files);
            if ev.len() != files.len() {
                rep.violations.push(
                    "the segments found after a restart were not all handed back for deletion"
                        .into(),
                );
            }
            // every file found was handed back: the pipeline deletes them all
            disk.clear();
            token += 1;
            let (_, ev2) = buf.begin_session(src(token));
            apply(&mut disk, &ev2, &mut rep);
            now = 0;
            seg_open_at = None;
            pending.clear();
            held.clear();
            rep.restarts += 1;
        }

        // --- invariants
        let model: BTreeSet<(SessionId, SegmentNo)> =
            buf.segments().iter().map(|g| (g.session, g.no)).collect();
        if model != disk {
            rep.violations.push(format!(
                "the files on the disk ({}) and the segments of the model ({}) differ at {global}",
                disk.len(),
                model.len()
            ));
        }
        if let Err(e) = buf.verify() {
            rep.violations.push(format!("verify at {global}: {e}"));
        }
        let st = buf.stats();
        rep.peak_bytes = rep.peak_bytes.max(st.bytes);
        rep.peak_segments = rep.peak_segments.max(st.segments);
        rep.peak_saves = rep.peak_saves.max(st.active_saves);
        if st.bytes > cfg.limits.max_bytes && !buf.over_budget() {
            rep.violations
                .push("bytes over the limit without over_budget".into());
        }
        if rep.violations.len() > 20 {
            break;
        }
    }
    rep.history_shortened = buf.stats().history_shortened;
    rep
}

/// The checks that every ticket must satisfy (the Save Clip contract, §4.3).
pub fn check_ticket(t: &SaveTicket, request_time: Us, rep: &mut SimReport) {
    let (rs, re) = t.requested;
    if re != request_time {
        rep.violations.push(format!(
            "the requested end {re} is not the command time {request_time}"
        ));
    }
    if t.actual.0 < rs || t.actual.1 > re {
        rep.violations.push(format!(
            "clip {:?} outside the requested range {:?}",
            t.actual, t.requested
        ));
    }
    if t.actual.0 >= t.actual.1 {
        rep.violations.push("an empty clip was produced".into());
    }
    if t.actual_len != t.actual.1 - t.actual.0 {
        rep.violations
            .push("actual_len does not match the range".into());
    }
    if t.complete
        && (t.actual_len != t.requested_len || t.tail_shortfall != 0 || t.head_shortfall != 0)
    {
        rep.violations
            .push("a complete clip with a shortfall".into());
    }
    if !t.complete && t.head_shortfall + t.tail_shortfall == 0 {
        rep.violations
            .push("a shorter clip without a stated shortfall".into());
    }
    let mut prev_to = None;
    for s in &t.slices {
        if s.from >= s.to || s.from < t.actual.0 || s.to > t.actual.1 {
            rep.violations.push("a slice outside the clip range".into());
        }
        if let Some(p) = prev_to
            && s.from != p
        {
            rep.violations
                .push("the slices of a clip are not contiguous".into());
        }
        prev_to = Some(s.to);
    }
    if t.slices.first().is_none_or(|s| s.from != t.actual.0)
        || t.slices.last().is_none_or(|s| s.to != t.actual.1)
    {
        rep.violations
            .push("the slices do not cover the clip range".into());
    }
}
