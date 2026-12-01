//! A04R2 — correctness of a static image and of the output timeline (Task 005). EXPERIMENTAL, offline analysis.
//!
//! PRE-REGISTERED RULES (written before the Task 005 measurements; the historical A04R FAIL — max repeat run — is kept):
//!
//! * the phases are taken from the SOURCE log, not from nominal durations: the static phase is the single longest gap
//!   (>= [`MIN_STATIC_GAP_MS`]) between two consecutive presents; `S` is the id presented last before it, `T_s` its
//!   present time, `T_r` the present time of the first frame after the gap;
//! * a slot belongs to the phase that contains its START (QPC): `A1 [.., T_s)`, `TR1 [T_s, T_s+1s)`, `ST [T_s+1s, T_r)`,
//!   `TR2 [T_r, T_r+1s)`, `A2 [T_r+1s, ..)`; the 1 s transition windows are REPORTED but not judged ([`TRANSITION_MS`]);
//! * the expected number of slots of a phase is computed from the exact slot timeline (`start(k) = t0 + ceil(k·den·f/num)`);
//! * judged: in `ST` every selected id equals `S`; in `A1` and `A2` ids never decrease, `A1` ids are at most `S` and `A2`
//!   ids exceed `S`; in `A1` and `A2` at least [`MIN_NEW_SHARE`] of the slots carry a not-yet-selected frame; no phase has
//!   skipped slots; delivered plus skipped slots equal the expected count of every phase; every slot index appears exactly
//!   once; PTS strictly increase and equal `floor(k·den·1e9/num)`; the return to animation shows a newer id inside `TR2`;
//! * every reported counter is checked against the size of its own population and may never exceed it.
//!
//! Synthetic ids are a TEST aid; nothing here is part of the normal capture path.

use std::collections::HashSet;

use mf_harness::json::Json;

/// Minimum gap between two presents that counts as the static phase.
pub const MIN_STATIC_GAP_MS: f64 = 250.0;
/// Length of the transition windows after a change of the image.
pub const TRANSITION_MS: f64 = 1000.0;
/// Minimum share of `New` slots in the animated phases.
pub const MIN_NEW_SHARE: f64 = 0.98;

/// One presented source frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceFrame {
    /// Synthetic id.
    pub id: u32,
    /// QPC after `Present`.
    pub t_present: i64,
}

/// One record of the slot log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotRec {
    /// A selected frame for a slot.
    Frame {
        /// Slot index.
        slot: u64,
        /// PTS in ns.
        pts_ns: u64,
        /// QPC of the slot start (as the scheduler computed it).
        start_qpc: i64,
        /// `true` = `Kind::New`, `false` = `Kind::Repeated`.
        new: bool,
        /// Decoded synthetic id.
        id: Option<u32>,
        /// QPC ticks between the frame's arrival and the slot start (negative: the frame arrived after the slot start).
        age_ticks: i64,
    },
    /// A reported run of skipped slots.
    Skipped {
        /// First skipped slot.
        first: u64,
        /// Count.
        count: u64,
    },
}

/// Timeline parameters.
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// QPC frequency.
    pub freq: i64,
    /// Rate numerator.
    pub num: u32,
    /// Rate denominator.
    pub den: u32,
}

/// Parses the source log (`frame_id,t_gen_qpc,t_present_qpc`; `#` lines and the header are ignored).
#[must_use]
pub fn parse_source_log(text: &str) -> Vec<SourceFrame> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.starts_with("frame_id"))
        .filter_map(|l| {
            let mut it = l.split(',');
            let id = it.next()?.trim().parse().ok()?;
            let _gen: i64 = it.next()?.trim().parse().ok()?;
            let t_present = it.next()?.trim().parse().ok()?;
            Some(SourceFrame { id, t_present })
        })
        .collect()
}

/// Parses the slot log (`rec,slot,pts_ns,slot_start_qpc,kind,id,aux`).
#[must_use]
pub fn parse_slot_log(text: &str) -> Vec<SlotRec> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            if f.len() != 7 {
                return None;
            }
            match f[0] {
                "F" => Some(SlotRec::Frame {
                    slot: f[1].parse().ok()?,
                    pts_ns: f[2].parse().ok()?,
                    start_qpc: f[3].parse().ok()?,
                    new: f[4] == "N",
                    id: f[5].parse().ok(),
                    age_ticks: f[6].parse().unwrap_or(0),
                }),
                "S" => Some(SlotRec::Skipped {
                    first: f[1].parse().ok()?,
                    count: f[6].parse().ok()?,
                }),
                _ => None,
            }
        })
        .collect()
}

/// Parses the API delivery log (`arrival_qpc,system_relative_qpc,frame_id,...`) into `(arrival_qpc, id)`.
#[must_use]
pub fn parse_frame_log(text: &str) -> Vec<(i64, Option<u32>)> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let mut it = l.split(',');
            let a: i64 = it.next()?.parse().ok()?;
            let _s = it.next()?;
            let id = it.next()?.parse().ok();
            Some((a, id))
        })
        .collect()
}

/// Start of slot `k` in QPC ticks given the start of slot 0 (same integer arithmetic as the scheduler).
#[must_use]
pub fn slot_start(t0: i64, k: u64, p: Params) -> i64 {
    let num = u128::from(p.num);
    let ticks = (u128::from(k) * u128::from(p.den) * p.freq as u128).div_ceil(num);
    t0 + ticks as i64
}

/// Exact PTS of slot `k` in nanoseconds.
#[must_use]
pub fn slot_pts_ns(k: u64, p: Params) -> u64 {
    (u128::from(k) * u128::from(p.den) * 1_000_000_000 / u128::from(p.num)) as u64
}

/// One judged condition.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// Name.
    pub name: String,
    /// Passed.
    pub ok: bool,
    /// Measured values.
    pub detail: String,
}

/// Counters of one phase (each with its own population in the field name or doc).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhaseStats {
    /// Slot indices whose start lies inside the phase (population of everything below).
    pub expected_slots: u64,
    /// Slots that received a frame.
    pub delivered: u64,
    /// Skipped slots.
    pub skipped: u64,
    /// Delivered slots with `Kind::New` (frames selected by the scheduler for the first time).
    pub selected_new: u64,
    /// Delivered slots with `Kind::Repeated` (the last texture reused).
    pub reused_last_texture: u64,
    /// Delivered slots whose id equals the id of the previous delivered slot (population: delivered slots).
    pub same_id_as_previous_slot: u64,
    /// Delivered slots with an id different from the expected one (static phase) or going backwards (animated phases).
    pub wrong_id: u64,
    /// Delivered slots without a decodable id.
    pub undecodable: u64,
    /// API deliveries whose arrival lies inside the phase (population of the next counter).
    pub api_deliveries: u64,
    /// API deliveries carrying a source id that had been delivered before (population: `api_deliveries`).
    pub api_repeated_source_ids: u64,
}

/// Full result of the analysis.
#[derive(Debug, Clone)]
pub struct Report {
    /// Phase names in order.
    pub phases: Vec<(&'static str, PhaseStats)>,
    /// All judged conditions.
    pub checks: Vec<Check>,
    /// The static content id `S`.
    pub static_id: u32,
    /// Measured static-phase length in seconds (`T_r - T_s`).
    pub static_phase_s: f64,
    /// Number of gaps >= [`MIN_STATIC_GAP_MS`] in the source log.
    pub gaps_over_threshold: usize,
    /// Slots (all phases) whose id equals the previous slot's id, and its decomposition.
    pub same_id_total: u64,
    /// Delivered slots in total.
    pub delivered_total: u64,
    /// Skipped slots in total, longest run of consecutive skipped slots and the frame-age drift (A04R3).
    pub skipped: (u64, u64, Option<f64>),
}

impl Report {
    /// Passed iff every check passed.
    #[must_use]
    pub fn ok(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.ok)
    }

    /// JSON for the evidence files.
    #[must_use]
    pub fn to_json(&self) -> Json {
        let phases = self
            .phases
            .iter()
            .map(|(n, s)| {
                Json::obj([
                    ("phase", Json::str(*n)),
                    ("expected_slots", Json::UInt(s.expected_slots)),
                    ("delivered_slots", Json::UInt(s.delivered)),
                    ("skipped_slots", Json::UInt(s.skipped)),
                    ("selected_new_frames", Json::UInt(s.selected_new)),
                    ("reused_last_texture", Json::UInt(s.reused_last_texture)),
                    (
                        "same_id_as_previous_slot",
                        Json::UInt(s.same_id_as_previous_slot),
                    ),
                    ("wrong_id_slots", Json::UInt(s.wrong_id)),
                    ("undecodable_slots", Json::UInt(s.undecodable)),
                    ("api_deliveries", Json::UInt(s.api_deliveries)),
                    (
                        "api_repeated_source_ids",
                        Json::UInt(s.api_repeated_source_ids),
                    ),
                ])
            })
            .collect();
        Json::obj([
            (
                "verdict",
                Json::str(if self.ok() { "PASS" } else { "FAIL" }),
            ),
            ("static_id", Json::UInt(u64::from(self.static_id))),
            ("static_phase_s", Json::Num(self.static_phase_s)),
            (
                "gaps_over_threshold",
                Json::UInt(self.gaps_over_threshold as u64),
            ),
            ("transition_ms", Json::Num(TRANSITION_MS)),
            ("delivered_slots_total", Json::UInt(self.delivered_total)),
            (
                "same_id_as_previous_slot_total",
                Json::UInt(self.same_id_total),
            ),
            ("skipped_slots_total", Json::UInt(self.skipped.0)),
            ("longest_skipped_run", Json::UInt(self.skipped.1)),
            ("frame_age_drift_ms", Json::opt(self.skipped.2)),
            ("phases", Json::Arr(phases)),
            (
                "checks",
                Json::Arr(
                    self.checks
                        .iter()
                        .map(|c| {
                            Json::obj([
                                ("name", Json::str(c.name.clone())),
                                ("ok", Json::Bool(c.ok)),
                                ("detail", Json::str(c.detail.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
}

const NAMES: [&str; 5] = ["A1_animated", "TR1", "ST_static", "TR2", "A2_animated"];

/// How skipped slots are judged. [`SkipPolicy::STRICT`] is the A04R2 rule (no skipped slot in any judged phase);
/// [`SkipPolicy::A04R3`] is the rule approved by the coordinator for a normal, not overloaded run (Task 006): at most
/// 0.1 % of the slots skipped in total, never more than two consecutive skipped slots, and no growing drift of the
/// output timeline (slot QPC span = PTS span within 1 ms; the frame age is reported, not judged: two free-running clocks beat).
/// Skipped scheduler slots are NOT lost source frames: the source is judged by the capture ratio (A03F).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkipPolicy {
    /// Maximum share of skipped slots among all slots (0 = none allowed).
    pub max_fraction: f64,
    /// Maximum number of consecutive skipped slots.
    pub max_run: u64,
    /// Maximum absolute drift of the median frame age in milliseconds (`None` = not judged).
    pub max_age_drift_ms: Option<f64>,
}

impl SkipPolicy {
    /// A04R2: no skipped slots in the judged phases.
    pub const STRICT: Self = Self {
        max_fraction: 0.0,
        max_run: 0,
        max_age_drift_ms: None,
    };
    /// A04R3 (Task 006, registered before the measurement). The frame age is REPORTED but not judged: the source and the
    /// slot grid are two free-running 60 Hz clocks, so the age of the newest frame beats slowly between 0 and one period
    /// (a shakedown run showed a 3.5 ms median shift within 30 s that is no defect). "No growing drift" is judged on the
    /// OUTPUT timeline: the QPC span of the slots must equal the PTS span (<= 1 ms) in addition to the exact formulas.
    pub const A04R3: Self = Self {
        max_fraction: 0.001,
        max_run: 2,
        max_age_drift_ms: None,
    };
}

/// A04R2 analysis (strict skipped-slot rule).
pub fn analyze(
    src: &[SourceFrame],
    slots: &[SlotRec],
    deliveries: &[(i64, Option<u32>)],
    p: Params,
) -> Result<Report, String> {
    analyze_with(src, slots, deliveries, p, SkipPolicy::STRICT)
}

/// Runs the analysis. `Err` = the logs cannot be interpreted (no static phase, no slots, inconsistent timeline).
#[allow(clippy::too_many_lines)] // one linear analysis with many named checks
pub fn analyze_with(
    src: &[SourceFrame],
    slots: &[SlotRec],
    deliveries: &[(i64, Option<u32>)],
    p: Params,
    policy: SkipPolicy,
) -> Result<Report, String> {
    if src.len() < 10 {
        return Err("source log has fewer than 10 frames".into());
    }
    if slots.is_empty() {
        return Err("slot log is empty".into());
    }
    // ---- phases from the source log
    let gap_min = (MIN_STATIC_GAP_MS * p.freq as f64 / 1000.0) as i64;
    let mut best: Option<(usize, i64)> = None;
    let mut over = 0usize;
    for i in 0..src.len() - 1 {
        let g = src[i + 1].t_present - src[i].t_present;
        if g >= gap_min {
            over += 1;
        }
        if best.is_none_or(|(_, bg)| g > bg) {
            best = Some((i, g));
        }
    }
    let (gi, gap) = best.ok_or("no gaps")?;
    if gap < gap_min {
        return Err(format!(
            "no static phase: the longest gap between presents is {:.1} ms (< {MIN_STATIC_GAP_MS} ms)",
            gap as f64 * 1000.0 / p.freq as f64
        ));
    }
    let s_id = src[gi].id;
    let (t_s, t_r) = (src[gi].t_present, src[gi + 1].t_present);
    let tr = (TRANSITION_MS * p.freq as f64 / 1000.0) as i64;
    let bounds = [t_s, t_s + tr, t_r, t_r + tr]; // phase i = [bounds[i-1], bounds[i])
    let phase_of = |q: i64| bounds.iter().take_while(|b| q >= **b).count();

    // ---- slot timeline
    let first_frame = slots
        .iter()
        .find_map(|r| match r {
            SlotRec::Frame {
                slot, start_qpc, ..
            } => Some((*slot, *start_qpc)),
            SlotRec::Skipped { .. } => None,
        })
        .ok_or("slot log has no delivered frame")?;
    let t0 = first_frame.1
        - (u128::from(first_frame.0) * u128::from(p.den) * p.freq as u128)
            .div_ceil(u128::from(p.num)) as i64;
    let mut checks: Vec<Check> = Vec::new();
    let mut ph: Vec<PhaseStats> = vec![PhaseStats::default(); 5];
    let mut seen_slots: HashSet<u64> = HashSet::new();
    let mut dup_slot_rows = 0u64;
    let (mut timeline_bad, mut pts_bad, mut pts_nonmono) = (0u64, 0u64, 0u64);
    let mut last_pts: Option<u64> = None;
    let mut prev_id: Option<u32> = None;
    let mut last_id_in_animated: [Option<u32>; 5] = [None; 5];
    let (mut first_slot, mut last_slot) = (u64::MAX, 0u64);
    let mut return_seen = false;
    let mut skipped_runs: Vec<(u64, u64)> = Vec::new();
    let mut first_row: Option<(i64, u64)> = None;
    let mut last_row: Option<(i64, u64)> = None;
    let mut new_ages: Vec<i64> = Vec::new();
    for r in slots {
        match *r {
            SlotRec::Frame {
                slot,
                pts_ns,
                start_qpc,
                new,
                id,
                age_ticks,
            } => {
                if new {
                    new_ages.push(age_ticks);
                }
                first_row.get_or_insert((start_qpc, pts_ns));
                last_row = Some((start_qpc, pts_ns));
                first_slot = first_slot.min(slot);
                last_slot = last_slot.max(slot);
                if !seen_slots.insert(slot) {
                    dup_slot_rows += 1;
                }
                if slot_start(t0, slot, p) != start_qpc {
                    timeline_bad += 1;
                }
                if pts_ns != slot_pts_ns(slot, p) {
                    pts_bad += 1;
                }
                if last_pts.is_some_and(|l| pts_ns <= l) {
                    pts_nonmono += 1;
                }
                last_pts = Some(pts_ns);
                let i = phase_of(start_qpc);
                let s = &mut ph[i];
                s.delivered += 1;
                if new {
                    s.selected_new += 1;
                } else {
                    s.reused_last_texture += 1;
                }
                match id {
                    None => s.undecodable += 1,
                    Some(v) => {
                        if prev_id == Some(v) {
                            s.same_id_as_previous_slot += 1;
                        }
                        prev_id = Some(v);
                        match i {
                            2 if v != s_id => s.wrong_id += 1,
                            0 if v > s_id => s.wrong_id += 1,
                            4 if v <= s_id => s.wrong_id += 1,
                            _ => {}
                        }
                        if matches!(i, 0 | 4) {
                            if last_id_in_animated[i].is_some_and(|l| v < l) {
                                s.wrong_id += 1;
                            }
                            last_id_in_animated[i] = Some(v);
                        }
                        if i == 3 && v > s_id {
                            return_seen = true;
                        }
                    }
                }
            }
            SlotRec::Skipped { first, count } => {
                if count > 5_000_000 {
                    return Err("implausible skipped run".into());
                }
                first_slot = first_slot.min(first);
                last_slot = last_slot.max(first + count.saturating_sub(1));
                skipped_runs.push((first, count));
                for k in first..first + count {
                    if !seen_slots.insert(k) {
                        dup_slot_rows += 1;
                    }
                    ph[phase_of(slot_start(t0, k, p))].skipped += 1;
                }
            }
        }
    }
    // expected slots per phase: every index between the first and the last observed slot
    let mut covered_missing = 0u64;
    for k in first_slot..=last_slot {
        ph[phase_of(slot_start(t0, k, p))].expected_slots += 1;
        if !seen_slots.contains(&k) {
            covered_missing += 1;
        }
    }
    // API deliveries
    let mut seen_ids: HashSet<u32> = HashSet::new();
    for (arr, id) in deliveries {
        let s = &mut ph[phase_of(*arr)];
        s.api_deliveries += 1;
        if let Some(v) = id
            && !seen_ids.insert(*v)
        {
            s.api_repeated_source_ids += 1;
        }
    }

    // ---- checks
    let mut add = |name: &str, ok: bool, detail: String| {
        checks.push(Check {
            name: name.into(),
            ok,
            detail,
        });
    };
    add(
        "slot_timeline_matches_exact_formula",
        timeline_bad == 0,
        format!("{timeline_bad} rows differ from t0 + ceil(k*den*f/num)"),
    );
    add(
        "pts_exact_and_strictly_increasing",
        pts_bad == 0 && pts_nonmono == 0,
        format!("{pts_bad} PTS differ from floor(k*den*1e9/num); {pts_nonmono} not increasing"),
    );
    add(
        "every_slot_appears_exactly_once",
        covered_missing == 0 && dup_slot_rows == 0,
        format!(
            "slots {first_slot}..={last_slot}: {covered_missing} missing, {dup_slot_rows} duplicated rows"
        ),
    );
    for (i, n) in NAMES.iter().enumerate() {
        let s = &ph[i];
        add(
            &format!("{n}: delivered+skipped == expected"),
            s.delivered + s.skipped == s.expected_slots,
            format!("{} + {} vs {}", s.delivered, s.skipped, s.expected_slots),
        );
        add(
            &format!("{n}: counters within their populations"),
            s.selected_new + s.reused_last_texture == s.delivered
                && s.same_id_as_previous_slot <= s.delivered
                && s.api_repeated_source_ids <= s.api_deliveries
                && s.wrong_id <= s.delivered
                && s.undecodable <= s.delivered,
            format!(
                "new {} + reused {} = delivered {}; same_id {} <= {}; api_repeats {} <= {}",
                s.selected_new,
                s.reused_last_texture,
                s.delivered,
                s.same_id_as_previous_slot,
                s.delivered,
                s.api_repeated_source_ids,
                s.api_deliveries
            ),
        );
    }
    // consecutive skipped slots: adjacent reported intervals are merged
    skipped_runs.sort_unstable();
    let mut max_run = 0u64;
    let mut cur: Option<(u64, u64)> = None;
    for (f, c) in &skipped_runs {
        cur = match cur {
            Some((cf, cc)) if *f == cf + cc => Some((cf, cc + c)),
            Some((_, cc)) => {
                max_run = max_run.max(cc);
                Some((*f, *c))
            }
            None => Some((*f, *c)),
        };
    }
    if let Some((_, cc)) = cur {
        max_run = max_run.max(cc);
    }
    let skipped_total: u64 = ph.iter().map(|s| s.skipped).sum();
    let slots_total: u64 = ph.iter().map(|s| s.expected_slots).sum();
    if policy == SkipPolicy::STRICT {
        for &i in &[0usize, 2, 4] {
            let s = &ph[i];
            add(
                &format!("{}: no skipped slots", NAMES[i]),
                s.skipped == 0,
                format!("{} skipped", s.skipped),
            );
        }
    } else {
        let frac = skipped_total as f64 / slots_total.max(1) as f64;
        add(
            &format!(
                "skipped slots <= {:.3}% of all slots",
                policy.max_fraction * 100.0
            ),
            frac <= policy.max_fraction,
            format!("{skipped_total} of {slots_total} = {:.4}%", frac * 100.0),
        );
        add(
            &format!("consecutive skipped slots <= {}", policy.max_run),
            max_run <= policy.max_run,
            format!("longest run {max_run}"),
        );
    }
    let mut age_drift_ms = None;
    {
        let n = new_ages.len();
        if n >= 100 {
            let fifth = n / 5;
            let med = |v: &[i64]| {
                let mut w = v.to_vec();
                w.sort_unstable();
                w[w.len() / 2] as f64 * 1000.0 / p.freq as f64
            };
            let d = (med(&new_ages[n - fifth..]) - med(&new_ages[..fifth])).abs();
            age_drift_ms = Some(d);
            if let Some(limit) = policy.max_age_drift_ms {
                add(
                    &format!("frame-age drift (median, first vs last fifth) <= {limit} ms"),
                    d <= limit,
                    format!("{d:.3} ms"),
                );
            }
        }
    }
    if policy != SkipPolicy::STRICT
        && let (Some((s0, p0)), Some((s1, p1))) = (first_row, last_row)
    {
        let qpc_ms = (s1 - s0) as f64 * 1000.0 / p.freq as f64;
        let pts_ms = (p1 - p0) as f64 / 1e6;
        add(
            "output timeline drift: slot QPC span equals PTS span (<= 1 ms)",
            (qpc_ms - pts_ms).abs() <= 1.0,
            format!("QPC span {qpc_ms:.3} ms, PTS span {pts_ms:.3} ms"),
        );
    }
    for &i in &[0usize, 2, 4] {
        let s = &ph[i];
        add(
            &format!("{}: ids correct", NAMES[i]),
            s.wrong_id == 0 && s.undecodable == 0 && s.delivered > 0,
            format!(
                "{} wrong, {} undecodable of {} delivered",
                s.wrong_id, s.undecodable, s.delivered
            ),
        );
    }
    for &i in &[0usize, 4] {
        let s = &ph[i];
        let share = s.selected_new as f64 / (s.delivered.max(1)) as f64;
        add(
            &format!("{}: new share >= {MIN_NEW_SHARE}", NAMES[i]),
            share >= MIN_NEW_SHARE,
            format!("{:.4} ({} of {})", share, s.selected_new, s.delivered),
        );
    }
    add(
        "static_phase_has_no_new_source_ids_in_api_deliveries",
        {
            // API deliveries inside ST must all carry S (or nothing decodable): none may carry another id
            let other = deliveries
                .iter()
                .filter(|(a, id)| phase_of(*a) == 2 && id.is_some_and(|v| v != s_id))
                .count();
            other == 0
        },
        "deliveries inside the static window with an id other than S".into(),
    );
    add(
        "return_to_animation_visible_inside_TR2",
        return_seen,
        format!("a selected id > {s_id} exists in the window after the image changed"),
    );
    let delivered_total: u64 = ph.iter().map(|s| s.delivered).sum();
    let same_total: u64 = ph.iter().map(|s| s.same_id_as_previous_slot).sum();
    add(
        "total_counters_within_total_population",
        same_total <= delivered_total,
        format!("same_id_as_previous_slot {same_total} <= delivered {delivered_total}"),
    );

    Ok(Report {
        phases: NAMES.iter().copied().zip(ph).collect(),
        checks,
        static_id: s_id,
        static_phase_s: (t_r - t_s) as f64 / p.freq as f64,
        gaps_over_threshold: over,
        same_id_total: same_total,
        skipped: (skipped_total, max_run, age_drift_ms),
        delivered_total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: i64 = 10_000_000;
    const P: Params = Params {
        freq: F,
        num: 60,
        den: 1,
    };

    /// Ideal chain: a source animating at `fps` for `a1` s, static for `st` s, animating `a2` s; a scheduler that picks
    /// the newest frame presented `lat` ticks before each slot start.
    type Synth = (Vec<SourceFrame>, Vec<SlotRec>, Vec<(i64, Option<u32>)>);

    fn synth(a1: f64, st: f64, a2: f64, lat: i64) -> Synth {
        let period = F / 60;
        let mut src = Vec::new();
        let mut id = 0u32;
        let mut t = 1_000_000i64;
        let push = |t: i64, id: &mut u32, src: &mut Vec<SourceFrame>| {
            src.push(SourceFrame {
                id: *id,
                t_present: t,
            });
            *id += 1;
        };
        let end1 = t + (a1 * F as f64) as i64;
        while t < end1 {
            push(t, &mut id, &mut src);
            t += period;
        }
        t = end1 + (st * F as f64) as i64;
        let end2 = t + (a2 * F as f64) as i64;
        while t < end2 {
            push(t, &mut id, &mut src);
            t += period;
        }
        let t0 = src[0].t_present + 4 * period;
        let total = ((end2 - t0) as f64 / period as f64) as u64 - 5;
        let mut slots = Vec::new();
        let mut last_sel: Option<u32> = None;
        for k in 0..total {
            let start = slot_start(t0, k, P);
            let found = src.iter().rev().find(|f| f.t_present + lat <= start);
            let newest = found.map(|f| f.id);
            let newest_t = found.map_or(start, |f| f.t_present);
            slots.push(SlotRec::Frame {
                slot: k,
                pts_ns: slot_pts_ns(k, P),
                start_qpc: start,
                new: newest != last_sel,
                id: newest,
                age_ticks: start - newest_t,
            });
            last_sel = newest;
        }
        let deliveries = src
            .iter()
            .map(|f| (f.t_present + 40_000, Some(f.id)))
            .collect();
        (src, slots, deliveries)
    }

    #[test]
    fn an_ideal_chain_passes_and_the_counters_decompose() {
        let (s, sl, d) = synth(8.0, 6.0, 8.0, 50_000);
        let r = analyze(&s, &sl, &d, P).expect("analysis");
        assert!(
            r.ok(),
            "{:#?}",
            r.checks.iter().filter(|c| !c.ok).collect::<Vec<_>>()
        );
        let st = &r.phases[2].1;
        assert!(st.expected_slots > 300 && st.delivered == st.expected_slots);
        assert_eq!(st.wrong_id, 0);
        // the static phase reuses the last texture; the animated ones almost never do
        assert!(st.reused_last_texture * 100 >= st.delivered * 99);
        assert!(r.phases[0].1.selected_new * 100 >= r.phases[0].1.delivered * 98);
    }

    #[test]
    fn a_wrong_id_inside_the_static_phase_fails() {
        let (s, mut sl, d) = synth(6.0, 6.0, 6.0, 50_000);
        // corrupt one slot in the middle of the timeline (inside the static phase)
        let mid = sl.len() / 2;
        if let SlotRec::Frame { id, .. } = &mut sl[mid] {
            *id = Some(3);
        }
        let r = analyze(&s, &sl, &d, P).expect("analysis");
        assert!(!r.ok());
        assert!(
            r.checks
                .iter()
                .any(|c| !c.ok && c.name.contains("ids correct"))
        );
    }

    #[test]
    fn a_skipped_slot_and_a_pts_error_are_detected() {
        let (s, mut sl, d) = synth(6.0, 6.0, 6.0, 50_000);
        let k = sl.len() / 4;
        let SlotRec::Frame { slot, .. } = sl[k] else {
            panic!("frame row expected");
        };
        sl[k] = SlotRec::Skipped {
            first: slot,
            count: 1,
        };
        let r = analyze(&s, &sl, &d, P).expect("analysis");
        assert!(!r.ok());
        assert!(
            r.checks
                .iter()
                .any(|c| !c.ok && c.name.contains("no skipped"))
        );
        let (s2, mut sl2, d2) = synth(6.0, 6.0, 6.0, 50_000);
        if let SlotRec::Frame { pts_ns, .. } = &mut sl2[100] {
            *pts_ns += 1;
        }
        assert!(!analyze(&s2, &sl2, &d2, P).expect("analysis").ok());
    }

    #[test]
    fn a04r3_tolerates_isolated_skips_but_not_runs_or_too_many() {
        let (s, mut sl, d) = synth(8.0, 6.0, 8.0, 50_000);
        // strict policy fails with one skipped slot, A04R3 accepts it (1 of ~1400 slots is > 0.1 %, so use a longer run)
        let (s2, mut sl2, d2) = synth(30.0, 20.0, 30.0, 50_000);
        let k = sl2.len() / 4;
        let SlotRec::Frame { slot, .. } = sl2[k] else {
            panic!("frame row expected");
        };
        sl2[k] = SlotRec::Skipped {
            first: slot,
            count: 1,
        };
        assert!(
            !analyze(&s2, &sl2, &d2, P).expect("analysis").ok(),
            "A04R2 stays strict"
        );
        let r = analyze_with(&s2, &sl2, &d2, P, SkipPolicy::A04R3).expect("analysis");
        assert!(
            r.ok(),
            "{:#?}",
            r.checks.iter().filter(|c| !c.ok).collect::<Vec<_>>()
        );
        assert_eq!(r.skipped.0, 1);
        assert_eq!(r.skipped.1, 1);
        // three consecutive skipped slots exceed the run limit even though they stay under 0.1 %
        let mut sl3 = sl2.clone();
        let SlotRec::Frame { slot: s3, .. } = sl3[k + 10] else {
            panic!("frame row expected");
        };
        sl3[k + 10] = SlotRec::Skipped {
            first: s3,
            count: 3,
        };
        sl3.drain(k + 11..k + 13);
        let r3 = analyze_with(&s2, &sl3, &d2, P, SkipPolicy::A04R3).expect("analysis");
        assert!(r3.skipped.1 >= 3, "{:?}", r3.skipped);
        assert!(!r3.ok());
        // too many skipped slots overall (> 0.1 %)
        let mut sl4 = sl2.clone();
        for j in 0..10 {
            let idx = 100 + j * 300;
            let SlotRec::Frame { slot: sj, .. } = sl4[idx] else {
                panic!("frame row expected");
            };
            sl4[idx] = SlotRec::Skipped {
                first: sj,
                count: 1,
            };
        }
        let r4 = analyze_with(&s2, &sl4, &d2, P, SkipPolicy::A04R3).expect("analysis");
        assert!(!r4.ok(), "10 of ~6000 slots is above 0.1 %");
        let _ = (&s, &mut sl, &d);
    }

    #[test]
    fn a04r3_reports_age_drift_but_judges_the_output_timeline_drift() {
        let (s, mut sl, d) = synth(30.0, 20.0, 30.0, 50_000);
        let n = sl.len();
        for (i, r) in sl.iter_mut().enumerate() {
            if let SlotRec::Frame { age_ticks, .. } = r {
                *age_ticks += (i as i64) * 20_000 / n as i64 * 5; // frame age grows by up to ~10 ms: free-running clocks
            }
        }
        let r = analyze_with(&s, &sl, &d, P, SkipPolicy::A04R3).expect("analysis");
        assert!(
            r.ok(),
            "age is reported only: {:?}",
            r.checks.iter().filter(|c| !c.ok).collect::<Vec<_>>()
        );
        assert!(r.skipped.2.is_some_and(|d| d > 3.0), "{:?}", r.skipped);
        // a slot timeline that drifts against QPC (clock error of 0.1 %) is a defect
        let (s2, mut sl2, d2) = synth(30.0, 20.0, 30.0, 50_000);
        for rec in &mut sl2 {
            if let SlotRec::Frame {
                start_qpc, slot, ..
            } = rec
            {
                *start_qpc += (*slot as i64) * 100; // +10 us per slot
            }
        }
        let r2 = analyze_with(&s2, &sl2, &d2, P, SkipPolicy::A04R3).expect("analysis");
        assert!(
            r2.checks
                .iter()
                .any(|c| !c.ok && c.name.contains("timeline"))
        );
    }

    #[test]
    fn a_missing_slot_row_is_a_coverage_failure() {
        let (s, mut sl, d) = synth(6.0, 6.0, 6.0, 50_000);
        sl.remove(200);
        let r = analyze(&s, &sl, &d, P).expect("analysis");
        assert!(!r.ok());
        assert!(
            r.checks
                .iter()
                .any(|c| !c.ok && c.name.contains("exactly_once"))
        );
    }

    #[test]
    fn a_source_without_a_static_phase_is_not_interpretable() {
        let (s, sl, d) = synth(10.0, 0.0, 0.0, 50_000);
        assert!(analyze(&s, &sl, &d, P).is_err());
        assert!(analyze(&[], &sl, &d, P).is_err());
        assert!(analyze(&s, &[], &d, P).is_err());
    }

    #[test]
    fn api_repeats_are_counted_against_their_own_population() {
        let (s, sl, mut d) = synth(6.0, 6.0, 6.0, 50_000);
        // the capture API re-delivers the last animated frame 5 times at the start of the static phase
        let sid = s
            .iter()
            .map(|f| f.id)
            .filter(|i| *i < 360)
            .max()
            .unwrap_or(0);
        let t_s = s.iter().find(|f| f.id == sid).map_or(0, |f| f.t_present);
        for i in 0..5 {
            d.push((t_s + 2_000_000 + i, Some(sid)));
        }
        d.sort_by_key(|x| x.0);
        let r = analyze(&s, &sl, &d, P).expect("analysis");
        let total_rep: u64 = r
            .phases
            .iter()
            .map(|(_, p)| p.api_repeated_source_ids)
            .sum();
        let total_del: u64 = r.phases.iter().map(|(_, p)| p.api_deliveries).sum();
        assert_eq!(total_rep, 5);
        assert_eq!(total_del, d.len() as u64);
        assert!(
            r.ok(),
            "re-deliveries of S inside the window are not an error"
        );
    }

    #[test]
    fn exact_timeline_formulas() {
        // 60000/1001 over 1001 s = exactly 60000 slots
        let p = Params {
            freq: F,
            num: 60_000,
            den: 1001,
        };
        assert_eq!(slot_start(0, 60_000, p), 1001 * F);
        assert_eq!(slot_pts_ns(60_000, p), 1_001_000_000_000);
        assert_eq!(slot_pts_ns(1, P), 16_666_666);
        assert_eq!(slot_start(100, 1, P), 100 + (F + 59) / 60);
    }

    #[test]
    fn log_parsers_skip_headers_and_garbage() {
        let src = parse_source_log(
            "frame_id,t_gen_qpc,t_present_qpc\n0,10,20\n1,30,40\n#close_posted_qpc=5\nbad\n",
        );
        assert_eq!(src.len(), 2);
        assert_eq!(
            src[1],
            SourceFrame {
                id: 1,
                t_present: 40
            }
        );
        let sl = parse_slot_log(
            "rec,slot,pts_ns,slot_start_qpc,kind,id,aux\nF,0,0,100,N,7,12\nS,1,0,200,-,NA,3\nX,1\n",
        );
        assert_eq!(sl.len(), 2);
        assert_eq!(sl[1], SlotRec::Skipped { first: 1, count: 3 });
        let fl = parse_frame_log(
            "arrival_qpc,system_relative_qpc,frame_id\n5,6,9,0,0,0,1,1\n7,8,NA,0\n",
        );
        assert_eq!(fl, vec![(5, Some(9)), (7, None)]);
    }
}
