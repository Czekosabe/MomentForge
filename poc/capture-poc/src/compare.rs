//! Offline comparison of the source's per-frame log with a capture frame log (safe code, QPC is system-wide).
//!
//! Denominators (stated explicitly, both reported):
//! * `available_strict`  = frames the source presented with `t_present` inside `[start_qpc, stop_qpc]` of the capture session;
//! * `available_after_first` (PRIMARY) = frames presented between the present time of the first and of the last captured
//!   frame — it excludes session start-up and shutdown transients that are not steady-state capture losses.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use mf_harness::json::Json;
use mf_harness::stats;

fn rows(path: &Path) -> Result<Vec<Vec<String>>, String> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(t.lines()
        .skip(1)
        .map(|l| l.split(',').map(str::to_string).collect())
        .collect())
}

fn pct(mut v: Vec<f64>) -> Json {
    v.sort_by(f64::total_cmp);
    match (
        stats::percentile_sorted(&v, 50.0),
        stats::percentile_sorted(&v, 95.0),
        stats::percentile_sorted(&v, 99.0),
    ) {
        (Some(a), Some(b), Some(c)) => Json::obj([
            ("n", Json::UInt(v.len() as u64)),
            ("p50", Json::Num(a)),
            ("p95", Json::Num(b)),
            ("p99", Json::Num(c)),
            ("min", Json::Num(v[0])),
            ("max", Json::Num(v[v.len() - 1])),
        ]),
        _ => Json::Null,
    }
}

/// Compares the source log (`frame_id,t_gen_qpc,t_present_qpc`) with a capture frame log whose third column is the decoded id.
pub fn compare(
    source_csv: &Path,
    frame_csv: &Path,
    start_qpc: i64,
    stop_qpc: i64,
    qpc_freq: i64,
) -> Result<Json, String> {
    let src = rows(source_csv)?;
    let mut present: HashMap<u32, (i64, i64)> = HashMap::new();
    for r in &src {
        if let (Some(id), Some(g), Some(p)) = (
            r.first().and_then(|v| v.parse::<u32>().ok()),
            r.get(1).and_then(|v| v.parse::<i64>().ok()),
            r.get(2).and_then(|v| v.parse::<i64>().ok()),
        ) {
            present.insert(id, (g, p));
        }
    }
    let cap = rows(frame_csv)?;
    let mut captured: Vec<(u32, i64)> = Vec::new();
    let mut deliveries: Vec<(u32, i64, i64)> = Vec::new(); // (id, arrival_qpc, system_relative_qpc)
    for r in &cap {
        if let (Some(a), Some(id)) = (
            r.first().and_then(|v| v.parse::<i64>().ok()),
            r.get(2).and_then(|v| v.parse::<u32>().ok()),
        ) {
            captured.push((id, a));
            if let Some(s) = r.get(1).and_then(|v| v.parse::<i64>().ok()) {
                deliveries.push((id, a, s));
            }
        }
    }
    let ms = |t: i64| t as f64 * 1000.0 / qpc_freq as f64;
    let uniq: HashSet<u32> = captured.iter().map(|c| c.0).collect();
    let in_log: Vec<u32> = uniq
        .iter()
        .copied()
        .filter(|id| present.contains_key(id))
        .collect();
    let strict: Vec<u32> = present
        .iter()
        .filter(|(_, (_, p))| *p >= start_qpc && *p <= stop_qpc)
        .map(|(id, _)| *id)
        .collect();
    let strict_hit = strict.iter().filter(|id| uniq.contains(id)).count();
    let (first_p, last_p) = (
        in_log
            .iter()
            .filter_map(|id| present.get(id).map(|v| v.1))
            .min(),
        in_log
            .iter()
            .filter_map(|id| present.get(id).map(|v| v.1))
            .max(),
    );
    let (after_first, after_hit, missing) = match (first_p, last_p) {
        (Some(a), Some(b)) => {
            let avail: Vec<u32> = present
                .iter()
                .filter(|(_, (_, p))| *p >= a && *p <= b)
                .map(|(id, _)| *id)
                .collect();
            let hit = avail.iter().filter(|id| uniq.contains(id)).count();
            let mut miss: Vec<u32> = avail
                .iter()
                .copied()
                .filter(|id| !uniq.contains(id))
                .collect();
            miss.sort_unstable();
            (avail.len(), hit, miss)
        }
        _ => (0, 0, Vec::new()),
    };
    let mut lat = Vec::new();
    for (id, a) in &captured {
        if let Some((_, p)) = present.get(id) {
            lat.push(ms(a - p));
        }
    }
    // Clock model (Task 004, A14): where does SystemRelativeTime lie relative to the source's Present and to the callback?
    // Deliveries are split into the FIRST delivery of an id and REPEATED deliveries of the same id (WGC re-delivers
    // unchanged content). Raw signed values are kept; nothing is clamped or made absolute.
    let mut seen: HashSet<u32> = HashSet::new();
    let (mut a_s_first, mut a_s_rep) = (Vec::new(), Vec::new());
    let (mut s_p_first, mut s_p_rep) = (Vec::new(), Vec::new());
    let (mut a_p_first, mut a_p_rep) = (Vec::new(), Vec::new());
    for (id, a, s) in &deliveries {
        let first = seen.insert(*id);
        let (as_v, ap_v) = (ms(a - s), present.get(id).map(|(_, p)| ms(a - p)));
        let sp_v = present.get(id).map(|(_, p)| ms(s - p));
        if first {
            a_s_first.push(as_v);
            s_p_first.extend(sp_v);
            a_p_first.extend(ap_v);
        } else {
            a_s_rep.push(as_v);
            s_p_rep.extend(sp_v);
            a_p_rep.extend(ap_v);
        }
    }
    let neg = |v: &[f64]| {
        if v.is_empty() {
            Json::Null
        } else {
            Json::Num(v.iter().filter(|x| **x < 0.0).count() as f64 * 100.0 / v.len() as f64)
        }
    };
    let clock = Json::obj([
        (
            "note",
            Json::str(
                "all values in ms, signed; QPC is system-wide so source and capture processes are directly comparable",
            ),
        ),
        ("first_delivery_arrival_minus_sys", pct(a_s_first.clone())),
        (
            "first_delivery_arrival_minus_sys_negative_percent",
            neg(&a_s_first),
        ),
        ("repeat_delivery_arrival_minus_sys", pct(a_s_rep.clone())),
        (
            "repeat_delivery_arrival_minus_sys_negative_percent",
            neg(&a_s_rep),
        ),
        ("first_delivery_sys_minus_source_present", pct(s_p_first)),
        ("repeat_delivery_sys_minus_source_present", pct(s_p_rep)),
        (
            "first_delivery_arrival_minus_source_present",
            pct(a_p_first),
        ),
        ("repeat_delivery_arrival_minus_source_present", pct(a_p_rep)),
    ]);
    // longest run of consecutive missing ids (burst loss)
    let mut longest = 0u64;
    let mut run = 0u64;
    let mut prev: Option<u32> = None;
    for m in &missing {
        run = if prev.is_some_and(|p| p + 1 == *m) {
            run + 1
        } else {
            1
        };
        longest = longest.max(run);
        prev = Some(*m);
    }
    let ratio = |a: usize, b: usize| {
        if b == 0 {
            Json::Null
        } else {
            Json::Num(a as f64 * 100.0 / b as f64)
        }
    };
    Ok(Json::obj([
        ("source_frames_logged", Json::UInt(present.len() as u64)),
        ("captured_frames_total", Json::UInt(captured.len() as u64)),
        ("captured_unique_ids", Json::UInt(uniq.len() as u64)),
        (
            "captured_ids_not_in_source_log",
            Json::UInt((uniq.len() - in_log.len()) as u64),
        ),
        ("available_strict", Json::UInt(strict.len() as u64)),
        (
            "captured_of_available_strict",
            Json::UInt(strict_hit as u64),
        ),
        (
            "capture_ratio_strict_percent",
            ratio(strict_hit, strict.len()),
        ),
        (
            "available_after_first_PRIMARY",
            Json::UInt(after_first as u64),
        ),
        (
            "captured_of_available_after_first",
            Json::UInt(after_hit as u64),
        ),
        (
            "capture_ratio_primary_percent",
            ratio(after_hit, after_first),
        ),
        ("missing_ids_count", Json::UInt(missing.len() as u64)),
        (
            "missing_ids_first_20",
            Json::Arr(
                missing
                    .iter()
                    .take(20)
                    .map(|v| Json::UInt(u64::from(*v)))
                    .collect(),
            ),
        ),
        ("longest_burst_of_missing_ids", Json::UInt(longest)),
        ("source_present_to_capture_arrival_ms", pct(lat)),
        ("clock_model", clock),
        (
            "denominator_definition",
            Json::str(
                "PRIMARY = frames the source presented between the present time of the first and last captured frame; strict = presented during [start,stop] of the session",
            ),
        ),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_ratios_gaps_and_latency() {
        let dir = std::env::temp_dir().join(format!("cmp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        // source: ids 0..100, one frame every 1000 QPC ticks (freq 1_000_000 => 1 ms)
        let mut s = String::from("frame_id,t_gen_qpc,t_present_qpc\n");
        for i in 0..100u32 {
            s.push_str(&format!(
                "{i},{},{}\n",
                i64::from(i) * 1000,
                i64::from(i) * 1000 + 100
            ));
        }
        std::fs::write(dir.join("s.csv"), s).expect("s");
        // capture: ids 10..=89 except 50 and 51 (2 missing), arrival 500 ticks after present
        let mut c = String::from("arrival_qpc,system_relative_qpc,frame_id\n");
        for i in 10..90u32 {
            if i == 50 || i == 51 {
                continue;
            }
            c.push_str(&format!("{},0,{i}\n", i64::from(i) * 1000 + 600));
        }
        std::fs::write(dir.join("c.csv"), c).expect("c");
        let j = compare(
            &dir.join("s.csv"),
            &dir.join("c.csv"),
            9_000,
            90_000,
            1_000_000,
        )
        .expect("compare")
        .pretty();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(j.contains("\"available_after_first_PRIMARY\": 80"), "{j}");
        assert!(
            j.contains("\"captured_of_available_after_first\": 78"),
            "{j}"
        );
        assert!(
            j.contains("\"missing_ids_count\": 2")
                && j.contains("\"longest_burst_of_missing_ids\": 2"),
            "{j}"
        );
        assert!(
            j.contains("\"p50\": 0.5"),
            "latency 500 ticks at 1 MHz = 0.5 ms: {j}"
        );
    }
}
