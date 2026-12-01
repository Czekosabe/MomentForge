//! Pre-registered stability criteria A07R2-A / A07R2-B (Task 005). EXPERIMENTAL.
//!
//! Written BEFORE the Task 005 measurements; the constants below are the registered thresholds and are covered by a test
//! that fails when they change. The historical FAIL of A07R `same-item` (least-squares slope 0.103 > 0.1 caused by ONE
//! two-handle step) is kept untouched; these criteria separate the cases the coordinator named:
//!
//! * one-time warm-up of resources — the first [`WARMUP_CYCLES`] cycles are excluded and the level reached after them is the
//!   baseline;
//! * bounded cache / counter jitter — the excursion above the baseline may be at most [`MAX_EXCURSION`] handles and the
//!   level after the final settle at most [`MAX_FINAL`] above it;
//! * persistent growth — counted as the number of cycles that set a NEW HIGH above every earlier judged level
//!   ([`MAX_NEW_HIGHS`]): one step (even reached in two rises) is at most two new highs, a steady increase of one handle
//!   per ~10 cycles or faster produces three or more. (A first design used the Theil–Sen slope for this; its own unit test
//!   showed that a step in the MIDDLE of the series yields a non-zero median slope, so it cannot separate a step from a
//!   trend and is only REPORTED for the total handle count);
//! * ALPC ports specifically — the final count must not exceed the baseline and the Theil–Sen slope (robust against a short
//!   transient) must not exceed [`MAX_TREND_ALPC`].
//!
//! Limits of the method (stated, not hidden): growth slower than about two handles per judged window cannot be told from a
//! single step; it is bounded by the final-level criterion (<= baseline + 2) and would need a longer run to resolve.

/// Cycles excluded from the judgement; the level after them is the baseline.
pub const WARMUP_CYCLES: usize = 5;
/// Maximum handles above the baseline at any cycle after the warm-up.
pub const MAX_EXCURSION: f64 = 4.0;
/// Maximum handles above the baseline after the final settle.
pub const MAX_FINAL: f64 = 2.0;
/// Maximum number of cycles that set a new high of the total handle count above the baseline window.
pub const MAX_NEW_HIGHS: usize = 2;
/// Maximum Theil–Sen slope of the ALPC port count (ports per cycle).
pub const MAX_TREND_ALPC: f64 = 0.01;
/// Minimum number of judged cycles after the warm-up.
pub const MIN_JUDGED_CYCLES: usize = 8;

/// One named check with its measured detail.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// Check name.
    pub name: &'static str,
    /// Passed.
    pub ok: bool,
    /// Measured values.
    pub detail: String,
}

/// Median of all pairwise slopes `(y_j - y_i) / (j - i)`; 0 for fewer than two points.
#[must_use]
pub fn theil_sen(ys: &[f64]) -> f64 {
    let mut s = Vec::new();
    for i in 0..ys.len() {
        for j in i + 1..ys.len() {
            s.push((ys[j] - ys[i]) / (j - i) as f64);
        }
    }
    if s.is_empty() {
        return 0.0;
    }
    s.sort_by(f64::total_cmp);
    let m = s.len() / 2;
    if s.len() % 2 == 1 {
        s[m]
    } else {
        (s[m - 1] + s[m]) / 2.0
    }
}

/// Number of entries of `judged` that exceed `baseline` and every earlier entry of `judged`.
#[must_use]
pub fn new_highs(baseline: f64, judged: &[f64]) -> usize {
    let mut top = baseline;
    let mut n = 0;
    for v in judged {
        if *v > top {
            n += 1;
            top = *v;
        }
    }
    n
}

/// Measured series of one run (index = cycle).
#[derive(Debug, Clone)]
pub struct Series<'a> {
    /// Total handle count after each cycle.
    pub handles: &'a [f64],
    /// ALPC port count after each cycle.
    pub alpc: &'a [f64],
    /// Total handle count after the final settle.
    pub final_handles: f64,
    /// ALPC port count after the final settle.
    pub final_alpc: f64,
}

/// Evaluates the registered handle/ALPC criteria of one run; every check is returned (none is skipped).
#[must_use]
pub fn evaluate(s: &Series<'_>) -> Vec<Check> {
    let w = WARMUP_CYCLES;
    let mut out = Vec::new();
    let enough = s.handles.len() >= w + MIN_JUDGED_CYCLES && s.alpc.len() == s.handles.len();
    out.push(Check {
        name: "enough_cycles",
        ok: enough,
        detail: format!(
            "{} cycles, {} ALPC samples, need >= {} after {} warm-up",
            s.handles.len(),
            s.alpc.len(),
            MIN_JUDGED_CYCLES,
            w
        ),
    });
    if !enough {
        return out;
    }
    let base = s.handles[w - 1];
    let judged = &s.handles[w..];
    let excursion = judged.iter().map(|h| h - base).fold(f64::MIN, f64::max);
    out.push(Check {
        name: "handle_excursion_vs_baseline",
        ok: excursion <= MAX_EXCURSION,
        detail: format!("baseline {base}, max excursion {excursion} (limit {MAX_EXCURSION})"),
    });
    let fin = s.final_handles - base;
    out.push(Check {
        name: "handle_final_vs_baseline",
        ok: fin <= MAX_FINAL,
        detail: format!(
            "final {} = baseline {base} {fin:+} (limit +{MAX_FINAL})",
            s.final_handles
        ),
    });
    let highs = new_highs(base, judged);
    out.push(Check {
        name: "handle_new_highs",
        ok: highs <= MAX_NEW_HIGHS,
        detail: format!(
            "{highs} cycles set a new high (limit {MAX_NEW_HIGHS}); Theil-Sen {:.4}/cycle and least-squares {:.4}/cycle are reported, not judged",
            theil_sen(&s.handles[w - 1..]),
            crate::lifecycle::slope(&s.handles[w..])
        ),
    });
    let abase = s.alpc[w - 1];
    let ts_a = theil_sen(&s.alpc[w - 1..]);
    out.push(Check {
        name: "alpc_trend_theil_sen",
        ok: ts_a <= MAX_TREND_ALPC,
        detail: format!("{ts_a:.4} ports/cycle (limit {MAX_TREND_ALPC})"),
    });
    out.push(Check {
        name: "alpc_final_not_above_baseline",
        ok: s.final_alpc <= abase,
        detail: format!("baseline {abase}, final {}", s.final_alpc),
    });
    out
}

/// True when every check passed.
#[must_use]
pub fn all_ok(checks: &[Check]) -> bool {
    !checks.is_empty() && checks.iter().all(|c| c.ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(h: &[f64], a: &[f64], fh: f64, fa: f64) -> Vec<Check> {
        evaluate(&Series {
            handles: h,
            alpc: a,
            final_handles: fh,
            final_alpc: fa,
        })
    }

    fn failed(c: &[Check]) -> Vec<&'static str> {
        c.iter().filter(|x| !x.ok).map(|x| x.name).collect()
    }

    #[test]
    fn registered_thresholds_are_the_ones_written_before_the_measurement() {
        assert_eq!(WARMUP_CYCLES, 5);
        assert!((MAX_EXCURSION - 4.0).abs() < f64::EPSILON);
        assert!((MAX_FINAL - 2.0).abs() < f64::EPSILON);
        assert_eq!(MAX_NEW_HIGHS, 2);
        assert!((MAX_TREND_ALPC - 0.01).abs() < f64::EPSILON);
        assert_eq!(MIN_JUDGED_CYCLES, 8);
    }

    #[test]
    fn why_theil_sen_is_not_used_for_the_total_handle_count() {
        // The Task 004 case: one +2 step in the middle of 40 cycles. Both slope estimators see a trend of ~0.05..0.06
        // per cycle (the median of all pairwise slopes is positive because ~half of the pairs straddle the step).
        let step: Vec<f64> = (0..40)
            .map(|i| if i < 18 { 189.0 } else { 191.0 })
            .collect();
        assert!(crate::lifecycle::slope(&step) > 0.05);
        assert!(theil_sen(&step) > 0.05);
        // a step near the start or the end is invisible to it
        let early: Vec<f64> = (0..40).map(|i| if i < 3 { 189.0 } else { 191.0 }).collect();
        assert_eq!(theil_sen(&early), 0.0);
        assert_eq!(theil_sen(&[1.0]), 0.0);
        assert_eq!(theil_sen(&[]), 0.0);
        let ramp: Vec<f64> = (0..30).map(|i| 100.0 + f64::from(i) * 0.1).collect();
        assert!((theil_sen(&ramp) - 0.1).abs() < 1e-9);
    }

    #[test]
    fn new_highs_counts_records_above_the_baseline_only() {
        assert_eq!(new_highs(10.0, &[10.0, 9.0, 10.0]), 0);
        assert_eq!(new_highs(10.0, &[11.0, 11.0, 10.0, 11.0]), 1);
        assert_eq!(new_highs(10.0, &[11.0, 12.0, 11.0, 13.0]), 3);
        assert_eq!(new_highs(10.0, &[]), 0);
    }

    #[test]
    fn a_stable_run_with_one_transient_step_passes() {
        let h: Vec<f64> = (0..40)
            .map(|i| if i < 18 { 189.0 } else { 191.0 })
            .collect();
        let a = [12.0; 40];
        let c = run(&h, &a, 189.0, 12.0);
        assert!(all_ok(&c), "{c:?}");
        // the same step that stays until the end still passes (+2 is the allowed final level)
        let c = run(&h, &a, 191.0, 12.0);
        assert!(all_ok(&c), "{c:?}");
    }

    #[test]
    fn steady_growth_fails_even_when_the_total_stays_small() {
        // +0.1 handle per cycle: 3.5 handles over 35 cycles stays inside the excursion limit but is a repeated rise
        let h: Vec<f64> = (0..40)
            .map(|i| (150.0 + f64::from(i) * 0.1).floor())
            .collect();
        let a = [12.0; 40];
        let f = failed(&run(&h, &a, h[39], 12.0));
        assert!(f.contains(&"handle_new_highs"), "{f:?}");
    }

    #[test]
    fn alpc_growth_per_cycle_fails() {
        let h = [200.0; 40];
        let a: Vec<f64> = (0..40).map(|i| 12.0 + f64::from(i / 4)).collect();
        let f = failed(&run(&h, &a, 200.0, a[39]));
        assert!(f.contains(&"alpc_trend_theil_sen"), "{f:?}");
        assert!(f.contains(&"alpc_final_not_above_baseline"), "{f:?}");
    }

    #[test]
    fn a_final_level_above_baseline_plus_two_fails() {
        let h = [200.0; 40];
        let a = [12.0; 40];
        let f = failed(&run(&h, &a, 203.0, 12.0));
        assert_eq!(f, vec!["handle_final_vs_baseline"]);
    }

    #[test]
    fn an_excursion_above_baseline_plus_four_fails_even_if_it_recovers() {
        let mut h = [200.0; 40];
        h[20] = 205.0;
        let f = failed(&run(&h, &[12.0; 40], 200.0, 12.0));
        assert_eq!(f, vec!["handle_excursion_vs_baseline"]);
    }

    #[test]
    fn too_few_cycles_never_pass() {
        let h = [200.0; 8];
        let c = run(&h, &[12.0; 8], 200.0, 12.0);
        assert!(!all_ok(&c));
        assert_eq!(c.len(), 1);
        assert!(!all_ok(&[]));
        // the alpc series must have one value per cycle
        assert!(!all_ok(&run(&[200.0; 40], &[12.0; 39], 200.0, 12.0)));
    }
}
