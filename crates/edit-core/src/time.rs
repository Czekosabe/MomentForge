//! Exact time arithmetic of the editor (Task 013, Phase 04-A; resolves L-71).
//!
//! # The rule
//!
//! * The **authoritative** representation of a position inside a file is an **integer number of ticks of the stream's own time base**
//!   (`pts`/`dts` as the container stores them, e.g. `1/15360` for a typical H.264 MP4 of a 60 fps recording, `1/90000` for MPEG-TS-like streams,
//!   `1/48000` for audio). A floating point number is **never** the authoritative boundary of a cut: it is only for display.
//! * A position that must be compared with, or converted between, time bases is an exact rational number of seconds ([`Time`]). Comparisons and
//!   sums are exact; rounding happens at exactly one place, [`Time::to_ticks`], with an explicit [`Rounding`].
//! * Media Foundation reports times in 100 ns units ([`HNS_PER_S`]). A tick of `1/15360 s` is 651.04 hns, so MF's value is the *truncation* of the
//!   container's value (the measured ~65 µs = one tick difference between MF and `ffprobe`, L-71). Neither is "wrong": converting an MF
//!   value back to ticks must use [`Rounding::Nearest`], never `Floor` (which would lose one tick). [`hns_round_trip_is_lossless`] states for which
//!   time bases that is guaranteed; the test-suite proves it for the time bases used by the recorders we know.
//! * Boundaries are half-open `[start, end)`.

use std::cmp::Ordering;
use std::fmt;

/// 100 ns units per second (Media Foundation time).
pub const HNS_PER_S: i64 = 10_000_000;

/// Errors of time arithmetic. Nothing here panics: a value that cannot be represented is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeError {
    /// A time base or a denominator of zero.
    ZeroDenominator,
    /// The result does not fit the target representation.
    Overflow,
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimeError::ZeroDenominator => f.write_str("time base or denominator is zero"),
            TimeError::Overflow => f.write_str("time value does not fit the target representation"),
        }
    }
}

impl std::error::Error for TimeError {}

/// How a rational time is rounded to an integer number of ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    /// Towards −∞ ("the tick at or before").
    Floor,
    /// Towards +∞ ("the tick at or after").
    Ceil,
    /// To the nearest tick, halves towards +∞. The right choice for values that are themselves truncated (MF's 100 ns times).
    Nearest,
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// Integer division with an explicit rounding; `d > 0`.
fn div_round(n: i128, d: i128, r: Rounding) -> i128 {
    debug_assert!(d > 0);
    let q = n.div_euclid(d);
    let rem = n.rem_euclid(d);
    match r {
        Rounding::Floor => q,
        Rounding::Ceil => {
            if rem == 0 {
                q
            } else {
                q + 1
            }
        }
        Rounding::Nearest => {
            // halves go up: rem*2 >= d  <=>  rem >= d - rem (no overflow for d < 2^126)
            if rem >= d - rem { q + 1 } else { q }
        }
    }
}

/// A stream time base: one tick lasts `num/den` seconds (`1/15360`, `1/90000`, `1/48000` ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeBase {
    num: u32,
    den: u32,
}

impl TimeBase {
    /// Media Foundation time (100 ns).
    pub const HNS: TimeBase = TimeBase {
        num: 1,
        den: 10_000_000,
    };
    /// Milliseconds.
    pub const MILLIS: TimeBase = TimeBase { num: 1, den: 1000 };

    /// A time base; both numbers must be non-zero.
    pub fn new(num: u32, den: u32) -> Result<Self, TimeError> {
        if num == 0 || den == 0 {
            return Err(TimeError::ZeroDenominator);
        }
        Ok(TimeBase { num, den })
    }

    /// The time base of an audio stream sampled at `rate` Hz.
    pub fn sample_rate(rate: u32) -> Result<Self, TimeError> {
        TimeBase::new(1, rate)
    }

    /// Numerator (seconds per tick).
    #[must_use]
    pub fn num(self) -> u32 {
        self.num
    }

    /// Denominator.
    #[must_use]
    pub fn den(self) -> u32 {
        self.den
    }

    /// Length of one tick in 100 ns units, as a (possibly fractional) number: `num * 1e7 / den`. Display/diagnostics only.
    #[must_use]
    pub fn tick_hns(self) -> f64 {
        f64::from(self.num) * 1e7 / f64::from(self.den)
    }
}

impl fmt::Display for TimeBase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

/// An exact point or span on a media timeline: a reduced rational number of seconds (`num/den`, `den > 0`). Equal instants compare equal
/// whatever time base they came from. Values are cheap and `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Time {
    num: i128,
    den: i128,
}

impl Time {
    /// Zero seconds.
    pub const ZERO: Time = Time { num: 0, den: 1 };

    /// `num/den` seconds (reduced). `den` must not be zero.
    pub fn new(num: i128, den: i128) -> Result<Self, TimeError> {
        if den == 0 {
            return Err(TimeError::ZeroDenominator);
        }
        let (mut n, mut d) = if den < 0 {
            (
                num.checked_neg().ok_or(TimeError::Overflow)?,
                den.checked_neg().ok_or(TimeError::Overflow)?,
            )
        } else {
            (num, den)
        };
        let g = gcd(n.unsigned_abs(), d.unsigned_abs());
        if g > 1 {
            n /= g as i128;
            d /= g as i128;
        }
        Ok(Time { num: n, den: d })
    }

    /// `ticks` of `base`, exactly.
    #[must_use]
    pub fn from_ticks(ticks: i64, base: TimeBase) -> Time {
        // |ticks| < 2^63, num,den < 2^32  =>  numerator < 2^95: cannot overflow; den > 0 so `new` cannot fail.
        Time::new(
            i128::from(ticks) * i128::from(base.num),
            i128::from(base.den),
        )
        .unwrap_or(Time::ZERO)
    }

    /// A Media Foundation time (100 ns units), exactly.
    #[must_use]
    pub fn from_hns(hns: i64) -> Time {
        Time::from_ticks(hns, TimeBase::HNS)
    }

    /// Whole milliseconds, exactly.
    #[must_use]
    pub fn from_millis(ms: i64) -> Time {
        Time::from_ticks(ms, TimeBase::MILLIS)
    }

    /// Whole seconds, exactly.
    #[must_use]
    pub fn from_secs(s: i64) -> Time {
        Time {
            num: i128::from(s),
            den: 1,
        }
    }

    /// Numerator of the reduced fraction.
    #[must_use]
    pub fn numer(self) -> i128 {
        self.num
    }

    /// Denominator of the reduced fraction (positive).
    #[must_use]
    pub fn denom(self) -> i128 {
        self.den
    }

    /// Rounds to a whole number of ticks of `base`. The ONLY place where precision is dropped.
    pub fn to_ticks(self, base: TimeBase, r: Rounding) -> Result<i64, TimeError> {
        // ticks = self / (base.num/base.den) = num * base.den / (den * base.num)
        let n = self
            .num
            .checked_mul(i128::from(base.den))
            .ok_or(TimeError::Overflow)?;
        let d = self
            .den
            .checked_mul(i128::from(base.num))
            .ok_or(TimeError::Overflow)?;
        i64::try_from(div_round(n, d, r)).map_err(|_| TimeError::Overflow)
    }

    /// Rounds to 100 ns units.
    pub fn to_hns(self, r: Rounding) -> Result<i64, TimeError> {
        self.to_ticks(TimeBase::HNS, r)
    }

    /// Seconds as a float: **display and diagnostics only**, never an authoritative boundary.
    #[must_use]
    pub fn as_secs_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Exact sum; `None` on overflow.
    #[must_use]
    pub fn checked_add(self, o: Time) -> Option<Time> {
        let n = self
            .num
            .checked_mul(o.den)?
            .checked_add(o.num.checked_mul(self.den)?)?;
        let d = self.den.checked_mul(o.den)?;
        Time::new(n, d).ok()
    }

    /// Exact difference; `None` on overflow.
    #[must_use]
    pub fn checked_sub(self, o: Time) -> Option<Time> {
        self.checked_add(o.negated()?)
    }

    /// Negation; `None` on overflow.
    #[must_use]
    pub fn negated(self) -> Option<Time> {
        Some(Time {
            num: self.num.checked_neg()?,
            den: self.den,
        })
    }

    /// Absolute value; `None` on overflow.
    #[must_use]
    pub fn abs(self) -> Option<Time> {
        if self.num < 0 {
            self.negated()
        } else {
            Some(self)
        }
    }

    /// True when `|self - other| <= tol` (exact).
    #[must_use]
    pub fn within(self, other: Time, tol: Time) -> bool {
        self.checked_sub(other)
            .and_then(Time::abs)
            .is_some_and(|d| d <= tol)
    }

    /// True for a negative value.
    #[must_use]
    pub fn is_negative(self) -> bool {
        self.num < 0
    }
}

impl PartialOrd for Time {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Time {
    fn cmp(&self, other: &Self) -> Ordering {
        // exact cross multiplication; denominators are positive
        match (
            self.num.checked_mul(other.den),
            other.num.checked_mul(self.den),
        ) {
            (Some(a), Some(b)) => a.cmp(&b),
            // Only for absurd magnitudes (> 2^60 s): compare the integer parts, then fall back to the float of the fractions.
            _ => {
                let (qa, qb) = (
                    self.num.div_euclid(self.den),
                    other.num.div_euclid(other.den),
                );
                qa.cmp(&qb).then_with(|| {
                    let fa = self.num.rem_euclid(self.den) as f64 / self.den as f64;
                    let fb = other.num.rem_euclid(other.den) as f64 / other.den as f64;
                    fa.partial_cmp(&fb).unwrap_or(Ordering::Equal)
                })
            }
        }
    }
}

impl fmt::Display for Time {
    /// `h:mm:ss.mmm` (millisecond precision, truncated: display only).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let neg = self.num < 0;
        let ms = div_round(self.num.abs() * 1000, self.den, Rounding::Floor);
        let (h, m, s, milli) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
        write!(
            f,
            "{}{h}:{m:02}:{s:02}.{milli:03}",
            if neg { "-" } else { "" }
        )
    }
}

/// Converts a tick count between two time bases with one rounding.
pub fn rescale_ticks(
    ticks: i64,
    from: TimeBase,
    to: TimeBase,
    r: Rounding,
) -> Result<i64, TimeError> {
    Time::from_ticks(ticks, from).to_ticks(to, r)
}

/// True when every tick of `base` survives `ticks -> truncated 100 ns -> ticks (Nearest)`: it holds when one tick is at least 2 hns long
/// (the truncation error of < 1 hns is then below half a tick), or when a tick is exactly one hns (the identity). Time bases finer than 200 ns do not
/// qualify and must be compared with a tolerance.
#[must_use]
pub fn hns_round_trip_is_lossless(base: TimeBase) -> bool {
    let hns_num = u64::from(base.num) * 10_000_000;
    hns_num >= 2 * u64::from(base.den) || hns_num == u64::from(base.den)
}

/// A timestamp together with its time base: the form in which the container states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StreamTime {
    /// Ticks of `base` (`pts` or `dts`).
    pub ticks: i64,
    /// The stream's time base.
    pub base: TimeBase,
}

impl StreamTime {
    /// The exact instant.
    #[must_use]
    pub fn time(self) -> Time {
        Time::from_ticks(self.ticks, self.base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TB_15360: TimeBase = TimeBase { num: 1, den: 15360 };
    const TB_90K: TimeBase = TimeBase {
        num: 1,
        den: 90_000,
    };
    const TB_48K: TimeBase = TimeBase {
        num: 1,
        den: 48_000,
    };
    const TB_1K: TimeBase = TimeBase { num: 1, den: 1000 };
    const TB_12800: TimeBase = TimeBase { num: 1, den: 12800 };
    const TB_30K: TimeBase = TimeBase {
        num: 1,
        den: 30_000,
    };

    #[test]
    fn time_base_rejects_zero() {
        assert_eq!(TimeBase::new(0, 5), Err(TimeError::ZeroDenominator));
        assert_eq!(TimeBase::new(1, 0), Err(TimeError::ZeroDenominator));
        assert_eq!(Time::new(1, 0), Err(TimeError::ZeroDenominator));
        assert!(TimeBase::new(1, 15360).is_ok());
    }

    #[test]
    fn tick_of_1_15360_in_hns_and_the_three_roundings() {
        let one = Time::from_ticks(1, TB_15360);
        // 1/15360 s = 651.0416... hns
        assert_eq!(one.to_hns(Rounding::Floor), Ok(651));
        assert_eq!(one.to_hns(Rounding::Ceil), Ok(652));
        assert_eq!(one.to_hns(Rounding::Nearest), Ok(651));
        assert!((TB_15360.tick_hns() - 651.0416).abs() < 1e-3);
        // half a tick = 325.52 hns
        let t = Time::from_ticks(1, TB_15360);
        assert_eq!(t.to_ticks(TB_15360, Rounding::Floor), Ok(1));
        assert_eq!(
            Time::from_hns(325).to_ticks(TB_15360, Rounding::Nearest),
            Ok(0)
        );
        assert_eq!(
            Time::from_hns(326).to_ticks(TB_15360, Rounding::Nearest),
            Ok(1)
        );
    }

    /// L-71: MF reports the truncated hns of the container's tick; `Floor` would lose a tick (the ~65 µs of the measured difference), `Nearest` restores it.
    #[test]
    fn mf_truncated_hns_to_ticks_needs_nearest_not_floor() {
        // tick 1 truncates to 651 hns; 651 hns is 0.99994 tick
        let hns = Time::from_ticks(1, TB_15360)
            .to_hns(Rounding::Floor)
            .unwrap();
        assert_eq!(hns, 651);
        assert_eq!(
            Time::from_hns(hns).to_ticks(TB_15360, Rounding::Floor),
            Ok(0),
            "floor loses one tick"
        );
        assert_eq!(
            Time::from_hns(hns).to_ticks(TB_15360, Rounding::Nearest),
            Ok(1)
        );
        // the two readings of the same frame differ by < 1 hns, not by a tick: they are equal within 1 hns
        assert!(Time::from_hns(hns).within(Time::from_ticks(1, TB_15360), Time::from_hns(1)));
        // ... and they are NOT equal as exact instants (which is why an exact compare of MF and FFmpeg values is wrong)
        assert_ne!(Time::from_hns(hns), Time::from_ticks(1, TB_15360));
        // a 65 µs difference is one 1/15360 tick, not noise: it is outside a 1 hns tolerance and inside a one-tick tolerance
        let d = Time::from_ticks(1, TB_15360);
        assert!(!d.within(Time::ZERO, Time::from_hns(1)));
        assert!(d.within(Time::ZERO, Time::from_ticks(1, TB_15360)));
    }

    #[test]
    fn ticks_round_trip_exactly_through_time_in_all_known_bases() {
        for base in [
            TB_15360,
            TB_90K,
            TB_48K,
            TB_1K,
            TB_12800,
            TB_30K,
            TimeBase::HNS,
        ] {
            for t in (-50_000..50_000)
                .step_by(7)
                .chain([i64::MAX / 4, i64::MIN / 4, 0, 1, -1])
            {
                let x = Time::from_ticks(t, base);
                for r in [Rounding::Floor, Rounding::Ceil, Rounding::Nearest] {
                    assert_eq!(
                        x.to_ticks(base, r),
                        Ok(t),
                        "base {base} tick {t} rounding {r:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn hns_round_trip_is_lossless_for_the_bases_of_known_recorders() {
        for base in [TB_15360, TB_90K, TB_48K, TB_1K, TB_12800, TB_30K] {
            assert!(hns_round_trip_is_lossless(base), "{base}");
            for t in 0..150_000 {
                let hns = Time::from_ticks(t, base).to_hns(Rounding::Floor).unwrap();
                assert_eq!(
                    Time::from_hns(hns).to_ticks(base, Rounding::Nearest),
                    Ok(t),
                    "base {base} tick {t}"
                );
            }
        }
        // a base finer than 200 ns does not qualify (and the predicate says so)
        assert!(!hns_round_trip_is_lossless(
            TimeBase::new(1, 48_000_000).unwrap()
        ));
        assert!(hns_round_trip_is_lossless(TimeBase::HNS));
    }

    #[test]
    fn equal_instants_from_different_bases_compare_equal_and_order_exactly() {
        let a = Time::from_ticks(15360, TB_15360);
        let b = Time::from_ticks(90_000, TB_90K);
        let c = Time::from_ticks(48_000, TB_48K);
        let d = Time::from_secs(1);
        assert!(a == b && b == c && c == d);
        assert_eq!(a.cmp(&b), Ordering::Equal);
        // 1 tick of 1/15360 vs 6 ticks of 1/90000 (= 1/15000): 1/15360 < 1/15000
        assert!(Time::from_ticks(1, TB_15360) < Time::from_ticks(6, TB_90K));
        assert!(Time::from_ticks(-1, TB_15360) < Time::ZERO);
        assert_eq!(
            rescale_ticks(15360, TB_15360, TB_90K, Rounding::Nearest),
            Ok(90_000)
        );
        assert_eq!(rescale_ticks(1, TB_15360, TB_90K, Rounding::Floor), Ok(5));
        assert_eq!(rescale_ticks(1, TB_15360, TB_90K, Rounding::Ceil), Ok(6));
    }

    #[test]
    fn arithmetic_is_exact_and_overflow_is_an_error_not_a_panic() {
        let third = Time::new(1, 3).unwrap();
        let sum = third
            .checked_add(third)
            .unwrap()
            .checked_add(third)
            .unwrap();
        assert_eq!(sum, Time::from_secs(1));
        assert_eq!(
            Time::from_secs(5).checked_sub(Time::from_millis(1500)),
            Some(Time::from_millis(3500))
        );
        assert_eq!(Time::new(2, -4).unwrap(), Time::new(-1, 2).unwrap());
        let big = Time::from_secs(i64::MAX);
        let huge = big.checked_add(big).unwrap();
        assert_eq!(
            huge.to_ticks(TimeBase::HNS, Rounding::Floor),
            Err(TimeError::Overflow)
        );
        assert_eq!(
            Time::from_ticks(
                i64::MAX,
                TimeBase {
                    num: u32::MAX,
                    den: 1
                }
            )
            .to_ticks(TimeBase::HNS, Rounding::Floor),
            Err(TimeError::Overflow)
        );
    }

    #[test]
    fn negative_times_floor_and_ceil_correctly() {
        let t = Time::new(-1, 3).unwrap();
        assert_eq!(t.to_ticks(TB_1K, Rounding::Floor), Ok(-334));
        assert_eq!(t.to_ticks(TB_1K, Rounding::Ceil), Ok(-333));
        assert_eq!(t.to_ticks(TB_1K, Rounding::Nearest), Ok(-333));
        assert!(t.is_negative());
        // halves go up: -0.5 tick -> 0
        assert_eq!(
            Time::new(-1, 2000)
                .unwrap()
                .to_ticks(TB_1K, Rounding::Nearest),
            Ok(0)
        );
    }

    #[test]
    fn display_is_millisecond_text_and_not_authoritative() {
        assert_eq!(Time::from_millis(61_005).to_string(), "0:01:01.005");
        assert_eq!(Time::from_secs(3600).to_string(), "1:00:00.000");
        assert_eq!(Time::from_millis(-1500).to_string(), "-0:00:01.500");
        assert_eq!(
            StreamTime {
                ticks: 15360 * 5,
                base: TB_15360
            }
            .time(),
            Time::from_secs(5)
        );
    }
}
