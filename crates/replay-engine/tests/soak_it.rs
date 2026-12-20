//! Task 051: the automation of the long stability trial (docs/procedures/INSTANT_REPLAY_STABILITY_8H.md) and its short smoke test.
//!
//! The trial runs the REAL engine (FFmpeg/NVENC) on the built-in generator only: nothing is captured. It saves clips on a schedule, verifies every clip
//! against the frozen frame rule, and enforces the guards of the plan: a hard limit of the whole run, a minimum of free disk, a buffer that never grows
//! beyond 1.25 x its limit. The unit tests of this file cover the schedule (they run in the ordinary test run); the `#[ignore]` test is the run itself.
//!
//! Two schedules are kept apart on purpose (the plan of Task 046 listed both): `Schedule::Every` ("about 68 saves every 7 minutes" in 8 h) and
//! `Schedule::Count` ("100 saves", evenly spread). The FULL 8 h run needs `MF_SOAK_FULL=<decision id>`; without it any run longer than the smoke limit is refused.
mod common;

use replay_engine::synth::SynthProvider;
use replay_engine::{Engine, ExportStrategy};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

/// The longest run without an explicit decision.
const SMOKE_LIMIT_S: u64 = 600;
/// The hard limit of a full run: 8 h plus the 30 min of the plan.
const FULL_LIMIT_S: u64 = 8 * 3600 + 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Schedule {
    /// A save every `period_s`, the first one at `first_s`.
    Every { period_s: u64 },
    /// Exactly `n` saves evenly spread between `first_s` and the end.
    Count { n: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Planned {
    at_s: u64,
    length_s: u64,
    /// Issued one second after the previous save so that both are running at once (pins and the export quota are exercised).
    overlaps_previous: bool,
}

/// The saves of a run: when, how long, and which of them overlap the previous one. Lengths rotate through `lengths` and never exceed `history_s`.
fn plan(
    total_s: u64,
    first_s: u64,
    schedule: Schedule,
    lengths: &[u64],
    history_s: u64,
    overlap_every: u64,
) -> Vec<Planned> {
    assert!(!lengths.is_empty() && first_s <= total_s);
    let times: Vec<u64> = match schedule {
        Schedule::Every { period_s } => {
            assert!(period_s > 0);
            (0..)
                .map(|k| first_s + k * period_s)
                .take_while(|t| *t <= total_s)
                .collect()
        }
        Schedule::Count { n } => {
            if n == 0 {
                vec![]
            } else if n == 1 {
                vec![first_s]
            } else {
                (0..n)
                    .map(|k| first_s + k * (total_s - first_s) / (n - 1))
                    .collect()
            }
        }
    };
    let mut out: Vec<Planned> = Vec::with_capacity(times.len());
    for (i, at_s) in times.into_iter().enumerate() {
        let n = i as u64 + 1;
        let overlaps = overlap_every > 0 && n.is_multiple_of(overlap_every) && i > 0;
        // an overlapping save is issued one second after its predecessor
        let at_s = if overlaps { out[i - 1].at_s + 1 } else { at_s };
        out.push(Planned {
            at_s,
            length_s: lengths[i % lengths.len()].min(history_s),
            overlaps_previous: overlaps,
        });
    }
    out
}

/// The refusals of the guards: a run that is longer than the smoke limit needs the decision id; no run is longer than the hard limit.
fn check_limits(total_s: u64, full_decision: Option<&str>) -> Result<(), String> {
    if total_s > FULL_LIMIT_S {
        return Err(format!(
            "a run of {total_s} s is longer than the hard limit of {FULL_LIMIT_S} s"
        ));
    }
    if total_s > SMOKE_LIMIT_S && full_decision.is_none_or(str::is_empty) {
        return Err(format!(
            "a run of {total_s} s is longer than the {SMOKE_LIMIT_S} s smoke limit: the full run needs its own decision (MF_SOAK_FULL=<decision id>)"
        ));
    }
    Ok(())
}

/// The guards of the running trial: `None` when all is well, else the reason to stop with FAIL.
fn guard(
    free_bytes: u64,
    min_free_bytes: u64,
    buffer_bytes: u64,
    buffer_limit: u64,
    elapsed_s: u64,
    limit_s: u64,
) -> Option<String> {
    if elapsed_s > limit_s {
        return Some(format!("the hard time limit of {limit_s} s is exceeded"));
    }
    if free_bytes < min_free_bytes {
        return Some(format!(
            "free disk {free_bytes} B is below the minimum {min_free_bytes} B"
        ));
    }
    if buffer_bytes > buffer_limit + buffer_limit / 4 {
        return Some(format!(
            "the buffer holds {buffer_bytes} B, more than 1.25 x its limit of {buffer_limit} B"
        ));
    }
    None
}

fn ceil_div(a: u128, b: u128) -> u128 {
    a.div_ceil(b)
}

#[test]
fn the_full_trial_plan_keeps_100_saves_and_68_saves_apart() {
    let h8 = 8 * 3600;
    let lengths = [15, 30, 60, 120, 300];
    let every = plan(
        h8,
        300,
        Schedule::Every { period_s: 7 * 60 },
        &lengths,
        300,
        10,
    );
    // 300 s + k * 420 s <= 28 800 s  ->  k <= 67  ->  68 saves
    assert_eq!(every.len(), 68, "about 68 saves every 7 minutes");
    let count = plan(h8, 300, Schedule::Count { n: 100 }, &lengths, 300, 10);
    assert_eq!(count.len(), 100, "100 saves");
    assert_eq!(count.first().map(|p| p.at_s), Some(300));
    // the 100th save overlaps the 99th, so it follows it by 1 s (an overlapping save is moved next to its predecessor)
    assert_eq!(count[99].at_s, count[98].at_s + 1);
    assert!(count[99].overlaps_previous && count[99].at_s <= h8);
    // the two schedules are different plans: spacing 420 s against 28 500 / 99 s
    assert_ne!(every.len(), count.len());
    for p in every.iter().chain(&count) {
        assert!(p.length_s <= 300 && p.length_s >= 15, "{p:?}");
    }
    // every 10th save overlaps its predecessor, and only those
    let overlaps: Vec<usize> = every
        .iter()
        .enumerate()
        .filter(|(_, p)| p.overlaps_previous)
        .map(|(i, _)| i + 1)
        .collect();
    assert_eq!(overlaps, vec![10, 20, 30, 40, 50, 60]);
    // lengths rotate through the list
    assert_eq!(
        every.iter().take(6).map(|p| p.length_s).collect::<Vec<_>>(),
        vec![15, 30, 60, 120, 300, 15]
    );
}

#[test]
fn lengths_never_exceed_the_history_and_the_schedule_is_sorted() {
    let p = plan(
        400,
        50,
        Schedule::Every { period_s: 25 },
        &[10, 20, 400],
        40,
        0,
    );
    assert!(p.iter().all(|x| x.length_s <= 40));
    assert!(p.windows(2).all(|w| w[0].at_s <= w[1].at_s), "{p:?}");
    assert!(p.iter().all(|x| !x.overlaps_previous));
    assert!(plan(100, 50, Schedule::Count { n: 0 }, &[10], 40, 0).is_empty());
    assert_eq!(
        plan(100, 50, Schedule::Count { n: 1 }, &[10], 40, 0).len(),
        1
    );
}

#[test]
fn a_run_longer_than_the_smoke_limit_needs_its_decision_and_none_passes_the_hard_limit() {
    assert!(check_limits(SMOKE_LIMIT_S, None).is_ok());
    assert!(check_limits(SMOKE_LIMIT_S + 1, None).is_err());
    assert!(check_limits(SMOKE_LIMIT_S + 1, Some("")).is_err());
    assert!(check_limits(8 * 3600, Some("D-999")).is_ok());
    assert!(check_limits(FULL_LIMIT_S, Some("D-999")).is_ok());
    assert!(check_limits(FULL_LIMIT_S + 1, Some("D-999")).is_err());
}

#[test]
fn the_guards_stop_on_time_disk_and_buffer_and_stay_quiet_otherwise() {
    let gb = 1024u64 * 1024 * 1024;
    assert_eq!(guard(30 * gb, 20 * gb, 100, 100, 10, 20), None);
    assert!(guard(30 * gb, 20 * gb, 100, 100, 21, 20).is_some(), "time");
    assert!(guard(19 * gb, 20 * gb, 100, 100, 10, 20).is_some(), "disk");
    assert_eq!(
        guard(30 * gb, 20 * gb, 125, 100, 10, 20),
        None,
        "exactly 1.25 x is still allowed"
    );
    assert!(
        guard(30 * gb, 20 * gb, 126, 100, 10, 20).is_some(),
        "buffer"
    );
}

fn free_bytes(path: &Path) -> u64 {
    // `fsutil volume diskfree` needs administrator rights on some systems; Get-PSDrive does not.
    let drive = path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .chars()
        .next()
        .unwrap_or('C');
    let out = std::process::Command::new("pwsh")
        .args([
            "-NoProfile",
            "-Command",
            &format!("(Get-PSDrive -Name {drive}).Free"),
        ])
        .output()
        .expect("pwsh");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// The trial. Defaults are the SMOKE: 135 s, history 40 s, saves every 25 s from 45 s, 1080p60 synthetic, every third save overlaps.
#[test]
#[ignore = "real FFmpeg/NVENC; scripts/run-replay-soak.ps1 (smoke) - the full 8 h run is NOT authorised"]
fn the_trial_saves_on_schedule_and_verifies_every_clip() {
    let total_s = env_u64("MF_SOAK_TOTAL_S", 135);
    let history_s = env_u64("MF_SOAK_HISTORY_S", 40);
    let first_s = env_u64("MF_SOAK_FIRST_S", 45);
    let period_s = env_u64("MF_SOAK_PERIOD_S", 25);
    let count = env_u64("MF_SOAK_COUNT", 0);
    let overlap_every = env_u64("MF_SOAK_OVERLAP_EVERY", 3);
    let lengths: Vec<u64> = std::env::var("MF_SOAK_LENGTHS")
        .unwrap_or_else(|_| "10,20,40".into())
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let min_free = env_u64("MF_SOAK_MIN_FREE_GB", 20) * 1024 * 1024 * 1024;
    let full = std::env::var("MF_SOAK_FULL").ok();
    check_limits(total_s, full.as_deref()).expect("limits");
    let schedule = if count > 0 {
        Schedule::Count { n: count }
    } else {
        Schedule::Every { period_s }
    };
    let saves = plan(
        total_s,
        first_s,
        schedule,
        &lengths,
        history_s,
        overlap_every,
    );
    println!(
        "SOAK plan: {} saves, schedule {schedule:?}, total {total_s} s",
        saves.len()
    );

    let work = common::work_dir("soak");
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let mut cfg = common::config(&work.join("buffer"), &library, &call_log);
    cfg.history = Duration::from_secs(history_s);
    cfg.strategy = ExportStrategy::Exact;
    cfg.max_bytes = env_u64("MF_SOAK_MAX_BYTES", 600 * 1024 * 1024);
    let limit = cfg.max_bytes;
    let fps = u128::from(cfg.fps);
    let ffmpeg = cfg.ffmpeg.clone();
    let (prov, _c) = SynthProvider::new(
        1920,
        1080,
        60,
        3,
        Some((total_s + 15) * 60),
        Duration::from_millis(1500),
        21,
    );
    let engine = Engine::start(cfg, Box::new(prov.with_noise_rows(270))).expect("start");
    let mut csv = std::fs::File::create(work.join("soak.csv")).expect("csv");
    writeln!(csv, "t_s,free_bytes,buffer_bytes,segments,pinned,active_saves,frames_written,fragments_rejected,encoder_starts").expect("csv");
    let started = Instant::now();
    let mut next_sample = 0u64;
    let mut handles = Vec::new();
    let mut idx = 0usize;
    let mut last_issue_s = 0u64;
    while started.elapsed().as_secs() <= total_s {
        let el = started.elapsed().as_secs();
        if el >= next_sample {
            next_sample = el + 10;
            let st = engine.stats();
            let free = free_bytes(&work);
            writeln!(
                csv,
                "{el},{free},{},{},{},{},{},{},{}",
                st.bytes,
                st.segments,
                st.pinned_segments,
                st.active_saves,
                st.frames_written,
                st.fragments_rejected,
                st.encoder_starts
            )
            .expect("csv");
            if let Some(why) = guard(
                free,
                min_free,
                st.bytes,
                limit,
                el,
                FULL_LIMIT_S.min(total_s + 30 * 60),
            ) {
                let _ = engine.stop(Duration::from_secs(10));
                panic!("GUARD stop: {why}");
            }
        }
        if let Some(p) = saves.get(idx) {
            let due = if p.overlaps_previous {
                last_issue_s + 1
            } else {
                p.at_s
            };
            if el >= due {
                let h = engine
                    .request_save(Instant::now(), Duration::from_secs(p.length_s), &clips)
                    .expect("accepted");
                println!(
                    "SOAK save {} issued at {el} s: {} s{}",
                    idx + 1,
                    p.length_s,
                    if p.overlaps_previous {
                        " (overlaps)"
                    } else {
                        ""
                    }
                );
                handles.push((idx, p.length_s, h));
                last_issue_s = el;
                idx += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let mut bad = Vec::new();
    for (i, len, h) in handles {
        let rep = h.wait(Duration::from_secs(180)).expect("report");
        if rep.failure.is_some() || !rep.complete {
            bad.push(format!("save {}: {rep:?}", i + 1));
            continue;
        }
        let path = rep.path.clone().expect("clip");
        let frames =
            replay_engine::verify::read_frames(&ffmpeg, &path, Some(&call_log)).expect("decode");
        let seq = replay_engine::verify::check_sequence(&frames);
        let lo = ceil_div(rep.clip_from_us as u128 * fps, 1_000_000) as u32;
        let hi = ceil_div(rep.clip_to_us as u128 * fps, 1_000_000) as u32 - 1;
        println!(
            "SOAK save {} ({len} s): ready {} ms, frames {:?}..{:?} = {} (expected {lo}..{hi}) {seq:?}",
            i + 1,
            rep.ready_ms,
            seq.first,
            seq.last,
            seq.frames
        );
        if seq.first != Some(lo)
            || seq.last != Some(hi)
            || seq.gaps + seq.repeats + seq.unreadable + seq.out_of_order != 0
        {
            bad.push(format!("save {}: {seq:?} expected {lo}..{hi}", i + 1));
        }
    }
    let st = engine.stats();
    println!("SOAK final stats: {st:?}");
    let stop = engine.stop(Duration::from_secs(20));
    println!(
        "SOAK stop: exit {:?}, leftover {}",
        stop.encoder_exit_code, stop.leftover_files
    );
    assert!(bad.is_empty(), "{bad:#?}");
    assert_eq!(st.encoder_starts, 1, "capture never restarted");
    assert_eq!(
        (st.fragments_rejected, st.pinned_segments, st.active_saves),
        (0, 0, 0),
        "{st:?}"
    );
    assert_eq!(stop.leftover_files, 0);
    assert_eq!(idx, saves.len(), "every planned save was issued");
}

#[test]
fn the_edges_of_the_schedule_and_the_guards_are_exact() {
    // a grid point exactly at the end of the run belongs to the run
    let e = plan(100, 50, Schedule::Every { period_s: 25 }, &[10], 40, 0);
    assert_eq!(
        e.iter().map(|p| p.at_s).collect::<Vec<_>>(),
        vec![50, 75, 100]
    );
    // an even spread starts at the first save and ends at the end of the run
    let c = plan(100, 50, Schedule::Count { n: 3 }, &[10], 40, 0);
    assert_eq!(
        c.iter().map(|p| p.at_s).collect::<Vec<_>>(),
        vec![50, 75, 100]
    );
    let c = plan(100, 0, Schedule::Count { n: 5 }, &[10], 40, 0);
    assert_eq!(
        c.iter().map(|p| p.at_s).collect::<Vec<_>>(),
        vec![0, 25, 50, 75, 100]
    );
    // the disk guard: exactly the minimum is allowed, one byte less stops
    assert_eq!(guard(1000, 1000, 1, 100, 1, 10), None);
    assert!(guard(999, 1000, 1, 100, 1, 10).is_some());
    // the time guard: exactly the limit is allowed
    assert_eq!(guard(1000, 1000, 1, 100, 10, 10), None);
}
