//! Constant-memory statistics for per-frame diagnostics (Task 004, AR-10).
//!
//! P01-A kept one `Vec` entry per delivered frame (arrival QPC, system time, id, costs): memory grew with session length
//! (Vec doubling showed up as the stepwise private-bytes growth of A03). These types replace those vectors:
//!
//! * [`Hist`] — fixed-bucket histogram: exact count/sum/min/max, approximate quantiles with a stated maximum error
//!   (half a bucket width inside the range, otherwise the exact min/max is reported and the out-of-range count is kept);
//! * [`IdTracker`] — O(1) accounting of frame ids (unique / duplicate / gap / reordered) for monotonic sources.
//!
//! Memory of both is a compile-time/constructor constant, independent of the number of samples.

use mf_harness::json::Json;

/// Fixed-bucket histogram over `[lo, hi)` with `width`-sized buckets; values outside are counted separately.
#[derive(Debug, Clone)]
pub struct Hist {
    lo: f64,
    width: f64,
    buckets: Vec<u64>,
    below: u64,
    above: u64,
    count: u64,
    sum: f64,
    min: f64,
    max: f64,
}

impl Hist {
    /// Creates a histogram. Panics are avoided: invalid arguments fall back to a 1-bucket histogram.
    #[must_use]
    pub fn new(lo: f64, hi: f64, width: f64) -> Self {
        let n = if width > 0.0 && hi > lo && width.is_finite() {
            (((hi - lo) / width).ceil() as usize).clamp(1, 1 << 20)
        } else {
            1
        };
        Self {
            lo,
            width: if width > 0.0 { width } else { 1.0 },
            buckets: vec![0; n],
            below: 0,
            above: 0,
            count: 0,
            sum: 0.0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
        }
    }

    /// Histogram for millisecond values in `[-128, 128)` with 1/16 ms buckets (32 KiB).
    #[must_use]
    pub fn millis() -> Self {
        Self::new(-128.0, 128.0, 1.0 / 16.0)
    }

    /// Adds one value (NaN is ignored and not counted).
    pub fn add(&mut self, x: f64) {
        if x.is_nan() {
            return;
        }
        self.count += 1;
        self.sum += x;
        self.min = self.min.min(x);
        self.max = self.max.max(x);
        let pos = (x - self.lo) / self.width;
        if pos < 0.0 {
            self.below += 1;
        } else if pos >= self.buckets.len() as f64 {
            self.above += 1;
        } else {
            self.buckets[pos as usize] += 1;
        }
    }

    /// Number of values added.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Bytes held by the bucket array (independent of `count`).
    #[must_use]
    pub fn memory_bytes(&self) -> usize {
        self.buckets.len() * std::mem::size_of::<u64>()
    }

    /// Mean of all values (exact), `None` when empty.
    #[must_use]
    pub fn mean(&self) -> Option<f64> {
        (self.count > 0).then(|| self.sum / self.count as f64)
    }

    /// Quantile `q` in `[0,1]` (nearest-rank on buckets). Error <= `width / 2` inside the range; values below/above the
    /// range report the exact minimum/maximum. `None` when empty.
    #[must_use]
    pub fn quantile(&self, q: f64) -> Option<f64> {
        if self.count == 0 {
            return None;
        }
        let rank = ((q.clamp(0.0, 1.0) * self.count as f64).ceil() as u64).max(1);
        let mut seen = self.below;
        if rank <= seen {
            return Some(self.min);
        }
        for (i, c) in self.buckets.iter().enumerate() {
            seen += c;
            if rank <= seen {
                let mid = self.lo + (i as f64 + 0.5) * self.width;
                return Some(mid.clamp(self.min, self.max));
            }
        }
        Some(self.max)
    }

    /// Summary as JSON (`n, mean, min, p50, p95, p99, max, below_range, above_range, quantile_error_ms`).
    #[must_use]
    pub fn to_json(&self) -> Json {
        if self.count == 0 {
            return Json::Null;
        }
        Json::obj([
            ("n", Json::UInt(self.count)),
            ("mean", Json::opt(self.mean())),
            ("min", Json::Num(self.min)),
            ("p50", Json::opt(self.quantile(0.50))),
            ("p95", Json::opt(self.quantile(0.95))),
            ("p99", Json::opt(self.quantile(0.99))),
            ("max", Json::Num(self.max)),
            ("below_range", Json::UInt(self.below)),
            ("above_range", Json::UInt(self.above)),
            ("quantile_error_half_bucket", Json::Num(self.width / 2.0)),
        ])
    }
}

/// O(1) accounting of frame ids for a source whose ids increase by one per presented frame.
///
/// Rules (documented in docs/phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md): `id > max` is a new unique frame (the
/// skipped ids between are `gaps`); `id == last` is a repeated delivery; any other id is `reordered` (older than the newest
/// seen) and is NOT counted as unique, so reordering can only lower the unique count, never inflate it.
#[derive(Debug, Clone, Default)]
pub struct IdTracker {
    first: Option<u32>,
    last: Option<u32>,
    max: Option<u32>,
    /// Deliveries seen (decoded or not).
    pub delivered: u64,
    /// Deliveries whose id could not be decoded.
    pub undecodable: u64,
    /// New unique ids.
    pub unique: u64,
    /// Repeated deliveries of the newest id.
    pub duplicates: u64,
    /// Ids that were not newer than the maximum and not equal to the last one.
    pub reordered: u64,
    /// Ids skipped between consecutive new unique ids.
    pub gaps: u64,
}

impl IdTracker {
    /// Records one delivery (`None` = undecodable).
    pub fn record(&mut self, id: Option<u32>) {
        self.delivered += 1;
        let Some(id) = id else {
            self.undecodable += 1;
            return;
        };
        match self.max {
            None => {
                self.first = Some(id);
                self.max = Some(id);
                self.unique += 1;
            }
            Some(m) if id > m => {
                self.gaps += u64::from(id - m - 1);
                self.max = Some(id);
                self.unique += 1;
            }
            Some(_) if self.last == Some(id) => self.duplicates += 1,
            Some(_) => self.reordered += 1,
        }
        self.last = Some(id);
    }

    /// Lowest and highest id seen.
    #[must_use]
    pub fn range(&self) -> Option<(u32, u32)> {
        self.first.zip(self.max)
    }

    /// JSON report.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::obj([
            ("delivered", Json::UInt(self.delivered)),
            ("unique", Json::UInt(self.unique)),
            ("duplicates", Json::UInt(self.duplicates)),
            ("reordered", Json::UInt(self.reordered)),
            ("id_gaps_between_first_and_last", Json::UInt(self.gaps)),
            ("undecodable", Json::UInt(self.undecodable)),
            (
                "first_id",
                self.first.map_or(Json::Null, |v| Json::UInt(u64::from(v))),
            ),
            (
                "last_id",
                self.max.map_or(Json::Null, |v| Json::UInt(u64::from(v))),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hist_quantiles_match_exact_within_half_bucket() {
        let mut h = Hist::millis();
        let mut v: Vec<f64> = (0..10_000).map(|i| (i as f64 * 0.0137) % 40.0).collect();
        for x in &v {
            h.add(*x);
        }
        v.sort_by(f64::total_cmp);
        for q in [0.5, 0.95, 0.99] {
            let exact = v[((q * v.len() as f64).ceil() as usize).max(1) - 1];
            let approx = h.quantile(q).unwrap();
            assert!(
                (exact - approx).abs() <= 1.0 / 32.0 + 1e-9,
                "q={q} exact={exact} approx={approx}"
            );
        }
        assert_eq!(h.count(), 10_000);
        assert!((h.mean().unwrap() - v.iter().sum::<f64>() / 10_000.0).abs() < 1e-9);
    }

    #[test]
    fn hist_memory_is_independent_of_sample_count() {
        let mut h = Hist::millis();
        let m0 = h.memory_bytes();
        for i in 0..2_000_000u64 {
            h.add((i % 500) as f64 / 10.0 - 20.0);
        }
        assert_eq!(h.memory_bytes(), m0);
        assert_eq!(m0, 4096 * 8);
    }

    #[test]
    fn hist_keeps_negative_values_and_out_of_range_exact() {
        let mut h = Hist::millis();
        for x in [-14.7, -14.7, -200.0, 500.0, f64::NAN] {
            h.add(x);
        }
        assert_eq!(h.count(), 4, "NaN is not counted");
        assert_eq!(h.quantile(0.0), Some(-200.0));
        assert_eq!(h.quantile(1.0), Some(500.0));
        let p50 = h.quantile(0.5).unwrap();
        assert!(
            (p50 + 14.7).abs() < 0.04,
            "negative values must stay negative: {p50}"
        );
    }

    #[test]
    fn hist_empty_and_degenerate_arguments() {
        assert!(Hist::millis().quantile(0.5).is_none());
        assert!(matches!(Hist::millis().to_json(), Json::Null));
        let mut d = Hist::new(1.0, 0.0, -1.0);
        d.add(3.0);
        assert_eq!(d.count(), 1);
    }

    #[test]
    fn id_tracker_counts_unique_duplicates_gaps_and_reordering() {
        let mut t = IdTracker::default();
        for id in [
            Some(10),
            Some(10),
            Some(11),
            Some(11),
            Some(11),
            Some(14),
            Some(13),
            None,
            Some(15),
        ] {
            t.record(id);
        }
        assert_eq!(t.delivered, 9);
        assert_eq!(t.unique, 4); // 10, 11, 14, 15
        assert_eq!(t.duplicates, 3); // 10, 11, 11
        assert_eq!(t.gaps, 2); // 12 and 13 skipped between 11 and 14
        assert_eq!(t.reordered, 1); // 13 arrived after 14
        assert_eq!(t.undecodable, 1);
        assert_eq!(t.range(), Some((10, 15)));
    }

    #[test]
    fn id_tracker_has_constant_size() {
        assert!(std::mem::size_of::<IdTracker>() < 128);
    }
}
