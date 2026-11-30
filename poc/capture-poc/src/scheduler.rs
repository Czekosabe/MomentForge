//! Frame Scheduler PoC (Task 004, P01-AR): delivers capture frames to a future encoder at a target rate.
//!
//! The scheduler is pure logic (no Windows types, no `unsafe`, no clock of its own): the caller supplies monotonic QPC
//! timestamps. It is generic over the frame handle `F` (a pooled GPU texture lease in the real pipeline, an integer in the
//! tests). Rules, all covered by deterministic tests below:
//!
//! * the source delivers frames at ITS rate; the scheduler keeps ONE newest valid frame (`Rc<F>`), never a queue;
//! * output slot `k` starts at `t0 + k * den * freq / num` (exact integer arithmetic, no accumulated rounding, rational
//!   rates such as 60000/1001 are exact); slot 0 starts when the first valid frame arrives;
//! * CFR (constant frame rate): at a due tick the newest frame is selected; if no new frame arrived since the previous
//!   selection it is repeated (`Kind::Repeated`) — this is how static sources keep a constant output rate;
//! * a late tick never produces a burst: ONE frame is emitted for the current slot and the missed slots are reported as one
//!   `Skipped` interval; frames that were replaced before a tick are counted as `superseded` (deliberately not selected);
//! * VFR (variable frame rate, placeholder policy): every new frame is output once with its own timestamp, no repeats;
//! * after `finish` nothing is produced any more (no endless generation after the source ended).
//!
//! The scheduler does not look at pixels: de-duplication is NOT done here (repeated deliveries by the capture API are a
//! normal input, not a defect); synthetic frame ids are used only by the validation tooling around it.

use std::rc::Rc;

use mf_harness::json::Json;

/// Target rate as a rational number of frames per second (`num / den`, e.g. 60000/1001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    /// Numerator (frames).
    pub num: u32,
    /// Denominator (seconds).
    pub den: u32,
}

/// Output policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Constant frame rate: one output per slot, repeating the newest frame when the source is idle.
    Cfr,
    /// Variable frame rate placeholder: each new frame is emitted once with its own timestamp.
    Vfr,
}

/// Scheduler configuration.
#[derive(Debug, Clone, Copy)]
pub struct SchedConfig {
    /// Target output rate.
    pub rate: Rate,
    /// QPC frequency (ticks per second) of the timestamps passed in.
    pub qpc_freq: i64,
    /// Output policy.
    pub policy: Policy,
}

/// Why the stream ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// The capture source was lost/closed.
    SourceClosed,
    /// Cancelled by the owner.
    Cancelled,
    /// Ended after an error.
    Error,
    /// Configured duration elapsed.
    Duration,
}

impl EndReason {
    /// Stable text for reports.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SourceClosed => "source_closed",
            Self::Cancelled => "cancelled",
            Self::Error => "error",
            Self::Duration => "duration_elapsed",
        }
    }
}

/// New content or a repeat of the previous selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A frame that was not selected before.
    New,
    /// The previously selected frame, selected again (CFR with an idle/slow source).
    Repeated,
}

/// One selected frame for one output slot.
#[derive(Debug)]
pub struct Selected<F> {
    /// Output slot index (0-based, strictly increasing across outputs).
    pub slot: u64,
    /// Presentation timestamp of the slot in nanoseconds since slot 0 (CFR: exact; VFR: arrival-based).
    pub pts_ns: u64,
    /// The frame (shared; the scheduler keeps at most one extra reference).
    pub frame: Rc<F>,
    /// New or repeated.
    pub kind: Kind,
    /// Frame size in pixels.
    pub size: (u32, u32),
    /// True when `size` differs from the previously emitted frame (an encoder must handle this in P01-D).
    pub size_changed: bool,
    /// QPC ticks between the frame's arrival and the start of its slot (negative: the frame arrived after the slot start).
    pub age_ticks: i64,
}

/// Scheduler output.
#[derive(Debug)]
pub enum Output<F> {
    /// A selected frame.
    Frame(Selected<F>),
    /// A reported interval of output slots without a frame (late tick / overloaded consumer).
    Skipped {
        /// First missed slot.
        first_slot: u64,
        /// Number of missed slots.
        count: u64,
    },
    /// The stream ended (emitted exactly once).
    Ended(EndReason),
}

/// Counters (all exact; constant memory).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SchedStats {
    /// Frames accepted by `push`.
    pub pushed: u64,
    /// Frames emitted as `Kind::New`.
    pub emitted_new: u64,
    /// Frames emitted as `Kind::Repeated`.
    pub emitted_repeated: u64,
    /// Output slots reported as skipped.
    pub skipped_slots: u64,
    /// Number of `Skipped` intervals.
    pub skipped_intervals: u64,
    /// Accepted frames replaced by a newer one before any selection (deliberately not output).
    pub superseded: u64,
    /// Frames rejected because their source timestamp was older than the newest accepted one.
    pub late_dropped: u64,
    /// Frames rejected because their sequence number equalled the newest accepted one (repeated delivery).
    pub duplicate_deliveries: u64,
    /// Frames pushed after the stream ended or before the origin existed but rejected.
    pub pushed_after_end: u64,
    /// Ticks received before the first valid frame.
    pub ticks_waiting_for_first_frame: u64,
    /// Emitted frames whose size differed from the previous emission.
    pub size_changes: u64,
    /// Longest run of consecutive repeated outputs.
    pub max_repeat_run: u64,
}

#[derive(Debug)]
struct Latest<F> {
    frame: Rc<F>,
    arrived: i64,
    source_ts: Option<i64>,
    seq: Option<u64>,
    size: (u32, u32),
    unselected: bool,
}

/// The scheduler.
#[derive(Debug)]
pub struct Scheduler<F> {
    cfg: SchedConfig,
    t0: Option<i64>,
    next_slot: u64,
    latest: Option<Latest<F>>,
    last_size: Option<(u32, u32)>,
    repeat_run: u64,
    ended: Option<EndReason>,
    end_reported: bool,
    stats: SchedStats,
}

impl<F> Scheduler<F> {
    /// Creates a scheduler. A zero rate or frequency is replaced by 1 so that no call can divide by zero.
    #[must_use]
    pub fn new(mut cfg: SchedConfig) -> Self {
        cfg.rate.num = cfg.rate.num.max(1);
        cfg.rate.den = cfg.rate.den.max(1);
        cfg.qpc_freq = cfg.qpc_freq.max(1);
        Self {
            cfg,
            t0: None,
            next_slot: 0,
            latest: None,
            last_size: None,
            repeat_run: 0,
            ended: None,
            end_reported: false,
            stats: SchedStats::default(),
        }
    }

    /// Start of slot `k` in QPC ticks relative to the origin: the first tick at or after the exact start time (ceil), so
    /// that a tick at `slot_ticks(k)` is always inside slot `k`.
    fn slot_ticks(&self, k: u64) -> i64 {
        let t = (u128::from(k) * u128::from(self.cfg.rate.den) * self.cfg.qpc_freq as u128)
            .div_ceil(u128::from(self.cfg.rate.num));
        t.min(i64::MAX as u128) as i64
    }

    /// Presentation timestamp of slot `k` in nanoseconds (exact, floor).
    #[must_use]
    pub fn slot_pts_ns(&self, k: u64) -> u64 {
        let t = u128::from(k) * u128::from(self.cfg.rate.den) * 1_000_000_000
            / u128::from(self.cfg.rate.num);
        t.min(u128::from(u64::MAX)) as u64
    }

    /// Slot index that contains `now` (relative to the origin), `None` before the origin.
    fn slot_at(&self, now: i64) -> Option<u64> {
        let rel = now.checked_sub(self.t0?)?;
        if rel < 0 {
            return None;
        }
        let s = (rel as u128) * u128::from(self.cfg.rate.num)
            / (u128::from(self.cfg.rate.den) * self.cfg.qpc_freq as u128);
        Some(s.min(u128::from(u64::MAX)) as u64)
    }

    /// QPC time of the start of the next slot to emit (what a driver should sleep until); `None` before the first frame or
    /// after the end. VFR has no fixed deadline.
    #[must_use]
    pub fn next_deadline(&self) -> Option<i64> {
        if self.ended.is_some() || self.cfg.policy == Policy::Vfr {
            return None;
        }
        Some(self.t0? + self.slot_ticks(self.next_slot))
    }

    /// QPC time at which slot `k` starts (origin + exact offset); `None` before the first frame.
    #[must_use]
    pub fn slot_start_qpc(&self, k: u64) -> Option<i64> {
        Some(self.t0? + self.slot_ticks(k))
    }

    /// Counters.
    #[must_use]
    pub fn stats(&self) -> SchedStats {
        self.stats
    }

    /// Why the stream ended, if it did.
    #[must_use]
    pub fn ended(&self) -> Option<EndReason> {
        self.ended
    }

    /// Offers a new frame. Returns the frame back when it was rejected (late, duplicate, after end) so that the caller can
    /// release its resource immediately; `None` when it was accepted (the older latest frame, if unselected, is counted as
    /// superseded and dropped here).
    pub fn push(
        &mut self,
        frame: Rc<F>,
        arrived_qpc: i64,
        size: (u32, u32),
        source_ts: Option<i64>,
        seq: Option<u64>,
    ) -> Option<Rc<F>> {
        if self.ended.is_some() {
            self.stats.pushed_after_end += 1;
            return Some(frame);
        }
        if let Some(l) = &self.latest {
            if seq.is_some() && l.seq == seq {
                self.stats.duplicate_deliveries += 1;
                return Some(frame);
            }
            if let (Some(a), Some(b)) = (source_ts, l.source_ts)
                && a < b
            {
                self.stats.late_dropped += 1;
                return Some(frame);
            }
            if l.unselected {
                self.stats.superseded += 1;
            }
        }
        self.t0.get_or_insert(arrived_qpc);
        self.stats.pushed += 1;
        self.latest = Some(Latest {
            frame,
            arrived: arrived_qpc,
            source_ts,
            seq,
            size,
            unselected: true,
        });
        None
    }

    /// Advances to `now_qpc` and returns what is due (at most one `Frame` plus at most one `Skipped`, plus `Ended` once).
    pub fn tick(&mut self, now_qpc: i64) -> Vec<Output<F>> {
        let mut out = Vec::new();
        if let Some(r) = self.ended {
            if !self.end_reported {
                self.end_reported = true;
                out.push(Output::Ended(r));
            }
            return out;
        }
        if self.latest.is_none() {
            self.stats.ticks_waiting_for_first_frame += 1;
            return out;
        }
        match self.cfg.policy {
            Policy::Cfr => self.tick_cfr(now_qpc, &mut out),
            Policy::Vfr => self.tick_vfr(&mut out),
        }
        out
    }

    fn note_size(&mut self, size: (u32, u32)) -> bool {
        let changed = self.last_size.is_some_and(|s| s != size);
        if changed {
            self.stats.size_changes += 1;
        }
        self.last_size = Some(size);
        changed
    }

    fn tick_cfr(&mut self, now: i64, out: &mut Vec<Output<F>>) {
        let Some(cur) = self.slot_at(now) else { return };
        if cur < self.next_slot {
            return; // not due yet
        }
        if cur > self.next_slot {
            let count = cur - self.next_slot;
            self.stats.skipped_slots += count;
            self.stats.skipped_intervals += 1;
            out.push(Output::Skipped {
                first_slot: self.next_slot,
                count,
            });
        }
        let slot_start = self.t0.unwrap_or(0) + self.slot_ticks(cur);
        let pts_ns = self.slot_pts_ns(cur);
        self.next_slot = cur + 1;
        let (frame, kind, size, age) = {
            let Some(l) = self.latest.as_mut() else {
                return;
            };
            let kind = if l.unselected {
                Kind::New
            } else {
                Kind::Repeated
            };
            l.unselected = false;
            (Rc::clone(&l.frame), kind, l.size, slot_start - l.arrived)
        };
        match kind {
            Kind::New => {
                self.stats.emitted_new += 1;
                self.repeat_run = 0;
            }
            Kind::Repeated => {
                self.stats.emitted_repeated += 1;
                self.repeat_run += 1;
                self.stats.max_repeat_run = self.stats.max_repeat_run.max(self.repeat_run);
            }
        }
        let size_changed = self.note_size(size);
        out.push(Output::Frame(Selected {
            slot: cur,
            pts_ns,
            frame,
            kind,
            size,
            size_changed,
            age_ticks: age,
        }));
    }

    fn tick_vfr(&mut self, out: &mut Vec<Output<F>>) {
        let t0 = self.t0.unwrap_or(0);
        let (frame, size, arrived) = {
            let Some(l) = self.latest.as_mut() else {
                return;
            };
            if !l.unselected {
                return;
            }
            l.unselected = false;
            (Rc::clone(&l.frame), l.size, l.arrived)
        };
        let rel = (arrived - t0).max(0) as u128;
        let pts_ns =
            (rel * 1_000_000_000 / self.cfg.qpc_freq as u128).min(u128::from(u64::MAX)) as u64;
        let slot = self.next_slot;
        self.next_slot += 1;
        self.stats.emitted_new += 1;
        let size_changed = self.note_size(size);
        out.push(Output::Frame(Selected {
            slot,
            pts_ns,
            frame,
            kind: Kind::New,
            size,
            size_changed,
            age_ticks: 0,
        }));
    }

    /// Ends the stream (idempotent: the first reason wins). The newest frame reference is released immediately.
    pub fn finish(&mut self, reason: EndReason) {
        if self.ended.is_none() {
            self.ended = Some(reason);
            self.latest = None;
        }
    }

    /// Counters as JSON.
    #[must_use]
    pub fn stats_json(&self) -> Json {
        let s = self.stats;
        Json::obj([
            ("policy", Json::str(format!("{:?}", self.cfg.policy))),
            (
                "rate",
                Json::str(format!("{}/{}", self.cfg.rate.num, self.cfg.rate.den)),
            ),
            ("api_frames_accepted", Json::UInt(s.pushed)),
            ("emitted_new", Json::UInt(s.emitted_new)),
            ("emitted_repeated", Json::UInt(s.emitted_repeated)),
            ("skipped_slots", Json::UInt(s.skipped_slots)),
            ("skipped_intervals", Json::UInt(s.skipped_intervals)),
            ("superseded_not_selected", Json::UInt(s.superseded)),
            ("late_dropped", Json::UInt(s.late_dropped)),
            ("duplicate_deliveries", Json::UInt(s.duplicate_deliveries)),
            ("pushed_after_end", Json::UInt(s.pushed_after_end)),
            (
                "ticks_waiting_for_first_frame",
                Json::UInt(s.ticks_waiting_for_first_frame),
            ),
            ("size_changes", Json::UInt(s.size_changes)),
            ("max_repeat_run", Json::UInt(s.max_repeat_run)),
            (
                "end_reason",
                self.ended.map_or(Json::Null, |r| Json::str(r.as_str())),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: i64 = 10_000_000; // QPC ticks per second used by the simulations

    fn cfr(num: u32, den: u32) -> Scheduler<u64> {
        Scheduler::new(SchedConfig {
            rate: Rate { num, den },
            qpc_freq: F,
            policy: Policy::Cfr,
        })
    }

    /// Collects frames/skips from a tick.
    fn frames(v: Vec<Output<u64>>) -> (Vec<Selected<u64>>, u64, Option<EndReason>) {
        let (mut f, mut skipped, mut end) = (Vec::new(), 0, None);
        for o in v {
            match o {
                Output::Frame(s) => f.push(s),
                Output::Skipped { count, .. } => skipped += count,
                Output::Ended(r) => end = Some(r),
            }
        }
        (f, skipped, end)
    }

    /// Source `src_fps` into a `out_fps` scheduler for `secs` seconds; ticks exactly at slot starts. Source frame i arrives
    /// `lead` ticks BEFORE the tick of the slot it should be seen in. Returns the scheduler.
    fn simulate(src_fps: u32, out_fps: u32, secs: u32) -> Scheduler<u64> {
        let mut s = cfr(out_fps, 1);
        let at = |i: i64, fps: u32| (i * F + i64::from(fps) - 1) / i64::from(fps); // exact (ceil) start of item i
        let mut src_i = 0i64;
        for k in 0..i64::from(secs) * i64::from(out_fps) {
            let t = at(k, out_fps);
            // deliver every source frame that arrived at or before this tick (before the tick of the same instant)
            while at(src_i, src_fps) <= t {
                let arrived = at(src_i, src_fps);
                assert!(
                    s.push(
                        Rc::new(src_i as u64),
                        arrived,
                        (1920, 1080),
                        Some(arrived),
                        None
                    )
                    .is_none()
                );
                src_i += 1;
            }
            let (f, skipped, _) = frames(s.tick(t));
            assert_eq!(skipped, 0, "on-time ticks never skip");
            assert_eq!(f.len(), 1);
            assert_eq!(f[0].slot, k as u64);
        }
        s
    }

    #[test]
    fn src30_out60_every_other_slot_repeats() {
        let s = simulate(30, 60, 10);
        let st = s.stats();
        assert_eq!(st.emitted_new + st.emitted_repeated, 600);
        assert_eq!(st.emitted_new, 300);
        assert_eq!(st.emitted_repeated, 300);
        assert_eq!(st.skipped_slots, 0);
        assert_eq!(st.superseded, 0);
        assert_eq!(st.max_repeat_run, 1);
    }

    #[test]
    fn src60_out60_one_to_one() {
        let s = simulate(60, 60, 10);
        let st = s.stats();
        assert_eq!(
            (st.emitted_new, st.emitted_repeated, st.superseded),
            (600, 0, 0)
        );
    }

    #[test]
    fn src120_out60_drops_every_other_source_frame_deliberately() {
        let s = simulate(120, 60, 10);
        let st = s.stats();
        assert_eq!(st.emitted_new + st.emitted_repeated, 600);
        assert_eq!(st.emitted_repeated, 0);
        assert_eq!(st.emitted_new, 600);
        // ticks 0..=599 (last at 9.983 s) see source frames 0..=1198 (the 1199th arrives after the last tick)
        assert_eq!(st.pushed, 1199);
        assert_eq!(
            st.superseded, 599,
            "the other frames were replaced before selection"
        );
        assert_eq!(
            st.pushed,
            st.emitted_new + st.superseded,
            "every accepted frame is selected or superseded"
        );
    }

    #[test]
    fn irregular_source_accounting_is_exact() {
        let mut s = cfr(60, 1);
        let mut seed = 12345u64;
        let mut next_src = 0i64;
        let mut id = 0u64;
        let mut slots_out = 0u64;
        for k in 0..20 * 60i64 {
            let t = (k * F + 59) / 60;
            while next_src <= t {
                s.push(Rc::new(id), next_src, (640, 360), Some(next_src), None);
                id += 1;
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                next_src += F / 240 + ((seed >> 33) as i64 % (F / 20)); // 4 ms .. 54 ms
            }
            let (f, skipped, _) = frames(s.tick(t));
            slots_out += f.len() as u64 + skipped;
        }
        let st = s.stats();
        assert_eq!(st.emitted_new + st.emitted_repeated, slots_out);
        assert_eq!(
            st.pushed,
            st.emitted_new
                + st.superseded
                + u64::from(s.latest.as_ref().is_some_and(|l| l.unselected))
        );
    }

    #[test]
    fn static_source_is_repeated_at_constant_rate_without_growth() {
        let mut s = cfr(60, 1);
        s.push(Rc::new(7), 0, (1280, 720), None, None);
        let mut slots = 0;
        for k in 0..30 * 60i64 {
            let (f, sk, _) = frames(s.tick((k * F + 59) / 60));
            slots += f.len();
            assert_eq!(sk, 0);
        }
        let st = s.stats();
        assert_eq!(slots, 1800);
        assert_eq!((st.emitted_new, st.emitted_repeated), (1, 1799));
        assert_eq!(st.max_repeat_run, 1799);
        assert!(
            Rc::strong_count(&s.latest.as_ref().unwrap().frame) == 1,
            "no extra references are retained"
        );
    }

    #[test]
    fn long_gap_keeps_repeating_then_returns_to_new_frames() {
        let mut s = cfr(60, 1);
        s.push(Rc::new(1), 0, (100, 100), None, None);
        let mut kinds = Vec::new();
        for k in 0..600i64 {
            let t = (k * F + 59) / 60;
            if k == 300 {
                s.push(Rc::new(2), t - 1000, (100, 100), None, None);
            }
            let (f, _, _) = frames(s.tick(t));
            kinds.push((f[0].kind, *f[0].frame));
        }
        assert_eq!(kinds[0], (Kind::New, 1));
        assert!(kinds[1..300].iter().all(|k| *k == (Kind::Repeated, 1)));
        assert_eq!(kinds[300], (Kind::New, 2));
        assert!(kinds[301..].iter().all(|k| *k == (Kind::Repeated, 2)));
    }

    #[test]
    fn overloaded_consumer_never_accumulates_and_reports_skipped_intervals() {
        let mut s = cfr(60, 1);
        let mut produced_slots = 0u64;
        let mut id = 0u64;
        // the consumer only ticks every 100 ms (6 slots) while the source delivers 6 frames per tick interval
        for i in 0..100i64 {
            let t = i * F / 10;
            for j in 0..6 {
                s.push(
                    Rc::new(id),
                    (t - 500_000 + j * 80_000).max(0),
                    (1920, 1080),
                    None,
                    None,
                );
                id += 1;
            }
            let (f, skipped, _) = frames(s.tick(t));
            assert_eq!(
                f.len(),
                1,
                "exactly one frame per call, never a catch-up burst"
            );
            produced_slots += 1 + skipped;
        }
        let st = s.stats();
        assert_eq!(st.emitted_new, 100);
        assert_eq!(st.skipped_slots, 99 * 5);
        assert_eq!(produced_slots, st.emitted_new + st.skipped_slots);
        assert_eq!(
            st.skipped_intervals, 99,
            "the first tick starts at slot 0 without a gap"
        );
        assert_eq!(st.superseded, 500);
        assert!(s.latest.is_some() && Rc::strong_count(&s.latest.as_ref().unwrap().frame) == 1);
    }

    #[test]
    fn duplicates_late_and_reordered_frames_are_rejected_and_counted() {
        let mut s = cfr(60, 1);
        assert!(
            s.push(Rc::new(1), 0, (10, 10), Some(100), Some(1))
                .is_none()
        );
        assert!(
            s.push(Rc::new(2), 10, (10, 10), Some(110), Some(1))
                .is_some(),
            "same sequence number"
        );
        assert!(
            s.push(Rc::new(3), 20, (10, 10), Some(90), Some(2))
                .is_some(),
            "older source timestamp"
        );
        assert!(
            s.push(Rc::new(4), 30, (10, 10), Some(120), Some(3))
                .is_none()
        );
        let st = s.stats();
        assert_eq!(
            (
                st.pushed,
                st.duplicate_deliveries,
                st.late_dropped,
                st.superseded
            ),
            (2, 1, 1, 1)
        );
    }

    #[test]
    fn no_first_frame_means_no_output_and_no_invented_frames() {
        let mut s = cfr(60, 1);
        for k in 0..100 {
            assert!(s.tick((k * F + 59) / 60).is_empty());
        }
        assert_eq!(s.stats().ticks_waiting_for_first_frame, 100);
        assert_eq!(s.stats().emitted_new + s.stats().emitted_repeated, 0);
        assert!(s.next_deadline().is_none());
    }

    #[test]
    fn resize_is_flagged_once_per_change() {
        let mut s = cfr(60, 1);
        let sizes = [
            (1920, 1080),
            (1920, 1080),
            (1280, 720),
            (1280, 720),
            (960, 540),
        ];
        let mut flags = Vec::new();
        for (i, sz) in sizes.iter().enumerate() {
            let t = (i as i64 * F + 59) / 60;
            s.push(Rc::new(i as u64), t, *sz, None, None);
            let (f, _, _) = frames(s.tick(t));
            flags.push(f[0].size_changed);
        }
        assert_eq!(flags, [false, false, true, false, true]);
        assert_eq!(s.stats().size_changes, 2);
    }

    #[test]
    fn end_and_cancel_are_idempotent_and_final() {
        let mut s = cfr(60, 1);
        s.push(Rc::new(1), 0, (10, 10), None, None);
        let _ = s.tick(0);
        s.finish(EndReason::SourceClosed);
        s.finish(EndReason::Cancelled); // first reason wins
        let (f, _, end) = frames(s.tick(F));
        assert!(f.is_empty());
        assert_eq!(end, Some(EndReason::SourceClosed));
        assert!(s.tick(2 * F).is_empty(), "Ended is reported exactly once");
        assert!(s.push(Rc::new(2), 3 * F, (10, 10), None, None).is_some());
        assert_eq!(s.stats().pushed_after_end, 1);
        assert!(s.next_deadline().is_none());
        assert!(
            s.latest.is_none(),
            "the frame reference is released at the end"
        );
    }

    #[test]
    fn cancel_before_the_first_frame() {
        let mut s = cfr(30, 1);
        s.finish(EndReason::Cancelled);
        let (f, _, end) = frames(s.tick(0));
        assert!(f.is_empty());
        assert_eq!(end, Some(EndReason::Cancelled));
    }

    #[test]
    fn rational_rate_is_exact_and_timestamps_strictly_increase() {
        // 60000/1001 over 1001 s must give exactly 60000 slots; pts must be strictly increasing and exact.
        let mut s = cfr(60_000, 1001);
        s.push(Rc::new(0), 0, (10, 10), None, None);
        let mut last_pts: Option<u64> = None;
        let mut n = 0u64;
        let mut k = 0u64;
        loop {
            let t = s.slot_ticks(k);
            if t >= 1001 * F {
                break;
            }
            let (f, sk, _) = frames(s.tick(t));
            assert_eq!(sk, 0);
            assert_eq!(f[0].slot, k);
            assert_eq!(f[0].pts_ns, k * 1001 * 1_000_000_000 / 60_000);
            if let Some(p) = last_pts {
                assert!(f[0].pts_ns > p);
            }
            last_pts = Some(f[0].pts_ns);
            n += 1;
            k += 1;
        }
        assert_eq!(n, 60_000);
    }

    #[test]
    fn simulated_24_hour_session_has_no_drift_and_constant_memory() {
        let mut s = cfr(60_000, 1001);
        s.push(Rc::new(0), 0, (10, 10), None, None);
        let day = 24 * 3600i64 * F;
        // Number of slots that START inside 24 h at 60000/1001: all k with k*1001/60000 < 86400 s.
        let expected = (86_400u128 * 60_000).div_ceil(1001) as u64;
        // Sample the timeline sparsely (every 997th slot, ticks arrive late by up to one slot -> reported as skipped) and
        // check the exact slot index and exact pts of what is emitted, plus the boundary slots.
        let mut k = 0u64;
        let mut emitted = 0u64;
        while k < expected {
            let t = s.slot_ticks(k);
            let (f, sk, _) = frames(s.tick(t));
            assert_eq!(f.len(), 1);
            assert_eq!(f[0].slot, k);
            assert_eq!(f[0].pts_ns, k * 1001 * 1_000_000_000 / 60_000);
            assert_eq!(
                sk,
                if k == 0 { 0 } else { 996 },
                "the 996 slots between samples are reported, not replayed"
            );
            emitted += 1;
            k += 997;
        }
        assert!(emitted > 5000);
        assert!(
            s.slot_ticks(expected - 1) < day,
            "last slot starts inside the day"
        );
        assert!(
            s.slot_ticks(expected) >= day,
            "the next slot would start after the day"
        );
        assert_eq!(s.slot_at(day - 1), Some(expected - 1));
        assert_eq!(
            s.slot_pts_ns(expected - 1),
            (expected - 1) * 1001 * 1_000_000_000 / 60_000
        );
    }

    #[test]
    fn vfr_emits_each_new_frame_once_with_its_own_time() {
        let mut s: Scheduler<u64> = Scheduler::new(SchedConfig {
            rate: Rate { num: 60, den: 1 },
            qpc_freq: F,
            policy: Policy::Vfr,
        });
        s.push(Rc::new(1), 1000, (10, 10), None, None);
        let (f, _, _) = frames(s.tick(5000));
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].kind, Kind::New);
        assert_eq!(f[0].pts_ns, 0);
        assert!(frames(s.tick(9000)).0.is_empty(), "no repeat in VFR");
        s.push(Rc::new(2), 1000 + F / 2, (10, 10), None, None);
        let (f, _, _) = frames(s.tick(1000 + F));
        assert_eq!(f[0].pts_ns, 500_000_000);
        assert!(s.next_deadline().is_none());
    }

    #[test]
    fn zero_arguments_cannot_divide_by_zero() {
        let mut s: Scheduler<u64> = Scheduler::new(SchedConfig {
            rate: Rate { num: 0, den: 0 },
            qpc_freq: 0,
            policy: Policy::Cfr,
        });
        s.push(Rc::new(1), 0, (1, 1), None, None);
        assert_eq!(frames(s.tick(10)).0.len(), 1);
    }

    #[test]
    fn age_is_reported_and_may_be_negative() {
        let mut s = cfr(60, 1);
        s.push(Rc::new(1), 100, (1, 1), None, None); // origin = 100
        let (f, _, _) = frames(s.tick(100));
        assert_eq!(f[0].age_ticks, 0);
        let slot1 = 100 + s.slot_ticks(1);
        s.push(Rc::new(2), slot1 + 500, (1, 1), None, None); // arrives 500 ticks AFTER slot 1 started
        let (f, _, _) = frames(s.tick(slot1 + 600));
        assert_eq!(f[0].slot, 1);
        assert_eq!(f[0].age_ticks, -500);
    }
}
