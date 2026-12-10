//! Joins the traces of one recording into a per-picture accounting (Task 028; measurement aid for test sources, safe code, no I/O).
//!
//! Inputs: the log of the test window (when each numbered picture was painted/presented), the trace of the recording worker (every stage a picture went
//! through, see `recording_core::trace`), and the frame numbers read from the DECODED file. Output: one JSON object that says, for every picture the window
//! painted inside the span the file covers, where its life ended, and how long each stage took. Pictures are identified by the number in the picture itself,
//! never by a call count. All times are QPC nanoseconds (window log: absolute; worker trace: epoch + offset), so one timeline holds for both processes.

use std::collections::HashMap;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Paint {
    pub index: u32,
    pub due: u64,
    pub start: u64,
    pub end: u64,
    pub present_count: u32,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct DisplayStat {
    pub present_count: u32,
    pub refresh: u32,
    pub sync_refresh: u32,
    pub sync_qpc: u64,
    pub seen: u64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct FixtureTrace {
    pub render: String,
    pub hz: u32,
    pub paints: Vec<Paint>,
    pub stats: Vec<DisplayStat>,
    /// the compositor's counters at start and end (raw lines)
    pub dwm: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WEv {
    /// absolute QPC nanoseconds
    pub t: u64,
    pub stage: u8,
    pub a: i64,
    pub b: i64,
    pub c: i64,
    pub d: i64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct WorkerTrace {
    pub epoch: u64,
    pub overflow: u64,
    pub events: Vec<WEv>,
}

pub fn parse_fixture(text: &str) -> FixtureTrace {
    let mut f = FixtureTrace::default();
    for line in text.lines() {
        if let Some(h) = line.strip_prefix("#fixture ") {
            for kv in h.split_whitespace() {
                match kv.split_once('=') {
                    Some(("render", v)) => f.render = v.to_string(),
                    Some(("hz", v)) => f.hz = v.parse().unwrap_or(0),
                    _ => {}
                }
            }
            continue;
        }
        let p: Vec<&str> = line.split(',').collect();
        let n = |i: usize| p.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        match p.first().copied() {
            Some("P") if p.len() >= 6 => f.paints.push(Paint {
                index: n(1) as u32,
                due: n(2),
                start: n(3),
                end: n(4),
                present_count: n(5) as u32,
            }),
            Some("S") if p.len() >= 6 => f.stats.push(DisplayStat {
                present_count: n(1) as u32,
                refresh: n(2) as u32,
                sync_refresh: n(3) as u32,
                sync_qpc: n(4),
                seen: n(5),
            }),
            Some("D") => f.dwm.push(line.to_string()),
            _ => {}
        }
    }
    f
}

pub fn parse_worker(text: &str) -> Result<WorkerTrace, String> {
    let mut lines = text.lines();
    let head = lines.next().ok_or("empty worker trace")?;
    let head = head
        .strip_prefix('#')
        .ok_or("no header in the worker trace")?;
    let mut w = WorkerTrace::default();
    for kv in head.split(',') {
        match kv.split_once('=') {
            Some(("epoch_qpc_ns", v)) => w.epoch = v.parse().map_err(|_| "bad epoch")?,
            Some(("overflow", v)) => w.overflow = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    if w.epoch == 0 {
        return Err("the worker trace has no epoch".into());
    }
    for line in lines {
        let p: Vec<i64> = line
            .split(',')
            .map(|v| v.parse::<i64>().unwrap_or(i64::MIN))
            .collect();
        if p.len() == 6 && p.iter().all(|&v| v != i64::MIN) {
            w.events.push(WEv {
                t: w.epoch + u64::try_from(p[0]).unwrap_or(0),
                stage: u8::try_from(p[1]).unwrap_or(0),
                a: p[2],
                b: p[3],
                c: p[4],
                d: p[5],
            });
        }
    }
    Ok(w)
}

fn quant(v: &mut [f64]) -> String {
    if v.is_empty() {
        return "null".into();
    }
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    format!(
        "{{\"n\":{},\"median\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}}",
        v.len(),
        at(0.5),
        at(0.95),
        at(0.99),
        v[v.len() - 1]
    )
}

fn ms(from: u64, to: u64) -> f64 {
    (to as f64 - from as f64) / 1e6
}

fn pct(n: usize, of: usize) -> String {
    if of == 0 {
        "null".into()
    } else {
        format!("{:.3}", 100.0 * n as f64 / of as f64)
    }
}

/// The fate of a picture inside the recorded span (the first one that applies).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fate {
    InFile,
    /// the window painted it but the display statistics show no present for it (only for the d3d source, which has such evidence)
    NoDisplayEvidence,
    /// the capture never handed a readable copy of it over (never delivered, dropped at the hand-off, discarded, or unreadable)
    NeverArrived,
    /// delivered and offered to a slot, but replaced there by a newer picture and never chosen
    SupersededInSlot,
    /// chosen for a slot but displaced from the encoder queue
    LostInQueue,
    /// handed to the encoder's input (or queued) but absent from the decoded file
    WrittenNotInFile,
    Other,
}

/// Longest run of `true` in a sequence.
fn longest_run(it: impl Iterator<Item = bool>) -> usize {
    let (mut best, mut cur) = (0, 0);
    for x in it {
        if x {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

/// The accounting as one JSON object. `file_ids[k]` is the frame number read from output frame `k` of the decoded file (`None`: unreadable); `fps` is the
/// recording's frame rate. `render_hz` comes from the window log.
pub fn report(fx: &FixtureTrace, wk: &WorkerTrace, file_ids: &[Option<u32>], fps: u32) -> String {
    // ---- the span the file covers (slot 0 is the picture taken while the encoder opened: it is outside the span, as in the driver's own analysis)
    let after0: Vec<u32> = file_ids.iter().skip(1).flatten().copied().collect();
    let (Some(&first), Some(&last)) = (after0.iter().min(), after0.iter().max()) else {
        return "{\"error\":\"the file has no readable picture after slot 0\"}".into();
    };
    let in_file: HashMap<u32, u32> = file_ids.iter().flatten().fold(HashMap::new(), |mut m, &i| {
        *m.entry(i).or_default() += 1;
        m
    });
    // ---- indexes of the worker events
    let mut arrive: HashMap<i64, (u64, i64)> = HashMap::new(); // seq -> (time, capture timestamp)
    let mut copied_by_seq: HashMap<i64, (u64, i64, i64)> = HashMap::new(); // seq -> (time, id, copy us)
    let mut copies: HashMap<i64, Vec<(u64, i64, i64)>> = HashMap::new(); // id -> [(time, seq, copy us)]
    let mut offered: HashMap<i64, Vec<(u64, i64, i64, i64)>> = HashMap::new(); // id -> [(time, slot, later, at_rel)]
    let mut superseded: HashMap<i64, u32> = HashMap::new();
    let mut chosen: HashMap<i64, Vec<(u64, i64)>> = HashMap::new();
    let mut queued: HashMap<i64, Vec<(u64, i64, i64)>> = HashMap::new();
    let mut evicted: HashMap<i64, u32> = HashMap::new();
    let mut written: HashMap<i64, Vec<(u64, i64, i64)>> = HashMap::new();
    let (mut handoff_dropped, mut unreadable, mut while_lost, mut wrong_size, mut copy_failed) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut armed: Option<WEv> = None;
    for e in &wk.events {
        match e.stage {
            1 => {
                arrive.insert(e.a, (e.t, e.b));
            }
            2 if e.b == 0 => handoff_dropped += 1,
            3 => {
                copied_by_seq.insert(e.a, (e.t, e.b, e.c));
                match e.b {
                    -2 => while_lost += 1,
                    -3 => wrong_size += 1,
                    -4 => copy_failed += 1,
                    b if b < 0 => unreadable += 1,
                    b => copies.entry(b).or_default().push((e.t, e.a, e.c)),
                }
            }
            4 => offered.entry(e.a).or_default().push((e.t, e.b, e.c, e.d)),
            5 => *superseded.entry(e.a).or_default() += 1,
            6 => chosen.entry(e.a).or_default().push((e.t, e.b)),
            7 => {
                queued.entry(e.a).or_default().push((e.t, e.b, e.c));
                if e.c == 1 && e.d >= 0 {
                    *evicted.entry(e.d).or_default() += 1;
                }
            }
            8 => written.entry(e.a).or_default().push((e.t, e.b, e.c)),
            9 => armed = Some(*e),
            _ => {}
        }
    }
    let displayed: HashMap<u32, &DisplayStat> =
        fx.stats.iter().map(|s| (s.present_count, s)).collect();
    let have_display_evidence = !displayed.is_empty();
    let paints: HashMap<u32, &Paint> = fx.paints.iter().map(|p| (p.index, p)).collect();

    // ---- one pass over the pictures of the span
    let mut fates: HashMap<Fate, usize> = HashMap::new();
    let mut painted = 0usize;
    let (mut displayed_n, mut delivered_ids, mut offered_ids, mut superseded_ids) =
        (0usize, 0, 0, 0);
    let (mut chosen_ids, mut queued_ids, mut evicted_ids, mut written_ids, mut in_file_ids) =
        (0usize, 0, 0, 0, 0);
    let mut extra_deliveries = 0usize;
    let mut missing_flags: Vec<bool> = Vec::new();
    let (mut paint_ms, mut late_ms) = (Vec::new(), Vec::new());
    let (mut to_arrive, mut to_display, mut sysrel_lag) = (Vec::new(), Vec::new(), Vec::new());
    let (mut handoff_wait, mut copy_ms, mut offer_delay, mut slot_wait) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut queue_wait, mut write_ms, mut paint_to_written) = (Vec::new(), Vec::new(), Vec::new());
    let mut first_arrivals: Vec<(u32, u64, i64)> = Vec::new(); // (id, time, capture timestamp)
    let mut absent_but_delivered = 0usize;
    for id in first..=last {
        let key = i64::from(id);
        let Some(p) = paints.get(&id) else {
            continue; // not painted by this window (cannot be accounted)
        };
        painted += 1;
        let present = have_display_evidence && displayed.contains_key(&p.present_count);
        displayed_n += usize::from(present);
        let c = copies.get(&key);
        let filed = in_file.get(&id).copied().unwrap_or(0) > 0;
        missing_flags.push(!filed);
        let w = written.get(&key);
        let q = queued.get(&key);
        let fate = if filed {
            Fate::InFile
        } else if have_display_evidence && !present {
            Fate::NoDisplayEvidence
        } else if c.is_none() {
            Fate::NeverArrived
        } else if !chosen.contains_key(&key) && superseded.contains_key(&key) {
            Fate::SupersededInSlot
        } else if evicted.contains_key(&key) {
            Fate::LostInQueue
        } else if w.is_some() || q.is_some() {
            Fate::WrittenNotInFile
        } else {
            Fate::Other
        };
        *fates.entry(fate).or_default() += 1;
        absent_but_delivered += usize::from(!filed && c.is_some());
        delivered_ids += usize::from(c.is_some());
        offered_ids += usize::from(offered.contains_key(&key));
        superseded_ids += usize::from(superseded.contains_key(&key));
        chosen_ids += usize::from(chosen.contains_key(&key));
        queued_ids += usize::from(q.is_some());
        evicted_ids += usize::from(evicted.contains_key(&key));
        written_ids += usize::from(w.is_some());
        in_file_ids += usize::from(filed);
        paint_ms.push(ms(p.start, p.end));
        late_ms.push(ms(p.due, p.start));
        if let Some(c) = c {
            extra_deliveries += c.len() - 1;
            let (t_copy, seq, us) = c[0];
            if let Some(&(t_arr, sys)) = arrive.get(&seq) {
                to_arrive.push(ms(p.end, t_arr));
                if sys >= 0 {
                    sysrel_lag.push(ms(u64::try_from(sys).unwrap_or(0), t_arr));
                }
                handoff_wait.push(ms(t_arr, t_copy));
                first_arrivals.push((id, t_arr, sys));
                if let Some(s) = displayed.get(&p.present_count).filter(|_| present) {
                    to_display.push(ms(s.sync_qpc, t_arr));
                }
            }
            copy_ms.push(us as f64 / 1000.0);
            if let Some(o) = offered.get(&key) {
                offer_delay.push(ms(t_copy, o[0].0));
                if let Some(ch) = chosen.get(&key) {
                    slot_wait.push(ms(o[0].0, ch[0].0));
                }
            }
        }
        if let (Some(ch), Some(q)) = (chosen.get(&key), q) {
            let _ = ch;
            if let Some(wr) = w {
                queue_wait.push(ms(q[0].0, wr[0].0));
            }
        }
        if let Some(wr) = w {
            write_ms.push(wr[0].2 as f64 / 1000.0);
            paint_to_written.push(ms(p.end, wr[0].0));
        }
    }
    // ---- regularity of the deliveries (first delivery of each picture, in picture order) and of the capture's own timestamps
    first_arrivals.sort_by_key(|x| x.0);
    let mut arrive_gap = Vec::new();
    let mut sys_gap = Vec::new();
    for w in first_arrivals.windows(2) {
        if w[1].0 == w[0].0 + 1 {
            arrive_gap.push(ms(w[0].1, w[1].1));
            if w[0].2 >= 0 && w[1].2 >= 0 {
                sys_gap.push((w[1].2 - w[0].2) as f64 / 1e6);
            }
        }
    }
    let mut paint_gap: Vec<f64> = fx
        .paints
        .windows(2)
        .filter(|w| w[0].index >= first && w[1].index <= last)
        .map(|w| ms(w[0].start, w[1].start))
        .collect();
    // ---- output side: repeated pictures and runs
    let ids_after0: Vec<Option<u32>> = file_ids.iter().skip(1).copied().collect();
    let repeated = ids_after0
        .windows(2)
        .filter(|w| w[0].is_some() && w[0] == w[1])
        .count();
    let longest_repeat = longest_run(
        ids_after0
            .windows(2)
            .map(|w| w[0].is_some() && w[0] == w[1]),
    );
    let longest_missing = longest_run(missing_flags.iter().copied());
    // ---- how close the arrivals sat to a slot boundary (phase margin), from the slot grid the recorder chose
    let mut margin_ms: Vec<f64> = Vec::new();
    if let Some(a) = armed {
        // Armed: a = phase, b = pictures looked at, c = the slot origin t0 (ns since the trace epoch), d = slot length (ns)
        let dt = a.d.max(1);
        let t0_rel = a.c;
        for evs in offered.values() {
            for &(_, _, _, at_rel) in evs {
                if at_rel >= 0 {
                    let off = (at_rel - t0_rel).rem_euclid(dt);
                    margin_ms.push(off.min(dt - off) as f64 / 1e6);
                }
            }
        }
    }
    let slot_ms = armed.map_or(0.0, |a| a.d as f64 / 1e6);
    let fate_n = |f: Fate| fates.get(&f).copied().unwrap_or(0);
    let delivered_base = delivered_ids.max(1);
    let (dwm_start, dwm_end) = (
        fx.dwm.first().cloned().unwrap_or_default(),
        fx.dwm.last().cloned().unwrap_or_default(),
    );
    format!(
        concat!(
            "{{\"span\":{{\"first\":{},\"last\":{},\"pictures_painted_in_span\":{}}},\"render\":{:?},\"window_hz\":{},\"fps\":{},",
            "\"stages\":{{\"painted\":{},\"display_evidence_available\":{},\"displayed_with_evidence\":{},\"delivered_readable\":{},\"extra_deliveries\":{},",
            "\"offered_to_slot\":{},\"replaced_in_slot\":{},\"chosen\":{},\"queued\":{},\"displaced_from_queue\":{},\"written_to_encoder\":{},\"in_file\":{}}},",
            "\"fates\":{{\"in_file\":{},\"no_display_evidence\":{},\"never_arrived\":{},\"superseded_in_slot\":{},\"lost_in_queue\":{},\"written_not_in_file\":{},\"other\":{}}},",
            "\"loss\":{{\"end_to_end_pct\":{},\"after_delivery_pct\":{},\"never_arrived_pct\":{},\"repeated_outputs\":{},\"repeat_pct\":{},",
            "\"longest_missing_run\":{},\"longest_repeat_run\":{}}},",
            "\"worker_events\":{{\"arrivals\":{},\"handoff_dropped\":{},\"unreadable_copies\":{},\"discarded_while_lost\":{},\"wrong_size\":{},\"copy_failed\":{},\"trace_overflow\":{}}},",
            "\"slot_ms\":{:.3},\"boundary_margin_ms\":{},\"dwm_start\":{:?},\"dwm_end\":{:?},",
            "\"latency_ms\":{{\"paint_duration\":{},\"paint_lateness\":{},\"paint_gap\":{},\"paint_end_to_capture_callback\":{},\"display_to_capture_callback\":{},",
            "\"capture_timestamp_to_callback\":{},\"callback_gap\":{},\"capture_timestamp_gap\":{},\"callback_to_copy_done\":{},\"copy\":{},\"copy_done_to_offer\":{},",
            "\"offer_to_slot_close\":{},\"queue_wait\":{},\"encoder_input_write\":{},\"paint_end_to_encoder_input\":{}}}}}"
        ),
        first,
        last,
        painted,
        fx.render,
        fx.hz,
        fps,
        painted,
        have_display_evidence,
        if have_display_evidence {
            displayed_n.to_string()
        } else {
            "null".into()
        },
        delivered_ids,
        extra_deliveries,
        offered_ids,
        superseded_ids,
        chosen_ids,
        queued_ids,
        evicted_ids,
        written_ids,
        in_file_ids,
        fate_n(Fate::InFile),
        fate_n(Fate::NoDisplayEvidence),
        fate_n(Fate::NeverArrived),
        fate_n(Fate::SupersededInSlot),
        fate_n(Fate::LostInQueue),
        fate_n(Fate::WrittenNotInFile),
        fate_n(Fate::Other),
        pct(painted - in_file_ids.min(painted), painted),
        pct(absent_but_delivered, delivered_base),
        pct(fate_n(Fate::NeverArrived), painted),
        repeated,
        pct(repeated, ids_after0.len().saturating_sub(1)),
        longest_missing,
        longest_repeat,
        wk.events.iter().filter(|e| e.stage == 1).count(),
        handoff_dropped,
        unreadable,
        while_lost,
        wrong_size,
        copy_failed,
        wk.overflow,
        slot_ms,
        quant(&mut margin_ms),
        dwm_start,
        dwm_end,
        quant(&mut paint_ms),
        quant(&mut late_ms),
        quant(&mut paint_gap),
        quant(&mut to_arrive),
        quant(&mut to_display),
        quant(&mut sysrel_lag),
        quant(&mut arrive_gap),
        quant(&mut sys_gap),
        quant(&mut handoff_wait),
        quant(&mut copy_ms),
        quant(&mut offer_delay),
        quant(&mut slot_wait),
        quant(&mut queue_wait),
        quant(&mut write_ms),
        quant(&mut paint_to_written),
    )
}

/// A write to the encoder's input that took at least this long (microseconds) in the middle of a recording is reported as a stall.
pub const STALL_US: i64 = 100_000;

/// Evictions up to this long after the end of a stall still belong to it: the writer first writes the repeats that fill the timeline (catch-up) while the
/// slot clock keeps offering new pictures to the bounded queue.
pub const RECOVERY_NS: u64 = 1_500_000_000;

fn at_or_before(v: &[&WEv], t: u64) -> Option<WEv> {
    v.iter().rev().find(|e| e.t <= t).map(|e| **e)
}

fn at_or_after(v: &[&WEv], t: u64) -> Option<WEv> {
    v.iter().find(|e| e.t >= t).map(|e| **e)
}

/// The path from the slot clock to the encoder's input, accounted for one recording (Task 028 round 2, L-214/L-215): how late the slots were closed, what the
/// copy cost, how long the writer waited for a picture and how long every write to the encoder took; for every write of at least [`STALL_US`] in the middle of the
/// recording (index > 0: the first write waits for the encoder to open) the state of the helper process and of the whole system while it lasted (from the probe
/// samples), and how many pictures the bounded queue evicted inside it or within [`RECOVERY_NS`] after it (the catch-up) and outside of any stall. One JSON object; `null` fields when a stage left no events.
pub fn encoder_input_report(wk: &WorkerTrace) -> String {
    let ev = |stage: u8| -> Vec<&WEv> {
        let mut v: Vec<&WEv> = wk.events.iter().filter(|e| e.stage == stage).collect();
        v.sort_by_key(|e| e.t);
        v
    };
    let (writes, evictions, pops, helper, me, chosen) =
        (ev(8), ev(7), ev(11), ev(10), ev(12), ev(6));
    let evictions: Vec<&WEv> = evictions.into_iter().filter(|e| e.c == 1).collect();
    let armed = wk.events.iter().find(|e| e.stage == 9).copied();
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    // ---- stalls in the middle of the recording
    let mut stalls = String::new();
    let (mut stall_count, mut longest_us, mut in_stalls) = (0usize, 0i64, 0usize);
    let mut counted = vec![false; evictions.len()];
    for w in writes.iter().filter(|w| w.c >= STALL_US && w.b > 0) {
        stall_count += 1;
        longest_us = longest_us.max(w.c);
        let end = w.t;
        let start = end.saturating_sub(w.c as u64 * 1000);
        let mut here = 0usize;
        for (i, e) in evictions.iter().enumerate() {
            if e.t >= start && e.t <= end + RECOVERY_NS {
                here += 1;
                if !counted[i] {
                    counted[i] = true;
                    in_stalls += 1;
                }
            }
        }
        let hp = (at_or_before(&helper, start), at_or_after(&helper, end));
        let sp = (at_or_before(&me, start), at_or_after(&me, end));
        let helper_json = match hp {
            (Some(a), Some(b)) if b.t > a.t => {
                let span_ms = (b.t - a.t) as f64 / 1e6;
                format!(
                    "{{\"span_ms\":{:.0},\"cpu_ms\":{:.0},\"read_mib\":{:.3},\"wrote_mib\":{:.3},\"system_idle_pct\":{:.1}}}",
                    span_ms,
                    (b.a - a.a) as f64 / 1e4,
                    (b.b - a.b) as f64 / 1_048_576.0,
                    (b.c - a.c) as f64 / 1_048_576.0,
                    100.0 * (b.d - a.d) as f64 / 1e4 / span_ms / cpus
                )
            }
            _ => "null".into(),
        };
        let worker_json = match sp {
            (Some(a), Some(b)) if b.t > a.t => format!(
                "{{\"cpu_ms\":{:.0},\"system_busy_pct\":{:.1}}}",
                (b.a - a.a) as f64 / 1e4,
                100.0 * (b.c - a.c) as f64 / 1e4 / ((b.t - a.t) as f64 / 1e6) / cpus
            ),
            _ => "null".into(),
        };
        if stalls.len() < 6000 {
            if !stalls.is_empty() {
                stalls.push(',');
            }
            stalls.push_str(&format!(
                "{{\"output_index\":{},\"start_s\":{:.3},\"ms\":{:.0},\"evictions_inside\":{here},\"helper\":{helper_json},\"worker\":{worker_json}}}",
                w.b,
                (start.saturating_sub(wk.epoch)) as f64 / 1e9,
                w.c as f64 / 1000.0
            ));
        }
    }
    // ---- slot clock
    let (mut late_ms, mut one_slot, mut two_slots) = (Vec::new(), 0usize, 0usize);
    if let Some(a) = armed {
        let t0 = wk.epoch + a.c.max(0) as u64;
        let dt = a.d.max(1) as u64;
        for c in chosen.iter().filter(|c| c.b >= 1) {
            let due = t0 + c.b as u64 * dt;
            let late = c.t as f64 - due as f64;
            late_ms.push(late / 1e6);
            if late > dt as f64 {
                one_slot += 1;
            }
            if late > 2.0 * dt as f64 {
                two_slots += 1;
            }
        }
    }
    // ---- copy cost (the whole copy, the wait for the GPU inside it, the copy of the memory)
    let copies: Vec<&WEv> = wk
        .events
        .iter()
        .filter(|e| e.stage == 3 && e.b >= 0 && e.c > 0)
        .collect();
    let mut copy_us: Vec<f64> = copies.iter().map(|e| e.c as f64).collect();
    let mut gpu_us: Vec<f64> = copies.iter().map(|e| e.d as f64).collect();
    let mut mem_us: Vec<f64> = copies.iter().map(|e| (e.c - e.d) as f64).collect();
    // ---- writes
    let startup_ms = writes
        .iter()
        .find(|w| w.b == 0)
        .map_or(-1.0, |w| w.c as f64 / 1000.0);
    let mut write_us: Vec<f64> = writes
        .iter()
        .filter(|w| w.b > 0)
        .map(|w| w.c as f64)
        .collect();
    let mut wait_us: Vec<f64> = pops.iter().map(|p| p.b as f64).collect();
    let max_depth = pops.iter().map(|p| p.c).max().unwrap_or(-1);
    let capacity = pops.first().map_or(-1, |p| p.d);
    // ---- probe samples
    let max_gap_ms = helper
        .windows(2)
        .map(|w| (w[1].t - w[0].t) as f64 / 1e6)
        .fold(0.0f64, f64::max);
    let span = |v: &[&WEv]| match (v.first(), v.last()) {
        (Some(a), Some(b)) => (b.a - a.a) as f64 / 1e7,
        _ => -1.0,
    };
    format!(
        concat!(
            "{{\"writes\":{{\"startup_ms\":{:.0},\"after_startup_us\":{}}},\"stalls\":{{\"threshold_ms\":{},\"count\":{},\"longest_ms\":{:.0},\"items\":[{}]}},",
            "\"evictions\":{{\"total\":{},\"inside_stalls\":{},\"outside_stalls\":{}}},",
            "\"consumer_wait_us\":{},\"queue_depth_at_pop_max\":{},\"queue_capacity\":{},",
            "\"slot_lateness_ms\":{},\"slots_later_than_one_slot\":{},\"slots_later_than_two_slots\":{},",
            "\"copy_us\":{},\"copy_gpu_wait_us\":{},\"copy_memory_us\":{},",
            "\"probe\":{{\"helper_samples\":{},\"worker_samples\":{},\"max_helper_gap_ms\":{:.1},\"helper_cpu_s\":{:.2},\"worker_cpu_s\":{:.2}}}}}"
        ),
        startup_ms,
        quant(&mut write_us),
        STALL_US / 1000,
        stall_count,
        longest_us as f64 / 1000.0,
        stalls,
        evictions.len(),
        in_stalls,
        evictions.len() - in_stalls,
        quant(&mut wait_us),
        max_depth,
        capacity,
        quant(&mut late_ms),
        one_slot,
        two_slots,
        quant(&mut copy_us),
        quant(&mut gpu_us),
        quant(&mut mem_us),
        helper.len(),
        me.len(),
        max_gap_ms,
        span(&helper),
        span(&me),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t: u64, stage: u8, a: i64, b: i64, c: i64, d: i64) -> WEv {
        WEv {
            t,
            stage,
            a,
            b,
            c,
            d,
        }
    }

    /// Three pictures painted (ids 1..=3 inside the span 1..=3 of the file ... plus ids 0 and 4 around it).
    fn fixture() -> FixtureTrace {
        FixtureTrace {
            render: "gdi".into(),
            hz: 60,
            paints: (0..6)
                .map(|i| Paint {
                    index: i,
                    due: 1_000 * u64::from(i),
                    start: 1_000 * u64::from(i) + 10,
                    end: 1_000 * u64::from(i) + 2_000_010,
                    present_count: 0,
                })
                .collect(),
            ..FixtureTrace::default()
        }
    }

    #[test]
    fn every_fate_is_told_apart_and_a_missing_picture_is_not_blamed_on_the_wrong_stage() {
        // file: slot 0 shows id 0, then 1, 2, 2 (repeat), 5; so ids 3 and 4 are missing from the span 1..=5
        let file = [Some(0), Some(1), Some(2), Some(2), Some(5)];
        let mut wk = WorkerTrace {
            epoch: 1,
            ..WorkerTrace::default()
        };
        let e = &mut wk.events;
        // ids 1,2,5: delivered, offered, chosen, queued, written
        for (n, id) in [1i64, 2, 5].into_iter().enumerate() {
            let t = 10_000_000 * (n as u64 + 1);
            e.push(ev(t, 1, n as i64, -1, 0, 0));
            e.push(ev(t + 1_000, 3, n as i64, id, 900, 0));
            e.push(ev(t + 2_000, 4, id, 1, 0, 5));
            e.push(ev(t + 3_000, 6, id, 1, 0, 0));
            e.push(ev(t + 4_000, 7, id, 1, 0, -1));
            e.push(ev(t + 5_000, 8, id, 1, 700, 0));
        }
        // id 3: delivered and offered, replaced by 4 in its slot; id 4: delivered, chosen, queued, then displaced from the queue by id 5
        e.push(ev(40_000_000, 1, 3, -1, 0, 0));
        e.push(ev(40_001_000, 3, 3, 3, 800, 0));
        e.push(ev(40_002_000, 4, 3, 2, 0, 6));
        e.push(ev(41_000_000, 1, 4, -1, 0, 0));
        e.push(ev(41_001_000, 3, 4, 4, 800, 0));
        e.push(ev(41_002_000, 4, 4, 2, 0, 7));
        e.push(ev(41_003_000, 5, 3, 2, 4, 0));
        e.push(ev(41_004_000, 6, 4, 2, 0, 0));
        e.push(ev(41_005_000, 7, 4, 2, 0, -1));
        // id 5 is queued and displaces id 4
        e.push(ev(42_000_000, 7, 5, 3, 1, 4));
        let r = report(&fixture(), &wk, &file, 60);
        assert!(r.contains("\"superseded_in_slot\":1"), "{r}");
        assert!(r.contains("\"lost_in_queue\":1"), "{r}");
        assert!(r.contains("\"in_file\":3,"), "{r}"); // ids 1, 2, 5
        assert!(r.contains("\"never_arrived\":0"), "{r}");
        assert!(r.contains("\"repeated_outputs\":1"), "{r}");
        assert!(r.contains("\"longest_missing_run\":2"), "{r}");
        // 2 of 5 painted pictures of the span are absent
        assert!(r.contains("\"end_to_end_pct\":40.000"), "{r}");
    }

    #[test]
    fn a_picture_the_capture_never_delivered_is_a_source_side_loss_not_a_recorder_loss() {
        let file = [Some(0), Some(1), Some(3)];
        let mut wk = WorkerTrace {
            epoch: 1,
            ..WorkerTrace::default()
        };
        for (n, id) in [1i64, 3].into_iter().enumerate() {
            let t = 10_000_000 * (n as u64 + 1);
            wk.events.push(ev(t, 1, n as i64, -1, 0, 0));
            wk.events.push(ev(t + 1_000, 3, n as i64, id, 900, 0));
            wk.events.push(ev(t + 2_000, 4, id, 1, 0, 5));
            wk.events.push(ev(t + 3_000, 6, id, 1, 0, 0));
            wk.events.push(ev(t + 4_000, 7, id, 1, 0, -1));
            wk.events.push(ev(t + 5_000, 8, id, 1, 700, 0));
        }
        let r = report(&fixture(), &wk, &file, 60);
        assert!(r.contains("\"never_arrived\":1"), "{r}");
        assert!(r.contains("\"after_delivery_pct\":0.000"), "{r}");
        assert!(r.contains("\"never_arrived_pct\":33.333"), "{r}");
    }

    #[test]
    fn display_evidence_separates_a_picture_the_window_never_displayed() {
        let mut fx = fixture();
        for p in &mut fx.paints {
            p.present_count = p.index + 100;
        }
        // all but id 2 were displayed
        fx.stats = (0..6)
            .filter(|&i| i != 2)
            .map(|i| DisplayStat {
                present_count: i + 100,
                ..DisplayStat::default()
            })
            .collect();
        let file = [Some(0), Some(1), Some(3)];
        let mut wk = WorkerTrace {
            epoch: 1,
            ..WorkerTrace::default()
        };
        wk.events.push(ev(5, 1, 0, -1, 0, 0));
        let r = report(&fx, &wk, &file, 60);
        assert!(r.contains("\"no_display_evidence\":1"), "{r}");
        assert!(r.contains("\"never_arrived\":0"), "{r}");
    }

    #[test]
    fn an_empty_file_is_reported_as_an_error_not_as_a_perfect_recording() {
        let r = report(
            &fixture(),
            &WorkerTrace::default(),
            &[Some(0), None, None],
            60,
        );
        assert!(r.contains("error"), "{r}");
    }

    #[test]
    fn the_parsers_read_what_the_writers_write() {
        let fx = parse_fixture(
            "#fixture render=d3d hz=60 w=1920 h=1080 t0_qpc_ns=5\nD,start,144000,1000,10,20,0,0,0\nP,0,100,110,5000,7\nS,7,3,3,6000,6100\nD,end,x\n",
        );
        assert_eq!((fx.render.as_str(), fx.hz), ("d3d", 60));
        assert_eq!(fx.paints.len(), 1);
        assert_eq!(fx.paints[0].present_count, 7);
        assert_eq!(fx.stats[0].sync_qpc, 6000);
        assert_eq!(fx.dwm.len(), 2);
        let wk = parse_worker("#epoch_qpc_ns=1000,events=1,overflow=3\n50,3,9,12,800,0\njunk\n")
            .unwrap();
        assert_eq!((wk.epoch, wk.overflow, wk.events.len()), (1000, 3, 1));
        assert_eq!(wk.events[0].t, 1050);
        assert!(parse_worker("no header").is_err());
        assert!(parse_worker("#events=1\n").is_err());
    }

    fn wev(t: u64, stage: u8, a: i64, b: i64, c: i64, d: i64) -> WEv {
        WEv {
            t,
            stage,
            a,
            b,
            c,
            d,
        }
    }

    #[test]
    fn a_stall_in_the_middle_is_reported_with_the_state_of_the_helper_and_start_up_is_not_a_stall()
    {
        let ms = 1_000_000u64;
        let mut events = vec![
            wev(900 * ms, 8, 0, 0, 800_000, 0), // the first write waits for the encoder: start-up, not a stall
            wev(5_000 * ms, 8, 10, 300, 1_500_000, 0), // a 1.5 s write ending at 5 s (started at 3.5 s)
            wev(5_100 * ms, 8, 11, 301, 900, 0),
        ];
        // evictions: two inside the stall, one far outside
        events.push(wev(4_000 * ms, 7, 5, 310, 1, 4));
        events.push(wev(4_500 * ms, 7, 6, 320, 1, 5));
        events.push(wev(9_000 * ms, 7, 7, 900, 1, 6));
        // helper probes: it read nothing, burnt no CPU and the system was idle during the stall
        events.push(wev(3_400 * ms, 10, 1_000_000, 10 * 1_048_576, 0, 0));
        events.push(wev(
            5_010 * ms,
            10,
            1_000_000,
            10 * 1_048_576,
            0,
            1_610 * 10_000 * 4,
        ));
        let wk = WorkerTrace {
            epoch: 0,
            overflow: 0,
            events,
        };
        let j = encoder_input_report(&wk);
        assert!(j.contains("\"count\":1"), "{j}");
        assert!(j.contains("\"longest_ms\":1500"), "{j}");
        assert!(j.contains("\"startup_ms\":800"), "{j}");
        assert!(
            j.contains("\"total\":3,\"inside_stalls\":2,\"outside_stalls\":1"),
            "{j}"
        );
        assert!(j.contains("\"read_mib\":0.000"), "{j}");
        assert!(j.contains("\"cpu_ms\":0"), "{j}");
    }

    #[test]
    fn slot_lateness_is_measured_against_the_grid_of_the_alignment() {
        let ms = 1_000_000u64;
        // grid: t0 = 1000 ms, dt = 20 ms; slot 3 closed at 1085 ms = 25 ms late (more than one slot), slot 4 at 1081 ms = 1 ms late
        let wk = WorkerTrace {
            epoch: 0,
            overflow: 0,
            events: vec![
                wev(1_000 * ms, 9, 0, 3, 1_000 * ms as i64, 20 * ms as i64),
                wev(1_085 * ms, 6, 1, 3, 0, 0),
                wev(1_081 * ms, 6, 2, 4, 0, 0),
            ],
        };
        let j = encoder_input_report(&wk);
        assert!(j.contains("\"slots_later_than_one_slot\":1"), "{j}");
        assert!(j.contains("\"slots_later_than_two_slots\":0"), "{j}");
    }

    #[test]
    fn a_trace_without_events_gives_empty_but_valid_fields() {
        let j = encoder_input_report(&WorkerTrace::default());
        assert!(j.contains("\"count\":0"), "{j}");
        assert!(j.contains("\"slot_lateness_ms\":null"), "{j}");
    }
}
