//! Bounded, streaming analysis of a measurement run (safe code).
//!
//! Resource bounds (decided BEFORE the P01-0R tests, see `tests/analysis_limits.rs`):
//! * every series keeps at most [`SERIES_CAP`] points; when the cap is reached, adjacent points are merged pairwise
//!   (time = mean, value = mean) — deterministic, no random drops, trend-preserving; `count/min/max/mean/first/last`
//!   stay exact, quantiles come from the merged points and are flagged approximate when merging happened;
//! * memory: 14 series × 20 000 points × 16 B ≈ 4.5 MiB, independent of the number of rows;
//! * time: O(n) for streaming + O(m²) with m ≤ `stats::MAX_ANALYSIS_POINTS` (2000) for Theil–Sen / Mann–Kendall;
//! * when the input exceeds the row limit or contains malformed rows, trend verdicts are NOT reported as `STABLE`
//!   but as `INSUFFICIENT_DATA` with the reason (completeness is part of the result).

use crate::csvio::{METRICS, Sample, idx};
use crate::json::Json;
use crate::stats::{self, TrendParams, TrendResult, Verdict};

/// Maximum number of points kept per series.
pub const SERIES_CAP: usize = 20_000;

/// A bounded time series with exact aggregates.
#[derive(Debug, Clone)]
pub struct BoundedSeries {
    cap: usize,
    pts: Vec<(f64, f64)>,
    merges: u32,
    n: u64,
    sum: f64,
    min: f64,
    max: f64,
    first: Option<f64>,
    last: Option<f64>,
}

impl BoundedSeries {
    /// New series with the given point cap (min 8).
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(8),
            pts: Vec::new(),
            merges: 0,
            n: 0,
            sum: 0.0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            first: None,
            last: None,
        }
    }

    /// Adds a point (`t` seconds, `v`); non-finite values are ignored.
    pub fn push(&mut self, t: f64, v: f64) {
        if !t.is_finite() || !v.is_finite() {
            return;
        }
        self.n += 1;
        self.sum += v;
        self.min = self.min.min(v);
        self.max = self.max.max(v);
        self.first.get_or_insert(v);
        self.last = Some(v);
        self.pts.push((t, v));
        if self.pts.len() >= self.cap {
            self.merge_pairs();
        }
    }

    fn merge_pairs(&mut self) {
        let merged: Vec<(f64, f64)> = self
            .pts
            .chunks(2)
            .map(|c| {
                if let [a, b] = c {
                    (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1))
                } else {
                    c[0]
                }
            })
            .collect();
        self.pts = merged;
        self.merges += 1;
    }

    /// Number of finite points pushed.
    pub fn count(&self) -> u64 {
        self.n
    }

    /// True when quantiles come from merged points (not from every observation).
    pub fn approximate(&self) -> bool {
        self.merges > 0
    }

    /// Points currently held (≤ cap).
    pub fn points(&self) -> &[(f64, f64)] {
        &self.pts
    }

    /// Descriptive statistics; `None` if empty.
    pub fn summary(&self) -> Option<stats::Summary> {
        let q = stats::summarize(&self.pts.iter().map(|p| p.1).collect::<Vec<_>>())?;
        Some(stats::Summary {
            n: usize::try_from(self.n).unwrap_or(usize::MAX),
            min: self.min,
            max: self.max,
            mean: self.sum / self.n as f64,
            median: q.median,
            p95: q.p95,
            first: self.first?,
            last: self.last?,
        })
    }
}

/// Which metrics are trended and with which parameter family.
const TREND_METRICS: [(usize, bool); 6] = [
    (idx::PRIVATE, true),
    (idx::WORKING_SET, true),
    (idx::HANDLES, false),
    (idx::THREADS, false),
    (idx::TREE_PRIVATE, true),
    (idx::TREE_HANDLES, false),
];

/// Metrics that only get descriptive statistics.
const DESCRIPTIVE: [usize; 8] = [
    idx::PEAK_WS,
    idx::CPU_PCT_CORE,
    idx::CPU_PCT_TOTAL,
    idx::IO_READ_BYTES,
    idx::IO_WRITE_BYTES,
    idx::DISK_FREE,
    idx::COST_US,
    idx::INTERVAL_ERR,
];

/// Streaming analyzer: feed rows with [`Analyzer::push`], then call [`Analyzer::finish`].
#[derive(Debug)]
pub struct Analyzer {
    trend: Vec<BoundedSeries>,
    desc: Vec<BoundedSeries>,
    threads_cost: BoundedSeries,
    any_value: [bool; crate::csvio::NMETRICS],
    rows: u64,
    first_t: Option<f64>,
    last_t: f64,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new(SERIES_CAP)
    }
}

impl Analyzer {
    /// New analyzer with the given per-series point cap.
    pub fn new(cap: usize) -> Self {
        Self {
            trend: TREND_METRICS
                .iter()
                .map(|_| BoundedSeries::new(cap))
                .collect(),
            desc: DESCRIPTIVE
                .iter()
                .map(|_| BoundedSeries::new(cap))
                .collect(),
            threads_cost: BoundedSeries::new(cap),
            any_value: [false; crate::csvio::NMETRICS],
            rows: 0,
            first_t: None,
            last_t: 0.0,
        }
    }

    /// Adds one sample. The thread count is a sparse metric: it is added only on ticks that actually read it, at the
    /// time of the read (`threads_t_ms`), never carried forward.
    pub fn push(&mut self, s: &Sample) {
        self.rows += 1;
        let t = s.t_mono_ms / 1000.0;
        self.first_t.get_or_insert(t);
        self.last_t = t;
        for (i, v) in s.v.iter().enumerate() {
            if v.is_some() {
                self.any_value[i] = true;
            }
        }
        for (k, (i, _)) in TREND_METRICS.iter().enumerate() {
            if let Some(v) = s.v[*i] {
                let at = if *i == idx::THREADS {
                    s.v[idx::THREADS_T].map_or(t, |x| x / 1000.0)
                } else {
                    t
                };
                self.trend[k].push(at, v);
            }
        }
        for (k, i) in DESCRIPTIVE.iter().enumerate() {
            if let Some(v) = s.v[*i] {
                self.desc[k].push(t, if *i == idx::INTERVAL_ERR { v.abs() } else { v });
            }
        }
        if let Some(c) = s.v[idx::THREADS_COST] {
            self.threads_cost.push(t, c);
        }
    }

    /// Rows pushed.
    pub fn rows(&self) -> u64 {
        self.rows
    }

    /// True if metric column `i` had a value in at least one row.
    pub fn had_value(&self, i: usize) -> bool {
        self.any_value[i]
    }

    /// Measured duration in seconds (last − first row time).
    pub fn duration_s(&self) -> f64 {
        self.first_t.map_or(0.0, |f| self.last_t - f)
    }

    /// Descriptive summary of a DESCRIPTIVE metric (e.g. `idx::COST_US`).
    pub fn descriptive(&self, metric: usize) -> Option<stats::Summary> {
        DESCRIPTIVE
            .iter()
            .position(|m| *m == metric)
            .and_then(|k| self.desc[k].summary())
    }

    /// Summary of the thread-read cost.
    pub fn threads_cost(&self) -> Option<stats::Summary> {
        self.threads_cost.summary()
    }

    /// Builds the `metrics` and `trends` JSON objects. `complete = false` downgrades every verdict to
    /// `INSUFFICIENT_DATA` (input was truncated or damaged) while keeping the numbers.
    pub fn finish(&self, warmup_s: f64, complete: bool, incomplete_reason: &str) -> (Json, Json) {
        let mut metrics = Vec::new();
        let mut trends = Vec::new();
        for (k, (i, memory_like)) in TREND_METRICS.iter().enumerate() {
            let name = METRICS[*i];
            let s = &self.trend[k];
            let Some(sum) = s.summary() else {
                metrics.push((name.to_string(), Json::Null));
                trends.push((
                    name.to_string(),
                    Json::str("UNAVAILABLE (no sample had this metric; never treated as 0)"),
                ));
                continue;
            };
            metrics.push((name.to_string(), summary_json(&sum, s.approximate())));
            let params = if *memory_like {
                TrendParams::memory(warmup_s)
            } else {
                TrendParams::count(warmup_s)
            };
            let mut r: TrendResult = stats::analyze_trend(s.points(), &params);
            if !complete && r.verdict != Verdict::InsufficientData {
                r.verdict = Verdict::InsufficientData;
                r.reason = format!(
                    "input incomplete: {incomplete_reason}; numbers kept, verdict withheld"
                );
            }
            trends.push((
                name.to_string(),
                trend_json(&r, &params, s.count(), s.approximate()),
            ));
        }
        for (k, i) in DESCRIPTIVE.iter().enumerate() {
            let s = &self.desc[k];
            metrics.push((
                METRICS[*i].to_string(),
                s.summary()
                    .map_or(Json::Null, |x| summary_json(&x, s.approximate())),
            ));
        }
        (Json::Obj(metrics), Json::Obj(trends))
    }
}

/// JSON of a summary; `approx` marks quantiles derived from merged points.
pub fn summary_json(s: &stats::Summary, approx: bool) -> Json {
    Json::obj([
        ("n", Json::UInt(s.n as u64)),
        ("min", Json::Num(s.min)),
        ("max", Json::Num(s.max)),
        ("mean", Json::Num(s.mean)),
        ("median", Json::Num(s.median)),
        ("p95", Json::Num(s.p95)),
        ("first", Json::Num(s.first)),
        ("last", Json::Num(s.last)),
        ("quantiles_approximate", Json::Bool(approx)),
    ])
}

fn trend_json(r: &TrendResult, p: &TrendParams, observations: u64, approx: bool) -> Json {
    Json::obj([
        ("verdict", Json::str(r.verdict.as_str())),
        ("reason", Json::str(r.reason.clone())),
        ("observations", Json::UInt(observations)),
        ("decimated_by_merging", Json::Bool(approx)),
        ("n_window", Json::UInt(r.n_window as u64)),
        ("window_s", Json::Num(r.window_s)),
        ("full_slope_per_min", Json::opt(r.full_slope_per_min)),
        ("full_z", Json::opt(r.full_z)),
        ("tail_slope_per_min", Json::opt(r.tail_slope_per_min)),
        ("tail_z", Json::opt(r.tail_z)),
        ("head_level_p10", Json::opt(r.head_median)),
        ("tail_level_p10", Json::opt(r.tail_median)),
        (
            "params",
            Json::obj([
                ("warmup_s", Json::Num(p.warmup_s)),
                ("tail_fraction", Json::Num(p.tail_fraction)),
                ("min_samples", Json::UInt(p.min_samples as u64)),
                ("min_window_s", Json::Num(p.min_window_s)),
                ("z_crit", Json::Num(p.z_crit)),
                ("min_slope_per_min", Json::Num(p.min_slope_per_min)),
                ("min_total_growth", Json::Num(p.min_total_growth)),
                ("large_growth", Json::Num(p.large_growth)),
                ("max_points", Json::UInt(p.max_points as u64)),
            ]),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_is_bounded_and_keeps_exact_aggregates() {
        let mut s = BoundedSeries::new(1000);
        for i in 0..100_000 {
            s.push(f64::from(i), f64::from(i));
        }
        assert!(s.points().len() < 1000, "len {}", s.points().len());
        assert_eq!(s.count(), 100_000);
        let sum = s.summary().unwrap();
        assert_eq!(
            (sum.min, sum.max, sum.first, sum.last),
            (0.0, 99_999.0, 0.0, 99_999.0)
        );
        assert!((sum.mean - 49_999.5).abs() < 1e-6);
        assert!(s.approximate());
    }

    #[test]
    fn merging_preserves_a_trend() {
        let mut s = BoundedSeries::new(500);
        for i in 0..50_000 {
            s.push(f64::from(i), 100.0 + f64::from(i) * 0.01);
        }
        let slope = stats::theil_sen_slope(s.points()).unwrap();
        assert!((slope - 0.01).abs() < 1e-4, "slope {slope}");
    }

    #[test]
    fn non_finite_values_are_ignored_not_counted() {
        let mut s = BoundedSeries::new(100);
        s.push(0.0, f64::NAN);
        s.push(f64::INFINITY, 1.0);
        s.push(1.0, 2.0);
        assert_eq!(s.count(), 1);
    }
}
