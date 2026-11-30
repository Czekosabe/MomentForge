//! Statistics and trend detection (pure, deterministic, no unsafe).
//!
//! Trend method (pre-registered before the P01-0 measurements, see docs/PERFORMANCE.md §5 and the P01-0 report):
//! * the analysis window starts after an explicit warm-up exclusion (`warmup_s`);
//! * the series is decimated to at most `max_points` by block medians (robust to outliers, bounded cost);
//! * slope = Theil–Sen estimator (median of pairwise slopes; robust, handles irregular spacing);
//! * significance = Mann–Kendall z-score with tie correction;
//! * **persistent growth** = the *tail* of the window (last `tail_fraction` by time) shows a significant
//!   (z ≥ `z_crit`) positive slope of at least `min_slope_per_min` **and** an estimated growth of at least
//!   `min_total_growth` over the tail;
//! * **warm-up then stable** = no persistent growth in the tail, but the tail *level* (10th percentile, i.e. the
//!   lower envelope) is at least `min_total_growth` higher than the head level (the resource rose early and then
//!   stopped). Using the lower envelope keeps alloc/free sawtooth patterns from being mistaken for warm-up.

/// Median of a slice (sorted in place). `None` for an empty slice.
pub fn median_in_place(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        f64::midpoint(v[n / 2 - 1], v[n / 2])
    })
}

/// Linear-interpolated percentile (`p` in 0..=100) of an ascending-sorted slice.
pub fn percentile_sorted(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (p.clamp(0.0, 100.0) / 100.0) * (sorted.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = rank.ceil() as usize;
    let frac = rank - lo as f64;
    Some(sorted[lo] + (sorted[hi] - sorted[lo]) * frac)
}

/// Basic descriptive statistics of a series.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// Number of values.
    pub n: usize,
    /// Minimum.
    pub min: f64,
    /// Maximum.
    pub max: f64,
    /// Arithmetic mean.
    pub mean: f64,
    /// Median.
    pub median: f64,
    /// 95th percentile.
    pub p95: f64,
    /// First value in time order.
    pub first: f64,
    /// Last value in time order.
    pub last: f64,
}

/// Summarises finite values (non-finite values are ignored). `None` if no finite value exists.
pub fn summarize(values: &[f64]) -> Option<Summary> {
    let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    let first = *finite.first()?;
    let last = *finite.last()?;
    let mut sorted = finite.clone();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    Some(Summary {
        n,
        min: sorted[0],
        max: sorted[n - 1],
        mean: finite.iter().sum::<f64>() / n as f64,
        median: percentile_sorted(&sorted, 50.0)?,
        p95: percentile_sorted(&sorted, 95.0)?,
        first,
        last,
    })
}

/// Theil–Sen slope (units of value per unit of time) of `(t, v)` points. O(n²); callers decimate first.
pub fn theil_sen_slope(points: &[(f64, f64)]) -> Option<f64> {
    let n = points.len();
    if n < 2 {
        return None;
    }
    let mut slopes = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..n {
        for j in (i + 1)..n {
            let dt = points[j].0 - points[i].0;
            if dt > 1e-9 {
                slopes.push((points[j].1 - points[i].1) / dt);
            }
        }
    }
    median_in_place(&mut slopes)
}

/// Mann–Kendall z-score of a series in time order (ties corrected). `None` if fewer than 3 values.
pub fn mann_kendall_z(values: &[f64]) -> Option<f64> {
    let n = values.len();
    if n < 3 {
        return None;
    }
    let mut s: i64 = 0;
    for i in 0..n {
        for j in (i + 1)..n {
            s += match values[j].total_cmp(&values[i]) {
                std::cmp::Ordering::Greater => 1,
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
            };
        }
    }
    let nf = n as f64;
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut tie_term = 0.0;
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j + 1 < n && sorted[j + 1] == sorted[i] {
            j += 1;
        }
        let t = (j - i + 1) as f64;
        if t > 1.0 {
            tie_term += t * (t - 1.0) * (2.0 * t + 5.0);
        }
        i = j + 1;
    }
    let var = (nf * (nf - 1.0) * (2.0 * nf + 5.0) - tie_term) / 18.0;
    if var <= 0.0 {
        return Some(0.0);
    }
    let sf = s as f64;
    Some(if s > 0 {
        (sf - 1.0) / var.sqrt()
    } else if s < 0 {
        (sf + 1.0) / var.sqrt()
    } else {
        0.0
    })
}

/// Reduces `points` to at most `max_points` by block medians (time = block mean).
pub fn decimate(points: &[(f64, f64)], max_points: usize) -> Vec<(f64, f64)> {
    let n = points.len();
    let max_points = max_points.max(1);
    if n <= max_points {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(max_points);
    for b in 0..max_points {
        let lo = b * n / max_points;
        let hi = ((b + 1) * n / max_points).max(lo + 1).min(n);
        let block = &points[lo..hi];
        let t = block.iter().map(|p| p.0).sum::<f64>() / block.len() as f64;
        let mut vals: Vec<f64> = block.iter().map(|p| p.1).collect();
        if let Some(m) = median_in_place(&mut vals) {
            out.push((t, m));
        }
    }
    out
}

/// Parameters of the trend classification. All values are in the units of the analysed series.
#[derive(Debug, Clone, PartialEq)]
pub struct TrendParams {
    /// Samples with `t < warmup_s` are excluded (explicit warm-up exclusion).
    pub warmup_s: f64,
    /// Fraction of the window (by time) used as the *tail*.
    pub tail_fraction: f64,
    /// Minimum number of samples in the window.
    pub min_samples: usize,
    /// Minimum window length in seconds.
    pub min_window_s: f64,
    /// Mann–Kendall z threshold (3.0 ≈ one-sided p ≈ 0.0013).
    pub z_crit: f64,
    /// Minimum slope per minute to call growth.
    pub min_slope_per_min: f64,
    /// Minimum estimated growth over the tail to call growth (also the minimum head→tail rise for warm-up).
    pub min_total_growth: f64,
    /// Maximum number of points after decimation (clamped to `MAX_ANALYSIS_POINTS`).
    pub max_points: usize,
    /// P01-0R rule for slow leaks: a *significant* (z >= `z_crit`) positive tail whose estimated growth over the tail
    /// reaches this value is growth even if its slope is below `min_slope_per_min` (a 0.3 MiB/min leak is 72 MiB in 4 h).
    pub large_growth: f64,
}

/// Hard upper bound of the points that reach the O(m^2) estimators (Theil–Sen, Mann–Kendall):
/// m <= 2000 means <= 2 000 000 pairs and <= 16 MB for the slope vector, independent of the input size.
pub const MAX_ANALYSIS_POINTS: usize = 2000;

impl TrendParams {
    /// Pre-registered defaults for memory-like series (bytes): 0.5 MiB/min and 1 MiB; slow-leak rule at 16 MiB.
    pub fn memory(warmup_s: f64) -> Self {
        Self {
            warmup_s,
            tail_fraction: 0.5,
            min_samples: 20,
            min_window_s: 120.0,
            z_crit: 3.0,
            min_slope_per_min: 0.5 * 1_048_576.0,
            min_total_growth: 1_048_576.0,
            max_points: 600,
            large_growth: 16.0 * 1_048_576.0,
        }
    }

    /// Pre-registered defaults for count-like series (handles, threads): 1/min and 4 units; slow-leak rule at 64 units.
    pub fn count(warmup_s: f64) -> Self {
        Self {
            min_slope_per_min: 1.0,
            min_total_growth: 4.0,
            large_growth: 64.0,
            ..Self::memory(warmup_s)
        }
    }
}

/// Result class of a trend analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// No persistent growth and no significant earlier rise.
    Stable,
    /// Persistent growth in the tail of the window.
    Growing,
    /// The resource rose early and then stopped growing (cache warm-up pattern), not a leak.
    WarmupThenStable,
    /// Not enough data to decide (window too short or too few samples). This is **not** a pass.
    InsufficientData,
}

impl Verdict {
    /// Stable identifier used in CSV/JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Stable => "STABLE",
            Verdict::Growing => "GROWING",
            Verdict::WarmupThenStable => "WARMUP_THEN_STABLE",
            Verdict::InsufficientData => "INSUFFICIENT_DATA",
        }
    }
}

/// Full result of [`analyze_trend`].
#[derive(Debug, Clone, PartialEq)]
pub struct TrendResult {
    /// Classification.
    pub verdict: Verdict,
    /// Human-readable justification.
    pub reason: String,
    /// Samples supplied.
    pub n_total: usize,
    /// Samples inside the analysis window (after warm-up exclusion).
    pub n_window: usize,
    /// Window length in seconds.
    pub window_s: f64,
    /// Theil–Sen slope over the whole window, per minute.
    pub full_slope_per_min: Option<f64>,
    /// Mann–Kendall z over the whole window.
    pub full_z: Option<f64>,
    /// Theil–Sen slope over the tail, per minute.
    pub tail_slope_per_min: Option<f64>,
    /// Mann–Kendall z over the tail.
    pub tail_z: Option<f64>,
    /// Lower-envelope level (10th percentile) of the first 10% of the window.
    pub head_median: Option<f64>,
    /// Lower-envelope level (10th percentile) of the tail.
    pub tail_median: Option<f64>,
}

impl TrendResult {
    fn insufficient(n_total: usize, n_window: usize, window_s: f64, why: String) -> Self {
        Self {
            verdict: Verdict::InsufficientData,
            reason: why,
            n_total,
            n_window,
            window_s,
            full_slope_per_min: None,
            full_z: None,
            tail_slope_per_min: None,
            tail_z: None,
            head_median: None,
            tail_median: None,
        }
    }
}

/// Classifies the trend of a `(t_seconds, value)` series. Non-finite values are dropped; input must be time-ordered.
pub fn analyze_trend(series: &[(f64, f64)], p: &TrendParams) -> TrendResult {
    let finite: Vec<(f64, f64)> = series
        .iter()
        .copied()
        .filter(|(t, v)| t.is_finite() && v.is_finite())
        .collect();
    let window: Vec<(f64, f64)> = finite
        .iter()
        .copied()
        .filter(|(t, _)| *t >= p.warmup_s)
        .collect();
    let n_total = series.len();
    let (Some(first), Some(last)) = (window.first(), window.last()) else {
        return TrendResult::insufficient(
            n_total,
            0,
            0.0,
            "no samples after warm-up exclusion".into(),
        );
    };
    let span = last.0 - first.0;
    if window.len() < p.min_samples {
        return TrendResult::insufficient(
            n_total,
            window.len(),
            span,
            format!("only {} samples (< {})", window.len(), p.min_samples),
        );
    }
    if span < p.min_window_s {
        return TrendResult::insufficient(
            n_total,
            window.len(),
            span,
            format!("window {span:.0}s shorter than {:.0}s", p.min_window_s),
        );
    }
    let pts = decimate(&window, p.max_points.clamp(30, MAX_ANALYSIS_POINTS));
    let t0 = pts[0].0;
    let t_end = pts[pts.len() - 1].0;
    let tail_start = t0 + (1.0 - p.tail_fraction) * (t_end - t0);
    let tail: Vec<(f64, f64)> = pts
        .iter()
        .copied()
        .filter(|(t, _)| *t >= tail_start)
        .collect();
    let head_n = (pts.len() / 10).max(3).min(pts.len());
    // "Level" = lower envelope (10th percentile): a baseline that rose is a warm-up/leak signature, whereas an
    // alloc/free sawtooth keeps the same lower envelope in head and tail and must not look like warm-up.
    let level = |vals: Vec<f64>| {
        let mut v = vals;
        v.sort_by(f64::total_cmp);
        percentile_sorted(&v, 10.0)
    };
    let head_median = level(pts[..head_n].iter().map(|x| x.1).collect());
    let tail_median = level(tail.iter().map(|x| x.1).collect());

    let per_min = |s: Option<f64>| s.map(|x| x * 60.0);
    let full_slope = per_min(theil_sen_slope(&pts));
    let full_z = mann_kendall_z(&pts.iter().map(|x| x.1).collect::<Vec<_>>());
    let tail_slope = per_min(theil_sen_slope(&tail));
    let tail_z = mann_kendall_z(&tail.iter().map(|x| x.1).collect::<Vec<_>>());

    let tail_span_min = tail
        .last()
        .zip(tail.first())
        .map_or(0.0, |(l, f)| (l.0 - f.0) / 60.0);
    let growing_tail = matches!((tail_slope, tail_z), (Some(s), Some(z))
        if z >= p.z_crit
            && s > 0.0
            && ((s >= p.min_slope_per_min && s * tail_span_min >= p.min_total_growth)
                || s * tail_span_min >= p.large_growth));
    let rise = head_median.zip(tail_median).map(|(h, t)| t - h);

    let (verdict, reason) = if growing_tail {
        (
            Verdict::Growing,
            format!(
                "tail slope {:.4}/min (z={:.2}) >= {:.4}/min and tail growth >= {:.1}",
                tail_slope.unwrap_or(f64::NAN),
                tail_z.unwrap_or(f64::NAN),
                p.min_slope_per_min,
                p.min_total_growth
            ),
        )
    } else if rise.is_some_and(|r| {
        // A plateau label needs evidence of a plateau: the growth still happening in the tail must be at most a
        // quarter of the head->tail rise. Steady sub-threshold growth (a slow leak) is NOT a warm-up; it stays STABLE
        // by the thresholds (documented limit), not mislabelled.
        let tail_growth = tail_slope.unwrap_or(0.0).max(0.0) * tail_span_min;
        r >= p.min_total_growth && tail_growth <= 0.25 * r
    }) {
        (
            Verdict::WarmupThenStable,
            format!(
                "head->tail rise {:.1} >= {:.1} but the tail is not growing persistently (tail slope {:.4}/min, z={:.2})",
                rise.unwrap_or(f64::NAN),
                p.min_total_growth,
                tail_slope.unwrap_or(f64::NAN),
                tail_z.unwrap_or(f64::NAN)
            ),
        )
    } else {
        (
            Verdict::Stable,
            "no persistent growth in the tail and no significant head->tail rise".into(),
        )
    };

    TrendResult {
        verdict,
        reason,
        n_total,
        n_window: window.len(),
        window_s: span,
        full_slope_per_min: full_slope,
        full_z,
        tail_slope_per_min: tail_slope,
        tail_z,
        head_median,
        tail_median,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic noise in [-1, 1) (LCG; no randomness, no dependencies).
    struct Noise(u64);
    impl Noise {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0
        }
    }

    const MIB: f64 = 1_048_576.0;

    /// Series of `n` samples every `dt` seconds with value `f(t) + noise*amp`.
    fn series(n: usize, dt: f64, amp: f64, seed: u64, f: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
        let mut nz = Noise(seed);
        (0..n)
            .map(|i| {
                let t = i as f64 * dt;
                (t, f(t) + nz.next() * amp)
            })
            .collect()
    }

    #[test]
    fn median_and_percentile() {
        assert_eq!(median_in_place(&mut [3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median_in_place(&mut [4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median_in_place(&mut []), None);
        let s = [0.0, 10.0, 20.0, 30.0, 40.0];
        assert_eq!(percentile_sorted(&s, 50.0), Some(20.0));
        assert_eq!(percentile_sorted(&s, 95.0), Some(38.0));
    }

    #[test]
    fn summarize_ignores_non_finite_and_keeps_time_order_for_first_last() {
        let s = summarize(&[5.0, f64::NAN, 1.0, 9.0]).unwrap();
        assert_eq!(
            (s.n, s.min, s.max, s.first, s.last),
            (3, 1.0, 9.0, 5.0, 9.0)
        );
        assert!(summarize(&[f64::NAN]).is_none());
    }

    #[test]
    fn theil_sen_recovers_exact_line_and_ignores_outliers() {
        let line: Vec<(f64, f64)> = (0..50).map(|i| (i as f64, 3.0 + 2.0 * i as f64)).collect();
        assert!((theil_sen_slope(&line).unwrap() - 2.0).abs() < 1e-9);
        let mut noisy = line.clone();
        noisy[10].1 += 1e6;
        noisy[30].1 -= 1e6;
        assert!((theil_sen_slope(&noisy).unwrap() - 2.0).abs() < 0.2);
    }

    #[test]
    fn mann_kendall_known_values() {
        let up: Vec<f64> = (0..30).map(f64::from).collect();
        assert!(mann_kendall_z(&up).unwrap() > 6.0);
        let down: Vec<f64> = (0..30).rev().map(f64::from).collect();
        assert!(mann_kendall_z(&down).unwrap() < -6.0);
        assert_eq!(mann_kendall_z(&[1.0; 30]), Some(0.0));
        assert_eq!(mann_kendall_z(&[1.0, 2.0]), None);
    }

    // ---- H09: trend classification on deterministic synthetic data ----

    #[test]
    fn h09_flat_with_noise_is_stable() {
        let s = series(300, 1.0, 0.2 * MIB, 1, |_| 64.0 * MIB);
        let r = analyze_trend(&s, &TrendParams::memory(60.0));
        assert_eq!(r.verdict, Verdict::Stable, "{r:?}");
        assert!(r.tail_slope_per_min.unwrap().abs() < 0.2 * MIB, "{r:?}");
    }

    #[test]
    fn h09_linear_one_mib_per_minute_is_growing_with_correct_slope() {
        // 10 minutes at 1 s sampling; 1 MiB/min plus +-0.3 MiB noise.
        let s = series(600, 1.0, 0.3 * MIB, 2, |t| 50.0 * MIB + t / 60.0 * MIB);
        let r = analyze_trend(&s, &TrendParams::memory(60.0));
        assert_eq!(r.verdict, Verdict::Growing, "{r:?}");
        let slope = r.tail_slope_per_min.unwrap() / MIB;
        assert!((0.8..=1.2).contains(&slope), "slope {slope} MiB/min, {r:?}");
    }

    #[test]
    fn h09_plateau_after_ramp_is_warmup_not_growth() {
        // ramp 0..64 MiB over 60 s, then flat (+noise). Analysed WITHOUT warm-up exclusion (harder case).
        let s = series(300, 1.0, 0.2 * MIB, 3, |t| {
            if t < 60.0 {
                64.0 * MIB * t / 60.0
            } else {
                64.0 * MIB
            }
        });
        let r = analyze_trend(&s, &TrendParams::memory(0.0));
        assert_eq!(r.verdict, Verdict::WarmupThenStable, "{r:?}");
        // With the warm-up excluded explicitly it is plainly stable.
        let r2 = analyze_trend(&s, &TrendParams::memory(60.0));
        assert_eq!(r2.verdict, Verdict::Stable, "{r2:?}");
    }

    #[test]
    fn h09_outliers_do_not_create_a_trend() {
        let mut s = series(300, 1.0, 0.1 * MIB, 4, |_| 40.0 * MIB);
        for i in [100, 101, 200, 250] {
            s[i].1 += 80.0 * MIB;
        }
        assert_eq!(
            analyze_trend(&s, &TrendParams::memory(30.0)).verdict,
            Verdict::Stable
        );
    }

    #[test]
    fn h09_missing_samples_and_irregular_spacing_still_detect_growth() {
        let full = series(900, 1.0, 0.2 * MIB, 5, |t| {
            20.0 * MIB + t / 60.0 * 2.0 * MIB
        });
        // drop ~40% of samples deterministically (including a 90 s gap) and jitter the timestamps.
        let mut nz = Noise(77);
        let s: Vec<(f64, f64)> = full
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !(300..390).contains(i) && i % 5 != 0 && i % 7 != 0)
            .map(|(_, (t, v))| (t + nz.next() * 0.3, v))
            .collect();
        let r = analyze_trend(&s, &TrendParams::memory(60.0));
        assert_eq!(r.verdict, Verdict::Growing, "{r:?}");
        let slope = r.tail_slope_per_min.unwrap() / MIB;
        assert!((1.6..=2.4).contains(&slope), "slope {slope}");
    }

    #[test]
    fn h09_too_short_or_empty_is_insufficient_not_pass() {
        let s = series(30, 1.0, 0.0, 6, |t| t * MIB);
        assert_eq!(
            analyze_trend(&s, &TrendParams::memory(0.0)).verdict,
            Verdict::InsufficientData
        );
        assert_eq!(
            analyze_trend(&[], &TrendParams::memory(0.0)).verdict,
            Verdict::InsufficientData
        );
        let nan = [(0.0, f64::NAN); 50];
        assert_eq!(
            analyze_trend(&nan, &TrendParams::memory(0.0)).verdict,
            Verdict::InsufficientData
        );
    }

    #[test]
    fn h09_stepwise_counts_growth_and_flat_counts() {
        // handles: +1 every 3 s (=20/min) for 5 minutes -> growing; constant 120 -> stable.
        let grow = series(300, 1.0, 0.0, 7, |t| 100.0 + (t / 3.0).floor());
        assert_eq!(
            analyze_trend(&grow, &TrendParams::count(30.0)).verdict,
            Verdict::Growing
        );
        let flat = series(300, 1.0, 0.0, 8, |_| 120.0);
        assert_eq!(
            analyze_trend(&flat, &TrendParams::count(30.0)).verdict,
            Verdict::Stable
        );
    }

    #[test]
    fn h09_sawtooth_alloc_free_cycle_is_stable() {
        // 32 MiB allocated for 10 s, freed for 10 s, repeated for 6 minutes.
        let s = series(360, 1.0, 0.1 * MIB, 9, |t| {
            20.0 * MIB
                + if (t as u64 / 10).is_multiple_of(2) {
                    32.0 * MIB
                } else {
                    0.0
                }
        });
        let r = analyze_trend(&s, &TrendParams::memory(30.0));
        assert_eq!(r.verdict, Verdict::Stable, "{r:?}");
    }

    #[test]
    fn h09_slow_growth_below_threshold_is_not_reported_as_growth() {
        // 0.1 MiB/min is below the 0.5 MiB/min pre-registered detection floor: documented limitation, must be STABLE.
        let s = series(600, 1.0, 0.02 * MIB, 10, |t| {
            30.0 * MIB + t / 60.0 * 0.1 * MIB
        });
        assert_eq!(
            analyze_trend(&s, &TrendParams::memory(60.0)).verdict,
            Verdict::Stable
        );
    }

    #[test]
    fn decimate_bounds_points_and_keeps_trend() {
        let s = series(10_000, 0.1, 0.0, 11, |t| t);
        let d = decimate(&s, 500);
        assert_eq!(d.len(), 500);
        assert!((theil_sen_slope(&d).unwrap() - 1.0).abs() < 0.01);
    }
}
