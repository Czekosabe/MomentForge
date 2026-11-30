//! P01-0R analysis-complexity tests (task §7). Budgets and expectations — written BEFORE the first run and not changed
//! afterwards:
//!
//! * Extra memory for the analysis of the largest set: <= 64 MiB (task proposal, judged adequate: the design keeps at
//!   most 14 series x 20 000 points x 16 B = ~4.5 MiB plus a <= 16 MB slope vector, i.e. ~21 MB worst case).
//!   Measured as the growth of the process PEAK working set around each analysis step (lower bound of the real
//!   extra memory, as the allocator may reuse memory).
//! * Analysis time per data set: <= 10 s (task proposal). Expected: well below 1 s.
//! * Verdict expectations: 1 MiB/min leak -> GROWING with slope 0.8..1.2 MiB/min for 600, 3 600, 10 000 and 20 000
//!   samples; flat + noise -> STABLE; 8 h simulated at 1 Hz (28 800 samples) with 0.3 MiB/min -> GROWING (slow-leak
//!   rule, tail growth ~72 MiB >= 16 MiB); 0.05 MiB/min over 8 h (12 MiB in the tail, below the 16 MiB rule and
//!   below the 0.5 MiB/min slope floor) -> STABLE, which is the documented detection limit, NOT proof of no leak;
//!   200 000 rows streamed from a CSV file with a 150 000-row limit -> COMPLETE=false, verdicts withheld as
//!   INSUFFICIENT_DATA, 50 000 rows reported beyond the limit; damaged rows -> INCOMPLETE, verdicts withheld;
//!   header-only / empty files -> INSUFFICIENT_DATA / error. Never a STABLE verdict from damaged or truncated input.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use mf_harness::analysis::{Analyzer, SERIES_CAP};
use mf_harness::csvio::{self, Sample, idx};
use mf_harness::sampler::analyze_file;
use mf_harness::win::ProcessProbe;

const MIB: f64 = 1_048_576.0;
const MEM_BUDGET: f64 = 64.0 * MIB;
const TIME_BUDGET: Duration = Duration::from_secs(10);

/// Deterministic noise in [-1, 1).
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

fn sample(i: u64, dt_s: f64, private: f64, handles: f64) -> Sample {
    let mut s = Sample::empty(i, i as f64 * dt_s * 1000.0, 0, 1, 1);
    s.v[idx::PRIVATE] = Some(private);
    s.v[idx::HANDLES] = Some(handles);
    s.v[idx::COST_US] = Some(500.0);
    s
}

fn peak_ws() -> f64 {
    ProcessProbe::open(std::process::id())
        .expect("self")
        .sample()
        .expect("sample")
        .peak_working_set
        .expect("peak") as f64
}

/// Returns (verdict, tail slope MiB/min) of private bytes for a synthetic run.
fn analyze_synthetic(
    n: u64,
    dt_s: f64,
    mib_per_min: f64,
    noise_mib: f64,
    warmup_s: f64,
) -> (String, f64, Duration, f64) {
    let before = peak_ws();
    let t0 = Instant::now();
    let mut an = Analyzer::default();
    let mut nz = Noise(n);
    for i in 0..n {
        let t_min = i as f64 * dt_s / 60.0;
        an.push(&sample(
            i,
            dt_s,
            (50.0 + t_min * mib_per_min + nz.next() * noise_mib) * MIB,
            100.0,
        ));
    }
    let (_, trends) = an.finish(warmup_s, true, "");
    let text = trends.pretty();
    let elapsed = t0.elapsed();
    let growth = (peak_ws() - before).max(0.0);
    let verdict = field(&text, "private_bytes", "verdict");
    let slope: f64 = field(&text, "private_bytes", "tail_slope_per_min")
        .parse()
        .unwrap_or(f64::NAN)
        / MIB;
    (verdict, slope, elapsed, growth)
}

/// Extracts `"key": value` that follows `"metric": {` in the pretty JSON (small hand parser; the format is ours).
fn field(json: &str, metric: &str, key: &str) -> String {
    let start = json
        .find(&format!("\"{metric}\": {{"))
        .expect("metric present");
    let rest = &json[start..];
    let k = rest.find(&format!("\"{key}\": ")).expect("key present") + key.len() + 4;
    rest[k..]
        .split([',', '\n'])
        .next()
        .expect("value")
        .trim()
        .trim_matches('"')
        .to_string()
}

#[test]
fn analysis_is_bounded_in_time_and_memory_for_all_sizes() {
    // sequential on purpose: memory is measured per step in this process
    for (n, label) in [
        (600u64, "600"),
        (3_600, "3600"),
        (10_000, "10000"),
        (20_000, "20000"),
    ] {
        let (v, slope, el, mem) = analyze_synthetic(n, 1.0, 1.0, 0.3, (n as f64 * 0.1).min(60.0));
        eprintln!(
            "size {label}: verdict={v} tail_slope={slope:.3} MiB/min time={el:?} extra_peak_ws={:.1} MiB",
            mem / MIB
        );
        assert_eq!(v, "GROWING", "size {label}");
        assert!((0.8..=1.2).contains(&slope), "size {label}: slope {slope}");
        assert!(el <= TIME_BUDGET, "size {label}: {el:?}");
        assert!(mem <= MEM_BUDGET, "size {label}: {} MiB", mem / MIB);
    }
    // flat + noise
    let (v, _, el, mem) = analyze_synthetic(20_000, 1.0, 0.0, 0.3, 60.0);
    assert_eq!(v, "STABLE");
    assert!(el <= TIME_BUDGET && mem <= MEM_BUDGET);
}

#[test]
fn slow_growth_in_simulated_multi_hour_measurements() {
    // 8 h at 1 Hz = 28 800 samples (more than SERIES_CAP, so merging happens)
    const { assert!(28_800 > SERIES_CAP) };
    let (v, slope, el, mem) = analyze_synthetic(28_800, 1.0, 0.3, 0.1, 600.0);
    eprintln!(
        "8 h @0.3 MiB/min: {v} slope={slope:.3} time={el:?} extra_peak_ws={:.1} MiB",
        mem / MIB
    );
    assert_eq!(
        v, "GROWING",
        "the slow-leak rule must catch 0.3 MiB/min over 8 h"
    );
    assert!((0.2..=0.4).contains(&slope), "slope {slope}");
    assert!(el <= TIME_BUDGET && mem <= MEM_BUDGET);
    // below the documented detection limit: reported STABLE (a limitation, not a proof)
    let (v2, _, _, _) = analyze_synthetic(28_800, 1.0, 0.05, 0.02, 600.0);
    assert_eq!(
        v2, "STABLE",
        "0.05 MiB/min over 8 h is below the pre-registered detection limit"
    );
    // 24 h simulated with 30 s sampling (2 880 samples) and 0.3 MiB/min
    let (v3, _, _, _) = analyze_synthetic(2_880, 30.0, 0.3, 0.1, 1800.0);
    assert_eq!(v3, "GROWING");
}

fn write_csv(path: &Path, rows: u64, corrupt_every: u64) {
    let mut w = std::io::BufWriter::new(std::fs::File::create(path).expect("csv"));
    writeln!(w, "{}", csvio::header()).expect("header");
    for i in 0..rows {
        if corrupt_every > 0 && i % corrupt_every == corrupt_every - 1 {
            writeln!(w, "garbage,line,{i}").expect("row");
        } else {
            writeln!(
                w,
                "{}",
                sample(i, 1.0, (50.0 + i as f64 / 60.0) * MIB, 100.0).to_row()
            )
            .expect("row");
        }
    }
}

fn tmp(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("al-{name}-{}.csv", std::process::id()))
}

#[test]
fn streaming_analysis_of_a_file_beyond_the_row_limit_withholds_the_verdict() {
    let p = tmp("over");
    write_csv(&p, 200_000, 0);
    let before = peak_ws();
    let t0 = Instant::now();
    let j = analyze_file(&p, 60.0, 150_000).expect("analysis").pretty();
    let (el, mem) = (t0.elapsed(), (peak_ws() - before).max(0.0));
    eprintln!(
        "200k rows streamed: time={el:?} extra_peak_ws={:.1} MiB",
        mem / MIB
    );
    let _ = std::fs::remove_file(&p);
    assert!(j.contains("\"rows_beyond_analysis_limit\": 50000"), "{j}");
    assert!(j.contains("\"status\": \"INCOMPLETE\""));
    assert_eq!(field(&j, "private_bytes", "verdict"), "INSUFFICIENT_DATA");
    assert!(field(&j, "private_bytes", "reason").contains("input incomplete"));
    assert!(
        el <= TIME_BUDGET && mem <= MEM_BUDGET,
        "time {el:?}, mem {:.1} MiB",
        mem / MIB
    );
}

#[test]
fn complete_large_file_streams_within_budget_and_reports_growth() {
    let p = tmp("big");
    write_csv(&p, 200_000, 0);
    let before = peak_ws();
    let t0 = Instant::now();
    let j = analyze_file(&p, 60.0, 5_000_000)
        .expect("analysis")
        .pretty();
    let (el, mem) = (t0.elapsed(), (peak_ws() - before).max(0.0));
    let _ = std::fs::remove_file(&p);
    assert!(j.contains("\"status\": \"COMPLETE\""));
    assert_eq!(field(&j, "private_bytes", "verdict"), "GROWING");
    assert!(
        el <= TIME_BUDGET && mem <= MEM_BUDGET,
        "time {el:?}, mem {:.1} MiB",
        mem / MIB
    );
}

#[test]
fn damaged_files_are_incomplete_and_never_stable() {
    // 1 malformed row in every 1 000 of 6 000 rows
    let p = tmp("bad");
    write_csv(&p, 6_000, 1_000);
    let j = analyze_file(&p, 0.0, 1_000_000).expect("analysis").pretty();
    let _ = std::fs::remove_file(&p);
    assert!(
        j.contains("\"status\": \"INCOMPLETE\"") && j.contains("\"rows_skipped_malformed\": 6"),
        "{j}"
    );
    assert_eq!(field(&j, "private_bytes", "verdict"), "INSUFFICIENT_DATA");

    // truncated last line (file cut in the middle of a row)
    let p2 = tmp("cut");
    write_csv(&p2, 3_000, 0);
    let mut text = std::fs::read_to_string(&p2).expect("read");
    text.truncate(text.len() - 40);
    std::fs::write(&p2, text).expect("write");
    let j2 = analyze_file(&p2, 0.0, 1_000_000)
        .expect("analysis")
        .pretty();
    let _ = std::fs::remove_file(&p2);
    assert!(j2.contains("\"status\": \"INCOMPLETE\""), "{j2}");
    assert_ne!(field(&j2, "private_bytes", "verdict"), "STABLE");

    // header only
    let p3 = tmp("hdr");
    std::fs::write(&p3, format!("{}\n", csvio::header())).expect("write");
    let j3 = analyze_file(&p3, 0.0, 1_000_000)
        .expect("analysis")
        .pretty();
    assert!(
        j3.contains("UNAVAILABLE"),
        "no samples: metrics are unavailable, not stable: {j3}"
    );
    // empty / missing file
    std::fs::write(&p3, "").expect("write");
    assert!(analyze_file(&p3, 0.0, 10).is_err());
    let _ = std::fs::remove_file(&p3);
    assert!(analyze_file(Path::new(r"Z:\no\such.csv"), 0.0, 10).is_err());
}

#[test]
fn identical_values_ties_and_regular_counters_are_handled() {
    // all identical (ties everywhere): STABLE, no NaN/overflow
    let mut an = Analyzer::default();
    for i in 0..5_000u64 {
        an.push(&sample(i, 1.0, 64.0 * MIB, 120.0));
    }
    let t = an.finish(60.0, true, "").1.pretty();
    assert_eq!(field(&t, "private_bytes", "verdict"), "STABLE");
    assert_eq!(field(&t, "handles", "verdict"), "STABLE");
    assert!(!t.contains("NaN") && !t.contains("inf"));
    // large u64 counters (I/O bytes ~ 2^60) must not overflow descriptive statistics
    let mut an2 = Analyzer::default();
    for i in 0..1_000u64 {
        let mut s = sample(i, 1.0, 10.0 * MIB, 5.0);
        s.v[idx::IO_WRITE_BYTES] = Some(1.15e18 + i as f64);
        an2.push(&s);
    }
    let m = an2.finish(0.0, true, "").0.pretty();
    assert!(
        m.contains("io_write_bytes") && !m.contains("null,\n    \"io_write_bytes\""),
        "{m}"
    );
}

#[test]
fn irregular_timestamps_and_gaps_do_not_break_the_estimator() {
    let mut an = Analyzer::default();
    let mut nz = Noise(5);
    let mut t = 0.0;
    for i in 0..4_000u64 {
        t += 1.0 + nz.next().abs() * 3.0; // 1..4 s irregular steps
        if (1_000..1_300).contains(&i) {
            continue; // a gap
        }
        let mut s = sample(i, 1.0, (50.0 + t / 60.0 * 1.0) * MIB, 100.0);
        s.t_mono_ms = t * 1000.0;
        an.push(&s);
    }
    let tr = an.finish(120.0, true, "").1.pretty();
    assert_eq!(field(&tr, "private_bytes", "verdict"), "GROWING");
}
